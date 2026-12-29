//! The settings sheet. Every change applies and saves at once, except the port, which is only
//! saved once the server could open it.

use rune::{Color, Cx, Drag, El, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::{ColorPickerLabel, ControlSize, SegmentedControl, Select, SelectOption, Switch, TextInput};

use super::parts::{Pill, Sheet, TileLook, kicker, pill, sheet, submit_on_enter, tile};
use crate::gui::background::Grab;
use crate::gui::background::preview::Stage;
use crate::gui::icons;
use crate::gui::settings::{Accent, Anchor, BackgroundFill, ImageFit, Settings, ThemeMode};
use crate::gui::state::{NewVersion, Panel, Ui, Update};
use crate::gui::theme::{self, Theme};
use crate::i18n::{self, Intl, format_message};

pub fn dialog(s: &Ui, cx: &Cx<Ui>, t: &Theme, layer: &mut Vec<El>) {
    if s.panel != Some(Panel::Settings) {
        return;
    }
    let page = super::window_size(cx);
    // As tall as the window leaves room for under the sheet's title
    let tall = (page[1] - super::titlebar_height(cx) - 170.0).clamp(320.0, 900.0);
    let scrolling = |body: El| {
        body.min_h(0.0)
            .max_h(tall)
            .pt(16.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .scroll_edge_fade(12.0)
    };
    // What opens over the sheet
    let mut over = Vec::new();
    let mut rest = vec![appearance(s, t, &mut over), live_sync(s, t), window(s, t)];
    if s.updates_supported {
        rest.push(updates(s, t));
    }

    // A wide window has the background on the right, with room for its preview, and the rest on
    // the left; a narrow one has them all in one column, the background after the appearance
    let (width, body) = if page[0] >= WIDE {
        let width = (page[0] - 36.0).min(1040.0);
        let room = width - LEFT - 1.0 - 44.0;
        let left = scrolling(col().key("settings-general").w(LEFT).children(rest));
        let right = scrolling(
            col()
                .key("settings-background")
                .grow(1.0)
                .min_w(0.0)
                .child(background(s, cx, room, t)),
        );
        let divider = el().w(1.0).fill(t.line);
        (
            width,
            row()
                .key("settings-body")
                .w_full()
                .items_stretch()
                .child(left)
                .child(divider)
                .child(right),
        )
    } else {
        let mut rest = rest.into_iter();
        let body = col()
            .key("settings-body")
            .w_full()
            .children(rest.next())
            .child(background(s, cx, NARROW - 44.0, t))
            .children(rest);
        (NARROW, scrolling(body))
    };
    let spec = Sheet {
        key: "settings",
        title: format_message!(
            &s.intl,
            id: "settings.title",
            default_message: "Settings",
            description: "Title of the app's settings",
        ),
        width,
        close: |s| {
            s.panel = None;
            s.language_open = false;
            s.background.trial = None;
        },
    };
    sheet(spec, body, &s.intl, cx, t, layer);
    layer.append(&mut over);
}

/// The narrowest window the sheet has the background beside the other settings in
const WIDE: f32 = 900.0;
/// The sheet's width in a narrower window
const NARROW: f32 = 420.0;
/// The width of the other settings beside the background
const LEFT: f32 = 400.0;

fn section(key: &'static str, title: &str, t: &Theme) -> El {
    col().key(key).w_full().px(22.0).pb(22.0).gap(12.0).child(kicker(title, t.accent))
}

/// A setting: its name, and under it what it means if there's more to say, on the left; its
/// control on the right
fn setting_row(label: &str, detail: Option<String>, control: El, t: &Theme) -> El {
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(label).font(theme::BODY).color(t.text).wrap())
                .children(detail.map(|detail| note(detail, t))),
        )
        .child(control)
}

/// A setting that's on or off: a [`setting_row`] with a switch
fn toggle(key: &'static str, label: &str, description: Option<String>, on: bool, toggle: fn(&mut Ui), t: &Theme) -> El {
    let switch = Switch::new(on)
        .label(label)
        .hide_label()
        .control_size(ControlSize::Small)
        .on_toggle(toggle)
        .build(&t.kit)
        .key("switch");
    setting_row(label, description, switch, t).key(key)
}

/// A line of small print under a setting
fn note(content: impl rune::IntoTextStr, t: &Theme) -> El {
    text(content).font(theme::SMALL).color(t.faint).wrap()
}

/// A [`note`] that something went wrong
fn error_note(content: impl rune::IntoTextStr, t: &Theme) -> El {
    text(content).font(theme::SMALL).color(t.bad).wrap()
}

fn live_sync(s: &Ui, t: &Theme) -> El {
    let k = &t.kit;
    let intl = &s.intl;
    let port_label = format_message!(
        intl,
        id: "settings.port",
        default_message: "Port",
        description: "Label of the field for the network port of live sync, a number",
    );
    let field = TextInput::new(&s.port.edit)
        .label(&port_label)
        .placeholder("23313")
        .width(Some(120.0))
        .invalid(s.port.error.is_some())
        .on_edit(|s: &mut Ui| &mut s.port.edit)
        .on_key(submit_on_enter(Ui::apply_port))
        .build(k)
        .key("port");
    let can_apply = s.port_edited() && s.port.pending.is_none();
    let apply_label = format_message!(
        intl,
        id: "settings.port.apply",
        default_message: "Apply",
        description: "Button beside the field for the network port, that switches to the port typed in",
    );
    let apply = pill("apply-port", &apply_label, Pill::Secondary)
        .enabled(can_apply)
        .build(t, |s, _| s.apply_port());

    let note = match (&s.port.error, s.port.pending) {
        (Some(error), _) => error_note(error.message(intl), t),
        (None, Some(port)) => note(
            format_message!(
                intl,
                id: "settings.port.switching",
                default_message: "Switching to port {port}…",
                description: "Under the field for the network port of live sync, after the user applied another port. The port is a number",
                values: { port: u64::from(port) },
            ),
            t,
        ),
        (None, None) => note(
            format_message!(
                intl,
                id: "settings.port.hint",
                default_message: "Port 0 picks a free port.",
                description: "Under the field for the network port of live sync. With 0 the system picks any port that isn't in use. \"Free\" is unused, not free of charge",
            ),
            t,
        ),
    };

    let title = format_message!(
        intl,
        id: "settings.live-sync",
        default_message: "Live sync",
        description: "Title of the settings for live sync, the feature that keeps the optimizer website up to date while the app runs",
    );
    section("live-sync-settings", &title, t)
        .child(setting_row(
            &port_label,
            None,
            row().gap(8.0).center_y().child(field).child(apply),
            t,
        ))
        .child(note)
}

