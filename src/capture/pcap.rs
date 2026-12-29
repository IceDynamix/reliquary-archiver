use std::future;
use std::path::PathBuf;

use ::pcap::{self, Capture, Device as PcapDevice};
use futures::StreamExt;
use pcap::PacketCodec;
use reliquary::network::PORTS;
use tracing::{info, instrument, warn};

use super::*;

pub struct PcapBackend;

impl DeviceBackend for PcapBackend {
    type Device = PcapDevice;

    fn list_devices(&self) -> Result<Vec<Self::Device>> {
        Ok(PcapDevice::list()
            .map_err(|e| CaptureError::Device(Box::new(e)))?
            .into_iter()
            .filter(|d| matches!(d.flags.connection_status, pcap::ConnectionStatus::Connected))
            .filter(|d| !d.addresses.is_empty())
            .filter(|d| !d.flags.is_loopback())
            .collect::<Vec<_>>())
    }

    fn device_name(device: &Self::Device) -> String {
        device.name.clone()
    }

    #[instrument(skip_all, fields(device = device.desc))]
    fn open_device(device: &Self::Device) -> Result<PacketStream> {
        let capture = Capture::from_device(device.clone())
            .map_err(|e| CaptureError::Device(Box::new(e)))?
            .immediate_mode(true)
            .promisc(true)
            .timeout(1000)
            .buffer_size(1024 * 1024 * 16); // 16MB

        #[cfg(target_os = "linux")]
        let capture = crate::rights::with(move || capture.open()).map_err(open_error)?;
        #[cfg(not(target_os = "linux"))]
        let capture = capture.open().map_err(|e| CaptureError::Capture(Box::new(e)))?;

        let mut capture = capture.setnonblock().map_err(|e| CaptureError::Capture(Box::new(e)))?;
        let link = link_type(capture.get_datalink())?;

        capture
            .filter(&pcap_filter(), true)
            .map_err(|e| CaptureError::Filter(Box::new(e)))?;

        let source_id = source_id(&device.name);

        let device_name = device.name.clone();
        let stream = capture
            .stream(Codec { source_id, link })
            .map_err(|e| CaptureError::Capture(Box::new(e)))?;
        #[cfg(target_os = "linux")]
        let stream = notice_removal(stream, Codec { source_id, link });

        // A capture that fails once keeps failing: on Windows the stream retries straight away, so
        // one error turns into thousands a second. End the stream on the first error instead.
        // DeviceSource then drops this device, and opens it again if it's still listed on its
        // next check for new devices.
        Ok(stream
            .take_while(move |r| {
                future::ready(match r {
                    Ok(_) => true,
                    Err(pcap::Error::InterfaceDisappeared) => {
                        info!(%device_name, "Device went away, stopping its capture");
                        false
                    }
                    Err(e) => {
                        warn!(%e, %device_name, "Capture failed, stopping it until the device is picked up again");
                        false
                    }
                })
            })
            .filter_map(|r| future::ready(r.ok().map(Ok)))
            .boxed())
    }
}

/// Ends `stream` with an error when its device is removed.
///
/// libpcap is told that a device went down, and only checks whether it still exists the next time
/// it's read from. A device that's gone never has anything to read though, so without this its
/// stream would stay open, and the device wouldn't be opened again when it comes back
#[cfg(target_os = "linux")]
fn notice_removal(
    mut stream: pcap::PacketStream<pcap::Active, Codec>,
    mut codec: Codec,
) -> impl futures::Stream<Item = std::result::Result<Packet, pcap::Error>> {
    use tokio::time::{Duration, MissedTickBehavior, interval};

    async_stream::stream! {
        let mut check = interval(Duration::from_secs(1));
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let item = tokio::select! {
                item = stream.next() => item,
                _ = check.tick() => match stream.capture_mut().next_packet() {
                    Err(pcap::Error::TimeoutExpired) => continue,
                    read => Some(read.map(|packet| codec.decode(packet))),
                },
            };
            let Some(item) = item else { break };
            yield item;
        }
    }
}

