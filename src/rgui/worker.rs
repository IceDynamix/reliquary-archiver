use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc;
use futures::lock::Mutex;
use futures::sink::SinkExt;
use futures::{Stream, StreamExt, stream};
use reliquary_archiver::export::fribbels::CaptureEvent;
use tokio::sync::broadcast;
use tracing::{error, info, instrument, warn};

use crate::accounts::{Captured, MultiAccountManager};
use crate::capture::Tap;
use crate::session::{CaptureSession, SessionEvent};

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    /// A packet arrived from the network
    PacketReceived,
    /// What the capture session made of a packet
    Session(SessionEvent),
    /// An account logged in
    AccountLoggedIn {
        uid: u32,
    },
    ExportEvent {
        uid: u32,
        event: CaptureEvent,
    },
}

/// Creates a new [`Stream`] that produces the items sent from a [`Future`]
/// to the [`mpsc::Sender`] provided to the closure.
///
/// This is a more ergonomic [`stream::unfold`], which allows you to go
/// from the "world of futures" to the "world of streams" by simply looping
/// and publishing to an async channel from inside a [`Future`].
pub fn stream_channel<T>(size: usize, f: impl AsyncFnOnce(mpsc::Sender<T>)) -> impl Stream<Item = T> {
    let (sender, receiver) = mpsc::channel(size);

    let runner = stream::once(f(sender)).filter_map(|_| async { None });

    stream::select(receiver, runner)
}

#[instrument(skip_all)]
pub fn archiver_worker(
    manager: Arc<Mutex<MultiAccountManager>>,
    tap: Tap,
    captures: broadcast::Sender<Captured>,
) -> impl Stream<Item = WorkerEvent> {
    stream_channel(100, |output: mpsc::Sender<WorkerEvent>| async move {
        let capture = tokio::spawn(tap_capture(manager, output, tap, captures));
        // Without this a panic would end the capture silently while the window stays open
        if capture.await.is_err_and(|e| e.is_panic()) {
            error!("the packet capture panicked and has stopped, please restart the application");
        }
    })
}

/// Captures from `tap`, handing what it learns about accounts to the window and to `captures`
#[instrument(skip_all)]
async fn tap_capture(
    manager: Arc<Mutex<MultiAccountManager>>,
    mut output: mpsc::Sender<WorkerEvent>,
    tap: Tap,
    captures: broadcast::Sender<Captured>,
) {
    // The GUI keeps capturing for as long as it runs, a single bad packet shouldn't cost it a network interface
    let mut session = CaptureSession::new(manager, false);

    // The tap reopens itself whenever it fails, so this only ends if the tap is done for good
    let mut packets = tap.open();

    info!("instructions: go to main menu screen and go to the \"Click to Start\" screen");

    while let Some(packet) = packets.next().await {
        let packet = match packet {
            Ok(packet) => packet,
            Err(e) => {
                warn!(%e);
                continue;
            }
        };

        output.send(WorkerEvent::PacketReceived).await.ok();

        for event in session.handle_packet(packet).await {
            let event = match event {
                SessionEvent::Capture(captured) => {
                    captures.send(captured.clone()).ok();
                    match captured.event {
                        CaptureEvent::LoggedIn => WorkerEvent::AccountLoggedIn { uid: captured.uid },
                        event => WorkerEvent::ExportEvent { uid: captured.uid, event },
                    }
                }
                event => WorkerEvent::Session(event),
            };
            output.send(event).await.ok();
        }
    }
}
