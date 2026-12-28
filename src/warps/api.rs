//! The game's warp history, as its in-game page fetches it.
//!
//! Each pool is listed newest first, twenty pulls a page, each page continuing from the last id
//! of the one before. Times are in the server's time zone, which the response names. The history
//! reaches back about six months and lags up to an hour behind.

use std::time::Duration;

use serde::Deserialize;
use serde_with::{DisplayFromStr, serde_as};
use tracing::{debug, info};

use super::{Pool, Pull, Sources};
#[cfg(feature = "gui")]
use crate::i18n::{Intl, format_message};

/// What a request to the history needs besides the pool and page
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryKey {
    /// From the game, valid for about a day
    pub authkey: String,
    /// Whose history it is: mainland China's server's, or everyone else's
    pub mainland: bool,
}

/// The history's server and game name for mainland China's accounts, and everyone else's
const MAINLAND: (&str, &str) = ("public-operation-hkrpg.mihoyo.com", "hkrpg_cn");
const GLOBAL: (&str, &str) = ("public-operation-hkrpg-sg.hoyoverse.com", "hkrpg_global");

impl HistoryKey {
    pub fn for_region(mainland: bool, authkey: String) -> Self {
        Self { authkey, mainland }
    }

    /// The server the history is on. Only ever one of the two: the authkey goes nowhere else
    pub fn host(&self) -> &'static str {
        if self.mainland { MAINLAND.0 } else { GLOBAL.0 }
    }

    pub fn game_biz(&self) -> &'static str {
        if self.mainland { MAINLAND.1 } else { GLOBAL.1 }
    }

    /// The server an account's history is on
    pub fn for_account(uid: u32, authkey: String) -> Self {
        Self::for_region(super::Uid(uid).is_mainland(), authkey)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The authkey is too old, the game hands out a new one when the history page is opened
    Expired,
    /// The authkey isn't one the history takes
    Rejected(String),
    /// Asked too often, try again later
    Throttled,
    Network(String),
    /// The server answered with something that isn't a history page
    Malformed(String),
    Other(i64, String),
}

#[cfg(feature = "gui")]
impl ApiError {
    /// The error in `intl`'s language. Details from the server or the system aren't translated. Logs
    /// use `Debug` instead
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            ApiError::Expired => format_message!(
                intl,
                id: "warps.api.expired",
                default_message: "The authkey has expired",
                description: "Why fetching warps failed. The authkey is what lets the app read the game's warp history, and works for about 24 hours. Also shown in \"{error}. What synced so far is saved…\", so without a period",
            ),
            ApiError::Rejected(message) => format_message!(
                intl,
                id: "warps.api.rejected",
                default_message: "The authkey was refused ({message})",
                description: "Why fetching warps failed. The authkey is what lets the app read the game's warp history. The message is text from the game's server. Also shown in \"{error}. What synced so far is saved…\", so without a period",
                values: { message: message.as_str() },
            ),
            ApiError::Throttled => format_message!(
                intl,
                id: "warps.api.throttled",
                default_message: "The server asks to slow down",
                description: "Why fetching warps failed: the game's server says the app sent too many requests. Also shown in \"{error}. What synced so far is saved…\", so without a period",
            ),
            ApiError::Network(message) => format_message!(
                intl,
                id: "warps.api.network",
                default_message: "Couldn't reach the server: {message}",
                description: "Why fetching warps failed. The server is the game's, and the message is an error in English. Also shown in \"{error}. What synced so far is saved…\", so without a period",
                values: { message: message.as_str() },
            ),
            ApiError::Malformed(message) => format_message!(
                intl,
                id: "warps.api.malformed",
                default_message: "The server's answer didn't make sense: {message}",
                description: "Why fetching warps failed: the game's server sent something the app can't read. The message is an error in English. Also shown in \"{error}. What synced so far is saved…\", so without a period",
                values: { message: message.as_str() },
            ),
            ApiError::Other(code, message) => format_message!(
                intl,
                id: "warps.api.other",
                default_message: "The server said {message} ({code})",
                description: "Why fetching warps failed. The message is text from the game's server, and the code is its error number: The server said system busy (-1). Also shown in \"{error}. What synced so far is saved…\", so without a period",
                values: { message: message.as_str(), code: *code },
            ),
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        // Without the request's URL, which reqwest's message has: it carries the authkey, and
        // errors are logged and kept
        let e = e.without_url();
        if e.is_decode() {
            ApiError::Malformed(e.to_string())
        } else {
            ApiError::Network(e.to_string())
        }
    }
}

