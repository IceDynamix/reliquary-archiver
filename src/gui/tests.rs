//! Drives the real view headlessly: presses go through Rune's hit testing and handlers, as a
//! click in the window would.

use rune::{Env, FileDialogKind, Runtime};

use super::scenes::SCENES;
use super::settings::{Accent, Anchor, Settings};
use super::state::{Panel, Ui};
use super::view::view;

fn runtime(scene: &str) -> Runtime<Ui> {
    let mut ui = Ui::new(Settings::default());
    let (_, apply) = SCENES.iter().find(|(name, _)| *name == scene).expect("no such scene");
    apply(&mut ui);
    let mut rt = Runtime::new(ui, view, (540.0, 800.0), Env {
        system_dark: true,
        scale: 1.0,
    });
    rt.frame(0.0);
    rt
}

fn click(rt: &mut Runtime<Ui>, key: &str) {
    // Settings scroll, bring what's pressed into view first as a person would
    let target = key.to_string();
    rt.update(move |_, tx| tx.scroll_into_view(&target));
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("nothing keyed {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn saving_an_export_asks_where_to_save_a_json_file() {
    let mut rt = runtime("ready");
    click(&mut rt, "save-export");
    let (kind, options) = rt.file_dialog().expect("no file dialog");
    assert_eq!(kind, FileDialogKind::Save);
    assert!(
        options
            .file_name
            .as_deref()
            .is_some_and(|name| name.starts_with("archive_output-") && name.ends_with(".json"))
    );
}

#[test]
fn nothing_can_be_saved_before_the_account_is_ready() {
    let mut rt = runtime("reading");
    click(&mut rt, "save-export");
    assert!(rt.file_dialog().is_none());
}

#[test]
fn a_capture_file_is_picked_with_an_open_dialog() {
    let mut rt = runtime("waiting");
    click(&mut rt, "open-capture-file");
    let (kind, options) = rt.file_dialog().expect("no file dialog");
    assert_eq!(kind, FileDialogKind::Open);
    assert!(
        options
            .filters
            .iter()
            .any(|(_, extensions)| extensions.iter().any(|e| e == "pcap" || e == "etl"))
    );
}

#[test]
fn settings_open_from_the_header_and_switches_change_them() {
    let mut rt = runtime("waiting");
    rt.update(|s, _| s.has_tray = true);
    click(&mut rt, "open-settings");
    assert_eq!(rt.state.panel, Some(Panel::Settings));

    click(&mut rt, "close-to-tray/switch");
    assert!(rt.state.settings.close_to_tray);
    click(&mut rt, "start-minimized/switch");
    assert!(rt.state.settings.start_minimized);
    if cfg!(feature = "pktmon") {
        click(&mut rt, "start-as-admin/switch");
        assert!(rt.state.settings.start_as_admin);
    }
}

#[test]
fn a_new_port_waits_for_the_server_before_it_is_saved() {
    let mut rt = runtime("settings");
    rt.update(|s, _| s.port.edit.replace_text("4000"));
    rt.frame(0.0);
    click(&mut rt, "apply-port");
    assert_eq!(rt.state.port.pending, Some(4000));
    assert_eq!(rt.state.settings.ws_port, 23313);
}

#[test]
fn the_position_picker_moves_the_cards() {
    let mut rt = runtime("settings");
    click(&mut rt, "anchor-2-2");
    assert_eq!(rt.state.settings.card_anchor, Anchor::BottomRight);
    click(&mut rt, "anchor-0-1");
    assert_eq!(rt.state.settings.card_anchor, Anchor::Left);
}

#[test]
fn a_gem_swatch_changes_the_accent() {
    let mut rt = runtime("settings");
    click(&mut rt, "accent-ruby");
    assert_eq!(rt.state.settings.accent, Accent::Ruby);
}

#[test]
fn every_scene_renders() {
    for (name, _) in SCENES {
        let rt = runtime(name);
        assert!(rt.find("page").is_some(), "{name} has no page");
    }
}

#[test]
fn the_warps_pill_opens_switches_that_change_the_count() {
    let mut rt = runtime("warp-screen");
    click(&mut rt, "warp-budget");
    assert!(rt.state.warps.funds_open);

    // All on by default
    let counted = rt.state.settings.warp_funds;
    assert!(counted.passes && counted.stellar_jade && counted.oneiric_shards && counted.undying_starlight);
    click(&mut rt, "funds-passes/switch");
    let counted = rt.state.settings.warp_funds;
    assert!(!counted.passes && counted.stellar_jade && counted.oneiric_shards && counted.undying_starlight);
    assert!(rt.state.warps.funds_open);

    // (6,420 jade + 980 shards) / 160 = 46, 592 starlight / 20 = 29
    rt.frame(1.0 / 60.0);
    assert!(rt.accessibility_json().to_string().contains("75 warps"));

    // Pressing the pill again hits the scrim, which closes it
    click(&mut rt, "warp-funds-trigger");
    assert!(!rt.state.warps.funds_open);
}

#[test]
fn the_import_uid_shows_every_account_when_clicked_into_and_takes_the_one_picked() {
    let mut rt = runtime("warps-import-uid");
    rt.update(|s, _| s.warps.import_list = None);
    click(&mut rt, "import-uid");
    assert_eq!(rt.state.warps.import_list, Some(None));

    // Every account is offered, whatever the field holds, and the one picked goes in
    click(&mut rt, "import-uid-list-option-802345678");
    assert_eq!(rt.state.import_target(), Some(802345678));
    assert_eq!(rt.state.warps.import_list, None);

    // The chevron opens and closes it again, with the field still focused
    click(&mut rt, "import-uid-accounts");
    assert!(rt.state.warps.import_list.is_some());
    click(&mut rt, "import-uid-accounts");
    assert_eq!(rt.state.warps.import_list, None);
    assert!(rt.state.warps.import_uid.focused);

    // Open, the field is still under the pointer: it can be typed and selected in, and a click
    // elsewhere closes the list as it leaves the field
    click(&mut rt, "import-uid-accounts");
    let (x, y) = rt.find("import-uid").unwrap();
    rt.pointer_move(x - 40.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), rune::Cursor::Text);
    click(&mut rt, "history-import-export");
    assert_eq!(rt.state.warps.import_list, None);
}