fn window(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let title = format_message!(
        intl,
        id: "settings.window",
        default_message: "Window",
        description: "Title of the settings for the app's window: closing to the tray, starting minimized",
    );
    let mut section = section("window-settings", &title, t);

    if s.has_tray {
        section = section.child(toggle(
            "close-to-tray",
            &format_message!(
                intl,
                id: "settings.close-to-tray",
                default_message: "Close to tray",
                description: "Switch: closing the window hides the app in the system tray instead of quitting it",
            ),
            Some(format_message!(
                intl,
                id: "settings.close-to-tray.detail",
                default_message: "Live sync keeps running",
                description: "Under the switch \"Close to tray\". Live sync is the feature that keeps the optimizer website up to date, and works on while the window is closed",
            )),
            s.settings.close_to_tray,
            |s| s.settings_mut(|s| s.close_to_tray = !s.close_to_tray),
            t,
        ));
    }

    section = section.child(toggle(
        "start-minimized",
        &format_message!(
            intl,
            id: "settings.start-minimized",
            default_message: "Start minimized",
            description: "Switch: the app starts with its window minimized or in the tray",
        ),
        None,
        s.settings.start_minimized,
        |s| s.settings_mut(|s| s.start_minimized = !s.start_minimized),
        t,
    ));

    if cfg!(windows) {
        section = section.child(toggle(
            "run-on-start",
            &format_message!(
                intl,
                id: "settings.run-on-start",
                default_message: "Start with Windows",
                description: "Switch: the app starts when the user signs in to Windows",
            ),
            None,
            s.settings.run_on_start,
            |s| s.set_run_on_start(!s.settings.run_on_start),
            t,
        ));
        if let Some(error) = &s.run_on_start_error {
            let words = format_message!(
                intl,
                id: "settings.run-on-start.failed",
                default_message: "Couldn't update: {error}",
                description: "Under the switch \"Start with Windows\", when it couldn't be turned on or off. The error is one of the settings.run-on-start.error messages, such as \"Couldn't add the app to the startup programs: …\"",
                values: { error: error.message(intl) },
            );
            section = section.child(error_note(words, t));
        }
    }

    if cfg!(feature = "pktmon") {
        section = section.child(toggle(
            "start-as-admin",
            &format_message!(
                intl,
                id: "settings.start-as-admin",
                default_message: "Start as administrator",
                description: "Switch: the app always starts with administrator rights",
            ),
            Some(format_message!(
                intl,
                id: "settings.start-as-admin.detail",
                default_message: "Allows capture without Npcap by using Pktmon",
                description: "Under the switch \"Start as administrator\". Capture is reading the game's network traffic. Npcap and Pktmon are two programs that can do that, and Pktmon is part of Windows",
            )),
            s.settings.start_as_admin,
            |s| s.settings_mut(|s| s.start_as_admin = !s.start_as_admin),
            t,
        ));
    }
    section
}

/// The fit modes in the order the settings offer them
const FITS: [ImageFit; 5] = [
    ImageFit::Cover,
    ImageFit::Contain,
    ImageFit::Fill,
    ImageFit::ScaleDown,
    ImageFit::None,
];

/// The theme modes in the order the settings offer them
const MODES: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Dark, ThemeMode::Light];

fn appearance(s: &Ui, t: &Theme, over: &mut Vec<El>) -> El {
    let intl = &s.intl;
    let labels = MODES.map(|mode| mode.label(intl));
    let mode = MODES.iter().position(|mode| *mode == s.settings.theme);
    let title = format_message!(
        intl,
        id: "settings.appearance",
        default_message: "Appearance",
        description: "Title of the settings for how the window looks: theme, accent color and where its panels sit",
    );
    let theme_label = format_message!(
        intl,
        id: "settings.theme",
        default_message: "Theme",
        description: "Label of the choice between the system's theme, a dark one and a light one",
    );
    let accent_label = format_message!(
        intl,
        id: "settings.accent",
        default_message: "Accent",
        description: "Label of the choice of the window's accent color, such as Gold or Ruby",
    );
    let anchor_label = format_message!(
        intl,
        id: "settings.card-position",
        default_message: "Card position",
        description: "Label of the choice of where in the window its panels sit, such as Top left. A card is a panel",
    );
    section("appearance-settings", &title, t)
        .children(language_picker(s, t, over))
        .child(setting_row(
            &theme_label,
            None,
            SegmentedControl::new(&labels, mode)
                .label(&theme_label)
                .fit()
                .on_pick(|s: &mut Ui, i, _| s.settings_mut(|s| s.theme = MODES[i]))
                .build(&t.kit)
                .key("theme-mode"),
            t,
        ))
        .child(setting_row(
            &accent_label,
            Some(s.settings.accent.label(intl)),
            accent_picker(s.settings.accent, &accent_label, intl, t),
            t,
        ))
        .child(setting_row(
            &anchor_label,
            Some(s.settings.card_anchor.label(intl)),
            anchor_picker(s.settings.card_anchor, &anchor_label, intl, t),
            t,
        ))
}

/// The language dropdown, hidden while English is the only language
fn language_picker(s: &Ui, t: &Theme, over: &mut Vec<El>) -> Option<El> {
    /// The dropdown value for following the system language
    const SYSTEM: &str = "system";
    if i18n::languages().count() < 2 {
        return None;
    }
    let label = format_message!(
        &s.intl,
        id: "settings.language",
        default_message: "Language",
        description: "Label of the choice of the app's language",
    );
    let system = format_message!(
        &s.intl,
        id: "settings.language.system",
        default_message: "System",
        description: "In the choice of the app's language, before the names of languages: the language the system is in",
    );
    let options =
        std::iter::once(SelectOption::new(SYSTEM, system)).chain(i18n::languages().map(|(tag, name)| SelectOption::new(tag, name)));
    let picker = Select::options("language", options)
        .label(&label)
        .current(Some(s.settings.language().unwrap_or(SYSTEM)))
        .open(s.language_open)
        .on_toggle(|s: &mut Ui| s.language_open = !s.language_open)
        .on_close(|s: &mut Ui| s.language_open = false)
        .on_choose(|s: &mut Ui, chosen: &str, _: &mut Tx| {
            s.language_open = false;
            let language = (chosen != SYSTEM).then(|| chosen.to_string());
            s.settings_mut(|settings| settings.language = language);
            s.follow_language();
        })
        .build(&t.kit, over);
    Some(setting_row(&label, None, picker, t))
}

