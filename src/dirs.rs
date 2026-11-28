//! Where the app keeps its files, and writing them safely.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

const APP: &str = "reliquary-archiver";

#[cfg(not(windows))]
fn home(rest: &[&str]) -> Option<PathBuf> {
    let mut path = PathBuf::from(std::env::var_os("HOME")?);
    path.extend(rest);
    Some(path)
}

/// An XDG folder from its variable, or its default under the home folder
#[cfg(not(any(windows, target_os = "macos")))]
fn xdg(var: &str, default: &[&str]) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home(default))
}

#[cfg(windows)]
fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

fn absolute(path: Option<PathBuf>) -> Option<PathBuf> {
    path.filter(|path| path.is_absolute())
}

/// The settings: the local app data folder on Windows, Application Support on macOS, the XDG
/// config folder elsewhere
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn config_dir() -> Option<PathBuf> {
    let base = cfg_select! {
        windows => local_app_data(),
        target_os = "macos" => home(&["Library", "Application Support"]),
        _ => xdg("XDG_CONFIG_HOME", &[".config"]),
    };
    absolute(base).map(|path| path.join(APP))
}

/// The folder [`data_dir`] gives instead of its own, when one was given
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the app's data in `dir` instead of the usual folder, for this run. A relative path is
/// taken from the working directory. Only the first call counts
#[cfg_attr(not(feature = "warps"), allow(dead_code))]
pub fn set_data_dir(dir: &Path) -> io::Result<()> {
    let dir = std::path::absolute(dir)?;
    let _ = DATA_DIR.set(dir);
    Ok(())
}

/// The warp database: the folder [`set_data_dir`] was given, otherwise the local app data folder
/// on Windows, Application Support on macOS, the XDG data folder elsewhere
#[cfg_attr(not(feature = "warps"), allow(dead_code))]
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = DATA_DIR.get() {
        return Some(dir.clone());
    }
    let base = if cfg!(windows) {
        local_app_data()
    } else if cfg!(target_os = "macos") {
        home(&["Library", "Application Support"])
    } else {
        xdg("XDG_DATA_HOME", &[".local", "share"])
    };
    absolute(base).map(|path| path.join(APP))
}

/// What can be fetched or made again (downloads, scaled backgrounds): under the local app data
/// folder on Windows, Caches on macOS, the XDG cache folder elsewhere
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn cache_dir() -> Option<PathBuf> {
    let base = cfg_select! {
        windows => local_app_data().map(|dir| dir.join(APP).join("Cache")),
        target_os = "macos" => home(&["Library", "Caches", APP]),
        _ => xdg("XDG_CACHE_HOME", &[".cache"]).map(|dir| dir.join(APP)),
    };
    absolute(base)
}

/// How long a cached file is kept without being used
const CACHE_UNUSED_FOR: Duration = Duration::from_secs(30 * 24 * 3600);

/// Deletes the cached files that haven't been used for a month, and the folders that leaves
/// empty. A file counts as used when it was written or [`touch`]ed, access times often aren't kept
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn prune_cache() {
    let (Some(dir), Some(cutoff)) = (cache_dir(), SystemTime::now().checked_sub(CACHE_UNUSED_FOR)) else {
        return;
    };
    prune(&dir, cutoff);
}

fn prune(dir: &Path, cutoff: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let (path, Ok(kind)) = (entry.path(), entry.file_type()) else {
            continue;
        };
        if kind.is_dir() {
            prune(&path, cutoff);
            // Only goes when it's empty
            let _ = std::fs::remove_dir(&path);
        } else if kind.is_file() && entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at < cutoff) {
            match std::fs::remove_file(&path) {
                Ok(()) => tracing::debug!(path = %path.display(), "removed an unused cached file"),
                Err(e) => tracing::debug!(path = %path.display(), %e, "couldn't remove an unused cached file"),
            }
        }
    }
}

/// Marks a cached file as used now, so [`prune_cache`] keeps it
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn touch(path: &Path) {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Writes the file beside where it goes and moves it in place, so a crash halfway never leaves a
/// half written file to be read: it's on disk before it's moved, so a power cut doesn't either. The
/// temporary name has the process id, so two running copies don't write to the same one
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn write_atomic(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    // Windows only flushes a file opened for writing, and denies access otherwise. Only the data
    // has to be on disk before the rename, not the times
    let written = write(&temp)
        .and_then(|()| std::fs::OpenOptions::new().write(true).open(&temp)?.sync_data())
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}
