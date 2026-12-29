//! What the window shows, and how events from the capture, the WebSocket server and the update
//! check change it.
//!
//! Everything here is plain data. Work that leaves the UI thread (saving files, talking to the
//! capture or the server) goes through [`Services`], which is `None` in headless snapshots and
//! tests, so every transition can run without a window or a network.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reliquary_archiver::export::fribbels::Export;
use rune::{FileDialogOptions, FileDialogResult, TextEdit, Tx};
use tracing::level_filters::LevelFilter;

use super::background::{self, Background};
use super::labels;
use super::services::{self, Services};
use super::settings::{BackgroundFill, ImageFit, Settings};
use crate::i18n::{self, Intl, format_message};
use crate::session::SessionEvent;
use crate::warps::notice::{Progress, Unavailable};
use crate::warps::service::{Command as WarpCommand, NO_ACCOUNT, ProfileChoice, Summary, Update as WarpUpdate};
use crate::warps::stats::{Correction, Outcome, POOL_START, Place};
use crate::warps::{Pool, item};
use crate::websocket::ServerError;

/// A capture error that isn't repeated for this long has resolved itself
pub const CAPTURE_ERROR_TTL: Duration = Duration::from_secs(15);
/// How long a notice stays up
const NOTICE_TTL: Duration = Duration::from_secs(6);
/// How long the window can be off screen (in the tray, minimized, or under the game) before the
/// warp screen's art is let go of. Coming back sooner finds it all still there
const HIDDEN_ART_FOR: Duration = Duration::from_secs(120);
/// How many of the most recent log lines the logs panel shows
pub const LOG_TAIL: usize = 400;
/// The image files a background can be chosen from
const BACKGROUND_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg"];

pub struct Ui {
    /// The main window or the warp screen, which takes it over
    pub screen: Screen,
    /// Character and light cone art, set up with the window
    pub art: Option<super::art::ArtCache>,
    pub capture: Capture,
    /// Accounts in the order they first logged in
    pub accounts: Vec<Account>,
    /// The account exports and live sync are for. Follows the latest login unless the user picks one
    pub selected: Option<u32>,
    pub sync: LiveSync,
    pub update: Update,
    /// The update banner was dismissed for this run
    pub update_dismissed: bool,
    pub settings: Settings,
    /// Formats messages in the current language
    pub intl: Intl,
    /// The port field in the settings panel
    pub port: PortField,
    /// Why run on startup couldn't be changed
    pub run_on_start_error: Option<RegistryError>,
    pub panel: Option<Panel>,
    /// Whether the language dropdown in the settings is open
    pub language_open: bool,
    pub notice: Option<Notice>,
    pub log_level: LevelFilter,
    /// The most recent log lines, kept current while the logs panel is open
    pub log_tail: Vec<String>,
    /// A capture file is being read
    pub reading_file: bool,
    /// Capturing needs administrator rights the app doesn't have
    pub needs_admin: bool,
    /// There's a system tray icon to close the window to
    pub has_tray: bool,
    /// This build can update itself and wasn't told not to
    pub updates_supported: bool,
    /// The app starts again once it has quit
    #[cfg(target_os = "linux")]
    pub restart: Option<crate::exe::Restart>,
    pub services: Option<Services>,
    pub background: Background,
    pub warps: Warps,
    /// The window is on screen. Only then is the warp screen's art held
    pub visible: bool,
    /// When the window went off screen, to let go of the warp screen's art a while after
    pub hidden_since: Option<Instant>,
}

/// The port field in the settings panel, and the port it asked for
pub struct PortField {
    pub edit: TextEdit,
    /// A port that was asked for and hasn't been opened yet
    pub pending: Option<u16>,
    /// Why the port in the field couldn't be used
    pub error: Option<PortError>,
}

/// Why a port couldn't be used
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    Server(ServerError),
    /// The input isn't a valid port
    NotAPort(String),
}

impl PortError {
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            PortError::Server(error) => server_error(intl, error),
            PortError::NotAPort(text) => format_message!(
                intl,
                id: "port.not-a-port",
                default_message: "\"{text}\" isn't a port, use a number from 0 to 65535",
                description: "Error under the field for the network port of live sync. The text is what the user typed",
                values: { text: text.as_str() },
            ),
        }
    }
}

/// The error shown when the WebSocket server can't start
pub fn server_error(intl: &Intl, error: &ServerError) -> String {
    match error {
        ServerError::PortInUse(port) => format_message!(
            intl,
            id: "port.in-use",
            default_message: "Port {port} is in use. Close other copies or choose another port.",
            description: "Error about the network port of live sync, a number. \"Copies\" are other running copies of this app. Also shown in \"Couldn't start: {error}\"",
            values: { port: u64::from(*port) },
        ),
        ServerError::Other(error) => error.clone(),
    }
}

/// The warp tracker: what the warp database reports, and the warp screen's own state
pub struct Warps {
    /// Why the database couldn't be opened
    pub unavailable: Option<Unavailable>,
    /// Accounts with warps kept, the latest first
    pub accounts: Vec<u32>,
    pub summaries: HashMap<u32, Summary>,
    /// What the database is busy with, e.g. a sync
    pub busy: Option<Progress>,
    /// The command `busy` is for, which alone ends it
    pub busy_job: Option<crate::warps::service::Job>,
    /// The pool the warp screen shows
    pub pool: Pool,
    /// The warp screen's view of it: its banner, or scrolled down to its history, or further to
    /// where the history comes from
    pub page: WarpPage,
    /// Wheel and trackpad scrolls on their way to turning the warp screen's page
    pub snap: Snap,
    /// Where each page's own scroll is, by [`WarpPage`]: its offset and the most it scrolls
    pub page_scroll: [rune::Live<[f32; 2]>; WarpPage::ALL.len()],
    /// Where the history's cards, which scroll themselves beside each other on a wide page, are
    /// scrolled to: its 5 stars, and its latest pulls. Each the offset and the most it scrolls
    pub fives_scroll: rune::Live<[f32; 2]>,
    pub latest_scroll: rune::Live<[f32; 2]>,
    /// A link to the warp history, pasted in
    pub link_edit: TextEdit,
    /// A backup with several profiles waiting for the user to pick one
    pub choose: Option<ProfilePick>,
    /// The account picked on the warp screen, in place of the one logged in
    pub viewing: Option<u32>,
    /// The warp screen's account switcher is open
    pub switcher_open: bool,
    /// The warps popover is open
    pub funds_open: bool,
    /// The account imports go into, as typed or picked. Filled in with the account shown, see
    /// [`Ui::refill_import_uid`]
    pub import_uid: TextEdit,
    /// The account [`Warps::import_uid`] was last filled in with
    pub import_uid_for: Option<u32>,
    /// The list of accounts under the import's UID, while it's open: the one highlighted in it
    pub import_list: Option<Option<usize>>,
    /// A correction to the pity being made, while its sheet is open
    pub editing: Option<Editing>,
    /// The featured 5 star picked on the banners each pool shows
    pub featured: HashMap<Pool, u32>,
    /// What each account owns, from its login this run
    pub rosters: HashMap<u32, Roster>,
    /// When this run started: pulls seen live since make up the session
    pub session_start: jiff::Timestamp,
    /// The ticket last picked on the warp screen's rail, and when: its shine plays for a moment
    /// after, and not again when the layout changes
    pub picked: Option<(Pool, Instant)>,
    /// Warps whose art is held besides the one the screen shows: pointed at on the rail, so that
    /// picking them shows it at once. Let go of once the screen is left
    pub art_pools: Vec<Pool>,
}

/// The warp screen's views of a warp, one over the other: what its banner is and what the warps in
/// hand buy, below it the whole history, and below that importing and exporting it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WarpPage {
    #[default]
    Banner,
    History,
    ImportExport,
}

impl WarpPage {
    /// Top to bottom
    pub const ALL: [WarpPage; 3] = [WarpPage::Banner, WarpPage::History, WarpPage::ImportExport];

    /// The page under this one
    pub fn next(self) -> Option<WarpPage> {
        WarpPage::ALL.get(self as usize + 1).copied()
    }

    /// The page over this one
    pub fn prev(self) -> Option<WarpPage> {
        (self as usize).checked_sub(1).map(|i| WarpPage::ALL[i])
    }
}

/// How far a scroll pulls past a page's end before the page turns, in points
const SNAP_PULL: f32 = 60.0;
/// A pause this long between scrolls starts the pull over, in seconds
const SNAP_PAUSE: f64 = 0.22;
/// After a turn, scrolls are held this long, so the rest of the gesture doesn't run on into the
/// new page or turn it back, in seconds
const SNAP_SETTLE: f64 = 0.55;

/// Turns the warp screen's page with the wheel, as a page that snaps rather than scrolls: a scroll
/// that pulls far enough past the end of a page goes to the next
#[derive(Clone, Copy, Debug, Default)]
pub struct Snap {
    /// How far the scrolls under way pull, down negative
    pull: f32,
    /// When the last scroll came and the page last turned, on Rune's clock ([`Tx::clock`])
    last: Option<f64>,
    turned: Option<f64>,
    /// The scroll under way is over a list in the page that still scrolls its way, which it's
    /// left to (see [`leave_wheel`])
    inner: bool,
}

/// Leaves the wheel scroll under way to a list within the page that scrolls itself, when it still
/// scrolls that way, rather than turning the page. Call it from the list's own `on_wheel`, which
/// hears the scroll before the page's; `scroll` is where the list stands. Never takes the scroll
pub fn leave_wheel(s: &mut Ui, dy: f32, scroll: PageScroll) -> bool {
    s.warps.snap.inner = if dy < 0.0 { !scroll.at_bottom } else { !scroll.at_top };
    false
}

/// Where a page's own scroll stands, for whether a scroll past it turns the page
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageScroll {
    pub at_top: bool,
    pub at_bottom: bool,
}

impl PageScroll {
    /// From the offset and the most it scrolls, as the page reports them
    pub fn of([offset, max]: [f32; 2]) -> PageScroll {
        PageScroll {
            at_top: offset <= 1.0,
            at_bottom: offset >= max - 1.0,
        }
    }
}

/// A wheel or trackpad scroll, as [`snap_wheel`] tells them apart
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    /// Points, down negative, as Rune gives it
    pub dy: f32,
    /// A notch of a mouse wheel, a step
    pub notch: bool,
    /// Coasting after the fingers lifted
    pub momentum: bool,
}

impl From<rune::WheelEvent> for Wheel {
    fn from(wheel: rune::WheelEvent) -> Self {
        Wheel {
            dy: wheel.dy,
            notch: wheel.notch,
            momentum: wheel.momentum,
        }
    }
}

