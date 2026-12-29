//! Self-update on Linux, for the GUI. A package is left to the package manager to install, which
//! also allows the new version to capture. The executable on its own is replaced where it is

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::process::Command;
use tracing::{info, warn};

use crate::exe;
use crate::gui::NewVersion;
use crate::rights::{self, Answer};

const LATEST_RELEASE: &str = "https://api.github.com/repos/IceDynamix/reliquary-archiver/releases/latest";
/// What packaging/linux/nfpm.yaml calls the package, and where it puts the executable
const PACKAGE: &str = "reliquary-archiver";
const PACKAGED_EXE: &str = "/usr/bin/reliquary-archiver";

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// "sha256:" and the hash of the file
    digest: Option<String>,
}

impl Asset {
    fn sha256(&self) -> Option<&str> {
        self.digest.as_deref()?.strip_prefix("sha256:")
    }
}

/// How the program was installed, as far as it can update that
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Installed {
    Apt,
    Dnf,
    Zypper,
    /// The executable from a release, in a place of the user's
    Executable,
}

impl Installed {
    /// None when it's something else's to update, such as the AUR's or Nix's
    async fn detect() -> Option<Self> {
        // All there are releases for
        if !cfg!(target_arch = "x86_64") {
            return None;
        }
        let exe = exe::path()?;
        // Systems with an image for /usr have the package too, but it isn't installed like this
        if exe == Path::new(PACKAGED_EXE) && !Path::new("/run/ostree-booted").exists() {
            if output_of("dpkg", &["-S", PACKAGED_EXE])
                .await
                .is_some_and(|owner| is_deb_owner(&owner))
            {
                return Some(Installed::Apt);
            }
            if output_of("rpm", &["-qf", "--qf", "%{NAME}", PACKAGED_EXE]).await.as_deref() == Some(PACKAGE) {
                return [(Installed::Dnf, "/usr/bin/dnf"), (Installed::Zypper, "/usr/bin/zypper")]
                    .into_iter()
                    .find_map(|(installed, manager)| Path::new(manager).exists().then_some(installed));
            }
        }
        // Package managers' files are root's
        let user = unsafe { libc::geteuid() };
        (user != 0 && fs::metadata(exe).ok()?.uid() == user).then_some(Installed::Executable)
    }

    /// The release's file for it, if its download can be checked
    fn asset(self, release: &Release) -> Option<&Asset> {
        release.assets.iter().find(|asset| {
            asset.sha256().is_some()
                && match self {
                    Installed::Apt => asset.name.ends_with(".deb"),
                    Installed::Dnf | Installed::Zypper => asset.name.ends_with(".rpm"),
                    Installed::Executable => asset.name == "reliquary-archiver-linux-x86_64",
                }
        })
    }

    /// What installs a package's file, as root. The packages aren't signed, their hash was checked
    fn install_command(self) -> &'static [&'static str] {
        match self {
            // Waits for another update to be done, and won't uninstall anything to get it installed
            Installed::Apt => &["/usr/bin/apt-get", "install", "-y", "--no-remove", "-o", "DPkg::Lock::Timeout=60"],
            Installed::Dnf => &["/usr/bin/dnf", "install", "-y"],
            Installed::Zypper => &["/usr/bin/zypper", "--non-interactive", "install", "--allow-unsigned-rpm"],
            Installed::Executable => &[],
        }
    }
}

fn is_deb_owner(dpkg_output: &str) -> bool {
    dpkg_output.split_once(':').is_some_and(|(package, _)| package == PACKAGE)
}

/// What a program prints, if it's there and succeeds
async fn output_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).env("LC_ALL", "C").output().await.ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn http() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("reliquary-archiver/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(30))
        .build()
}

async fn latest_release(http: &reqwest::Client) -> reqwest::Result<Release> {
    http.get(LATEST_RELEASE).send().await?.error_for_status()?.json().await
}

fn is_newer(version: &str, than: &str) -> bool {
    let numbers = |version: &str| version.split('.').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<_>>>();
    numbers(version) > numbers(than)
}

