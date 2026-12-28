//! User settings and their persistence.
//!
//! Settings are stored as JSON in the user's local app data folder (the config folder off Windows).
//! They are loaded once before the GUI starts, and saved by [`Ui::settings_mut`](super::state::Ui::settings_mut)
//! whenever a change leaves them different from what was saved last.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;

use crate::i18n::{self, Intl, format_message};

/// How a custom background image fills the window
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ImageFit {
    /// Stretched to the window's shape
    Fill,
    /// As large as fits inside the window, keeping its shape
    Contain,
    /// Covers the whole window, keeping its shape and cropping what doesn't fit
    #[default]
    Cover,
    /// Like contain, but never larger than the image itself
    ScaleDown,
    /// At the image's own size, centered
    None,
}

impl ImageFit {
    pub fn label(self, intl: &Intl) -> String {
        match self {
            ImageFit::Cover => format_message!(
                intl,
                id: "settings.fit.cover",
                default_message: "Cover",
                description: "The background image covers the whole window, cropped where it doesn't fit",
            ),
            ImageFit::Contain => format_message!(
                intl,
                id: "settings.fit.contain",
                default_message: "Fit",
                description: "In the choice of how the background image is sized: as large as fits inside the window",
            ),
            ImageFit::Fill => format_message!(
                intl,
                id: "settings.fit.fill",
                default_message: "Stretch",
                description: "The background image is stretched to the window's shape",
            ),
            ImageFit::ScaleDown => format_message!(
                intl,
                id: "settings.fit.scale-down",
                default_message: "Shrink",
                description: "The background image is shrunk to fit inside the window, but never enlarged",
            ),
            ImageFit::None => format_message!(
                intl,
                id: "settings.fit.none",
                default_message: "Original",
                description: "The background image is shown at its own size",
            ),
        }
    }
}

/// What fills the window where the background image doesn't reach, when it's placed smaller than
/// the window (see [`ImageFit`])
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BackgroundFill {
    /// The window's own background
    None,
    /// The image again, covering the window behind, blurred
    #[default]
    Blur,
    /// The average color along each of the image's edges
    EdgeColor,
    /// One color, picked (`Settings::background_color`)
    Color,
    /// The image's outermost pixels drawn out to the window's edges
    Extend,
    /// The image reflected at its edges, and again past those
    Mirror,
    /// Reflected as `Mirror`, blurring more the further from the image it reaches
    MirrorBlur,
    /// The image again side by side
    Repeat,
}

impl BackgroundFill {
    pub const ALL: [BackgroundFill; 8] = [
        BackgroundFill::None,
        BackgroundFill::Blur,
        BackgroundFill::EdgeColor,
        BackgroundFill::Color,
        BackgroundFill::Extend,
        BackgroundFill::Mirror,
        BackgroundFill::MirrorBlur,
        BackgroundFill::Repeat,
    ];

