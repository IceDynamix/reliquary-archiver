use std::sync::Arc;

use futures::channel::mpsc;
use futures::lock::Mutex;
use futures::sink::SinkExt;
use futures::{Stream, StreamExt, stream};
use tracing::{error, info, instrument, warn};

use crate::accounts::MultiAccountManager;
use crate::capture::{CaptureError, Tap, open_taps};
use crate::session::{CaptureSession, SessionEvent};

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    /// A packet of the game arrived from the network
    PacketReceived,
    /// The capture couldn't be opened or broke down. It keeps retrying, a packet arriving means it works again
    CaptureFailed(Arc<CaptureError>),
    /// What the capture session made of a packet, including what it learned about accounts
    Session(SessionEvent),
}

/// A [`Stream`] of what `f` sends to the [`mpsc::Sender`] it's given, while it runs
fn stream_channel<T>(size: usize, f: impl AsyncFnOnce(mpsc::Sender<T>)) -> impl Stream<Item = T> {
    let (sender, receiver) = mpsc::channel(size);

    let runner = stream::once(f(sender)).filter_map(|_| async { None });

    stream::select(receiver, runner)
}

#[instrument(skip_all)]
pub fn archiver_worker(manager: Arc<Mutex<MultiAccountManager>>, taps: Vec<Tap>) -> impl Stream<Item = WorkerEvent> {
    stream_channel(100, |output: mpsc::Sender<WorkerEvent>| async move {
        let capture = tokio::spawn(tap_capture(manager, output, taps));
        // Without this a panic would end the capture silently while the window stays open
        if capture.await.is_err_and(|e| e.is_panic()) {
            error!("the packet capture panicked and has stopped, please restart the application");
        }
    })
}

/// Captures from `taps` until the window stops listening on `output`
#[instrument(skip_all)]
async fn tap_capture(manager: Arc<Mutex<MultiAccountManager>>, mut output: mpsc::Sender<WorkerEvent>, taps: Vec<Tap>) {
    // The GUI keeps capturing for as long as it runs, a single bad packet shouldn't cost it a network interface
    let mut session = CaptureSession::new(manager, false);

    // Taps reopen themselves whenever they fail, so this only ends if they're all done for good
    let mut packets = open_taps(&taps);

    info!("instructions: go to main menu screen and go to the \"Click to Start\" screen");

    while let Some(packet) = packets.next().await {
        let packet = match packet {
            Ok(packet) => packet,
            Err(e) => {
                warn!(%e);
                if output.send(WorkerEvent::CaptureFailed(Arc::new(e))).await.is_err() {
                    return;
                }
                continue;
            }
        };

        let events = session.handle_packet(packet).await;
        // Fragments of other traffic get through the capture filter, and don't lead to any events
        if !events.is_empty() && output.send(WorkerEvent::PacketReceived).await.is_err() {
            return;
        }
        for event in events {
            if output.send(WorkerEvent::Session(event)).await.is_err() {
                return;
            }
        }
    }
}
