//! The warp database: an SQLite file in the app's data folder.
//!
//! SQLite because the history is a few thousand rows per account that change a few at a time (a
//! live pull, a sync that gives live pulls their ids), and every change has to land whole: a
//! crash halfway through a sync must not leave pulls counted twice. A transaction gives that,
//! where a JSON file would be rewritten in full for every pull.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use jiff::{SignedDuration, Timestamp};
use reliquary_archiver::export::fribbels;
use reliquary_archiver::export::gacha::Banner;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::api::{ApiError, HistoryKey};
use super::reconcile::{self, LiveRow};
use super::stats::{Correction, Corrections, Featured, Outcome, POOL_START, Place, RateUps};
use super::{Pool, Pull, Sources, from_second};

/// Where the database lives
pub fn default_path() -> Option<PathBuf> {
    crate::dirs::data_dir().map(|dir| dir.join("warps.sqlite3"))
}

const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = r#"
CREATE TABLE pulls (
    uid         INTEGER NOT NULL,
    -- The game's id, null until the history has the pull. Ids end in the uid's last two digits,
    -- so two accounts can share one
    id          INTEGER,
    pool        INTEGER NOT NULL,
    gacha_id    INTEGER NOT NULL,
    item_id     INTEGER NOT NULL,
    rarity      INTEGER NOT NULL,
    -- Unix seconds
    time        INTEGER NOT NULL,
    -- The account's warp request counter, for pulls seen live
    request_no  INTEGER,
    -- Where it came in its request, 0 for a single pull
    batch_index INTEGER NOT NULL DEFAULT 0,
    sources     INTEGER NOT NULL,
    UNIQUE (uid, id),
    UNIQUE (uid, request_no, batch_index)
);
CREATE INDEX pulls_by_account ON pulls (uid, pool, time);

CREATE TABLE accounts (
    uid             INTEGER PRIMARY KEY,
    -- The latest warp request counter seen
    request_counter INTEGER,
    -- Unix seconds
    last_sync       INTEGER,
    last_error      TEXT
);

CREATE TABLE authkeys (
    uid         INTEGER PRIMARY KEY,
    authkey     TEXT NOT NULL,
    game_biz    TEXT NOT NULL,
    -- capture, cache or link
    origin      TEXT NOT NULL,
    -- Unix seconds
    obtained_at INTEGER NOT NULL
);

CREATE TABLE banners (
    gacha_id INTEGER PRIMARY KEY,
    -- JSON arrays of item ids: what it features, and what it gives on a lost 50/50
    rate_up  TEXT NOT NULL,
    off      TEXT NOT NULL DEFAULT '[]',
    -- From the game, null when pieced together from outcomes
    begin    INTEGER,
    end      INTEGER
);
"#;

/// What version 2 adds: the user's corrections to the pity and 50/50s
const CORRECTIONS: &str = r#"
CREATE TABLE corrections (
    uid        INTEGER NOT NULL,
    pool       INTEGER NOT NULL,
    -- The rowid of the pull it's pinned to, 0 for before the pool's first pull
    anchor     INTEGER NOT NULL,
    -- 'at' the pull, or 'after' it
    place      TEXT NOT NULL,
    pity5      INTEGER,
    pity4      INTEGER,
    guarantee5 INTEGER,
    guarantee4 INTEGER,
    -- 'won', 'lost' or 'guaranteed'
    outcome    TEXT,
    PRIMARY KEY (uid, pool, anchor, place)
);
"#;

/// How far apart in time the same live request can be seen twice. A counter that comes again
/// further apart than this is the counter starting over, not the same request
const SAME_REQUEST_WITHIN: SignedDuration = SignedDuration::from_hours(24);

/// Where an authkey came from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOrigin {
    /// The capture saw the game ask for it
    Capture,
    /// The game's web cache
    Cache,
    /// A link the user pasted
    Link,
}

impl KeyOrigin {
    /// As the database keeps it
    pub fn as_str(self) -> &'static str {
        match self {
            KeyOrigin::Capture => "capture",
            KeyOrigin::Cache => "cache",
            KeyOrigin::Link => "link",
        }
    }
}

impl FromStr for KeyOrigin {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "capture" => KeyOrigin::Capture,
            "cache" => KeyOrigin::Cache,
            "link" => KeyOrigin::Link,
            _ => return Err(format!("no authkey origin is called {text:?}")),
        })
    }
}

/// An authkey and where it came from
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredKey {
    pub key: HistoryKey,
    pub origin: KeyOrigin,
    pub obtained_at: Timestamp,
}

/// What syncing knows about an account
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountState {
    pub request_counter: Option<u32>,
    pub last_sync: Option<Timestamp>,
    pub last_error: Option<ApiError>,
}

