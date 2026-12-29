//! The window's way to the rest of the app: the account manager, the WebSocket server, the settings
//! file and the updater.
//!
//! Each call starts its work on the tokio runtime and returns at once. When the work is done its
//! result is handed back to the UI thread through the [`AppHandle`], so the window never waits.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::lock::Mutex;
use reliquary_archiver::export::fribbels::Export;
use rune::{AppHandle, FileDialogOptions};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tracing::{error, info, warn};

use super::settings::{Settings, SettingsFile};
use super::state::{NewVersion, RegistryError, Ui};
use crate::accounts::MultiAccountManager;
use crate::capture::{Replay, Tap};
use crate::i18n::{Intl, format_message};
use crate::warps::service::{Command as WarpCommand, WarpService};
use crate::websocket::PortCommand;

pub struct Services {
    rt: Handle,
    app: AppHandle<Ui>,
    manager: Arc<Mutex<MultiAccountManager>>,
    selected_tx: watch::Sender<Option<u32>>,
    port_tx: watch::Sender<PortCommand>,
    settings_file: SettingsFile,
    /// Updates were turned off from the command line
    no_update: bool,
    /// The system tray icon
    pub(super) tray: Option<super::AppTray>,
    /// The warp database
    warps: WarpService,
}

/// What [`Services::start`] starts from, besides the window
pub struct Start {
    pub rt: Handle,
    /// Where packets are captured from
    pub taps: Vec<Tap>,
    pub settings_file: SettingsFile,
    /// The port the WebSocket server opens first
    pub ws_port: u16,
    /// The system tray icon
    pub tray: Option<super::AppTray>,
    /// Capturing needs administrator rights the app doesn't have, so it won't start
    pub needs_admin: bool,
    /// Updates were turned off from the command line
    pub no_update: bool,
}

/// Tells the window what looking for a new version found
#[cfg(any(windows, target_os = "linux"))]
fn update_checked(app: &AppHandle<Ui>, result: Result<Option<NewVersion>, Box<dyn std::error::Error + Send + Sync>>) {
    let result = result.map_err(|e| e.to_string());
    match &result {
        Ok(Some(new)) => info!(new.version, "update available"),
        Ok(None) => info!("already up-to-date"),
        Err(e) => error!(%e, "failed to check for updates"),
    }
    app.update(move |s, _| s.update_checked(result));
}

/// The Save dialog for an export
pub fn export_dialog(intl: &Intl) -> FileDialogOptions {
    FileDialogOptions {
        title: format_message!(
            intl,
            id: "dialog.save-export",
            default_message: "Save export",
            description: "Title of the system's dialog for saving a file. The export is a file with the account's data. \"Save\" is an instruction",
        ),
        file_name: Some(
            jiff::ZonedDateTime::now()
                .strftime("archive_output-%Y-%m-%dT%H-%M-%S.json")
                .to_string(),
        ),
        ..Default::default()
    }
    .filter(format_message!(
        intl,
        id: "dialog.files.json",
        default_message: "JSON files",
        description: "A file type, in the list of file types of the system's dialog for saving a file",
    ), &[
        "json",
    ])
}

/// The Open dialog for a capture file
pub fn capture_file_dialog(intl: &Intl) -> FileDialogOptions {
    FileDialogOptions {
        title: format_message!(
            intl,
            id: "dialog.open-capture",
            default_message: "Open capture file",
            description: "Title of the system's dialog for opening a file. A capture file is a recording of network traffic",
        ),
        ..Default::default()
    }
    .filter(
        format_message!(
            intl,
            id: "dialog.files.captures",
            default_message: "Packet captures",
            description: "A file type, in the list of file types of the system's dialog for opening a file. They are recordings of network traffic",
        ),
        &Replay::file_extensions(),
    )
}

