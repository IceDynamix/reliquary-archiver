//! Notices from the warp service, for the window. [`Notice::title`] and [`Notice::detail`] format them
//! in its language. The service logs what happens itself, so without the window nothing reads these.

use std::path::PathBuf;

#[cfg(feature = "gui")]
use super::Odds;
use super::Pool;
use super::api::ApiError;
use super::authkey::NoKey;
use super::csv::CsvError;
#[cfg(feature = "gui")]
use crate::i18n::{self, Intl, format_message};

/// Something the warp service did, or couldn't do, that the user should hear about
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The game's web cache had no usable authkey, for this reason
    NoCachedKey(NoKey),
    /// A pasted link has no authkey in it
    NotAHistoryLink,
    /// The authkey works, but its account has never warped
    NoWarps,
    /// The authkey is too old
    KeyExpired,
    /// A new authkey couldn't be checked
    KeyFailed(ApiError),
    /// A new authkey couldn't be saved
    KeySaveFailed(String),
    /// A sync was asked for, but no authkey is kept for the account
    NoKeyToSync,
    /// The kept authkey turned out to be account `other`'s, and was dropped
    KeyOfAnotherAccount {
        other: u32,
    },
    /// The history refused the kept authkey, which was dropped
    KeyRefused(ApiError),
    /// A sync stopped partway. When `retrying`, what synced is kept and the rest is tried again soon
    SyncFailed {
        error: ApiError,
        retrying: bool,
    },
    Synced {
        added: usize,
        confirmed: usize,
        waiting: usize,
    },
    /// The synced pulls couldn't be written to the database
    KeepFailed(String),
    /// A Star Rail Station backup has no warps in it
    BackupEmpty,
    /// A file to import couldn't be read
    Unreadable {
        path: PathBuf,
        error: String,
    },
    /// A file to import isn't a Star Rail Station backup
    NotABackup,
    /// A Star Rail Station profile's pull ids don't end in the account's uid
    ProfileOfAnotherAccount {
        uid: u32,
    },
    SrsImported {
        new: usize,
        known: usize,
    },
    SrsImportFailed(String),
    /// The pulls couldn't be read from the database to export them
    ExportUnreadable(String),
    Exported {
        pulls: usize,
        path: PathBuf,
    },
    ExportFailed {
        path: PathBuf,
        error: String,
    },
    /// A CSV file isn't a warp history
    NotAHistory(CsvError),
    /// A CSV file has no pulls with the game's ids
    NoPullsWithIds,
    /// A CSV file's pull `pull` doesn't end in the account's uid
    PullsOfAnotherAccount {
        pull: i64,
        uid: u32,
    },
    CsvImported {
        new: usize,
        known: usize,
        without_id: usize,
    },
    CsvImportFailed(String),
    /// A correction to the pity couldn't be kept
    CorrectionFailed(String),
}

/// Why warps can't be saved
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    NoFolder,
    CantOpen { path: PathBuf, error: String },
}

#[cfg(feature = "gui")]
impl Unavailable {
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            Unavailable::NoFolder => {
                format_message!(intl, id: "warps.unavailable.no-folder", default_message: "There's no folder to keep the database in")
            }
            Unavailable::CantOpen { path, error } => format_message!(
                intl,
                id: "warps.unavailable.cant-open",
                default_message: "Couldn't open {path}: {error}",
                values: { path: path.display().to_string(), error: error.as_str() },
            ),
        }
    }
}

/// What the warp service is doing
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// A sync was requested, but hasn't reached a pool yet
    Syncing,
    /// `pulls` is the number fetched so far, including earlier pools
    SyncingPool {
        pool: Pool,
        pulls: usize,
    },
    FindingKey,
    CheckingLink,
    CheckingKey,
    ReadingBackup,
}

#[cfg(feature = "gui")]
impl Progress {
    pub fn message(self, intl: &Intl) -> String {
        match self {
            Progress::Syncing => format_message!(intl, id: "warps.progress.syncing", default_message: "Syncing…"),
            Progress::SyncingPool { pool, pulls } => format_message!(
                intl,
                id: "warps.progress.syncing-pool",
                default_message: "Syncing: {warp}… {pulls, number}",
                description: "The warp is one of the pool.*.full messages, pulls is how many were fetched so far",
                values: { warp: pool.full_name(intl), pulls: pulls as u64 },
            ),
            Progress::FindingKey => {
                format_message!(intl, id: "warps.progress.finding-key", default_message: "Looking in the game's cache…")
            }
            Progress::CheckingLink => format_message!(intl, id: "warps.progress.checking-link", default_message: "Checking the link…"),
            Progress::CheckingKey => format_message!(intl, id: "warps.progress.checking-key", default_message: "Checking the authkey…"),
            Progress::ReadingBackup => {
                format_message!(intl, id: "warps.progress.reading-backup", default_message: "Reading the backup…")
            }
        }
    }
}

