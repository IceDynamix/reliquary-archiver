//! The warp screen's second page, under the banner: one warp's whole history. Its numbers across
//! the top, every 5 star as a medallion with the pity it came at, ringed by its 50/50, and the
//! latest pulls. And its third, under that: where the history comes from (the game's history page,
//! Star Rail Station backups), with what may be missing from it.
//!
//! They're pages rather than sheets over the screen: the rail stays beside them, so picking
//! another warp shows that warp's history, and scrolling back up past their top returns to the
//! page over them.

use rune::{Color, Cx, El, Icon, SurfaceFit, Tx, col, el, row, text};
use rune_kit::{IconButton, IconButtonVariant, PopupItem, PopupList, ScrollBar, ScrollBarStyle, TextInput};

use super::{COUNT, GAP, View, figure, outcome_color, pity_text, rise, scrolling};
use crate::gui::art::Art;
use crate::gui::icons;
use crate::gui::state::{PageScroll, Ui, WarpPage, leave_wheel};
use crate::gui::theme::{self, Theme};
use crate::gui::view::format::{When, ago, clock, local, percent, utc, when};
use crate::gui::view::parts::{Pill, dot_sep, kicker, option_row, pill, rule, submit_on_enter, tab, ticket_on};
use crate::gui::view::warps::five_keys;
use crate::i18n::{self, Intl, format_message};
use crate::warps::Pool;
use crate::warps::service::{NO_ACCOUNT, Summary};
use crate::warps::stats::{Correction, Highlight, Outcome, POOL_START, Place};

/// From this wide the page has two columns: the 5 stars, and beside them the latest pulls, both as
/// tall as the page's room and scrolling themselves
const TWO_COLUMNS: f32 = 820.0;
/// The least the columns are tall, in a short window
const COLUMN_MIN_H: f32 = 360.0;
/// Room under the page's last card
const PAGE_FOOT: f32 = 28.0;
/// Between the heading and the cards
const HEADING_GAP: f32 = 22.0;
/// The import and export page's card is no wider, its rows read badly stretched
const SOURCES_MAX_W: f32 = 760.0;
/// A 5 star's medallion, and the room each takes in the grid
const MEDALLION: f32 = 54.0;
const CELL: f32 = 74.0;
/// How many of the latest pulls are listed
const LATEST: usize = 40;
/// And how many when the list scrolls itself
const LATEST_SCROLLED: usize = 150;

/// The page, `width` wide, in a view `room` tall. The warp screen scrolls it
pub(super) fn page(s: &Ui, view: &View, width: f32, room: f32, cx: &Cx<Ui>, t: &Theme) -> El {
    let two_columns = width >= TWO_COLUMNS;
    let side = (width * 0.36).clamp(320.0, 400.0);

    let body = if two_columns {
        // The cards fill what the view has under the heading, and each scrolls itself, so the
        // page ends with them and scrolling one leaves the other where it is
        let heading = cx.layout_size("history-heading").map_or(100.0, |[_, h]| h);
        let tall = (room - heading - HEADING_GAP - PAGE_FOOT).max(COLUMN_MIN_H);
        row()
            .w_full()
            .h(tall)
            .gap(GAP)
            .child(fives_card(s, view, true, cx, t).grow(1.0).min_w(0.0))
            .child(latest_card(s, view, true, cx, t).w(side))
    } else {
        col()
            .w_full()
            .gap(GAP)
            .child(fives_card(s, view, false, cx, t))
            .child(latest_card(s, view, false, cx, t))
    };
    col()
        .key(format!("history-{}", view.pool.gacha_type()))
        .w_full()
        .pb(PAGE_FOOT)
        .gap(HEADING_GAP)
        .child(rise(heading(view, &s.intl, t), 0.0))
        .child(rise(body, 0.08))
}

/// The UID imports go into: typed, or picked from the accounts known in the list under it
fn import_uid_field(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let accounts = s.warp_accounts();
    let open = s.warps.import_list.is_some() && !accounts.is_empty();
    let highlighted = s.warps.import_list.flatten().and_then(|i| accounts.get(i));
    let mut field = TextInput::new(&s.warps.import_uid)
        .label(format_message!(
            intl,
            id: "history.import-uid",
            default_message: "Import into UID",
            description: "Name of the field for the account that imported warps go to, read out by screen readers. A UID is an account's number in the game. \"Import\" is an instruction",
        ))
        .placeholder(format_message!(
            intl,
            id: "history.import-uid.placeholder",
            default_message: "UID",
            description: "In an empty field, for an account's number in the game",
        ))
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(highlighted.map(|uid| format!("import-uid-list-option-{uid}")))
        .on_edit(|s: &mut Ui| &mut s.warps.import_uid)
        .on_key(|s: &mut Ui, ev: &rune::KeyEvent, _| s.import_uid_key(&ev.key))
        // Clicked or tabbed into, the field shows the accounts it can take, and leaving it puts
        // them away. The list has no close of its own: that lays a scrim over the window, the
        // field under it too, which then can't be typed or selected in
        .on_focus_change(|s: &mut Ui, focused, _| match focused {
            true => _ = s.warps.import_list.get_or_insert(None),
            false => s.warps.import_list = None,
        });
    if !accounts.is_empty() {
        let chevron = if open { t.kit.glyph.chevron_up } else { t.kit.glyph.chevron_down };
        field = field.trailing(
            IconButton::new(chevron)
                .variant(IconButtonVariant::Ghost)
                .label(format_message!(
                    intl,
                    id: "history.import-uid.accounts-button",
                    default_message: "Accounts",
                    description: "Button that opens the list of known accounts, for screen readers",
                ))
                .on_press(|s: &mut Ui| s.toggle_import_list())
                .build(&t.kit)
                // Open, the button would take a pressed fill, the chevron already says so
                .expanded(open)
                .key("import-uid-accounts")
                // The field keeps focus, so a press doesn't close the list as the field is left
                .preserve_focus_on_press(true)
                // As far from the field's right edge as from its top and bottom
                .mr(-(FIELD_PADDING_X - FIELD_INSET)),
        );
    }

    if open {
        let current = s.import_target();
        PopupList::new("import-uid-list", "import-uid")
            .side(rune::Side::Bottom)
            .label(format_message!(
                intl,
                id: "history.import-uid.accounts",
                default_message: "Accounts",
                description: "Names the list of known accounts, for screen readers",
            ))
            .open(true)
            .width(IMPORT_UID_W)
            // The rows' text lines up with the field's
            .padding(FIELD_PADDING_X - LIST_ROW_PADDING_X)
            .items(accounts.iter().map(|uid| {
                PopupItem::new(uid.to_string(), uid.to_string()).trailing(
                    rune::icon(t.kit.glyph.check_small, 14.0)
                        .color(t.kit.c.icon_base)
                        .opacity(if current == Some(*uid) { 1.0 } else { 0.0 }),
                )
            }))
            .active(s.warps.import_list.flatten())
            .on_active(|s: &mut Ui, i| s.warps.import_list = Some(Some(i)))
            .on_choose(|s: &mut Ui, chosen: &str, _| {
                if let Ok(uid) = chosen.parse() {
                    s.pick_import_uid(uid);
                }
            })
            .build(&t.kit, layer);
    }
    field.build(&t.kit).key("import-uid").w(IMPORT_UID_W)
}