impl Services {
    /// Starts capturing, the WebSocket server and everything that feeds the window
    pub fn start(app: AppHandle<Ui>, start: Start) -> Services {
        let Start {
            rt,
            taps,
            settings_file,
            ws_port,
            tray,
            needs_admin,
            no_update,
        } = start;
        let manager = Arc::new(Mutex::new(MultiAccountManager::new()));
        let (selected_tx, selected_rx) = watch::channel(None);
        let warps = {
            let app = app.clone();
            WarpService::start(&rt, crate::warps::store::default_path(), move |update| {
                app.update(move |s, tx| s.warp_update(update, tx))
            })
        };
        let (port_tx, port_rx) = watch::channel(PortCommand::Open(ws_port));

        rt.spawn(settings_file.writer());
        // What the capture learns about accounts, for the WebSocket server to send its clients
        let captures = tokio::sync::broadcast::channel(100).0;
        rt.spawn(super::forward_server(
            app.clone(),
            manager.clone(),
            captures.clone(),
            port_rx,
            selected_rx,
        ));
        if needs_admin {
            warn!("not capturing, administrator rights are needed");
        } else {
            rt.spawn(super::forward_worker(app.clone(), manager.clone(), taps, captures, warps.clone()));
        }
        rt.spawn(super::forward_logs(app.clone()));

        Services {
            rt,
            app,
            manager,
            selected_tx,
            port_tx,
            settings_file,
            no_update: no_update || std::env::var("NO_SELF_UPDATE").is_ok_and(|v| v == "1"),
            tray,
            warps,
        }
    }

    pub fn save_settings(&self, settings: &Settings) {
        self.settings_file.save_if_changed(settings);
    }

    /// Saves the settings and writes them at once, for when the app is about to exit
    pub fn flush_settings(&self, settings: &Settings) {
        self.save_settings(settings);
        self.settings_file.flush();
    }

    /// Hands `command` to the warp database, and returns its job ([`crate::warps::service::Job`])
    pub fn warp_command(&self, command: WarpCommand) -> crate::warps::service::Job {
        self.warps.send(command)
    }

    pub fn select_account(&self, uid: u32) {
        self.selected_tx.send_replace(Some(uid));
    }

    pub fn open_port(&self, port: u16) {
        self.port_tx.send_replace(PortCommand::Open(port));
    }

    pub fn close_port(&self) {
        self.port_tx.send_replace(PortCommand::Close);
    }

    /// Exports the account's data as it is now to `path`
    pub fn save_export(&self, uid: u32, path: PathBuf) {
        let (manager, app) = (self.manager.clone(), self.app.clone());
        self.rt.spawn(async move {
            let export = manager.lock().await.account_exporter(uid).and_then(|exporter| exporter.export());
            match export {
                Some(export) => write_export(app, export, path).await,
                None => app.update(|s, tx| {
                    let title = format_message!(
                        &s.intl,
                        id: "export.incomplete.title",
                        default_message: "Couldn't export",
                        description: "Title of a notification: the file with the account's data couldn't be made. Under it: \"The account's data isn't complete yet\"",
                    );
                    let detail = format_message!(
                        &s.intl,
                        id: "export.incomplete.detail",
                        default_message: "The account's data isn't complete yet",
                        description: "Under \"Couldn't export\" in a notification. Some of the account's data hasn't come in from the game yet",
                    );
                    s.notify_error(title, detail, tx)
                }),
            }
        });
    }

    /// Writes an export that was read from a capture file
    pub fn save_file_export(&self, export: Export, path: PathBuf) {
        self.rt.spawn(write_export(self.app.clone(), export, path));
    }

    /// Reads a capture file, then asks where to save what was in it
    pub fn read_capture_file(&self, path: PathBuf) {
        let app = self.app.clone();
        let Some(replay) = Replay::for_path(path.clone()) else {
            let name = file_name(&path);
            app.update(move |s, tx| {
                s.reading_file = false;
                let title = format_message!(
                    &s.intl,
                    id: "file.unsupported.title",
                    default_message: "Can't read that file",
                    description: "Title of a notification, after the user opened a capture file, a recording of network traffic",
                );
                let detail = format_message!(
                    &s.intl,
                    id: "file.unsupported.detail",
                    default_message: "{name} isn't a capture file this version can read",
                    description: "Under \"Can't read that file\" in a notification. The name is a file name. A capture file is a recording of network traffic, and the version is this app's",
                    values: { name: name.as_str() },
                );
                s.notify_error(title, detail, tx);
            });
            return;
        };
        self.rt.spawn(async move {
            let export = crate::session::export_from_file(replay).await;
            app.update(move |s, tx| s.capture_file_read(export.map(Box::new), tx));
        });
    }

    pub fn save_logs(&self, path: PathBuf) {
        let app = self.app.clone();
        self.rt.spawn_blocking(move || {
            let text = crate::logging::lines().join("\n");
            let result = std::fs::write(&path, text);
            app.update(move |s, tx| match result {
                Ok(()) => {
                    let title = format_message!(
                        &s.intl,
                        id: "logs.saved.title",
                        default_message: "Saved logs",
                        description: "Title of a notification: the app's log was saved to a file",
                    );
                    s.notify_saved(title, path, tx)
                }
                Err(e) => {
                    let title = format_message!(
                        &s.intl,
                        id: "logs.save-failed.title",
                        default_message: "Couldn't save logs",
                        description: "Title of a notification: the app's log couldn't be saved to a file. The error from the system is under it",
                    );
                    s.notify_error(title, e.to_string(), tx)
                }
            });
        });
    }

