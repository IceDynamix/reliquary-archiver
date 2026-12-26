//! Headless mode: capture until the export is complete, then write it to a file.

use std::error::Error;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::lock::Mutex;
use futures::{FutureExt, StreamExt, future, select};
#[cfg(feature = "stream")]
use reliquary_archiver::export::fribbels::CaptureEvent;
use reliquary_archiver::export::fribbels::Export;
use tokio::pin;
use tracing::{error, info, instrument, warn};

use crate::Args;
use crate::accounts::MultiAccountManager;
use crate::capture::{Replay, SourceSpec, Tap};
use crate::session::{CaptureSession, SessionEvent};
#[cfg(feature = "warps")]
use crate::warps::service::{Command as WarpCommand, Tone, Update, WarpService};

pub async fn run(args: Args, source: SourceSpec) {
    match capture(&args, &source).await {
        Some(export) => write_output(args.output, &export),
        None => warn!("{}", crate::i18n::t("skipped writing output")),
    }

    if let Some(log_path) = args.log_path {
        info!("{}", crate::i18n::t!("wrote logs to {path}", path = log_path.display()));
    }
}

impl TryFrom<&Args> for SourceSpec {
    type Error = &'static str;

    fn try_from(args: &Args) -> Result<Self, Self::Error> {
        #[cfg(feature = "pcap")]
        if let Some(path) = &args.pcap {
            // A pipe's packets arrive as they're written, so it's tapped rather than replayed
            if crate::capture::pipe::is_pipe(path) {
                return Ok(SourceSpec::Taps(vec![Tap::PcapPipe(path.clone())]));
            }

            return Ok(Replay::Pcap(path.clone()).into());
        }

        #[cfg(feature = "pktmon")]
        if let Some(path) = &args.etl {
            return Ok(Replay::Etl(path.clone()).into());
        }

        Ok(SourceSpec::Taps(Tap::available()))
    }
}

#[instrument(skip_all)]
async fn capture(args: &Args, source: &SourceSpec) -> Option<Export> {
    let manager = Arc::new(Mutex::new(MultiAccountManager::new()));

    // Recorded captures are read from start to end, streaming only makes sense for live traffic
    // The account the WebSocket clients follow, and what the capture learns, for the server to send
    #[cfg(feature = "stream")]
    let stream = if args.stream && source.is_tap() {
        let (selected_tx, selected_rx) = tokio::sync::watch::channel::<Option<u32>>(None);
        let captures = tokio::sync::broadcast::channel(100).0;

        info!(
            "{}",
            crate::i18n::t!("WebSocket server starting on port {port}…", port = args.websocket_port)
        );
        let server = crate::websocket::start_websocket_server(args.websocket_port, manager.clone(), captures.clone(), selected_rx);
        if let Err(e) = server.await {
            error!(
                "{}",
                crate::i18n::t!(
                    "Could not start the WebSocket server on port {port}: {error}",
                    port = args.websocket_port,
                    error = e
                )
            );
            return None;
        }

        Some((selected_tx, captures))
    } else {
        None
    };

    #[cfg(feature = "stream")]
    let streaming = stream.is_some();

    #[cfg(not(feature = "stream"))]
    let streaming = false;

    let mut packets = match source.open() {
        Ok(packets) => packets.fuse(),
        Err(e) => {
            error!("{}", crate::i18n::t!("Cannot start capturing: {error}", error = e));
            return None;
        }
    };

    let timeout = if !source.is_tap() {
        None
    } else if streaming {
        info!("{}", crate::i18n::t("WebSocket streaming enabled - capture will run until manually stopped"));
        None
    } else {
        info!("{}", crate::i18n::t!("listening with a timeout of {seconds} seconds…", seconds = args.timeout));
        Some(Duration::from_secs(args.timeout))
    };

    if source.is_tap() {
        info!(
            "{}",
            crate::i18n::t("instructions: go to main menu screen and go to the \"Click to Start\" screen")
        );
    }

    pin!(
        let timeout_future = maybe_timeout(timeout).fuse();
    );

    // Warps are kept from live traffic only: a recording's pulls would be kept as made now
    #[cfg(feature = "warps")]
    let warps = source.is_tap().then(|| {
        WarpService::start(
            &tokio::runtime::Handle::current(),
            crate::warps::store::default_path(),
            log_warp_update,
        )
    });

    let mut session = CaptureSession::new(manager, true);

    'recv: loop {
        let packet = select! {
            packet = packets.next() => match packet {
                Some(Ok(packet)) => packet,
                // A tap reopens itself after an error, a recording can't be read any further
                Some(Err(e)) if source.is_tap() => {
                    warn!(%e);
                    continue 'recv;
                }
                Some(Err(e)) => {
                    warn!(%e);
                    break 'recv;
                }
                None => break 'recv,
            },

            _ = timeout_future => break 'recv,
        };

        for event in session.handle_packet(packet).await {
            match event {
                SessionEvent::Capture(captured) => {
                    #[cfg(feature = "warps")]
                    if let Some(warps) = &warps {
                        warps.send(WarpCommand::Capture(captured.clone()));
                    }

                    #[cfg(feature = "stream")]
                    if let Some((selected, captures)) = &stream {
                        if matches!(captured.event, CaptureEvent::LoggedIn) {
                            selected.send(Some(captured.uid)).ok();
                            info!(
                                uid = captured.uid,
                                "{}",
                                crate::i18n::t("Auto-selected account for WebSocket streaming")
                            );
                        }
                        captures.send(captured).ok();
                    }

                    #[cfg(not(feature = "stream"))]
                    let _ = captured;
                }
                SessionEvent::LoginFinished if !streaming => {
                    info!("{}", crate::i18n::t("detected login end, assume initialization is finished"));
                    break 'recv;
                }
                SessionEvent::DecryptionKeyMissing => {
                    warn!(
                        "{}",
                        crate::i18n::t(
                            "This game version is not supported yet. It usually takes a few days for Reliquary Archiver to get updated for new versions. Please try again at a later point."
                        )
                    );
                    break 'recv;
                }
                _ => {}
            }
        }

        // Check if initialized for early exit in non-streaming mode
        if !streaming && session.is_initialized().await {
            info!("{}", crate::i18n::t("retrieved all relevant packets, stop listening"));
            break 'recv;
        }
    }

    // What the capture saw last, a pull or an authkey and the sync it starts, is kept before exiting
    #[cfg(feature = "warps")]
    if let Some(warps) = &warps {
        warps.finish().await;
    }

    session.export().await
}

