//! The warp screen's second page, under the banner: one warp's whole history. Its numbers across
//! the top, every 5 star as a medallion with the pity it came at, ringed by its 50/50, and the
//! latest pulls. And its third, under that: where the history comes from (the game's history page,
//! Star Rail Station backups), with what may be missing from it.
//!
//! They're pages rather than sheets over the screen: the rail stays beside them, so picking
//! another warp shows that warp's history, and scrolling back up past their top returns to the
//! page over them.

use rune::{Color, Cx, El, Icon, SurfaceFit, Tx, col, el, row};
use rune_kit::{IconButton, IconButtonVariant, PopupItem, PopupList, ScrollBar, ScrollBarStyle, TextInput};

use super::{COUNT, GAP, View, figure, label, outcome_color, outcome_suffix, rise, scrolling};
use crate::gui::art::Art;
use crate::gui::icons;
use crate::gui::state::{PageScroll, Ui, WarpPage, leave_wheel};
use crate::gui::theme::{self, Theme};
use crate::gui::view::format::{ago, clock, grouped, local, percent, utc};
use crate::gui::view::parts::{Pill, dot_sep, kicker, option_row, pill, rule, submit_on_enter, tab, text, ticket_on};
use crate::gui::view::warps::five_keys;
use crate::i18n::t;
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
        .child(rise(heading(view, t), 0.0))
        .child(rise(body, 0.08))
}