/// Says how to allow capturing when that's what is missing
#[cfg(target_os = "linux")]
fn open_error(error: pcap::Error) -> CaptureError {
    if let pcap::Error::PcapErrorCode(pcap::ErrorCode::PermissionDenied, _) = &error
        && let Ok(exe) = std::env::current_exe()
    {
        return CaptureError::NotAllowed {
            command: allowing_command(&exe),
        };
    }
    CaptureError::Capture(Box::new(error))
}

/// The command that lets the program at `exe` capture
#[cfg(target_os = "linux")]
fn allowing_command(exe: &std::path::Path) -> String {
    format!("sudo setcap cap_net_raw=ep '{}'", exe.display().to_string().replace('\'', r"'\''"))
}

pub struct Codec {
    source_id: u64,
    link: LinkType,
}

impl PacketCodec for Codec {
    type Item = Packet;

    fn decode(&mut self, pkt: pcap::Packet) -> Self::Item {
        Packet {
            source_id: self.source_id,
            link: self.link,
            data: pkt.data.to_vec(),
        }
    }
}

/// Reads packets from a recorded .pcap file
pub struct PcapFileSource {
    path: PathBuf,
}

impl PcapFileSource {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl PacketSource for PcapFileSource {
    #[instrument(skip_all)]
    fn open(self: Box<Self>) -> Result<PacketStream> {
        info!("Capturing from pcap file: {}", self.path.display());
        let mut capture = Capture::from_file(&self.path).map_err(|e| CaptureError::Device(Box::new(e)))?;
        let link = link_type(capture.get_datalink())?;
        capture
            .filter(&pcap_filter(), false)
            .map_err(|e| CaptureError::Filter(Box::new(e)))?;

        let source_id = source_id(&self.path);

        Ok(blocking_stream(move |send| {
            while let Ok(packet) = capture.next_packet() {
                let data = packet.data.to_vec();
                if !send(Packet { source_id, link, data }) {
                    break;
                }
            }
        }))
    }
}

/// Only lets the game's traffic through, and fragments whose ports aren't known.
///
/// Only the first fragment of a datagram has the ports, and for IPv6 a filter can't find them there either
fn pcap_filter() -> String {
    let ports = PORTS.map(|port| format!("udp port {port}")).join(" or ");
    let ipv4_fragments = "(ip proto 17 and ip[6:2] & 0x1fff != 0)";
    // Some IPv6 packets have a fragment header without being split, which this leaves out
    let ipv6_fragments = "(ip6 proto 44 and ip6[42:2] & 0xfff9 != 0)";
    format!("{ports} or {ipv4_fragments} or {ipv6_fragments}")
}

/// libpcap's DLT_RAW (raw IP) on Windows, Linux and macOS, which it reports instead of LINKTYPE_RAW
const DLT_RAW: pcap::Linktype = pcap::Linktype(12);

/// Every packet of a pcap capture has the same link type
fn link_type(linktype: pcap::Linktype) -> Result<LinkType> {
    use pcap::Linktype;

    match linktype {
        Linktype::ETHERNET => Ok(LinkType::Ethernet),
        Linktype::RAW | DLT_RAW | Linktype::IPV4 | Linktype::IPV6 => Ok(LinkType::Ip),
        Linktype::LINUX_SLL => Ok(LinkType::LinuxSll),
        Linktype::LINUX_SLL2 => Ok(LinkType::LinuxSll2),
        other => {
            let name = other.get_name().unwrap_or_else(|_| "unknown".to_string());
            Err(CaptureError::Device(Box::new(UnsupportedLinkType { name, id: other.0 })))
        }
    }
}

#[cfg(test)]
mod tests {
    use ::pcap::Linktype;

    use super::*;
    use crate::capture::datagram::tests::fragments;

