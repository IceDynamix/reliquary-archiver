//! Packet sources.
//!
//! Everything that can produce game traffic implements [`PacketSource`], which opens into a
//! [`PacketStream`]. Callers describe what they want with a [`SourceSpec`]
//! ([`Tap`]s that run until stopped, or a [`Replay`] of a recording) and open it; which
//! backend ends up serving it is decided here and nowhere else.
//!
//! Live backends only need to implement [`DeviceBackend`], [`DeviceSource`] takes care of
//! device discovery and merging. File based sources implement [`PacketSource`] directly.

use std::collections::HashMap;
use std::error::Error;
use std::fmt::{Debug, Display};
use std::future;
use std::path::PathBuf;

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;
use tokio_stream::StreamMap;
use tokio_stream::wrappers::{ReceiverStream, UnboundedReceiverStream};
use tracing::instrument;

use self::datagram::LinkType;

pub mod datagram;

#[cfg(all(windows, feature = "pktmon"))]
pub mod pktmon;

#[cfg(feature = "pcap")]
pub mod pipe;

#[cfg(feature = "pcap")]
pub mod pcap;

type BoxError = Box<dyn Error + Send + Sync>;

#[derive(Debug)]
pub enum CaptureError {
    /// The device or file could not be opened
    Device(BoxError),
    /// The packet filter could not be applied
    Filter(BoxError),
    /// Reading packets failed
    Capture(BoxError),
    /// The program doesn't have the right to capture, which `command` gives it
    #[cfg(target_os = "linux")]
    NotAllowed { command: String },
}

impl Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::Device(e) => write!(f, "could not open capture source: {e}"),
            CaptureError::Filter(e) => write!(f, "could not apply capture filter: {e}"),
            CaptureError::Capture(e) => write!(f, "capture failed: {e}"),
            #[cfg(target_os = "linux")]
            CaptureError::NotAllowed { command } => {
                write!(f, "no permission to capture. Run `{command}` and restart the archiver")
            }
        }
    }
}

impl CaptureError {
    /// Why opening the same device again would only fail the same way, if it would
    fn permanent(&self) -> Option<&UnsupportedLinkType> {
        match self {
            CaptureError::Device(e) => e.downcast_ref(),
            _ => None,
        }
    }
}

/// Packets of the device or file start with something that can't be read
#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "pcap"), allow(dead_code))]
struct UnsupportedLinkType {
    name: String,
    id: i32,
}

impl Display for UnsupportedLinkType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unsupported link type {} ({})", self.name, self.id)
    }
}

impl Error for UnsupportedLinkType {}

impl Error for CaptureError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            CaptureError::Device(e) | CaptureError::Filter(e) | CaptureError::Capture(e) => Some(e.as_ref()),
            #[cfg(target_os = "linux")]
            CaptureError::NotAllowed { .. } => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, CaptureError>;

/// Represents a captured network packet
#[derive(Debug, Clone)]
pub struct Packet {
    pub source_id: u64,
    /// What `data` starts with, which can differ between packets of the same source
    pub link: LinkType,
    pub data: Vec<u8>,
}

/// A stream of captured packets. Ends when the source is exhausted, which never happens for live captures.
pub type PacketStream = BoxStream<'static, Result<Packet>>;

/// Anything that can produce game traffic
pub trait PacketSource: Send + 'static {
    /// Start reading packets from this source
    fn open(self: Box<Self>) -> Result<PacketStream>;
}

/// A source that delivers packets as they happen, reopening itself whenever it fails
#[derive(Debug, Clone)]
pub enum Tap {
    /// Capture traffic from the network devices
    #[cfg(feature = "pcap")]
    Pcap,
    /// Capture traffic from the network devices
    #[cfg(feature = "pktmon")]
    Pktmon,
    /// Read pcap data from a pipe (or `-` for stdin) as it's written to it
    ///
    /// Whether a pipe will keep delivering can't be known ahead of time (`cat file.pcap |` is a
    /// pipe too), so it's only reopened when it ends if it's a named pipe a new writer can connect to
    #[cfg(feature = "pcap")]
    PcapPipe(PathBuf),
}