/// How wide the import's UID field is, and the list of accounts under it
const IMPORT_UID_W: f32 = 170.0;
/// rune_kit's text field: how far in its text starts, and how much taller it is than the regular
/// icon button inside it, on each side
const FIELD_PADDING_X: f32 = 8.0;
const FIELD_INSET: f32 = 2.0;
/// rune_kit's popup list rows: how far in their text starts
const LIST_ROW_PADDING_X: f32 = 8.0;

/// The page under the history: where it comes from, the game's history page and Star Rail Station
/// backups, with what may be missing, and the pick of a backup's profile when one waits. It's the
/// account's, the same whichever warp is picked
pub(super) fn import_export_page(s: &Ui, view: &View, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let title = format_message!(
        intl,
        id: "history.sources.title",
        default_message: "Warp history",
        description: "Heading of the page that imports and exports warps, before \"Import / Export\". The history is every warp the account made",
    );
    let page = format_message!(
        intl,
        id: "history.sources.page",
        default_message: "Import / Export",
        description: "Heading of the page that imports and exports warps, after \"Warp history\". Both words are nouns",
    );
    let to_history = format_message!(
        intl,
        id: "history.sources.to-history",
        default_message: "History",
        description: "Button to the page with every warp made on a kind of banner",
    );
    let heading = row()
        .gap(10.0)
        .w_full()
        .center_y()
        .child(kicker(&title, view.accent))
        .child(dot_sep(t))
        .child(kicker(&page, t.muted))
        .child(el().grow(1.0))
        .child(page_link(
            "import-export-to-history",
            &to_history,
            Some(&icons::LIST),
            WarpPage::History,
            t,
        ));
    col()
        .key("history-import-export-page")
        .w_full()
        .max_w(SOURCES_MAX_W)
        .pb(PAGE_FOOT)
        .gap(HEADING_GAP)
        .child(rise(heading, 0.0))
        .child(rise(import_export_card(s, view.summary, cx, t, layer), 0.08))
}

/// For an account with no warps kept yet: how the history fills in, and where from
pub(super) fn empty(s: &Ui, summary: &Summary, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let title = format_message!(
        intl,
        id: "history.empty.title",
        default_message: "No warps yet",
        description: "Heading of the page with the account's warps, when none are saved",
    );
    let detail = format_message!(
        intl,
        id: "history.empty.detail",
        default_message: "New warps are saved automatically. For the last 6 months, open Warp → View Details in the game. For older ones, import a Star Rail Station backup.",
        description: "Under \"No warps yet\", how to get them. Warp and View Details are buttons in the game, use the names from the game. \"Older ones\" are warps older than 6 months. Star Rail Station is a website that keeps warp histories",
    );
    col()
        .key("history-empty")
        .w_full()
        .gap(GAP)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(text(title).font(theme::HEADLINE).color(t.text))
                .child(text(detail).font(theme::BODY).color(t.muted).wrap()),
        )
        .child(import_export_card(s, summary, cx, t, layer))
}

/// The import and export card, with the pick of a backup's profile when one waits
fn import_export_card(s: &Ui, summary: &Summary, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) -> El {
    // No tab: the page's heading already names it. The top pads out to match the bottom
    let mut card = ticket_on("history-import-export-card", &[], None, cx, t).w_full().pt(8.0);
    if let Some(pick) = &s.warps.choose {
        card = card.child(profile_picker(pick, &s.intl, t).px(22.0).pt(12.0));
    }
    card.child(import_export(s, summary, t, layer).px(22.0).pt(12.0).pb(20.0))
}

/// A card on the page: a ticket with its name on a tab
fn card(key: &str, title: &str, tint: Color, cx: &Cx<Ui>, t: &Theme) -> El {
    ticket_on(key, &[], None, cx, t)
        .w_full()
        .child(tab(&format!("{key}-tab"), title, tint, t))
}