#[derive(Deserialize)]
struct Response {
    retcode: i64,
    message: String,
    data: Option<Page>,
}

#[derive(Deserialize)]
struct Page {
    list: Vec<Record>,
    region_time_zone: Option<i32>,
}

/// A pull as the history lists it, every number a string
#[serde_as]
#[derive(Deserialize, Debug)]
struct Record {
    #[serde_as(as = "DisplayFromStr")]
    uid: u32,
    #[serde_as(as = "DisplayFromStr")]
    gacha_id: u32,
    #[serde_as(as = "DisplayFromStr")]
    gacha_type: u32,
    #[serde_as(as = "DisplayFromStr")]
    item_id: u32,
    /// The server's own time of day
    time: String,
    #[serde_as(as = "DisplayFromStr")]
    rank_type: u8,
    #[serde_as(as = "DisplayFromStr")]
    id: i64,
}

/// The longest wait after being told to slow down, the waits before it double up from 2 seconds
const THROTTLE_GIVE_UP: Duration = Duration::from_secs(32);
/// The pause between pages, the server refuses clients that ask too fast
const PACE: Duration = Duration::from_millis(600);
const TIMEOUT: Duration = Duration::from_secs(20);
/// The most pulls the server gives in a page
const PAGE_SIZE: u32 = 20;

/// Fetches pages
pub struct Client {
    http: reqwest::Client,
    key: HistoryKey,
}

impl Client {
    pub fn new(key: HistoryKey) -> Result<Self, ApiError> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self { http, key })
    }

    /// One page of a pool, the pulls before `end_id` (0 for the newest). When the server asks to
    /// slow down, waits longer each time before asking again, for about a minute in all
    async fn page(&self, pool: Pool, end_id: i64, size: u32) -> Result<Vec<Pull>, ApiError> {
        let mut wait = Duration::from_secs(2);
        loop {
            match self.page_once(pool, end_id, size).await {
                Err(ApiError::Throttled) if wait <= THROTTLE_GIVE_UP => {
                    debug!(?pool, ?wait, "the warp history asks to slow down, waiting");
                    tokio::time::sleep(wait).await;
                    wait *= 2;
                }
                result => return result,
            }
        }
    }

    async fn page_once(&self, pool: Pool, end_id: i64, size: u32) -> Result<Vec<Pull>, ApiError> {
        let endpoint = if pool.is_collab() { "getLdGachaLog" } else { "getGachaLog" };
        let url = format!("https://{}/common/hkrpg_gacha_record/api/{endpoint}", self.key.host());
        let gacha_type = pool.gacha_type().to_string();
        let response = self
            .http
            .get(&url)
            // As the game's own page on PC asks, in its order, without what describes the machine
            // (os_system, device_model) or the game build. authkey_ver and sign_type are the page's
            // whatever the authkey response said
            .query(&[
                ("win_direction", "landscape"),
                ("authkey_ver", "1"),
                ("sign_type", "2"),
                ("auth_appid", "webview_gacha"),
                ("win_mode", "fullscreen"),
                ("default_gacha_type", &gacha_type),
                ("lang", "en"),
                ("plat_type", "pc"),
                ("authkey", &self.key.authkey),
                ("game_biz", self.key.game_biz()),
                ("page", "1"),
                ("size", &size.to_string()),
                ("gacha_type", &gacha_type),
                ("end_id", &end_id.to_string()),
            ])
            .send()
            .await?;
        let status = response.status();
        if matches!(status.as_u16(), 429 | 503) {
            return Err(ApiError::Throttled);
        }
        if !status.is_success() {
            let reason = status.canonical_reason().unwrap_or_default().to_owned();
            return Err(ApiError::Other(status.as_u16().into(), reason));
        }
        let response: Response = response.json().await?;

        match response.retcode {
            0 => {}
            -101 => return Err(ApiError::Expired),
            -100 | -109 => return Err(ApiError::Rejected(response.message)),
            -110 => return Err(ApiError::Throttled),
            code => return Err(ApiError::Other(code, response.message)),
        }
        let page = response.data.ok_or_else(|| ApiError::Malformed("no data".into()))?;
        if page.list.is_empty() {
            return Ok(Vec::new());
        }
        // Times are the server's own, without it every one would be hours off
        let time_zone = page
            .region_time_zone
            .ok_or_else(|| ApiError::Malformed("no time zone for the history's times".into()))?;
        page.list.iter().map(|record| to_pull(record, time_zone)).collect()
    }

    /// The pause the server wants between requests
    pub async fn pause(&self) {
        tokio::time::sleep(PACE).await;
    }

    /// Which account the key belongs to, from its newest pull in any pool. `None` for an account
    /// that never warped
    pub async fn account(&self) -> Result<Option<u32>, ApiError> {
        for (i, pool) in Pool::ALL.into_iter().enumerate() {
            if i > 0 {
                self.pause().await;
            }
            if let Some(pull) = self.page(pool, 0, 1).await?.first() {
                return Ok(Some(pull.uid));
            }
        }
        Ok(None)
    }

    /// A pool's new pulls, newest first, until a page's worth in a row `known` says are already
    /// kept, or the history ends. Going a page past the first kept pull finds any the history
    /// published late, under ones kept before. `progress` hears how many were fetched so far
    pub async fn pool(&self, pool: Pool, known: impl Fn(i64) -> bool, mut progress: impl FnMut(usize)) -> Result<Vec<Pull>, ApiError> {
        let mut pulls = Vec::new();
        let mut end_id = 0;
        let mut known_in_a_row = 0;
        loop {
            let page = self.page(pool, end_id, PAGE_SIZE).await?;
            let Some(last) = page.last() else {
                break;
            };
            end_id = last.id.unwrap_or_default();
            let full = page.len() == PAGE_SIZE as usize;
            for pull in page {
                if known(pull.id.unwrap_or_default()) {
                    known_in_a_row += 1;
                } else {
                    known_in_a_row = 0;
                    pulls.push(pull);
                }
            }
            progress(pulls.len());
            if known_in_a_row >= PAGE_SIZE as usize || !full {
                break;
            }
            self.pause().await;
        }
        debug!(?pool, fetched = pulls.len(), "fetched warp history");
        Ok(pulls)
    }
}