/// A face down tile from each accent's set, its back in that set's color. The chosen one stands
/// a little taller, with a mark under it
fn accent_picker(current: Accent, label: &str, intl: &Intl, t: &Theme) -> El {
    let swatch = |accent: Accent| {
        let selected = accent == current;
        let (back, edge) = theme::tile_back(accent, t.dark);
        let look = TileLook::face_down(back, edge, t);
        let name = accent.label(intl);
        col()
            .key(format!("accent-{accent:?}").to_lowercase())
            .w(26.0)
            .h(40.0)
            .gap(4.0)
            .items_center()
            .justify_end()
            .role("radio")
            .label(&name)
            .help(&name)
            .checked(selected)
            .focusable(true)
            .radius(4.0)
            .hover(t.text.alpha(0.08))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.settings_mut(|s| s.accent = accent))
            .child(if selected {
                tile(18.0, 23.0, look, None)
            } else {
                tile(16.0, 20.0, look, None)
            })
            .child(
                el().size(12.0, 2.0)
                    .radius(1.0)
                    .fill(if selected { t.text } else { Color::TRANSPARENT }),
            )
    };
    row()
        .key("accent-picker")
        .role("radiogroup")
        .label(label)
        .focus_group()
        .focus_follows()
        .gap(2.0)
        .items_end()
        .children(Accent::ALL.into_iter().map(swatch))
}

/// A small window with nine spots to put the cards in. The chosen spot shows the cards as a
/// tile, the others are dots to click
fn anchor_picker(current: Anchor, label: &str, intl: &Intl, t: &Theme) -> El {
    const CELL: (f32, f32) = (30.0, 22.0);
    let spot = |anchor: Anchor| {
        let selected = anchor == current;
        // The cards, as the tile they are
        let mark = if selected {
            tile(12.0, 15.0, TileLook::face_up(t), None).shadow(0.0, 8.0, t.accent.alpha(0.5))
        } else {
            el().size(5.0, 5.0).radius(2.5).fill(t.faint)
        };
        let (column, row) = anchor.cell();
        el().key(format!("anchor-{column}-{row}"))
            .size(CELL.0, CELL.1)
            .center()
            .radius(4.0)
            .role("radio")
            .label(anchor.label(intl))
            .checked(selected)
            .focusable(true)
            .hover(t.accent.alpha(0.12))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.settings_mut(|s| s.card_anchor = anchor))
            .child(mark)
    };
    let rows = Anchor::ALL
        .chunks(3)
        .map(|anchors| row().gap(2.0).children(anchors.iter().copied().map(spot)));

    col()
        .key("card-anchor")
        .role("radiogroup")
        .label(label)
        .focus_group()
        .focus_follows()
        // The cards jump to the picked spot rather than fading across
        .instant_changes()
        .padding(4.0)
        .gap(2.0)
        .radius(4.0)
        .fill(t.well)
        .border(1.0, t.accent_line)
        .children(rows)
}

/// Why the background image isn't shown, if it couldn't be loaded
fn image_error_text(intl: &Intl, s: &Ui) -> Option<String> {
    let error = s.background.error.clone().or_else(|| {
        s.background
            .loaded
            .as_ref()
            .and_then(|(_, image)| image.error())
            .map(|e| e.to_string())
    })?;
    Some(format_message!(
        intl,
        id: "settings.background.failed",
        default_message: "Couldn't load that image: {error}",
        description: "Under the choice of a background image. The error is English text from the system or the image library",
        values: { error: error.as_str() },
    ))
}

/// What the button that resets the zoom does, when the zoom isn't the default
fn zoom_reset_text(intl: &Intl, zoom: f32, default: f32) -> Option<String> {
    (zoom != default).then(|| {
        format_message!(
            intl,
            id: "settings.zoom.reset",
            default_message: "Reset zoom to {default}",
            description: "Tooltip of the button that sets the background image's zoom back. The default is a percentage, like 100%",
            values: { default: percent(default, intl) },
        )
    })
}

/// What the button that resets the opacity does, when the opacity isn't the default
fn opacity_reset_text(intl: &Intl, opacity: f32, default: f32) -> Option<String> {
    (opacity != default).then(|| {
        format_message!(
            intl,
            id: "settings.opacity.reset",
            default_message: "Reset opacity to {default}",
            description: "Tooltip of the button that sets the background image's opacity back. The default is a percentage, like 100%",
            values: { default: percent(default, intl) },
        )
    })
}