/// The warp's name, and its numbers in a row
fn heading(view: &View, intl: &Intl, t: &Theme) -> El {
    let stats = view.stats;
    let warps = format_message!(
        intl,
        id: "history.figure.warps",
        default_message: "{count, plural, one {warp} other {warps}}",
        description: "Caption under how many warps the account made on this kind of banner, which is large. A warp is a single draw",
        values: { count: stats.total as u64 },
    );
    let fives = format_message!(
        intl,
        id: "history.figure.fives",
        default_message: "{count, plural, one {5-star} other {5-stars}}",
        description: "Caption under how many 5-stars the account got, which is large",
        values: { count: stats.count5 as u64 },
    );
    let fours = format_message!(
        intl,
        id: "history.figure.fours",
        default_message: "{count, plural, one {4-star} other {4-stars}}",
        description: "Caption under how many 4-stars the account got, which is large",
        values: { count: stats.count4 as u64 },
    );
    let mut figures = vec![
        figure(i18n::number(intl, stats.total), &warps, t),
        figure(i18n::number(intl, stats.count5), &fives, t),
        figure(i18n::number(intl, stats.count4), &fours, t),
    ];
    if let Some(avg) = stats.avg_pity5 {
        let words = format_message!(
            intl,
            id: "history.figure.average",
            default_message: "average 5-star pity",
            description: "Caption under how many warps a 5-star took on average, which is large",
        );
        figures.push(figure(i18n::tenths(intl, avg.into()), &words, t));
    }
    if stats.played5 > 0 {
        let words = format_message!(
            intl,
            id: "history.figure.won",
            default_message: "won {won, number} of {played, plural, one {# {odds}} other {# {odds}s}}",
            description: "Caption under the share of 50/50s won, a large percentage: won 3 of 6 50/50s. Won means the 5-star was the featured one. The odds are 75/25 on light cone banners",
            values: { won: stats.won5 as u64, played: stats.played5 as u64, odds: view.pool.odds().message(intl) },
        );
        figures.push(figure(percent(intl, stats.won5 as f64 / stats.played5 as f64), &words, t));
    }
    let title = view.pool.full_name(intl);
    let page = format_message!(
        intl,
        id: "history.page",
        default_message: "History",
        description: "Heading of the page with every warp made on a kind of banner, after the banner's name: Character event warp • History",
    );
    col()
        .key("history-heading")
        .w_full()
        .gap(14.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                // The buttons go under the name when it's too long for them, as in some languages
                .flex_wrap()
                .child(
                    row()
                        .grow(1.0)
                        .gap(10.0)
                        .center_y()
                        .child(kicker(&title, view.accent))
                        .child(dot_sep(t))
                        .child(kicker(&page, t.muted)),
                )
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(set_pity_link(view, intl, t))
                        .child(import_export_link(intl, t)),
                ),
        )
        .child(row().w_full().gap(30.0).flex_wrap().children(figures))
}

/// A button in the history's heading that sets the pity now, for when the history is missing pulls
fn set_pity_link(view: &View, intl: &Intl, t: &Theme) -> El {
    let pool = view.pool;
    let label = format_message!(
        intl,
        id: "history.edit-pity",
        default_message: "Edit pity",
        description: "Button that opens a dialog of the same name, to set how many warps were made since the last 5-star. An instruction",
    );
    let mut link = pill("history-set-pity", &label, Pill::Quiet);
    link = link.glyph(&icons::EDIT);
    link.enabled(view.summary.uid != NO_ACCOUNT)
        .build(t, move |s: &mut Ui, _| s.edit_counters(pool, false))
        .h(28.0)
        .my(-6.0)
        .help(format_message!(
            intl,
            id: "history.edit-pity.help",
            default_message: "Set the pity and guarantee from now on, when the history is missing pulls",
            description: "Tooltip of the button \"Edit pity\". The guarantee is whether the next 5-star is sure to be the featured one. Pulls are missing when the app didn't see them and the game's history no longer has them",
        ))
}

/// A button down to the import and export page from the history's heading. How complete the history is
/// shows on that page, so the button stays quiet
fn import_export_link(intl: &Intl, t: &Theme) -> El {
    let label = format_message!(
        intl,
        id: "history.to-import-export",
        default_message: "Import / Export",
        description: "Button to the page that imports and exports warps",
    );
    page_link("history-to-import-export", &label, None, WarpPage::ImportExport, t).help(format_message!(
        intl,
        id: "history.to-import-export.help",
        default_message: "Import a backup, or export the history",
        description: "Tooltip of the button \"Import / Export\". The history is every warp the account made, and a backup is a file with warps from elsewhere. Both verbs are instructions",
    ))
}

/// A quiet button in a page's heading to the page `to`, no taller than the heading's line
fn page_link(key: &str, label: &str, glyph: Option<&'static Icon>, to: WarpPage, t: &Theme) -> El {
    let mut link = pill(key, label, Pill::Quiet);
    if let Some(glyph) = glyph {
        link = link.glyph(glyph);
    }
    link.build(t, move |s: &mut Ui, _| s.warps.page = to).h(28.0).my(-6.0)
}

/// Every 5 star, newest first, as a medallion: the character or light cone, ringed by how its
/// 50/50 went, with the pity it came at under it. When it `scrolls` the card fills the column it's
/// in and the medallions scroll within it, the legend staying under them
fn fives_card(s: &Ui, view: &View, scrolls: bool, cx: &Cx<Ui>, t: &Theme) -> El {
    let intl = &s.intl;
    let stats = view.stats;
    let title = format_message!(
        intl,
        id: "history.fives.title",
        default_message: "5-stars",
        description: "Title of the card with every 5-star the account got on this kind of banner",
    );
    let card = card("history-fives-card", &title, view.accent, cx, t);
    if stats.fives.is_empty() {
        let none = format_message!(
            intl,
            id: "history.fives.none",
            default_message: "No 5-stars here yet",
            description: "In the card with every 5-star the account got on this kind of banner, when there are none",
        );
        let none = text(none).font(theme::BODY).color(t.muted);
        return card.child(col().w_full().px(22.0).pt(16.0).pb(20.0).child(none));
    }
    let keys = five_keys(&stats.fives);
    let medallions = stats.fives.iter().zip(keys).map(|(five, key)| medallion(s, view, five, key, t));
    let grid = row().key("history-fives").w_full().flex_wrap().children(medallions);
    let legend = view.pool.has_rate_up().then(|| legend(view.pool, intl, t).px(22.0).pb(20.0));
    if !scrolls {
        let grid = col()
            .w_full()
            .px(22.0)
            .pt(16.0)
            .pb(if legend.is_some() { 16.0 } else { 20.0 })
            .child(grid);
        return card.child(grid).children(legend);
    }
    let grid = col().w_full().px(22.0).pt(16.0).pb(4.0).child(grid);
    let grid = own_scroll("history-fives-scroll", grid, &s.warps.fives_scroll, t)
        .grow(1.0)
        .min_h(0.0);
    card.min_h(0.0).child(grid).children(legend.map(|legend| legend.pt(12.0)))
}

