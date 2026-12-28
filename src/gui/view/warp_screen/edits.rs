//! What the user changes on the warp screen: which account it shows, and corrections to the pity
//! and 50/50s where the history is missing pulls.

use rune::{Cx, El, Tx, col, el, row, text};
use rune_kit::{SegmentedControl, Select, SelectOption, TextInput};

use crate::gui::state::{Editing, Ui, parse_uid};
use crate::gui::theme::{self, Theme};
use crate::gui::view::parts::{Pill, Sheet, pill, sheet, submit_on_enter};
use crate::i18n::{Intl, format_message};
use crate::warps::Pool;
use crate::warps::stats::{Outcome, POOL_START, Place};

/// Picks the account the warp screen shows, among those with warps kept and those logged in this
/// run. Nothing without any
pub fn account_switcher(s: &Ui, t: &Theme, layer: &mut Vec<El>) -> Option<El> {
    let uids = s.warp_accounts();
    if uids.is_empty() {
        return None;
    }
    let intl = &s.intl;
    let options = uids.iter().map(|uid| {
        let label = format_message!(
            intl,
            id: "correction.account.uid",
            default_message: "UID {uid}",
            description: "An account, in a list of accounts to show the warps of. A UID is an account's number in the game",
            values: { uid: u64::from(*uid) },
        );
        SelectOption::new(uid.to_string(), label)
    });
    let current = s.warps_uid().map(|uid| uid.to_string());
    let switcher = Select::options("warp-account", options)
        .label(format_message!(
            intl,
            id: "correction.account",
            default_message: "Account",
            description: "Names the list that picks which account's warps are shown, for screen readers",
        ))
        .current(current.as_deref())
        .open(s.warps.switcher_open)
        .on_toggle(|s: &mut Ui| s.warps.switcher_open = !s.warps.switcher_open)
        .on_close(|s: &mut Ui| s.warps.switcher_open = false)
        .on_choose(|s: &mut Ui, chosen: &str, _: &mut Tx| {
            if let Some(uid) = parse_uid(chosen) {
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
            title: format_message!(
                &s.intl,
                id: "correction.title",
                default_message: "Edit pity",
                description: "Title of the dialog that corrects how many warps a 5-star or 4-star took, or how many were made since the last one. An instruction",
            ),
            width: 440.0,
            close: |s| s.warps.editing = None,
        };
        sheet(spec, correction_body(editing, &s.intl, t), &s.intl, cx, t, layer);
    }
}

/// What the correction sheet is about to change
fn explanation(intl: &Intl, editing: &Editing) -> String {
    match editing.place {
        Place::At => format_message!(
            intl,
            id: "correction.explain.pull",
            default_message: "{item}: pity when you got it.",
            description: "In the dialog that edits a pity: the field is for how many warps this 5-star or 4-star took. The item is the character's or light cone's name",
            values: { item: editing.subject.as_str() },
        ),
        Place::After if editing.anchor == POOL_START => format_message!(
            intl,
            id: "correction.explain.start",
            default_message: "Your pity before the first pull in your history. This will change the pity on your oldest pulls.",
            description: "In the dialog that edits a pity: the fields are for the warps made before the first one in the saved history, since the 5-star before it. \"Pulls\" are warps",
        ),
        Place::After => format_message!(
            intl,
            id: "correction.explain.now",
            default_message: "Your pity right now. This won't change the pity on past pulls.",
            description: "In the dialog that edits a pity: the fields are for how many warps were made since the last 5-star and 4-star. \"Pulls\" are warps",
        ),
    }
}

/// The label of a pull's pity, for the pull's star rating
fn pull_pity_label(intl: &Intl, rarity: u8) -> String {
    if rarity == 4 {
        format_message!(
            intl,
            id: "correction.pull.pity4",
            default_message: "4-star pity",
            description: "Label of a number field: how many pulls it took to get this 4-star",
        )
    } else {
        format_message!(
            intl,
            id: "correction.pull.pity",
            default_message: "Pity",
            description: "Label of a number field: how many pulls it took to get this 5-star",
        )
    }
}

/// The choices for how a pull's 50/50 went. None works it out from the history
const OUTCOMES: [Option<Outcome>; 4] = [None, Some(Outcome::Won), Some(Outcome::Lost), Some(Outcome::Guaranteed)];

/// The labels of [`OUTCOMES`], in its order
fn outcome_labels(intl: &Intl) -> [String; 4] {
    [
        format_message!(
            intl,
            id: "correction.outcome.auto",
            default_message: "Auto",
            description: "In the choice of how a 5-star's or 4-star's 50/50 went: worked out from the history, not set by hand",
        ),
        format_message!(
            intl,
            id: "correction.outcome.won",
            default_message: "Won",
            description: "In the choice of how a 5-star's or 4-star's 50/50 went: it was the featured one",
        ),
        format_message!(
            intl,
            id: "correction.outcome.lost",
            default_message: "Lost",
            description: "In the choice of how a 5-star's or 4-star's 50/50 went: it wasn't the featured one",
        ),
        format_message!(
            intl,
            id: "correction.outcome.guaranteed",
            default_message: "Guaranteed",
            description: "In the choice of how a 5-star's or 4-star's 50/50 went: there was none, it was sure to be the featured one",
        ),
    ]
}

/// The choices for whether the next 5 star is guaranteed. None works it out from the history
const GUARANTEES: [Option<bool>; 3] = [None, Some(false), Some(true)];

/// The labels of [`GUARANTEES`], in its order
fn guarantee_labels(intl: &Intl, pool: Pool) -> [String; 3] {
    [
        format_message!(
            intl,
            id: "correction.guarantee.auto",
            default_message: "Auto",
            description: "In the choice of whether the next 5-star is guaranteed to be the featured one: worked out from the history, not set by hand",
        ),
        pool.odds().message(intl),
        format_message!(
            intl,
            id: "correction.guarantee.guaranteed",
            default_message: "Guaranteed",
            description: "In the choice of whether the next 5-star is guaranteed to be the featured one. The other one is 50/50",
        ),
    ]
}

/// The correction sheet's fields: a pull's pity and how its 50/50 went, or the counters and the
/// guarantee after a pull
fn correction_body(editing: &Editing, intl: &Intl, t: &Theme) -> El {
    let number = |key: &'static str, label: String, edit: &rune::TextEdit, field: fn(&mut Editing) -> &mut rune::TextEdit| {
        let input = TextInput::new(edit)
            .label(label.clone())
            .on_edit(move |s: &mut Ui| field(s.warps.editing.as_mut().expect("the sheet is open while it's edited")))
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

    let mut body = col()
        .w_full()
        .px(22.0)
        .pt(14.0)
        .pb(20.0)
        .gap(12.0)
        .child(text(explanation(intl, editing)).font(theme::SMALL).color(t.muted).wrap());

    match editing.place {
        Place::At => {
            let label = pull_pity_label(intl, editing.rarity);
            body = body.child(number("correct-pity", label, &editing.pity5, |e| &mut e.pity5));
            if editing.rate_up {
                let labels = outcome_labels(intl);
                let picked = OUTCOMES.iter().position(|outcome| *outcome == editing.outcome);
                let odds = editing.pool.odds().message(intl);
                body = body.child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(text(odds.clone()).font(theme::BODY).color(t.text))
                        .child(
                            SegmentedControl::new(&labels, picked)
                                .label(format_message!(
                                    intl,
                                    id: "correction.outcome.label",
                                    default_message: "How its {odds} went",
                                    description: "Name of the choice between Auto, Won, Lost and Guaranteed, for a 5-star or 4-star, read out by screen readers. The odds of it being the featured one are 50/50, or 75/25 on light cone banners: How its 50/50 went",
                                    values: { odds: odds },
                                ))
                                .fit()
                                .on_pick(|s: &mut Ui, i, _| {
                                    if let Some(editing) = s.warps.editing.as_mut() {
                                        editing.outcome = OUTCOMES[i];
                                    }
                                })
                                .build(&t.kit)
                                .key("correct-outcome"),
                        ),
                );
            }
        }
        Place::After => {
            let pity5 = format_message!(
                intl,
                id: "correction.counter.pity5",
                default_message: "5-star pity",
                description: "Label of a number field: how many pulls were made since the last 5-star",
            );
            let pity4 = format_message!(
                intl,
                id: "correction.counter.pity4",
                default_message: "4-star pity",
                description: "Label of a number field: how many pulls were made since the last 4-star",
            );
            body = body
                .child(number("correct-pity5", pity5, &editing.pity5, |e| &mut e.pity5))
                .child(number("correct-pity4", pity4, &editing.pity4, |e| &mut e.pity4));
            if editing.rate_up {
                let labels = guarantee_labels(intl, editing.pool);
                let picked = GUARANTEES.iter().position(|guarantee| *guarantee == editing.guarantee5);
                let heading = format_message!(
                    intl,
                    id: "correction.guarantee",
                    default_message: "Next 5-star",
                    description: "Label above the choice between Auto, 50/50 and Guaranteed",
                );
                body = body.child(
                    col().w_full().gap(6.0).child(text(heading).font(theme::BODY).color(t.text)).child(
                        SegmentedControl::new(&labels, picked)
                            .label(format_message!(
                                intl,
                                id: "correction.guarantee.label",
                                default_message: "Whether the next 5-star is guaranteed",
                                description: "Name of the choice between Auto, 50/50 and Guaranteed, read out by screen readers. Guaranteed: sure to be the featured one",
                            ))
                            .fit()
                            .on_pick(|s: &mut Ui, i, _| {
                                if let Some(editing) = s.warps.editing.as_mut() {
                                    editing.guarantee5 = GUARANTEES[i];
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
        actions = actions.child(
            text(error.message(intl))
                .font(theme::SMALL)
                .color(t.bad)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        );
    } else {
        actions = actions.child(el().grow(1.0));
    }
    if editing.existing.is_some() {
        let reset = format_message!(
            intl,
            id: "correction.reset",
            default_message: "Reset",
            description: "Button that removes the correction the user made to a pity",
        );
        actions = actions.child(pill("correct-reset", &reset, Pill::Quiet).build(t, |s: &mut Ui, _| s.remove_correction(None)));
    }
    let save = format_message!(
        intl,
        id: "correction.save",
        default_message: "Save",
        description: "Button that saves the correction the user made to a pity",
    );
    actions = actions.child(
        pill("correct-save", &save, Pill::Primary)
            .enabled(error.is_none())
            .build(t, |s: &mut Ui, _| s.save_correction()),
    );
    body.child(actions)
}
