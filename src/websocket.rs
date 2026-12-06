use std::error::Error;
use std::fmt::{self, Display};
use std::io;
use std::io::ErrorKind;
use std::sync::Arc;

use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Multipart, Path};
use axum::http::{Response, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{BoxError, Extension, Json, Router};
use futures::io::Cursor;
use futures::lock::Mutex;
use futures::sink::SinkExt;
use futures::stream::{SplitSink, StreamExt};
use futures::{AsyncReadExt, TryStreamExt};
use jiff::Timestamp;
use reliquary_archiver::export::fribbels::{CaptureEvent, OptimizerEvent};
use serde::Serialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{RwLock, broadcast, watch};
use tokio::task::AbortHandle;
use tracing::{debug, error, info, warn};

use crate::accounts::{Captured, MultiAccountManager};
use crate::warps::service::Command::{ImportCsv, ImportSrs};
use crate::warps::service::{WarpService, export_csv_from_pulls, summary};

/// Why the server could not start
#[derive(Debug, Clone)]
pub enum ServerError {
    /// Something else listens on the port. Only the GUI reads it, the CLI knows its one port
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    PortInUse(u16),
    Other(String),
}

impl Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServerError::PortInUse(_) => {
                f.write_str("Address already in use, please close any other instances of the application or try another address")
            }
            ServerError::Other(e) => f.write_str(e),
        }
    }
}

impl Error for ServerError {}

struct WebSocketServerState {
    manager: Arc<Mutex<MultiAccountManager>>,
    /// What the capture learns, as whoever runs it hands it on
    captures: broadcast::Sender<Captured>,
    selected_account_rx: watch::Receiver<Option<u32>>,
    /// How many clients are connected
    client_count: watch::Sender<usize>,
    #[cfg(feature = "warps")]
    warp_service: Option<Arc<RwLock<WarpService>>>,
}

impl WebSocketServerState {
    /// Sends the complete state of the account to the client, if there is one to send yet
    async fn send_initial_scan(&self, uid: u32, sender: &mut SplitSink<WebSocket, Message>) -> Result<(), Box<dyn Error>> {
        let export = match self.manager.lock().await.account_exporter(uid) {
            Some(exporter) if exporter.is_initialized() => exporter.export(),
            _ => None,
        };

        match export {
            Some(export) => send_serialized_message(sender, OptimizerEvent::InitialScan(&export)).await,
            None => Ok(()),
        }
    }

    /// Changes the client count by `change` and returns the new count
    fn count_clients(&self, change: isize) -> usize {
        let mut count = 0;
        self.client_count.send_modify(|clients| {
            *clients = clients.saturating_add_signed(change);
            count = *clients;
        });
        count
    }
}

#[cfg(feature = "gui")]
#[derive(Clone)]
pub enum PortCommand {
    Open(u16),
    Close,
}

/// Serves on `port` for as long as the program runs, sending clients what's sent on `captures`
pub async fn start_websocket_server(
    port: u16,
    manager: Arc<Mutex<MultiAccountManager>>,
    captures: broadcast::Sender<Captured>,
    selected_account_rx: watch::Receiver<Option<u32>>,
    #[cfg(feature = "warps")] warp_service: Option<Arc<RwLock<WarpService>>>,
) -> Result<(), ServerError> {
    let state = Arc::new(WebSocketServerState {
        manager,
        captures,
        selected_account_rx,
        client_count: watch::channel(0).0,
        #[cfg(feature = "warps")]
        warp_service,
    });

    serve(port, &state).await.map(|_| ())
}