fn medallion(s: &Ui, view: &View, five: &Highlight, key: String, t: &Theme) -> El {
    let intl = &s.intl;
    let name = view.summary.name(five.item_id, intl);
    let ring = outcome_color(five.outcome, t);
    let mut about = vec![
        name.clone(),
        pity_text(intl, view.pool, five.pity, five.outcome),
        local(five.time, "%Y-%m-%d"),
    ];
    if !five.confirmed {
        about.push(format_message!(
            intl,
            id: "history.five.live",
            default_message: "seen live, not in the game's history yet",
            description: "The app saw this 5-star being pulled. In a row of facts about a 5-star: Lynx · pity 71 · 2026-03-05 · seen live, not in the game's history yet",
        ));
    }
    if five.correction.is_some() {
        about.push(format_message!(
            intl,
            id: "history.five.corrected",
            default_message: "corrected",
            description: "The user changed this 5-star's pity or 50/50 by hand. In a row of facts about a 5-star: Lynx · pity 71 · 2026-03-05 · corrected",
        ));
    }

    let inner = MEDALLION - 6.0;
    let mut face = el()
        .size(inner, inner)
        .radius(inner / 2.0)
        .clip_rounded(inner / 2.0)
        .fill(t.text.alpha(0.08));
    if let Some(image) = s.art.as_ref().and_then(|art| art.get(Art::Icon(five.item_id))) {
        face = face.pixels_fit(image.pixels(), SurfaceFit::Fill);
    }
    let pity = row()
        .gap(4.0)
        .center_y()
        .child(text(i18n::number(intl, five.pity)).font(COUNT).color(ring))
        .children((!five.confirmed).then(|| {
            let live = format_message!(
                intl,
                id: "history.five.live-badge",
                default_message: "LIVE",
                description: "A small mark on a 5-star the app saw being pulled, that isn't in the game's own history yet. As on a live broadcast. Room for about 5 letters",
            );
            text(live).font(theme::KICKER).color(t.warn)
        }))
        .children(five.correction.is_some().then(|| edited_mark(intl, t)));
    let mut cell = col().key(key).w(CELL).pb(14.0).gap(5.0).items_center().help(i18n::facts(&about));
    if let Some(row) = five.row {
        let pool = view.pool;
        cell = cell
            .role("button")
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.edit_pull(pool, row));
    }
    cell.child(
        el().size(MEDALLION, MEDALLION)
            .radius(MEDALLION / 2.0)
            .center()
            .border(2.0, ring.alpha(if five.confirmed { 0.9 } else { 0.45 }))
            .child(face),
    )
    .child(pity)
    .child(text(name).font(theme::SMALL).color(t.muted).truncate().max_w(CELL - 4.0))
}

fn legend(pool: Pool, intl: &Intl, t: &Theme) -> El {
    let entry = |label: String, outcome: Outcome| {
        row()
            .gap(6.0)
            .center_y()
            .child(el().size(8.0, 8.0).radius(4.0).border(1.5, outcome_color(outcome, t)))
            .child(text(label).font(theme::SMALL).color(t.faint))
    };
    row()
        .gap(16.0)
        .flex_wrap()
        .child(entry(
            format_message!(
                intl,
                id: "history.legend.won",
                default_message: "Won the {odds}",
                description: "Explains a color of 5-stars: they were the featured one. The odds for that are 50/50, or 75/25 on light cone banners: Won the 50/50",
                values: { odds: pool.odds().message(intl) },
            ),
            Outcome::Won,
        ))
        .child(entry(
            format_message!(
                intl,
                id: "history.legend.guaranteed",
                default_message: "Guaranteed",
                description: "Explains a color of 5-stars: there was no 50/50, they were sure to be the featured one",
            ),
            Outcome::Guaranteed,
        ))
        .child(entry(
            format_message!(
                intl,
                id: "history.legend.lost",
                default_message: "Lost the {odds}",
                description: "Explains a color of 5-stars: they weren't the featured one. The odds for that are 50/50, or 75/25 on light cone banners: Lost the 50/50",
                values: { odds: pool.odds().message(intl) },
            ),
            Outcome::Lost,
        ))
}

