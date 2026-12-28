//! The two ways into the optimizer: live sync, which keeps it current while the app runs, and an
//! export file for its import. Laid out like the game's detail band: a gold title, what it means,
//! and the action past a divider.

use rune::{Cx, El, Tx, col, row, text};

use super::parts::{Pill, Tone, option_row, perforation, pill, status_dot, tab, ticket};
use crate::gui::icons;
use crate::gui::state::{LiveSync, Panel, Stage, Ui, server_error};
use crate::gui::theme::{self, Theme};
use crate::i18n::{Intl, format_message};

pub fn view(s: &Ui, cx: &Cx<Ui>, t: &Theme) -> El {
    let label = format_message!(
        &s.intl,
        id: "optimizer.tab",
        default_message: "Optimizer",
        description: "Title of the card about getting data into the optimizer, a website that picks the best gear for characters",
    );
    ticket("delivery", &["delivery-perforation"], cx, t)
        .w_full()
        .child(tab("delivery-tab", &label, t.secondary, t))
        .child(live_sync(s, t).px(22.0).py(14.0))
        .child(perforation("delivery-perforation", cx, t))
        .child(export_file(s, t).px(22.0).py(14.0))
}

/// Whether live sync is running, and what's connected to it
fn sync_status_text(intl: &Intl, sync: &LiveSync) -> String {
    match sync {
        LiveSync::Starting => format_message!(
            intl,
            id: "optimizer.sync.starting",
            default_message: "Starting…",
            description: "Status of live sync, the feature that sends data to the optimizer website",
        ),
        LiveSync::Running { clients: 0, .. } => format_message!(
            intl,
            id: "optimizer.sync.waiting",
            default_message: "Waiting for the optimizer",
            description: "Status of live sync: it's running, but the optimizer website hasn't connected to it yet",
        ),
        LiveSync::Running { clients, .. } => format_message!(
            intl,
            id: "optimizer.sync.connected",
            default_message: "{clients, plural, one {Optimizer connected} other {# optimizer tabs connected}}",
            description: "Status of live sync: how many browser tabs with the optimizer website are connected to it",
            values: { clients: *clients as u64 },
        ),
        LiveSync::Failed(error) => format_message!(
            intl,
            id: "optimizer.sync.failed",
            default_message: "Couldn't start: {error}",
            description: "Status of live sync, the feature that sends data to the optimizer website. The error is a sentence such as \"Port 23313 is in use. Close other copies or choose another port.\", or English text from the system",
            values: { error: server_error(intl, error) },
        ),
        LiveSync::Closed => format_message!(
            intl,
            id: "optimizer.sync.paused",
            default_message: "Paused for update",
            description: "Status of live sync: it's off while the app updates itself",
        ),
    }
}

fn live_sync(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let status = sync_status_text(intl, &s.sync);
    let (tone, address) = match &s.sync {
        LiveSync::Starting | LiveSync::Closed => (Tone::Quiet, None),
        LiveSync::Running { port, clients: 0 } => (Tone::Quiet, Some(*port)),
        LiveSync::Running { port, .. } => (Tone::Good, Some(*port)),
        LiveSync::Failed(_) => (Tone::Bad, None),
    };

    let mut detail = col().gap(3.0).child(
        row()
            .gap(7.0)
            .center_y()
            .child(status_dot(tone.dot(t), false, 6.0, t))
            .child(text(status).key("sync-status").font(theme::SMALL).color(tone.ink(t)).truncate()),
    );

    let action = match (&s.sync, address) {
        (_, Some(port)) => {
            let url = format!("ws://localhost:{port}/ws");
            detail = detail.child(text(url.clone()).key("address").font(theme::MONO).color(t.faint).selectable(true));
            let copy = format_message!(
                intl,
                id: "optimizer.sync.copy",
                default_message: "Copy",
                description: "Button that copies live sync's address",
            );
            Some(
                pill("copy-address", &copy, Pill::Secondary)
                    .glyph(&icons::COPY)
                    .build(t, move |s: &mut Ui, tx: &mut Tx| {
                        tx.copy(url.clone());
                        let title = format_message!(
                            &s.intl,
                            id: "optimizer.sync.copied.title",
                            default_message: "Address copied",
                            description: "Title of a notification. The address is live sync's, for the user to paste into the optimizer website",
                        );
                        let detail = format_message!(
                            &s.intl,
                            id: "optimizer.sync.copied.detail",
                            default_message: "Paste it into the optimizer",
                            description: "Under \"Address copied\" in a notification. \"It\" is live sync's address. The optimizer is a website that picks the best gear for characters",
                        );
                        s.notify_info(title, detail, tx);
                    }),
            )
        }
        (LiveSync::Failed(_), None) => {
            let change = format_message!(
                intl,
                id: "optimizer.sync.change-port",
                default_message: "Change port",
                description: "Button that opens the settings for the network port of live sync, when it couldn't start",
            );
            Some(pill("change-port", &change, Pill::Secondary).build(t, |s, _| s.toggle_panel(Panel::Settings)))
        }
        _ => None,
    };

    let title = format_message!(
        intl,
        id: "optimizer.sync.title",
        default_message: "Live sync",
        description: "Name of the feature that keeps the optimizer website up to date while the app runs. The optimizer picks the best gear for characters",
    );
    option_row("live-sync", &icons::BROADCAST, &title, detail, action, t)
}

fn export_file(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let ready = matches!(s.stage(), Stage::Ready { .. });
    let detail = if ready {
        format_message!(
            intl,
            id: "optimizer.export.ready",
            default_message: "JSON for the optimizer's import",
            description: "Under \"Export file\", once there is one to save. The optimizer is a website that picks the best gear for characters, and its import is where the file goes",
        )
    } else {
        format_message!(
            intl,
            id: "optimizer.export.waiting",
            default_message: "Available after login",
            description: "Under \"Export file\", until the user has logged in to the game. It's the file that is available",
        )
    };
    let title = format_message!(
        intl,
        id: "optimizer.export.title",
        default_message: "Export file",
        description: "Title over saving the account's data to a file. A noun, not an instruction",
    );
    let label = format_message!(
        intl,
        id: "optimizer.export.save",
        default_message: "Save",
        description: "Button that saves the export file",
    );
    let save = pill("save-export", &label, if ready { Pill::Primary } else { Pill::Secondary })
        .glyph(&icons::DOWNLOAD)
        .enabled(ready)
        .build(t, |s: &mut Ui, tx: &mut Tx| s.save_export(tx));
    option_row(
        "export-file",
        &icons::DOWNLOAD,
        &title,
        text(detail).font(theme::SMALL).color(t.muted).truncate(),
        save,
        t,
    )
}