    /// The key of its tile, which doesn't depend on the language
    pub fn key(self) -> &'static str {
        match self {
            BackgroundFill::None => "none",
            BackgroundFill::Blur => "blur",
            BackgroundFill::EdgeColor => "edge-color",
            BackgroundFill::Color => "color",
            BackgroundFill::Extend => "extend",
            BackgroundFill::Mirror => "mirror",
            BackgroundFill::MirrorBlur => "mirror--blurred",
            BackgroundFill::Repeat => "repeat",
        }
    }

    pub fn label(self, intl: &Intl) -> String {
        match self {
            BackgroundFill::None => format_message!(
                intl,
                id: "settings.fill.none",
                default_message: "None",
                description: "Nothing fills the space around the background image",
            ),
            BackgroundFill::Blur => format_message!(
                intl,
                id: "settings.fill.blur",
                default_message: "Blur",
                description: "A blurred copy of the background image fills the space around it",
            ),
            BackgroundFill::EdgeColor => format_message!(
                intl,
                id: "settings.fill.edge-color",
                default_message: "Edge color",
                description: "The average color of the background image's edges fills the space around it",
            ),
            BackgroundFill::Color => format_message!(
                intl,
                id: "settings.fill.color",
                default_message: "Color",
                description: "A color the user picks fills the space around the background image",
            ),
            BackgroundFill::Extend => format_message!(
                intl,
                id: "settings.fill.extend",
                default_message: "Extend",
                description: "The background image's outermost pixels are drawn out to the window's edges",
            ),
            BackgroundFill::Mirror => format_message!(
                intl,
                id: "settings.fill.mirror",
                default_message: "Mirror",
                description: "The background image is reflected at its edges",
            ),
            BackgroundFill::MirrorBlur => format_message!(
                intl,
                id: "settings.fill.mirror-blur",
                default_message: "Mirror, blurred",
                description: "The background image is reflected at its edges, and the reflections are blurred",
            ),
            BackgroundFill::Repeat => format_message!(
                intl,
                id: "settings.fill.repeat",
                default_message: "Repeat",
                description: "The background image is repeated side by side",
            ),
        }
    }
}

/// Light or dark
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ThemeMode {
    /// Whatever the system uses
    #[default]
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn label(self, intl: &Intl) -> String {
        match self {
            ThemeMode::System => format_message!(
                intl,
                id: "settings.theme.system",
                default_message: "System",
                description: "In the choice of themes: dark or light, whichever the system uses",
            ),
            ThemeMode::Dark => format_message!(
                intl,
                id: "settings.theme.dark",
                default_message: "Dark",
                description: "In the choice of themes, beside System and Light",
            ),
            ThemeMode::Light => format_message!(
                intl,
                id: "settings.theme.light",
                default_message: "Light",
                description: "In the choice of themes, beside System and Dark. The opposite of dark",
            ),
        }
    }
}

/// The color that marks what matters, named after the gems relics are set with
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Accent {
    #[default]
    Gold,
    Silver,
    Ruby,
    Amethyst,
    Emerald,
    Sapphire,
}

impl Accent {
    pub const ALL: [Accent; 6] = [
        Accent::Gold,
        Accent::Silver,
        Accent::Ruby,
        Accent::Amethyst,
        Accent::Emerald,
        Accent::Sapphire,
    ];

    pub fn label(self, intl: &Intl) -> String {
        match self {
            Accent::Gold => format_message!(
                intl,
                id: "settings.accent.gold",
                default_message: "Gold",
                description: "An accent color to pick for the window, named after the metal",
            ),
            Accent::Silver => format_message!(
                intl,
                id: "settings.accent.silver",
                default_message: "Silver",
                description: "An accent color to pick for the window, named after the metal",
            ),
            Accent::Ruby => format_message!(
                intl,
                id: "settings.accent.ruby",
                default_message: "Ruby",
                description: "An accent color to pick for the window, named after the gem. It's red",
            ),
            Accent::Amethyst => format_message!(
                intl,
                id: "settings.accent.amethyst",
                default_message: "Amethyst",
                description: "An accent color to pick for the window, named after the gem. It's purple",
            ),
            Accent::Emerald => format_message!(
                intl,
                id: "settings.accent.emerald",
                default_message: "Emerald",
                description: "An accent color to pick for the window, named after the gem. It's green",
            ),
            Accent::Sapphire => format_message!(
                intl,
                id: "settings.accent.sapphire",
                default_message: "Sapphire",
                description: "An accent color to pick for the window, named after the gem. It's blue",
            ),
        }
    }
}