fn background(s: &Ui, cx: &Cx<Ui>, room: f32, t: &Theme) -> El {
    let intl = &s.intl;
    let path = &s.settings.background_image;
    let chosen = !path.is_empty();
    let title = format_message!(
        intl,
        id: "settings.background",
        default_message: "Background",
        description: "Title of the settings for the image behind the window's content",
    );
    let mut section = section("background-settings", &title, t).child(image_row(s, t));
    if !chosen {
        return section.child(note(
            format_message!(
                intl,
                id: "settings.background.hint",
                default_message: "Shown faded behind the window.",
                description: "Under the button that chooses a background image, before there is one. It's the image that's shown",
            ),
            t,
        ));
    }
    if s.background.loading.is_some() {
        section = section.child(note(
            format_message!(
                intl,
                id: "settings.background.loading",
                default_message: "Loading…",
                description: "In the settings, while the chosen background image loads",
            ),
            t,
        ));
    }
    if let Some(words) = image_error_text(intl, s) {
        section = section.child(error_note(words, t));
    }

    let labels = FITS.map(|fit| fit.label(intl));
    let fit = FITS.iter().position(|fit| *fit == s.settings.image_fit);
    let opacity = s.settings.background_opacity;
    let zoom = s.settings.background_zoom;
    let defaults = Settings::default();
    let zoom = slider_row(
        "zoom",
        &format_message!(
            intl,
            id: "settings.zoom",
            default_message: "Zoom",
            description: "How large the background image is drawn. There's little room, keep it short",
        ),
        &format_message!(
            intl,
            id: "settings.zoom.slider",
            default_message: "Background zoom",
            description: "Name of the slider for how large the background image is drawn, read out by screen readers",
        ),
        zoom_along(zoom),
        percent(zoom, intl),
        zoom_reset_text(intl, zoom, defaults.background_zoom),
        |s, along| s.set_background_zoom(zoom_at(along)),
        // A step is a tenth of the image's fit
        |s, delta| s.set_background_zoom(s.settings.background_zoom + delta * 0.1),
        |s| s.set_background_zoom(Settings::default().background_zoom),
        t,
    );
    let opacity = slider_row(
        "opacity",
        &format_message!(
            intl,
            id: "settings.opacity",
            default_message: "Opacity",
            description: "How strongly the background image shows. There's little room, keep it short",
        ),
        &format_message!(
            intl,
            id: "settings.opacity.slider",
            default_message: "Background opacity",
            description: "Name of the slider for how strongly the background image shows, read out by screen readers",
        ),
        opacity,
        percent(opacity, intl),
        opacity_reset_text(intl, opacity, defaults.background_opacity),
        |s, along| s.set_background_opacity(along),
        |s, delta| s.set_background_opacity(s.settings.background_opacity + delta * 0.05),
        |s| s.set_background_opacity(Settings::default().background_opacity),
        t,
    );
    // Side by side when there's room for both
    let sliders = if room >= 520.0 {
        row()
            .w_full()
            .gap(28.0)
            .child(zoom.grow(1.0).min_w(0.0))
            .child(opacity.grow(1.0).min_w(0.0))
    } else {
        col().w_full().gap(12.0).child(zoom).child(opacity)
    };
    section
        .children(placement(s, cx, room, t))
        .child(setting_row(
            &format_message!(
                intl,
                id: "settings.fit",
                default_message: "Fit",
                description: "Label of the choice of how the background image is sized to the window: Cover, Fit, Stretch, Shrink or Original",
            ),
            None,
            SegmentedControl::new(&labels, fit)
                .label(format_message!(
                    intl,
                    id: "settings.fit.picker",
                    default_message: "Background fit",
                    description: "Name of the choice of how the background image is sized to the window, read out by screen readers. \"Fit\" is a noun",
                ))
                .fit()
                .on_pick(|s: &mut Ui, i, _| s.set_image_fit(FITS[i]))
                .build(&t.kit)
                .key("background-fit"),
            t,
        ))
        .child(sliders)
        .child(toggle(
            "background-vignette",
            &format_message!(
                intl,
                id: "settings.vignette",
                default_message: "Fade top and bottom",
                description: "Switch: the background image fades out along the window's top and bottom edges. \"Fade\" is a verb",
            ),
            Some(format_message!(
                intl,
                id: "settings.vignette.detail",
                default_message: "Darkens the image behind the header and footer so they stay readable.",
                description: "Under the switch \"Fade top and bottom\". \"They\" are the header and footer, the bars at the window's top and bottom",
            )),
            s.settings.background_vignette,
            |s| s.settings_mut(|settings| settings.background_vignette = !settings.background_vignette),
            t,
        ))
        .children(fill_picker(s, room, t))
}

/// A setting's name, its [`slider`] (`label` to screen readers), its value, and a button back to
/// the default when it's been changed, which `reset_label` describes
#[allow(clippy::too_many_arguments)]
fn slider_row(
    key: &str,
    name: &str,
    label: &str,
    along: f32,
    value: String,
    reset_label: Option<String>,
    set: impl Fn(&mut Ui, f32) + 'static,
    step: impl Fn(&mut Ui, f32) + 'static,
    reset: impl Fn(&mut Ui) + 'static,
    t: &Theme,
) -> El {
    // The button's room is kept when it's hidden, so the slider doesn't jump
    const RESET: f32 = 24.0;
    let reset = match reset_label {
        Some(label) => el()
            .key(format!("{key}-reset"))
            .role("button")
            .label(&label)
            .help(&label)
            .focusable(true)
            .size(RESET, RESET)
            .radius(RESET / 2.0)
            .center()
            .hover(t.text.alpha(0.08))
            .cursor(rune::Cursor::Pointer)
            .on_press(reset)
            .child(icon(&icons::RESET, 14.0).color(t.muted)),
        None => el().size(RESET, RESET),
    };
    row()
        .gap(12.0)
        .center_y()
        .child(text(name).font(theme::BODY).color(t.text).w(64.0))
        .child(slider(key, label, along, set, step, t).grow(1.0))
        .child(
            row()
                .gap(2.0)
                .center_y()
                .child(text(value).key(format!("{key}-value")).font(theme::LABEL).color(t.muted).w(44.0))
                .child(reset),
        )
}

fn percent(share: f32, intl: &Intl) -> String {
    format_message!(
        intl,
        id: "settings.percent",
        default_message: "{percent, number}%",
        description: "The background image's zoom or opacity, such as 80%",
        values: { percent: (share * 100.0).round() as i64 },
    )
}

/// How far along the zoom slider `zoom` is. It's even in doublings, so 50% to 100% takes as
/// much of it as 100% to 200%
fn zoom_along(zoom: f32) -> f32 {
    let [least, most] = crate::gui::background::ZOOM.map(f32::log2);
    ((zoom.max(f32::MIN_POSITIVE).log2() - least) / (most - least)).clamp(0.0, 1.0)
}

/// The zoom at `along` of the way along its slider
fn zoom_at(along: f32) -> f32 {
    let [least, most] = crate::gui::background::ZOOM.map(f32::log2);
    (least + along * (most - least)).exp2()
}

