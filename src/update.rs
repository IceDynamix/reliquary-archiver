//! Self-update functionality for Windows builds

use std::env;
use std::process::Command;

use self_update::cargo_crate_version;
use tracing::info;

/// Has the version the GUI restarts into not look for updates, as [`spawn_updated_version`] does:
/// a release that isn't the version it's tagged as would otherwise update over and over
#[cfg(feature = "gui")]
pub fn skip_next_check() {
    // SAFETY: always sound on Windows, which is all this module is built for
    unsafe { env::set_var("NO_SELF_UPDATE", "1") };
}

const REPO_OWNER: &str = "IceDynamix";
const REPO_NAME: &str = "reliquary-archiver";
/// What a release file's name has to contain to be installed: any exe will do, a release has one
/// build. Up to 0.20.0 it was "x64" and either "pcap" or "pktmon", whichever was built in
const TARGET: &str = ".exe";

fn configure_builder() -> self_update::backends::github::UpdateBuilder {
    let mut builder = self_update::backends::github::Update::configure();
    builder
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name(REPO_NAME)
        .target(TARGET)
        .current_version(cargo_crate_version!());
    builder
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Installs the latest release if it's newer. Returns whether it did
fn install(builder: &self_update::backends::github::UpdateBuilder) -> Result<bool, BoxError> {
    let status = builder.build()?.update()?;
    if status.updated() {
        info!("updated to {}", status.version());
    }
    Ok(status.updated())
}

/// Updates from the command line, showing the download and asking first unless `no_confirm`,
/// then restarts into the new version
pub fn update_interactive(auth_token: Option<&str>, no_confirm: bool) -> Result<(), BoxError> {
    info!("checking for updates");

    let mut update_builder = configure_builder();
    update_builder
        .show_download_progress(true)
        .show_output(false)
        .no_confirm(no_confirm);

    if let Some(token) = auth_token {
        update_builder.auth_token(token);
    }

    if install(&update_builder)? {
        spawn_updated_version()?;
    } else {
        info!("already up-to-date");
    }

    Ok(())
}

/// Updates without asking or showing progress, for the GUI once the user agreed.
/// Returns true if the update was successful and the app should restart
#[cfg(feature = "gui")]
pub fn update_noninteractive() -> Result<bool, BoxError> {
    let mut update_builder = configure_builder();
    update_builder.show_download_progress(false).show_output(false).no_confirm(true);
    install(&update_builder)
}

/// Checks for a newer release without prompting or downloading
#[cfg(feature = "gui")]
pub fn check_for_update() -> Result<Option<crate::gui::NewVersion>, BoxError> {
    use self_update::backends::github::ReleaseList;

    let releases = ReleaseList::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .build()?
        .fetch()?;

    let current_version = cargo_crate_version!();

    let latest_release = releases.iter().find(|r| r.asset_for(TARGET, None).is_some());

    let latest_release = match latest_release {
        Some(r) => r,
        None => return Ok(None),
    };

    let latest_version = &latest_release.version;
    if !self_update::version::bump_is_greater(current_version, latest_version)? {
        return Ok(None);
    }

    Ok(Some(crate::gui::NewVersion {
        version: latest_version.clone(),
        installable: true,
    }))
}

/// Spawn the new version after update and exit
pub fn spawn_updated_version() -> Result<(), BoxError> {
    let current_exe = env::current_exe()?;
    let mut command = Command::new(current_exe);
    command.args(env::args().skip(1)).env("NO_SELF_UPDATE", "1");

    command.spawn()?;

    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use self_update::update::{Release, ReleaseAsset};

    use super::*;

    #[test]
    fn any_exe_in_a_release_is_an_update() {
        let picked = |names: &[&str]| {
            let assets = names
                .iter()
                .map(|name| ReleaseAsset {
                    name: name.to_string(),
                    download_url: String::new(),
                })
                .collect();
            let release = Release {
                assets,
                ..Default::default()
            };
            release.asset_for(TARGET, None).map(|asset| asset.name)
        };
        let exe = Some("reliquary-archiver.exe".to_string());
        assert_eq!(picked(&["reliquary-archiver-linux-x64", "reliquary-archiver.exe"]), exe);
        assert!(picked(&["reliquary-archiver-pcap-x64.exe", "reliquary-archiver-pktmon-x64.exe"]).is_some());
        assert_eq!(picked(&["reliquary-archiver-linux-x64"]), None);
    }
}
