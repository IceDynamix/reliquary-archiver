//! Where capturing stands: the steps as a node track, what to do next while waiting, what's in
//! the way when something is, and what the account holds once it's in.

use rune::{Cx, El, Icon, col, el, icon, row, text};
use rune_kit::SegmentedControl;

use super::format::{grouped, sentence};
use super::parts::{Node, Pill, dot_sep, kicker, lead_plate, node_track, pill, rule, tab};
use crate::gui::icons;
use crate::gui::state::{Inventory, Stage, Ui, Update};
use crate::gui::theme::{self, Theme};

const NPCAP_URL: &str = "https://npcap.com/#download";

/// What the status plate leads with
struct Headline {
    /// The small capitals over the title
    kicker: &'static str,
    title: String,
    detail: String,
    /// Marks a problem, in red
    problem: Option<&'static Icon>,
    actions: Vec<El>,
}

pub fn view(s: &Ui, cx: &Cx<Ui>, t: &Theme) -> El {
    let (label, body) = match s.stage() {
        Stage::Ready { uid, inventory } => ("Archive", ready(s, t, uid, inventory)),
        stage => ("Capture", pending(s, t, stage)),
    };
    lead_plate("status", cx, t)
        .w_full()
        .child(tab("status-tab", label, t.accent, t))
        .child(
            col()
                .w_full()
                .px(22.0)
                .pt(12.0)
                .pb(20.0)
                .gap(16.0)
                .children(account_picker(s, t))
                .child(body),
        )
}

fn pending(s: &Ui, t: &Theme, stage: Stage) -> El {
    let headline = problem(s, t).unwrap_or_else(|| match stage {
        Stage::Reading { uid } => Headline {
            kicker: "Logged in",
            title: format!("Reading UID {uid}"),
            detail: "Loading your account…".into(),
            problem: None,
            actions: Vec::new(),
        },
        _ => Headline {
            kicker: "Waiting for the game",
            title: "Log in to the game".into(),
            detail: "Start the game and log in. Already in? Log out to the title screen and back in.".into(),
            problem: None,
            actions: Vec::new(),
        },
    });

    let capturing = if s.needs_admin || s.capture.error.is_some() {
        Node::Blocked
    } else {
        Node::Done
    };
    let (login, data) = match stage {
        _ if capturing != Node::Done => (Node::Todo, Node::Todo),
        Stage::Waiting if s.capture.unsupported => (Node::Blocked, Node::Todo),
        Stage::Waiting => (Node::Active, Node::Todo),
        _ if s.capture.stalled || s.capture.unsupported => (Node::Done, Node::Blocked),
        _ => (Node::Done, Node::Active),
    };

    let accent = if headline.problem.is_some() { t.bad } else { t.accent };
    let mut title = row().w_full().gap(10.0).center_y();
    if let Some(glyph) = headline.problem {
        title = title.child(icon(glyph, 22.0).color(t.bad));
    }
    title = title.child(
        text(headline.title)
            .key("headline")
            .font(theme::HEADLINE)
            .color(t.text)
            .wrap()
            .grow(1.0)
            .min_w(0.0),
    );

    let actions = (!headline.actions.is_empty()).then(|| row().gap(8.0).children(headline.actions));
    col()
        .key("pending")
        .w_full()
        .gap(14.0)
        .child(node_track(&[("Capture", capturing), ("Log in", login), ("Load account", data)], t))
        .child(rule(t))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(kicker(headline.kicker, accent))
                .child(title)
                .children(
                    (!headline.detail.is_empty()).then(|| text(headline.detail).key("detail").font(theme::BODY).color(t.muted).wrap()),
                ),
        )
        .children(actions)
}

/// Something that keeps the data from coming in, most pressing first
fn problem(s: &Ui, t: &Theme) -> Option<Headline> {
    if s.needs_admin {
        return Some(Headline {
            kicker: "Can't capture",
            title: "Administrator rights needed".into(),
            detail: String::new(),
            problem: Some(&icons::SHIELD),
            actions: vec![
                pill("restart-as-admin", "Restart as administrator", Pill::Primary).build(t, crate::gui::restart_as_admin),
                pill("get-pcap-version", "No-admin version", Pill::Quiet).build(t, |_, _| super::open_url(super::RELEASES_URL)),
            ],
        });
    }
    if s.capture.error.is_some() && cfg!(all(windows, feature = "pcap")) {
        return Some(ways_to_capture(s, t));
    }
    if let Some(error) = &s.capture.error {
        return Some(Headline {
            kicker: "Can't capture",
            title: "No network traffic".into(),
            detail: format!("{}. Trying again…", sentence(&error.message)),
            problem: Some(&icons::ALERT),
            actions: Vec::new(),
        });
    }
    if s.capture.unsupported {
        let mut actions = Vec::new();
        if s.updates_supported {
            let checking = matches!(s.update, Update::Checking | Update::Installing);
            actions.push(
                pill("check-for-updates", "Check for updates", Pill::Primary)
                    .enabled(!checking)
                    .build(t, |s, _| s.check_for_update()),
            );
        }
        actions.push(pill("ask-on-discord", "Ask on Discord", Pill::Quiet).build(t, |_, _| super::open_url(super::DISCORD_URL)));
        return Some(Headline {
            kicker: "Can't read the game",
            title: "This game version isn't supported yet".into(),
            detail: "Wait for an archiver update for this game version.".into(),
            problem: Some(&icons::ALERT),
            actions,
        });
    }
    if s.capture.stalled {
        return Some(Headline {
            kicker: "Data missed",
            title: "Capture interrupted".into(),
            detail: "Some data was missed. Log out to the title screen and back in.".into(),
            problem: Some(&icons::ALERT),
            actions: Vec::new(),
        });
    }
    None
}