/// Where the cards sit in a window that's bigger than they are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Anchor {
    TopLeft,
    #[default]
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// Row by row, from the top left
    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];

    /// The column and row of the 3 by 3 grid this is in, each 0, 1 or 2
    pub fn cell(self) -> (usize, usize) {
        let index = Anchor::ALL.iter().position(|a| *a == self).unwrap_or(1);
        (index % 3, index / 3)
    }

    pub fn label(self, intl: &Intl) -> String {
        match self {
            Anchor::TopLeft => format_message!(
                intl,
                id: "settings.card-position.top-left",
                default_message: "Top left",
                description: "A position in the window, in a choice of nine",
            ),
            Anchor::Top => format_message!(
                intl,
                id: "settings.card-position.top",
                default_message: "Top",
                description: "A position in the window, in a choice of nine: at the top, centered",
            ),
            Anchor::TopRight => format_message!(
                intl,
                id: "settings.card-position.top-right",
                default_message: "Top right",
                description: "A position in the window, in a choice of nine",
            ),
            Anchor::Left => format_message!(
                intl,
                id: "settings.card-position.left",
                default_message: "Left",
                description: "A position in the window, in a choice of nine: at the left, halfway down",
            ),
            Anchor::Center => format_message!(
                intl,
                id: "settings.card-position.center",
                default_message: "Center",
                description: "A position in the window, in a choice of nine: in the middle",
            ),
            Anchor::Right => format_message!(
                intl,
                id: "settings.card-position.right",
                default_message: "Right",
                description: "A position in the window, in a choice of nine: at the right, halfway down",
            ),
            Anchor::BottomLeft => format_message!(
                intl,
                id: "settings.card-position.bottom-left",
                default_message: "Bottom left",
                description: "A position in the window, in a choice of nine",
            ),
            Anchor::Bottom => format_message!(
                intl,
                id: "settings.card-position.bottom",
                default_message: "Bottom",
                description: "A position in the window, in a choice of nine: at the bottom, centered",
            ),
            Anchor::BottomRight => format_message!(
                intl,
                id: "settings.card-position.bottom-right",
                default_message: "Bottom right",
                description: "A position in the window, in a choice of nine",
            ),
        }
    }
}

/// What the user can change. Fields that older versions wrote and that are gone now are ignored
/// when loading
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Path to an image drawn behind the window's content, empty for none
    pub background_image: String,
    pub image_fit: ImageFit,
    /// How much larger or smaller than its fit the background image is drawn, 1 for as it fits
    /// (see [`super::background::ZOOM`]). It grows and shrinks about its anchor
    pub background_zoom: f32,
    /// How strongly the background image shows, from 0 to 1
    pub background_opacity: f32,
    /// The point of the background image that matters, from 0 to 1 across and down it
    pub background_anchor: [f32; 2],
    /// Where in the window that point goes, from 0 to 1 across and down it: as near as the image
    /// allows without leaving a gap it could cover, or sliding out of view. None puts it at the
    /// same place in the window as it is in the image (CSS's `object-position`)
    pub background_target: Option<[f32; 2]>,
    /// What fills the window where the image doesn't reach
    pub background_fill: BackgroundFill,
    /// Fade the image into the window's color along the top and bottom, behind the header and footer
    pub background_vignette: bool,
    /// The color [`BackgroundFill::Color`] fills with, as `#rrggbb`. None until one is picked:
    /// the image's darkest edge color until then
    pub background_color: Option<String>,
    /// Where the cards sit when the window is bigger than they are
    pub card_anchor: Anchor,
    pub theme: ThemeMode,
    pub accent: Accent,
    /// The selected language's tag. `None` follows the system. Read it with [`Settings::language`]
    pub language: Option<String>,
    /// Install updates without asking
    pub always_update: bool,
    /// Closing the window leaves the app running in the system tray
    #[serde(alias = "minimize_to_tray_on_close")]
    pub close_to_tray: bool,
    /// Launch the application on Windows startup
    pub run_on_start: bool,
    /// Ask for administrator rights as soon as the app starts, for capturing with pktmon
    pub start_as_admin: bool,
    /// Start without showing the window
    pub start_minimized: bool,
    /// Port for the WebSocket server (0 = auto-assign)
    pub ws_port: u16,
    /// Where the window was when it last closed, to open it there again
    pub window: Option<WindowFrame>,
    /// Which currencies count towards warps
    pub warp_funds: WarpFunds,
}