/// The image chosen, as a thumbnail with its name and size, and the buttons to change it
fn image_row(s: &Ui, t: &Theme) -> El {
    const THUMB: [f32; 2] = [56.0, 38.0];
    let intl = &s.intl;
    let path = &s.settings.background_image;
    let chosen = !path.is_empty();
    let name = std::path::Path::new(path).file_name().map_or_else(
        || {
            format_message!(
                intl,
                id: "settings.background.none",
                default_message: "No image",
                description: "In the settings, where the background image's file name is once there is one",
            )
        },
        |name| name.to_string_lossy().into_owned(),
    );
    let image = s.background.image();
    let mut thumb = el()
        .key("background-thumb")
        .size(THUMB[0], THUMB[1])
        .radius(5.0)
        .clip_rounded(5.0)
        .fill(t.well)
        .border(1.0, t.line);
    if let Some(image) = image {
        thumb = thumb.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill),
        );
    }
    let size = image.and_then(|image| image.size()).map(|[w, h]| format!("{w} × {h}"));
    let mut row_ = row().w_full().gap(12.0).center_y().child(thumb).child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(name)
                    .key("background-name")
                    .font(theme::BODY)
                    .color(if chosen { t.text } else { t.faint })
                    .truncate(),
            )
            .children(size.map(|size| text(size).font(theme::SMALL).color(t.faint))),
    );
    if chosen {
        let remove = format_message!(
            intl,
            id: "settings.background.remove",
            default_message: "Remove",
            description: "Button that removes the background image",
        );
        row_ = row_.child(pill("remove-background", &remove, Pill::Quiet).build(t, |s, _| s.remove_background()));
    }
    let choose = if chosen {
        format_message!(
            intl,
            id: "settings.background.change",
            default_message: "Change…",
            description: "Button that picks another background image",
        )
    } else {
        format_message!(
            intl,
            id: "settings.background.choose",
            default_message: "Choose image…",
            description: "Button that opens a dialog to pick the background image",
        )
    };
    row_.child(pill("choose-background", &choose, Pill::Secondary).build(t, |s: &mut Ui, tx: &mut Tx| s.choose_background(tx)))
}

/// Where the image sits, as a preview to place it on. Dragging the image moves it; dragging the
/// pin picks the point that holds still when the window resizes, the image staying put; dragging
/// the frame's corner tries the window at another size; and Ctrl + scroll or a pinch zooms
fn placement(s: &Ui, cx: &Cx<Ui>, room: f32, t: &Theme) -> Option<El> {
    let intl = &s.intl;
    let image = s.background.image()?;
    let scale = cx.env().scale;
    let own = image.size().map(|[w, h]| [w as f32 / scale, h as f32 / scale])?;
    let stage = Stage::new(room, super::window_size(cx), own);
    let k = stage.k;
    let window = stage.window(s);
    let [ox, oy] = stage.origin(window);
    let frame = window.map(|v| v * k);

    let mut wallpaper = super::wallpaper_for(s, image, window, scale);
    let scaled = |r: [f32; 4]| r.map(|v| v * k);
    let rect = scaled(wallpaper.rect);
    wallpaper.rect = rect;
    wallpaper.cover = scaled(wallpaper.cover);
    wallpaper.window = frame;
    wallpaper.scale = k;
    wallpaper.reach = k;

    // The whole image, dim, then the window over it as it shows
    let beyond = fixed()
        .pin(Some(ox + rect[0]), Some(oy + rect[1]), None, None)
        .size(rect[2], rect[3])
        .opacity(0.3)
        .pixels(image.pixels());
    // Where the pin is: dragged out past the window's edges, where it's held; else where it's kept
    let out = match s.background.grab {
        Some(Grab::Pin { out, .. }) => out,
        _ => None,
    };
    let at = match out {
        Some(out) => out.map(|v| v * k),
        None => {
            let pinned = stage.pin(s);
            [pinned[0] * frame[0], pinned[1] * frame[1]]
        }
    };
    let shown = fixed()
        .pin(Some(ox), Some(oy), None, None)
        .size(frame[0], frame[1])
        .clip_rounded(0.0)
        .fill(t.bg)
        .child(fixed().pin(Some(0.0), Some(0.0), None, None).child(wallpaper.build()))
        // At where in the window the pin goes, once it's let go
        .children(crosshairs([at[0].clamp(0.0, frame[0]), at[1].clamp(0.0, frame[1])]));
    let outline = fixed()
        .pin(Some(ox - 1.0), Some(oy - 1.0), None, None)
        .size(frame[0] + 2.0, frame[1] + 2.0)
        .radius(2.0)
        .border(1.5, t.accent);
    // The pinned point on the image, when the image's edges keep it from reaching the pin
    let anchor = s.settings.background_anchor;
    let point = [ox + rect[0] + anchor[0] * rect[2], oy + rect[1] + anchor[1] * rect[3]];
    let held = (out.is_none() && (point[0] - ox - at[0]).hypot(point[1] - oy - at[1]) > 3.0).then(|| {
        fixed()
            .key("background-point")
            .pin(Some(point[0] - 4.0), Some(point[1] - 4.0), None, None)
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(Color::WHITE.alpha(0.8))
    });

    let surface = el()
        .key("background-stage")
        .size(stage.size[0], stage.size[1])
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(t.well)
        .border(1.0, t.line)
        .role("slider")
        .label(format_message!(
            intl,
            id: "settings.placement",
            default_message: "Where the image sits in the window",
            description: "Name of the preview in which the background image is dragged into place, read out by screen readers",
        ))
        .focusable(true)
        .child(beyond)
        .child(shown)
        .child(outline)
        .children(held)
        .child(pin_marker([ox + at[0], oy + at[1]], s.settings.background_target.is_some(), t))
        .child(trial_handle([ox + frame[0], oy + frame[1]], t));
    let surface = stage_events(surface, stage, s);

    let mut actions = row().gap(4.0).center_y();
    if s.settings.background_target.is_some() {
        let unpin = format_message!(
            intl,
            id: "settings.placement.unpin",
            default_message: "Unpin",
            description: "Button that removes the pin the user set on the background image. The pin marks the part that stays put when the window resizes",
        );
        actions = actions.child(pill("background-unpin", &unpin, Pill::Quiet).build(t, move |s, _| stage.unpin(s)));
    }
    if s.background.trial.is_some() {
        let untry = format_message!(
            intl,
            id: "settings.placement.untry",
            default_message: "Back to this window",
            description: "Button that ends a preview of the background image in a window of another size, and shows it in the window's real size again",
        );
        actions = actions.child(pill("background-untry", &untry, Pill::Quiet).build(t, |s, _| s.background.trial = None));
    }
    let hint = if s.settings.background_target.is_some() {
        format_message!(
            intl,
            id: "settings.placement.hint.pinned",
            default_message: "Drag to move. Drag the pin to change the anchor point. Resize from the corner to preview.",
            description: "Under a small preview of the window and its background image. Dragging the image moves it, dragging the preview's corner tries another window size. The anchor point is the part of the image that stays put when the window resizes, and the pin marks it",
        )
    } else {
        format_message!(
            intl,
            id: "settings.placement.hint",
            default_message: "Drag to move. Drag the pin to set an anchor point. Resize from the corner to preview.",
            description: "Under a small preview of the window and its background image. Dragging the image moves it, dragging the preview's corner tries another window size. The anchor point is the part of the image that stays put when the window resizes, and the pin marks it",
        )
    };

    let mut block = col().key("background-placement").w_full().gap(8.0).child(surface).child(
        row()
            .w_full()
            .gap(12.0)
            .items_start()
            .child(note(hint, t).grow(1.0).min_w(0.0))
            .child(actions),
    );
    // Stretched to the window and not zoomed, it's the same wherever it's placed
    if s.settings.image_fit == ImageFit::Fill && s.settings.background_zoom == 1.0 {
        block = block.child(note(
            format_message!(
                intl,
                id: "settings.placement.stretched",
                default_message: "Zoom to reposition a stretched image.",
                description: "Under a small preview of the window and its background image. A stretched image fills the window exactly, so it can't be moved until it's zoomed",
            ),
            t,
        ));
    }
    Some(block)
}