/// A wheel or trackpad scroll over the page. True takes it: it turned the page, or pulls towards
/// turning it, or comes too soon after a turn. False lets the page scroll itself. `now` is Rune's
/// clock, in seconds
pub fn snap_wheel(s: &mut Ui, wheel: Wheel, scroll: PageScroll, now: f64) -> bool {
    let Wheel { dy, notch, momentum } = wheel;
    let snap = &mut s.warps.snap;
    let inner = std::mem::take(&mut snap.inner);
    if snap.turned.is_some_and(|at| now - at < SNAP_SETTLE) {
        return true;
    }
    if dy == 0.0 {
        return false;
    }
    let (down, page) = (dy < 0.0, s.warps.page);
    let to = if down {
        page.next().filter(|_| scroll.at_bottom)
    } else {
        page.prev().filter(|_| scroll.at_top)
    };
    let Some(to) = to.filter(|_| !momentum && !inner) else {
        snap.pull = 0.0;
        return false;
    };
    if snap.last.is_none_or(|at| now - at > SNAP_PAUSE) || snap.pull.signum() != dy.signum() {
        snap.pull = 0.0;
    }
    snap.pull += dy;
    snap.last = Some(now);
    // A notch of a mouse wheel is a step, it turns the page at once
    if notch || snap.pull.abs() >= SNAP_PULL {
        *snap = Snap {
            turned: Some(now),
            ..Snap::default()
        };
        s.warps.page = to;
    }
    true
}

/// Shows the warp screen's history from its banner, and its banner from anywhere else: what the
/// header's button and the warp card's history do
pub fn turn_page(s: &mut Ui) {
    s.warps.page = match s.warps.page {
        WarpPage::Banner => WarpPage::History,
        WarpPage::History | WarpPage::ImportExport => WarpPage::Banner,
    };
}

/// How long a ticket picked on the warp screen's rail shines: the shine's delay and sweep, and a
/// little over
pub const SHINE_FOR: Duration = Duration::from_millis(600);

/// Picks a warp on the warp screen's rail: it shows, and its ticket shines for a moment
pub fn pick_warp(s: &mut Ui, pool: Pool, tx: &mut Tx) {
    s.warps.pool = pool;
    s.warps.picked = Some((pool, Instant::now()));
    tx.wake_after(SHINE_FOR);
    s.preload_warp_art();
}

/// The characters and light cones an account owns
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    /// Character id to eidolon
    pub eidolons: HashMap<u32, u32>,
    /// Light cone id to its highest superimposition
    pub superimpositions: HashMap<u32, u32>,
}

impl Roster {
    /// Copies owned: a character at E2 is 3, a light cone at S1 is 1
    pub fn copies(&self, item: u32) -> u32 {
        if let Some(e) = self.eidolons.get(&item) {
            return e + 1;
        }
        self.superimpositions.get(&item).copied().unwrap_or(0)
    }
}

pub struct ProfilePick {
    pub path: PathBuf,
    pub uid: u32,
    pub profiles: Vec<ProfileChoice>,
}

impl Default for Warps {
    fn default() -> Self {
        Self {
            unavailable: None,
            accounts: Vec::new(),
            summaries: HashMap::new(),
            busy: None,
            busy_job: None,
            pool: Pool::Character,
            page: WarpPage::Banner,
            snap: Snap::default(),
            page_scroll: std::array::from_fn(|_| rune::Live::new([0.0; 2])),
            fives_scroll: rune::Live::new([0.0; 2]),
            latest_scroll: rune::Live::new([0.0; 2]),
            featured: HashMap::new(),
            rosters: HashMap::new(),
            session_start: jiff::Timestamp::now(),
            picked: None,
            art_pools: Vec::new(),
            link_edit: TextEdit::new(""),
            choose: None,
            viewing: None,
            switcher_open: false,
            funds_open: false,
            import_uid: TextEdit::new(""),
            import_uid_for: None,
            import_list: None,
            editing: None,
        }
    }
}

/// The name of the CSV filter in file dialogs
fn csv_files(intl: &Intl) -> String {
    format_message!(
        intl,
        id: "dialog.files.csv",
        default_message: "CSV files",
        description: "A file type, in the list of file types of the system's dialogs for opening and saving a file",
    )
}

/// A correction to the pity being made in its sheet
pub struct Editing {
    pub pool: Pool,
    /// The row of the pull it's pinned to, or [`POOL_START`]
    pub anchor: i64,
    pub place: Place,
    /// The pulled item's name, when correcting a pull
    pub subject: String,
    /// The pull's star rating, at a pull: which counter its pity is, and whether it has a 50/50
    pub rarity: u8,
    /// Its warp has 50/50s
    pub rate_up: bool,
    /// The correction there already, if any
    pub existing: Option<Correction>,
    /// What the pulls work out to now: the pity (5 star, 4 star) and the guarantee or outcome
    pub shown: (u32, u32, Option<bool>, Outcome),
    pub pity5: TextEdit,
    pub pity4: TextEdit,
    pub guarantee5: Option<bool>,
    pub outcome: Option<Outcome>,
}

impl Editing {
    /// The correction the sheet's fields make. A field left as the pulls work it out isn't kept,
    /// unless it was corrected already
    pub fn correction(&self) -> Result<Correction, CorrectionError> {
        let (pity5, pity4, guarantee5, _) = self.shown;
        let existing = self.existing.clone().unwrap_or_default();
        let field = |edit: &TextEdit, shown: u32, was: Option<u32>, most: u32| -> Result<Option<u32>, CorrectionError> {
            let text = edit.text.trim();
            if text.is_empty() {
                return Ok(None);
            }
            let value: u32 = text.parse().map_err(|_| CorrectionError::NotANumber(text.to_owned()))?;
            if value == 0 || value > most {
                return Err(CorrectionError::OutOfRange { most });
            }
            Ok((value != shown || was.is_some()).then_some(value))
        };
        let hard = self.pool.hard_pity();
        let mut correction = Correction::default();
        match self.place {
            Place::At => {
                // A pull's pity is its own counter's: the 4 star one for a 4 star
                if self.rarity == 4 {
                    correction.pity4 = field(&self.pity5, pity4, existing.pity4, 10)?;
                } else {
                    correction.pity5 = field(&self.pity5, pity5, existing.pity5, hard)?;
                }
                correction.outcome = self.outcome;
            }
            Place::After => {
                // After a pull, the counters count the pulls since: 0 straight after a 5 star
                let field0 = |edit: &TextEdit, shown: u32, was: Option<u32>, most: u32| -> Result<Option<u32>, CorrectionError> {
                    if edit.text.trim() == "0" {
                        return Ok((shown != 0 || was.is_some()).then_some(0));
                    }
                    field(edit, shown, was, most)
                };
                correction.pity5 = field0(&self.pity5, pity5, existing.pity5, hard - 1)?;
                correction.pity4 = field0(&self.pity4, pity4, existing.pity4, 9)?;
                correction.guarantee5 = self.guarantee5.filter(|&g| Some(g) != guarantee5 || existing.guarantee5.is_some());
            }
        }
        Ok(correction)
    }
}

/// Why the correction sheet's fields don't make a correction
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CorrectionError {
    /// The input isn't a whole number
    NotANumber(String),
    /// The pity is 0, or more than `most`
    OutOfRange { most: u32 },
}

impl CorrectionError {
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            Self::NotANumber(text) => format_message!(
                intl,
                id: "correction.not-a-number",
                default_message: "{text} isn't a number",
                description: "Error in the dialog that edits a pity. The text is what the user typed in the field for it",
                values: { text: text.as_str() },
            ),
            Self::OutOfRange { most } => format_message!(
                intl,
                id: "correction.out-of-range",
                default_message: "A pity is from 1 to {most, number}",
                description: "Error in the dialog that edits a pity, the number of warps a 5-star or 4-star took. The number is the highest pity possible, such as 90",
                values: { most: u64::from(*most) },
            ),
        }
    }
}

#[derive(Default)]
pub struct Capture {
    /// A packet arrived since the capture started or last failed
    pub traffic: bool,
    /// The game's connection is being read
    pub connected: bool,
    /// Data was missed and the rest of this login can't be read
    pub stalled: bool,
    /// The game's traffic can't be decrypted, so this version of the game isn't supported yet
    pub unsupported: bool,
    pub error: Option<CaptureError>,
    /// Npcap's download page was opened from here, so it may be installed by now
    pub npcap_opened: bool,
    #[cfg(target_os = "linux")]
    pub allow: Allow,
}

/// How the user can allow capturing, when that's what is missing
#[cfg(target_os = "linux")]
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    /// Only with a command in a terminal
    #[default]
    Command,
    /// With a button too, which asks for a password
    Button,
    /// The button was pressed, and the password is being asked for
    Asking,
}

pub struct CaptureError {
    pub cause: Arc<crate::capture::CaptureError>,
    pub at: Instant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub relics: usize,
    pub light_cones: usize,
    pub characters: usize,
    pub materials: usize,
    pub funds: Funds,
}

/// What the account has to warp with
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Funds {
    pub stellar_jade: u32,
    /// Star Rail Passes, for the standard warp
    pub passes: u32,
    /// Star Rail Special Passes, for event warps
    pub special_passes: u32,
    pub undying_starlight: u32,
    pub oneiric_shards: u32,
}

