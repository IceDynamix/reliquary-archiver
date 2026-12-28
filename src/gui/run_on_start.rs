//! Starting the app on login, through the current user's `Run` key
//! (`HKEY_CURRENT_USER\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`).

use std::env::current_exe;

use windows_registry::{CURRENT_USER, HSTRING, Key, Type};

use super::state::RegistryError;

/// The value's name under the `Run` key
const REGISTRY_KEY_NAME: &str = "reliquary-archiver";
const REGISTRY_KEY_PATH: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run";

fn run_key() -> Result<Key, RegistryError> {
    CURRENT_USER
        .create(REGISTRY_KEY_PATH)
        .map_err(|e| RegistryError::OpenKey(e.to_string()))
}

fn exe_path() -> Result<std::path::PathBuf, RegistryError> {
    current_exe().map_err(|e| RegistryError::ExePath(e.to_string()))
}

fn remove(key: &Key) -> Result<(), RegistryError> {
    key.remove_value(REGISTRY_KEY_NAME)
        .map_err(|e| RegistryError::Remove(e.to_string()))
}

/// Adds this executable to the programs started on login, or removes it
pub fn set_run_on_start(enabled: bool) -> Result<(), RegistryError> {
    let key = run_key()?;
    if enabled {
        key.set_hstring(REGISTRY_KEY_NAME, &HSTRING::from(exe_path()?.as_os_str()))
            .map_err(|e| RegistryError::Add(e.to_string()))
    } else {
        remove(&key)
    }
}

/// Brings the `Run` entry in line with this executable, and says whether run-on-start is on.
///
/// An entry that isn't a string, or names another path (the executable was moved since), is
/// removed, so run-on-start counts as off.
pub fn reconcile_registry() -> Result<bool, RegistryError> {
    let key = run_key()?;
    let Ok(value) = key.get_value(REGISTRY_KEY_NAME) else {
        return Ok(false);
    };

    let registered = (value.ty() == Type::String).then(|| {
        let path = HSTRING::from_wide(value.as_wide()).to_string_lossy();
        path.trim_end_matches('\0').to_owned()
    });
    let exe = exe_path()?;
    if registered.as_deref().is_some_and(|path| std::path::Path::new(path) == exe) {
        return Ok(true);
    }

    tracing::info!(?registered, exe = %exe.display(), "the startup entry is stale, removing it");
    remove(&key)?;
    Ok(false)
}