#[cfg(feature = "gui")]
impl Pool {
    /// The short name, for showing on its own. Use [`Pool::full_name`] inside a message, and
    /// [`Pool::label`] in exports
    pub fn name(self, intl: &Intl) -> String {
        match self {
            Pool::Character => format_message!(
                intl,
                id: "pool.character",
                default_message: "Character",
                description: "Short for pool.character.full, on a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::LightCone => format_message!(
                intl,
                id: "pool.light-cone",
                default_message: "Light cone",
                description: "Short for pool.light-cone.full, on a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::Standard => format_message!(
                intl,
                id: "pool.standard",
                default_message: "Standard",
                description: "Short for pool.standard.full, the game's permanent warp, on a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::CollabCharacter => format_message!(
                intl,
                id: "pool.collab-character",
                default_message: "Collab",
                description: "Short for pool.collab-character.full, a collaboration with another game or show, on a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::CollabLightCone => format_message!(
                intl,
                id: "pool.collab-light-cone",
                default_message: "Collab cone",
                description: "Short for pool.collab-light-cone.full, on a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::Departure => format_message!(
                intl,
                id: "pool.departure",
                default_message: "Departure",
                description: "Short for pool.departure.full, the game's warp for new players, on a narrow ticket. Keep it short, about 12 letters",
            ),
        }
    }

    /// The full name, close to the game's. Set it apart with punctuation inside a message, because
    /// it can't be inflected to fit a sentence
    pub fn full_name(self, intl: &Intl) -> String {
        match self {
            Pool::Character => format_message!(
                intl,
                id: "pool.character.full",
                default_message: "Character event warp",
                description: "The name of a kind of warp in the game",
            ),
            Pool::LightCone => format_message!(
                intl,
                id: "pool.light-cone.full",
                default_message: "Light cone event warp",
                description: "The name of a kind of warp in the game",
            ),
            Pool::Standard => format_message!(
                intl,
                id: "pool.standard.full",
                default_message: "Stellar warp",
                description: "The name of the game's permanent warp",
            ),
            Pool::CollabCharacter => format_message!(
                intl,
                id: "pool.collab-character.full",
                default_message: "Collab warp",
                description: "The warp for characters from a collaboration with another game or show",
            ),
            Pool::CollabLightCone => format_message!(
                intl,
                id: "pool.collab-light-cone.full",
                default_message: "Collab light cone warp",
                description: "The warp for light cones from a collaboration with another game or show",
            ),
            Pool::Departure => format_message!(
                intl,
                id: "pool.departure.full",
                default_message: "Departure warp",
                description: "The name of the game's warp for new players",
            ),
        }
    }
}

#[cfg(feature = "gui")]
impl Odds {
    pub fn message(self, intl: &Intl) -> String {
        match self {
            Odds::FiftyFifty => format_message!(
                intl,
                id: "odds.fifty-fifty",
                default_message: "50/50",
                description: "What players call the odds of a character being the featured one. Shown on its own, and as the odds in other messages, such as \"won the 50/50\"",
            ),
            Odds::SeventyFiveTwentyFive => format_message!(
                intl,
                id: "odds.seventy-five-twenty-five",
                default_message: "75/25",
                description: "What players call the odds of a light cone being the featured one. Shown on its own, and as the odds in other messages, such as \"won the 75/25\"",
            ),
        }
    }
}

/// Whether a notice says something went wrong
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Error,
}

impl Tone {
    pub fn is_error(self) -> bool {
        self == Tone::Error
    }
}

impl Notice {
    pub fn tone(&self) -> Tone {
        match self {
            Notice::NoWarps | Notice::Synced { .. } | Notice::SrsImported { .. } | Notice::Exported { .. } | Notice::CsvImported { .. } => {
                Tone::Info
            }
            _ => Tone::Error,
        }
    }
}

