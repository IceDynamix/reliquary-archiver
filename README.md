# reliquary-archiver

_tool to create a relic export and track your warps from network packets of a certain turn-based anime game_

json output format is based on the format of [HSR-Scanner](https://github.com/kel-z/HSR-Scanner)

made to be used with [fribbels hsr optimizer](https://github.com/fribbels/hsr-optimizer)

## 简体中文界面

界面提供英文与简体中文两种语言，**默认跟随系统语言**：

- Windows 读取用户的显示语言（`GetUserDefaultUILanguage`）；Linux / macOS 依次读取 `LC_ALL`、`LC_MESSAGES`、`LANGUAGE`、`LANG`（macOS 同时参考 `AppleLanguages`）。
- 系统语言为任意中文区域（如 `zh-CN`、`zh_CN.UTF-8`、`zh-TW`、`zh-Hans`）时使用简体中文，其余语言使用英文。
- 在 **Settings → Appearance → Language** 中可以选择「跟随系统 / English / 简体中文」。切换会立即生效，并保存到 `settings.json` 的 `language` 字段（`System` / `English` / `Chinese`）。
- 命令行可用 `--lang en` 或 `--lang zh-CN` 临时覆盖本次运行的语言（对无界面模式和 `--ui --snap` 截图同样有效，优先于保存的设置）；当设置里选择「跟随系统」时，环境变量 `RELIQUARY_ARCHIVER_LANG` 也能指定语言。
- 已汉化的范围包括主窗口、状态与投递卡片、设置、日志面板、跃迁记录界面（卡池、历史、导入导出、保底修正，以及卡池名、角色 / 光锥名、星魂 / 叠影记号）、提示通知、托盘菜单、文件对话框及命令行的用户提示。跃迁中的角色与光锥名称取自游戏数据的简体中文文本表（`TextMapCHS.json`，随构建下载）；数据键、导出格式（含 CSV 内的名称）、CSV 列名与文件名保持英文；诊断日志保持英文原文，便于搜索与提交问题；缺少译文的字符串会回退到英文。
- 中文使用随程序附带的 [Noto Sans SC](https://fonts.google.com/noto/specimen/Noto+Sans+SC) 子集（SIL OFL 1.1，许可证见 `assets/fonts/OFL-NotoSansSC.txt`），与原有的 Barlow Semi Condensed 组成字体回退链。

## run

- Download latest release from [here](https://github.com/IceDynamix/reliquary-archiver/releases/)
    - on Windows it needs either Npcap or administrator rights, and offers both when you start it. if you go with admin, turn on "Start as administrator" in the settings to skip that step
    - to use Npcap, or if on Linux, follow the [pcap instructions](#pcap-instructions) at the bottom
- **Launch the game and get to this screen. Do not go into the game yet**
  ![main menu start screen](./hsr_hyperdrive.jpg)
- run the archiver and wait until it says "Log in to the game"

  <img src="./waiting_for_login.webp" alt="archiver waiting for login" width="480">
- start the game by pressing "Click to Start"
- once your account has loaded, the archiver says "Archive ready"

  <img src="./archive_ready.webp" alt="archiver with an account loaded" width="480">
- get it into the optimizer:
  1. Live sync **(recommended)** - check that "Enable Live Import" is enabled in the optimizer "Import" section. the archiver says "Optimizer connected" once it is, and keeps the optimizer up to date as you play
  2. Export file - click "Save" and import the `archive_output-...json` file in the optimizer

Troubleshooting:
- Please make sure you are fully entering the game; if you are still on the "Click to Start" train hyperdrive screen, you need to click to start.
- Brave Shield is incompatible with live sync, please make an exception for Fribbels
- You might have to disable your VPN or enable/disable wifi!
- If you were already in-game before launching the archiver, you must log out and log back in.

alternatively, if you already have a packet capture file:

- click "Open capture file"
- select a `.pcap`, `.pcapng` or `.etl` file
- click "Save" once it says "Archive ready"

### warps

![warp screen](./warp_screen.webp)

the archiver also keeps your warp history, with your pity, 50/50s and odds for each banner. click the "Warps" card to open it.

- new warps are saved as you make them while the archiver is running
- for the last 6 months, open Warp → View Details in the game while the archiver is running
- for older ones, import a [Star Rail Station](https://starrailstation.com/) backup under History → Import / Export. you can also export your history to CSV there

### cli usage

```
Usage: reliquary-archiver.exe [OPTIONS] [OUTPUT]

Arguments:
  [OUTPUT]  Path to output .json file to, per default: archive_output-%Y-%m-%dT%H-%M-%S.json

Options:
      --timeout <TIMEOUT>        How long to wait in seconds until timeout is triggered for live captures [default: 120]
  -s, --stream                   Host a websocket server to stream relic/lc updates in real-time. This also disables the timeout
  -p, --websocket-port <PORT>    Port to listen on for the websocket server, [default: 23313]
  -v, --verbose...               How verbose the output should be, can be set up to 3 times. Has no effect if RUST_LOG is set
  -l, --log-path <LOG_PATH>      Path to output log to
      --data-dir <DATA_DIR>      Folder to keep the warp database in, instead of the app's data folder [env: RELIQUARY_ARCHIVER_DATA_DIR]
      --no-update                Don't check for updates, only applicable on Windows
      --always-update            Update without asking for confirmation, only applicable on Windows
      --auth-token <AUTH_TOKEN>  Github Auth token to use when checking for updates, only applicable on Windows
  -e, --exit-after-capture       Don't wait for enter to be pressed after capturing
  -H, --headless                 Run in headless mode (no GUI), only applicable when GUI feature is enabled [aliases: --cli, --nogui]
  -d, --detach                   Detach from the parent terminal (run in background), only applicable on Windows
  -h, --help                     Print help

Pcap Only:
      --pcap <PCAP>              Read packets from .pcap file instead of capturing live packets. A pipe, or - for stdin, is read as packets are written to it

Pktmon Only:
      --etl <ETL>                Read packets from .etl file instead of capturing live packets
```

to customize logging, either

- set the verbose flags
- or set `RUST_LOG` env variable to customize logging,
  see [here](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html#directives)

to output logs to a file, provide `--log-path <path>`. file logs will always be trace-level.

## build from source

- If building on Linux, follow instructions [here](https://github.com/rust-pcap/pcap?tab=readme-ov-file#building)
    - on Windows nothing extra is needed to build, `wpcap.dll` is loaded from the npcap install at runtime
- If building on Linux, there is also a dependency on `libwayland-dev`
- `cargo build --features gui` / `cargo run --features gui`
    - without `--features gui` you get the command line version
- on Windows, `--features gui,pktmon` builds in both pcap and pktmon. run it as administrator and it captures with both at once, otherwise it only uses pcap

note that the necessary resource files are downloaded in the build script (`build.rs`) and compiled into the binary.

## pcap instructions

When running with the `pcap` feature (optional on Windows, required on Linux),
the following requirements apply:

- requires [npcap](https://npcap.com/) (windows) or `libpcap` (linux)
    - when installing on windows, make sure to enable the "winpcap api-compatible mode".
      if this is grayed out for you, see [here](https://github.com/IceDynamix/reliquary-archiver/issues/2)
      for more details
        - if you use wifi, enable `Support raw 802.11 traffic (and monitor mode) for wireless adapters`
    - when building on Linux, set the `CAP_NET_RAW` capability on the resulting executable (
      via [pcap(3pcap)](https://man.archlinux.org/man/pcap.3pcap#Under~5))
      ```sh
      sudo setcap CAP_NET_RAW=+ep target/release/reliquary-archiver
      ```

## related projects

want to do more with packet parsing? check out the
[standalone library](https://github.com/IceDynamix/reliquary) the archiver is built on top off!

looking to export your achievements? check out [stardb-exporter](https://github.com/juliuskreutz/stardb-exporter)!