/// What to do when pcap can't capture on Windows, which is nearly always Npcap missing. What went
/// wrong is left to the log: it names a DLL, which tells most people nothing.
///
/// With pktmon built in too there are two ways out, and neither is the better one: Npcap has to be
/// installed, but only once, and administrator rights have to be given on every start. So they're
/// shown alike, each led by what it asks of the user
fn ways_to_capture(s: &Ui, t: &Theme) -> Headline {
    // pcap looks for Npcap once and remembers it wasn't there, so a new install takes a restart
    let npcap = if s.capture.npcap_opened {
        way(
            "npcap",
            "Installed Npcap?",
            "Restart the archiver to start capturing.",
            pill("restart", "Restart", Pill::Primary).build(t, |_, tx| tx.relaunch()),
            t,
        )
    } else {
        way(
            "npcap",
            "Set up once",
            "Install Npcap, a free program that lets the archiver see the game.",
            pill("install-npcap", "Install Npcap", Pill::Primary).build(t, |s, _| {
                super::open_url(NPCAP_URL);
                s.capture.npcap_opened = true;
            }),
            t,
        )
    };

    let mut ways = row().key("ways").w_full().gap(18.0).items_stretch().child(npcap);
    let either = cfg!(feature = "pktmon");
    if either {
        ways = ways.child(el().w(1.0).fill(t.line)).child(way(
            "admin",
            "Nothing to install",
            "Windows asks for permission each time you start the archiver.",
            pill("restart-as-admin", "Restart as admin", Pill::Primary).build(t, crate::gui::restart_as_admin),
            t,
        ));
    }
    Headline {
        kicker: "Setup needed",
        title: "The archiver can't see the game yet".into(),
        detail: if either {
            "Pick either one, both work.".into()
        } else {
            String::new()
        },
        problem: Some(&icons::ALERT),
        actions: vec![ways],
    }
}

/// One of the [`ways_to_capture`]: what it asks of the user, and the button that does it, which
/// lines up with the one next to it
fn way(key: &str, title: &str, detail: &str, button: El, t: &Theme) -> El {
    col()
        .key(key)
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(title).font(theme::TITLE).color(t.text).wrap())
        .child(text(detail).font(theme::BODY).color(t.muted).wrap())
        .child(el().grow(1.0).min_h(8.0))
        .child(button.w_full())
}

fn ready(s: &Ui, t: &Theme, uid: u32, inventory: Inventory) -> El {
    // An interrupted capture still has the data from before, but the user has to relog to catch up
    let (kicker_text, kicker_tint, title, note, note_color) = if s.capture.stalled {
        (
            "Capture interrupted",
            t.warn,
            "Missing recent changes",
            "Log out to the title screen and back in to catch up.",
            t.text,
        )
    } else {
        ("Recorded", t.good, "Archive ready", "Updates live as you play.", t.faint)
    };

    let count = |key: &'static str, count: usize, label: &'static str| {
        col()
            .key(key)
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .items_center()
            .child(text(grouped(count)).key("count").font(theme::NUMBER).color(t.accent))
            .child(kicker(label, t.muted))
    };
    let divider = || el().w(1.0).h(40.0).fill(t.line).self_center();

    col()
        .key("ready")
        .w_full()
        .gap(16.0)
        .child(
            col()
                .gap(4.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(kicker(kicker_text, kicker_tint))
                        .child(dot_sep(t))
                        .child(kicker(&format!("UID {uid}"), t.muted).key("uid")),
                )
                .child(text(title).key("headline").font(theme::HEADLINE).color(t.text)),
        )
        .child(rule(t))
        .child(
            row()
                .key("inventory")
                .w_full()
                .py(4.0)
                .child(count("relics", inventory.relics, "Relics"))
                .child(divider())
                .child(count("light-cones", inventory.light_cones, "Light cones"))
                .child(divider())
                .child(count("characters", inventory.characters, "Characters"))
                .child(divider())
                .child(count("materials", inventory.materials, "Materials")),
        )
        .child(text(note).key("note").font(theme::SMALL).color(note_color).wrap())
}

/// Picks the account to export when more than one logged in
fn account_picker(s: &Ui, t: &Theme) -> Option<El> {
    if s.accounts.len() < 2 {
        return None;
    }
    let labels: Vec<String> = s.accounts.iter().map(|a| format!("UID {}", a.uid)).collect();
    let selected = s.accounts.iter().position(|a| Some(a.uid) == s.selected);
    let uids: Vec<u32> = s.accounts.iter().map(|a| a.uid).collect();
    Some(
        row().w_full().gap(10.0).center_y().child(kicker("Account", t.muted)).child(
            SegmentedControl::new(&labels, selected)
                .label("Account")
                .fit()
                .on_pick(move |s: &mut Ui, i, _| s.select(uids[i]))
                .build(&t.kit)
                .key("accounts"),
        ),
    )
}