/// Serves on the port `commands` asked for last, until it asks to close.
///
/// Returns the ports the server opens (or why it couldn't), and how many clients are connected.
/// A server that runs keeps running when it can't move to another port.
#[cfg(feature = "gui")]
pub fn start_dynamic_websocket_server(
    mut commands: tokio_stream::wrappers::WatchStream<PortCommand>,
    manager: Arc<Mutex<MultiAccountManager>>,
    captures: broadcast::Sender<Captured>,
    selected_account_rx: watch::Receiver<Option<u32>>,
) -> (
    impl futures::Stream<Item = Result<u16, ServerError>>,
    impl futures::Stream<Item = usize>,
) {
    use tokio_stream::wrappers::WatchStream;

    let (client_count, client_count_rx) = watch::channel(0);
    let (port_tx, port_rx) = watch::channel::<Result<u16, ServerError>>(Ok(0));

    let state = Arc::new(WebSocketServerState {
        manager,
        captures,
        selected_account_rx,
        client_count,
    });

    tokio::spawn(async move {
        let mut running: Option<(u16, AbortHandle)> = None;

        while let Some(command) = commands.next().await {
            match command {
                PortCommand::Close => stop(&mut running),
                PortCommand::Open(port) => match serve(port, &state).await {
                    Ok(server) => {
                        stop(&mut running);
                        port_tx.send(Ok(server.0)).ok();
                        running = Some(server);
                    }
                    Err(e) => {
                        port_tx.send(Err(e)).ok();
                    }
                },
            }
        }
    });

    // The port channel starts out with a placeholder, only report the ports the server actually runs on
    (WatchStream::from_changes(port_rx), WatchStream::new(client_count_rx))
}

#[cfg(feature = "gui")]
fn stop(running: &mut Option<(u16, AbortHandle)>) {
    if let Some((port, handle)) = running.take() {
        info!("Terminating WebSocket server on 0.0.0.0:{}", port);
        handle.abort();
    }
}

/// Starts serving on `port` (any free one for 0). Returns the port and what stops the server.
async fn serve(port: u16, state: &Arc<WebSocketServerState>) -> Result<(u16, AbortHandle), ServerError> {
    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));

    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => ServerError::PortInUse(port),
        _ => ServerError::Other(e.to_string()),
    })?;
    let local_addr = listener.local_addr().map_err(|e| ServerError::Other(e.to_string()))?;

    let service = Router::new().route("/", get((StatusCode::OK, "OK")));
    #[cfg(feature = "warps")]
    let service = service
        .route("/accounts/{uid}/pulls", post(pulls_upload_handler))
        .route("/accounts/{uid}/pulls/csv", get(pulls_download_handler))
        .route("/accounts/{uid}/summary", get(summary_download_handler));
    let service = service
        .route("/ws", get(ws_handler))
        .layer(Extension(state.clone()))
        .into_make_service();

    let task = tokio::spawn(async move {
        info!("Starting WebSocket server on {}", local_addr);
        if let Err(e) = axum::serve(listener, service).await {
            error!("WebSocket server on {} stopped: {}", local_addr, e);
        }
    });

    Ok((local_addr.port(), task.abort_handle()))
}

async fn ws_handler(ws: WebSocketUpgrade, Extension(state): Extension<Arc<WebSocketServerState>>) -> axum::response::Response {
    ws.on_upgrade(|socket| handle_socket(socket, state))
}

#[cfg(feature = "warps")]
async fn pulls_upload_handler(
    Path(uid): Path<u32>,
    Extension(state): Extension<Arc<WebSocketServerState>>,
    mut multipart: Multipart,
) -> impl axum::response::IntoResponse {
    let Some(service) = &state.warp_service else { todo!() };
    let service = service.write().await;

    let mut uploading = false;
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Err(err) => {
                return (StatusCode::BAD_REQUEST, format!("error while reading multipart body: {}", err));
            }
            Ok(None) => break,
        };
        let Some(name) = field.file_name() else { continue };
        #[allow(clippy::upper_case_acronyms)]
        enum FileType {
            CSV,
            SRS,
        }
        use FileType::*;
        let t = if name.ends_with(".csv") {
            CSV
        } else if name.starts_with("starrailstation-backup_") && name.ends_with(".dat") {
            SRS
        } else {
            debug!("Unknown file {} to import", name);
            return (
                StatusCode::BAD_REQUEST,
                ".csv file or starrailstation-backup_YYYY-MM-DD.dat file".to_string(),
            );
        };
        let mut read = field
            .map_err(|e| std::io::Error::new(ErrorKind::Other, BoxError::from(e)))
            .into_async_read();
        let mut v = vec![];
        read.read_to_end(&mut v).await.unwrap();

        match t {
            CSV => service.send(ImportCsv { uid, path: v }),
            SRS => service.send(ImportSrs {
                uid,
                path: v,
                profile: None,
            }),
        };
        uploading = true;
    }
    if uploading {
        (StatusCode::CREATED, "Uploading...".to_string())
    } else {
        (
            StatusCode::BAD_REQUEST,
            ".csv file or starrailstation-backup_YYYY-MM-DD.dat file".to_string(),
        )
    }
}