/// The UID imports go into: typed, or picked from the accounts known in the list under it
fn import_uid_field(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> El {
    let accounts = s.warp_accounts();
    let open = s.warps.import_list.is_some() && !accounts.is_empty();
    let highlighted = s.warps.import_list.flatten().and_then(|i| accounts.get(i));
    let mut field = TextInput::new(&s.warps.import_uid)
        .label(crate::i18n::t("Import into UID"))
        .placeholder("UID")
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
                .label(crate::i18n::t("Accounts"))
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
            .label(crate::i18n::t("Accounts"))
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
    let heading = row()
        .gap(10.0)
        .w_full()
        .center_y()
        .child(kicker("Warp history", view.accent))
        .child(dot_sep(t))
        .child(kicker("Import / Export", t.muted))
        .child(el().grow(1.0))
        .child(page_link(
            "import-export-to-history",
            "History",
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
    col()
        .key("history-empty")
        .w_full()
        .gap(GAP)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(text("No warps yet").font(theme::HEADLINE).color(t.text))
                .child(
                    text(
                        "New warps are saved automatically. For the last 6 months, open Warp → View Details in the game. For older ones, import a Star Rail Station backup.",
                    )
                    .font(theme::BODY)
                    .color(t.muted)
                    .wrap(),
                ),
        )
        .child(import_export_card(s, summary, cx, t, layer))
}

/// The import and export card, with the pick of a backup's profile when one waits
fn import_export_card(s: &Ui, summary: &Summary, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) -> El {
    // No tab: the page's heading already names it. The top pads out to match the bottom
    let mut card = ticket_on("history-import-export-card", &[], None, cx, t).w_full().pt(8.0);
    if let Some(pick) = &s.warps.choose {
        card = card.child(profile_picker(pick, t).px(22.0).pt(12.0));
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
fn heading(view: &View, t: &Theme) -> El {
    let stats = view.stats;
    let mut figures = vec![
        figure(grouped(stats.total), "warps", t),
        figure(grouped(stats.count5), "5-stars", t),
        figure(grouped(stats.count4), "4-stars", t),
    ];
    if let Some(avg) = stats.avg_pity5 {
        figures.push(figure(format!("{avg:.1}"), "average 5-star pity", t));
    }
    if stats.played5 > 0 {
        figures.push(figure(
            percent(stats.won5 as f64 / stats.played5 as f64),
            &t!("won {won} of {played} 50/50s", won = stats.won5, played = stats.played5),
            t,
        ));
    }
    col()
        .key("history-heading")
        .w_full()
        .gap(14.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(kicker(&t!("{pool} warp", pool = crate::i18n::tr(label(view.pool))), view.accent))
                .child(dot_sep(t))
                .child(kicker("History", t.muted))
                .child(el().grow(1.0))
                .child(set_pity_link(view, t))
                .child(import_export_link(t)),
        )
        .child(row().w_full().gap(30.0).flex_wrap().children(figures))
}

/// A button in the history's heading that sets the pity now, for when the history is missing pulls
fn set_pity_link(view: &View, t: &Theme) -> El {
    let pool = view.pool;
    let mut link = pill("history-set-pity", "Set pity", Pill::Quiet);
    link = link.glyph(&icons::EDIT);
    link.enabled(view.summary.uid != NO_ACCOUNT)
        .build(t, move |s: &mut Ui, _| s.edit_counters(pool, false))
        .h(28.0)
        .my(-6.0)
        .help(crate::i18n::t("Set the pity and guarantee from now on, when the history is missing pulls"))
}

/// A button down to the import and export page from the history's heading. How complete the history is
/// shows on that page, so the button stays quiet
fn import_export_link(t: &Theme) -> El {
    page_link("history-to-import-export", "Import / Export", None, WarpPage::ImportExport, t)
        .help(crate::i18n::t("Import a backup, or export the history"))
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
    let stats = view.stats;
    let card = card("history-fives-card", "5-stars", view.accent, cx, t);
    if stats.fives.is_empty() {
        let none = text("No 5-stars here yet").font(theme::BODY).color(t.muted);
        return card.child(col().w_full().px(22.0).pt(16.0).pb(20.0).child(none));
    }
    let keys = five_keys(&stats.fives);
    let medallions = stats.fives.iter().zip(keys).map(|(five, key)| medallion(s, view, five, key, t));
    let grid = row().key("history-fives").w_full().flex_wrap().children(medallions);
    let legend = view.pool.has_rate_up().then(|| legend(t).px(22.0).pb(20.0));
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
    let grid = own_scroll("history-fives-scroll", grid, &s.warps.fives_scroll, t).grow(1.0).min_h(0.0);
    card.min_h(0.0).child(grid).children(legend.map(|legend| legend.pt(12.0)))
}

fn medallion(s: &Ui, view: &View, five: &Highlight, key: String, t: &Theme) -> El {
    let name = view.summary.name(five.item_id);
    let ring = outcome_color(five.outcome, t);
    let when = local(five.time, "%Y-%m-%d");
    let outcome = outcome_suffix(five.outcome);
    let live = if five.confirmed {
        ""
    } else {
        "  ·  实时记录，尚未出现在游戏历史中"
    };
    let edited = if five.correction.is_some() { "  ·  已修正" } else { "" };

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
        .child(text(five.pity.to_string()).font(COUNT).color(ring))
        .children((!five.confirmed).then(|| text("LIVE").font(theme::KICKER).color(t.warn)))
        .children(five.correction.is_some().then(|| edited_mark(t)));
    let mut cell = col()
        .key(key)
        .w(CELL)
        .pb(14.0)
        .gap(5.0)
        .items_center()
        .help(t!(
            "{name}  ·  pity {pity}{outcome}  ·  {when}{live}{edited}",
            name = name,
            pity = five.pity,
            outcome = outcome,
            when = when,
            live = live,
            edited = edited
        ));
    if let Some(row) = five.row {
        let pool = view.pool;
        cell = cell
            .role("button")
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.edit_pull(pool, row));
    }
    cell
        .child(
            el().size(MEDALLION, MEDALLION)
                .radius(MEDALLION / 2.0)
                .center()
                .border(2.0, ring.alpha(if five.confirmed { 0.9 } else { 0.45 }))
                .child(face),
        )
        .child(pity)
        .child(text(name).font(theme::SMALL).color(t.muted).truncate().max_w(CELL - 4.0))
}

fn legend(t: &Theme) -> El {
    let entry = |label: &'static str, outcome: Outcome| {
        row()
            .gap(6.0)
            .center_y()
            .child(el().size(8.0, 8.0).radius(4.0).border(1.5, outcome_color(outcome, t)))
            .child(text(label).font(theme::SMALL).color(t.faint))
    };
    row()
        .gap(16.0)
        .flex_wrap()
        .child(entry("Won the 50/50", Outcome::Won))
        .child(entry("Guaranteed", Outcome::Guaranteed))
        .child(entry("Lost the 50/50", Outcome::Lost))
}

/// The latest pulls, newest first, with the pity the 5 stars came at. When it `scrolls` the card
/// fills the column it's in and the list scrolls within it, before the page turns
fn latest_card(s: &Ui, view: &View, scrolls: bool, cx: &Cx<Ui>, t: &Theme) -> El {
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
            rows.push(marker(
                &format!("set-after-{i}"),
                &t!("Pity set to {set}", set = describe(set)),
                pool,
                row,
                i == 0,
                t,
            ));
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
                text(view.summary.name(pull.item_id))
                    .font(if pull.rarity == 5 { theme::LABEL } else { theme::SMALL })
                    .color(name_color)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        if pull.id.is_none() {
            line = line.child(super::live_badge(t.warn).help(crate::i18n::t("Not yet in the game's history")));
        }
        if correction.is_some() {
            line = line.child(edited_mark(t));
        }
        let pity = if pull.rarity == 5 { pity.to_string() } else { String::new() };
        line = line
            .child(text(pity).font(COUNT).color(tint).w(30.0).align(rune::Align::End))
            .child(
                text(ago(now, pull.time))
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
                .help(crate::i18n::t("Correct its pity or 50/50"))
                .on_press(move |s: &mut Ui| s.edit_pull(pool, row));
        }
        rows.push(line);
    }
    // At the oldest end: what was carried in, or that it may not be the start
    if stats.recent.len() <= shown {
        if let Some(carried) = &stats.carried_in {
            rows.push(marker(
                "carried-in",
                &t!("Before the first pull: {set}", set = describe(carried)),
                pool,
                POOL_START,
                false,
                t,
            ));
        } else if stats.starts_unknown {
            rows.push(
                row()
                    .key("starts-unknown")
                    .w_full()
                    .pt(8.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text("The history may start partway, so its first pity can be short.")
                            .font(theme::SMALL)
                            .color(t.faint)
                            .wrap()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        pill("set-carried-in", "Set", Pill::Quiet)
                            .build(t, move |s: &mut Ui, _| s.edit_counters(pool, true))
                            .h(26.0),
                    ),
            );
        }
    }
    let body = if stats.recent.is_empty() {
        col().child(text("No pulls yet").font(theme::BODY).color(t.muted))
    } else {
        col().key("latest-rows").w_full().children(rows)
    };
    let body = body.px(22.0).pt(12.0).pb(16.0);
    let card = card("history-latest-card", "Latest pulls", t.secondary, cx, t);
    if !scrolls {
        return card.child(body);
    }
    let list = own_scroll("latest-scroll", body, &s.warps.latest_scroll, t).grow(1.0).min_h(0.0);
    card.min_h(0.0).child(list)
}

/// A row in the latest pulls for a correction to the counters, which opens it again, with a button
/// that removes it. `latest` when it's after the latest pull: it's the pity now
fn marker(key: &str, words: &str, pool: crate::warps::Pool, anchor: i64, latest: bool, t: &Theme) -> El {
    let carried_in = anchor == POOL_START;
    let remove = el()
        .key("remove")
        .role("button")
        .label(crate::i18n::t("Remove"))
        .help(crate::i18n::t("Remove this correction"))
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
        .child(text(words.to_string()).font(theme::SMALL).color(t.accent).truncate().grow(1.0).min_w(0.0))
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
fn describe(set: &Correction) -> String {
    let mut parts = Vec::new();
    if let Some(pity) = set.pity5 {
        parts.push(pity.to_string());
    }
    if let Some(pity) = set.pity4 {
        parts.push(format!("4★ {pity}"));
    }
    match set.guarantee5 {
        Some(true) => parts.push(t("guaranteed").into()),
        Some(false) => parts.push(t("50/50").into()),
        None => {}
    }
    parts.join("  ·  ")
}

/// Marks a pity or outcome the user corrected
fn edited_mark(t: &Theme) -> El {
    rune::icon(&icons::EDIT, 11.0).color(t.faint).help(crate::i18n::t("Corrected by hand"))
}

/// `content` in a column of the history that [`scrolling`] scrolls itself, with a scroll bar that
/// stays up while it overflows. A wheel over it scrolls it until its end before the page turns
fn own_scroll(key: &str, content: El, scroll: &rune::Live<[f32; 2]>, t: &Theme) -> El {
    let scroll_ = scroll.clone();
    let style = ScrollBarStyle::native(t.text.alpha(0.18), t.text.alpha(0.36)).inside().always_visible();
    scrolling(key, content, scroll)
        .grow(1.0)
        .min_h(0.0)
        .on_wheel(move |s: &mut Ui, wheel: rune::WheelEvent, _: &mut Tx| leave_wheel(s, wheel.dy, PageScroll::of(scroll_.get())))
        .scroll_bar_styled(style)
}

/// Syncing the game's history, Star Rail Station backups, and CSV in and out
fn import_export(s: &Ui, summary: &Summary, t: &Theme, layer: &mut Vec<El>) -> El {
    let now = jiff::Timestamp::now();
    let busy = s.warps.busy.is_some();
    let usable = summary.key.as_ref().is_some_and(|key| key.usable(now));

    let key_detail = match &summary.key {
        Some(key) if key.usable(now) => t!(
            "Authkey from {origin}, {ago} · valid ~24h",
            origin = origin_label(key.origin),
            ago = ago(now, key.obtained_at)
        ),
        Some(_) => crate::i18n::t("The authkey has expired. Open Warp → View Details in the game for a new one.").to_string(),
        None => crate::i18n::t("Open Warp → View Details in the game to sync.").to_string(),
    };
    let mut detail = col().gap(3.0).child(text(key_detail).font(theme::SMALL).color(t.muted).wrap());
    if let Some(at) = summary.last_sync {
        let at = ago(now, at);
        detail = detail.child(text(t!("Last synced {at}", at = at)).font(theme::SMALL).color(t.faint));
    }
    if let Some(error) = &summary.last_error {
        detail = detail.child(text(error.clone()).font(theme::SMALL).color(t.bad).wrap());
    }
    let sync = pill("sync-warps", "Sync", if usable { Pill::Primary } else { Pill::Secondary })
        .glyph(&icons::SYNC)
        .enabled(usable && !busy)
        .build(t, |s: &mut Ui, _| s.sync_warps());

    let link_field = TextInput::new(&s.warps.link_edit)
        .label(crate::i18n::t("Warp history link"))
        .placeholder(crate::i18n::t("Paste a warp history link"))
        .on_edit(|s: &mut Ui| &mut s.warps.link_edit)
        .on_key(submit_on_enter(Ui::use_history_link))
        .build(&t.kit)
        .key("history-link")
        .grow(1.0)
        .min_w(0.0);
    let key_actions = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(link_field)
        .child(
            pill("use-link", "Use", Pill::Secondary)
                .enabled(!busy && !s.warps.link_edit.text.trim().is_empty())
                .build(t, |s: &mut Ui, _| s.use_history_link()),
        )
        .child(
            pill("find-cached-key", "From game cache", Pill::Secondary)
                .glyph(&icons::KEY)
                .enabled(!busy)
                .build(t, |s: &mut Ui, _| s.find_cached_key()),
        );

    let mut completeness = vec![t!(
        "{pulls} pulls in {requests} requests",
        pulls = grouped(summary.total),
        requests = grouped(summary.requests)
    )];
    if summary.unconfirmed > 0 {
        let when = summary.next_look.map_or(String::new(), |at| t!(" (next check {time})", time = clock(at)));
        completeness.push(t!("{n} pending{when}", n = summary.unconfirmed, when = when));
    }
    let gap_note = match summary.missing_requests() {
        Some(0) => Some(("Complete".to_string(), t.good)),
        Some(missing) => Some((
            t!(
                "{missing} of {total} requests missing. Import a Star Rail Station backup to fill in older pulls.",
                missing = missing,
                total = grouped(summary.request_counter.unwrap_or_default() as usize + 1)
            ),
            t.warn,
        )),
        None => None,
    };

    // Backups and CSV files don't say whose they are, the user does. The account shown to start with
    let target = s.import_target();
    let uid_field = import_uid_field(s, t, layer);
    let uid_note = match target {
        Some(_) => "Backups and CSV files are imported into this account",
        None if s.warps.import_uid.text.trim().is_empty() => "The account to import backups and CSV files into",
        None => "A UID is 9 or 10 digits",
    };
    let import_into = row()
        .key("import-into")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Import into").font(theme::LABEL).color(t.text))
                .child(text(uid_note).font(theme::SMALL).color(if target.is_none() && !s.warps.import_uid.text.trim().is_empty() { t.bad } else { t.muted }).wrap()),
        )
        .child(uid_field);
    let can_import = !busy && target.is_some();
    let can_export = !busy && summary.uid != NO_ACCOUNT;

    let mut section = col()
        .key("history-import-export")
        .w_full()
        .gap(10.0)
        .child(option_row("history-sync", &icons::SYNC, "Game history", detail, sync, t).py(4.0))
        .child(key_actions)
        .child(spaced_rule(t))
        .child(import_into.py(4.0))
        .child(spaced_rule(t))
        .child(
            option_row(
                "import-srs",
                &icons::IMPORT,
                "Star Rail Station",
                text("Import a .dat backup for older pulls")
                    .font(theme::SMALL)
                    .color(t.muted)
                    .wrap(),
                pill("import-srs-file", "Import…", Pill::Secondary)
                    .enabled(can_import)
                    .build(t, |s: &mut Ui, tx: &mut Tx| s.import_srs(tx)),
                t,
            )
            .py(4.0),
        )
        .child(spaced_rule(t))
        .child(
            option_row(
                "warps-csv",
                &icons::DOWNLOAD,
                "CSV",
                text("Export or re-import your history").font(theme::SMALL).color(t.muted).wrap(),
                row()
                    .gap(8.0)
                    .child(
                        pill("import-csv-file", "Import…", Pill::Secondary)
                            .enabled(can_import)
                            .build(t, |s: &mut Ui, tx: &mut Tx| s.import_warps_csv(tx)),
                    )
                    .child(
                        pill("export-csv-file", "Export…", Pill::Secondary)
                            .enabled(can_export)
                            .build(t, |s: &mut Ui, tx: &mut Tx| s.export_warps_csv(tx)),
                    ),
                t,
            )
            .py(4.0),
        )
        .child(spaced_rule(t))
        .child(text(completeness.join("  ·  ")).font(theme::SMALL).color(t.muted).wrap());
    if let Some((note, color)) = gap_note {
        section = section.child(text(note).key("gap-note").font(theme::SMALL).color(color).wrap());
    }
    section
}

/// A [`rule`] between the sources, a little nearer the one under it
fn spaced_rule(t: &Theme) -> El {
    el().w_full().pt(6.0).child(rule(t))
}

/// Asks which profile of a backup is the account
fn profile_picker(pick: &crate::gui::state::ProfilePick, t: &Theme) -> El {
    let rows = pick.profiles.iter().map(|profile| {
        let latest = profile
            .latest
            .map_or(String::new(), |at| t!(" · latest {date}", date = utc(at, "%Y-%m-%d")));
        let fits = if profile.fits { "" } else { crate::i18n::t(" · another account's") };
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
                        text(t!(
                            "{pulls} pulls{latest}{fits}",
                            pulls = grouped(profile.pulls),
                            latest = latest,
                            fits = fits
                        ))
                            .font(theme::SMALL)
                            .color(if profile.fits { t.muted } else { t.bad }),
                    ),
            )
            .child(
                pill(&format!("pick-{}", profile.key), "Import", Pill::Secondary)
                    .enabled(profile.fits)
                    .build(t, move |s: &mut Ui, _| s.choose_profile(Some(key.clone()))),
            )
    });
    col().key("profile-picker").w_full().child(
        col()
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .fill(t.well)
            .border(1.0, t.accent_line)
            .child(kicker("Which profile is this account?", t.accent))
            .child(
                text(t!(
                    "Several profiles could match UID {uid}. Duplicates are skipped.",
                    uid = pick.uid
                ))
                    .font(theme::SMALL)
                    .color(t.muted)
                    .wrap(),
            )
            .children(rows)
            .child(
                row()
                    .w_full()
                    .child(el().grow(1.0))
                    .child(pill("cancel-pick", "Cancel", Pill::Quiet).build(t, |s: &mut Ui, _| s.choose_profile(None))),
            ),
    )
}

fn origin_label(origin: crate::warps::store::KeyOrigin) -> &'static str {
    use crate::warps::store::KeyOrigin;
    match origin {
        KeyOrigin::Capture => t("the game"),
        KeyOrigin::Cache => t("the game's cache"),
        KeyOrigin::Link => t("a pasted link"),
    }
}