    pub fn can_update(&self) -> bool {
        cfg!(any(windows, target_os = "linux")) && !self.no_update
    }

    pub fn check_for_update(&self) {
        #[cfg(windows)]
        {
            let app = self.app.clone();
            self.rt
                .spawn_blocking(move || update_checked(&app, crate::update::check_for_update()));
        }
        #[cfg(target_os = "linux")]
        {
            let app = self.app.clone();
            self.rt
                .spawn(async move { update_checked(&app, crate::update::check_for_update().await) });
        }
    }

    /// Installs `new`, the version that was found
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    pub fn install_update(&self, new: NewVersion) {
        #[cfg(target_os = "linux")]
        {
            let app = self.app.clone();
            self.rt.spawn(async move {
                let answer = crate::update::install().await;
                if let crate::rights::Answer::Failed(error) = &answer {
                    error!(%error, "failed to update");
                }
                app.update(move |s, tx| s.update_answered(new, answer, tx));
            });
        }
        #[cfg(windows)]
        {
            let app = self.app.clone();
            self.rt.spawn_blocking(move || {
                let error = match crate::update::update_noninteractive() {
                    Ok(true) => {
                        crate::update::skip_next_check();
                        app.update(|_, tx| tx.relaunch());
                        return;
                    }
                    Ok(false) => super::state::UpdateError::NoChanges,
                    Err(e) => super::state::UpdateError::Other(e.to_string()),
                };
                error!(?error, "failed to update");
                app.update(move |s, _| s.update_failed(error));
            });
        }
    }

    /// Adds or removes the app from the programs Windows starts on login
    pub fn set_run_on_start(&self, enabled: bool) -> Result<(), RegistryError> {
        #[cfg(windows)]
        return super::run_on_start::set_run_on_start(enabled).inspect_err(|error| warn!(?error, "failed to change run on startup"));
        // The setting is only there on Windows
        #[cfg(not(windows))]
        {
            let _ = enabled;
            Ok(())
        }
    }

    /// Asks for a password to allow capturing with
    #[cfg(target_os = "linux")]
    pub fn allow_capture(&self) {
        let app = self.app.clone();
        self.rt.spawn(async move {
            let answer = crate::rights::ask_to_capture().await;
            if let crate::rights::Answer::Failed(error) = &answer {
                error!(%error, "failed to allow capturing");
            }
            app.update(move |s, tx| s.capture_answered(answer, tx));
        });
    }

    /// Starts another instance with administrator rights. Returns whether it did: the user can say no
    pub fn start_as_admin(&self) -> bool {
        #[cfg(feature = "pktmon")]
        return crate::elevation::escalate_to_admin()
            .inspect_err(|e| error!(%e, "failed to restart as administrator"))
            .is_ok();
        #[cfg(not(feature = "pktmon"))]
        false
    }
}

/// Opens the folder holding `path`
pub fn reveal(path: &Path) {
    if let Some(folder) = path.parent()
        && let Err(e) = open::that(folder)
    {
        error!(%e, "failed to open folder");
    }
}

/// The file's name, for a notice
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

async fn write_export(app: AppHandle<Ui>, export: Export, path: PathBuf) {
    let result = tokio::task::spawn_blocking({
        let path = path.clone();
        move || -> Result<(), String> {
            let json = serde_json::to_string_pretty(&export).map_err(|e| e.to_string())?;
            std::fs::write(&path, json).map_err(|e| e.to_string())
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match &result {
        Ok(()) => info!("Saved export to {}", path.display()),
        Err(e) => error!(%e, "Failed to save export to {}", path.display()),
    }
    app.update(move |s, tx| match result {
        Ok(()) => {
            let title = format_message!(
                &s.intl,
                id: "export.saved.title",
                default_message: "Export saved",
                description: "Title of a notification: the file with the account's data was saved. \"Export\" is a noun",
            );
            s.notify_saved(title, path, tx)
        }
        Err(e) => {
            let title = format_message!(
                &s.intl,
                id: "export.save-failed.title",
                default_message: "Couldn't save the export",
                description: "Title of a notification: the file with the account's data couldn't be written. \"Export\" is a noun. The error from the system is under it",
            );
            s.notify_error(title, e, tx)
        }
    });
}
