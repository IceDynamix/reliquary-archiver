//! The program's own file on Linux, which an update can replace while the program runs

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static PATH: LazyLock<Option<PathBuf>> = LazyLock::new(|| std::env::current_exe().ok());

/// Where the program's file is. First called at the start: once the file is replaced, Linux adds
/// " (deleted)" to what it says the path is
pub fn path() -> Option<&'static Path> {
    PATH.as_deref()
}

/// Whether there's another file now where the program was started from
#[cfg(feature = "gui")]
pub fn is_replaced() -> bool {
    use std::os::unix::fs::MetadataExt;

    // Leads to the file that's running, even when it's deleted
    let running = std::fs::metadata("/proc/self/exe");
    let installed = path().map(std::fs::metadata);
    matches!((running, installed), (Ok(a), Some(Ok(b))) if (a.dev(), a.ino()) != (b.dev(), b.ino()))
}

/// Why the program restarts
#[cfg(feature = "gui")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// It was allowed to capture
    Allowed,
    /// There's a new version in its place
    Updated,
}

/// Becomes what's at [`path`] now, with the same arguments. Only returns if that didn't work
#[cfg(feature = "gui")]
pub fn restart(why: Restart) {
    use std::os::unix::process::CommandExt;

    let Some(path) = path() else { return };
    let mut command = std::process::Command::new(path);
    command.args(std::env::args_os().skip(1));
    if why == Restart::Updated {
        // A release that isn't the version it's tagged as would otherwise update over and over
        command.env("NO_SELF_UPDATE", "1");
    }
    let error = command.exec();
    tracing::error!(%error, "failed to restart");
}