/// A piece of the placement preview. None of it springs from where it was, as Rune's elements do,
/// or it would trail behind the image the wallpaper puts at once
fn fixed() -> El {
    el().inert().motion(rune::Spring::NONE)
}

/// Faint crosshairs across the window through `at`, so the pin reads against any image
fn crosshairs(at: [f32; 2]) -> [El; 2] {
    let hair = Color::WHITE.alpha(0.35);
    [
        fixed().pin(Some(at[0]), Some(0.0), None, Some(0.0)).w(1.0).fill(hair),
        fixed().pin(Some(0.0), Some(at[1]), Some(0.0), None).h(1.0).fill(hair),
    ]
}

/// The pin at `at` on the preview: a ring, with a dot in it once it's `targeted`, with a place of
/// its own in the window
fn pin_marker(at: [f32; 2], targeted: bool, t: &Theme) -> El {
    const PIN: f32 = 16.0;
    let pin = fixed()
        .key("background-pin")
        .pin(Some(at[0] - PIN / 2.0), Some(at[1] - PIN / 2.0), None, None)
        .size(PIN, PIN)
        .radius(PIN / 2.0)
        .center()
        .border(2.0, Color::WHITE)
        .shadow(0.0, 4.0, Color::BLACK.alpha(0.6));
    pin.children(targeted.then(|| el().size(6.0, 6.0).radius(3.0).fill(t.accent)))
}

/// The handle on the window's corner, at `corner` on the preview, to try another size by
fn trial_handle(corner: [f32; 2], t: &Theme) -> El {
    const HANDLE: f32 = 10.0;
    fixed()
        .key("background-trial-handle")
        .pin(Some(corner[0] - HANDLE / 2.0), Some(corner[1] - HANDLE / 2.0), None, None)
        .size(HANDLE, HANDLE)
        .radius(2.0)
        .fill(t.accent)
        .border(1.0, Color::WHITE)
}

/// The preview's `surface` taking the pointer, pinches and arrow keys to `stage`
fn stage_events(surface: El, stage: Stage, s: &Ui) -> El {
    surface
        // What a press would take, as the pointer moves over it, or what the drag has
        .cursor(match s.background.grab.or(s.background.hover) {
            Some(Grab::Pan(_)) if s.background.grab.is_some() => rune::Cursor::Grabbing,
            Some(Grab::Pin { .. }) => rune::Cursor::Pointer,
            Some(Grab::Resize) => rune::Cursor::ResizeNwse,
            _ => rune::Cursor::Grab,
        })
        .on_pointer_move_local(move |s: &mut Ui, p: rune::PointerEvent, _: &mut Tx| {
            let hover = Some(stage.grab_at(s, [p.x, p.y]));
            if s.background.hover != hover {
                s.background.hover = hover;
            }
        })
        .on_drag(move |s: &mut Ui, drag: &mut Drag, _: &mut Tx| stage.drag(s, drag))
        .on_magnify(|s: &mut Ui, ev: rune::MagnifyEvent, _: &mut Tx| {
            let zoom = s.settings.background_zoom;
            let next = zoom * (1.0 + ev.delta);
            // A pinch comes in steps too small for a whole percent, so each moves one at least
            let next = if (next - zoom).abs() < 0.01 {
                zoom + 0.01f32.copysign(ev.delta)
            } else {
                next
            };
            s.set_background_zoom(next);
            true
        })
        .on_key(move |s: &mut Ui, ev: &rune::KeyEvent, _: &mut Tx| {
            let by = match ev.key {
                rune::Key::Left => [-1.0, 0.0],
                rune::Key::Right => [1.0, 0.0],
                rune::Key::Up => [0.0, -1.0],
                rune::Key::Down => [0.0, 1.0],
                _ => return false,
            };
            stage.nudge(s, by);
            true
        })
}