/// The latest pulls, newest first, with the pity the 5 stars came at. When it `scrolls` the card
/// fills the column it's in and the list scrolls within it, before the page turns
fn latest_card(s: &Ui, view: &View, scrolls: bool, cx: &Cx<Ui>, t: &Theme) -> El {
    let intl = &s.intl;
    let now = jiff::Timestamp::now();
    let stats = view.stats;
    let shown = if scrolls { LATEST_SCROLLED } else { LATEST };
    let pool = view.pool;
    let mut rows = Vec::new();
    for (i, recent) in stats.recent.iter().take(shown).enumerate() {
        let crate::warps::stats::RecentPull {
            pull,
            pity,
            outcome,
            correction,
            set_after,
        } = recent;
        // Newest first: what was set after a pull comes above it
        if let Some(set) = set_after {
            let row = pull.row.unwrap_or(POOL_START);
            let words = format_message!(
                intl,
                id: "history.latest.set-after",
                default_message: "Pity set to {counters}",
                description: "In a list of pulls, where the user set the pity by hand. The counters are what was set, one or more of the 5-star pity, the 4-star pity and \"guaranteed\": Pity set to 5★ 45 · 4★ 3 · guaranteed",
                values: { counters: describe(pool, set, intl) },
            );
            rows.push(marker(&format!("set-after-{i}"), words, pool, row, i == 0, intl, t));
        }
        let tint = match pull.rarity {
            5 => outcome_color(*outcome, t),
            4 => rune::oklch(0.68, 0.13, 300.0),
            _ => t.line,
        };
        let name_color = match pull.rarity {
            5 => t.text,
            4 => t.text.alpha(0.88),
            _ => t.muted,
        };
        let mut line = row()
            .key(format!("latest-{i}"))
            .w_full()
            .h(28.0)
            .gap(10.0)
            .center_y()
            .child(el().w(3.0).h(16.0).radius(1.5).fill(tint))
            .child(
                text(view.summary.name(pull.item_id, intl))
                    .font(if pull.rarity == 5 { theme::LABEL } else { theme::SMALL })
                    .color(name_color)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        if pull.id.is_none() {
            line = line.child(super::live_badge(t.warn, intl).help(format_message!(
                intl,
                id: "history.latest.live.help",
                default_message: "Not yet in the game's history",
                description: "Tooltip of the mark \"LIVE\" on a pull the app saw being made. The game's own history is some time behind",
            )));
        }
        if correction.is_some() {
            line = line.child(edited_mark(intl, t));
        }
        let pity = if pull.rarity == 5 {
            i18n::number(intl, *pity)
        } else {
            String::new()
        };
        line = line
            .child(text(pity).font(COUNT).color(tint).w(30.0).align(rune::Align::End))
            .child(
                text(ago(intl, now, pull.time))
                    .font(theme::SMALL)
                    .color(t.faint)
                    .w(84.0)
                    .align(rune::Align::End),
            );
        // A 4 or 5 star's pity and 50/50 can be corrected
        if let (Some(row), 4 | 5) = (pull.row, pull.rarity) {
            line = line
                .role("button")
                .focusable(true)
                .radius(6.0)
                .hover(t.text.alpha(0.05))
                .cursor(rune::Cursor::Pointer)
                .help(format_message!(
                    intl,
                    id: "history.latest.correct.help",
                    default_message: "Correct its pity or {odds}",
                    description: "Tooltip on a 5-star or 4-star in a list of pulls, which opens a dialog to change its pity or how its 50/50 went. The odds are 50/50, or 75/25 on light cone banners. \"Correct\" is a verb",
                    values: { odds: pool.odds().message(intl) },
                ))
                .on_press(move |s: &mut Ui| s.edit_pull(pool, row));
        }
        rows.push(line);
    }
    // At the oldest end: what was carried in, or that it may not be the start
    if stats.recent.len() <= shown {
        if let Some(carried) = &stats.carried_in {
            let words = format_message!(
                intl,
                id: "history.latest.carried-in",
                default_message: "Before the first pull: {counters}",
                description: "In a list of pulls, before the oldest: the pity the user set for the pulls made before it. The counters are one or more of the 5-star pity, the 4-star pity and \"guaranteed\": Before the first pull: 5★ 45 · 4★ 3 · guaranteed",
                values: { counters: describe(pool, carried, intl) },
            );
            rows.push(marker("carried-in", words, pool, POOL_START, false, intl, t));
        } else if stats.starts_unknown {
            let words = format_message!(
                intl,
                id: "history.latest.starts-unknown",
                default_message: "The history may start partway, so its first pity can be short.",
                description: "In a list of pulls, before the oldest. The history may be missing earlier pulls, so the first 5-star may have taken more pulls than are counted. \"Short\" is too low",
            );
            let set = format_message!(
                intl,
                id: "history.latest.set-start",
                default_message: "Set",
                description: "Button after \"The history may start partway, so its first pity can be short.\", that sets the pity from before the first pull. A verb",
            );
            rows.push(
                row()
                    .key("starts-unknown")
                    .w_full()
                    .pt(8.0)
                    .gap(8.0)
                    .center_y()
                    .child(text(words).font(theme::SMALL).color(t.faint).wrap().grow(1.0).min_w(0.0))
                    .child(
                        pill("set-carried-in", &set, Pill::Quiet)
                            .build(t, move |s: &mut Ui, _| s.edit_counters(pool, true))
                            .h(26.0),
                    ),
            );
        }
    }
    let body = if stats.recent.is_empty() {
        let none = format_message!(
            intl,
            id: "history.latest.none",
            default_message: "No pulls yet",
            description: "In the card \"Latest pulls\", when the account has none on this kind of banner",
        );
        col().child(text(none).font(theme::BODY).color(t.muted))
    } else {
        col().key("latest-rows").w_full().children(rows)
    };
    let body = body.px(22.0).pt(12.0).pb(16.0);
    let title = format_message!(
        intl,
        id: "history.latest.title",
        default_message: "Latest pulls",
        description: "Title of the card with the account's newest pulls on this kind of banner",
    );
    let card = card("history-latest-card", &title, t.secondary, cx, t);
    if !scrolls {
        return card.child(body);
    }
    let list = own_scroll("latest-scroll", body, &s.warps.latest_scroll, t).grow(1.0).min_h(0.0);
    card.min_h(0.0).child(list)
}

/// A row in the latest pulls for a correction to the counters, which opens it again, with a button
/// that removes it. `latest` when it's after the latest pull: it's the pity now
fn marker(key: &str, words: String, pool: Pool, anchor: i64, latest: bool, intl: &Intl, t: &Theme) -> El {
    let carried_in = anchor == POOL_START;
    let remove = el()
        .key("remove")
        .role("button")
        .label(format_message!(
            intl,
            id: "history.marker.remove",
            default_message: "Remove",
            description: "Name of the button that removes a pity the user set by hand, read out by screen readers",
        ))
        .help(format_message!(
            intl,
            id: "history.marker.remove.help",
            default_message: "Remove this correction",
            description: "Tooltip of the button that removes a pity the user set by hand",
        ))
        .focusable(true)
        .size(22.0, 22.0)
        .radius(11.0)
        .center()
        .hover(t.text.alpha(0.08))
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut Ui| s.remove_correction(Some((pool, anchor, Place::After))))
        .child(rune::icon(&icons::CLOSE, 12.0).color(t.muted));
    let mut line = row()
        .key(key.to_string())
        .w_full()
        .h(26.0)
        .gap(10.0)
        .center_y()
        .child(el().w(3.0).h(12.0).radius(1.5).fill(t.accent.alpha(0.6)))
        .child(text(words).font(theme::SMALL).color(t.accent).truncate().grow(1.0).min_w(0.0))
        .child(remove);
    if latest || carried_in {
        line = line
            .role("button")
            .focusable(true)
            .radius(6.0)
            .hover(t.text.alpha(0.05))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.edit_counters(pool, carried_in));
    }
    line
}

/// What a correction to the counters sets, in a few words
fn describe(pool: Pool, set: &Correction, intl: &Intl) -> String {
    let mut parts = Vec::new();
    if let Some(pity) = set.pity5 {
        parts.push(format_message!(
            intl,
            id: "history.marker.pity5",
            default_message: "5★ {pity, number}",
            description: "How many pulls were made since the last 5-star. In a row of facts the user set by hand: 5★ 45 · 4★ 3 · guaranteed",
            values: { pity: u64::from(pity) },
        ));
    }
    if let Some(pity) = set.pity4 {
        parts.push(format_message!(
            intl,
            id: "history.marker.pity4",
            default_message: "4★ {pity, number}",
            description: "How many pulls were made since the last 4-star. In a row of facts the user set by hand: 5★ 45 · 4★ 3 · guaranteed",
            values: { pity: u64::from(pity) },
        ));
    }
    match set.guarantee5 {
        Some(true) => parts.push(format_message!(
            intl,
            id: "history.marker.guaranteed",
            default_message: "guaranteed",
            description: "The next 5-star is sure to be the featured one. In a row of facts the user set by hand: 5★ 45 · 4★ 3 · guaranteed",
        )),
        Some(false) => parts.push(pool.odds().message(intl)),
        None => {}
    }
    i18n::facts(&parts)
}