/// Checks for a newer release, and whether [`install`] can install it
pub async fn check_for_update() -> Result<Option<NewVersion>, BoxError> {
    let release = latest_release(&http()?).await?;
    let version = release.tag_name.trim_start_matches('v');
    if !is_newer(version, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let installed = Installed::detect().await;
    let installable = match installed {
        Some(installed) if installed.asset(&release).is_none() => false,
        Some(Installed::Executable) => true,
        Some(_) => rights::can_ask().await,
        None => false,
    };
    info!(?installed, installable, "found how to update");
    Ok(Some(NewVersion {
        version: version.to_string(),
        installable,
    }))
}

/// Installs the latest release. Once that's allowed, the app should restart
pub async fn install() -> Answer {
    try_install().await.unwrap_or_else(|e| Answer::Failed(e.to_string()))
}

async fn try_install() -> Result<Answer, BoxError> {
    let http = http()?;
    let release = latest_release(&http).await?;
    let installed = Installed::detect().await.ok_or("installed in a way that can't be updated")?;
    let asset = installed.asset(&release).ok_or("the release has no file for this")?;

    if installed == Installed::Executable {
        let exe = exe::path().ok_or("the executable's path isn't known")?;
        let folder = exe.parent().ok_or("the executable is in no folder")?;
        // In the same folder, as only within a filesystem it's replaced in one go
        let mut file = tempfile::Builder::new().prefix(".reliquary-archiver-").tempfile_in(folder)?;
        download(&http, asset, &mut file).await?;
        file.as_file().set_permissions(fs::metadata(exe)?.permissions())?;
        file.as_file().sync_all()?;
        // Closed too, as Linux doesn't run files that are open to write to
        file.into_temp_path().persist(exe)?;
        // The new file isn't allowed to capture. Without a yes the new version asks again
        if rights::are_held()
            && let Answer::Failed(error) = rights::ask_to_capture().await
        {
            warn!(%error, "the new version isn't allowed to capture");
        }
        return Ok(Answer::Allowed);
    }

    // The managers tell a file from a package's name by how it ends
    let suffix = if installed == Installed::Apt { ".deb" } else { ".rpm" };
    let mut file = tempfile::Builder::new().prefix("reliquary-archiver-").suffix(suffix).tempfile()?;
    download(&http, asset, &mut file).await?;
    let command = installed.install_command().iter().map(OsStr::new).chain([file.path().as_os_str()]);
    let answer = rights::run_as_root(command).await;
    Ok(match answer {
        Answer::Dismissed => Answer::Dismissed,
        // Zypper also has exit codes for installing it with something to say about it
        _ if exe::is_replaced() => Answer::Allowed,
        Answer::Allowed => Answer::Failed("the package manager installed nothing new".into()),
        failed => failed,
    })
}

/// Downloads the release's file, and fails if it isn't what GitHub says it is
async fn download(http: &reqwest::Client, asset: &Asset, file: &mut NamedTempFile) -> Result<(), BoxError> {
    let mut response = http.get(&asset.browser_download_url).send().await?.error_for_status()?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        hasher.update(&chunk);
        file.write_all(&chunk)?;
    }
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if asset.sha256() != Some(&hash) {
        return Err(format!("the download of {} is damaged: its SHA-256 is {hash}", asset.name).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.22.0", "0.21.0"));
        assert!(is_newer("0.21.10", "0.21.9"));
        assert!(!is_newer("0.21.0", "0.21.0"));
        assert!(!is_newer("0.9.0", "0.21.0"));
        assert!(!is_newer("nightly", "0.21.0"));
    }

    #[test]
    fn each_way_to_install_gets_its_file() {
        let asset = |name: &str, digest: Option<&str>| Asset {
            name: name.into(),
            browser_download_url: String::new(),
            digest: digest.map(Into::into),
        };
        let mut release = Release {
            tag_name: "v0.22.0".into(),
            assets: vec![
                asset("reliquary-archiver.exe", Some("sha256:00")),
                asset("reliquary-archiver-0.22.0-1.x86_64.rpm", Some("sha256:00")),
                asset("reliquary-archiver-linux-x86_64", Some("sha256:00")),
                asset("reliquary-archiver_0.22.0_amd64.deb", Some("sha256:00")),
            ],
        };
        let picked = |release: &Release, installed: Installed| installed.asset(release).map(|asset| asset.name.clone());
        assert_eq!(picked(&release, Installed::Apt).unwrap(), "reliquary-archiver_0.22.0_amd64.deb");
        assert_eq!(picked(&release, Installed::Dnf).unwrap(), "reliquary-archiver-0.22.0-1.x86_64.rpm");
        assert_eq!(picked(&release, Installed::Zypper), picked(&release, Installed::Dnf));
        assert_eq!(picked(&release, Installed::Executable).unwrap(), "reliquary-archiver-linux-x86_64");

        // Nothing that can't be checked is installed
        release.assets = vec![asset("reliquary-archiver_0.22.0_amd64.deb", None)];
        assert_eq!(picked(&release, Installed::Apt), None);
    }

    #[test]
    fn only_our_package_is_updated() {
        assert!(is_deb_owner("reliquary-archiver: /usr/bin/reliquary-archiver\n"));
        assert!(!is_deb_owner("reliquary-archiver-git: /usr/bin/reliquary-archiver\n"));
    }
}
