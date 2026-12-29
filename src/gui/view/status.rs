//! Where capturing stands: the steps as a node track, what to do next while waiting, what's in
//! the way when something is, and what the account holds once it's in.

use rune::{Cx, El, Icon, col, el, icon, row, text};
use rune_kit::SegmentedControl;

use super::parts::{Node, Pill, kicker, lead_plate, node_track, pill, rule, tab};
use crate::capture::CaptureError;
use crate::gui::icons;
#[cfg(target_os = "linux")]
use crate::gui::state::Allow;
use crate::gui::state::{Inventory, Stage, Ui, Update};
use crate::gui::theme::{self, Theme};
use crate::i18n::{self, Intl, format_message};

const NPCAP_URL: &str = "https://npcap.com/#download";

/// What the status plate leads with
struct Headline {
    title: String,
    /// What the title and the steps above it don't say already. May be empty
    detail: String,
    /// Marks a problem, in red
    problem: Option<&'static Icon>,
    actions: Vec<El>,
}

pub fn view(s: &Ui, cx: &Cx<Ui>, t: &Theme) -> El {
    let intl = &s.intl;
    let (label, body) = match s.stage() {
        Stage::Ready { uid, inventory } => (
            format_message!(
                intl,
                id: "status.tab.archive",
                default_message: "Archive",
                description: "Title of the card with the account's data, once it's in. A noun: the archive is that data",
            ),
            ready(s, t, uid, inventory),
        ),
        stage => (
            format_message!(
                intl,
                id: "status.tab.capture",
                default_message: "Capture",
                description: "Title of the card about reading the game's network traffic, until the account's data is in. A noun",
            ),
            pending(s, t, stage),
        ),
    };
    lead_plate("status", cx, t)
        .w_full()
        .child(tab("status-tab", &label, t.accent, t))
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
    let intl = &s.intl;
    let headline = problem(s, t).unwrap_or_else(|| match stage {
        Stage::Reading { uid } => Headline {
            title: format_message!(
                intl,
                id: "status.reading.title",
                default_message: "Reading UID {uid}…",
                description: "Headline while the data of the account that just logged in to the game comes in. A UID is an account's number in the game",
                values: { uid: u64::from(uid) },
            ),
            detail: String::new(),
            problem: None,
            actions: Vec::new(),
        },
        _ => Headline {
            title: format_message!(
                intl,
                id: "status.waiting.title",
                default_message: "Log in to the game",
                description: "Headline while the app waits for the user to log in to the game. An instruction",
            ),
            detail: format_message!(
                intl,
                id: "status.waiting.detail",
                default_message: "Already in? Log out to the title screen and back in.",
                description: "Under \"Log in to the game\", for someone who logged in before starting this app. The title screen is the game's",
            ),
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

    let steps = [
        format_message!(
            intl,
            id: "status.step.capture",
            default_message: "Capture",
            description: "First of three steps in a row, of getting the account's data: reading the game's network traffic. A noun. Room for about 14 letters",
        ),
        format_message!(
            intl,
            id: "status.step.log-in",
            default_message: "Log in",
            description: "Second of three steps in a row, of getting the account's data: the user logs in to the game. An instruction. Room for about 14 letters",
        ),
        format_message!(
            intl,
            id: "status.step.load",
            default_message: "Load account",
            description: "Last of three steps in a row, of getting the account's data: the data comes in. Room for about 14 letters",
        ),
    ];
    let actions = (!headline.actions.is_empty()).then(|| row().gap(8.0).children(headline.actions));
    col()
        .key("pending")
        .w_full()
        .gap(14.0)
        .child(node_track(
            &[
                ("capture", &steps[0], capturing),
                ("log-in", &steps[1], login),
                ("load", &steps[2], data),
            ],
            t,
        ))
        .child(rule(t))
        .child(
            col().w_full().gap(6.0).child(title).children(
                (!headline.detail.is_empty()).then(|| text(headline.detail).key("detail").font(theme::BODY).color(t.muted).wrap()),
            ),
        )
        .children(actions)
}

/// What went wrong with the capture. The part after the colon comes from the system or the capture library
fn capture_error(error: &CaptureError, intl: &Intl) -> String {
    match error {
        CaptureError::Device(e) => format_message!(
            intl,
            id: "status.no-traffic.device",
            default_message: "Couldn't open the capture source: {error}. Trying again…",
            description: "Under \"No network traffic\". The capture source is a network device. The error is in English, from the system or the capture library. \"Trying again\" is what the app does by itself",
            values: { error: e.to_string() },
        ),
        CaptureError::Filter(e) => format_message!(
            intl,
            id: "status.no-traffic.filter",
            default_message: "Couldn't apply the capture filter: {error}. Trying again…",
            description: "Under \"No network traffic\". The filter picks out the game's network traffic. The error is in English, from the system or the capture library. \"Trying again\" is what the app does by itself",
            values: { error: e.to_string() },
        ),
        CaptureError::Capture(e) => format_message!(
            intl,
            id: "status.no-traffic.capture",
            default_message: "Couldn't read network traffic: {error}. Trying again…",
            description: "Under \"No network traffic\". The error is in English, from the system or the capture library. \"Trying again\" is what the app does by itself",
            values: { error: e.to_string() },
        ),
        #[cfg(target_os = "linux")]
        CaptureError::NotAllowed { .. } => format_message!(
            intl,
            id: "status.not-allowed.detail",
            default_message: "The archiver needs permission to capture network traffic.",
            description: "Under \"Permission needed\". Only on Linux. The archiver is this app",
        ),
    }
}

/// The button that allows capturing, if there can be one, and the command that does the same
#[cfg(target_os = "linux")]
fn ways_to_allow(command: &str, s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let has_button = s.capture.allow != Allow::Command;
    let button = has_button.then(|| {
        let allow = format_message!(
            intl,
            id: "status.not-allowed.allow",
            default_message: "Allow capture",
            description: "Button that asks for the user's password, to give this app permission to capture network traffic. The app restarts after that",
        );
        pill("allow-capture", &allow, Pill::Primary)
            .enabled(s.capture.allow == Allow::Button)
            .build(t, |s, _| s.allow_capture())
    });
    let instead = if has_button {
        format_message!(
            intl,
            id: "status.not-allowed.or-command",
            default_message: "If that doesn't work, run this in a terminal and restart the archiver:",
            description: "Between the button \"Allow capture\" and a command that does the same as the button. The archiver is this app",
        )
    } else {
        format_message!(
            intl,
            id: "status.not-allowed.command",
            default_message: "Run this in a terminal and restart the archiver:",
            description: "Over a command that gives the archiver, which is this app, permission to capture network traffic",
        )
    };
    col().w_full().gap(14.0).children(button.map(|button| row().child(button))).child(
        col()
            .w_full()
            .gap(6.0)
            .child(text(instead).key("instead").font(theme::BODY).color(t.muted).wrap())
            .child(
                text(command.to_owned())
                    .key("command")
                    .font(theme::MONO)
                    .color(t.text)
                    .wrap()
                    .selectable(true),
            ),
    )
}

/// Something that keeps the data from coming in, most pressing first
fn problem(s: &Ui, t: &Theme) -> Option<Headline> {
    let intl = &s.intl;
    if s.needs_admin {
        let restart = format_message!(
            intl,
            id: "status.admin.restart",
            default_message: "Restart as administrator",
            description: "Button that restarts this app with administrator rights",
        );
        let no_admin = format_message!(
            intl,
            id: "status.admin.no-admin-version",
            default_message: "No-admin version",
            description: "Button to download a version of the archiver that works without administrator rights",
        );
        return Some(Headline {
            title: format_message!(
                intl,
                id: "status.admin.title",
                default_message: "Administrator rights needed",
                description: "Headline when this app needs administrator rights to read the game's network traffic",
            ),
            detail: String::new(),
            problem: Some(&icons::SHIELD),
            actions: vec![
                pill("restart-as-admin", &restart, Pill::Primary).build(t, crate::gui::restart_as_admin),
                pill("get-pcap-version", &no_admin, Pill::Quiet).build(t, |_, _| super::open_url(super::RELEASES_URL)),
            ],
        });
    }
    if s.capture.error.is_some() && cfg!(all(windows, feature = "pcap")) {
        return Some(ways_to_capture(s, t));
    }
    if let Some(error) = &s.capture.error {
        #[cfg(target_os = "linux")]
        if let CaptureError::NotAllowed { command } = &*error.cause {
            return Some(Headline {
                title: format_message!(
                    intl,
                    id: "status.not-allowed.title",
                    default_message: "Permission needed",
                    description: "Headline when this app isn't allowed to capture network traffic. Only on Linux",
                ),
                detail: capture_error(&error.cause, intl),
                problem: Some(&icons::SHIELD),
                actions: vec![ways_to_allow(command, s, t)],
            });
        }
        return Some(Headline {
            title: format_message!(
                intl,
                id: "status.no-traffic.title",
                default_message: "No network traffic",
                description: "Headline when this app can't read the network traffic the game makes. The reason is under it",
            ),
            detail: capture_error(&error.cause, intl),
            problem: Some(&icons::ALERT),
            actions: Vec::new(),
        });
    }
    if s.capture.unsupported {
        let mut actions = Vec::new();
        if s.updates_supported {
            let checking = matches!(s.update, Update::Checking | Update::Installing);
            let check = format_message!(
                intl,
                id: "status.unsupported.check-for-updates",
                default_message: "Check for updates",
                description: "Button that checks for a new version of this app, when it can't read the game's current version",
            );
            actions.push(
                pill("check-for-updates", &check, Pill::Primary)
                    .enabled(!checking)
                    .build(t, |s, _| s.check_for_update()),
            );
        }
        let ask = format_message!(
            intl,
            id: "status.unsupported.ask-on-discord",
            default_message: "Ask on Discord",
            description: "Button that opens this app's Discord server",
        );
        actions.push(pill("ask-on-discord", &ask, Pill::Quiet).build(t, |_, _| super::open_url(super::DISCORD_URL)));
        return Some(Headline {
            title: format_message!(
                intl,
                id: "status.unsupported.title",
                default_message: "This game version isn't supported yet",
                description: "Headline after the game was updated, until this app is updated to read the new version",
            ),
            detail: format_message!(
                intl,
                id: "status.unsupported.detail",
                default_message: "Wait for an archiver update.",
                description: "Under \"This game version isn't supported yet\". The archiver is this app",
            ),
            problem: Some(&icons::ALERT),
            actions,
        });
    }
    if s.capture.stalled {
        return Some(Headline {
            title: format_message!(
                intl,
                id: "status.interrupted.title",
                default_message: "Capture interrupted",
                description: "Headline when this app lost track of the game's network traffic before the account's data was in",
            ),
            detail: format_message!(
                intl,
                id: "status.interrupted.detail",
                default_message: "Log out to the title screen and back in.",
                description: "Under \"Capture interrupted\". An instruction for in the game: leave to its title screen, then log in again",
            ),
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
    let intl = &s.intl;
    // pcap looks for Npcap once and remembers it wasn't there, so a new install takes a restart
    let npcap = if s.capture.npcap_opened {
        way(
            "npcap",
            &format_message!(
                intl,
                id: "status.npcap.installed.title",
                default_message: "Installed Npcap?",
                description: "Headline over a button that restarts this app, after the user went to download Npcap, a program that lets it read network traffic. Asks whether they have installed it",
            ),
            &format_message!(
                intl,
                id: "status.npcap.installed.detail",
                default_message: "Restart the archiver to start capturing.",
                description: "Under \"Installed Npcap?\". The archiver is this app, and capturing is reading the game's network traffic",
            ),
            pill(
                "restart",
                &format_message!(
                    intl,
                    id: "status.npcap.installed.restart",
                    default_message: "Restart",
                    description: "Button that restarts this app, after Npcap was installed",
                ),
                Pill::Primary,
            )
            .build(t, |_, tx| tx.relaunch()),
            t,
        )
    } else {
        way(
            "npcap",
            &format_message!(
                intl,
                id: "status.npcap.install.title",
                default_message: "Set up once",
                description: "Over the choice to install Npcap, a program that lets this app read network traffic. That has to be done only once, unlike the other choice, giving administrator rights on every start. An instruction",
            ),
            // What sets it apart from the other way, when there is one
            &if cfg!(feature = "pktmon") {
                format_message!(
                    intl,
                    id: "status.npcap.install.no-admin",
                    default_message: "With Npcap, the archiver doesn't need admin.",
                    description: "Under \"Set up once\", why to install Npcap, a program that lets this app read network traffic. The archiver is this app, and \"admin\" is short for administrator rights",
                )
            } else {
                format_message!(
                    intl,
                    id: "status.npcap.install.detail",
                    default_message: "Get the installer from npcap.com.",
                    description: "Under \"Set up once\". Npcap is a program that lets this app read network traffic, and npcap.com is its website",
                )
            },
            pill(
                "install-npcap",
                &format_message!(
                    intl,
                    id: "status.npcap.install.button",
                    default_message: "Install Npcap",
                    description: "Button that opens the website of Npcap, a program that lets this app read network traffic",
                ),
                Pill::Primary,
            )
            .build(t, |s, _| {
                super::open_url(NPCAP_URL);
                s.capture.npcap_opened = true;
            }),
            t,
        )
    };

    let mut ways = row().key("ways").w_full().gap(18.0).items_stretch().child(npcap);
    if cfg!(feature = "pktmon") {
        ways = ways.child(el().w(1.0).fill(t.line)).child(way(
            "admin",
            &format_message!(
                intl,
                id: "status.pktmon.title",
                default_message: "Nothing to install",
                description: "Over the choice to restart this app with administrator rights. Unlike the other choice, Npcap, nothing has to be installed for it",
            ),
            &format_message!(
                intl,
                id: "status.pktmon.detail",
                default_message: "Windows asks for permission each time you start the archiver.",
                description: "Under \"Nothing to install\". The permission is for administrator rights, and the archiver is this app",
            ),
            pill(
                "restart-as-admin",
                &format_message!(
                    intl,
                    id: "status.pktmon.restart",
                    default_message: "Restart as admin",
                    description: "Button that restarts this app with administrator rights. It's narrow, keep it short",
                ),
                Pill::Primary,
            )
            .build(t, crate::gui::restart_as_admin),
            t,
        ));
    }
    Headline {
        title: format_message!(
            intl,
            id: "status.cannot-capture.title",
            default_message: "The archiver can't see the game yet",
            description: "Headline over two choices that let this app read the game's network traffic: installing a program, or giving it administrator rights. The archiver is this app",
        ),
        detail: String::new(),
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
    let intl = &s.intl;
    // An interrupted capture still has the data from before, but the user has to relog to catch up
    let stalled = s.capture.stalled;
    let (title, note, note_color) = if stalled {
        (
            format_message!(
                intl,
                id: "status.behind.title",
                default_message: "Missing recent changes",
                description: "Headline: the account's data is there, but not what changed in the game since",
            ),
            format_message!(
                intl,
                id: "status.behind.detail",
                default_message: "Log out to the title screen and back in to catch up.",
                description: "Under \"Missing recent changes\". An instruction for in the game: leave to its title screen, then log in again. Then this app has the newest data",
            ),
            t.text,
        )
    } else {
        (
            format_message!(
                intl,
                id: "status.ready.title",
                default_message: "Archive ready",
                description: "Headline once the account's data is in. The archive is that data, ready to export",
            ),
            format_message!(
                intl,
                id: "status.ready.detail",
                default_message: "Updates live as you play.",
                description: "Under \"Archive ready\". The account's data stays up to date by itself while the user plays the game",
            ),
            t.faint,
        )
    };

    let count = |key: &'static str, count: usize, label: String| {
        col()
            .key(key)
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .items_center()
            .child(text(i18n::number(intl, count)).key("count").font(theme::NUMBER).color(t.accent))
            .child(kicker(&label, t.muted))
    };
    let divider = || el().w(1.0).h(40.0).fill(t.line).self_center();
    // Captions, each shown under its count
    let relics = format_message!(
        intl,
        id: "status.inventory.relics",
        default_message: "Relics",
        description: "Caption under how many the account has. Relics are the game's gear for characters, use the name from the game",
    );
    let light_cones = format_message!(
        intl,
        id: "status.inventory.light-cones",
        default_message: "Light cones",
        description: "Caption under how many the account has. Light cones are the game's weapons, use the name from the game",
    );
    let characters = format_message!(
        intl,
        id: "status.inventory.characters",
        default_message: "Characters",
        description: "Caption under how many the account has. They are the game's playable characters",
    );
    let materials = format_message!(
        intl,
        id: "status.inventory.materials",
        default_message: "Materials",
        description: "Caption under how many kinds the account has. Materials are what characters and gear are upgraded with, use the name from the game",
    );

    col()
        .key("ready")
        .w_full()
        .gap(16.0)
        .child(
            col()
                .gap(4.0)
                // With more than one account the picker above shows whose this is
                .children((s.accounts.len() < 2).then(|| kicker(&account_label(s, uid), t.muted).key("uid")))
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .children(stalled.then(|| icon(&icons::ALERT, 22.0).color(t.warn)))
                        .child(text(title).key("headline").font(theme::HEADLINE).color(t.text)),
                ),
        )
        .child(rule(t))
        .child(
            row()
                .key("inventory")
                .w_full()
                .py(4.0)
                .child(count("relics", inventory.relics, relics))
                .child(divider())
                .child(count("light-cones", inventory.light_cones, light_cones))
                .child(divider())
                .child(count("characters", inventory.characters, characters))
                .child(divider())
                .child(count("materials", inventory.materials, materials)),
        )
        .child(text(note).key("note").font(theme::SMALL).color(note_color).wrap())
}

/// What an account is called, by its `uid`
fn account_label(s: &Ui, uid: u32) -> String {
    format_message!(
        &s.intl,
        id: "status.account",
        default_message: "UID {uid}",
        description: "An account, in a choice of accounts or under a headline. A UID is an account's number in the game",
        values: { uid: u64::from(uid) },
    )
}

/// Picks the account to export when more than one logged in
fn account_picker(s: &Ui, t: &Theme) -> Option<El> {
    if s.accounts.len() < 2 {
        return None;
    }
    let account = format_message!(
        &s.intl,
        id: "status.account-picker",
        default_message: "Account",
        description: "Label of the choice of which account's data is shown and exported, when more than one logged in",
    );
    let labels: Vec<String> = s.accounts.iter().map(|a| account_label(s, a.uid)).collect();
    let selected = s.accounts.iter().position(|a| Some(a.uid) == s.selected);
    let uids: Vec<u32> = s.accounts.iter().map(|a| a.uid).collect();
    Some(
        row().w_full().gap(10.0).center_y().child(kicker(&account, t.muted)).child(
            SegmentedControl::new(&labels, selected)
                .label(&account)
                .fit()
                .on_pick(move |s: &mut Ui, i, _| s.select(uids[i]))
                .build(&t.kit)
                .key("accounts"),
        ),
    )
}