/// What fills the window around an image smaller than it: each choice as a tile showing the image
/// with that fill around it
fn fill_picker(s: &Ui, room: f32, t: &Theme) -> Option<El> {
    const PER_ROW: usize = 4;
    const GAP: f32 = 8.0;
    const TILE_H: [f32; 2] = [58.0, 80.0];
    let intl = &s.intl;
    let image = s.background.image()?;
    let [iw, ih] = image.size().map(|[w, h]| [w as f32, h as f32])?;
    // Zoomed out, even a covering fit leaves room around the image
    let covers = matches!(s.settings.image_fit, ImageFit::Cover | ImageFit::Fill) && s.settings.background_zoom >= 1.0;
    let tile_w = (room - GAP * (PER_ROW - 1) as f32) / PER_ROW as f32;
    // Taller as they widen, short of crowding out what follows
    let tile_h = (tile_w * 0.62).clamp(TILE_H[0], TILE_H[1]);
    // In each tile the image small in the middle, so there's room around it to fill
    let inner = (tile_w * 0.56 / iw).min(tile_h * 0.56 / ih);
    let (w, h) = (iw * inner, ih * inner);
    let rect = [(tile_w - w) / 2.0, (tile_h - h) / 2.0, w, h];
    let cover = {
        let k = (tile_w / iw).max(tile_h / ih);
        [(tile_w - iw * k) / 2.0, (tile_h - ih * k) / 2.0, iw * k, ih * k]
    };

    let tile = |fill: BackgroundFill| {
        let on = fill == s.settings.background_fill;
        let picture = super::wallpaper::Wallpaper {
            pixels: image.pixels(),
            rect,
            cover,
            window: [tile_w, tile_h],
            fill,
            edges: s.background.edges,
            color: s.background_color(t.bg).to_color(),
            // Blurs as strong as in a window a few times the tile's size, and the blurred
            // mirror's bands close enough to show in the room around the image, so the fills
            // read apart
            scale: 0.25,
            reach: 0.05,
        }
        .build();
        let name = fill.label(intl);
        col()
            .key(format!("fill-{}", fill.key()))
            .w(tile_w)
            .gap(5.0)
            .role("radio")
            .label(&name)
            .checked(on)
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.set_background_fill(fill))
            .child(
                el().size(tile_w, tile_h)
                    .radius(6.0)
                    .clip_rounded(6.0)
                    .fill(t.bg)
                    .border(if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.line })
                    .hover(t.accent.alpha(0.12))
                    .child(el().pin(Some(0.0), Some(0.0), None, None).inert().child(picture)),
            )
            .child(text(name).font(theme::SMALL).color(if on { t.text } else { t.muted }).truncate())
    };
    let rows = BackgroundFill::ALL
        .chunks(PER_ROW)
        .map(|fills| row().gap(GAP).children(fills.iter().copied().map(tile)));

    let title = format_message!(
        intl,
        id: "settings.fill",
        default_message: "Around the image",
        description: "Label of the choice of what fills the window around a background image that's smaller than it, such as Blur or Mirror",
    );
    let hint = if covers {
        format_message!(
            intl,
            id: "settings.fill.covered",
            default_message: "Not visible at this fit. Try {contain}, {shrink}, {original}, or zoom out.",
            description: "Under the choices for the space around the background image, when the image covers the whole window. {contain}, {shrink} and {original} are the names of the buttons Fit, Shrink and Original, that size the image. \"This fit\" is the size chosen now",
            values: {
                contain: ImageFit::Contain.label(intl),
                shrink: ImageFit::ScaleDown.label(intl),
                original: ImageFit::None.label(intl),
            },
        )
    } else {
        format_message!(
            intl,
            id: "settings.fill.hint",
            default_message: "Fills the space around the image.",
            description: "Under the choices for the space around the background image, such as Blur or Mirror. Says what the chosen one does",
        )
    };

    let mut block = col()
        .key("background-fill")
        .w_full()
        .gap(8.0)
        .child(
            col()
                .gap(2.0)
                .child(text(&title).font(theme::BODY).color(t.text))
                .child(note(hint, t)),
        )
        .child(
            col()
                .role("radiogroup")
                .label(&title)
                .focus_group()
                .focus_follows()
                .gap(10.0)
                .children(rows),
        );
    if s.settings.background_fill == BackgroundFill::Color && !covers {
        block = block.child(color_picker(s, room, t));
    }
    if covers {
        block = block.opacity(0.55);
    }
    Some(block)
}

/// A horizontal slider, its knob `value` of the way along (0 to 1), dragged with the pointer, which
/// hands `set` where it is along it, or stepped with the arrow keys, which hand `step` the step
fn slider(
    key: &str,
    label: &str,
    value: f32,
    set: impl Fn(&mut Ui, f32) + 'static,
    step: impl Fn(&mut Ui, f32) + 'static,
    t: &Theme,
) -> El {
    const KNOB: f32 = 14.0;
    let set = move |s: &mut Ui, drag: &mut Drag, _: &mut Tx| {
        let usable = (drag.w - KNOB).max(1.0);
        set(s, ((drag.x - KNOB / 2.0) / usable).clamp(0.0, 1.0));
    };
    let track = |fill| el().h(4.0).radius(2.0).fill(fill);
    row()
        .key(format!("{key}-slider"))
        .role("slider")
        .label(label)
        .range_value(f64::from(value), 0.0, 1.0)
        .focusable(true)
        .h(24.0)
        .min_w(0.0)
        // Half a knob of room each side, outside where the track was: the knob at either end
        // reaches past the track, and a press on any of it is the slider's
        .px(KNOB / 2.0)
        .mx(-KNOB / 2.0)
        .center_y()
        .cursor(rune::Cursor::Pointer)
        .on_drag(set)
        .on_step(move |s: &mut Ui, delta, _| step(s, delta as f32))
        .child(track(t.accent).w_frac(value))
        .child(
            el().key(format!("{key}-knob"))
                .size(KNOB, KNOB)
                .radius(KNOB / 2.0)
                .fill(t.primary)
                .border(2.0, t.accent)
                .shadow(0.0, 8.0, t.accent.alpha(0.45))
                .mx(-KNOB / 2.0)
                // Over the rest of the track, which comes after it
                .paint_order(1),
        )
        .child(track(t.line).grow(1.0))
}

fn updates(s: &Ui, t: &Theme) -> El {
    let intl = &s.intl;
    let version = env!("CARGO_PKG_VERSION");
    let status = match &s.update {
        Update::Idle => format_message!(
            intl,
            id: "settings.updates.idle",
            default_message: "Version {version}",
            description: "In the settings for updates: the version of this app that's running, such as 1.2.3",
            values: { version: version },
        ),
        Update::Checking => format_message!(
            intl,
            id: "settings.updates.checking",
            default_message: "Checking for updates…",
            description: "In the settings for updates, while the app looks for a new version of itself",
        ),
        Update::UpToDate => format_message!(
            intl,
            id: "settings.updates.up-to-date",
            default_message: "Version {version} is the latest",
            description: "In the settings for updates: there is no newer version of this app. The version is like 1.2.3",
            values: { version: version },
        ),
        Update::Available(NewVersion { version: latest, .. }) => format_message!(
            intl,
            id: "settings.updates.available",
            default_message: "Version {latest} available (you have {version})",
            description: "In the settings for updates: there's a newer version of this app. Both versions are like 1.2.3",
            values: { latest: latest.as_str(), version: version },
        ),
        Update::Installing => format_message!(
            intl,
            id: "settings.updates.installing",
            default_message: "Installing…",
            description: "In the settings for updates, while the new version of this app is installed",
        ),
        Update::Failed(error) => format_message!(
            intl,
            id: "settings.updates.failed",
            default_message: "Couldn't update: {error}",
            description: "In the settings for updates, when checking for a new version or installing it failed. The error is \"The update reported no changes\" or English text from the updater",
            values: { error: error.message(intl) },
        ),
    };
    let error = matches!(s.update, Update::Failed(_));
    let action = match &s.update {
        Update::Available(NewVersion { installable: false, .. }) => {
            pill("update-action", &super::download_label(intl), Pill::Primary).build(t, |_, _| super::open_url(super::RELEASES_URL))
        }
        Update::Available(_) => {
            let label = format_message!(
                intl,
                id: "settings.updates.install",
                default_message: "Update",
                description: "Button that installs the new version of this app",
            );
            pill("update-action", &label, Pill::Primary).build(t, |s, _| s.install_update())
        }
        update => {
            let busy = matches!(update, Update::Checking | Update::Installing);
            let label = format_message!(
                intl,
                id: "settings.updates.check",
                default_message: "Check now",
                description: "Button that checks for a new version of this app",
            );
            pill("update-action", &label, Pill::Secondary)
                .enabled(!busy)
                .build(t, |s, _| s.check_for_update())
        }
    };

    let title = format_message!(
        intl,
        id: "settings.updates",
        default_message: "Updates",
        description: "Title of the settings for updating this app",
    );
    section("update-settings", &title, t)
        .child(toggle(
            "always-update",
            &format_message!(
                intl,
                id: "settings.always-update",
                default_message: "Install updates automatically",
                description: "Switch: new versions of this app are installed without asking",
            ),
            None,
            s.settings.always_update,
            |s| s.settings_mut(|s| s.always_update = !s.always_update),
            t,
        ))
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(status)
                        .key("update-status")
                        .font(theme::SMALL)
                        .color(if error { t.bad } else { t.muted })
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(action),
        )
}