/// A recorded capture, read once from start to end
#[derive(Debug, Clone)]
pub enum Replay {
    /// A recorded .pcap or .pcapng file
    #[cfg(feature = "pcap")]
    Pcap(PathBuf),
    /// A recorded .etl file
    #[cfg(feature = "pktmon")]
    Etl(PathBuf),
}

/// Describes where packets should be read from
#[derive(Debug, Clone)]
pub enum SourceSpec {
    /// Every one of these at once, see [`open_taps`]
    Taps(Vec<Tap>),
    Replay(Replay),
}

impl SourceSpec {
    /// Whether the source keeps delivering packets until it's stopped
    pub fn is_tap(&self) -> bool {
        matches!(self, SourceSpec::Taps(_))
    }

    /// Start reading packets from the source
    pub fn open(&self) -> Result<PacketStream> {
        match self {
            SourceSpec::Taps(taps) => Ok(open_taps(taps)),
            SourceSpec::Replay(replay) => replay.open(),
        }
    }
}

impl From<Replay> for SourceSpec {
    fn from(replay: Replay) -> Self {
        SourceSpec::Replay(replay)
    }
}

/// Whether pcap can capture, which on Windows takes Npcap. pcap looks for it once and remembers
/// the answer, so this doesn't change while the program runs
#[cfg(all(feature = "pcap", feature = "pktmon"))]
pub fn pcap_works() -> bool {
    pcap::PcapBackend.list_devices().is_ok()
}

/// What a tap has to report while it runs
#[derive(Debug)]
enum TapEvent {
    /// The capture is open. It may take a while until a packet arrives
    Opened,
    Packet(Packet),
    /// The capture couldn't be opened or broke down
    Failed(CaptureError),
}

impl Tap {
    /// Every way to capture from the network devices that's built in and can run
    pub fn available() -> Vec<Self> {
        let built_in = [
            #[cfg(feature = "pcap")]
            Tap::Pcap,
            #[cfg(feature = "pktmon")]
            Tap::Pktmon,
        ];
        built_in
            .into_iter()
            .filter(|tap| {
                let can_run = tap.can_run();
                if !can_run {
                    tracing::info!("not capturing with {}, it needs administrator rights", tap.name());
                }
                can_run
            })
            .collect()
    }

    /// Whether the program has the rights it takes
    fn can_run(&self) -> bool {
        match self {
            #[cfg(feature = "pcap")]
            Tap::Pcap | Tap::PcapPipe(_) => true,
            #[cfg(feature = "pktmon")]
            Tap::Pktmon => crate::elevation::is_admin(),
        }
    }