/// What a merge did
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Pulls that weren't known at all
    pub added: usize,
    /// Live pulls that got their ids
    pub confirmed: usize,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Store> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        // Another copy of the app may hold the file a moment
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::setup(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Store> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(conn: Connection) -> rusqlite::Result<Store> {
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => {
                conn.execute_batch(&format!("BEGIN; {SCHEMA} {CORRECTIONS} COMMIT;"))?;
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            1 => {
                conn.execute_batch(&format!("BEGIN; {CORRECTIONS} COMMIT;"))?;
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            SCHEMA_VERSION => {}
            _ => {
                // Writing to it could undo what the newer version keeps
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                    Some("The warp database is from a newer version of the archiver".into()),
                ));
            }
        }
        Ok(Store { conn })
    }

    /// Accounts with anything kept, the one with the newest pull first
    pub fn accounts(&self) -> rusqlite::Result<Vec<u32>> {
        let mut statement = self.conn.prepare(
            "SELECT uid FROM (SELECT uid, MAX(time) AS latest FROM pulls GROUP BY uid
             UNION ALL SELECT uid, 0 FROM accounts UNION ALL SELECT uid, 0 FROM authkeys)
             GROUP BY uid ORDER BY MAX(latest) DESC",
        )?;
        statement.query_map([], |row| row.get(0))?.collect()
    }

    /// The account's pulls. A pull from a warp type this version doesn't know is left out
    pub fn pulls(&self, uid: u32) -> rusqlite::Result<Vec<Pull>> {
        load_pulls(&self.conn, uid)
    }

    /// Ids the game's history already gave, so a sync can stop where it reaches them
    pub fn history_ids(&self, uid: u32) -> rusqlite::Result<HashSet<i64>> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM pulls WHERE uid = ?1 AND id IS NOT NULL AND sources & ?2 != 0")?;
        statement.query_map(params![uid, Sources::API.bits()], |row| row.get(0))?.collect()
    }

    /// Live pulls still waiting for their ids
    pub fn unconfirmed(&self, uid: u32) -> rusqlite::Result<usize> {
        self.conn
            .query_row("SELECT COUNT(*) FROM pulls WHERE uid = ?1 AND id IS NULL", [uid], |row| {
                row.get::<_, i64>(0)
            })
            .map(|count| count as usize)
    }

    /// When the oldest live pull still waiting for its id was made
    pub fn oldest_unconfirmed(&self, uid: u32) -> rusqlite::Result<Option<Timestamp>> {
        let oldest: Option<i64> = self
            .conn
            .query_row("SELECT MIN(time) FROM pulls WHERE uid = ?1 AND id IS NULL", [uid], |row| row.get(0))?;
        Ok(oldest.map(from_second))
    }

    /// The pools that have live pulls waiting for their ids, of those this version knows
    pub fn unconfirmed_pools(&self, uid: u32) -> rusqlite::Result<Vec<Pool>> {
        let mut statement = self.conn.prepare("SELECT DISTINCT pool FROM pulls WHERE uid = ?1 AND id IS NULL")?;
        let rows = statement.query_map([uid], |row| known_pool(row, 0))?;
        rows.filter_map(Result::transpose).collect()
    }

    /// Keeps a warp request the capture saw the account `uid` make. Seeing the same request again
    /// changes nothing. An item the game data doesn't know is kept as a 3 star until the history
    /// gives its rarity
    pub fn record_live(&mut self, uid: u32, request: &fribbels::Pull) -> rusqlite::Result<bool> {
        let Some(pool) = Pool::from_gacha_id(request.gacha_id) else {
            return Ok(false);
        };
        let tx = self.conn.transaction()?;
        let time = request.captured_at.as_second();
        let first_item = request.items.first().map_or(0, |item| item.item_id);

        // The counter only ever goes up. A request at or below it that isn't one already kept means
        // the counter can't be trusted: it's kept without it, rather than taken for a kept one
        let mut request_no = request.request_no;
        if let Some(n) = request_no {
            let again: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM pulls WHERE uid = ?1 AND request_no = ?2 AND batch_index = 0
                 AND gacha_id = ?3 AND item_id = ?4 AND ABS(time - ?5) < ?6)",
                params![uid, n, request.gacha_id, first_item, time, SAME_REQUEST_WITHIN.as_secs()],
                |row| row.get(0),
            )?;
            if again {
                return Ok(false);
            }
            let counter: Option<u32> = tx
                .query_row("SELECT request_counter FROM accounts WHERE uid = ?1", [uid], |row| row.get(0))
                .optional()?
                .flatten();
            // An imported CSV can have the number too, without the counter having been seen
            let taken: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM pulls WHERE uid = ?1 AND request_no = ?2)",
                params![uid, n],
                |row| row.get(0),
            )?;
            if taken || counter.is_some_and(|counter| n <= counter) {
                tracing::warn!(
                    uid = uid,
                    n,
                    ?counter,
                    taken,
                    "the warp request counter went back, keeping the request without it"
                );
                request_no = None;
            }
        }
        // Without a counter, a request is known by its banner and second, as `LiveKey` tells them
        // apart
        if request_no.is_none() {
            let seen: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM pulls
                 WHERE uid = ?1 AND gacha_id = ?2 AND time = ?3 AND request_no IS NULL AND sources & ?4 != 0)",
                params![uid, request.gacha_id, time, Sources::LIVE.bits()],
                |row| row.get(0),
            )?;
            if seen {
                return Ok(false);
            }
        }
        if let Some(n) = request_no {
            tx.execute(
                "INSERT INTO accounts (uid, request_counter) VALUES (?1, ?2)
                 ON CONFLICT (uid) DO UPDATE SET request_counter = ?2",
                params![uid, n],
            )?;
        }
        for (index, item) in request.items.iter().enumerate() {
            tx.execute(
                "INSERT INTO pulls (uid, pool, gacha_id, item_id, rarity, time, request_no, batch_index, sources)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    uid,
                    pool.gacha_type(),
                    request.gacha_id,
                    item.item_id,
                    item.rarity.unwrap_or(3),
                    time,
                    request_no,
                    index as u8,
                    Sources::LIVE.bits()
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Adds pulls from the game's history or a backup. Live pulls they turn out to be get their
    /// ids, pulls already kept only note the new source, and the request they were made in if that
    /// wasn't known (a CSV has it for pulls the capture saw)
    pub fn merge_history(&mut self, uid: u32, pulls: &[Pull], from: Sources) -> rusqlite::Result<Merged> {
        let tx = self.conn.transaction()?;
        let mut merged = Merged::default();

        let mut fresh = Vec::new();
        for pull in pulls {
            let Some(id) = pull.id else { continue };
            // Another account's pull, from a backup profile or history that isn't this account's
            if !super::Uid(uid).owns(id) {
                continue;
            }
            let updated = tx.execute("UPDATE pulls SET sources = sources | ?3 WHERE uid = ?1 AND id = ?2", params![
                uid,
                id,
                from.bits()
            ])?;
            if updated == 0 {
                fresh.push(pull.clone());
            }
        }

        merged.confirmed = confirm_live(&tx, uid, &mut fresh, from)?;

        for pull in fresh.iter().filter(|p| p.id.is_some()) {
            merged.added += tx.execute(
                "INSERT OR IGNORE INTO pulls (uid, id, pool, gacha_id, item_id, rarity, time, sources)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    uid,
                    pull.id,
                    pull.pool.gacha_type(),
                    pull.gacha_id,
                    pull.item_id,
                    pull.rarity,
                    pull.time.as_second(),
                    from.bits()
                ],
            )?;
        }

        // A number another pull has already can't be this one's, it's left out
        for pull in pulls {
            if let (Some(id), Some(request_no)) = (pull.id, pull.request_no) {
                tx.execute(
                    "UPDATE OR IGNORE pulls SET request_no = ?3, batch_index = ?4
                     WHERE uid = ?1 AND id = ?2 AND request_no IS NULL",
                    params![uid, id, request_no, pull.batch_index],
                )?;
            }
        }
        number_batches(&tx, uid)?;
        tx.commit()?;
        Ok(merged)
    }

    pub fn set_authkey(&self, uid: u32, key: &HistoryKey, origin: KeyOrigin, obtained_at: Timestamp) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO authkeys (uid, authkey, game_biz, origin, obtained_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![uid, key.authkey, key.game_biz(), origin.as_str(), obtained_at.as_second()],
        )?;
        Ok(())
    }

    pub fn authkey(&self, uid: u32) -> rusqlite::Result<Option<StoredKey>> {
        self.conn
            .query_row(
                "SELECT authkey, game_biz, origin, obtained_at FROM authkeys WHERE uid = ?1",
                [uid],
                |row| {
                    Ok(StoredKey {
                        key: HistoryKey::for_region(row.get::<_, String>(1)? == "hkrpg_cn", row.get(0)?),
                        origin: row
                            .get::<_, String>(2)?
                            .parse()
                            .map_err(|e: String| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, e.into()))?,
                        obtained_at: from_second(row.get(3)?),
                    })
                },
            )
            .optional()
    }

    /// Forgets the account's key once it's no use, rather than keep a secret on disk for nothing
    pub fn delete_authkey(&self, uid: u32) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM authkeys WHERE uid = ?1", [uid])?;
        Ok(())
    }

    /// Drops the account's live pulls in `pools` that were made before `before` (on the clock that
    /// saw them) and still have no id. A sync after that has the history of then,
    /// so the pull is in it and wasn't recognized (with the clock far off, say): it's been kept
    /// from the history already, and would otherwise count twice. Returns how many were dropped
    ///
    /// A correction after a dropped pull moves to the pull before it, so the pity set there still
    /// holds; one at a dropped pull goes with it
    pub fn drop_stale_live(&mut self, uid: u32, pools: &[Pool], before: Timestamp) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut dropped = 0;
        for pool in pools {
            let pool = pool.gacha_type();
            let stale: Vec<(i64, i64)> = tx
                .prepare("SELECT rowid, time FROM pulls WHERE uid = ?1 AND pool = ?2 AND id IS NULL AND time < ?3 ORDER BY time, rowid")?
                .query_map(params![uid, pool, before.as_second()], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for &(rowid, time) in &stale {
                tx.execute("DELETE FROM pulls WHERE rowid = ?1", [rowid])?;
                tx.execute(
                    "DELETE FROM corrections WHERE uid = ?1 AND pool = ?2 AND anchor = ?3 AND place = 'at'",
                    params![uid, pool, rowid],
                )?;
                let earlier: i64 = tx
                    .query_row(
                        "SELECT rowid FROM pulls WHERE uid = ?1 AND pool = ?2 AND (time < ?3 OR (time = ?3 AND rowid < ?4))
                         ORDER BY time DESC, rowid DESC LIMIT 1",
                        params![uid, pool, time, rowid],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(POOL_START);
                // One already there is the user's own, and newer
                tx.execute(
                    "UPDATE OR IGNORE corrections SET anchor = ?4 WHERE uid = ?1 AND pool = ?2 AND anchor = ?3 AND place = 'after'",
                    params![uid, pool, rowid, earlier],
                )?;
                tx.execute("DELETE FROM corrections WHERE uid = ?1 AND pool = ?2 AND anchor = ?3", params![
                    uid, pool, rowid
                ])?;
            }
            dropped += stale.len();
        }
        tx.commit()?;
        Ok(dropped)
    }

    /// The account's corrections, by pool
    pub fn corrections(&self, uid: u32) -> rusqlite::Result<std::collections::HashMap<Pool, Corrections>> {
        let mut statement = self
            .conn
            .prepare("SELECT pool, anchor, place, pity5, pity4, guarantee5, guarantee4, outcome FROM corrections WHERE uid = ?1")?;
        let rows = statement.query_map([uid], |row| {
            let Some(pool) = known_pool(row, 0)? else {
                return Ok(None);
            };
            let place = match row.get::<_, String>(2)?.as_str() {
                "at" => Place::At,
                _ => Place::After,
            };
            let outcome = row.get::<_, Option<String>>(7)?.and_then(|outcome| match outcome.as_str() {
                "won" => Some(Outcome::Won),
                "lost" => Some(Outcome::Lost),
                "guaranteed" => Some(Outcome::Guaranteed),
                _ => None,
            });
            let correction = Correction {
                pity5: row.get(3)?,
                pity4: row.get(4)?,
                guarantee5: row.get(5)?,
                guarantee4: row.get(6)?,
                outcome,
            };
            Ok(Some((pool, (row.get::<_, i64>(1)?, place), correction)))
        })?;
        let mut corrections: std::collections::HashMap<Pool, Corrections> = Default::default();
        for row in rows {
            if let Some((pool, key, correction)) = row? {
                corrections.entry(pool).or_default().insert(key, correction);
            }
        }
        Ok(corrections)
    }

    /// Keeps a correction pinned to the pull in row `anchor` ([`POOL_START`] for before the first),
    /// in place of any there. An empty one removes it
    pub fn set_correction(&self, uid: u32, pool: Pool, anchor: i64, place: Place, correction: &Correction) -> rusqlite::Result<()> {
        if correction.is_empty() {
            self.conn.execute(
                "DELETE FROM corrections WHERE uid = ?1 AND pool = ?2 AND anchor = ?3 AND place = ?4",
                params![uid, pool.gacha_type(), anchor, place_str(place)],
            )?;
            return Ok(());
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO corrections (uid, pool, anchor, place, pity5, pity4, guarantee5, guarantee4, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                uid,
                pool.gacha_type(),
                anchor,
                place_str(place),
                correction.pity5,
                correction.pity4,
                correction.guarantee5,
                correction.guarantee4,
                correction.outcome.and_then(outcome_str),
            ],
        )?;
        Ok(())
    }

    /// Keeps corrections pinned to pulls by the game's id, as an import has them. A pull that isn't
    /// kept is passed over, and one the user corrected already keeps the user's. Returns how many
    /// were kept
    pub fn add_corrections_by_id(&mut self, uid: u32, corrections: &[(Pool, i64, Place, Correction)]) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut kept = 0;
        for (pool, id, place, correction) in corrections {
            let anchor: Option<i64> = tx
                .query_row("SELECT rowid FROM pulls WHERE uid = ?1 AND id = ?2", params![uid, id], |row| {
                    row.get(0)
                })
                .optional()?;
            let Some(anchor) = anchor else { continue };
            kept += tx.execute(
                "INSERT OR IGNORE INTO corrections (uid, pool, anchor, place, pity5, pity4, guarantee5, guarantee4, outcome)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    uid,
                    pool.gacha_type(),
                    anchor,
                    place_str(*place),
                    correction.pity5,
                    correction.pity4,
                    correction.guarantee5,
                    correction.guarantee4,
                    correction.outcome.and_then(outcome_str),
                ],
            )?;
        }
        tx.commit()?;
        Ok(kept)
    }

    #[cfg(test)]
    pub fn set_request_counter(&self, uid: u32, counter: u32) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO accounts (uid, request_counter) VALUES (?1, ?2) ON CONFLICT (uid) DO UPDATE SET request_counter = ?2",
            params![uid, counter],
        )?;
        Ok(())
    }

    pub fn account(&self, uid: u32) -> rusqlite::Result<AccountState> {
        Ok(self
            .conn
            .query_row(
                "SELECT request_counter, last_sync, last_error FROM accounts WHERE uid = ?1",
                [uid],
                |row| {
                    Ok(AccountState {
                        request_counter: row.get(0)?,
                        last_sync: row.get::<_, Option<i64>>(1)?.map(from_second),
                        // Earlier versions stored plain text, which the next sync replaces
                        last_error: row.get::<_, Option<String>>(2)?.and_then(|error| serde_json::from_str(&error).ok()),
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_synced(&self, uid: u32, at: Timestamp, error: Option<&ApiError>) -> rusqlite::Result<()> {
        let error = error.map(|error| serde_json::to_string(error).expect("it's plain data"));
        self.conn.execute(
            "INSERT INTO accounts (uid, last_sync, last_error) VALUES (?1, ?2, ?3)
             ON CONFLICT (uid) DO UPDATE SET last_sync = COALESCE(?2, last_sync), last_error = ?3",
            params![uid, error.is_none().then_some(at.as_second()), error],
        )?;
        Ok(())
    }

    /// Keeps what banners feature. A banner's list from the game replaces one pieced together
    pub fn save_banners(&mut self, banners: &[Banner]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for banner in banners {
            tx.execute(
                "INSERT INTO banners (gacha_id, rate_up, begin, end) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (gacha_id) DO UPDATE SET rate_up = ?2, begin = ?3, end = ?4",
                params![
                    banner.gacha_id,
                    serde_json::to_string(&banner.rate_up).unwrap_or_default(),
                    banner.begin.as_second(),
                    // 0 for no end
                    banner.end.map_or(0, |end| end.as_second())
                ],
            )?;
        }
        tx.commit()
    }

    /// Adds banners from a list made elsewhere ([`super::baked`]). They don't replace what the
    /// game described, only banners pieced together from outcomes, keeping what those give on a
    /// lost 50/50
    pub fn add_known_banners(&mut self, banners: &[Banner]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for banner in banners {
            tx.execute(
                "INSERT INTO banners (gacha_id, rate_up, begin, end) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (gacha_id) DO UPDATE SET rate_up = ?2, begin = ?3, end = ?4 WHERE begin IS NULL",
                params![
                    banner.gacha_id,
                    serde_json::to_string(&banner.rate_up).unwrap_or_default(),
                    banner.begin.as_second(),
                    // 0 for no end
                    banner.end.map_or(0, |end| end.as_second())
                ],
            )?;
        }
        tx.commit()
    }

    /// Adds what outcomes in a backup tell about banners. A banner the game described keeps its
    /// own list of what it features, but learns what it gives on a lost 50/50
    pub fn add_rate_ups(&mut self, rate_ups: &RateUps) -> rusqlite::Result<()> {
        let known = self.rate_ups()?;
        let tx = self.conn.transaction()?;
        let json = |items: &mut dyn Iterator<Item = &u32>| {
            let mut all: Vec<u32> = items.copied().collect();
            all.sort_unstable();
            all.dedup();
            serde_json::to_string(&all).unwrap_or_default()
        };
        for (gacha_id, learned) in rate_ups {
            let before = known.get(gacha_id).cloned().unwrap_or_default();
            let items = json(&mut before.items.iter().chain(&learned.items));
            let off = json(&mut before.not.iter().chain(&learned.not));
            tx.execute(
                "INSERT INTO banners (gacha_id, rate_up, off) VALUES (?1, ?2, ?3)
                 ON CONFLICT (gacha_id) DO UPDATE SET off = ?3, rate_up = CASE WHEN begin IS NULL THEN ?2 ELSE rate_up END",
                params![gacha_id, items, off],
            )?;
        }
        tx.commit()
    }

    /// Banners the game or the baked list described that began by `now`, ended or not
    pub fn begun_banners(&self, now: Timestamp) -> rusqlite::Result<Vec<Banner>> {
        let mut statement = self.conn.prepare(
            "SELECT gacha_id, rate_up, begin, end FROM banners
             WHERE begin IS NOT NULL AND begin <= ?1 ORDER BY gacha_id",
        )?;
        statement
            .query_map([now.as_second()], |row| {
                Ok(Banner {
                    gacha_id: row.get(0)?,
                    rate_up: serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default(),
                    begin: from_second(row.get(2)?),
                    end: Some(row.get::<_, i64>(3)?).filter(|&end| end != 0).map(from_second),
                })
            })?
            .collect()
    }

    pub fn rate_ups(&self) -> rusqlite::Result<RateUps> {
        let mut statement = self.conn.prepare("SELECT gacha_id, rate_up, off FROM banners")?;
        let list = |text: String| serde_json::from_str::<Vec<u32>>(&text).unwrap_or_default().into_iter().collect();
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, Featured {
                    items: list(row.get(1)?),
                    not: list(row.get(2)?),
                }))
            })?
            .collect()
    }
}

fn place_str(place: Place) -> &'static str {
    match place {
        Place::At => "at",
        Place::After => "after",
    }
}