    /// Writes a .pcap file with one packet to the temp folder and reads it back
    async fn read_file(name: &str, linktype: Linktype, packet: &[u8]) -> Result<Vec<Packet>> {
        let path = std::env::temp_dir().join(format!("reliquary-archiver-{}-{name}.pcap", std::process::id()));

        let mut file = Vec::new();
        file.extend_from_slice(&0xA1B2C3D4u32.to_le_bytes());
        file.extend_from_slice(&[2, 0, 4, 0]); // version
        file.extend_from_slice(&[0; 8]); // time zone, accuracy
        file.extend_from_slice(&65535u32.to_le_bytes()); // longest packet
        file.extend_from_slice(&linktype.0.to_le_bytes());
        file.extend_from_slice(&[0; 8]); // timestamp
        file.extend_from_slice(&(packet.len() as u32).to_le_bytes()); // captured length
        file.extend_from_slice(&(packet.len() as u32).to_le_bytes()); // original length
        file.extend_from_slice(packet);
        std::fs::write(&path, file).unwrap();

        let packets = Box::new(PcapFileSource::new(path.clone())).open();
        let packets = match packets {
            Ok(packets) => Ok(packets.map(|packet| packet.unwrap()).collect().await),
            Err(e) => Err(e),
        };
        std::fs::remove_file(&path).unwrap();
        packets
    }

    fn raw_ip_packet(port: u16) -> Vec<u8> {
        let mut packet = Vec::new();
        etherparse::PacketBuilder::ipv4([10, 0, 0, 1], [10, 0, 0, 2], 64)
            .udp(port, 50000)
            .write(&mut packet, b"payload")
            .unwrap();
        packet
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs Npcap, which CI doesn't have")]
    async fn files_without_a_link_layer_are_read() {
        for port in PORTS {
            let packet = raw_ip_packet(port);
            let packets = read_file(&format!("raw-{port}"), Linktype::RAW, &packet).await.unwrap();
            assert_eq!(packets.len(), 1);
            assert_eq!(packets[0].link, LinkType::Ip);
            assert_eq!(packets[0].data, packet);
        }
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs Npcap, which CI doesn't have")]
    async fn other_traffic_is_filtered_out() {
        let packets = read_file("other", Linktype::RAW, &raw_ip_packet(443)).await.unwrap();
        assert!(packets.is_empty());
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs Npcap, which CI doesn't have")]
    async fn every_fragment_is_let_through() {
        for ipv6 in [false, true] {
            for (i, fragment) in fragments(ipv6, 1, PORTS[0], &[0; 100], 48).iter().enumerate() {
                let packets = read_file(&format!("fragment-{ipv6}-{i}"), Linktype::RAW, fragment).await.unwrap();
                assert_eq!(packets.len(), 1, "IPv6: {ipv6}, fragment {i}");
            }
        }
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs Npcap, which CI doesn't have")]
    async fn linux_cooked_files_are_read() {
        let ip = raw_ip_packet(PORTS[0]);
        // Only what the filter looks at is filled in, which is the EtherType
        let sll = [&[0; 14], &[8, 0][..], &ip].concat();
        let sll2 = [&[8, 0], &[0; 18][..], &ip].concat();

        for (linktype, link, packet) in [
            (Linktype::LINUX_SLL, LinkType::LinuxSll, sll),
            (Linktype::LINUX_SLL2, LinkType::LinuxSll2, sll2),
        ] {
            let packets = read_file(&format!("cooked-{}", linktype.0), linktype, &packet).await.unwrap();
            assert_eq!(packets.len(), 1);
            assert_eq!(packets[0].link, link);
        }
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs Npcap, which CI doesn't have")]
    async fn files_with_an_unsupported_link_type_are_rejected() {
        let Err(e) = read_file("null", Linktype::NULL, &[0; 40]).await else {
            panic!("the file was opened");
        };
        assert_eq!(e.to_string(), "could not open capture source: unsupported link type NULL (0)");
    }

    #[test]
    fn link_types_of_live_captures_are_recognized() {
        assert_eq!(link_type(Linktype::ETHERNET).unwrap(), LinkType::Ethernet);
        // What Npcap reports for mobile broadband modems
        assert_eq!(link_type(DLT_RAW).unwrap(), LinkType::Ip);
    }
}
