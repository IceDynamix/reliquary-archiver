//! The capabilities the program's file gives it on Linux (`setcap`), kept away from the main thread.
//!
//! The desktop's portal, which shows the file dialogs, looks into `/proc/<pid>/root` of who asks.
//! Linux only lets it when it has every capability that program's main thread has, so with the one
//! to capture there would be no dialogs. Capabilities belong to threads though: one keeps them, and
//! only opens captures. The rest of the program does without.

use std::sync::{OnceLock, mpsc};
use std::thread;

type Job = Box<dyn FnOnce() + Send>;

/// Runs what it's sent in the thread that has the capabilities. Unset when nothing was split off
static KEEPER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

/// Leaves the capabilities to a thread of their own. Has to come before there are other threads,
/// which would keep them too
pub fn split() {
    // Root's files are only open to it with its capabilities
    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    let mut thread = libc::__user_cap_header_struct {
        version: libc::_LINUX_CAPABILITY_VERSION_3,
        pid: 0,
    };
    let mut held = [libc::__user_cap_data_struct {
        effective: 0,
        permitted: 0,
        inheritable: 0,
    }; libc::_LINUX_CAPABILITY_U32S_3];
    // SAFETY: version 3 fills in as many structs as `held` has
    if unsafe { libc::capget(&mut thread, held.as_mut_ptr()) } != 0 || held.iter().all(|caps| caps.permitted == 0) {
        return;
    }

    let (jobs, receiver) = mpsc::channel::<Job>();
    let keeper = thread::Builder::new()
        .name("capabilities".into())
        .spawn(move || receiver.into_iter().for_each(|job| job()));
    if keeper.is_err() {
        return;
    }
    let _ = KEEPER.set(jobs);

    for caps in &mut held {
        caps.effective = 0;
        caps.permitted = 0;
    }
    // SAFETY: as above, and it only reads them
    unsafe {
        libc::capset(&mut thread, held.as_mut_ptr());
        // Running a file with capabilities closes the process's /proc files, even to itself
        libc::prctl(libc::PR_SET_DUMPABLE, 1);
    }
}

/// Whether the program is allowed to capture without being root
#[cfg(feature = "gui")]
pub fn are_held() -> bool {
    KEEPER.get().is_some()
}

/// What came of [`run_as_root`]
#[cfg(feature = "gui")]
pub enum Answer {
    Allowed,
    /// The user closed the dialog
    Dismissed,
    Failed(String),
}

/// Whether the user can be asked for a password, for [`run_as_root`]. Doesn't tell whether the
/// desktop has a dialog for it, which only shows when asking
#[cfg(feature = "gui")]
pub async fn can_ask() -> bool {
    use tokio::process::Command;

    let installed = Command::new("pkexec").arg("--version").output().await;
    if !installed.is_ok_and(|output| output.status.success()) {
        return false;
    }
    let check = Command::new("pkcheck")
        .args(["--action-id", "org.freedesktop.policykit.exec", "--process"])
        .arg(std::process::id().to_string())
        .output()
        .await;
    // 2 is that it takes a password. Anything else is that it's never allowed, or polkit isn't running
    check.is_ok_and(|output| matches!(output.status.code(), Some(0 | 2)))
}

/// Asks the user for a password to give the program's file the right to capture, which counts from
/// the next start
#[cfg(feature = "gui")]
pub async fn ask_to_capture() -> Answer {
    let Some(exe) = crate::exe::path() else {
        return Answer::Failed("the executable's path isn't known".into());
    };
    // The full path is because users often don't have sbin in theirs
    run_as_root(["/usr/sbin/setcap".as_ref(), "cap_net_raw=ep".as_ref(), exe.as_os_str()]).await
}

/// Runs a command as root, once the user gave a password for it
#[cfg(feature = "gui")]
pub async fn run_as_root(command: impl IntoIterator<Item = &std::ffi::OsStr>) -> Answer {
    // Without a dialog pkexec would ask in the terminal the program was started from, if any, where
    // nobody looks
    let output = tokio::process::Command::new("pkexec")
        .arg("--disable-internal-agent")
        .args(command)
        .stdin(std::process::Stdio::null())
        .output()
        .await;
    match output {
        Ok(output) if output.status.success() => Answer::Allowed,
        Ok(output) if output.status.code() == Some(126) => Answer::Dismissed,
        Ok(output) => Answer::Failed(format!("{}: {}", output.status, String::from_utf8_lossy(&output.stderr).trim())),
        Err(e) => Answer::Failed(e.to_string()),
    }
}

/// Calls `f` in the thread that has the capabilities, and waits for it
pub fn with<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let Some(keeper) = KEEPER.get() else {
        return f();
    };
    let (done, result) = mpsc::sync_channel(1);
    keeper
        .send(Box::new(move || {
            let _ = done.send(f());
        }))
        .expect("the thread with the capabilities runs as long as the program");
    result.recv().expect("the thread with the capabilities answers")
}