/// What the window shows
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Main,
    /// The warp screen, over the whole window
    Warps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub uid: u32,
    /// What the account holds, once all of its login data arrived
    pub inventory: Option<Inventory>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LiveSync {
    #[default]
    Starting,
    Running {
        port: u16,
        clients: usize,
    },
    Failed(ServerError),
    /// Closed while an update installs
    Closed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Update {
    /// Not checked, or checking isn't possible on this platform
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(NewVersion),
    Installing,
    Failed(UpdateError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewVersion {
    /// Such as 1.2.3
    pub version: String,
    /// The app can install it. Otherwise it's up to the user to, from the download page
    pub installable: bool,
}

/// Why checking for or installing an update failed
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum UpdateError {
    /// The update ran, but this is still the installed version
    NoChanges,
    /// In English, from the updater
    Other(String),
}

impl UpdateError {
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            UpdateError::NoChanges => format_message!(
                intl,
                id: "update.no-changes",
                default_message: "The update reported no changes",
                description: "Why updating the app failed: the updater ran, but installed nothing new. Shown in \"Couldn't update: {error}\", so without a period",
            ),
            UpdateError::Other(error) => error.clone(),
        }
    }
}

/// What went wrong reading or changing the `Run` key, the programs Windows starts on login. What each
/// holds comes from Windows
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum RegistryError {
    /// The `Run` key couldn't be opened
    OpenKey(String),
    /// The path to this executable couldn't be found
    ExePath(String),
    /// The entry couldn't be written
    Add(String),
    /// The entry couldn't be removed
    Remove(String),
}

impl RegistryError {
    pub fn message(&self, intl: &Intl) -> String {
        match self {
            Self::OpenKey(error) => format_message!(
                intl,
                id: "settings.run-on-start.error.open",
                default_message: "Couldn't open the startup programs list: {error}",
                description: "Why \"Start with Windows\" couldn't be turned on or off. The list is the one Windows keeps of programs to start. The error is from Windows. Shown in \"Couldn't update: {error}\", so without a period",
                values: { error: error.as_str() },
            ),
            Self::ExePath(error) => format_message!(
                intl,
                id: "settings.run-on-start.error.exe-path",
                default_message: "Couldn't find where the app is: {error}",
                description: "Why \"Start with Windows\" couldn't be turned on: the app's own file wasn't found. The error is from Windows. Shown in \"Couldn't update: {error}\", so without a period",
                values: { error: error.as_str() },
            ),
            Self::Add(error) => format_message!(
                intl,
                id: "settings.run-on-start.error.add",
                default_message: "Couldn't add the app to the startup programs: {error}",
                description: "Why \"Start with Windows\" couldn't be turned on. The error is from Windows. Shown in \"Couldn't update: {error}\", so without a period",
                values: { error: error.as_str() },
            ),
            Self::Remove(error) => format_message!(
                intl,
                id: "settings.run-on-start.error.remove",
                default_message: "Couldn't remove the app from the startup programs: {error}",
                description: "Why \"Start with Windows\" couldn't be turned off. The error is from Windows. Shown in \"Couldn't update: {error}\", so without a period",
                values: { error: error.as_str() },
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Settings,
    Logs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Tells notices apart, so an old one's timer doesn't dismiss a newer one
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    pub error: bool,
    /// A file the notice can show in its folder
    pub file: Option<PathBuf>,
    pub until: Instant,
}

/// Which file dialog to ask with
#[derive(Clone, Copy, Debug)]
enum Dialog {
    Open,
    Save,
}

/// Where getting an account's data stands, which is what the window leads with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Nobody logged in yet
    Waiting,
    /// An account logged in, its data is still coming in
    Reading { uid: u32 },
    /// The account's data is complete and can be exported
    Ready { uid: u32, inventory: Inventory },
}

impl Ui {
    /// Starts in English. [`Ui::follow_language`] applies the language setting
    pub fn new(settings: Settings) -> Self {
        Self {
            intl: i18n::for_language("en"),
            screen: Screen::Main,
            art: None,
            capture: Capture::default(),
            accounts: Vec::new(),
            selected: None,
            sync: LiveSync::Starting,
            update: Update::Idle,
            update_dismissed: false,
            port: PortField {
                edit: TextEdit::new(settings.ws_port.to_string()),
                pending: None,
                error: None,
            },
            background: Background::new(settings.background_color.as_deref()),
            settings,
            run_on_start_error: None,
            panel: None,
            language_open: false,
            notice: None,
            log_level: LevelFilter::INFO,
            log_tail: Vec::new(),
            reading_file: false,
            needs_admin: false,
            has_tray: false,
            updates_supported: false,
            #[cfg(target_os = "linux")]
            restart: None,
            services: None,
            warps: Warps::default(),
            visible: true,
            hidden_since: None,
        }
    }

    pub fn stage(&self) -> Stage {
        match self.selected_account() {
            None => Stage::Waiting,
            Some(Account {
                uid,
                inventory: Some(inventory),
            }) => Stage::Ready {
                uid: *uid,
                inventory: *inventory,
            },
            Some(account) => Stage::Reading { uid: account.uid },
        }
    }

    pub fn selected_account(&self) -> Option<&Account> {
        self.accounts.iter().find(|a| Some(a.uid) == self.selected)
    }

    /// Changes the settings and saves them if that changed them
    pub fn settings_mut(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        if let Some(services) = &self.services {
            services.save_settings(&self.settings);
        }
    }

    /// Switches to the language selected in the settings, or the system's if none is
    pub fn follow_language(&mut self) {
        self.intl = self.settings.language().map_or_else(i18n::for_system, i18n::for_language);
        labels::translate(&self.intl);
        if let Some(tray) = self.services.as_mut().and_then(|services| services.tray.as_mut()) {
            tray.write_menu(&self.intl);
        }
    }

    /// Puts up a notice that something went wrong
    pub fn notify_error(&mut self, title: impl Into<String>, detail: impl Into<String>, tx: &mut Tx) {
        self.notify(title.into(), Some(detail.into()), true, None, tx);
    }

    /// Puts up a notice that something was done
    pub fn notify_info(&mut self, title: impl Into<String>, detail: impl Into<String>, tx: &mut Tx) {
        self.notify(title.into(), Some(detail.into()), false, None, tx);
    }

    /// Puts up a notice that a file was saved at `path`, which it can show in its folder
    pub fn notify_saved(&mut self, title: impl Into<String>, path: PathBuf, tx: &mut Tx) {
        self.notify(title.into(), Some(services::file_name(&path)), false, Some(path), tx);
    }

    fn notify(&mut self, title: String, detail: Option<String>, error: bool, file: Option<PathBuf>, tx: &mut Tx) {
        let id = self.notice.as_ref().map_or(0, |n| n.id + 1);
        self.notice = Some(Notice {
            id,
            title,
            detail,
            error,
            file,
            until: Instant::now() + NOTICE_TTL,
        });
        tx.wake_after(NOTICE_TTL);
    }

    /// Drops what has timed out. True when that changed anything
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self.notice.as_ref().is_some_and(|n| n.until <= now) {
            self.notice = None;
            changed = true;
        }
        // A picked ticket's shine has swept: it goes, so nothing of it lingers at rest
        if self.warps.picked.is_some_and(|(_, at)| now.duration_since(at) >= SHINE_FOR) {
            self.warps.picked = None;
            changed = true;
        }
        if self
            .capture
            .error
            .as_ref()
            .is_some_and(|e| now.duration_since(e.at) >= CAPTURE_ERROR_TTL)
        {
            self.capture.error = None;
            changed = true;
        }
        if self.hidden_since.is_some_and(|at| now.duration_since(at) >= HIDDEN_ART_FOR) {
            self.hidden_since = None;
            self.warps.art_pools.clear();
            if let Some(art) = &self.art {
                art.release(|_| false);
            }
        }
        changed
    }

    // Capture

    pub fn traffic_seen(&mut self) {
        self.capture.traffic = true;
        self.capture.error = None;
    }

    pub fn capture_failed(&mut self, cause: Arc<crate::capture::CaptureError>, tx: &mut Tx) {
        self.capture.traffic = false;
        self.capture.error = Some(CaptureError { cause, at: Instant::now() });
        tx.wake_after(CAPTURE_ERROR_TTL);
    }

    /// Applies what the capture session made of a packet. True when that changed anything
    pub fn session_event(&mut self, event: &SessionEvent) -> bool {
        let capture = &mut self.capture;
        let before = (capture.connected, capture.stalled, capture.unsupported);
        match event {
            SessionEvent::ConnectionEstablished => {
                capture.connected = true;
                // A new login gets a new chance at decrypting, in case the game was updated in between
                capture.unsupported = false;
            }
            SessionEvent::Disconnected => capture.connected = false,
            SessionEvent::PacketsDecoded(n) if *n > 0 => capture.connected = true,
            SessionEvent::DecryptionKeyMissing => capture.unsupported = true,
            SessionEvent::Stalled => capture.stalled = true,
            SessionEvent::Recovered => capture.stalled = false,
            // Captures are handed on where they arrive, see `forward_worker`
            SessionEvent::PacketsDecoded(_) | SessionEvent::LoginFinished | SessionEvent::DecodeError | SessionEvent::Capture(_) => {}
        }
        before != (capture.connected, capture.stalled, capture.unsupported)
    }

    // Accounts

    /// An account logged in, for the first time or again. Logging in again starts its data over
    pub fn account_logged_in(&mut self, uid: u32) {
        match self.accounts.iter_mut().find(|a| a.uid == uid) {
            Some(account) => account.inventory = None,
            None => self.accounts.push(Account { uid, inventory: None }),
        }
        // Whoever logged in last is who the user is looking at in the game, on the warp screen too
        self.warps.viewing = None;
        self.select(uid);
        self.refill_import_uid();
    }

    /// True when that changed anything
    pub fn inventory_changed(&mut self, uid: u32, inventory: Inventory) -> bool {
        let Some(account) = self.accounts.iter_mut().find(|a| a.uid == uid) else {
            return false;
        };
        let changed = account.inventory != Some(inventory);
        account.inventory = Some(inventory);
        changed
    }

    pub fn select(&mut self, uid: u32) {
        self.selected = Some(uid);
        if let Some(services) = &self.services {
            services.select_account(uid);
        }
        self.warp_command(WarpCommand::Show(uid));
    }

    // Warps

    /// The account the warp tracker shows: the one picked on the warp screen, the selected one, or
    /// the one with the latest warps
    pub fn warps_uid(&self) -> Option<u32> {
        self.warps
            .viewing
            .or(self.selected)
            .or_else(|| self.warps.accounts.first().copied())
    }

    /// What the warp tracker shows. Without an account, the banners shown with no warps
    pub fn warps_summary(&self) -> Option<&Summary> {
        self.warps.summaries.get(&self.warps_uid().unwrap_or(NO_ACCOUNT))
    }

    /// The accounts the warp screen can switch between and import into: those with warps kept, and
    /// those logged in this run
    pub fn warp_accounts(&self) -> Vec<u32> {
        let mut uids = self.warps.accounts.clone();
        for uid in self.accounts.iter().map(|a| a.uid) {
            if !uids.contains(&uid) {
                uids.push(uid);
            }
        }
        uids
    }

    /// Shows `uid`'s warps on the warp screen
    pub fn view_warps_of(&mut self, uid: u32) {
        self.warps.viewing = Some(uid);
        self.warps.switcher_open = false;
        if !self.warps.summaries.contains_key(&uid) {
            self.warp_command(WarpCommand::Show(uid));
        }
        self.refill_import_uid();
        self.preload_warp_art();
    }

    /// The account imports go into, as typed
    pub fn import_target(&self) -> Option<u32> {
        parse_uid(&self.warps.import_uid.text)
    }

    /// Fills the import's UID in with the account shown, unless the user typed another
    pub fn refill_import_uid(&mut self) {
        let shown = self.warps_uid();
        let text = self.warps.import_uid.text.trim().to_string();
        let typed = parse_uid(&text);
        // The account typed in is shown now (it was imported into): the field follows it again
        if typed.is_some() && typed == shown {
            self.warps.import_uid_for = shown;
            return;
        }
        let untouched = text.is_empty() || typed.is_some_and(|uid| Some(uid) == self.warps.import_uid_for);
        if untouched && shown != self.warps.import_uid_for {
            self.warps
                .import_uid
                .replace_text(shown.map_or(String::new(), |uid| uid.to_string()));
            self.warps.import_uid_for = shown;
        }
    }

    /// The chevron of the import's UID: closes the list of accounts under it, with the field
    /// still focused, or focuses the field with it open
    pub fn toggle_import_list(&mut self) {
        match self.warps.import_list {
            Some(_) => self.warps.import_list = None,
            None => {
                self.warps.import_list = Some(None);
                self.warps.import_uid.focused = true;
            }
        }
    }

    /// Fills the import's UID in with an account from its list
    pub fn pick_import_uid(&mut self, uid: u32) {
        self.warps.import_uid.replace_text(uid.to_string());
        self.warps.import_list = None;
    }

    /// The keys of the import's UID field: the arrows move through the list of accounts under it,
    /// Enter picks the one highlighted, and Escape closes it. True when the key was used
    pub fn import_uid_key(&mut self, key: &rune::Key) -> bool {
        let count = self.warp_accounts().len();
        match (key, self.warps.import_list) {
            (rune::Key::Down, None) if count > 0 => self.warps.import_list = Some(Some(0)),
            (rune::Key::Down | rune::Key::Up, Some(active)) if count > 0 => {
                let next = match (key, active) {
                    (rune::Key::Down, Some(i)) => (i + 1) % count,
                    (rune::Key::Down, None) => 0,
                    (_, Some(i)) => (i + count - 1) % count,
                    (_, None) => count - 1,
                };
                self.warps.import_list = Some(Some(next));
            }
            (rune::Key::Enter, Some(Some(i))) => match self.warp_accounts().get(i) {
                Some(&uid) => self.pick_import_uid(uid),
                None => return false,
            },
            (rune::Key::Escape, Some(_)) => self.warps.import_list = None,
            _ => return false,
        }
        true
    }

    /// Opens the sheet that corrects the pity at the pull in `row`, or how its 50/50 went
    pub fn edit_pull(&mut self, pool: Pool, row: i64) {
        let Some(stats) = self.warps_summary().and_then(|summary| summary.pool(pool)) else {
            return;
        };
        // A 5 star older than the latest pulls is among the 5 stars
        let found = stats
            .recent
            .iter()
            .find(|r| r.pull.row == Some(row))
            .map(|r| (r.pull.item_id, r.pull.rarity, r.pity, r.outcome, r.correction.clone()))
            .or_else(|| {
                let five = stats.fives.iter().find(|f| f.row == Some(row))?;
                Some((five.item_id, 5, five.pity, five.outcome, five.correction.clone()))
            });
        let Some((item_id, rarity, pity, outcome, existing)) = found else {
            return;
        };
        let name = self
            .warps_summary()
            .map_or_else(String::new, |summary| summary.name(item_id, &self.intl));
        let (pity5, pity4) = if rarity == 4 { (0, pity) } else { (pity, 0) };
        self.warps.editing = Some(Editing {
            pool,
            anchor: row,
            place: Place::At,
            subject: name,
            rarity,
            rate_up: pool.has_rate_up() && matches!(rarity, 4 | 5),
            outcome: existing.as_ref().and_then(|c| c.outcome),
            existing,
            shown: (pity5, pity4, None, outcome),
            pity5: TextEdit::new(pity.to_string()),
            pity4: TextEdit::new(""),
            guarantee5: None,
        });
    }

    /// Opens the sheet that sets the pity now: after the latest pull, or before the first when
    /// `carried_in`, for what came before the history
    pub fn edit_counters(&mut self, pool: Pool, carried_in: bool) {
        let Some(stats) = self.warps_summary().and_then(|summary| summary.pool(pool)) else {
            return;
        };
        let latest = stats.recent.first().and_then(|r| r.pull.row);
        let anchor = latest.filter(|_| !carried_in).unwrap_or(POOL_START);
        let existing = match anchor {
            POOL_START => stats.carried_in.clone(),
            _ => stats.recent.first().and_then(|r| r.set_after.clone()),
        };
        let shown = if anchor == POOL_START {
            let carried = existing.clone().unwrap_or_default();
            (
                carried.pity5.unwrap_or(0),
                carried.pity4.unwrap_or(0),
                carried.guarantee5,
                Outcome::None,
            )
        } else {
            (stats.pity5, stats.pity4, stats.guarantee5, Outcome::None)
        };
        self.warps.editing = Some(Editing {
            pool,
            anchor,
            place: Place::After,
            subject: String::new(),
            rarity: 0,
            rate_up: pool.has_rate_up(),
            guarantee5: existing.as_ref().and_then(|c| c.guarantee5).or(shown.2),
            existing,
            pity5: TextEdit::new(shown.0.to_string()),
            pity4: TextEdit::new(shown.1.to_string()),
            shown,
            outcome: None,
        });
    }

    /// Keeps the correction the sheet makes
    pub fn save_correction(&mut self) {
        let (Some(editing), Some(uid)) = (&self.warps.editing, self.warps_uid()) else {
            return;
        };
        let Ok(correction) = editing.correction() else {
            return;
        };
        let (pool, anchor, place) = (editing.pool, editing.anchor, editing.place);
        self.warps.editing = None;
        self.correct(uid, pool, anchor, place, correction);
    }

    /// Removes a correction: the one the sheet is for, or `at`'s
    pub fn remove_correction(&mut self, at: Option<(Pool, i64, Place)>) {
        let Some(uid) = self.warps_uid() else { return };
        let target = at.or_else(|| self.warps.editing.as_ref().map(|e| (e.pool, e.anchor, e.place)));
        self.warps.editing = None;
        if let Some((pool, anchor, place)) = target {
            self.correct(uid, pool, anchor, place, Correction::default());
        }
    }

    fn correct(&mut self, uid: u32, pool: Pool, anchor: i64, place: Place, correction: Correction) {
        self.warp_command(WarpCommand::Correct {
            uid,
            pool,
            anchor,
            place,
            correction,
        });
    }

    /// What the account the warp tracker shows has to warp with, when it logged in this run
    pub fn warp_funds(&self) -> Option<Funds> {
        let uid = self.warps_uid()?;
        let account = self.accounts.iter().find(|a| a.uid == uid)?;
        Some(account.inventory?.funds)
    }

    pub fn open_warps(&mut self) {
        self.screen = Screen::Warps;
        self.panel = None;
        self.warps.page = WarpPage::Banner;
        if let Some(pool) = self.warps_summary().and_then(opening_pool) {
            self.warps.pool = pool;
        }
        self.preload_warp_art();
    }

    /// What the account the warp screen shows owns, when it logged in this run
    pub fn warp_roster(&self) -> Option<&Roster> {
        self.warps.rosters.get(&self.warps_uid()?)
    }

    pub fn roster_changed(&mut self, uid: u32, roster: Roster) -> bool {
        if self.warps.rosters.get(&uid) == Some(&roster) {
            return false;
        }
        self.warps.rosters.insert(uid, roster);
        true
    }

    pub fn close_warps(&mut self) {
        self.screen = Screen::Main;
        self.warps.funds_open = false;
        // What it opens on next, which may not be the warp it showed
        self.preload_warp_art();
    }

    /// Hands art that arrived to Rune. True when there was any
    pub fn art_ready(&mut self) -> bool {
        let arrived = self.art.as_ref().is_some_and(|art| art.take_done());
        if arrived {
            // The banner art's manifest may be what arrived, which says where the tickets are
            self.preload_warp_art();
        }
        arrived
    }

    /// Has the art the warp screen shows ready ahead, as soon as the warps and the banner art's
    /// manifest are in, in [`warp_art`]'s order. While the window is on screen, what the screen
    /// opens on is held, so it opens with its art in place, and on the screen so is the warp it
    /// shows and those pointed at on the rail. Everything else is only fetched into the cache
    /// folder, which it reads from in a moment when it's wanted. Asking for art that's here or on
    /// its way is free, so this runs again whenever something arrives
    pub fn preload_warp_art(&self) {
        let Some((art, tiers)) = self.warp_art_tiers() else { return };
        if self.visible {
            for wanted in &tiers.now {
                let _ = art.get(*wanted);
            }
        }
        let ahead = if self.visible { &[][..] } else { &tiers.now[..] };
        for wanted in ahead.iter().chain(&tiers.later) {
            art.warm(*wanted);
        }
    }

    /// Lets go of the warp screen's art the window doesn't need, when it rests (`App::on_rest`):
    /// on the warp screen nothing, since what isn't on screen there is a click away; elsewhere all
    /// but what the screen opens on
    /// Off screen it waits for [`HIDDEN_ART_FOR`] instead, so the window comes back as it was
    pub fn rest_warp_art(&mut self) {
        if self.screen == Screen::Warps || !self.visible {
            return;
        }
        self.warps.art_pools.clear();
        let Some((art, tiers)) = self.warp_art_tiers() else { return };
        let keep: std::collections::HashSet<_> = tiers.now.into_iter().collect();
        art.release(|wanted| keep.contains(wanted));
    }

    /// The window came on screen or went off it. Off it, the warp screen's art is let go of after
    /// [`HIDDEN_ART_FOR`]; back on, it loads again
    pub fn window_visible(&mut self, visible: bool, tx: &mut Tx) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        if visible {
            self.hidden_since = None;
            self.preload_warp_art();
        } else {
            self.hidden_since = Some(Instant::now());
            tx.wake_after(HIDDEN_ART_FOR);
        }
    }

    /// The pointer is on a warp's ticket on the rail: its art loads, to show at once if it's picked
    pub fn point_at_warp(&mut self, pool: Pool) {
        if pool != self.warps.pool && !self.warps.art_pools.contains(&pool) {
            self.warps.art_pools.push(pool);
            self.preload_warp_art();
        }
    }

    /// The art cache, and the warp screen's art in what's held and what's only fetched ahead
    fn warp_art_tiers(&self) -> Option<(&super::art::ArtCache, WarpArt)> {
        use super::art::{Art, CardPiece, Layer};
        let (Some(art), Some(summary)) = (self.art.as_ref(), self.warps_summary()) else {
            return None;
        };
        // The warp it shows when it's open, else the one it will open on
        let mut held = match self.screen {
            Screen::Warps => vec![self.warps.pool],
            _ => vec![opening_pool(summary).unwrap_or(self.warps.pool)],
        };
        if self.screen == Screen::Warps {
            held.extend(self.warps.art_pools.iter().copied());
        }
        let place = |item: u32| {
            let light_cone = art.card(item).is_some();
            let (mut order, placed) = art
                .with_banner(item, |banner| {
                    let pattern = banner.surface.as_ref().is_some_and(|s| s.pattern.is_some());
                    // A light cone's banner has only the backdrop and the card's shadow
                    let layers: &[Layer] = if banner.placed() {
                        &[Layer::Backdrop, Layer::Back, Layer::Back2, Layer::Main, Layer::Front, Layer::Front2]
                    } else if light_cone {
                        &[Layer::Backdrop, Layer::Front]
                    } else {
                        &[Layer::Backdrop]
                    };
                    let layers = layers.iter().filter(|&&layer| banner.layer(layer).is_some());
                    let order: Vec<Art> = pattern
                        .then_some(Art::Pattern(item))
                        .into_iter()
                        .chain(layers.map(|&layer| Art::Layer(item, layer)))
                        .collect();
                    (order, banner.placed())
                })
                .unwrap_or_default();
            if light_cone || !placed {
                order.push(Art::Portrait(item));
            }
            if light_cone {
                order.extend([CardPiece::Shadow, CardPiece::Back, CardPiece::Front].map(Art::Card));
            }
            order
        };
        Some((art, warp_art(summary, &held, place)))
    }

    fn warp_command(&self, command: WarpCommand) -> Option<crate::warps::service::Job> {
        Some(self.services.as_ref()?.warp_command(command))
    }

    /// What a command is doing, `None` once it's done. Only the command the busy state is for
    /// ends it or says what it's doing: one queued ahead of it ending doesn't
    fn warp_busy(&mut self, job: crate::warps::service::Job, what: Option<Progress>) {
        if self.warps.busy_job.is_none_or(|current| current == job) {
            self.warps.busy_job = what.is_some().then_some(job);
            self.warps.busy = what;
        }
    }

    /// Shows `what` as busy until the command it's for says it's done
    fn warp_command_busy(&mut self, command: WarpCommand, what: Progress) {
        self.warps.busy = Some(what);
        self.warps.busy_job = self.warp_command(command);
    }

    /// Takes what the warp database reports
    pub fn warp_update(&mut self, update: WarpUpdate, tx: &mut Tx) {
        // What the warp database reports changes what's shown: let it come in on its transitions,
        // which Rune skips for changes no input caused
        if matches!(update, WarpUpdate::Summary(_) | WarpUpdate::Accounts(_)) {
            tx.animated();
        }
        match update {
            WarpUpdate::Unavailable(error) => self.warps.unavailable = Some(error),
            WarpUpdate::Accounts(accounts) => {
                self.warps.accounts = accounts;
                let uid = self.warps_uid().unwrap_or(NO_ACCOUNT);
                if !self.warps.summaries.contains_key(&uid) {
                    self.warp_command(WarpCommand::Show(uid));
                }
                self.refill_import_uid();
            }
            WarpUpdate::Summary(summary) => {
                // An account found without one shown (from a link, or the game's cache) is shown
                if self.warps_uid().is_none() && summary.uid != NO_ACCOUNT {
                    self.warps.viewing = Some(summary.uid);
                    self.refill_import_uid();
                }
                // A pool the account never pulled on drops out of the tabs
                if summary.uid == self.warps_uid().unwrap_or(summary.uid) && summary.pool(self.warps.pool).is_none() {
                    self.warps.pool = Pool::Character;
                }
                self.warps.summaries.insert(summary.uid, *summary);
                self.preload_warp_art();
            }
            // What was imported is shown, whichever account was before
            WarpUpdate::Imported(uid) => self.view_warps_of(uid),
            WarpUpdate::Busy { job, what } => self.warp_busy(job, what),
            WarpUpdate::Notice(notice) => {
                let (title, detail) = (notice.title(&self.intl), notice.detail(&self.intl));
                self.notify(title, detail, notice.tone().is_error(), None, tx);
            }
            WarpUpdate::ChooseProfile { path, uid, profiles } => {
                self.warps.choose = Some(ProfilePick { path, uid, profiles });
                // The pick is on the warp screen's import and export page, under where backups are imported
                self.screen = Screen::Warps;
                self.warps.page = WarpPage::ImportExport;
            }
        }
    }

    pub fn sync_warps(&mut self) {
        if let Some(uid) = self.warps_uid() {
            self.warp_command_busy(WarpCommand::Sync(uid), Progress::Syncing);
        }
    }

    pub fn find_cached_key(&mut self) {
        self.warp_command_busy(WarpCommand::FindCachedKey, Progress::FindingKey);
    }

    pub fn use_history_link(&mut self) {
        let link = self.warps.link_edit.text.trim().to_string();
        if link.is_empty() {
            return;
        }
        self.warps.link_edit.replace_text("");
        self.warp_command_busy(WarpCommand::UseLink(link), Progress::CheckingLink);
    }

    /// Asks for a Star Rail Station backup, then imports it into the account typed in to import into
    pub fn import_srs(&mut self, tx: &mut Tx) {
        let title = format_message!(
            &self.intl,
            id: "dialog.import-srs",
            default_message: "Import a Star Rail Station backup",
            description: "Title of the system's dialog for opening a file. Star Rail Station is a website that keeps warp histories, and the backup is a file saved from it",
        );
        let files = format_message!(
            &self.intl,
            id: "dialog.files.srs",
            default_message: "Star Rail Station backups",
            description: "A file type, in the list of file types of the system's dialog for opening a file. Star Rail Station is a website that keeps warp histories",
        );
        let options = |_| {
            FileDialogOptions {
                title,
                ..Default::default()
            }
            .filter(files, &["dat"])
        };
        self.warp_file(tx, Dialog::Open, options, |s, path, uid| {
            s.warps.choose = None;
            s.warp_command(WarpCommand::ImportSrs { path, uid, profile: None });
        });
    }

    /// Asks where to save the warp history of the account the tracker shows, as CSV, then writes it
    pub fn export_warps_csv(&mut self, tx: &mut Tx) {
        let title = format_message!(
            &self.intl,
            id: "dialog.export-warps",
            default_message: "Export the warp history",
            description: "Title of the system's dialog for saving a CSV file with every warp the account made",
        );
        let files = csv_files(&self.intl);
        let options = |uid| {
            FileDialogOptions {
                title,
                file_name: Some(
                    jiff::ZonedDateTime::now()
                        .strftime(&format!("warps-{uid}-%Y-%m-%d.csv"))
                        .to_string(),
                ),
                ..Default::default()
            }
            .filter(files, &["csv"])
        };
        self.warp_file(tx, Dialog::Save, options, |s, path, uid| {
            s.warp_command(WarpCommand::ExportCsv { path, uid });
        });
    }

    /// Asks for a CSV of warps, as the export writes them, then imports it into the account typed
    /// in to import into
    pub fn import_warps_csv(&mut self, tx: &mut Tx) {
        let title = format_message!(
            &self.intl,
            id: "dialog.import-warps",
            default_message: "Import a warp history",
            description: "Title of the system's dialog for opening a CSV file with a list of warps",
        );
        let files = csv_files(&self.intl);
        let options = |_| {
            FileDialogOptions {
                title,
                ..Default::default()
            }
            .filter(files, &["csv"])
        };
        self.warp_file(tx, Dialog::Open, options, |s, path, uid| {
            s.warp_command(WarpCommand::ImportCsv { path, uid });
        });
    }

    /// Asks for a file, in the dialog `options` makes for the account, then hands `then` the path
    /// picked and the account: for an import the one typed in to import into, for an export the
    /// one the tracker shows
    fn warp_file(
        &mut self,
        tx: &mut Tx,
        dialog: Dialog,
        options: impl FnOnce(u32) -> FileDialogOptions,
        then: impl FnOnce(&mut Ui, PathBuf, u32) + 'static,
    ) {
        let uid = match dialog {
            Dialog::Open => self.import_target(),
            Dialog::Save => self.warps_uid(),
        };
        let Some(uid) = uid else {
            return;
        };
        let options = options(uid);
        let answered = move |s: &mut Ui, result, tx: &mut Tx| {
            if let Some(path) = s.dialog_path(result, tx) {
                then(s, path, uid);
            }
        };
        match dialog {
            Dialog::Open => tx.open_file(options, answered),
            Dialog::Save => tx.save_file(options, answered),
        }
    }

    pub fn choose_profile(&mut self, key: Option<String>) {
        let Some(pick) = self.warps.choose.take() else {
            return;
        };
        if let Some(key) = key {
            self.warp_command(WarpCommand::ImportSrs {
                path: pick.path,
                uid: pick.uid,
                profile: Some(key),
            });
        }
    }

    // Live sync

    /// The server is now running on `port`
    pub fn sync_opened(&mut self, port: u16) {
        self.sync = LiveSync::Running { port, clients: 0 };
        self.port.error = None;
        // Only a port the server could open is saved. 0 stays 0, it asks for any free port every time
        if let Some(requested) = self.port.pending.take()
            && (requested == 0 || requested == port)
        {
            self.settings_mut(|s| s.ws_port = requested);
        }
    }

    pub fn sync_failed(&mut self, error: ServerError) {
        // A server that was already running keeps running on its old port
        if !matches!(self.sync, LiveSync::Running { .. }) {
            self.sync = LiveSync::Failed(error.clone());
        }
        if self.port.pending.take().is_some() || matches!(self.sync, LiveSync::Failed(_)) {
            self.port.error = Some(PortError::Server(error));
        }
    }

    pub fn sync_clients(&mut self, count: usize) {
        if let LiveSync::Running { clients, .. } = &mut self.sync {
            *clients = count;
        }
    }

    /// Moves the server to the port typed into the settings panel
    pub fn apply_port(&mut self) {
        let text = self.port.edit.text.trim();
        let Ok(port) = text.parse::<u16>() else {
            self.port.error = Some(PortError::NotAPort(text.to_string()));
            return;
        };
        if matches!(self.sync, LiveSync::Running { port: running, .. } if running == port) {
            self.port.error = None;
            return;
        }
        self.port.error = None;
        self.port.pending = Some(port);
        if let Some(services) = &self.services {
            services.open_port(port);
        }
    }

    pub fn port_edited(&self) -> bool {
        match self.sync {
            LiveSync::Running { port, .. } => self.port.edit.text.trim() != port.to_string(),
            _ => true,
        }
    }

    // Updates

    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    pub fn update_checked(&mut self, result: Result<Option<NewVersion>, String>) {
        self.update = match result {
            Ok(Some(new)) => Update::Available(new),
            Ok(None) => Update::UpToDate,
            Err(error) => Update::Failed(UpdateError::Other(error)),
        };
        if matches!(self.update, Update::Available(NewVersion { installable: true, .. })) && self.settings.always_update {
            self.install_update();
        }
    }

    /// Quits, and starts what's in the app's place now
    #[cfg(target_os = "linux")]
    fn restart(&mut self, why: crate::exe::Restart, tx: &mut Tx) {
        self.restart = Some(why);
        tx.quit();
    }

    /// Takes in what came of installing `new`
    #[cfg(target_os = "linux")]
    pub fn update_answered(&mut self, mut new: NewVersion, answer: crate::rights::Answer, tx: &mut Tx) {
        use crate::rights::Answer;

        match answer {
            Answer::Allowed => return self.restart(crate::exe::Restart::Updated, tx),
            Answer::Dismissed => {}
            // It's likely to fail the next time too, which leaves the download page
            Answer::Failed(_) => {
                new.installable = false;
                self.update_dismissed = false;
                let title = format_message!(
                    self.intl,
                    id: "notice.update-failed.title",
                    default_message: "Couldn't update",
                    description: "Title of a notice: installing a new version of this app didn't work",
                );
                let detail = format_message!(
                    self.intl,
                    id: "notice.update-failed.detail",
                    default_message: "Download the new version instead.",
                    description: "Under \"Couldn't update\". There's a button \"Download\" in the window, which opens the page to download the app from",
                );
                self.notify_error(title, detail, tx);
            }
        }
        self.update = Update::Available(new);
        self.reopen_sync();
    }

    /// Asks for a password to allow capturing, and restarts once it's allowed
    #[cfg(target_os = "linux")]
    pub fn allow_capture(&mut self) {
        if let Some(services) = &self.services {
            self.capture.allow = Allow::Asking;
            services.allow_capture();
        }
    }

    /// Takes in what came of [`Ui::allow_capture`]
    #[cfg(target_os = "linux")]
    pub fn capture_answered(&mut self, answer: crate::rights::Answer, tx: &mut Tx) {
        use crate::rights::Answer;

        match answer {
            Answer::Allowed => self.restart(crate::exe::Restart::Allowed, tx),
            Answer::Dismissed => self.capture.allow = Allow::Button,
            // It won't work the next time either, which leaves the command
            Answer::Failed(_) => {
                self.capture.allow = Allow::Command;
                let title = format_message!(
                    self.intl,
                    id: "notice.allow-capture-failed.title",
                    default_message: "Couldn't allow capture",
                    description: "Title of a notice, after the button \"Allow capture\" didn't work. Capture is reading the game's network traffic",
                );
                let detail = format_message!(
                    self.intl,
                    id: "notice.allow-capture-failed.detail",
                    default_message: "Run the command in a terminal instead.",
                    description: "Under \"Couldn't allow capture\". The command is shown in the window, and does the same as the button that didn't work",
                );
                self.notify_error(title, detail, tx);
            }
        }
    }

    pub fn check_for_update(&mut self) {
        if let Some(services) = &self.services
            && self.updates_supported
        {
            self.update = Update::Checking;
            services.check_for_update();
        }
    }

    pub fn install_update(&mut self) {
        if self.services.is_none() {
            return;
        }
        let Update::Available(new) = std::mem::replace(&mut self.update, Update::Installing) else {
            return;
        };
        // The new version opens the server again, and it can't while this one holds the port
        self.close_sync();
        if let Some(services) = &self.services {
            services.install_update(new);
        }
    }

    /// The update didn't install, so this version carries on
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn update_failed(&mut self, error: UpdateError) {
        self.update = Update::Failed(error);
        self.reopen_sync();
    }

    /// Lets go of the live sync port, for another instance to open
    pub fn close_sync(&mut self) {
        self.sync = LiveSync::Closed;
        if let Some(services) = &self.services {
            services.close_port();
        }
    }

    /// Opens live sync again after [`close_sync`](Self::close_sync), when this instance goes on
    pub fn reopen_sync(&mut self) {
        self.sync = LiveSync::Starting;
        if let Some(services) = &self.services {
            services.open_port(self.settings.ws_port);
        }
    }

    // Files

    /// Asks where to save the selected account's export, then saves it there
    pub fn save_export(&mut self, tx: &mut Tx) {
        let Stage::Ready { uid, .. } = self.stage() else {
            return;
        };
        tx.save_file(services::export_dialog(&self.intl), move |s: &mut Ui, result, tx| {
            if let Some(path) = s.dialog_path(result, tx)
                && let Some(services) = &s.services
            {
                services.save_export(uid, path);
            }
        });
    }

    pub fn open_capture_file(&mut self, tx: &mut Tx) {
        tx.open_file(services::capture_file_dialog(&self.intl), |s: &mut Ui, result, tx| {
            if let Some(path) = s.dialog_path(result, tx)
                && let Some(services) = &s.services
            {
                s.reading_file = true;
                services.read_capture_file(path);
            }
        });
    }

    /// A capture file was read, `export` is the account found in it
    pub fn capture_file_read(&mut self, export: Option<Box<Export>>, tx: &mut Tx) {
        self.reading_file = false;
        let Some(export) = export else {
            let title = format_message!(
                &self.intl,
                id: "file.no-account.title",
                default_message: "No account found in that file",
                description: "Title of a notification, after the user opened a capture file, a recording of network traffic. The account is a game account",
            );
            let detail = format_message!(
                &self.intl,
                id: "file.no-account.detail",
                default_message: "No complete login found. Start capturing before logging in.",
                description: "Under \"No account found in that file\" in a notification. The file is a recording of network traffic, and has to include the whole login to the game. \"Capturing\" is recording the traffic",
            );
            self.notify_error(title, detail, tx);
            return;
        };
        tx.save_file(services::export_dialog(&self.intl), move |s: &mut Ui, result, tx| {
            if let Some(path) = s.dialog_path(result, tx)
                && let Some(services) = &s.services
            {
                services.save_file_export(*export, path);
            }
        });
    }

    pub fn save_logs(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: format_message!(
                &self.intl,
                id: "dialog.save-logs",
                default_message: "Save logs",
                description: "Title of the system's dialog for saving a file. \"Save\" is an instruction",
            ),
            file_name: Some("reliquary-archiver-log.txt".into()),
            ..Default::default()
        };
        tx.save_file(options, |s: &mut Ui, result, tx| {
            if let Some(path) = s.dialog_path(result, tx)
                && let Some(services) = &s.services
            {
                services.save_logs(path);
            }
        });
    }

    /// The path a file dialog was answered with, if it wasn't canceled
    fn dialog_path(&mut self, result: FileDialogResult, tx: &mut Tx) -> Option<PathBuf> {
        match result {
            Ok(path) => path,
            Err(e) => {
                let title = format_message!(
                    &self.intl,
                    id: "dialog.failed.title",
                    default_message: "Couldn't show the file dialog",
                    description: "Title of a notification. The system's dialog for opening or saving a file didn't appear, and the error from the system is under this",
                );
                self.notify_error(title, e.to_string(), tx);
                None
            }
        }
    }

    pub fn set_run_on_start(&mut self, enabled: bool) {
        let Some(services) = &self.services else {
            return;
        };
        match services.set_run_on_start(enabled) {
            Ok(()) => {
                self.run_on_start_error = None;
                self.settings_mut(|s| s.run_on_start = enabled);
            }
            Err(e) => self.run_on_start_error = Some(e),
        }
    }

    // Background

    pub fn choose_background(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: format_message!(
                &self.intl,
                id: "dialog.background",
                default_message: "Choose a background image",
                description: "Title of the system's dialog for opening a file. The image is shown behind the window's content",
            ),
            ..Default::default()
        }
        .filter(
            format_message!(
                &self.intl,
                id: "dialog.files.images",
                default_message: "Images",
                description: "A file type, in the list of file types of the system's dialog for opening a file",
            ),
            &BACKGROUND_EXTENSIONS,
        );
        tx.open_file(options, |s: &mut Ui, result, tx| {
            if let Some(path) = s.dialog_path(result, tx) {
                s.settings_mut(|settings| settings.background_image = path.to_string_lossy().into_owned());
                s.background.load(&s.settings.background_image);
            }
        });
    }

    pub fn remove_background(&mut self) {
        self.settings_mut(|s| s.background_image.clear());
        self.background.load(&self.settings.background_image);
    }

    pub fn set_image_fit(&mut self, fit: ImageFit) {
        self.settings_mut(|s| s.image_fit = fit);
    }

    /// Sets the point of the background image that matters. Whole percents, as the zoom and
    /// opacity are too, so dragging doesn't save a new file for every pixel moved
    pub fn set_background_anchor(&mut self, anchor: [f32; 2]) {
        let anchor = anchor.map(whole_percent);
        if anchor != self.settings.background_anchor {
            self.settings_mut(|s| s.background_anchor = anchor);
        }
    }

    /// Sets where in the window the image's point goes, in whole percents as the point is
    pub fn set_background_target(&mut self, target: Option<[f32; 2]>) {
        let target = target.map(|target| target.map(whole_percent));
        if target != self.settings.background_target {
            self.settings_mut(|s| s.background_target = target);
        }
    }

    /// Sets the image's point and where in the window it goes together, as they are: unrounded,
    /// so that the image stays exactly where they had it when the pin moves
    pub fn set_background_pin(&mut self, anchor: [f32; 2], target: Option<[f32; 2]>) {
        let anchor = anchor.map(|v| v.clamp(0.0, 1.0));
        let target = target.map(|target| target.map(|v| v.clamp(0.0, 1.0)));
        if anchor != self.settings.background_anchor || target != self.settings.background_target {
            self.settings_mut(|s| {
                s.background_anchor = anchor;
                s.background_target = target;
            });
        }
    }

    pub fn set_background_fill(&mut self, fill: BackgroundFill) {
        self.settings_mut(|s| s.background_fill = fill);
    }

    /// The color [`BackgroundFill::Color`] fills with: the one picked, else the image's darkest
    /// edge color, else the window's own
    pub fn background_color(&self, fallback: rune::Color) -> rune_kit::Hsv {
        self.background
            .hsv
            .or_else(|| self.settings.background_color.as_deref().and_then(rune_kit::Hsv::from_hex))
            .or_else(|| self.background.darkest_edge())
            .unwrap_or_else(|| rune_kit::Hsv::from_color(fallback))
    }

    /// Picks the color around `at` (0 to 1 across and down) of the background image for
    /// [`BackgroundFill::Color`], as the eyedropper does
    pub fn pick_background_color(&mut self, at: [f32; 2]) {
        let Some(hsv) = self.background.color_at(at) else {
            return;
        };
        self.set_background_color(hsv);
        rune_kit::ColorPicker::sync_hex(&mut self.background.hex, hsv);
    }

    /// Picks the color [`BackgroundFill::Color`] fills with
    pub fn set_background_color(&mut self, hsv: rune_kit::Hsv) {
        self.background.hsv = Some(hsv);
        let hex = hsv.hex();
        if self.settings.background_color.as_deref() != Some(hex.as_str()) {
            self.settings_mut(|s| s.background_color = Some(hex));
        }
    }

    /// Sets how far the background image zooms from its fit, in whole percents in its range
    pub fn set_background_zoom(&mut self, zoom: f32) {
        let [least, most] = background::ZOOM;
        let zoom = round_percent(zoom, least, most);
        if zoom != self.settings.background_zoom {
            self.settings_mut(|s| s.background_zoom = zoom);
        }
    }

    /// Sets how strongly the background image shows, in whole percents
    pub fn set_background_opacity(&mut self, opacity: f32) {
        let opacity = whole_percent(opacity);
        if opacity != self.settings.background_opacity {
            self.settings_mut(|s| s.background_opacity = opacity);
        }
    }

    // Panels

    pub fn toggle_panel(&mut self, panel: Panel) {
        self.panel = if self.panel == Some(panel) { None } else { Some(panel) };
        if self.panel == Some(Panel::Logs) {
            self.refresh_log_tail();
        }
        if self.panel == Some(Panel::Settings) {
            // The field starts from what is in use, not from whatever was left typed in it
            self.port.edit.replace_text(self.settings.ws_port.to_string());
            self.port.error = None;
        }
    }

    pub fn refresh_log_tail(&mut self) {
        let lines = crate::logging::lines();
        self.log_tail = lines[lines.len().saturating_sub(LOG_TAIL)..].to_vec();
    }

    pub fn set_log_level(&mut self, level: LevelFilter) {
        self.log_level = level;
        crate::logging::set_console_level(level);
    }
}

