//! What the warp service has to tell, in words. The service reports a [`Notice`] with what
//! happened; the window and the headless log show it as [`Notice::title`] and [`Notice::detail`].

use std::path::PathBuf;

use super::api::ApiError;
use crate::i18n::t;

/// Something the warp service did, or couldn't do, that the user should hear about
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The game's web cache had no usable authkey, for this reason
    NoCachedKey(String),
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
    KeyOfAnotherAccount { other: u32 },
    /// The history refused the kept authkey, which was dropped
    KeyRefused(ApiError),
    /// A sync stopped partway. When `retrying`, what synced is kept and the rest is tried again soon
    SyncFailed { error: ApiError, retrying: bool },
    Synced { added: usize, confirmed: usize, waiting: usize },
    /// The synced pulls couldn't be written to the database
    KeepFailed(String),
    /// A Star Rail Station backup has no warps in it
    BackupEmpty,
    /// A file to import couldn't be read
    Unreadable { path: Option<PathBuf>, error: String },
    /// A Star Rail Station profile's pull ids don't end in the account's uid
    ProfileOfAnotherAccount { uid: u32 },
    SrsImported { new: usize, known: usize },
    SrsImportFailed(String),
    /// The pulls couldn't be read from the database to export them
    ExportUnreadable(String),
    Exported { pulls: usize, path: PathBuf },
    ExportFailed { path: PathBuf, error: String },
    /// A CSV file isn't a warp history
    NotAHistory(String),
    /// A CSV file has no pulls with the game's ids
    NoPullsWithIds,
    /// A CSV file's pull `pull` doesn't end in the account's uid
    PullsOfAnotherAccount { pull: i64, uid: u32 },
    CsvImported { new: usize, known: usize, without_id: usize },
    CsvImportFailed(String),
    /// A correction to the pity couldn't be kept
    CorrectionFailed(String),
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

/// Where a new authkey comes from
const NEW_KEY_HINT: &str = "Open Warp → View Details in the game for a new one";

impl Notice {
    pub fn tone(&self) -> Tone {
        match self {
            Notice::NoWarps | Notice::Synced { .. } | Notice::SrsImported { .. } | Notice::Exported { .. } | Notice::CsvImported { .. } => {
                Tone::Info
            }
            _ => Tone::Error,
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Notice::NoCachedKey(_) => t("No authkey found"),
            Notice::NotAHistoryLink => t("That isn't a warp history link"),
            Notice::NoWarps => t("No warps on this account"),
            Notice::KeyExpired => t("The authkey has expired"),
            Notice::KeyFailed(_) => t("The authkey didn't work"),
            Notice::KeySaveFailed(_) => t("Couldn't save the authkey"),
            Notice::NoKeyToSync => t("No authkey to sync with"),
            Notice::KeyOfAnotherAccount { .. } => t("That authkey belongs to another account"),
            Notice::KeyRefused(_) => t("The authkey was refused"),
            Notice::SyncFailed { .. } => t("Couldn't sync warps"),
            Notice::Synced { .. } => t("Warps synced"),
            Notice::KeepFailed(_) => t("Couldn't save the synced warps"),
            Notice::BackupEmpty => t("The backup has no warps in it"),
            Notice::Unreadable { .. } | Notice::NotAHistory(_) => t("Couldn't import that file"),
            Notice::ProfileOfAnotherAccount { .. } => t("That profile is another account's"),
            Notice::SrsImported { .. } => t("Imported from Star Rail Station"),
            Notice::SrsImportFailed(_) => t("Couldn't import the backup"),
            Notice::ExportUnreadable(_) => t("Couldn't read the warps to export"),
            Notice::Exported { .. } => t("Exported the warp history"),
            Notice::ExportFailed { .. } => t("Couldn't write the CSV"),
            Notice::NoPullsWithIds => t("The file has no warps with ids in it"),
            Notice::PullsOfAnotherAccount { .. } => t("Those are another account's warps"),
            Notice::CsvImported { .. } => t("Imported the warp history"),
            Notice::CsvImportFailed(_) => t("Couldn't import the CSV"),
            Notice::CorrectionFailed(_) => t("Couldn't save the change"),
        }
    }

    pub fn detail(&self) -> Option<String> {
        Some(match self {
            Notice::NoWarps | Notice::BackupEmpty | Notice::NoPullsWithIds => return None,
            Notice::NoCachedKey(why) => why.clone(),
            Notice::NotAHistoryLink => t("It needs to have an authkey in it").into(),
            Notice::KeyExpired => t(NEW_KEY_HINT).into(),
            Notice::KeyFailed(error) | Notice::KeyRefused(error) => error.to_string(),
            Notice::NoKeyToSync => t("Open Warp → View Details in the game while the archiver runs").into(),
            Notice::KeyOfAnotherAccount { other } => t!("It belongs to UID {other}", other = other),
            Notice::SyncFailed { error, retrying: true } => {
                t!(
                    "{error}. What synced so far is saved, the rest is tried again in a few minutes.",
                    error = error
                )
            }
            Notice::SyncFailed { error, retrying: false } => error.to_string(),
            Notice::Synced { added, confirmed, waiting } => {
                let mut parts = Vec::new();
                if *added > 0 {
                    parts.push(t!("{n} new pulls", n = added));
                }
                if *confirmed > 0 {
                    parts.push(t!("{n} live pulls confirmed", n = confirmed));
                }
                if *waiting > 0 {
                    parts.push(t!("{n} still waiting for the history", n = waiting));
                }
                if parts.is_empty() {
                    t("Already up to date").to_string()
                } else {
                    let separator = if crate::i18n::current() == crate::i18n::Language::Chinese { "，" } else { ", " };
                    parts.join(separator)
                }
            }
            Notice::KeySaveFailed(error)
            | Notice::KeepFailed(error)
            | Notice::SrsImportFailed(error)
            | Notice::ExportUnreadable(error)
            | Notice::CsvImportFailed(error)
            | Notice::CorrectionFailed(error) => error.clone(),
            Notice::Unreadable { path: Some(path), error } | Notice::ExportFailed { path, error } => {
                format!("{}: {error}", path.display())
            }
            Notice::Unreadable { path: None, error } => error.clone(),
            Notice::ProfileOfAnotherAccount { uid } => {
                t!("Pull IDs don't match UID {uid}", uid = uid)
            }
            Notice::SrsImported { new, known } => {
                t!("{new} new pulls, {known} already saved", new = new, known = known)
            }
            Notice::Exported { pulls, path } => {
                t!("{pulls} pulls to {path}", pulls = pulls, path = path.display())
            }
            Notice::NotAHistory(error) => t!("It isn't a warp history: {error}", error = error),
            Notice::PullsOfAnotherAccount { pull, uid } => {
                t!("Pull {pull} doesn't match UID {uid}", pull = pull, uid = uid)
            }
            Notice::CsvImported { new, known, without_id } => {
                let mut detail = t!("{new} new pulls, {known} already saved", new = new, known = known);
                if *without_id > 0 {
                    detail.push_str(&t!(
                        ", {n} without an id skipped (the game's history fills those in)",
                        n = without_id
                    ));
                }
                detail
            }
        })
    }
}
