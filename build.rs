use std::collections::HashMap;
use std::env;
use std::fs::File;
use std::path::Path;

use reliquary::resource::excel::{
    AvatarConfig, AvatarConfigMap, AvatarExRankConfig, AvatarExRankConfigMap, AvatarSkillTreeConfig, AvatarSkillTreeConfigMap,
    EquipmentConfig, EquipmentConfigMap, ItemConfig, ItemConfigMap, MultiplePathAvatarConfig, MultiplePathAvatarConfigMap, RelicConfig,
    RelicConfigMap, RelicMainAffixConfig, RelicMainAffixConfigMap, RelicSetConfig, RelicSetConfigMap, RelicSubAffixConfig,
    RelicSubAffixConfigMap,
};
use reliquary::resource::{ResourceMap, TextMapEntry};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The commit of the game's data to build with, the same one in both of these repositories.
/// `locales/names.py` updates it
const GAME_DATA_REVISION: &str = include_str!("game-data-revision").trim_ascii();
const GITLAB_FILES_API_PATH: &str = "projects/Dimbreath%2Fturnbasedgamedata/repository/files";
const GITHUB_RAW_URL: &str = "https://raw.githubusercontent.com/DimbreathBot/TurnBasedGameData";
/// The names of what's in that data, by hash. Written by `locales/names.py`, because the game's whole text is
/// over 60 MB, too much to download on every build
const ENGLISH_NAMES: &str = include_str!("src/export/TextMapEN.json");
/// Every warp banner the game has run, as Star Rail Station lists them
const WARP_CONFIG_URL: &str = "https://starrailstation.com/api/v1/warp_config";

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");

    // `pktmon_only`: pktmon is the only capture backend, and it needs administrator rights
    println!("cargo::rustc-check-cfg=cfg(pktmon_only)");
    if env::var_os("CARGO_FEATURE_PKTMON").is_some() && env::var_os("CARGO_FEATURE_PCAP").is_none() {
        println!("cargo::rustc-cfg=pktmon_only");
    }

    let avatars = download_config::<AvatarConfigMap, AvatarConfig>(&["AvatarConfigLD.json"]);
    let equipment = download_config::<EquipmentConfigMap, EquipmentConfig>(&[]);
    let relic_sets = download_config::<RelicSetConfigMap, RelicSetConfig>(&[]);
    let items = download_config::<ItemConfigMap, ItemConfig>(&[]);
    check_names(
        avatars
            .iter()
            .map(|cfg| cfg.AvatarName)
            .chain(equipment.iter().map(|cfg| cfg.EquipmentName))
            .chain(relic_sets.iter().map(|cfg| cfg.SetName))
            .chain(items.iter().filter_map(|cfg| cfg.ItemName)),
    );

    download_config::<AvatarSkillTreeConfigMap, AvatarSkillTreeConfig>(&["AvatarSkillTreeConfigLD.json"]);
    download_config::<MultiplePathAvatarConfigMap, MultiplePathAvatarConfig>(&[]);
    download_config::<RelicConfigMap, RelicConfig>(&[]);
    download_config::<RelicMainAffixConfigMap, RelicMainAffixConfig>(&[]);
    download_config::<RelicSubAffixConfigMap, RelicSubAffixConfig>(&[]);
    download_config::<AvatarExRankConfigMap, AvatarExRankConfig>(&[]);

    if env::var_os("CARGO_FEATURE_WARPS").is_some() {
        download_warp_banners();
    }

    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico").set("InternalName", "Reliquary Archiver");
        res.compile().unwrap();
    }
}

/// Downloads the entries of config map `M`, plus those in `more_files` (configs some entries are
/// kept apart in), and writes them all to OUT_DIR as `M`'s file. Returns the entries.
fn download_config<M: ResourceMap, Entry: Serialize + DeserializeOwned>(more_files: &[&str]) -> Vec<Entry> {
    let files = std::iter::once(M::get_json_name()).chain(more_files.iter().copied());
    let entries: Vec<Entry> = files
        .flat_map(|file| download_as_json::<Vec<Entry>>(&resource_path(file)))
        .collect();
    write_to_out(&entries, M::get_json_name());
    entries
}

/// Fails the build if one of `names` has no English text, because exports would leave out what it names
fn check_names(names: impl Iterator<Item = TextMapEntry>) {
    let english: HashMap<String, String> = serde_json::from_str(ENGLISH_NAMES).expect("src/export/TextMapEN.json isn't valid");
    let missing: Vec<u64> = names
        .map(|name| name.Hash)
        .filter(|hash| !english.contains_key(&hash.to_string()))
        .collect();
    assert!(
        missing.is_empty(),
        "src/export/TextMapEN.json has no text for {missing:?}, which game data {GAME_DATA_REVISION} uses. \
         Run `python3 locales/names.py` to update both"
    );
}

