#![cfg_attr(all(windows, feature = "gui"), windows_subsystem = "windows")]

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;

use clap::Parser;
use futures::FutureExt;
use tracing::{debug, error, info};

use crate::capture::SourceSpec;

#[cfg(feature = "stream")]
mod websocket;

#[cfg(feature = "gui")]
mod gui;

#[cfg(windows)]
mod update;

#[cfg(feature = "pktmon")]
mod elevation;

mod accounts;
mod capture;
mod cli;
mod dirs;
mod i18n;
mod logging;
mod merge;
mod session;
mod stall;
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
mod warps;

#[derive(Parser, Debug, Clone)]
struct Args {
    #[arg()]
    /// Path to output .json file to, per default: archive_output-%Y-%m-%dT%H-%M-%S.json
    output: Option<PathBuf>,

    /// Read packets from .pcap file instead of capturing live packets. A pipe, or - for stdin,
    /// is read as packets are written to it
    #[cfg(feature = "pcap")]
    #[arg(long)]
    pcap: Option<PathBuf>,

    /// Read packets from .etl file instead of capturing live packets
    #[cfg(feature = "pktmon")]
    #[arg(long)]
    etl: Option<PathBuf>,

    /// How long to wait in seconds until timeout is triggered for live captures
    #[arg(long, default_value_t = 120)]
    timeout: u64,

    /// Host a websocket server to stream relic/lc updates in real-time.
    /// This also disables the timeout
    #[cfg(feature = "stream")]
    #[arg(short, long)]
    stream: bool,

    /// Port to listen on for the websocket server, defaults to 23313
    #[cfg(feature = "stream")]
    #[arg(short = 'p', long, default_value_t = 23313)]
    websocket_port: u16,

    /// How verbose the output should be, can be set up to 3 times. Has no effect if RUST_LOG is set
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,

    /// Language of the interface and messages: en or zh-CN. Defaults to the saved setting in the
    /// window, or the system language
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    #[arg(long, value_enum)]
    lang: Option<i18n::Language>,

    /// Path to output log to
    #[arg(short, long)]
    log_path: Option<PathBuf>,

    /// Folder to keep the warp database in, instead of the app's data folder
    #[cfg(feature = "warps")]
    #[arg(long, env = "RELIQUARY_ARCHIVER_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Don't check for updates, only applicable on Windows
    #[arg(long)]
    no_update: bool,

    /// Update without asking for confirmation, only applicable on Windows
    #[arg(long)]
    always_update: bool,

    /// Github Auth token to use when checking for updates, only applicable on Windows
    #[arg(long)]
    auth_token: Option<String>,

    /// Don't wait for enter to be pressed after capturing
    #[arg(short, long)]
    exit_after_capture: bool,
    /// Run in headless mode (no GUI), only applicable when GUI feature is enabled
    #[cfg(feature = "gui")]
    #[arg(long, short = 'H', visible_alias = "cli", visible_alias = "nogui")]
    headless: bool,

    /// Detach from the parent terminal (run in background), only applicable on Windows
    #[cfg(all(windows, feature = "gui"))]
    #[arg(long, short = 'd')]
    detach: bool,

    /// Everything after this goes to the GUI's own tooling, e.g. `--ui --snap out.png --scene ready`
    /// renders a screen to an image without opening a window or capturing anything
    #[cfg(feature = "gui")]
    #[arg(long, hide = true, num_args = 0.., allow_hyphen_values = true)]
    ui: Option<Vec<String>>,

    /// Started by another instance to get administrator rights, so it doesn't ask for them again:
    /// with UAC turned off the new instance may not have them either
    #[cfg(feature = "pktmon")]
    #[arg(long, hide = true)]
    elevated: bool,

    /// Open the GUI with a second window that puts it into any state, capturing nothing. Only in
    /// debug builds
    #[cfg(all(feature = "gui", debug_assertions))]
    #[arg(long, hide = true)]
    test_controller: bool,
}

#[cfg(not(any(feature = "pktmon", feature = "pcap")))]
compile_error!("Either \"pktmon\" (windows exclusive) or \"pcap\" must be enabled");

#[cfg(all(not(windows), feature = "pktmon"))]
compile_error!("The \"pktmon\" capture backend is only available on windows");