/// Which currencies count towards warps and the odds. All of them by default
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WarpFunds {
    pub passes: bool,
    pub stellar_jade: bool,
    pub oneiric_shards: bool,
    pub undying_starlight: bool,
}

impl Default for WarpFunds {
    fn default() -> Self {
        Self {
            passes: true,
            stellar_jade: true,
            oneiric_shards: true,
            undying_starlight: true,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            background_image: String::new(),
            image_fit: ImageFit::default(),
            background_zoom: 1.0,
            background_opacity: 0.12,
            background_anchor: [0.5, 0.5],
            background_target: Some([0.5, 0.5]),
            background_fill: BackgroundFill::default(),
            background_vignette: true,
            background_color: None,
            card_anchor: Anchor::default(),
            theme: ThemeMode::default(),
            accent: Accent::default(),
            language: None,
            always_update: false,
            close_to_tray: false,
            run_on_start: false,
            start_as_admin: false,
            start_minimized: false,
            ws_port: 23313,
            window: None,
            warp_funds: WarpFunds::default(),
        }
    }
}

impl Settings {
    /// The selected language's tag, or `None` to follow the system. One this version doesn't have,
    /// such as a translation that was removed, follows the system too
    pub fn language(&self) -> Option<&str> {
        let selected = self.language.as_deref()?;
        i18n::languages().any(|(tag, _)| tag == selected).then_some(selected)
    }

    /// Takes how `other` looks: its theme, accent, where the cards sit and its background. For
    /// the test controller, which only debug builds have
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn keep_appearance_of(&mut self, other: &Settings) {
        self.theme = other.theme;
        self.accent = other.accent;
        self.card_anchor = other.card_anchor;
        self.background_image = other.background_image.clone();
        self.image_fit = other.image_fit;
        self.background_zoom = other.background_zoom;
        self.background_opacity = other.background_opacity;
        self.background_anchor = other.background_anchor;
        self.background_target = other.background_target;
        self.background_fill = other.background_fill;
        self.background_vignette = other.background_vignette;
        self.background_color = other.background_color.clone();
    }
}

/// Where the window sits on the desktop, in physical pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowFrame {
    /// The frame's top-left
    pub position: (i32, i32),
    /// The content's size
    pub size: (u32, u32),
    /// Opens maximized, and goes back to `position` and `size` when restored
    pub maximized: bool,
}

impl WindowFrame {
    /// The frame to open at next time for a window at `placement`. While it's maximized or
    /// minimized that's the frame restoring it returns to, which only Windows keeps a record of;
    /// elsewhere the `last` frame stands in for it. Full screen keeps the last frame.
    pub fn of(placement: &rune::WindowPlacement, last: Option<WindowFrame>) -> Option<WindowFrame> {
        if placement.full_screen {
            return last;
        }
        let (position, size) = if placement.maximized || placement.minimized {
            match (placement.restore, last) {
                (Some(restore), _) => restore,
                (None, Some(last)) => (last.position, last.size),
                (None, None) => return None,
            }
        } else {
            (placement.position, placement.content_size)
        };
        Some(WindowFrame {
            position,
            size,
            // A minimized window opens as it was before it was minimized, as far as that's known
            maximized: if placement.minimized {
                last.is_some_and(|last| last.maximized)
            } else {
                placement.maximized
            },
        })
    }
}

/// The settings file, and what it holds.
///
/// A single writer task, [`SettingsFile::writer`], writes the settings whenever they change. Changes
/// that come in while it is writing are combined, and the latest settings always win. Whatever it
/// hasn't written yet when the app exits is written when the `SettingsFile` is dropped.
pub struct SettingsFile {
    path: Option<PathBuf>,
    /// The settings that were last handed to the writer
    to_save: watch::Sender<Settings>,
    /// What the file holds. Locked while writing, so only one write happens at a time
    written: Arc<Mutex<Settings>>,
}