/// Marks a pity or outcome the user corrected
fn edited_mark(intl: &Intl, t: &Theme) -> El {
    rune::icon(&icons::EDIT, 11.0).color(t.faint).help(format_message!(
        intl,
        id: "history.edited.help",
        default_message: "Corrected by hand",
        description: "Tooltip of a mark on a pull: the user changed its pity or how its 50/50 went",
    ))
}

/// `content` in a column of the history that [`scrolling`] scrolls itself, with a scroll bar that
/// stays up while it overflows. A wheel over it scrolls it until its end before the page turns
fn own_scroll(key: &str, content: El, scroll: &rune::Live<[f32; 2]>, t: &Theme) -> El {
    let scroll_ = scroll.clone();
    let style = ScrollBarStyle::native(t.text.alpha(0.18), t.text.alpha(0.36))
        .inside()
        .always_visible();
    scrolling(key, content, scroll)
        .grow(1.0)
        .min_h(0.0)
        .on_wheel(move |s: &mut Ui, wheel: rune::WheelEvent, _: &mut Tx| leave_wheel(s, wheel.dy, PageScroll::of(scroll_.get())))
        .scroll_bar_styled(style)
}

/// Syncing the game's history, Star Rail Station backups, and CSV in and out
fn import_export(s: &Ui, summary: &Summary, t: &Theme, layer: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let mut section = col()
        .key("history-import-export")
        .w_full()
        .gap(10.0)
        .child(game_history_row(s, summary, t).py(4.0))
        .child(key_actions(s, t))
        .child(spaced_rule(t))
        .child(import_into_row(s, t, layer).py(4.0))
        .child(spaced_rule(t))
        .child(srs_row(s, t).py(4.0))
        .child(spaced_rule(t))
        .child(csv_row(s, summary, t).py(4.0))
        .child(spaced_rule(t))
        .child(text(kept_text(summary, intl)).font(theme::SMALL).color(t.muted).wrap());
    if let Some(missing) = summary.missing_requests() {
        let color = if missing == 0 { t.good } else { t.warn };
        let note = missing_text(missing, summary, intl);
        section = section.child(text(note).key("gap-note").font(theme::SMALL).color(color).wrap());
    }
    section
}

/// The game's own history: whether there's an authkey for it, when it was last synced, and why that
/// failed
fn game_history_row(s: &Ui, summary: &Summary, t: &Theme) -> El {
    let intl = &s.intl;
    let now = jiff::Timestamp::now();
    let usable = summary.key.as_ref().is_some_and(|key| key.usable(now));
    let mut detail = col()
        .gap(3.0)
        .child(text(key_detail(summary, now, intl)).font(theme::SMALL).color(t.muted).wrap());
    if let Some(at) = summary.last_sync {
        detail = detail.child(text(last_synced(when(intl, now, at), intl)).font(theme::SMALL).color(t.faint));
    }
    if let Some(error) = &summary.last_error {
        detail = detail.child(text(error.message(intl)).font(theme::SMALL).color(t.bad).wrap());
    }
    let name = format_message!(
        intl,
        id: "history.game",
        default_message: "Game history",
        description: "Title over syncing warps from the history the game itself shows, as opposed to importing them from a file",
    );
    let sync = format_message!(
        intl,
        id: "history.sync",
        default_message: "Sync",
        description: "Button that fetches the account's warps from the game's servers. An instruction",
    );
    let sync = pill("sync-warps", &sync, if usable { Pill::Primary } else { Pill::Secondary })
        .glyph(&icons::SYNC)
        .enabled(usable && s.warps.busy.is_none())
        .build(t, |s: &mut Ui, _| s.sync_warps());
    option_row("history-sync", &icons::SYNC, &name, detail, sync, t)
}

/// The authkey there is, or how to get one
fn key_detail(summary: &Summary, now: jiff::Timestamp, intl: &Intl) -> String {
    match &summary.key {
        Some(key) if key.usable(now) => key_text(key.origin, &ago(intl, now, key.obtained_at), intl),
        Some(_) => format_message!(
            intl,
            id: "history.key.expired",
            default_message: "The authkey has expired. Open Warp → View Details in the game for a new one.",
            description: "The authkey is what lets the app read the game's warp history. Warp and View Details are buttons in the game, use the names from the game",
        ),
        None => format_message!(
            intl,
            id: "history.key.none",
            default_message: "Open Warp → View Details in the game to sync.",
            description: "Shown while the app has no authkey, which lets it fetch the account's warps from the game's history. Warp and View Details are buttons in the game, use the names from the game",
        ),
    }
}

fn last_synced(at: When, intl: &Intl) -> String {
    match at {
        When::Ago(ago) => format_message!(
            intl,
            id: "history.last-synced",
            default_message: "Last synced {ago}",
            description: "When the app last fetched warps from the game's history. {ago} is one of \"just now\", \"5 min ago\", \"2 h ago\" and \"3 days ago\"",
            values: { ago: ago },
        ),
        When::On(date) => format_message!(
            intl,
            id: "history.last-synced-on",
            default_message: "Last synced {date}",
            description: "When the app last fetched warps from the game's history, if that's long ago. The date is written as 2026-03-05",
            values: { date: date },
        ),
    }
}