    /// What the log calls it
    fn name(&self) -> &'static str {
        match self {
            #[cfg(feature = "pcap")]
            Tap::Pcap => "pcap",
            #[cfg(feature = "pktmon")]
            Tap::Pktmon => "pktmon",
            #[cfg(feature = "pcap")]
            Tap::PcapPipe(_) => "the pipe",
        }
    }

    /// Start reading packets from the source
    ///
    /// When the capture can't be opened the error is passed along and opening is retried a
    /// second later. When it ends it's reopened. If [`Tap::reopen_delay`] says it can't be, the
    /// stream ends in both cases.
    fn open(&self) -> BoxStream<'static, TapEvent> {
        use tokio::time::{Duration, sleep};

        let tap = self.clone();
        async_stream::stream! {
            loop {
                match tap.open_once() {
                    Ok(mut packets) => {
                        yield TapEvent::Opened;

                        while let Some(packet) = packets.next().await {
                            yield match packet {
                                Ok(packet) => TapEvent::Packet(packet),
                                Err(e) => TapEvent::Failed(e),
                            };
                        }

                        let Some(delay) = tap.reopen_delay() else {
                            tracing::info!("capture finished");
                            break;
                        };

                        if delay.is_zero() {
                            tracing::info!("pipe writer finished, waiting for the next one");
                        } else {
                            tracing::warn!("capture ended unexpectedly, reopening in {} seconds", delay.as_secs());
                            sleep(delay).await;
                        }
                    }
                    Err(e) => {
                        yield TapEvent::Failed(e);
                        if tap.reopen_delay().is_none() {
                            // What was read of the pipe is gone, trying again would start in the middle
                            break;
                        }
                        sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }
        .boxed()
    }

    /// How long to wait before reopening the tap after it ends, or `None` if it's done for good
    fn reopen_delay(&self) -> Option<std::time::Duration> {
        use std::time::Duration;

        match self {
            // Device captures shouldn't end, give whatever went wrong a moment to recover
            #[cfg(feature = "pcap")]
            Tap::Pcap => Some(Duration::from_secs(10)),
            #[cfg(feature = "pktmon")]
            Tap::Pktmon => Some(Duration::from_secs(10)),
            // Opening a named pipe waits for the next writer, so there's no need to hold off
            #[cfg(feature = "pcap")]
            Tap::PcapPipe(path) => pipe::is_named_pipe(path).then_some(Duration::ZERO),
        }
    }

    fn open_once(&self) -> Result<PacketStream> {
        let source: Box<dyn PacketSource> = match self {
            #[cfg(feature = "pcap")]
            Tap::Pcap => Box::new(DeviceSource(pcap::PcapBackend)),
            #[cfg(feature = "pktmon")]
            Tap::Pktmon => Box::new(DeviceSource(pktmon::PktmonBackend)),
            // libpcap reads a pipe as packets are written to it, and stdin for "-"
            #[cfg(feature = "pcap")]
            Tap::PcapPipe(path) => Box::new(pcap::PcapFileSource::new(path.clone())),
        };

        source.open()
    }
}

/// Reads from all of `taps` at once. Each reopens itself, so one breaking down doesn't interrupt
/// the others.
///
/// They see the same traffic, which is for whoever decodes the packets to sort out (see
/// [`crate::merge`]). One that fails is only logged as long as another works. Once none does, the
/// first one's errors are passed along: every tap keeps retrying, and errors that take turns
/// wouldn't tell anyone what to do.
pub fn open_taps(taps: &[Tap]) -> PacketStream {
    combine(taps.iter().map(|tap| (tap.name(), tap.open())).collect())
}

/// Does what [`open_taps`] says with what each tap, by name, has to report
fn combine(taps: Vec<(&'static str, BoxStream<'static, TapEvent>)>) -> PacketStream {
    // Why each tap doesn't work, if it doesn't
    let mut failures: Vec<Option<String>> = vec![None; taps.len()];

    let events = taps
        .into_iter()
        .enumerate()
        .map(|(i, (name, events))| events.map(move |event| (i, name, event)));

    futures::stream::select_all(events)
        .filter_map(move |(i, name, event)| {
            future::ready(match event {
                TapEvent::Opened => {
                    if failures[i].take().is_some() {
                        tracing::info!("capturing with {name} works again");
                    }
                    None
                }
                TapEvent::Packet(packet) => {
                    failures[i] = None;
                    Some(Ok(packet))
                }
                TapEvent::Failed(e) => {
                    let error = e.to_string();
                    let is_new = failures[i].as_ref() != Some(&error);
                    failures[i] = Some(error);
                    if i == 0 && failures.iter().all(Option::is_some) {
                        return future::ready(Some(Err(e)));
                    }
                    if is_new {
                        tracing::warn!(%e, "can't capture with {name}");
                    }
                    None
                }
            })
        })
        .boxed()
}

impl Replay {
    /// The extensions of the capture files that can be read
    #[cfg(feature = "gui")]
    pub fn file_extensions() -> Vec<&'static str> {
        let mut extensions = Vec::new();
        #[cfg(feature = "pcap")]
        extensions.extend(["pcap", "pcapng"]);
        #[cfg(feature = "pktmon")]
        extensions.push("etl");
        extensions
    }

    /// The recording at `path`, if its extension is one that can be read
    #[cfg(feature = "gui")]
    pub fn for_path(path: PathBuf) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            #[cfg(feature = "pcap")]
            "pcap" | "pcapng" => Some(Replay::Pcap(path)),
            #[cfg(feature = "pktmon")]
            "etl" => Some(Replay::Etl(path)),
            _ => None,
        }
    }

    /// Start reading packets from the recording
    pub fn open(&self) -> Result<PacketStream> {
        let source: Box<dyn PacketSource> = match self {
            #[cfg(feature = "pcap")]
            Replay::Pcap(path) => Box::new(pcap::PcapFileSource::new(path.clone())),
            #[cfg(feature = "pktmon")]
            Replay::Etl(path) => Box::new(pktmon::EtlFileSource::new(path.clone())),
        };

        source.open()
    }
}