fn to_pull(record: &Record, time_zone: i32) -> Result<Pull, ApiError> {
    let pool = Pool::from_gacha_type(record.gacha_type)
        .ok_or_else(|| ApiError::Malformed(format!("unknown warp type in the history: {record:?}")))?;
    // The server's own time of day, `time_zone` hours ahead of UTC
    let bad_time = || ApiError::Malformed(format!("unexpected time in the history: {record:?}"));
    let local = super::parse_datetime(&record.time).ok_or_else(bad_time)?;
    let offset = i8::try_from(time_zone)
        .ok()
        .and_then(|hours| jiff::tz::Offset::from_hours(hours).ok())
        .ok_or_else(|| ApiError::Malformed(format!("unexpected time zone in the history: {time_zone}")))?;
    let time = local
        .to_zoned_datetime(jiff::tz::TimeZone::fixed(offset))
        .map_err(|_| bad_time())?
        .timestamp();
    Ok(Pull {
        id: Some(record.id),
        uid: record.uid,
        pool,
        gacha_id: record.gacha_id,
        item_id: record.item_id,
        rarity: record.rank_type,
        time,
        request_no: None,
        batch_index: 0,
        sources: Sources::API,
        row: None,
    })
}

/// Tells whether a key works, and whose it is
pub async fn probe(key: &HistoryKey) -> Result<Option<u32>, ApiError> {
    let account = Client::new(key.clone())?.account().await?;
    info!(?account, "authkey works");
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_the_servers_zone() {
        let record: Record = serde_json::from_str(
            r#"{"uid": "602857786", "gacha_id": "3116", "gacha_type": "12", "item_id": "21008",
                "count": "1", "time": "2026-04-26 18:27:09", "name": "", "lang": "en-us",
                "item_type": "Light Cone", "rank_type": "4", "id": "1777245000000166586"}"#,
        )
        .unwrap();
        let pull = to_pull(&record, -5).unwrap();
        // 23:27:09 UTC, the same as Star Rail Station recorded it
        assert_eq!(pull.time.as_second(), 1777246029);
        assert_eq!(pull.pool, Pool::LightCone);
        assert_eq!((pull.uid, pull.item_id, pull.rarity), (602857786, 21008, 4));
    }

    #[test]
    fn a_record_with_a_number_that_isnt_one_is_refused() {
        let record = r#"{"uid": "6028x", "gacha_id": "3116", "gacha_type": "12", "item_id": "21008",
            "time": "2026-04-26 18:27:09", "rank_type": "4", "id": "1"}"#;
        assert!(serde_json::from_str::<Record>(record).is_err());
    }

    #[test]
    fn accounts_find_their_server() {
        assert_eq!(HistoryKey::for_account(602857786, String::new()).game_biz(), "hkrpg_global");
        assert_eq!(HistoryKey::for_account(100000001, String::new()).game_biz(), "hkrpg_cn");
    }
}