/// Other ways to get an authkey: a pasted link, or the game's cache
fn key_actions(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let busy = s.warps.busy.is_some();
    let link_field = TextInput::new(&s.warps.link_edit)
        .label(format_message!(
            intl,
            id: "history.link",
            default_message: "Warp history link",
            description: "Name of the field for a link to the game's warp history, read out by screen readers",
        ))
        .placeholder(format_message!(
            intl,
            id: "history.link.placeholder",
            default_message: "Paste a warp history link",
            description: "In the empty field for a link to the game's warp history, which the user copied elsewhere. An instruction",
        ))
        .on_edit(|s: &mut Ui| &mut s.warps.link_edit)
        .on_key(submit_on_enter(Ui::use_history_link))
        .build(&t.kit)
        .key("history-link")
        .grow(1.0)
        .min_w(0.0);
    let use_link = format_message!(
        intl,
        id: "history.link.use",
        default_message: "Use",
        description: "Button beside the field for a link to the game's warp history: uses the link that was pasted. A verb",
    );
    let from_cache = format_message!(
        intl,
        id: "history.key.from-cache",
        default_message: "From game cache",
        description: "Button that looks for an authkey, which lets the app read the warp history, in the files the game keeps. The cache is those files",
    );
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(link_field)
        .child(
            pill("use-link", &use_link, Pill::Secondary)
                .enabled(!busy && !s.warps.link_edit.text.trim().is_empty())
                .build(t, |s: &mut Ui, _| s.use_history_link()),
        )
        .child(
            pill("find-cached-key", &from_cache, Pill::Secondary)
                .glyph(&icons::KEY)
                .enabled(!busy)
                .build(t, |s: &mut Ui, _| s.find_cached_key()),
        )
}

/// How much of the account's history is kept
fn kept_text(summary: &Summary, intl: &Intl) -> String {
    let mut facts = vec![format_message!(
        intl,
        id: "history.completeness",
        default_message: "{pulls, plural, one {# pull} other {# pulls}} in {requests, plural, one {# request} other {# requests}}",
        description: "How many pulls are saved. A request is one time the player warped, for 1 or 10 pulls. In a row of facts: 1,230 pulls in 1,228 requests · 2 pending",
        values: { pulls: summary.total as u64, requests: summary.requests as u64 },
    )];
    if summary.unconfirmed > 0 {
        let count = summary.unconfirmed as u64;
        facts.push(match summary.next_look {
            Some(at) => format_message!(
                intl,
                id: "history.pending-next",
                default_message: "{count, number} pending (next check {time})",
                description: "How many pulls the app saw being made aren't in the game's history yet. The time is when it looks again, such as 14:05. In a row of facts: 1,230 pulls in 1,228 requests · 2 pending (next check 14:05)",
                values: { count: count, time: clock(at) },
            ),
            None => format_message!(
                intl,
                id: "history.pending",
                default_message: "{count, number} pending",
                description: "How many pulls the app saw being made aren't in the game's history yet. In a row of facts: 1,230 pulls in 1,228 requests · 2 pending",
                values: { count: count },
            ),
        });
    }
    i18n::facts(&facts)
}

/// Whether the account's history is whole, given how many requests are `missing` from it
fn missing_text(missing: usize, summary: &Summary, intl: &Intl) -> String {
    match missing {
        0 => format_message!(
            intl,
            id: "history.complete",
            default_message: "Complete",
            description: "Said of the account's saved warp history: no pulls are missing from it",
        ),
        missing => format_message!(
            intl,
            id: "history.incomplete",
            default_message: "{missing, number} of {total, plural, one {# request} other {# requests}} missing. Import a Star Rail Station backup to fill in older pulls.",
            description: "Pulls are missing from the account's saved warp history. A request is one time the player warped, for 1 or 10 pulls. Star Rail Station is a website that keeps warp histories, and the backup is a file saved from it",
            values: { missing: missing as u64, total: u64::from(summary.request_counter.unwrap_or_default()) + 1 },
        ),
    }
}

/// The account to import into. Backups and CSV files don't say whose they are, the user does. It's the
/// account shown to start with
fn import_into_row(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let target = s.import_target();
    let uid_field = import_uid_field(s, t, layer);
    let uid_note = match target {
        Some(_) => format_message!(
            intl,
            id: "history.import-into.set",
            default_message: "Backups and CSV files are imported into this account",
            description: "Under \"Import into\", once an account is chosen. The backups are from Star Rail Station, a website that keeps warp histories",
        ),
        None if s.warps.import_uid.text.trim().is_empty() => format_message!(
            intl,
            id: "history.import-into.unset",
            default_message: "The account to import backups and CSV files into",
            description: "Under \"Import into\", before an account is chosen. The backups are from Star Rail Station, a website that keeps warp histories",
        ),
        None => format_message!(
            intl,
            id: "history.import-into.invalid",
            default_message: "A UID is 9 or 10 digits",
            description: "Under \"Import into\", when what the user typed can't be a UID, an account's number in the game",
        ),
    };
    let import_into = format_message!(
        intl,
        id: "history.import-into",
        default_message: "Import into",
        description: "Label of the field for the account that imported warps go to, by its number in the game",
    );
    row()
        .key("import-into")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(import_into).font(theme::LABEL).color(t.text))
                .child(
                    text(uid_note)
                        .font(theme::SMALL)
                        .color(if target.is_none() && !s.warps.import_uid.text.trim().is_empty() {
                            t.bad
                        } else {
                            t.muted
                        })
                        .wrap(),
                ),
        )
        .child(uid_field)
}

/// Whether something can be imported now, which takes an account to import it into
fn can_import(s: &Ui) -> bool {
    s.warps.busy.is_none() && s.import_target().is_some()
}

/// Star Rail Station backups
fn srs_row(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let name = format_message!(
        intl,
        id: "history.srs",
        default_message: "Star Rail Station",
        description: "The name of a website that keeps warp histories",
    );
    let detail = format_message!(
        intl,
        id: "history.srs.detail",
        default_message: "Import a .dat backup for older pulls",
        description: "Under \"Star Rail Station\", a website that keeps warp histories. The backup is a file saved from it, named like backup.dat. Older pulls are those the game's own history no longer has",
    );
    let import = format_message!(
        intl,
        id: "history.srs.import",
        default_message: "Import…",
        description: "Button that opens a dialog to pick a Star Rail Station backup, a file with warps to import",
    );
    option_row(
        "import-srs",
        &icons::IMPORT,
        &name,
        text(detail).font(theme::SMALL).color(t.muted).wrap(),
        pill("import-srs-file", &import, Pill::Secondary)
            .enabled(can_import(s))
            .build(t, |s: &mut Ui, tx: &mut Tx| s.import_srs(tx)),
        t,
    )
}