#[cfg(feature = "gui")]
impl Notice {
    pub fn title(&self, intl: &Intl) -> String {
        match self {
            Notice::NoCachedKey(_) => format_message!(intl, id: "notice.no-cached-key.title", default_message: "No authkey found"),
            Notice::NotAHistoryLink => {
                format_message!(intl, id: "notice.not-a-history-link.title", default_message: "That isn't a warp history link")
            }
            Notice::NoWarps => format_message!(intl, id: "notice.no-warps.title", default_message: "No warps on this account"),
            Notice::KeyExpired => format_message!(intl, id: "notice.key-expired.title", default_message: "The authkey has expired"),
            Notice::KeyFailed(_) => format_message!(intl, id: "notice.key-failed.title", default_message: "The authkey didn't work"),
            Notice::KeySaveFailed(_) => {
                format_message!(intl, id: "notice.key-save-failed.title", default_message: "Couldn't save the authkey")
            }
            Notice::NoKeyToSync => format_message!(intl, id: "notice.no-key-to-sync.title", default_message: "No authkey to sync with"),
            Notice::KeyOfAnotherAccount { .. } => {
                format_message!(intl, id: "notice.key-of-another-account.title", default_message: "That authkey belongs to another account")
            }
            Notice::KeyRefused(_) => format_message!(intl, id: "notice.key-refused.title", default_message: "The authkey was refused"),
            Notice::SyncFailed { .. } => format_message!(intl, id: "notice.sync-failed.title", default_message: "Couldn't sync warps"),
            Notice::Synced { .. } => format_message!(intl, id: "notice.synced.title", default_message: "Warps synced"),
            Notice::KeepFailed(_) => {
                format_message!(intl, id: "notice.keep-failed.title", default_message: "Couldn't save the synced warps")
            }
            Notice::BackupEmpty => format_message!(intl, id: "notice.backup-empty.title", default_message: "The backup has no warps in it"),
            Notice::Unreadable { .. } | Notice::NotABackup | Notice::NotAHistory(_) => {
                format_message!(intl, id: "notice.unreadable.title", default_message: "Couldn't import that file")
            }
            Notice::ProfileOfAnotherAccount { .. } => {
                format_message!(intl, id: "notice.profile-of-another-account.title", default_message: "That profile is another account's")
            }
            Notice::SrsImported { .. } => {
                format_message!(intl, id: "notice.srs-imported.title", default_message: "Imported from Star Rail Station")
            }
            Notice::SrsImportFailed(_) => {
                format_message!(intl, id: "notice.srs-import-failed.title", default_message: "Couldn't import the backup")
            }
            Notice::ExportUnreadable(_) => {
                format_message!(intl, id: "notice.export-unreadable.title", default_message: "Couldn't read the warps to export")
            }
            Notice::Exported { .. } => format_message!(intl, id: "notice.exported.title", default_message: "Exported the warp history"),
            Notice::ExportFailed { .. } => {
                format_message!(intl, id: "notice.export-failed.title", default_message: "Couldn't write the CSV")
            }
            Notice::NoPullsWithIds => {
                format_message!(intl, id: "notice.no-pulls-with-ids.title", default_message: "The file has no warps with ids in it")
            }
            Notice::PullsOfAnotherAccount { .. } => {
                format_message!(intl, id: "notice.pulls-of-another-account.title", default_message: "Those are another account's warps")
            }
            Notice::CsvImported { .. } => {
                format_message!(intl, id: "notice.csv-imported.title", default_message: "Imported the warp history")
            }
            Notice::CsvImportFailed(_) => {
                format_message!(intl, id: "notice.csv-import-failed.title", default_message: "Couldn't import the CSV")
            }
            Notice::CorrectionFailed(_) => {
                format_message!(intl, id: "notice.correction-failed.title", default_message: "Couldn't save the change")
            }
        }
    }