#[tokio::main]
async fn main() {
    // Before the arguments are parsed, so --help and parse errors speak the chosen language
    i18n::bootstrap();

    color_eyre::install().unwrap();

    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        old_hook(panic_info);
        error!("Backtrace: {:#?}", backtrace);
    }));

    let args = parse_args();

    if let Err(e) = logging::tracing_init(args.verbose, args.log_path.as_deref()) {
        error!("Could not create the log file: {}", e);
        return;
    }

    debug!(?args);

    #[cfg(feature = "warps")]
    if let Some(dir) = &args.data_dir
        && let Err(e) = dirs::set_data_dir(dir)
    {
        error!("Could not use {} as the data folder: {}", dir.display(), e);
        return;
    }

    // AssertUnwindSafe is justified as all we do is write a crash log before ending the program and therefore there is no risk posed by potential broken invariants
    if let Err(payload) = AssertUnwindSafe(run(args)).catch_unwind().await {
        error!("the application panicked, this is a bug, please report it on GitHub or Discord");

        logging::write_crashlog(payload.as_ref());

        info!("press enter to close");
        std::io::stdin().read_line(&mut String::new()).unwrap();
    }
}

/// Parses the arguments, with a console to show them in.
///
/// Windows GUI builds don't get a console of their own. They attach to the parent's so that --help
/// and headless mode are visible, let go of it for --detach, and open one for headless mode when
/// there is no parent console (e.g. when double-clicked from Explorer).
fn parse_args() -> Args {
    #[cfg(all(windows, feature = "gui"))]
    {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, FreeConsole};

        let has_console = unsafe { AttachConsole(ATTACH_PARENT_PROCESS).is_ok() };
        let args = Args::parse();
        if args.detach {
            let _ = unsafe { FreeConsole() };
        } else if args.headless && !has_console {
            let _ = unsafe { AllocConsole() };
        }
        args
    }

    #[cfg(not(all(windows, feature = "gui")))]
    Args::parse()
}

/// Whether capturing needs administrator rights the program doesn't have. With both backends built
/// in it doesn't: pcap captures alone then
fn needs_admin() -> bool {
    #[cfg(pktmon_only)]
    return !elevation::is_admin();

    #[cfg(not(pktmon_only))]
    false
}

async fn run(args: Args) {
    #[cfg(feature = "gui")]
    let gui_mode = !args.headless;
    // Only the Windows self-update reads it without the GUI
    #[cfg(not(feature = "gui"))]
    #[cfg_attr(not(windows), allow(unused_variables))]
    let gui_mode = false;

    // Only self update on Windows, since that's the only platform we ship releases for
    // In GUI mode, the update check is handled by the GUI after it launches
    #[cfg(windows)]
    if !gui_mode
        && !args.no_update
        && !std::env::var("NO_SELF_UPDATE").is_ok_and(|v| v == "1")
        && let Err(e) = update::update_interactive(args.auth_token.as_deref(), args.always_update)
    {
        error!("Failed to update: {}", e);
    }

    // The GUI explains why and offers to restart itself, the CLI asks right away
    if !gui_mode && needs_admin() {
        #[cfg(pktmon_only)]
        elevation::prompt_and_escalate();
        return;
    }

    let source_spec = match SourceSpec::try_from(&args) {
        Ok(spec) => spec,
        Err(err) => {
            error!("Cannot start capturing: {}", err);
            return;
        }
    };

    // Without Npcap only pktmon is left. The GUI explains both ways out, the CLI asks right away
    #[cfg(all(feature = "pcap", feature = "pktmon"))]
    if !gui_mode
        && let SourceSpec::Taps(taps) = &source_spec
        && let [capture::Tap::Pcap] = taps[..]
        && !capture::pcap_works()
    {
        elevation::prompt_and_escalate();
        return;
    }

    #[cfg(feature = "gui")]
    if gui_mode {
        // The GUI taps traffic for as long as it runs, recordings are opened from inside it
        let taps = match source_spec {
            SourceSpec::Taps(taps) => taps,
            SourceSpec::Replay(_) => {
                error!("The GUI can't be started with a capture file, open it from the GUI or add --headless");
                return;
            }
        };

        gui::run(taps, gui::Options {
            needs_admin: needs_admin(),
            #[cfg(feature = "pktmon")]
            can_ask_for_admin: !args.elevated && !elevation::is_admin(),
            no_update: args.no_update,
            ui_args: args.ui.clone().unwrap_or_default(),
            language: args.lang,
            #[cfg(debug_assertions)]
            test_controller: args.test_controller,
        });
        return;
    }

    cli::run(args, source_spec).await;
}