/// CSV files, in and out
fn csv_row(s: &Ui, summary: &Summary, t: &Theme) -> El {
    let intl = &s.intl;
    let name = format_message!(
        intl,
        id: "history.csv",
        default_message: "CSV",
        description: "Title over exporting and importing the warp history as a file. The name of the file format",
    );
    let detail = format_message!(
        intl,
        id: "history.csv.detail",
        default_message: "Export or re-import your history",
        description: "Under \"CSV\", a file format. The history is every warp the account made. Both verbs are instructions",
    );
    let import = format_message!(
        intl,
        id: "history.csv.import",
        default_message: "Import…",
        description: "Button that opens a dialog to pick a CSV file with warps to import",
    );
    let export = format_message!(
        intl,
        id: "history.csv.export",
        default_message: "Export…",
        description: "Button that opens a dialog to save the account's warps to a CSV file",
    );
    option_row(
        "warps-csv",
        &icons::DOWNLOAD,
        &name,
        text(detail).font(theme::SMALL).color(t.muted).wrap(),
        row()
            .gap(8.0)
            .child(
                pill("import-csv-file", &import, Pill::Secondary)
                    .enabled(can_import(s))
                    .build(t, |s: &mut Ui, tx: &mut Tx| s.import_warps_csv(tx)),
            )
            .child(
                pill("export-csv-file", &export, Pill::Secondary)
                    .enabled(s.warps.busy.is_none() && summary.uid != NO_ACCOUNT)
                    .build(t, |s: &mut Ui, tx: &mut Tx| s.export_warps_csv(tx)),
            ),
        t,
    )
}

/// A [`rule`] between the sources, a little nearer the one under it
fn spaced_rule(t: &Theme) -> El {
    el().w_full().pt(6.0).child(rule(t))
}

/// Asks which profile of a backup is the account
fn profile_picker(pick: &crate::gui::state::ProfilePick, intl: &Intl, t: &Theme) -> El {
    let import = format_message!(
        intl,
        id: "history.profile.import",
        default_message: "Import",
        description: "Button beside a profile in a Star Rail Station backup, that imports its pulls",
    );
    let rows = pick.profiles.iter().map(|profile| {
        let mut about = vec![format_message!(
            intl,
            id: "history.profile.pulls",
            default_message: "{count, plural, one {# pull} other {# pulls}}",
            description: "How many pulls a profile in a backup has. In a row of facts: 812 pulls · latest 2026-03-05",
            values: { count: profile.pulls as u64 },
        )];
        if let Some(at) = profile.latest {
            about.push(format_message!(
                intl,
                id: "history.profile.latest",
                default_message: "latest {date}",
                description: "When a profile's newest pull was made. The date is written as 2026-03-05. In a row of facts: 812 pulls · latest 2026-03-05",
                values: { date: utc(at, "%Y-%m-%d") },
            ));
        }
        if !profile.fits {
            about.push(format_message!(
                intl,
                id: "history.profile.other-account",
                default_message: "another account's",
                description: "The profile belongs to another account, so it can't be picked. In a row of facts: 812 pulls · latest 2026-03-05 · another account's",
            ));
        }
        let key = profile.key.clone();
        row()
            .key(format!("profile-{}", profile.key))
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(profile.name.clone()).font(theme::LABEL).color(t.text).truncate())
                    .child(
                        text(i18n::facts(&about))
                            .font(theme::SMALL)
                            .color(if profile.fits { t.muted } else { t.bad }),
                    ),
            )
            .child(
                pill(&format!("pick-{}", profile.key), &import, Pill::Secondary)
                    .enabled(profile.fits)
                    .build(t, move |s: &mut Ui, _| s.choose_profile(Some(key.clone()))),
            )
    });
    let title = format_message!(
        intl,
        id: "history.profile.title",
        default_message: "Which profile is this account?",
        description: "Title over a choice of the profiles in a Star Rail Station backup, which can have several. The account is the game account that the warps are imported into",
    );
    let detail = format_message!(
        intl,
        id: "history.profile.detail",
        default_message: "Several profiles could match UID {uid}. Duplicates are skipped.",
        description: "Under \"Which profile is this account?\". The profiles are those in a Star Rail Station backup. A UID is an account's number in the game. Duplicates are pulls that are already saved",
        values: { uid: u64::from(pick.uid) },
    );
    let cancel = format_message!(
        intl,
        id: "history.profile.cancel",
        default_message: "Cancel",
        description: "Button that closes the choice of a backup's profile, without importing any",
    );
    col().key("profile-picker").w_full().child(
        col()
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .fill(t.well)
            .border(1.0, t.accent_line)
            .child(kicker(&title, t.accent))
            .child(text(detail).font(theme::SMALL).color(t.muted).wrap())
            .children(rows)
            .child(
                row()
                    .w_full()
                    .child(el().grow(1.0))
                    .child(pill("cancel-pick", &cancel, Pill::Quiet).build(t, |s: &mut Ui, _| s.choose_profile(None))),
            ),
    )
}

/// Where a usable authkey came from and how long `ago`
fn key_text(origin: crate::warps::store::KeyOrigin, ago: &str, intl: &Intl) -> String {
    use crate::warps::store::KeyOrigin;
    match origin {
        KeyOrigin::Capture => format_message!(
            intl,
            id: "history.key.capture",
            default_message: "Authkey from the game, {ago} · valid ~24h",
            description: "The authkey is what lets the app read the game's warp history, and works for about 24 hours. {ago} is when the app got it: Authkey from the game, 5 min ago · valid ~24h",
            values: { ago: ago },
        ),
        KeyOrigin::Cache => format_message!(
            intl,
            id: "history.key.cache",
            default_message: "Authkey from the game's cache, {ago} · valid ~24h",
            description: "The authkey is what lets the app read the game's warp history, and works for about 24 hours. The cache is files the game keeps. {ago} is when the app got it: Authkey from the game's cache, 5 min ago · valid ~24h",
            values: { ago: ago },
        ),
        KeyOrigin::Link => format_message!(
            intl,
            id: "history.key.link",
            default_message: "Authkey from a pasted link, {ago} · valid ~24h",
            description: "The authkey is what lets the app read the game's warp history, and works for about 24 hours. The link is one the user pasted. {ago} is when the app got it: Authkey from a pasted link, 5 min ago · valid ~24h",
            values: { ago: ago },
        ),
    }
}