    pub fn detail(&self, intl: &Intl) -> Option<String> {
        Some(match self {
            Notice::NoWarps | Notice::BackupEmpty | Notice::NoPullsWithIds => return None,
            Notice::NoCachedKey(NoKey::NotInstalled) => format_message!(
                intl,
                id: "notice.no-cached-key.not-installed",
                default_message: "Couldn't find where the game is installed. Start it once, then try again.",
            ),
            Notice::NoCachedKey(NoKey::NoPages) => {
                format_message!(intl, id: "notice.no-cached-key.no-pages", default_message: "The game hasn't opened any web pages yet.")
            }
            Notice::NoCachedKey(NoKey::NoHistory) => format_message!(
                intl,
                id: "notice.no-cached-key.no-history",
                default_message: "The game hasn't opened its warp history lately. Open Warp → View Details in the game, then try again.",
                description: "Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::NotAHistoryLink => {
                format_message!(intl, id: "notice.not-a-history-link.detail", default_message: "It needs to have an authkey in it")
            }
            Notice::KeyExpired => format_message!(
                intl,
                id: "notice.key-expired.detail",
                default_message: "Open Warp → View Details in the game for a new one",
                description: "Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::KeyFailed(error) | Notice::KeyRefused(error) => error.message(intl),
            Notice::NoKeyToSync => format_message!(
                intl,
                id: "notice.no-key-to-sync.detail",
                default_message: "Open Warp → View Details in the game while the archiver runs",
                description: "Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::KeyOfAnotherAccount { other } => format_message!(
                intl,
                id: "notice.key-of-another-account.detail",
                default_message: "It belongs to UID {other}",
                values: { other: u64::from(*other) },
            ),
            Notice::SyncFailed { error, retrying: true } => format_message!(
                intl,
                id: "notice.sync-failed.retrying",
                default_message: "{error}. What synced so far is saved, the rest is tried again in a few minutes.",
                description: "The error is one of the warps.api messages",
                values: { error: error.message(intl) },
            ),
            Notice::SyncFailed { error, retrying: false } => error.message(intl),
            Notice::Synced { added, confirmed, waiting } => {
                let mut parts = Vec::new();
                if *added > 0 {
                    parts.push(format_message!(
                        intl,
                        id: "notice.synced.added",
                        default_message: "{n, plural, one {# new pull} other {# new pulls}}",
                        description: "In a list with the other notice.synced messages",
                        values: { n: *added as u64 },
                    ));
                }
                if *confirmed > 0 {
                    parts.push(format_message!(
                        intl,
                        id: "notice.synced.confirmed",
                        default_message: "{n, plural, one {# live pull} other {# live pulls}} confirmed",
                        description: "Pulls seen as they were made that the game's history now has too. In a list with the other notice.synced messages",
                        values: { n: *confirmed as u64 },
                    ));
                }
                if *waiting > 0 {
                    parts.push(format_message!(
                        intl,
                        id: "notice.synced.waiting",
                        default_message: "{n, number} still waiting for the history",
                        description: "Pulls seen as they were made that the game's history doesn't have yet. In a list with the other notice.synced messages",
                        values: { n: *waiting as u64 },
                    ));
                }
                if parts.is_empty() {
                    format_message!(intl, id: "notice.synced.up-to-date", default_message: "Already up to date")
                } else {
                    i18n::list(intl, &parts)
                }
            }
            Notice::KeySaveFailed(error)
            | Notice::KeepFailed(error)
            | Notice::SrsImportFailed(error)
            | Notice::ExportUnreadable(error)
            | Notice::CsvImportFailed(error)
            | Notice::CorrectionFailed(error) => error.clone(),
            Notice::Unreadable { path, error } | Notice::ExportFailed { path, error } => format!("{}: {error}", path.display()),
            Notice::NotABackup => {
                format_message!(intl, id: "notice.not-a-backup.detail", default_message: "It isn't a Star Rail Station backup")
            }
            Notice::ProfileOfAnotherAccount { uid } => format_message!(
                intl,
                id: "notice.profile-of-another-account.detail",
                default_message: "Pull IDs don't match UID {uid}",
                values: { uid: u64::from(*uid) },
            ),
            Notice::SrsImported { new, known } | Notice::CsvImported { new, known, without_id: 0 } => format_message!(
                intl,
                id: "notice.imported.detail",
                default_message: "{new, plural, one {# new pull} other {# new pulls}}, {known, number} already saved",
                values: { new: *new as u64, known: *known as u64 },
            ),
            Notice::Exported { pulls, path } => format_message!(
                intl,
                id: "notice.exported.detail",
                default_message: "{pulls, plural, one {# pull} other {# pulls}} to {path}",
                description: "The path is the file they were written to",
                values: { pulls: *pulls as u64, path: path.display().to_string() },
            ),
            Notice::NotAHistory(CsvError::Empty) => format_message!(
                intl,
                id: "notice.not-a-history.empty",
                default_message: "It isn't a warp history: the file is empty",
            ),
            Notice::NotAHistory(CsvError::MissingColumns(columns)) => format_message!(
                intl,
                id: "notice.not-a-history.missing-columns",
                default_message: "It isn't a warp history: it has no {columns} {count, plural, one {column} other {columns}}",
                description: "The columns are a list of names such as gacha_id, count is how many",
                values: {
                    columns: i18n::list(intl, &columns.iter().map(|column| column.to_string()).collect::<Vec<_>>()),
                    count: columns.len() as u64,
                },
            ),
            Notice::NotAHistory(CsvError::BadField { row, column }) => format_message!(
                intl,
                id: "notice.not-a-history.bad-field",
                default_message: "It isn't a warp history: row {row} has no usable {column}",
                description: "The column is a name such as gacha_id",
                values: { row: *row as u64, column: *column },
            ),
            Notice::PullsOfAnotherAccount { pull, uid } => format_message!(
                intl,
                id: "notice.pulls-of-another-account.detail",
                default_message: "Pull {pull} doesn't match UID {uid}",
                description: "The pull is its id, a long number",
                values: { pull: *pull, uid: u64::from(*uid) },
            ),
            Notice::CsvImported { new, known, without_id } => format_message!(
                intl,
                id: "notice.imported.without-id",
                default_message: "{new, plural, one {# new pull} other {# new pulls}}, {known, number} already saved, {skipped, number} without an id skipped (the game's history fills those in)",
                values: { new: *new as u64, known: *known as u64, skipped: *without_id as u64 },
            ),
        })
    }
}