fn outcome_str(outcome: Outcome) -> Option<&'static str> {
    match outcome {
        Outcome::Won => Some("won"),
        Outcome::Lost => Some("lost"),
        Outcome::Guaranteed => Some("guaranteed"),
        Outcome::Unknown | Outcome::None => None,
    }
}

/// A column's pool, `None` (with a warning) for a warp type this version doesn't know
fn known_pool(row: &Row, column: usize) -> rusqlite::Result<Option<Pool>> {
    let gacha_type: u32 = row.get(column)?;
    let pool = Pool::from_gacha_type(gacha_type);
    if pool.is_none() {
        tracing::warn!(gacha_type, "left out a pull from a warp type this version doesn't know");
    }
    Ok(pool)
}

fn load_pulls(conn: &Connection, uid: u32) -> rusqlite::Result<Vec<Pull>> {
    let mut statement = conn
        .prepare("SELECT id, pool, gacha_id, item_id, rarity, time, request_no, batch_index, sources, rowid FROM pulls WHERE uid = ?1")?;
    let rows = statement.query_map([uid], |row| {
        let Some(pool) = known_pool(row, 1)? else {
            return Ok(None);
        };
        Ok(Some(Pull {
            id: row.get(0)?,
            uid,
            pool,
            gacha_id: row.get(2)?,
            item_id: row.get(3)?,
            rarity: row.get(4)?,
            time: from_second(row.get(5)?),
            request_no: row.get(6)?,
            batch_index: row.get(7)?,
            sources: Sources::from_bits_retain(row.get(8)?),
            row: Some(row.get(9)?),
        }))
    })?;
    rows.filter_map(Result::transpose).collect()
}

