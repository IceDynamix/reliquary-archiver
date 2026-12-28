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
            Unavailable::NoFolder => format_message!(
                intl,
                id: "warps.unavailable.no-folder",
                default_message: "There's no folder to keep the database in",
                description: "Why the account's warps can't be saved. The database is the file they are kept in. Shown in \"Can't save warps: {error}\", so without a period",
            ),
            Unavailable::CantOpen { path, error } => format_message!(
                intl,
                id: "warps.unavailable.cant-open",
                default_message: "Couldn't open {path}: {error}",
                description: "Why the account's warps can't be saved. The path is the file they are kept in, and the error is in English. Shown in \"Can't save warps: {error}\", so without a period",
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
            Progress::Syncing => format_message!(
                intl,
                id: "warps.progress.syncing",
                default_message: "Syncing…",
                description: "Status while the account's warps are fetched from the game's servers",
            ),
            Progress::SyncingPool { pool, pulls } => format_message!(
                intl,
                id: "warps.progress.syncing-pool",
                default_message: "Syncing: {warp}… {pulls, number}",
                description: "Status while the account's warps are fetched from the game's servers. {warp} is a kind of banner, and the number is how many pulls were fetched so far: Syncing: Character event warp… 1,234",
                values: { warp: pool.full_name(intl), pulls: pulls as u64 },
            ),
            Progress::FindingKey => format_message!(
                intl,
                id: "warps.progress.finding-key",
                default_message: "Looking in the game's cache…",
                description: "Status while the app looks for an authkey, which lets it read the warp history. The cache is files the game keeps",
            ),
            Progress::CheckingLink => format_message!(
                intl,
                id: "warps.progress.checking-link",
                default_message: "Checking the link…",
                description: "Status after the user pasted a link to the game's warp history",
            ),
            Progress::CheckingKey => format_message!(
                intl,
                id: "warps.progress.checking-key",
                default_message: "Checking the authkey…",
                description: "Status while the app tries out a new authkey, which lets it read the game's warp history",
            ),
            Progress::ReadingBackup => format_message!(
                intl,
                id: "warps.progress.reading-backup",
                default_message: "Reading the backup…",
                description: "Status while a file with warps from the website Star Rail Station is read",
            ),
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
                description: "A kind of banner in the game, short for \"Character event warp\". On a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::LightCone => format_message!(
                intl,
                id: "pool.light-cone",
                default_message: "Light cone",
                description: "A kind of banner in the game, short for \"Light cone event warp\". On a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::Standard => format_message!(
                intl,
                id: "pool.standard",
                default_message: "Standard",
                description: "The game's permanent banner, short for \"Stellar warp\". On a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::CollabCharacter => format_message!(
                intl,
                id: "pool.collab-character",
                default_message: "Collab",
                description: "A kind of banner in the game, short for \"Collab warp\", with characters from a collaboration with another game or show. On a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::CollabLightCone => format_message!(
                intl,
                id: "pool.collab-light-cone",
                default_message: "Collab cone",
                description: "A kind of banner in the game, short for \"Collab light cone warp\", with light cones from a collaboration with another game or show. On a narrow ticket. Keep it short, about 12 letters",
            ),
            Pool::Departure => format_message!(
                intl,
                id: "pool.departure",
                default_message: "Departure",
                description: "The game's banner for new players, short for \"Departure warp\". On a narrow ticket. Keep it short, about 12 letters",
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
                description: "A kind of banner in the game, with a featured character. Use the name from the game",
            ),
            Pool::LightCone => format_message!(
                intl,
                id: "pool.light-cone.full",
                default_message: "Light cone event warp",
                description: "A kind of banner in the game, with a featured light cone. Use the name from the game",
            ),
            Pool::Standard => format_message!(
                intl,
                id: "pool.standard.full",
                default_message: "Stellar warp",
                description: "The game's permanent banner. Use the name from the game",
            ),
            Pool::CollabCharacter => format_message!(
                intl,
                id: "pool.collab-character.full",
                default_message: "Collab warp",
                description: "A kind of banner in the game, with characters from a collaboration with another game or show. Use the name from the game",
            ),
            Pool::CollabLightCone => format_message!(
                intl,
                id: "pool.collab-light-cone.full",
                default_message: "Collab light cone warp",
                description: "A kind of banner in the game, with light cones from a collaboration with another game or show. Use the name from the game",
            ),
            Pool::Departure => format_message!(
                intl,
                id: "pool.departure.full",
                default_message: "Departure warp",
                description: "The game's banner for new players. Use the name from the game",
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
            Notice::NoCachedKey(_) => format_message!(
                intl,
                id: "notice.no-cached-key.title",
                default_message: "No authkey found",
                description: "Title of a notification. The authkey is what lets the app read the game's warp history, and the app looked for it in the files the game keeps",
            ),
            Notice::NotAHistoryLink => format_message!(
                intl,
                id: "notice.not-a-history-link.title",
                default_message: "That isn't a warp history link",
                description: "Title of a notification, after the user pasted a link that isn't one to the game's warp history",
            ),
            Notice::NoWarps => format_message!(
                intl,
                id: "notice.no-warps.title",
                default_message: "No warps on this account",
                description: "Title of a notification: the game's history has no warps for the account",
            ),
            Notice::KeyExpired => format_message!(
                intl,
                id: "notice.key-expired.title",
                default_message: "The authkey has expired",
                description: "Title of a notification. The authkey is what lets the app read the game's warp history, and works for about 24 hours",
            ),
            Notice::KeyFailed(_) => format_message!(
                intl,
                id: "notice.key-failed.title",
                default_message: "The authkey didn't work",
                description: "Title of a notification, after the app tried out a new authkey, which lets it read the game's warp history. The reason is under it",
            ),
            Notice::KeySaveFailed(_) => format_message!(
                intl,
                id: "notice.key-save-failed.title",
                default_message: "Couldn't save the authkey",
                description: "Title of a notification. The authkey is what lets the app read the game's warp history. The error from the system is under it",
            ),
            Notice::NoKeyToSync => format_message!(
                intl,
                id: "notice.no-key-to-sync.title",
                default_message: "No authkey to sync with",
                description: "Title of a notification, after the user asked to fetch new warps. The authkey is what lets the app read the game's warp history",
            ),
            Notice::KeyOfAnotherAccount { .. } => format_message!(
                intl,
                id: "notice.key-of-another-account.title",
                default_message: "That authkey belongs to another account",
                description: "Title of a notification. The authkey is what lets the app read the warp history of one game account",
            ),
            Notice::KeyRefused(_) => format_message!(
                intl,
                id: "notice.key-refused.title",
                default_message: "The authkey was refused",
                description: "Title of a notification: the game's server no longer accepts the authkey, which lets the app read the warp history. The reason is under it",
            ),
            Notice::SyncFailed { .. } => format_message!(
                intl,
                id: "notice.sync-failed.title",
                default_message: "Couldn't sync warps",
                description: "Title of a notification: the account's warps couldn't be fetched from the game's servers. The reason is under it",
            ),
            Notice::Synced { .. } => format_message!(
                intl,
                id: "notice.synced.title",
                default_message: "Warps synced",
                description: "Title of a notification: the account's warps were fetched from the game's servers. How many is under it",
            ),
            Notice::KeepFailed(_) => format_message!(
                intl,
                id: "notice.keep-failed.title",
                default_message: "Couldn't save the synced warps",
                description: "Title of a notification: warps were fetched from the game's servers, but couldn't be written to disk. The error is under it",
            ),
            Notice::BackupEmpty => format_message!(
                intl,
                id: "notice.backup-empty.title",
                default_message: "The backup has no warps in it",
                description: "Title of a notification, after the user picked a backup from the website Star Rail Station to import",
            ),
            Notice::Unreadable { .. } | Notice::NotABackup | Notice::NotAHistory(_) => format_message!(
                intl,
                id: "notice.unreadable.title",
                default_message: "Couldn't import that file",
                description: "Title of a notification, after the user picked a file with warps to import. The reason is under it",
            ),
            Notice::ProfileOfAnotherAccount { .. } => format_message!(
                intl,
                id: "notice.profile-of-another-account.title",
                default_message: "That profile is another account's",
                description: "Title of a notification, after the user picked a profile in a backup from the website Star Rail Station. The account is a game account",
            ),
            Notice::SrsImported { .. } => format_message!(
                intl,
                id: "notice.srs-imported.title",
                default_message: "Imported from Star Rail Station",
                description: "Title of a notification: the warps in a backup from the website Star Rail Station were imported. How many is under it",
            ),
            Notice::SrsImportFailed(_) => format_message!(
                intl,
                id: "notice.srs-import-failed.title",
                default_message: "Couldn't import the backup",
                description: "Title of a notification: the warps in a backup from the website Star Rail Station couldn't be saved. The error is under it",
            ),
            Notice::ExportUnreadable(_) => format_message!(
                intl,
                id: "notice.export-unreadable.title",
                default_message: "Couldn't read the warps to export",
                description: "Title of a notification: the account's saved warps couldn't be read, so they weren't exported. The error is under it",
            ),
            Notice::Exported { .. } => format_message!(
                intl,
                id: "notice.exported.title",
                default_message: "Exported the warp history",
                description: "Title of a notification: the account's warps were saved to a CSV file",
            ),
            Notice::ExportFailed { .. } => format_message!(
                intl,
                id: "notice.export-failed.title",
                default_message: "Couldn't write the CSV",
                description: "Title of a notification: the account's warps couldn't be saved to a CSV file. The error is under it",
            ),
            Notice::NoPullsWithIds => format_message!(
                intl,
                id: "notice.no-pulls-with-ids.title",
                default_message: "The file has no warps with ids in it",
                description: "Title of a notification, after the user picked a CSV file to import. Ids are the numbers the game gives to warps",
            ),
            Notice::PullsOfAnotherAccount { .. } => format_message!(
                intl,
                id: "notice.pulls-of-another-account.title",
                default_message: "Those are another account's warps",
                description: "Title of a notification, after the user picked a CSV file to import. \"Those\" are the warps in the file",
            ),
            Notice::CsvImported { .. } => format_message!(
                intl,
                id: "notice.csv-imported.title",
                default_message: "Imported the warp history",
                description: "Title of a notification: the warps in a CSV file were imported. How many is under it",
            ),
            Notice::CsvImportFailed(_) => format_message!(
                intl,
                id: "notice.csv-import-failed.title",
                default_message: "Couldn't import the CSV",
                description: "Title of a notification: the warps in a CSV file couldn't be saved. The error is under it",
            ),
            Notice::CorrectionFailed(_) => format_message!(
                intl,
                id: "notice.correction-failed.title",
                default_message: "Couldn't save the change",
                description: "Title of a notification, after the user changed a pity or how a 50/50 went. The error is under it",
            ),
        }
    }

    pub fn detail(&self, intl: &Intl) -> Option<String> {
        Some(match self {
            Notice::NoWarps | Notice::BackupEmpty | Notice::NoPullsWithIds => return None,
            Notice::NoCachedKey(NoKey::NotInstalled) => format_message!(
                intl,
                id: "notice.no-cached-key.not-installed",
                default_message: "Couldn't find where the game is installed. Start it once, then try again.",
                description: "Under \"No authkey found\" in a notification. \"It\" is the game, which the user has to start",
            ),
            Notice::NoCachedKey(NoKey::NoPages) => format_message!(
                intl,
                id: "notice.no-cached-key.no-pages",
                default_message: "The game hasn't opened any web pages yet.",
                description: "Under \"No authkey found\" in a notification. The app looks for the authkey in what the game's built-in browser saved, which is nothing yet",
            ),
            Notice::NoCachedKey(NoKey::NoHistory) => format_message!(
                intl,
                id: "notice.no-cached-key.no-history",
                default_message: "The game hasn't opened its warp history lately. Open Warp → View Details in the game, then try again.",
                description: "Under \"No authkey found\" in a notification. Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::NotAHistoryLink => format_message!(
                intl,
                id: "notice.not-a-history-link.detail",
                default_message: "It needs to have an authkey in it",
                description: "Under \"That isn't a warp history link\" in a notification. \"It\" is the link. The authkey is a part of it that lets the app read the game's warp history",
            ),
            Notice::KeyExpired => format_message!(
                intl,
                id: "notice.key-expired.detail",
                default_message: "Open Warp → View Details in the game for a new one",
                description: "Under \"The authkey has expired\" in a notification. \"A new one\" is a new authkey. Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::KeyFailed(error) | Notice::KeyRefused(error) => error.message(intl),
            Notice::NoKeyToSync => format_message!(
                intl,
                id: "notice.no-key-to-sync.detail",
                default_message: "Open Warp → View Details in the game while the archiver runs",
                description: "Under \"No authkey to sync with\" in a notification. The archiver is this app. Warp and View Details are buttons in the game, use the names from the game",
            ),
            Notice::KeyOfAnotherAccount { other } => format_message!(
                intl,
                id: "notice.key-of-another-account.detail",
                default_message: "It belongs to UID {other}",
                description: "Under \"That authkey belongs to another account\" in a notification. {other} is that account's UID, its number in the game",
                values: { other: u64::from(*other) },
            ),
            Notice::SyncFailed { error, retrying: true } => format_message!(
                intl,
                id: "notice.sync-failed.retrying",
                default_message: "{error}. What synced so far is saved, the rest is tried again in a few minutes.",
                description: "Under \"Couldn't sync warps\" in a notification. The error is a sentence without its period, such as \"The server asks to slow down\"",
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
                        description: "Under \"Warps synced\" in a notification: how many pulls weren't saved before. On its own, or in a list: 3 new pulls, 2 live pulls confirmed, 1 still waiting for the history",
                        values: { n: *added as u64 },
                    ));
                }
                if *confirmed > 0 {
                    parts.push(format_message!(
                        intl,
                        id: "notice.synced.confirmed",
                        default_message: "{n, plural, one {# live pull} other {# live pulls}} confirmed",
                        description: "Under \"Warps synced\" in a notification: how many pulls the app saw being made are now in the game's history too. On its own, or in a list: 3 new pulls, 2 live pulls confirmed, 1 still waiting for the history",
                        values: { n: *confirmed as u64 },
                    ));
                }
                if *waiting > 0 {
                    parts.push(format_message!(
                        intl,
                        id: "notice.synced.waiting",
                        default_message: "{n, number} still waiting for the history",
                        description: "Under \"Warps synced\" in a notification: how many pulls the app saw being made aren't in the game's history yet. On its own, or in a list: 3 new pulls, 2 live pulls confirmed, 1 still waiting for the history",
                        values: { n: *waiting as u64 },
                    ));
                }
                if parts.is_empty() {
                    format_message!(
                        intl,
                        id: "notice.synced.up-to-date",
                        default_message: "Already up to date",
                        description: "Under \"Warps synced\" in a notification: there were no new warps",
                    )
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
            Notice::NotABackup => format_message!(
                intl,
                id: "notice.not-a-backup.detail",
                default_message: "It isn't a Star Rail Station backup",
                description: "Under \"Couldn't import that file\" in a notification. \"It\" is the file. Star Rail Station is a website that keeps warp histories",
            ),
            Notice::ProfileOfAnotherAccount { uid } => format_message!(
                intl,
                id: "notice.profile-of-another-account.detail",
                default_message: "Pull IDs don't match UID {uid}",
                description: "Under \"That profile is another account's\" in a notification. Pull IDs are numbers the game gives to pulls, which end in the account's UID, its number in the game",
                values: { uid: u64::from(*uid) },
            ),
            Notice::SrsImported { new, known } | Notice::CsvImported { new, known, without_id: 0 } => format_message!(
                intl,
                id: "notice.imported.detail",
                default_message: "{new, plural, one {# new pull} other {# new pulls}}, {known, number} already saved",
                description: "Under \"Imported the warp history\" or \"Imported from Star Rail Station\" in a notification. {new} is how many pulls were added, and {known} how many of the file's pulls the app already had",
                values: { new: *new as u64, known: *known as u64 },
            ),
            Notice::Exported { pulls, path } => format_message!(
                intl,
                id: "notice.exported.detail",
                default_message: "{pulls, plural, one {# pull} other {# pulls}} to {path}",
                description: "Under \"Exported the warp history\" in a notification: how many pulls were written. The path is the file they were written to",
                values: { pulls: *pulls as u64, path: path.display().to_string() },
            ),
            Notice::NotAHistory(CsvError::Empty) => format_message!(
                intl,
                id: "notice.not-a-history.empty",
                default_message: "It isn't a warp history: the file is empty",
                description: "Under \"Couldn't import that file\" in a notification. \"It\" is the CSV file the user picked. A warp history is a list of warps",
            ),
            Notice::NotAHistory(CsvError::MissingColumns(columns)) => format_message!(
                intl,
                id: "notice.not-a-history.missing-columns",
                default_message: "It isn't a warp history: it has no {columns} {count, plural, one {column} other {columns}}",
                description: "Under \"Couldn't import that file\" in a notification. \"It\" is the CSV file the user picked. {columns} is a list of the missing columns' names, such as gacha_id, and {count} is how many, only used to pick the word: it has no gacha_id, time columns",
                values: {
                    columns: i18n::list(intl, &columns.iter().map(|column| column.to_string()).collect::<Vec<_>>()),
                    count: columns.len() as u64,
                },
            ),
            Notice::NotAHistory(CsvError::BadField { row, column }) => format_message!(
                intl,
                id: "notice.not-a-history.bad-field",
                default_message: "It isn't a warp history: row {row} has no usable {column}",
                description: "Under \"Couldn't import that file\" in a notification. \"It\" is the CSV file the user picked. {row} is a row's number, and {column} a column's name such as gacha_id. What's in that field is missing or can't be read",
                values: { row: *row as u64, column: *column },
            ),
            Notice::PullsOfAnotherAccount { pull, uid } => format_message!(
                intl,
                id: "notice.pulls-of-another-account.detail",
                default_message: "Pull {pull} doesn't match UID {uid}",
                description: "Under \"Those are another account's warps\" in a notification. {pull} is a pull's id, a long number that ends in the account's UID, its number in the game",
                values: { pull: *pull, uid: u64::from(*uid) },
            ),
            Notice::CsvImported { new, known, without_id } => format_message!(
                intl,
                id: "notice.imported.without-id",
                default_message: "{new, plural, one {# new pull} other {# new pulls}}, {known, number} already saved, {skipped, number} without an id skipped (the game's history fills those in)",
                description: "Under \"Imported the warp history\" in a notification. {new} is how many pulls were added, {known} how many of the file's pulls the app already had, and {skipped} how many were left out because the file doesn't have the number the game gives each pull. \"Those\" are the skipped ones, which come in when the app syncs with the game's history",
                values: { new: *new as u64, known: *known as u64, skipped: *without_id as u64 },
            ),
        })
    }
}