#[cfg(feature = "warps")]
async fn pulls_download_handler(
    Path(uid): Path<u32>,
    Extension(state): Extension<Arc<WebSocketServerState>>,
) -> impl axum::response::IntoResponse {
    let Some(service) = &state.warp_service else { todo!() };
    let service = service.read().await;
    let guard_store = service.store.clone();
    let mut pulls = match guard_store.lock().await.pulls(uid) {
        Ok(pulls) => pulls,
        Err(e) => {
            return Response::builder().status(StatusCode::BAD_REQUEST).body(e.to_string()).unwrap();
        }
    };
    let mut str = Cursor::new(vec![]);
    export_csv_from_pulls(guard_store, &mut str, uid, &mut pulls)
        .await
        .expect("TODO: panic message");
    Response::builder()
        .header("Content-Type", "text/csv")
        .body(String::from_utf8(str.into_inner()).unwrap())
        .unwrap()
}

#[cfg(feature = "warps")]
async fn summary_download_handler(
    Path(uid): Path<u32>,
    Extension(state): Extension<Arc<WebSocketServerState>>,
) -> axum::response::Response {
    let Some(service) = &state.warp_service else { todo!() };
    let service = service.read().await;
    let guard = service.store.lock().await;
    match summary(&guard, uid, Timestamp::now()) {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

async fn send_serialized_message<T: Serialize>(sender: &mut SplitSink<WebSocket, Message>, message: T) -> Result<(), Box<dyn Error>> {
    let message = serde_json::to_string(&message)?;
    sender.send(Message::Text(Utf8Bytes::from(message))).await?;

    Ok(())
}

async fn handle_socket(socket: WebSocket, state: Arc<WebSocketServerState>) {
    let client_count = state.count_clients(1);
    info!("New client connected, total clients: {}", client_count);

    let (mut sender, mut receiver) = socket.split();

    let mut captures = state.captures.subscribe();
    let mut account_rx = state.selected_account_rx.clone();

    // Sync with GUI's current selection
    let mut selected_uid = *account_rx.borrow();

    // Send initial state if an account is already selected
    if let Some(uid) = selected_uid
        && let Err(e) = state.send_initial_scan(uid, &mut sender).await
    {
        warn!("Failed to send initial state: {}", e);
    }

    // Main loop: filter events by selected account and track GUI selection changes
    loop {
        tokio::select! {
            // Events from manager
            captured = captures.recv() => {
                match captured {
                    Ok(Captured { uid, event, live }) => {
                        // Only the selected account's, and nothing before its initial scan, which has
                        // it all
                        let sent = Some(uid) == selected_uid && (live || matches!(event, CaptureEvent::Initialized(_)));
                        if let Some(message) = OptimizerEvent::project(&event).filter(|_| sent)
                            && let Err(e) = send_serialized_message(&mut sender, message).await
                        {
                            warn!("Failed to send event to client: {}", e);
                            break;
                        }
                    }
                    // The client missed updates, the whole state brings it up to date again
                    Err(RecvError::Lagged(skipped)) => {
                        warn!(skipped, "WebSocket client fell behind, sending the whole state again");
                        if let Some(uid) = selected_uid
                            && let Err(e) = state.send_initial_scan(uid, &mut sender).await
                        {
                            warn!("Failed to send initial state after falling behind: {}", e);
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            // GUI selection changed
            result = account_rx.changed() => {
                if result.is_err() {
                    break;
                }
                let new_uid = *account_rx.borrow_and_update();
                if new_uid != selected_uid {
                    selected_uid = new_uid;
                    info!("WebSocket switched to account {:?}", selected_uid);

                    // Send initial state for newly selected account
                    if let Some(uid) = selected_uid
                        && let Err(e) = state.send_initial_scan(uid, &mut sender).await
                    {
                        warn!("Failed to send initial state after selection: {}", e);
                        break;
                    }
                }
            }
            // Client messages (for future account selection or keepalive)
            msg = receiver.next() => {
                if msg.is_none() {
                    // Client disconnected
                    info!("WebSocket client disconnected");
                    break;
                }
            }
        }
    }

    let client_count = state.count_clients(-1);
    info!("Client disconnected, total clients: {}", client_count);
}
