//! What the user changes on the warp screen: which account it shows, a UID added without logging
//! in, and corrections to the pity and 50/50s where the history is missing pulls.

use rune::{Cx, El, Tx, col, el, row, text};
use rune_kit::{SegmentedControl, Select, TextInput};

use crate::gui::state::{Editing, Ui, parse_uid};
use crate::gui::theme::{self, Theme};
use crate::gui::view::parts::{Pill, Sheet, pill, sheet, submit_on_enter};
use crate::warps::stats::{Outcome, POOL_START, Place};

/// What the switcher calls adding an account
const ADD_UID: &str = "Add UID…";

/// Picks the account the warp screen shows, among those with warps kept, those logged in this run
/// and one added by hand, or adds one by its UID
pub fn account_switcher(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> El {
    let uids = s.warp_accounts();
    if uids.is_empty() {
        return pill("add-uid", "Add UID", Pill::Secondary).build(t, |s: &mut Ui, _| s.start_adding_uid());
    }
    let mut options: Vec<String> = uids.iter().map(|uid| format!("UID {uid}")).collect();
    options.push(ADD_UID.to_string());
    let current = s.warps_uid().map(|uid| format!("UID {uid}"));
    Select::new("warp-account", &options)
        .label("Account")
        .current(current.as_deref())
        .open(s.warps.switcher_open)
        .on_toggle(|s: &mut Ui| s.warps.switcher_open = !s.warps.switcher_open)
        .on_close(|s: &mut Ui| s.warps.switcher_open = false)
        .on_choose(|s: &mut Ui, chosen: &str, _: &mut Tx| match chosen.strip_prefix("UID ").and_then(parse_uid) {
            Some(uid) => s.view_warps_of(uid),
            None => s.start_adding_uid(),
        })
        .build(&t.kit, layer)
}

/// The sheets the warp screen opens over itself
pub fn dialogs(s: &Ui, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) {
    if let Some(edit) = &s.warps.adding_uid {
        let valid = parse_uid(&edit.text).is_some();
        let field = TextInput::new(edit)
            .label("UID")
            .placeholder("Your UID, as the game shows it")
            .on_edit(|s: &mut Ui| s.warps.adding_uid.get_or_insert_with(|| rune::TextEdit::new("")))
            .on_key(submit_on_enter(Ui::add_uid))
            .build(&t.kit)
            .key("add-uid-field")
            .grow(1.0)
            .min_w(0.0);
        let body = col()
            .w_full()
            .px(22.0)
            .pt(14.0)
            .pb(20.0)
            .gap(12.0)
            .child(
                text("Shows that account's warps without logging in, and imports go into it. Its warps can also be found from a warp history link or the game's cache.")
                    .font(theme::SMALL)
                    .color(t.muted)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(field)
                    .child(pill("add-uid-confirm", "Add", Pill::Primary).enabled(valid).build(t, |s: &mut Ui, _| s.add_uid())),
            );
        let spec = Sheet {
            key: "add-uid",
            kicker: "Warps",
            title: "Add an account",
            width: 420.0,
            close: |s| s.warps.adding_uid = None,
        };
        sheet(spec, body, cx, t, layer);
    }

    if let Some(editing) = &s.warps.editing {
        let spec = Sheet {
            key: "correct",
            kicker: "Correct the history",
            title: match editing.place {
                Place::At => "Pity at this pull",
                Place::After if editing.anchor == POOL_START => "Before the first pull",
                Place::After => "Pity now",
            },
            width: 440.0,
            close: |s| s.warps.editing = None,
        };
        sheet(spec, correction_body(editing, t), cx, t, layer);
    }
}

/// The correction sheet's fields: a pull's pity and how its 50/50 went, or the counters and the
/// guarantee after a pull
fn correction_body(editing: &Editing, t: &Theme) -> El {
    let number = |key: &'static str, label: &'static str, edit: &rune::TextEdit, field: fn(&mut Editing) -> &mut rune::TextEdit| {
        let input = TextInput::new(edit)
            .label(label)
            .on_edit(move |s: &mut Ui| {
                field(s.warps.editing.as_mut().expect("the sheet is open while it's edited"))
            })
            .on_key(submit_on_enter(Ui::save_correction))
            .build(&t.kit)
            .key(key)
            .w(88.0);
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(text(label).font(theme::BODY).color(t.text).grow(1.0).min_w(0.0))
            .child(input)
    };

    let explain = match editing.place {
        Place::At => format!(
            "{}: the pulls before it the history is missing count towards its pity.",
            editing.subject
        ),
        Place::After if editing.anchor == POOL_START => {
            "What the counters were when the history starts, for pulls older than it has.".to_string()
        }
        Place::After => "Sets the pity from the latest pull on. The pulls before it keep theirs.".to_string(),
    };
    let mut body = col()
        .w_full()
        .px(22.0)
        .pt(14.0)
        .pb(20.0)
        .gap(12.0)
        .child(text(explain).font(theme::SMALL).color(t.muted).wrap());

    match editing.place {
        Place::At => {
            let label = if editing.rarity == 4 { "4-star pity" } else { "Pity" };
            body = body.child(number("correct-pity", label, &editing.pity5, |e| &mut e.pity5));
            if editing.rate_up {
                const OUTCOMES: [(Option<Outcome>, &str); 4] = [
                    (None, "Worked out"),
                    (Some(Outcome::Won), "Won"),
                    (Some(Outcome::Lost), "Lost"),
                    (Some(Outcome::Guaranteed), "Guaranteed"),
                ];
                let labels = OUTCOMES.map(|(_, label)| label);
                let picked = OUTCOMES.iter().position(|(outcome, _)| *outcome == editing.outcome);
                body = body.child(
                    col().w_full().gap(6.0).child(text("50/50").font(theme::BODY).color(t.text)).child(
                        SegmentedControl::new(&labels, picked)
                            .label("How its 50/50 went")
                            .fit()
                            .on_pick(|s: &mut Ui, i, _| {
                                if let Some(editing) = s.warps.editing.as_mut() {
                                    editing.outcome = OUTCOMES[i].0;
                                }
                            })
                            .build(&t.kit)
                            .key("correct-outcome"),
                    ),
                );
            }
        }
        Place::After => {
            body = body
                .child(number("correct-pity5", "5-star pity", &editing.pity5, |e| &mut e.pity5))
                .child(number("correct-pity4", "4-star pity", &editing.pity4, |e| &mut e.pity4));
            if editing.rate_up {
                const GUARANTEES: [(Option<bool>, &str); 3] = [(None, "Worked out"), (Some(false), "50/50"), (Some(true), "Guaranteed")];
                let labels = GUARANTEES.map(|(_, label)| label);
                let picked = GUARANTEES.iter().position(|(g, _)| *g == editing.guarantee5);
                body = body.child(
                    col().w_full().gap(6.0).child(text("Next 5-star").font(theme::BODY).color(t.text)).child(
                        SegmentedControl::new(&labels, picked)
                            .label("Whether the next 5-star is guaranteed")
                            .fit()
                            .on_pick(|s: &mut Ui, i, _| {
                                if let Some(editing) = s.warps.editing.as_mut() {
                                    editing.guarantee5 = GUARANTEES[i].0;
                                }
                            })
                            .build(&t.kit)
                            .key("correct-guarantee"),
                    ),
                );
            }
        }
    }

    let error = editing.correction().err();
    let mut actions = row().w_full().gap(8.0).center_y();
    if let Some(error) = &error {
        actions = actions.child(text(error.clone()).font(theme::SMALL).color(t.bad).grow(1.0).min_w(0.0).wrap());
    } else {
        actions = actions.child(el().grow(1.0));
    }
    if editing.existing.is_some() {
        actions = actions.child(pill("correct-reset", "Reset", Pill::Quiet).build(t, |s: &mut Ui, _| s.remove_correction(None)));
    }
    actions = actions.child(
        pill("correct-save", "Save", Pill::Primary)
            .enabled(error.is_none())
            .build(t, |s: &mut Ui, _| s.save_correction()),
    );
    body.child(actions)
}