/// A live capture backend that reads from one or more network devices
pub trait DeviceBackend: Send + 'static {
    type Device: Send;

    /// List all available capture devices
    fn list_devices(&self) -> Result<Vec<Self::Device>>;

    /// Get the name of the device
    fn device_name(device: &Self::Device) -> String;

    /// Start capturing packets on the device
    fn open_device(device: &Self::Device) -> Result<PacketStream>;
}

/// Captures from all devices of a [`DeviceBackend`], picking up devices that appear later
pub struct DeviceSource<B>(pub B);

impl<B: DeviceBackend> PacketSource for DeviceSource<B> {
    #[instrument(skip_all)]
    fn open(self: Box<Self>) -> Result<PacketStream> {
        use tokio::time::{Duration, interval};

        let backend = self.0;

        if backend.list_devices()?.is_empty() {
            tracing::warn!("Could not find any network devices");
        }

        // Create a channel to forward packets
        let (tx, rx) = mpsc::unbounded_channel();

        // Spawn task to manage stream and discover new devices
        tokio::spawn(async move {
            let mut merged_stream = StreamMap::new();
            let mut errors = DiscoveryErrors::default();
            let mut check_interval = interval(Duration::from_secs(10));

            loop {
                tokio::select! {
                    // Forward packets from merged stream
                    Some((_, item)) = merged_stream.next() => {
                        if let Err(e) = &item {
                            tracing::warn!(%e);
                        }

                        if tx.send(item).is_err() {
                            break; // Receiver dropped
                        }
                    }

                    // Check for new devices every 10 seconds
                    _ = check_interval.tick() => {
                        if let Some(e) = add_new_devices(&backend, &mut merged_stream, &mut errors)
                            && tx.send(Err(e)).is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

        Ok(UnboundedReceiverStream::new(rx).boxed())
    }
}

/// The errors device discovery last ran into, so that one that keeps happening on every check
/// is only logged as a warning the first time
#[derive(Default)]
struct DiscoveryErrors {
    /// Why listing the devices failed
    list: Option<String>,
    /// Why each device that could not be opened failed, by device name
    open: HashMap<String, String>,
    /// Why there's no use in trying a device again, by device name
    permanent: HashMap<String, UnsupportedLinkType>,
}

/// Opens the devices that aren't open yet. Returns why not, if that leaves none to capture from
fn add_new_devices<B: DeviceBackend>(
    backend: &B,
    streams: &mut StreamMap<String, PacketStream>,
    errors: &mut DiscoveryErrors,
) -> Option<CaptureError> {
    let devices = match backend.list_devices() {
        Ok(devices) => devices,
        Err(e) => {
            let error = e.to_string();
            if errors.list.as_ref() == Some(&error) {
                tracing::debug!(%error, "Failed to list devices (still failing)");
            } else {
                tracing::warn!(%error, "Failed to list devices");
                errors.list = Some(error);
            }
            return streams.is_empty().then_some(e);
        }
    };

    if errors.list.take().is_some() {
        tracing::info!("Listing devices works again");
    }

    // Forget devices that are no longer listed, so that if they come back they're tried again, and
    // it gets logged if they fail again
    let is_listed = |name: &String| devices.iter().any(|device| B::device_name(device) == *name);
    errors.open.retain(|name, _| is_listed(name));
    errors.permanent.retain(|name, _| is_listed(name));

    let mut first_error = None;
    for device in devices {
        let device_name = B::device_name(&device);
        if streams.contains_key(&device_name) {
            continue;
        }
        if let Some(e) = errors.permanent.get(&device_name) {
            first_error.get_or_insert_with(|| CaptureError::Device(Box::new(e.clone())));
            continue;
        }

        match B::open_device(&device) {
            Ok(stream) => {
                if errors.open.remove(&device_name).is_some() {
                    tracing::info!("Opened device that previously failed: {}", device_name);
                } else {
                    tracing::info!("Discovered new device: {}", device_name);
                }
                streams.insert(device_name, stream);
            }
            Err(e) => {
                if let Some(e) = e.permanent() {
                    errors.permanent.insert(device_name.clone(), e.clone());
                }

                let error = e.to_string();
                if errors.open.get(&device_name) == Some(&error) {
                    tracing::debug!(%error, "Could not open device {} (still failing)", device_name);
                } else {
                    tracing::warn!(%error, "Could not open device {}", device_name);
                    errors.open.insert(device_name, error);
                }
                first_error.get_or_insert(e);
            }
        }
    }
    first_error.filter(|_| streams.is_empty())
}

/// Runs a blocking packet reader on a worker thread and exposes what it reads as a stream.
///
/// `read` is handed a callback to pass packets to, which returns `false` once nobody is listening anymore.
fn blocking_stream(read: impl FnOnce(&mut dyn FnMut(Packet) -> bool) + Send + 'static) -> PacketStream {
    let (tx, rx) = mpsc::channel(1024);

    tokio::task::spawn_blocking(move || read(&mut |packet| tx.blocking_send(Ok(packet)).is_ok()));

    ReceiverStream::new(rx).boxed()
}

/// Derives a stable source id from whatever identifies the source, like a device name or a file path
fn source_id(key: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};

    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use futures::stream;

    use super::*;

    fn packet(source_id: u64) -> TapEvent {
        TapEvent::Packet(Packet {
            source_id,
            link: LinkType::Ethernet,
            data: Vec::new(),
        })
    }

    fn failed(why: &str) -> TapEvent {
        TapEvent::Failed(CaptureError::Device(why.into()))
    }

    /// Runs two taps at once, `events` being what they report in order: which one, and what.
    /// Returns the source of each packet, or the error, that comes out
    async fn run(events: Vec<(usize, TapEvent)>) -> Vec<std::result::Result<u64, String>> {
        let (first_tx, first) = mpsc::unbounded_channel();
        let (second_tx, second) = mpsc::unbounded_channel();
        let mut packets = combine(vec![
            ("first", UnboundedReceiverStream::new(first).boxed()),
            ("second", UnboundedReceiverStream::new(second).boxed()),
        ]);

        let mut seen = Vec::new();
        for (tap, event) in events {
            [&first_tx, &second_tx][tap].send(event).unwrap();
            // Taken in before the next one is sent, which keeps them in order
            while let Some(Some(item)) = futures::FutureExt::now_or_never(packets.next()) {
                seen.push(item.map(|packet| packet.source_id).map_err(|e| e.to_string()));
            }
        }
        seen
    }

    #[tokio::test]
    async fn packets_from_every_tap_come_through() {
        let taps = vec![
            ("first", stream::iter([TapEvent::Opened, packet(1)]).boxed()),
            ("second", stream::iter([TapEvent::Opened, packet(2)]).boxed()),
        ];
        let mut sources: Vec<u64> = combine(taps).map(|packet| packet.unwrap().source_id).collect().await;
        sources.sort_unstable();
        assert_eq!(sources, [1, 2]);
    }

    #[tokio::test]
    async fn a_tap_that_fails_is_not_an_error_while_the_other_works() {
        // The second is open, whether or not it has seen a packet yet
        let seen = run(vec![
            (0, failed("no npcap")),
            (1, TapEvent::Opened),
            (0, failed("no npcap")),
            (1, packet(2)),
            (0, failed("no npcap")),
        ])
        .await;
        assert_eq!(seen, [Ok(2)]);
    }

    #[tokio::test]
    async fn the_first_taps_error_is_reported_once_none_works() {
        let error = Err(failed_message("no npcap"));

        let seen = run(vec![
            (0, failed("no npcap")),
            (1, failed("no pktmon")),
            (0, failed("no npcap")),
            (1, failed("no pktmon")),
            (0, failed("no npcap")),
            // One working again is enough
            (1, TapEvent::Opened),
            (0, failed("no npcap")),
        ])
        .await;
        assert_eq!(seen, [error.clone(), error]);
    }

    #[tokio::test]
    async fn a_tap_on_its_own_passes_every_error_along() {
        let taps = vec![(
            "only",
            stream::iter([failed("no npcap"), failed("no npcap"), TapEvent::Opened, packet(1)]).boxed(),
        )];
        let seen: Vec<bool> = combine(taps).map(|packet| packet.is_ok()).collect().await;
        assert_eq!(seen, [false, false, true]);
    }

    /// Its devices are whether they can be opened
    struct FakeBackend(Vec<bool>);

    impl DeviceBackend for FakeBackend {
        type Device = (usize, bool);

        fn list_devices(&self) -> Result<Vec<Self::Device>> {
            Ok(self.0.iter().copied().enumerate().collect())
        }

        fn device_name((i, _): &Self::Device) -> String {
            i.to_string()
        }

        fn open_device((_, works): &Self::Device) -> Result<PacketStream> {
            if *works {
                Ok(stream::pending().boxed())
            } else {
                Err(CaptureError::Device("not allowed".into()))
            }
        }
    }

    #[test]
    fn devices_that_cannot_be_opened_are_an_error_once_none_can() {
        let reports = |devices: Vec<bool>| {
            let (mut streams, mut errors) = (StreamMap::new(), DiscoveryErrors::default());
            // The second check is the one that finds it still failing
            [(); 2].map(|()| add_new_devices(&FakeBackend(devices.clone()), &mut streams, &mut errors).is_some())
        };
        assert_eq!(reports(vec![false, false]), [true, true]);
        assert_eq!(reports(vec![false, true]), [false, false]);
        assert_eq!(reports(vec![]), [false, false]);
    }

    fn failed_message(why: &str) -> String {
        CaptureError::Device(why.into()).to_string()
    }

    #[cfg(feature = "pcap")]
    #[tokio::test]
    async fn a_pipe_that_cant_be_reopened_fails_once() {
        let tap = Tap::PcapPipe(PathBuf::from("does-not-exist.pcap"));
        // A second event would be the next attempt
        let events: Vec<TapEvent> = tap.open().take(2).collect().await;
        assert!(matches!(events[..], [TapEvent::Failed(_)]));
    }

    /// Has one device, which can't be opened
    struct BrokenBackend {
        listed: bool,
        permanent: bool,
        attempts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl DeviceBackend for BrokenBackend {
        type Device = (bool, std::sync::Arc<std::sync::atomic::AtomicUsize>);

        fn list_devices(&self) -> Result<Vec<Self::Device>> {
            Ok(self.listed.then(|| (self.permanent, self.attempts.clone())).into_iter().collect())
        }

        fn device_name(_: &Self::Device) -> String {
            "broken".to_string()
        }

        fn open_device((permanent, attempts): &Self::Device) -> Result<PacketStream> {
            attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(CaptureError::Device(if *permanent {
                Box::new(UnsupportedLinkType {
                    name: "NULL".to_string(),
                    id: 0,
                })
            } else {
                "busy".into()
            }))
        }
    }

    #[test]
    fn devices_with_an_unsupported_link_type_are_only_tried_again_once_they_come_back() {
        for (permanent, expected) in [(true, [1, 1, 1, 2]), (false, [1, 2, 2, 3])] {
            let mut backend = BrokenBackend {
                listed: true,
                permanent,
                attempts: Default::default(),
            };
            let mut streams = StreamMap::new();
            let mut errors = DiscoveryErrors::default();

            let attempts = [true, true, false, true].map(|listed| {
                backend.listed = listed;
                // It's reported on every check, also when it isn't tried again
                let error = add_new_devices(&backend, &mut streams, &mut errors);
                assert_eq!(error.is_some(), listed);
                backend.attempts.load(std::sync::atomic::Ordering::Relaxed)
            });
            assert_eq!(attempts, expected);
        }
    }
}