impl SettingsFile {
    /// `saved` is what the file at `path` holds
    fn new(path: Option<PathBuf>, saved: Settings) -> Self {
        let written = Arc::new(Mutex::new(saved.clone()));
        let (to_save, _) = watch::channel(saved);
        Self { path, to_save, written }
    }

    /// Saves the settings if they changed since they were last saved
    pub fn save_if_changed(&self, settings: &Settings) {
        self.to_save.send_if_modified(|to_save| {
            if to_save == settings {
                return false;
            }

            *to_save = settings.clone();
            true
        });
    }

    /// Writes the settings whenever they change from now on, for as long as the app runs. A change
    /// saved before this is called waits for the next one, so call it before anything can save
    pub fn writer(&self) -> impl Future<Output = ()> + Send + 'static {
        let path = self.path.clone();
        let mut changes = self.to_save.subscribe();
        let written = self.written.clone();

        async move {
            let Some(path) = path else {
                return;
            };

            while changes.changed().await.is_ok() {
                changes.borrow_and_update();

                let (path, written, latest) = (path.clone(), written.clone(), changes.clone());
                // The latest settings are read once it is this write's turn, so the newest ones end up on disk
                tokio::task::spawn_blocking(move || flush(&path, &written, || latest.borrow().clone()))
                    .await
                    .ok();
            }
        }
    }

    /// Writes what the writer task hasn't gotten to yet, for when the app is about to exit
    pub fn flush(&self) {
        if let Some(path) = &self.path {
            flush(path, &self.written, || self.to_save.borrow().clone());
        }
    }
}

impl Drop for SettingsFile {
    /// The writer task doesn't get to run anymore once the app exits, so write what it hasn't gotten to
    fn drop(&mut self) {
        self.flush();
    }
}

/// Writes the latest settings, unless the file already holds them
fn flush(path: &Path, written: &Mutex<Settings>, latest: impl FnOnce() -> Settings) {
    let mut written = written.lock().unwrap_or_else(PoisonError::into_inner);
    let latest = latest();
    if *written == latest {
        return;
    }

    match write(path, &latest) {
        Ok(()) => *written = latest,
        Err(e) => tracing::error!("Failed to save settings to {}: {}", path.display(), e),
    }
}

fn write(path: &Path, settings: &Settings) -> io::Result<()> {
    let json = serde_json::to_string_pretty(settings)?;
    crate::dirs::write_atomic(path, |temp| std::fs::write(temp, json))
}

