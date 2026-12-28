//! The warp tracker's plate on the main window: each warp's pity, and the way into the warp screen
//! (see [`super::warp_screen`]), which has the rest.

use rune::{Cx, El, col, el, icon, row, text};

use super::format::{When, clock, when};
use super::parts::{Tone, kicker, status_dot, stub_perforation, tab, ticket_on};
use crate::gui::icons;
use crate::gui::state::Ui;
use crate::gui::theme::{self, Theme};
use crate::i18n::{self, Intl, format_message};
use crate::warps::Pool;
use crate::warps::notice::Progress;
use crate::warps::stats::{Highlight, PoolStats};

/// The pools the plate shows
const PLATE_POOLS: [Pool; 3] = [Pool::Character, Pool::LightCone, Pool::Standard];

/// The plate on the main window
pub fn plate_view(s: &Ui, cx: &Cx<Ui>, t: &Theme) -> El {
    let intl = &s.intl;
    let summary = s.warps_summary();
    let counters = PLATE_POOLS.map(|pool| counter(pool, summary.and_then(|summary| summary.pool(pool)), intl, t));

    // A warp ticket: the pity on its face, the way in on its stub. All of it opens the warp screen,
    // and the stub lights up to say so. It's the stub that's the button for the keyboard and screen
    // readers, so they still read the numbers
    const STUB: f32 = 56.0;
    let wash = el()
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(STUB)
        .fill(t.secondary.alpha(0.04))
        .group_fill(t.secondary.alpha(0.12));
    let stub = col()
        .key("open-warps")
        .role("button")
        .label(format_message!(
            intl,
            id: "warps.open",
            default_message: "Open the warp screen",
            description: "Name of the card with the account's warps, which opens the screen about them when pressed. Read out by screen readers",
        ))
        .focusable(true)
        .w(STUB)
        .self_stretch()
        .center()
        .on_press(|s: &mut Ui| s.open_warps())
        .child(icon(&icons::CHEVRON, 18.0).color(t.muted).group_color(t.text));
    ticket_on("warps", &["warps-perforation"], Some(el().child(wash)), cx, t)
        .w_full()
        .hover_group()
        .cursor(rune::Cursor::Pointer)
        .on_press(|s: &mut Ui| s.open_warps())
        .child(tab(
            "warps-tab",
            &format_message!(
                intl,
                id: "warps.tab",
                default_message: "Warps",
                description: "Title of the card in the main window about the account's warps, the game's draws for characters and light cones",
            ),
            t.secondary,
            t,
        ))
        .child(
            row()
                .w_full()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(row().w_full().pl(22.0).pr(12.0).pt(8.0).gap(10.0).center_y().children(counters))
                        .child(status_line(s, t).pl(22.0).pr(12.0).pt(8.0).pb(14.0)),
                )
                .child(stub),
        )
        .child(stub_perforation("warps-perforation", STUB, cx, t))
}

/// The plate's pity numbers, smaller than the status plate's figures
const COUNTER: rune::TextStyle = rune::TextStyle::new(26.0, 500.0).lh(30.0).features("'tnum' 1");

/// One pool's pity in big numbers, the 4 star pity under it
fn counter(pool: Pool, stats: Option<&PoolStats>, intl: &Intl, t: &Theme) -> El {
    let (pity5, pity4) = stats.map_or((None, None), |s| (Some(s.pity5), Some(s.pity4)));
    let guaranteed = stats.and_then(|s| s.guarantee5) == Some(true);
    let number = row()
        .gap(3.0)
        .items_end()
        .child(
            text(pity5.map_or("–".to_string(), |p| i18n::number(intl, p)))
                .font(COUNTER)
                .color(if guaranteed { t.accent } else { t.text }),
        )
        .child(
            text(format!("/{}", i18n::number(intl, pool.hard_pity())))
                .font(theme::SMALL)
                .color(t.faint)
                .mb(4.0),
        );
    let four = match pity4 {
        Some(pity) => format_message!(
            intl,
            id: "warps.pity4",
            default_message: "4★ {pity, number}",
            description: "How many warps were made since the last 4-star. In a narrow column, keep it short",
            values: { pity: u64::from(pity) },
        ),
        None => format_message!(
            intl,
            id: "warps.pity4.unknown",
            default_message: "4★ –",
            description: "How many warps were made since the last 4-star, when that isn't known. In a narrow column, keep it short",
        ),
    };
    let mut foot = row().gap(6.0).center_y().child(text(four).font(theme::SMALL).color(t.muted));
    if guaranteed {
        let words = format_message!(
            intl,
            id: "warps.guaranteed",
            default_message: "guaranteed",
            description: "Beside how many warps were made since the last 5-star: the next 5-star is sure to be the featured one",
        );
        foot = foot.child(text(words).font(theme::SMALL).color(t.accent).truncate().min_w(0.0));
    }
    col()
        .key(format!("counter-{}", pool.gacha_type()))
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(kicker(&pool.name(intl), t.muted))
        .child(number)
        .child(foot)
}