/// The color around the image: picked on the picker, typed as a code, or one of the image's own
/// edge colors, black, white or the window's own
fn color_picker(s: &Ui, room: f32, t: &Theme) -> El {
    let mut swatches = vec![t.bg, Color::BLACK, Color::WHITE];
    if let Some(edges) = s.background.edges {
        swatches.extend(edges);
    }
    let swatches = swatches.into_iter().map(rune_kit::Hsv::from_color);
    let mut picker = rune_kit::ColorPicker::new(s.background_color(t.bg))
        .label(format_message!(
            &s.intl,
            id: "settings.fill-color",
            default_message: "Color around the image",
            description: "Name of the color picker for the space around the background image, read out by screen readers",
        ))
        .size(room, 132.0)
        .swatches(swatches)
        .on_change(|s: &mut Ui, hsv, _| s.set_background_color(hsv))
        .hex_field(&s.background.hex, |s: &mut Ui| &mut s.background.hex)
        .labels(picker_labels(&s.intl));
    if s.background.sample.is_some() {
        picker = picker.eyedropper(s.background.dropper, |s: &mut Ui, _| s.background.dropper = !s.background.dropper);
    }
    col()
        .key("background-color")
        .pt(6.0)
        .gap(12.0)
        .children(s.background.dropper.then(|| dropper(s, room, t)).flatten())
        .child(picker.build(&t.kit))
}

/// Labels for the color picker. The ones missing here fall back to English, because they're either
/// not shown or the same in every language (`#rrggbb`, degrees)
fn picker_labels(intl: &Intl) -> impl Fn(ColorPickerLabel) -> Option<String> + 'static {
    // The picker keeps this, so it can't borrow the window's
    let intl = i18n::for_language(&intl.locale().to_string());
    move |label| {
        let intl = &intl;
        Some(match label {
            ColorPickerLabel::Square => format_message!(
                intl,
                id: "settings.fill-color.square",
                default_message: "Saturation and brightness",
                description: "Read out by screen readers, for the square a color is picked on",
            ),
            ColorPickerLabel::SquareValue { saturation, brightness } => format_message!(
                intl,
                id: "settings.fill-color.square.value",
                default_message: "Saturation {saturation, number}%, brightness {brightness, number}%",
                description: "The color picked on a square of shades, read out by screen readers",
                values: { saturation: u64::from(saturation), brightness: u64::from(brightness) },
            ),
            ColorPickerLabel::Hue => format_message!(
                intl,
                id: "settings.fill-color.hue",
                default_message: "Hue",
                description: "Read out by screen readers, for the slider that picks a color's hue",
            ),
            ColorPickerLabel::Hex => format_message!(
                intl,
                id: "settings.fill-color.hex",
                default_message: "Hex",
                description: "Read out by screen readers, for the field a color's code is typed in, like #ff8800",
            ),
            ColorPickerLabel::Eyedropper => format_message!(
                intl,
                id: "settings.fill-color.eyedropper",
                default_message: "Eyedropper",
                description: "Button of the tool that picks a color from the background image",
            ),
            ColorPickerLabel::EyedropperHelp => format_message!(
                intl,
                id: "settings.fill-color.eyedropper.help",
                default_message: "Pick a color",
                description: "Tooltip of the eyedropper, the tool that picks a color from the background image",
            ),
            ColorPickerLabel::Swatches => format_message!(
                intl,
                id: "settings.fill-color.swatches",
                default_message: "Suggested colors",
                description: "Name of a row of colors to pick from, such as black, white and those at the background image's edges, read out by screen readers",
            ),
            _ => return None,
        })
    }
}

/// The image to pick a color from with the eyedropper, as wide as the sheet: pressing picks the
/// color under the pointer, dragging picks as it goes, and letting go puts the eyedropper away
fn dropper(s: &Ui, room: f32, t: &Theme) -> Option<El> {
    let image = s.background.image()?;
    let [iw, ih] = image.size().map(|[w, h]| [w as f32, h as f32])?;
    let height = (room * ih / iw).min(240.0);
    let width = height * iw / ih;
    let surface = el()
        .key("background-dropper")
        .size(width, height)
        .radius(6.0)
        .clip_rounded(6.0)
        .border(2.0, t.accent)
        .role("button")
        .label(format_message!(
            &s.intl,
            id: "settings.dropper",
            default_message: "Pick a color from the image",
            description: "Name of the background image while the user picks a color by clicking on it, read out by screen readers",
        ))
        .cursor(rune::Cursor::Crosshair)
        .pixels(image.pixels())
        .on_drag(|s: &mut Ui, drag: &mut Drag, _: &mut Tx| {
            s.pick_background_color([drag.x / drag.w.max(1.0), drag.y / drag.h.max(1.0)]);
            if drag.phase == rune::Phase::Up {
                s.background.dropper = false;
            }
        });
    Some(col().w_full().gap(6.0).items_center().child(surface).child(note(
        format_message!(
            &s.intl,
            id: "settings.dropper.hint",
            default_message: "Click to pick a color.",
            description: "Under the background image, while the user picks a color from it",
        ),
        t,
    )))
}