/// Numbers the pulls of each request by their ids, where the capture didn't: neither the game's
/// history nor a backup says where a pull came in its request. All of the account's pulls are
/// looked at, since a request can be split over two imports, and earlier versions left them at 0
fn number_batches(tx: &Transaction, uid: u32) -> rusqlite::Result<()> {
    let pulls = load_pulls(tx, uid)?;
    let mut update = tx.prepare("UPDATE pulls SET batch_index = ?2 WHERE rowid = ?1")?;
    for group in reconcile::group_requests(&pulls) {
        for (index, &i) in group.iter().enumerate() {
            let pull = &pulls[i];
            if pull.request_no.is_none() && pull.batch_index as usize != index {
                update.execute(params![pull.row, index as u8])?;
            }
        }
    }
    Ok(())
}

/// Gives live pulls that `fresh` history pulls turn out to be their ids, and takes those pulls
/// out of `fresh`. Returns how many live pulls were confirmed
fn confirm_live(tx: &Transaction, uid: u32, fresh: &mut Vec<Pull>, from: Sources) -> rusqlite::Result<usize> {
    if fresh.is_empty() {
        return Ok(0);
    }
    // Live pulls without an id, in the order they were made: by counter, those without one last
    let mut statement = tx.prepare(
        "SELECT rowid, gacha_id, item_id, time, request_no FROM pulls WHERE uid = ?1 AND id IS NULL
         ORDER BY request_no IS NULL, request_no, time, batch_index",
    )?;
    let live: Vec<LiveRow> = statement
        .query_map([uid], |row| {
            Ok(LiveRow {
                rowid: row.get(0)?,
                gacha_id: row.get(1)?,
                item_id: row.get(2)?,
                time: from_second(row.get(3)?),
                request_no: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    drop(statement);

    let pairs = reconcile::confirm(&live, fresh);
    let mut used = HashSet::new();
    for &(l, h) in &pairs {
        let pull = &fresh[h];
        tx.execute(
            "UPDATE pulls SET id = ?2, time = ?3, rarity = ?4, sources = sources | ?5 WHERE rowid = ?1",
            params![live[l].rowid, pull.id, pull.time.as_second(), pull.rarity, from.bits()],
        )?;
        used.insert(h);
    }
    let mut index = 0;
    fresh.retain(|_| {
        let keep = !used.contains(&index);
        index += 1;
        keep
    });
    Ok(pairs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const UID: u32 = 602857786;

    fn history(id: i64, gacha_id: u32, item_id: u32, time: i64) -> Pull {
        Pull {
            id: Some(id),
            uid: UID,
            pool: Pool::from_gacha_id(gacha_id).unwrap(),
            gacha_id,
            item_id,
            rarity: 3,
            time: from_second(time),
            request_no: None,
            batch_index: 0,
            sources: Sources::API,
            row: None,
        }
    }

    /// A request the capture saw, of 3 stars
    fn live(request_no: u32, gacha_id: u32, items: Vec<u32>, time: i64) -> fribbels::Pull {
        fribbels::Pull {
            gacha_id,
            request_no: Some(request_no),
            captured_at: from_second(time),
            banner: None,
            items: items
                .into_iter()
                .map(|item_id| fribbels::PulledItem { item_id, rarity: Some(3) })
                .collect(),
        }
    }

    /// Each pull's request number and place in its request, in the order they were made
    fn requests(store: &Store) -> Vec<(Option<u32>, u8)> {
        let mut pulls = store.pulls(UID).unwrap();
        pulls.sort_by_key(Pull::sort_key);
        pulls.iter().map(|p| (p.request_no, p.batch_index)).collect()
    }

    /// `count` pulls of one request, ids following `first`
    fn ten_pull(first: i64, count: i64, time: i64) -> Vec<Pull> {
        (0..count).map(|n| history(first + n * 100, 2005, 20000 + n as u32, time)).collect()
    }

    const FIRST: i64 = 1777245000000100086;

    #[test]
    fn imported_requests_are_numbered_even_when_split_over_imports() {
        let mut store = Store::open_in_memory().unwrap();
        let mut pulls = ten_pull(FIRST, 10, 1_777_245_000);
        // A single pull a minute later
        pulls.push(history(FIRST + 5000, 2005, 20000, 1_777_245_060));
        store.merge_history(UID, &pulls[4..], Sources::API).unwrap();
        store.merge_history(UID, &pulls, Sources::SRS).unwrap();
        let expected: Vec<(Option<u32>, u8)> = (0..10).chain([0]).map(|index| (None, index)).collect();
        assert_eq!(requests(&store), expected);
    }

    #[test]
    fn pulls_kept_by_an_earlier_version_are_numbered_by_the_next_import() {
        let mut store = Store::open_in_memory().unwrap();
        let pulls = ten_pull(FIRST, 3, 1_777_245_000);
        store.merge_history(UID, &pulls, Sources::SRS).unwrap();
        store.conn.execute("UPDATE pulls SET batch_index = 0", []).unwrap();
        store.merge_history(UID, &pulls[..1], Sources::API).unwrap();
        assert_eq!(requests(&store), [(None, 0), (None, 1), (None, 2)]);
    }

    #[test]
    fn an_import_keeps_the_requests_it_knows() {
        let mut pulls = ten_pull(FIRST, 3, 1_777_245_000);
        let without = pulls.clone();
        for (index, pull) in pulls.iter_mut().enumerate() {
            pull.request_no = Some(1576);
            pull.batch_index = index as u8;
        }
        let expected = [(Some(1576), 0), (Some(1576), 1), (Some(1576), 2)];

        let mut empty = Store::open_in_memory().unwrap();
        empty.merge_history(UID, &pulls, Sources::CSV).unwrap();
        assert_eq!(requests(&empty), expected);

        // Pulls the history gave already learn theirs, and a later import without them forgets none
        let mut synced = Store::open_in_memory().unwrap();
        synced.merge_history(UID, &without, Sources::API).unwrap();
        synced.merge_history(UID, &pulls, Sources::CSV).unwrap();
        synced.merge_history(UID, &without, Sources::API).unwrap();
        assert_eq!(requests(&synced), expected);
    }

    #[test]
    fn a_request_number_already_taken_loses_no_pulls() {
        let mut store = Store::open_in_memory().unwrap();
        let mut pulls = ten_pull(FIRST, 3, 1_777_245_000);
        for pull in &mut pulls {
            pull.request_no = Some(1576);
        }
        let merged = store.merge_history(UID, &pulls, Sources::CSV).unwrap();
        assert_eq!(merged.added, 3);
        assert_eq!(requests(&store), [(Some(1576), 0), (None, 1), (None, 2)]);

        // The capture then sees another request with that number
        assert!(store.record_live(UID, &live(1576, 2005, vec![20005], 1_777_300_000)).unwrap());
        assert_eq!(requests(&store).last(), Some(&(None, 0)));
    }

    #[test]
    fn live_pulls_get_their_ids_when_the_history_catches_up() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.record_live(UID, &live(1576, 2142, vec![20011], 1000)).unwrap());
        assert!(store.record_live(UID, &live(1577, 1001, vec![20000], 1010)).unwrap());
        // Seeing a request twice keeps it once
        assert!(!store.record_live(UID, &live(1577, 1001, vec![20000], 1010)).unwrap());
        assert_eq!(store.unconfirmed(UID).unwrap(), 2);

        let merged = store
            .merge_history(
                UID,
                &[
                    history(1777245000000100086, 1001, 20005, 900),
                    history(1777245000000200086, 2142, 20011, 1001),
                    history(1777245000000300086, 1001, 20000, 1011),
                ],
                Sources::API,
            )
            .unwrap();
        assert_eq!(merged, Merged { added: 1, confirmed: 2 });
        assert_eq!(store.unconfirmed(UID).unwrap(), 0);

        let pulls = store.pulls(UID).unwrap();
        assert_eq!(pulls.len(), 3);
        let confirmed = pulls.iter().find(|p| p.request_no == Some(1577)).unwrap();
        assert_eq!(confirmed.id, Some(1777245000000300086));
        assert_eq!(confirmed.sources, Sources::LIVE | Sources::API);
        assert_eq!(store.account(UID).unwrap().request_counter, Some(1577));

        // The same history again changes nothing
        let again = store
            .merge_history(UID, &[history(1777245000000300086, 1001, 20000, 1011)], Sources::API)
            .unwrap();
        assert_eq!(again, Merged::default());
    }

    #[test]
    fn a_counter_that_goes_back_is_not_taken_for_a_kept_request() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.record_live(UID, &live(1576, 2142, vec![20011], 1000)).unwrap());
        // The same number on another banner, much later: the counter started over
        assert!(
            store
                .record_live(UID, &live(1576, 1001, vec![20000], 1000 + 2 * SAME_REQUEST_WITHIN.as_secs()))
                .unwrap()
        );
        // And lower than the last one
        assert!(
            store
                .record_live(UID, &live(12, 1001, vec![20001], 1000 + 3 * SAME_REQUEST_WITHIN.as_secs()))
                .unwrap()
        );
        assert_eq!(store.unconfirmed(UID).unwrap(), 3);
        // The counter stays where it was
        assert_eq!(store.account(UID).unwrap().request_counter, Some(1576));
        // The first request again is still kept once
        assert!(!store.record_live(UID, &live(1576, 2142, vec![20011], 1005)).unwrap());
    }

    #[test]
    fn two_accounts_can_have_the_same_pull_id() {
        let mut store = Store::open_in_memory().unwrap();
        let other = UID + 100;
        store.merge_history(UID, &[history(100086, 1001, 20000, 5)], Sources::API).unwrap();
        let theirs = Pull {
            uid: other,
            ..history(100086, 1001, 20001, 5)
        };
        assert_eq!(store.merge_history(other, &[theirs], Sources::API).unwrap().added, 1);
        assert_eq!(store.pulls(UID).unwrap()[0].item_id, 20000);
        assert_eq!(store.pulls(other).unwrap()[0].item_id, 20001);
    }

    #[test]
    fn live_pulls_the_history_never_recognized_are_dropped() {
        let mut store = Store::open_in_memory().unwrap();
        store.record_live(UID, &live(1, 1001, vec![20000], 1000)).unwrap();
        store.record_live(UID, &live(2, 2142, vec![20011], 1000)).unwrap();
        store.record_live(UID, &live(3, 1001, vec![20001], 9000)).unwrap();
        // Only the pools synced, and only what's older than the history
        assert_eq!(store.drop_stale_live(UID, &[Pool::Standard], from_second(5000)).unwrap(), 1);
        assert_eq!(store.unconfirmed(UID).unwrap(), 2);
    }

    #[test]
    fn a_version_1_database_gains_corrections() {
        let old = Connection::open_in_memory().unwrap();
        old.execute_batch(SCHEMA).unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        let store = Store::setup(old).unwrap();
        let set = Correction {
            pity5: Some(40),
            ..Default::default()
        };
        store.set_correction(UID, Pool::Character, POOL_START, Place::After, &set).unwrap();
        assert_eq!(store.corrections(UID).unwrap()[&Pool::Character][&(POOL_START, Place::After)], set);
        store
            .set_correction(UID, Pool::Character, POOL_START, Place::After, &Correction::default())
            .unwrap();
        assert!(store.corrections(UID).unwrap().is_empty());
    }

    #[test]
    fn a_correction_after_a_dropped_live_pull_moves_to_the_pull_before() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .merge_history(UID, &[history(1777245000000100086, 1001, 20000, 1000)], Sources::API)
            .unwrap();
        store.record_live(UID, &live(7, 1001, vec![20001], 2000)).unwrap();
        let pulls = store.pulls(UID).unwrap();
        let (kept, live) = (
            pulls.iter().find(|p| p.id.is_some()).unwrap(),
            pulls.iter().find(|p| p.id.is_none()).unwrap(),
        );
        let set = Correction {
            pity5: Some(40),
            ..Default::default()
        };
        store
            .set_correction(UID, Pool::Standard, live.row.unwrap(), Place::After, &set)
            .unwrap();
        assert_eq!(store.drop_stale_live(UID, &[Pool::Standard], from_second(5000)).unwrap(), 1);
        let corrections = store.corrections(UID).unwrap();
        assert_eq!(corrections[&Pool::Standard][&(kept.row.unwrap(), Place::After)], set);
    }

    #[test]
    fn a_sync_error_is_kept_and_plain_text_from_older_versions_is_dropped() {
        let store = Store::open_in_memory().unwrap();
        let synced = from_second(1000);
        store.set_synced(UID, synced, None).unwrap();
        for error in [ApiError::Expired, ApiError::Other(-1, "system \"busy\"".into())] {
            store.set_synced(UID, from_second(2000), Some(&error)).unwrap();
            let account = store.account(UID).unwrap();
            assert_eq!(account.last_error, Some(error));
            assert_eq!(account.last_sync, Some(synced), "a failed sync isn't a sync");
        }
        store
            .conn
            .execute("UPDATE accounts SET last_error = 'the authkey has expired'", [])
            .unwrap();
        assert_eq!(store.account(UID).unwrap().last_error, None);
    }

    #[test]
    fn corrections_from_an_import_are_pinned_by_id_and_leave_the_users_alone() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .merge_history(UID, &[history(1777245000000100086, 2005, 1006, 1000)], Sources::SRS)
            .unwrap();
        let row = store.pulls(UID).unwrap()[0].row.unwrap();
        let at = |pity5| Correction {
            pity5: Some(pity5),
            ..Default::default()
        };
        store.set_correction(UID, Pool::Character, row, Place::At, &at(80)).unwrap();
        let imported = [
            (Pool::Character, 1777245000000100086, Place::At, at(75)),
            (Pool::Character, 1777245000000200086, Place::At, at(10)),
        ];
        assert_eq!(store.add_corrections_by_id(UID, &imported).unwrap(), 0);
        assert_eq!(store.corrections(UID).unwrap()[&Pool::Character][&(row, Place::At)], at(80));
    }

    #[test]
    fn known_banners_fill_in_but_dont_replace_the_games() {
        let mut store = Store::open_in_memory().unwrap();
        let banner = |gacha_id, rate_up: Vec<u32>| Banner {
            gacha_id,
            begin: from_second(1000),
            end: Some(from_second(2000)),
            rate_up,
        };
        store.save_banners(&[banner(2142, vec![1511])]).unwrap();
        store
            .add_rate_ups(&RateUps::from([(2005, Featured {
                items: [1006].into(),
                not: [1003].into(),
            })]))
            .unwrap();
        store
            .add_known_banners(&[banner(2142, vec![1]), banner(2005, vec![1006, 1002])])
            .unwrap();
        let known = store.rate_ups().unwrap();
        assert_eq!(known[&2142].items, [1511].into());
        assert_eq!(known[&2005].items, [1006, 1002].into());
        assert_eq!(known[&2005].not, [1003].into());
        assert_eq!(store.begun_banners(from_second(1500)).unwrap().len(), 2);
    }

    #[test]
    fn a_database_from_a_newer_version_is_refused() {
        let newer = Connection::open_in_memory().unwrap();
        newer.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        assert!(Store::setup(newer).is_err());
    }

    #[test]
    fn a_backup_marks_pulls_it_also_has() {
        let mut store = Store::open_in_memory().unwrap();
        store.merge_history(UID, &[history(100086, 1001, 20000, 5)], Sources::API).unwrap();
        let merged = store
            .merge_history(
                UID,
                &[history(100086, 1001, 20000, 5), history(99986, 1001, 20001, 4)],
                Sources::SRS,
            )
            .unwrap();
        assert_eq!(merged.added, 1);
        let pulls = store.pulls(UID).unwrap();
        assert!(pulls.iter().any(|p| p.sources == Sources::API | Sources::SRS));
        assert_eq!(store.history_ids(UID).unwrap().len(), 1);
    }

    #[test]
    fn keys_and_banners_are_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let key = HistoryKey::for_account(UID, "secret".into());
        store.set_authkey(UID, &key, KeyOrigin::Link, from_second(100)).unwrap();
        let stored = store.authkey(UID).unwrap().unwrap();
        assert_eq!((stored.key, stored.origin), (key, KeyOrigin::Link));
        // A key alone makes an account
        assert_eq!(store.accounts().unwrap(), vec![UID]);
        store.delete_authkey(UID).unwrap();
        assert_eq!(store.authkey(UID).unwrap(), None);

        let mut from_backup = RateUps::new();
        from_backup.insert(2116, Featured {
            items: HashSet::from([1214]),
            not: HashSet::from([21002]),
        });
        store.add_rate_ups(&from_backup).unwrap();
        store
            .save_banners(&[Banner {
                gacha_id: 2142,
                begin: from_second(1),
                end: Some(from_second(2)),
                rate_up: vec![1506],
            }])
            .unwrap();
        let rate_ups = store.rate_ups().unwrap();
        assert!(rate_ups[&2116].items.contains(&1214));
        assert!(rate_ups[&2116].not.contains(&21002));
        assert!(rate_ups[&2142].items.contains(&1506));
    }

    #[test]
    fn a_request_without_a_counter_is_kept_once() {
        let mut store = Store::open_in_memory().unwrap();
        let request = fribbels::Pull {
            request_no: None,
            ..live(0, 1001, vec![20000, 20001], 1010)
        };
        assert!(store.record_live(UID, &request).unwrap());
        assert!(!store.record_live(UID, &request).unwrap());
        assert_eq!(store.unconfirmed(UID).unwrap(), 2);
    }

    #[test]
    fn pulls_from_an_unknown_warp_type_are_left_out() {
        let mut store = Store::open_in_memory().unwrap();
        store.merge_history(UID, &[history(100086, 1001, 20000, 5)], Sources::API).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO pulls (uid, pool, gacha_id, item_id, rarity, time, sources) VALUES (?1, 99, 9001, 20000, 3, 6, ?2)",
                params![UID, Sources::LIVE.bits()],
            )
            .unwrap();
        let pools: Vec<Pool> = store.pulls(UID).unwrap().iter().map(|p| p.pool).collect();
        assert_eq!(pools, [Pool::Standard]);
        assert!(store.unconfirmed_pools(UID).unwrap().is_empty());
    }

    #[test]
    fn banners_are_kept_all_or_none() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON banners WHEN NEW.gacha_id = 9999
                 BEGIN SELECT RAISE(ABORT, 'refused'); END",
            )
            .unwrap();
        let banner = |gacha_id| Banner {
            gacha_id,
            begin: from_second(1),
            end: Some(from_second(2)),
            rate_up: vec![1506],
        };
        assert!(store.save_banners(&[banner(2142), banner(9999)]).is_err());
        let mut learned = RateUps::new();
        for gacha_id in [2116, 9999] {
            learned.insert(gacha_id, Featured {
                items: HashSet::from([1214]),
                not: HashSet::new(),
            });
        }
        assert!(store.add_rate_ups(&learned).is_err());
        assert!(store.rate_ups().unwrap().is_empty());
    }

    #[test]
    fn live_requests_without_a_counter_on_different_banners_in_one_second_stay_apart() {
        let mut store = Store::open_in_memory().unwrap();
        let unnumbered = |gacha_id, item| fribbels::Pull {
            request_no: None,
            ..live(0, gacha_id, vec![item], 1000)
        };
        assert!(store.record_live(UID, &unnumbered(1001, 20000)).unwrap());
        assert!(store.record_live(UID, &unnumbered(2142, 20000)).unwrap());
        let merged = store
            .merge_history(
                UID,
                &[
                    history(1777245000000100086, 1001, 20000, 1000),
                    history(1777245000000300086, 2142, 20000, 1000),
                ],
                Sources::API,
            )
            .unwrap();
        assert_eq!(merged, Merged { added: 0, confirmed: 2 });
    }
}
