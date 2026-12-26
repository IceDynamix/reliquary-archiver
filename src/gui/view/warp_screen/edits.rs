//! What the user changes on the warp screen: which account it shows, and corrections to the pity
//! and 50/50s where the history is missing pulls.

use rune::{Cx, El, Tx, col, el, row};
use rune_kit::{SegmentedControl, Select, TextInput};

use crate::gui::state::{Editing, Ui, parse_uid};
use crate::gui::theme::{self, Theme};
use crate::gui::view::parts::{Pill, Sheet, pill, sheet, submit_on_enter, text};
use crate::i18n::t;
use crate::warps::stats::{Outcome, POOL_START, Place};

/// Picks the account the warp screen shows, among those with warps kept and those logged in this
/// run. Nothing without any
pub fn account_switcher(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> Option<El> {
    let uids = s.warp_accounts();
    if uids.is_empty() {
        return None;
    }
    let options: Vec<String> = uids.iter().map(|uid| format!("UID {uid}")).collect();
    let current = s.warps_uid().map(|uid| format!("UID {uid}"));
    let switcher = Select::new("warp-account", &options)
        .label(crate::i18n::t("Account"))
        .current(current.as_deref())
        .open(s.warps.switcher_open)
        .on_toggle(|s: &mut Ui| s.warps.switcher_open = !s.warps.switcher_open)
        .on_close(|s: &mut Ui| s.warps.switcher_open = false)
        .on_choose(|s: &mut Ui, chosen: &str, _: &mut Tx| {
            if let Some(uid) = chosen.strip_prefix("UID ").and_then(parse_uid) {
                s.view_warps_of(uid);
            }
        })
        .build(&t.kit, layer);
    Some(switcher)
}

/// The sheets the warp screen opens over itself
pub fn dialogs(s: &Ui, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) {
    if let Some(editing) = &s.warps.editing {
        let spec = Sheet {
            key: "correct",
            title: "Pity Correction",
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
            .label(crate::i18n::t(label))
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
        Place::At => t!("The pity you got {subject} at.", subject = editing.subject),
        Place::After if editing.anchor == POOL_START => {
            crate::i18n::t("Your pity before the first pull in your history. This will change the pity on your oldest pulls.")
                .to_string()
        }
        Place::After => crate::i18n::t("Your pity right now. This won't change the pity on past pulls.").to_string(),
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
                    (None, "Auto"),
                    (Some(Outcome::Won), "Won"),
                    (Some(Outcome::Lost), "Lost"),
                    (Some(Outcome::Guaranteed), "Guaranteed"),
                ];
                let labels: Vec<String> = OUTCOMES
                    .iter()
                    .map(|(_, label)| crate::i18n::tr(label).into_owned())
                    .collect();
                let picked = OUTCOMES.iter().position(|(outcome, _)| *outcome == editing.outcome);
                body = body.child(
                    col().w_full().gap(6.0).child(text("50/50").font(theme::BODY).color(t.text)).child(
                        SegmentedControl::new(&labels, picked)
                            .label(crate::i18n::t("How its 50/50 went"))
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
                const GUARANTEES: [(Option<bool>, &str); 3] = [(None, "Auto"), (Some(false), "50/50"), (Some(true), "Guaranteed")];
                let labels: Vec<String> = GUARANTEES
                    .iter()
                    .map(|(_, label)| crate::i18n::tr(label).into_owned())
                    .collect();
                let picked = GUARANTEES.iter().position(|(g, _)| *g == editing.guarantee5);
                body = body.child(
                    col().w_full().gap(6.0).child(text("Next 5-star").font(theme::BODY).color(t.text)).child(
                        SegmentedControl::new(&labels, picked)
                            .label(crate::i18n::t("Whether the next 5-star is guaranteed"))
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