fn resource_path(name: &str) -> String {
    format!("ExcelOutput/{name}")
}

/// Downloads a file from the game data repo, given its path within the repo.
///
/// Tries GitLab through glab (authenticated, avoids rate limits), then GitLab
/// unauthenticated, then the GitHub mirror.
fn download_as_json<T: DeserializeOwned>(path: &str) -> T {
    let gitlab_api_path = format!("{GITLAB_FILES_API_PATH}/{}/raw?ref={GAME_DATA_REVISION}", path.replace('/', "%2F"));

    if let Some(value) = download_with_glab(&gitlab_api_path) {
        return value;
    }

    let urls = [
        format!("https://gitlab.com/api/v4/{gitlab_api_path}"),
        format!("{GITHUB_RAW_URL}/{GAME_DATA_REVISION}/{path}"),
    ];
    let mut errors = Vec::new();
    for url in &urls {
        match download_with_ureq(url) {
            Ok(value) => return value,
            Err(e) => {
                println!("cargo:warning=failed to download {url}: {e}");
                errors.push(format!("{url}: {e}"));
            }
        }
    }

    panic!("Failed to download {path} from any source:\n{}", errors.join("\n"));
}

fn download_with_ureq<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    ureq::get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| format!("invalid json: {e}"))
}

fn download_with_glab<T: DeserializeOwned>(api_path: &str) -> Option<T> {
    if !glab_available() {
        return None;
    }

    // --hostname, since glab would otherwise use this repo's (GitHub) remote
    let output = match std::process::Command::new("glab")
        .args(["api", "--hostname", "gitlab.com", api_path])
        .output()
    {
        Ok(output) => output,
        Err(e) => {
            println!("cargo:warning=glab failed to run ({e}), downloading {api_path} unauthenticated");
            return None;
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        println!(
            "cargo:warning=glab api failed ({}), downloading {api_path} unauthenticated",
            stderr.trim()
        );
        return None;
    }

    match serde_json::from_slice(&output.stdout) {
        Ok(value) => Some(value),
        Err(e) => {
            println!("cargo:warning=glab returned invalid json ({e}), downloading {api_path} unauthenticated");
            None
        }
    }
}

fn glab_available() -> bool {
    static GLAB: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    *GLAB.get_or_init(|| {
        std::process::Command::new("glab")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// Writes every warp banner, with what it features and when it ran, to OUT_DIR as
/// `warp_banners.json`: the warp screen shows the running banners from it before the capture has
/// seen them, and it tells which past 5 stars were featured. Without it the build goes on, and the
/// app learns the banners from the capture as before
fn download_warp_banners() {
    use serde_json::{Value, json};

    let banners = match download_with_ureq::<Value>(WARP_CONFIG_URL) {
        Ok(config) => {
            let listed = config
                .pointer("/config/banners")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut banners: Vec<Value> = listed
                .iter()
                .filter_map(|(gacha_id, banner)| {
                    let number = |name: &str| banner.get(name).and_then(Value::as_i64);
                    let gacha_id: u32 = gacha_id.parse().ok()?;
                    // The standard and departure warps feature nothing, and run from 0 to 0
                    let five = number("rateup").filter(|&item| item > 0)?;
                    let fours = banner.get("rateup4").and_then(Value::as_array).cloned().unwrap_or_default();
                    let mut rate_up: Vec<i64> = std::iter::once(five).chain(fours.iter().filter_map(Value::as_i64)).collect();
                    rate_up.sort_unstable();
                    Some(json!({
                        "gacha_id": gacha_id,
                        "rate_up": rate_up,
                        "begin": number("start_time")?,
                        "end": number("end_time").filter(|&end| end > 0),
                    }))
                })
                .collect();
            banners.sort_by_key(|banner| banner["gacha_id"].as_u64());
            if banners.is_empty() {
                println!("cargo:warning=no warp banners in {WARP_CONFIG_URL}, building without them");
            }
            banners
        }
        Err(e) => {
            println!("cargo:warning=failed to download {WARP_CONFIG_URL} ({e}), building without the warp banners");
            Vec::new()
        }
    };
    write_to_out(&banners, "warp_banners.json");
}

fn write_to_out<T: Serialize>(value: &T, file_name: &str) {
    let out_dir = env::var_os("OUT_DIR").unwrap();
    let out_path = Path::new(&out_dir).join(file_name);

    let mut file = File::create(out_path).unwrap();

    serde_json::to_writer(&mut file, value).unwrap();
}