/// Loads settings synchronously from disk before the GUI initializes, so the update check and
/// the WebSocket server start with the user's settings.
///
/// Returns the settings to use and the settings file. Without a usable settings file, the
/// defaults are used and nothing is written until a setting is changed.
pub fn load() -> (Settings, SettingsFile) {
    // For when saving could destroy settings the file still holds
    let unsaved_defaults = || (Settings::default(), SettingsFile::new(None, Settings::default()));

    let Some(dir) = crate::dirs::config_dir() else {
        tracing::warn!("Could not determine where to keep settings, using default settings that won't be saved");
        return unsaved_defaults();
    };

    let path = dir.join("settings.json");
    let defaults = || (Settings::default(), SettingsFile::new(Some(path.clone()), Settings::default()));

    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            tracing::info!("No settings file found at {}, using defaults", path.display());
            return defaults();
        }
        Err(e) => {
            tracing::error!("Failed to read settings file, using default settings that won't be saved: {}", e);
            return unsaved_defaults();
        }
    };

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut settings: Settings = match serde_json::from_str(&content) {
        Ok(s) => s,
        Err(e) => {
            // The first change would overwrite the file, keep a copy so the settings aren't lost
            let backup = path.with_extension("json.bak");
            return match std::fs::rename(&path, &backup) {
                Ok(()) => {
                    tracing::error!(
                        "Failed to parse settings file, moved it to {} and using defaults: {}",
                        backup.display(),
                        e
                    );
                    defaults()
                }
                Err(backup_error) => {
                    tracing::error!(
                        "Failed to parse settings file, using default settings that won't be saved: {} (could not back it up: {})",
                        e,
                        backup_error
                    );
                    unsaved_defaults()
                }
            };
        }
    };
    let file = SettingsFile::new(Some(path.clone()), settings.clone());

    // The registry has the last word (the exe may have moved since). A correction differs from
    // the file, so the first update saves it
    #[cfg(windows)]
    match super::run_on_start::reconcile_registry() {
        Ok(registered) => settings.run_on_start = registered,
        Err(error) => tracing::warn!(?error, "couldn't check the startup entry"),
    }

    tracing::info!("Loaded settings from {}", path.display());
    (settings, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement() -> rune::WindowPlacement {
        rune::WindowPlacement {
            position: (100, 50),
            content_size: (920, 1400),
            scale: 2.0,
            ..Default::default()
        }
    }

    #[test]
    fn settings_from_before_the_rewrite_keep_their_background_and_tray_choice() {
        let old = r#"{"background_image":"C:\\bg.png","image_fit":"Contain","background_opacity":0.3,"text_shadow_enabled":true,
            "always_update":false,"minimize_to_tray_on_close":true,"minimize_to_tray_on_minimize":true,"run_on_start":false,
            "start_minimized":false,"ws_port":4000}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.background_image, "C:\\bg.png");
        assert_eq!(settings.image_fit, ImageFit::Contain);
        assert_eq!(settings.background_opacity, 0.3);
        assert!(settings.close_to_tray);
        assert_eq!(settings.ws_port, 4000);
        // Older files have no theme or accent, they get the defaults
        assert_eq!(settings.theme, ThemeMode::System);
        assert_eq!(settings.accent, Accent::Gold);
    }

    #[test]
    fn a_window_reopens_where_it_was() {
        let frame = WindowFrame::of(&placement(), None).unwrap();
        assert_eq!((frame.position, frame.size, frame.maximized), ((100, 50), (920, 1400), false));
    }

    #[test]
    fn a_maximized_window_keeps_the_frame_it_restores_to() {
        let maximized = rune::WindowPlacement {
            position: (-8, -8),
            content_size: (2560, 1400),
            maximized: true,
            restore: Some(((300, 200), (900, 1300))),
            ..placement()
        };
        let frame = WindowFrame::of(&maximized, None).unwrap();
        assert_eq!((frame.position, frame.size, frame.maximized), ((300, 200), (900, 1300), true));

        // Without a record of it, the last frame stands in
        let last = WindowFrame {
            position: (1, 2),
            size: (3, 4),
            maximized: false,
        };
        let frame = WindowFrame::of(
            &rune::WindowPlacement {
                restore: None,
                ..maximized
            },
            Some(last),
        )
        .unwrap();
        assert_eq!((frame.position, frame.size, frame.maximized), ((1, 2), (3, 4), true));
        assert_eq!(
            WindowFrame::of(
                &rune::WindowPlacement {
                    restore: None,
                    ..maximized
                },
                None
            ),
            None
        );
    }

    #[test]
    fn a_minimized_window_reopens_as_it_was_before() {
        let last = WindowFrame {
            position: (1, 2),
            size: (3, 4),
            maximized: true,
        };
        let minimized = rune::WindowPlacement {
            minimized: true,
            restore: Some(((300, 200), (900, 1300))),
            ..placement()
        };
        let frame = WindowFrame::of(&minimized, Some(last)).unwrap();
        assert_eq!((frame.position, frame.size, frame.maximized), ((300, 200), (900, 1300), true));
    }
}