/// [`runtime`] in a window without a native title bar, as on Windows
fn runtime_with_titlebar(scene: &str) -> Runtime<Ui> {
    let mut rt = runtime(scene);
    rt.set_chrome_insets(rune::ChromeInsets::new(0.0, 138.0, super::TITLEBAR));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
fn the_window_is_dragged_by_the_strip_on_every_screen_and_over_dialogs() {
    for scene in ["ready", "settings", "logs", "warp-screen", "warp-correct"] {
        let mut rt = runtime_with_titlebar(scene);
        let panel = rt.state.panel;
        rt.pointer_down(200.0, super::TITLEBAR / 2.0);
        // On Linux the drag only starts once the pointer has moved a little
        let action = rt.take_titlebar_action().or_else(|| {
            rt.pointer_move(220.0, super::TITLEBAR / 2.0);
            rt.take_titlebar_action()
        });
        assert_eq!(action, Some(rune::TitlebarAction::Drag), "in {scene}");
        rt.pointer_up(200.0, super::TITLEBAR / 2.0);
        assert_eq!(rt.state.panel, panel, "dragging closed the dialog in {scene}");
    }
}

#[test]
fn the_content_moves_down_for_the_strip_only_where_there_is_one() {
    for (scene, key) in [("ready", "open-settings"), ("warp-screen", "close-warps")] {
        let y = |rt: &Runtime<Ui>| rt.find(key).expect("no such button").1;
        let (native, own) = (y(&runtime(scene)), y(&runtime_with_titlebar(scene)));
        assert!(
            (own - native - super::TITLEBAR).abs() < 0.5,
            "{key} at {own}, {native} without the strip"
        );
    }
}

// Only debug builds have the pseudo-locale
#[cfg(debug_assertions)]
#[test]
fn selecting_a_language_translates_the_window() {
    let mut rt = runtime("settings");
    click(&mut rt, "language-trigger");
    click(&mut rt, "language-option-en-XA");
    assert_eq!(rt.state.settings.language.as_deref(), Some("en-XA"));
    assert_eq!(rt.state.intl.locale().to_string(), "en-XA");
    assert_ne!(rune::labels::label(rune::Label::Paste), "Paste");

    click(&mut rt, "language-trigger");
    click(&mut rt, "language-option-system");
    assert_eq!(rt.state.settings.language, None);
}

#[test]
fn a_selected_language_that_was_removed_follows_the_system() {
    let selected = |tag: &str| Settings {
        language: Some(tag.into()),
        ..Settings::default()
    };
    assert_eq!(selected("en").language(), Some("en"));
    assert_eq!(selected("tlh").language(), None);
}

#[test]
fn the_tray_only_acts_on_what_the_user_asks_of_it() {
    use rune::TrayEvent;

    use super::TrayAsk;

    let menu = |id: &str| TrayAsk::of(TrayEvent::Menu(id.into()));
    assert_eq!(
        TrayAsk::of(TrayEvent::Activate { token: None }),
        Some(TrayAsk::Toggle { token: None })
    );
    // Every item the menu offers does something, whether the window's on screen or not
    let intl = crate::i18n::english();
    for item in [super::tray_menu(intl, true), super::tray_menu(intl, false)].concat() {
        if let rune::TrayItem::Action { id, .. } = item {
            assert!(menu(&id).is_some(), "{id} does nothing");
        }
    }
    // Showing the window as its menu opens would close the menu
    assert_eq!(TrayAsk::of(TrayEvent::MenuOpened), None);
    assert_eq!(TrayAsk::of(TrayEvent::ThemeChanged(true)), None);
    assert_eq!(TrayAsk::of(TrayEvent::HostChanged(true)), None);
}

#[test]
fn the_warps_card_opens_the_warp_screen_from_its_face_and_its_stub() {
    for key in ["counter-11", "open-warps"] {
        let mut rt = runtime("warps");
        assert!(rt.state.screen != super::state::Screen::Warps);
        click(&mut rt, key);
        assert!(rt.state.screen == super::state::Screen::Warps, "{key} doesn't open it");
    }
}