/// Where syncing stands, in a line with a dot
pub fn status_line(s: &Ui, t: &Theme) -> El {
    let status = SyncStatus::of(s);
    let tone = status.tone();
    row()
        .key("warps-status")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(status_dot(tone.dot(t), s.warps.busy.is_some(), 6.0, t))
        .child(
            text(status.long(&s.intl))
                .font(theme::SMALL)
                .color(tone.ink(t))
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
}

/// Where syncing warps stands
#[derive(Clone, Debug, PartialEq)]
pub enum SyncStatus {
    /// Warps can't be kept, for this reason
    Unavailable(String),
    /// Something's under way
    Busy(Progress),
    LoggedOut,
    /// Pulls seen live wait for the game's history, which the authkey can fetch, `next` time
    Pending {
        count: usize,
        next: Option<jiff::Timestamp>,
    },
    /// Pulls seen live wait for the game's history, and it takes a new authkey to fetch it
    PendingKey {
        count: usize,
    },
    /// The history was last fetched then
    Synced(When),
    /// Nothing kept yet; new warps will be
    Tracking,
    /// Pulls kept, and it takes a new authkey to fetch the history
    Kept {
        total: usize,
    },
    /// The warps are still being read
    Reading,
}

impl SyncStatus {
    pub fn of(s: &Ui) -> SyncStatus {
        let now = jiff::Timestamp::now();
        if let Some(error) = &s.warps.unavailable {
            return SyncStatus::Unavailable(error.message(&s.intl));
        }
        if let Some(busy) = s.warps.busy {
            return SyncStatus::Busy(busy);
        }
        if s.warps_uid().is_none() {
            return SyncStatus::LoggedOut;
        }
        let Some(summary) = s.warps_summary() else {
            return SyncStatus::Reading;
        };
        let usable = summary.key.as_ref().is_some_and(|key| key.usable(now));
        match (summary.unconfirmed, usable, summary.last_sync) {
            (count @ 1.., true, _) => SyncStatus::Pending {
                count,
                next: summary.next_look,
            },
            (count @ 1.., false, _) => SyncStatus::PendingKey { count },
            (_, true, Some(at)) => SyncStatus::Synced(when(&s.intl, now, at)),
            _ if summary.total == 0 => SyncStatus::Tracking,
            _ => SyncStatus::Kept { total: summary.total },
        }
    }

    /// In words
    pub fn long(&self, intl: &Intl) -> String {
        match self {
            SyncStatus::Unavailable(error) => format_message!(
                intl,
                id: "warps.status.unavailable",
                default_message: "Can't save warps: {error}",
                description: "Status of the account's warps. The error is \"There's no folder to keep the database in\", or \"Couldn't open\" with a path and an error",
                values: { error: error.as_str() },
            ),
            SyncStatus::Busy(progress) => progress.message(intl),
            SyncStatus::LoggedOut => format_message!(
                intl,
                id: "warps.status.logged-out",
                default_message: "Log in, or add your UID on the warp screen",
                description: "Status of the account's warps, when the app doesn't know whose to show. The login is to the game. A UID is an account's number in the game. Also shown in \"{status}. Press to sync\", so without a period",
            ),
            SyncStatus::Pending { count, next: None } => format_message!(
                intl,
                id: "warps.status.pending",
                default_message: "{count, plural, one {# pull} other {# pulls}} pending",
                description: "Status of the account's warps: how many pulls the app saw being made aren't in the game's own history yet. Also shown in \"{status}. Press to sync\", so without a period",
                values: { count: *count as u64 },
            ),
            SyncStatus::Pending { count, next: Some(at) } => format_message!(
                intl,
                id: "warps.status.pending-next",
                default_message: "{count, plural, one {# pull} other {# pulls}} pending · next check {time}",
                description: "Status of the account's warps: how many pulls the app saw being made aren't in the game's own history yet. The time is when it looks again, such as 14:05. Also shown in \"{status}. Press to sync\", so without a period",
                values: { count: *count as u64, time: clock(*at) },
            ),
            SyncStatus::PendingKey { count } => format_message!(
                intl,
                id: "warps.status.pending-key",
                default_message: "{count, plural, one {# pull} other {# pulls}} pending · open Warp → View Details to sync",
                description: "Status of the account's warps: how many pulls the app saw being made aren't in the game's own history yet, and what to do in the game. Warp and View Details are buttons there, use the names from the game. Also shown in \"{status}. Press to sync\", so without a period",
                values: { count: *count as u64 },
            ),
            SyncStatus::Synced(When::Ago(ago)) => format_message!(
                intl,
                id: "warps.status.synced",
                default_message: "Synced {ago}",
                description: "Status of the account's warps: when they were last fetched from the game's history. {ago} is one of \"just now\", \"5 min ago\", \"2 h ago\" and \"3 days ago\". Room for about 25 letters",
                values: { ago: ago.as_str() },
            ),
            SyncStatus::Synced(When::On(date)) => format_message!(
                intl,
                id: "warps.status.synced-on",
                default_message: "Synced {date}",
                description: "Status of the account's warps: when they were last fetched from the game's history, if that's long ago. The date is written as 2026-03-05. Room for about 25 letters",
                values: { date: date.as_str() },
            ),
            SyncStatus::Tracking => format_message!(
                intl,
                id: "warps.status.tracking",
                default_message: "Tracking new warps",
                description: "Status of the account's warps, when none are saved yet: the app saves new ones as they're made. Room for about 25 letters",
            ),
            SyncStatus::Kept { total } => format_message!(
                intl,
                id: "warps.status.kept",
                default_message: "{total, plural, one {# pull} other {# pulls}} · open Warp → View Details to sync",
                description: "Status of the account's warps: how many pulls are saved, and how to fetch more. Warp and View Details are buttons in the game, use the names from the game. Also shown in \"{status}. Press to sync\", so without a period",
                values: { total: *total as u64 },
            ),
            SyncStatus::Reading => format_message!(
                intl,
                id: "warps.status.reading",
                default_message: "Reading your warps…",
                description: "Status while the warps saved for the account load. Room for about 25 letters",
            ),
        }
    }

    /// In a couple of words, for the warp screen's header
    pub fn short(&self, intl: &Intl) -> String {
        match self {
            // Without the warp's name, which would push the count out
            SyncStatus::Busy(Progress::SyncingPool { pulls, .. }) => format_message!(
                intl,
                id: "warps.status.syncing.short",
                default_message: "Syncing… {pulls, number}",
                description: "Status while warps are fetched from the game's servers, with how many pulls were so far. Room for about 25 letters",
                values: { pulls: *pulls as u64 },
            ),
            SyncStatus::Pending { count, .. } | SyncStatus::PendingKey { count } => format_message!(
                intl,
                id: "warps.status.pending.short",
                default_message: "{count, number} waiting",
                description: "Short for \"4 pulls pending\", in the warp screen's header: how many pulls the app saw being made aren't in the game's own history yet. Room for about 25 letters",
                values: { count: *count as u64 },
            ),
            SyncStatus::LoggedOut => format_message!(
                intl,
                id: "warps.status.logged-out.short",
                default_message: "Not logged in",
                description: "Short for \"Log in, or add your UID on the warp screen\", in the warp screen's header. The login is to the game. Room for about 25 letters",
            ),
            SyncStatus::Kept { total } => format_message!(
                intl,
                id: "warps.status.kept.short",
                default_message: "{total, plural, one {# pull} other {# pulls}}",
                description: "Status of the account's warps, in the warp screen's header: how many pulls are saved. Room for about 25 letters",
                values: { total: *total as u64 },
            ),
            other => other.long(intl),
        }
    }

    /// Quiet when there's nothing to say, good when synced, warn when pulls wait, bad when warps
    /// can't be kept
    pub fn tone(&self) -> Tone {
        match self {
            SyncStatus::Unavailable(_) => Tone::Bad,
            SyncStatus::Busy(_) => Tone::Busy,
            SyncStatus::Pending { .. } | SyncStatus::PendingKey { .. } => Tone::Warn,
            SyncStatus::Synced(_) => Tone::Good,
            SyncStatus::LoggedOut | SyncStatus::Tracking | SyncStatus::Kept { .. } | SyncStatus::Reading => Tone::Quiet,
        }
    }
}

/// A key for each of `fives` (in the pool's order, newest first): when it came and what it was,
/// and for another of the same in the same second (a ten pull can give two) how many came before
/// it. A count of the repeats only, so a new 5 star doesn't change the others' keys
pub(super) fn five_keys<'a>(fives: impl IntoIterator<Item = &'a Highlight>) -> Vec<String> {
    let mut seen: std::collections::HashMap<(jiff::Timestamp, u32), usize> = std::collections::HashMap::new();
    fives
        .into_iter()
        .map(|five| {
            let n = seen.entry((five.time, five.item_id)).or_default();
            let key = match *n {
                0 => format!("five-{}-{}", five.time.as_second(), five.item_id),
                n => format!("five-{}-{}-{n}", five.time.as_second(), five.item_id),
            };
            *n += 1;
            key
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_shorten() {
        let intl = crate::i18n::english();
        let synced = SyncStatus::Synced(When::Ago("2 min ago".into()));
        assert_eq!(synced.long(intl), "Synced 2 min ago");
        assert_eq!(synced.short(intl), "Synced 2 min ago");
        let pending = SyncStatus::Pending { count: 4, next: None };
        assert_eq!(pending.long(intl), "4 pulls pending");
        assert_eq!(pending.short(intl), "4 waiting");
        let pending = SyncStatus::PendingKey { count: 1 };
        assert_eq!(pending.long(intl), "1 pull pending · open Warp → View Details to sync");
        assert_eq!(pending.short(intl), "1 waiting");
        assert_eq!(SyncStatus::LoggedOut.short(intl), "Not logged in");
        let syncing = SyncStatus::Busy(Progress::SyncingPool {
            pool: Pool::Character,
            pulls: 1234,
        });
        assert_eq!(syncing.long(intl), "Syncing: Character event warp… 1,234");
        assert_eq!(syncing.short(intl), "Syncing… 1,234");
        let kept = SyncStatus::Kept { total: 1582 };
        assert_eq!(kept.long(intl), "1,582 pulls · open Warp → View Details to sync");
        assert_eq!(kept.short(intl), "1,582 pulls");
    }

    #[test]
    fn five_keys_tell_two_of_the_same_in_one_second_apart() {
        use crate::warps::stats::Outcome;
        let five = |time, item_id| Highlight {
            item_id,
            pity: 80,
            outcome: Outcome::Unknown,
            time: crate::warps::from_second(time),
            confirmed: true,
            row: None,
            correction: None,
        };
        let fives = [five(300, 1), five(200, 7), five(200, 7), five(200, 8), five(100, 7)];
        assert_eq!(five_keys(&fives), [
            "five-300-1",
            "five-200-7",
            "five-200-7-1",
            "five-200-8",
            "five-100-7"
        ]);
        // A newer 5 star leaves the others' keys as they were
        let newer = [five(400, 2), five(300, 1), five(200, 7), five(200, 7)];
        assert_eq!(five_keys(&newer)[1..], ["five-300-1", "five-200-7", "five-200-7-1"]);
    }
}