/// The warp the warp screen opens on: the one pulled on last. `None` with no pulls
/// A UID as typed: 9 or 10 digits
pub fn parse_uid(text: &str) -> Option<u32> {
    let text = text.trim();
    (matches!(text.len(), 9 | 10) && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn opening_pool(summary: &Summary) -> Option<Pool> {
    summary
        .pools
        .iter()
        .filter_map(|p| p.recent.first().map(|recent| (recent.pull.sort_key(), p.pool)))
        .max()
        .map(|(_, pool)| pool)
}

/// The art the warp screen shows, in the order it's best had, in what's held and what's only
/// fetched ahead
#[derive(Debug)]
struct WarpArt {
    /// Everything of the warps in `held`, first of all the one the screen opens on: its ticket and
    /// each of its banners', and each of their art (the layers, a light cone's card, or a portrait) and
    /// preview, since its pick switches between them. Then every warp's ticket, which the rail
    /// shows from the start, and the pass icons
    now: Vec<super::art::Art>,
    /// Every other warp's own art, and that of the other banners shown
    later: Vec<super::art::Art>,
}

/// The warp screen's art, held for the warps in `held` (see [`WarpArt`]). `place` tells what the
/// banner's place is drawn from with an item featured: its panel's motif, and its layers, its card
/// or its portrait
fn warp_art(summary: &Summary, held: &[Pool], place: impl Fn(u32) -> Vec<super::art::Art>) -> WarpArt {
    use super::art::{Art, Ticket};
    let push = |order: &mut Vec<Art>, art: Art| {
        if !order.contains(&art) {
            order.push(art);
        }
    };
    let ticket = |order: &mut Vec<Art>, ticket: Ticket| {
        for selected in [false, true] {
            push(order, Art::Ticket(ticket, selected));
        }
    };
    let shown = |order: &mut Vec<Art>, item: u32| {
        for art in place(item) {
            push(order, art);
        }
        push(order, Art::Preview(item));
    };
    // A warp's own: what its newest banner features, or its last 5 star
    let own = |pool: Pool| {
        summary
            .banners_of(pool)
            .next()
            .and_then(|banner| banner.fives.first().copied())
            .or_else(|| {
                summary
                    .pools
                    .iter()
                    .find(|s| s.pool == pool)?
                    .fives
                    .first()
                    .map(|five| five.item_id)
            })
    };
    let running = |pool: Pool| summary.banners_of(pool).flat_map(|banner| banner.fives.iter().copied());

    let mut now = Vec::new();
    for &pool in held {
        if let Some(own_ticket) = Ticket::of(summary, pool, None) {
            ticket(&mut now, own_ticket);
        }
        for item in running(pool) {
            ticket(&mut now, Ticket::Banner(item));
        }
        for item in own(pool).into_iter().chain(running(pool)) {
            shown(&mut now, item);
        }
    }
    for stats in &summary.pools {
        if let Some(own_ticket) = Ticket::of(summary, stats.pool, None) {
            ticket(&mut now, own_ticket);
        }
    }
    for item in summary.banners.iter().flat_map(|banner| banner.fives.iter().copied()) {
        ticket(&mut now, Ticket::Banner(item));
    }
    for funds in [
        item::PASS,
        item::SPECIAL_PASS,
        item::STELLAR_JADE,
        item::ONEIRIC_SHARD,
        item::UNDYING_STARLIGHT,
    ] {
        push(&mut now, Art::Item(funds));
    }

    let mut later = Vec::new();
    for item in summary.pools.iter().filter_map(|stats| own(stats.pool)) {
        shown(&mut later, item);
    }
    for item in summary.banners.iter().flat_map(|banner| banner.fives.iter().copied()) {
        shown(&mut later, item);
    }
    later.retain(|art| !now.contains(art));
    WarpArt { now, later }
}

/// `v` between `least` and `most`, to the nearest whole percent
fn round_percent(v: f32, least: f32, most: f32) -> f32 {
    (v.clamp(least, most) * 100.0).round() / 100.0
}

/// 0 to 1, to the nearest whole percent
fn whole_percent(v: f32) -> f32 {
    round_percent(v, 0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warp_it_opens_on_is_preloaded_first() {
        use super::super::art::{Art, Layer, Ticket};
        use crate::warps::service::PoolBanner;
        let banner = |pool, five| PoolBanner {
            gacha_id: 0,
            pool,
            fives: vec![five],
            fours: Vec::new(),
            begin: jiff::Timestamp::UNIX_EPOCH,
            end: None,
        };
        let summary = Summary {
            // Newest first: a light cone banner between the two character ones
            banners: vec![
                banner(Pool::Character, 1511),
                banner(Pool::LightCone, 23053),
                banner(Pool::Character, 1415),
            ],
            ..super::super::scenes::empty_summary()
        };
        // 1511's banner art is placed in layers; the others show portraits
        let place = |item| match item {
            1511 => vec![Art::Pattern(1511), Art::Layer(1511, Layer::Back), Art::Layer(1511, Layer::Main)],
            _ => vec![Art::Portrait(item)],
        };
        let art = warp_art(&summary, &[Pool::Character], place);
        let order: Vec<Art> = art.now.iter().chain(&art.later).copied().collect();
        let at = |art: Art| {
            order
                .iter()
                .position(|a| *a == art)
                .unwrap_or_else(|| panic!("{art:?} not asked for"))
        };
        // Every character banner's art and tickets before anything of the light cone warp's
        let last_character = [
            at(Art::Preview(1415)),
            at(Art::Portrait(1415)),
            at(Art::Ticket(Ticket::Banner(1415), true)),
            at(Art::Layer(1511, Layer::Main)),
        ];
        let first_light_cone = [at(Art::Ticket(Ticket::Banner(23053), false)), at(Art::Portrait(23053))];
        assert!(last_character.iter().max() < first_light_cone.iter().min(), "{order:?}");
        // The banner the warp opens on first of all, its tickets, then its art
        assert_eq!(order[..2], [
            Art::Ticket(Ticket::Banner(1511), false),
            Art::Ticket(Ticket::Banner(1511), true)
        ]);
        assert!(at(Art::Pattern(1511)) < at(Art::Layer(1511, Layer::Back)));
        // Nothing twice
        assert_eq!(order.iter().filter(|a| **a == Art::Preview(1511)).count(), 1);
        // Held: the warp it opens on, every ticket and what warps are bought with. The light cone
        // warp's art is only fetched ahead
        assert_eq!(art.now[art.now.len() - 5..art.now.len() - 3], [
            Art::Item(item::PASS),
            Art::Item(item::SPECIAL_PASS)
        ]);
        assert!(art.now.contains(&Art::Ticket(Ticket::Banner(23053), true)));
        assert!(art.later.contains(&Art::Portrait(23053)) && !art.now.contains(&Art::Portrait(23053)));

        // Opening on the light cone warp turns it around
        let art = warp_art(&summary, &[Pool::LightCone], place);
        assert!(art.now.contains(&Art::Preview(23053)));
        assert!(art.later.contains(&Art::Layer(1511, Layer::Main)));
        // A warp pointed at on the rail is held too
        let art = warp_art(&summary, &[Pool::LightCone, Pool::Character], place);
        assert!(art.now.contains(&Art::Layer(1511, Layer::Main)) && art.later.is_empty());
    }

    #[test]
    fn only_the_command_the_busy_state_is_for_ends_it() {
        let mut s = ui();
        s.warps.busy = Some(Progress::Syncing);
        s.warps.busy_job = Some(5);
        // A command queued ahead of it finishing
        s.warp_busy(4, None);
        assert_eq!(s.warps.busy, Some(Progress::Syncing));
        let further = Progress::SyncingPool {
            pool: Pool::Character,
            pulls: 20,
        };
        s.warp_busy(5, Some(further));
        assert_eq!(s.warps.busy, Some(further));
        s.warp_busy(5, None);
        assert_eq!((s.warps.busy, s.warps.busy_job), (None, None));
        // With nothing shown, any command can say what it's doing
        s.warp_busy(6, Some(Progress::ReadingBackup));
        assert_eq!(s.warps.busy_job, Some(6));
    }

    const AT_TOP: PageScroll = PageScroll {
        at_top: true,
        at_bottom: false,
    };
    const AT_BOTTOM: PageScroll = PageScroll {
        at_top: false,
        at_bottom: true,
    };
    const BOTH: PageScroll = PageScroll {
        at_top: true,
        at_bottom: true,
    };

    #[test]
    fn a_wheel_notch_past_the_banner_turns_to_the_history_and_back() {
        let mut s = ui();
        assert!(snap_wheel(&mut s, notch(-100.0), BOTH, 1.0));
        assert_eq!(s.warps.page, WarpPage::History);
        // The rest of the gesture is held, it doesn't turn the page straight back
        assert!(snap_wheel(&mut s, notch(100.0), BOTH, 1.2));
        assert_eq!(s.warps.page, WarpPage::History);
        assert!(snap_wheel(&mut s, notch(100.0), BOTH, 2.0));
        assert_eq!(s.warps.page, WarpPage::Banner);
    }

    #[test]
    fn import_export_is_under_the_history_and_nothing_under_it() {
        let mut s = ui();
        s.warps.page = WarpPage::History;
        assert!(snap_wheel(&mut s, notch(-100.0), BOTH, 1.0));
        assert_eq!(s.warps.page, WarpPage::ImportExport);
        assert!(!snap_wheel(&mut s, notch(-100.0), BOTH, 2.0), "the last page scrolls nowhere");
        assert_eq!(s.warps.page, WarpPage::ImportExport);
        assert!(snap_wheel(&mut s, notch(100.0), BOTH, 3.0));
        assert_eq!(s.warps.page, WarpPage::History);
        // The header's button goes back to the banner from either
        s.warps.page = WarpPage::ImportExport;
        turn_page(&mut s);
        assert_eq!(s.warps.page, WarpPage::Banner);
    }

    #[test]
    fn a_list_in_the_history_scrolls_up_before_the_page_turns() {
        let mut s = ui();
        s.warps.page = WarpPage::History;
        // The latest pulls scrolled partway down, the page at its top: the list scrolls back up
        let partway = PageScroll {
            at_top: false,
            at_bottom: false,
        };
        assert!(!leave_wheel(&mut s, 100.0, partway));
        assert!(!snap_wheel(&mut s, notch(100.0), BOTH, 1.0));
        assert_eq!(s.warps.page, WarpPage::History);
        // Back at its top, the next scroll up turns the page
        assert!(!leave_wheel(&mut s, 100.0, AT_TOP));
        assert!(snap_wheel(&mut s, notch(100.0), BOTH, 2.0));
        assert_eq!(s.warps.page, WarpPage::Banner);
    }

    #[test]
    fn a_page_scrolls_itself_until_its_end() {
        let mut s = ui();
        // The banner taller than its room, partway down: it scrolls
        let partway = PageScroll {
            at_top: false,
            at_bottom: false,
        };
        assert!(!snap_wheel(&mut s, notch(-100.0), partway, 1.0));
        assert_eq!(s.warps.page, WarpPage::Banner);
        // Scrolling up at the banner's top goes nowhere either
        assert!(!snap_wheel(&mut s, notch(100.0), AT_TOP, 2.0));

        s.warps.page = WarpPage::History;
        assert!(!snap_wheel(&mut s, notch(-100.0), AT_TOP, 3.0), "the history scrolls down");
        assert!(!snap_wheel(&mut s, notch(100.0), AT_BOTTOM, 4.0), "and back up");
        assert_eq!(s.warps.page, WarpPage::History);
    }

    #[test]
    fn a_trackpad_turns_the_page_once_it_pulls_far_enough() {
        let mut s = ui();
        for i in 0..5 {
            assert!(snap_wheel(&mut s, swipe(-10.0), AT_BOTTOM, 1.0 + i as f64 * 0.016));
        }
        assert_eq!(s.warps.page, WarpPage::Banner, "50 points isn't enough");
        // A pause starts the pull over
        assert!(snap_wheel(&mut s, swipe(-10.0), AT_BOTTOM, 2.0));
        assert_eq!(s.warps.page, WarpPage::Banner);
        for i in 1..6 {
            snap_wheel(&mut s, swipe(-10.0), AT_BOTTOM, 2.0 + i as f64 * 0.016);
        }
        assert_eq!(s.warps.page, WarpPage::History);
        // Coasting after the fingers lift never turns it
        let mut s = ui();
        for i in 0..20 {
            snap_wheel(&mut s, coast(-30.0), AT_BOTTOM, 1.0 + i as f64 * 0.016);
        }
        assert_eq!(s.warps.page, WarpPage::Banner);
    }

    fn ui() -> Ui {
        Ui::new(Settings::default())
    }

    /// A notch of a mouse wheel
    fn notch(dy: f32) -> Wheel {
        Wheel {
            dy,
            notch: true,
            momentum: false,
        }
    }

    /// A trackpad's fingers moving
    fn swipe(dy: f32) -> Wheel {
        Wheel {
            dy,
            notch: false,
            momentum: false,
        }
    }

    /// A trackpad coasting after the fingers lifted
    fn coast(dy: f32) -> Wheel {
        Wheel {
            dy,
            notch: false,
            momentum: true,
        }
    }

    #[test]
    fn the_latest_login_is_selected_and_its_data_starts_over() {
        let mut ui = ui();
        ui.account_logged_in(1);
        ui.inventory_changed(1, Inventory {
            relics: 3,
            ..Default::default()
        });
        ui.account_logged_in(2);
        assert_eq!(ui.stage(), Stage::Reading { uid: 2 });

        ui.account_logged_in(1);
        assert_eq!(ui.stage(), Stage::Reading { uid: 1 });
        assert_eq!(ui.accounts.iter().map(|a| a.uid).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn an_account_is_ready_once_its_inventory_arrives() {
        let mut ui = ui();
        assert_eq!(ui.stage(), Stage::Waiting);
        ui.account_logged_in(7);
        let inventory = Inventory {
            relics: 1,
            light_cones: 2,
            characters: 3,
            materials: 4,
            funds: Funds::default(),
        };
        assert!(ui.inventory_changed(7, inventory));
        assert!(!ui.inventory_changed(7, inventory));
        assert_eq!(ui.stage(), Stage::Ready { uid: 7, inventory });
    }

    #[test]
    fn inventories_of_unknown_accounts_are_ignored() {
        let mut ui = ui();
        assert!(!ui.inventory_changed(7, Inventory::default()));
        assert!(ui.accounts.is_empty());
    }

    #[test]
    fn session_events_report_whether_they_changed_anything() {
        let mut ui = ui();
        assert!(ui.session_event(&SessionEvent::PacketsDecoded(3)));
        assert!(!ui.session_event(&SessionEvent::PacketsDecoded(5)));
        assert!(!ui.session_event(&SessionEvent::DecodeError));
        assert!(ui.session_event(&SessionEvent::Stalled));
        assert!(ui.capture.stalled);
        assert!(ui.session_event(&SessionEvent::Recovered));
        assert!(ui.session_event(&SessionEvent::Disconnected));
        assert!(!ui.capture.connected);
    }

    #[test]
    fn a_new_connection_forgets_that_decryption_failed() {
        let mut ui = ui();
        ui.session_event(&SessionEvent::DecryptionKeyMissing);
        assert!(ui.capture.unsupported);
        ui.session_event(&SessionEvent::ConnectionEstablished);
        assert!(!ui.capture.unsupported);
    }

    #[test]
    fn a_requested_port_is_saved_once_the_server_runs_on_it() {
        let mut ui = ui();
        ui.sync_opened(23313);
        ui.port.edit.replace_text("4000");
        ui.apply_port();
        assert_eq!(ui.port.pending, Some(4000));
        assert_eq!(ui.settings.ws_port, 23313);

        ui.sync_opened(4000);
        assert_eq!(ui.settings.ws_port, 4000);
        assert_eq!(ui.port.pending, None);
    }

    #[test]
    fn port_zero_is_saved_as_zero() {
        let mut ui = ui();
        ui.port.edit.replace_text("0");
        ui.apply_port();
        ui.sync_opened(51234);
        assert_eq!(ui.settings.ws_port, 0);
        assert_eq!(ui.sync, LiveSync::Running { port: 51234, clients: 0 });
    }

    #[test]
    fn a_port_that_cant_be_opened_keeps_the_running_server() {
        let mut ui = ui();
        ui.sync_opened(23313);
        ui.port.edit.replace_text("80");
        ui.apply_port();
        ui.sync_failed(ServerError::PortInUse(80));
        assert_eq!(ui.sync, LiveSync::Running { port: 23313, clients: 0 });
        let error = ui.port.error.as_ref().map(|error| error.message(i18n::english()));
        assert_eq!(
            error.as_deref(),
            Some("Port 80 is in use. Close other copies or choose another port.")
        );
        assert_eq!(ui.settings.ws_port, 23313);
    }

    #[test]
    fn a_server_that_never_started_reports_why() {
        let mut ui = ui();
        ui.sync_failed(ServerError::PortInUse(23313));
        assert_eq!(ui.sync, LiveSync::Failed(ServerError::PortInUse(23313)));
        ui.sync_failed(ServerError::Other("permission denied".into()));
        assert_eq!(ui.sync, LiveSync::Failed(ServerError::Other("permission denied".into())));
    }

    #[test]
    fn imports_go_into_the_account_shown_or_one_typed_or_picked() {
        let mut ui = ui();
        ui.warps.accounts = vec![600000001, 600000002, 700000003];
        ui.view_warps_of(600000001);
        assert_eq!(ui.import_target(), Some(600000001));

        // The arrows go through every account, whatever is typed, and Enter picks one
        assert!(ui.import_uid_key(&rune::Key::Down));
        assert!(ui.import_uid_key(&rune::Key::Down));
        assert!(ui.import_uid_key(&rune::Key::Enter));
        assert_eq!(ui.import_target(), Some(600000002));
        assert_eq!(ui.warps.import_list, None);
        assert!(ui.import_uid_key(&rune::Key::Down));
        assert!(ui.import_uid_key(&rune::Key::Up));
        assert!(ui.import_uid_key(&rune::Key::Enter));
        assert_eq!(ui.import_target(), Some(700000003));

        // A UID no account has yet can be typed in
        ui.warps.import_uid.replace_text("800000004");
        assert_eq!(ui.import_target(), Some(800000004));

        // Imported into, it's shown, and the field follows the account shown again
        ui.view_warps_of(800000004);
        ui.view_warps_of(700000003);
        assert_eq!(ui.import_target(), Some(700000003));
    }

    #[test]
    fn text_that_isnt_a_port_is_refused() {
        let mut ui = ui();
        ui.port.edit.replace_text("70000");
        ui.apply_port();
        assert!(ui.port.error.is_some());
        assert_eq!(ui.port.pending, None);
    }

    #[test]
    fn client_counts_only_apply_to_a_running_server() {
        let mut ui = ui();
        ui.sync_clients(2);
        assert_eq!(ui.sync, LiveSync::Starting);
        ui.sync_opened(1);
        ui.sync_clients(2);
        assert_eq!(ui.sync, LiveSync::Running { port: 1, clients: 2 });
    }

    #[test]
    fn background_opacity_is_kept_in_whole_percents_between_0_and_1() {
        let mut ui = ui();
        ui.set_background_opacity(0.4567);
        assert_eq!(ui.settings.background_opacity, 0.46);
        ui.set_background_opacity(3.0);
        assert_eq!(ui.settings.background_opacity, 1.0);
        ui.set_background_opacity(-1.0);
        assert_eq!(ui.settings.background_opacity, 0.0);
    }

    #[test]
    fn removing_the_background_forgets_its_path() {
        let mut ui = ui();
        ui.settings.background_image = "wallpaper.png".into();
        ui.remove_background();
        assert!(ui.settings.background_image.is_empty());
        assert!(ui.background.loaded.is_none());
    }

    #[test]
    fn removing_the_background_forgets_its_colors() {
        let mut ui = ui();
        ui.settings.background_image = "wallpaper.png".into();
        let white = rune::Color {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        ui.background.edges = Some([white; 4]);
        ui.background.sample = Some(std::sync::Arc::new(background::Sample {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        }));
        ui.background.dropper = true;
        ui.remove_background();
        assert!(ui.background.edges.is_none() && ui.background.sample.is_none() && !ui.background.dropper);
        // The color around the image falls back to the window's, not the removed image's edges
        assert_eq!(
            ui.background_color(rune::Color::BLACK).hex(),
            rune_kit::Hsv::from_color(rune::Color::BLACK).hex()
        );
    }

    #[test]
    fn capture_errors_and_notices_expire() {
        let mut ui = ui();
        let now = Instant::now();
        ui.capture.error = Some(CaptureError {
            cause: Arc::new(crate::capture::CaptureError::Device("no npcap".into())),
            at: now,
        });
        assert!(!ui.expire(now));
        assert!(ui.expire(now + CAPTURE_ERROR_TTL));
        assert!(ui.capture.error.is_none());
    }
}