/// Headless, what the warp service has to say goes to the log
#[cfg(feature = "warps")]
fn log_warp_update(update: Update) {
    match update {
        Update::Unavailable(why) => warn!("{}", crate::i18n::t!("not keeping warps: {why}", why = why)),
        Update::Notice(notice) => {
            let title = notice.title();
            let detail = notice.detail().map(|detail| format!(": {detail}")).unwrap_or_default();
            match notice.tone() {
                Tone::Info => info!("{title}{detail}"),
                Tone::Error => warn!("{title}{detail}"),
            }
        }
        Update::Busy { what: Some(what), .. } => tracing::debug!("{what}"),
        _ => {}
    }
}

async fn maybe_timeout(timeout: Option<Duration>) {
    if let Some(timeout) = timeout {
        tokio::time::sleep(timeout).await;
    } else {
        future::pending::<()>().await;
    }
}

fn write_output(output: Option<PathBuf>, export: &Export) {
    let default_name = jiff::ZonedDateTime::now()
        .strftime("archive_output-%Y-%m-%dT%H-%M-%S.json")
        .to_string();
    let mut output_file = output.unwrap_or_else(|| PathBuf::from(&default_name));

    info!("{}", crate::i18n::t("exporting collected data"));
    loop {
        match write_json(&output_file, export) {
            Ok(()) => {
                let written_to = output_file.canonicalize().unwrap_or(output_file);
                info!("{}", crate::i18n::t!("wrote output to {path}", path = written_to.display()));
                return;
            }
            Err(e) => {
                error!(
                    "{}",
                    crate::i18n::t!(
                        "Failed to write to {path}: {error}",
                        path = output_file.display(),
                        error = e
                    )
                );

                match pick_alternative_path(&default_name) {
                    Some(new_path) => output_file = new_path,
                    None => {
                        error!("{}", crate::i18n::t("No alternative path selected, aborting write"));
                        return;
                    }
                }
            }
        }
    }
}

fn write_json(path: &Path, export: &Export) -> Result<(), Box<dyn Error>> {
    let file = File::create(path)?;
    serde_json::to_writer_pretty(&file, export)?;
    Ok(())
}

#[cfg(all(windows, feature = "gui"))]
fn pick_alternative_path(file_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(crate::i18n::t("Select output file location"))
        .set_file_name(file_name)
        .add_filter(crate::i18n::t("JSON files"), &["json"])
        .save_file()
}

#[cfg(not(all(windows, feature = "gui")))]
fn pick_alternative_path(_file_name: &str) -> Option<PathBuf> {
    None
}
