//! The language the app speaks, and what it says in Chinese.
//!
//! English is the source language: strings are written in English where they are used, and the
//! [`CATALOG`] maps each of them to its Simplified Chinese wording. Two lookups exist:
//!
//! - [`t`] and the [`t!`](t) macro translate at the place a string is written; the macro takes
//!   named arguments for templates (`t!("Version {version} is available", version = v)`), so a
//!   Chinese sentence can put the pieces wherever its grammar wants them.
//! - [`tr`] looks up a whole string as it is drawn. The window's text and button primitives pass
//!   their labels through it, which covers every static label without the call sites having to
//!   repeat themselves.
//!
//! The language follows the system by default; the settings sheet and `--lang` can choose one
//! explicitly. Translations cover the user interface, notices, tray and the messages the
//! command line prints on purpose; diagnostic log lines keep their English wording.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language the interface can speak
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, clap::ValueEnum)]
pub enum Language {
    #[default]
    #[value(name = "en", alias = "english")]
    English,
    #[value(name = "zh-CN", alias = "zh", alias = "zh-cn", alias = "chinese")]
    Chinese,
}

impl Language {
    /// The language to show for an environment locale such as `zh_CN.UTF-8`, `zh-TW`, `en_US`,
    /// `C` or a colon-separated `LANGUAGE` list. None for a locale that names no language
    pub fn from_locale(locale: &str) -> Option<Language> {
        for part in locale.split(':') {
            // macOS lists its languages as `( "zh-Hans-CN", "en-US" )`: take the tag out of the
            // quotes and punctuation before reading it
            let tag = part
                .trim()
                .trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .split(['.', '@'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if tag.is_empty() {
                continue;
            }
            let language = tag.split(['_', '-']).next().unwrap_or("");
            match language {
                // Every Chinese locale gets the Simplified Chinese interface: it is the only
                // Chinese translation the app has, and Chinese is still what its reader expects
                "zh" | "chinese" => return Some(Language::Chinese),
                "en" | "english" => return Some(Language::English),
                // `C` and `POSIX` don't name a language: they leave the choice to the platform
                "c" | "posix" => {}
                // A locale for a language the app doesn't speak: keep looking, and land on
                // English when there is nothing better
                _ => {}
            }
        }
        None
    }

    /// The language a Windows LANGID names: Chinese for any Chinese variant, English otherwise
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_langid(langid: u16) -> Language {
        // The primary language id is the low 10 bits; 0x04 is LANG_CHINESE
        if langid & 0x03ff == 0x04 {
            Language::Chinese
        } else {
            Language::English
        }
    }
}

/// What the user chose for the interface's language: the system's, or one named language
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub enum LanguagePreference {
    #[default]
    System,
    English,
    Chinese,
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
impl LanguagePreference {
    pub const ALL: [LanguagePreference; 3] = [
        LanguagePreference::System,
        LanguagePreference::English,
        LanguagePreference::Chinese,
    ];

    /// The choice's name in a picker. The system option follows the names; the two languages are
    /// written in themselves
    pub fn label(self) -> &'static str {
        match self {
            LanguagePreference::System => "System",
            LanguagePreference::English => "English",
            LanguagePreference::Chinese => "简体中文",
        }
    }

    /// The language this asks for, if it names one rather than the system
    pub fn language(self) -> Option<Language> {
        match self {
            LanguagePreference::System => None,
            LanguagePreference::English => Some(Language::English),
            LanguagePreference::Chinese => Some(Language::Chinese),
        }
    }

    /// The language to show for this choice, asking the system when it is left to the system
    pub fn resolve(self) -> Language {
        self.language().unwrap_or_else(system_language)
    }
}

/// The language the interface uses right now
static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

/// The language the interface is showing
pub fn current() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        value if value == Language::Chinese as u8 => Language::Chinese,
        _ => Language::English,
    }
}

/// Shows the interface in `language` from here on
pub fn set(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

/// Chooses the run's starting language before the command line is parsed: an explicit `--lang`
/// wins, and the system language is used otherwise. The GUI applies the saved setting afterwards
/// when there was no `--lang`
pub fn bootstrap() {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        let value = if arg == "--lang" {
            args.next().map(|value| value.to_string_lossy().into_owned())
        } else if let Some(value) = arg.strip_prefix("--lang=") {
            Some(value.to_string())
        } else {
            None
        };
        if let Some(value) = value {
            match value.to_ascii_lowercase().as_str() {
                "en" | "english" => {
                    set(Language::English);
                    return;
                }
                "zh" | "zh-cn" | "zh_cn" | "chinese" => {
                    set(Language::Chinese);
                    return;
                }
                _ => {}
            }
        }
    }
    set(system_language());
}

/// The language of the operating system's user interface
pub fn system_language() -> Language {
    system_language_from(
        |key| std::env::var(key).ok(),
        platform_language,
    )
}

/// [`system_language`], with where the environment and the platform answer come from made
/// explicit, so every branch can be tried without changing this machine's language
fn system_language_from(env: impl Fn(&str) -> Option<String>, platform: impl FnOnce() -> Option<Language>) -> Language {
    // An explicit setting comes first, then the POSIX locale variables in their usual order
    let variables = ["RELIQUARY_ARCHIVER_LANG", "LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"];
    for key in variables {
        if let Some(value) = env(key)
            && let Some(language) = Language::from_locale(&value)
        {
            return language;
        }
    }
    platform().unwrap_or(Language::English)
}

#[cfg(windows)]
fn platform_language() -> Option<Language> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        /// The language the user chose for Windows' own interface, as a LANGID
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: the call reads a process-wide setting and has no preconditions
    let langid = unsafe { GetUserDefaultUILanguage() };
    Some(Language::from_langid(langid))
}

#[cfg(not(windows))]
fn platform_language() -> Option<Language> {
    // macOS keeps the user's language list in its defaults rather than the environment. Reading
    // it is best effort; a system without the tool simply falls back to the locale variables
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output()
        && output.status.success()
    {
        let list = String::from_utf8_lossy(&output.stdout);
        if let Some(language) = Language::from_locale(&list) {
            return Some(language);
        }
    }
    None
}

/// Looks up the Chinese wording of an English string, in the exact form the interface shows it
/// (including the capital its `sentence` helper gives labels). None when the interface is not
/// showing Chinese, or when there is no wording for the string
pub fn lookup(text: &str) -> Option<&'static str> {
    if current() == Language::English {
        None
    } else {
        zh().get(text).copied()
    }
}

/// Translates `text`, an English string, to the interface's language. Missing translations fall
/// back to the English, so a new label is never blank
pub fn t(text: &'static str) -> &'static str {
    lookup(text).unwrap_or(text)
}

/// [`t`] for a string that is already in hand, without making the caller pass a `'static` one.
/// Returned borrowed when it needs no translation
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn tr(text: &str) -> Cow<'_, str> {
    match lookup(text) {
        Some(chinese) => Cow::Borrowed(chinese),
        None => Cow::Borrowed(text),
    }
}

/// The Chinese wording of the English template `key`, or the key itself in English
pub fn template(key: &'static str) -> &'static str {
    if current() == Language::Chinese { lookup(key).unwrap_or(key) } else { key }
}

/// Fills a translated template's named placeholders, written `{name}`, from `args`. An unknown
/// placeholder is left as it is; `{{` and `}}` stand for literal braces
pub fn format_template(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let brace = rest.as_bytes()[at];
        if after.starts_with(brace as char) {
            out.push(brace as char);
            rest = &after[1..];
            continue;
        }
        if brace == b'}' {
            out.push('}');
            rest = after;
            continue;
        }
        let Some(end) = after.find('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        let name = &after[..end];
        match args.iter().find(|(candidate, _)| *candidate == name) {
            Some((_, value)) => out.push_str(value),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Translates a template written with named arguments, e.g.
/// `t!("Reading UID {uid}…", uid = uid)`, then fills the arguments in
macro_rules! t_fmt {
    ($text:literal $(,)?) => {
        $crate::i18n::t($text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let args: &[(&str, ::std::string::String)] = &[
            $((stringify!($name), ::std::format!("{}", $value))),+
        ];
        $crate::i18n::format_template($crate::i18n::template($text), args)
    }};
}
pub(crate) use t_fmt as t;

/// English string → Simplified Chinese, in the same sentence case the English is shown in
static ZH: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

fn zh() -> &'static HashMap<&'static str, &'static str> {
    ZH.get_or_init(|| {
        let mut map = HashMap::with_capacity(CATALOG.len() * 2);
        for &(english, chinese) in CATALOG {
            map.insert(english, chinese);
            // Labels pass through `sentence()` before they are drawn, which gives them a capital
            // the catalog may not have written: index that form too
            let mut chars = english.chars();
            if let Some(first) = chars.next()
                && first.is_ascii_lowercase()
            {
                let mut capitalized = String::with_capacity(english.len());
                capitalized.push(first.to_ascii_uppercase());
                capitalized.push_str(chars.as_str());
                map.entry(&*Box::leak(capitalized.into_boxed_str())).or_insert(chinese);
            }
        }
        map
    })
}

/// Everything the app says in Chinese. English templates keep their `{name}` placeholders so the
/// same arguments fit both languages.
#[rustfmt::skip]
static CATALOG: &[(&str, &str)] = &[
    // ==== shared words and names ================================================================
    ("Reliquary Archiver", "遗物归档器"),
    ("English", "English"),
    ("Chinese", "简体中文"),
    ("System", "跟随系统"),
    ("UID", "UID"),
    ("Version", "版本"),
    ("Settings", "设置"),
    ("Logs", "日志"),
    ("Close", "关闭"),
    ("Back", "返回"),
    ("Cancel", "取消"),
    ("Save", "保存"),
    ("Save…", "保存…"),
    ("Apply", "应用"),
    ("Reset", "重置"),
    ("Remove", "移除"),
    ("Set", "设置"),
    ("Use", "使用"),
    ("Import", "导入"),
    ("Import…", "导入…"),
    ("Export…", "导出…"),
    ("Update", "更新"),
    ("Later", "稍后"),
    ("Loading…", "加载中…"),
    ("Copy", "复制"),
    ("Copy all", "复制全部"),
    ("Quit", "退出"),
    ("Hide window", "隐藏窗口"),
    ("Show window", "显示窗口"),
    ("Dismiss", "关闭"),
    ("Show in folder", "在文件夹中显示"),

    // ---- header, footer and the update banner -----------------------------------------------
    ("Version {version}", "版本 {version}"),
    ("Version {version} is available", "版本 {version} 可用"),
    ("Installing… the app will restart", "正在安装…应用将重新启动"),
    ("Reading capture file…", "正在读取抓包文件…"),
    ("Open capture file", "打开抓包文件"),
    ("Load a Wireshark or pktmon capture", "加载 Wireshark 或 pktmon 抓包文件"),

    // ---- the status plate -------------------------------------------------------------------
    ("Archive", "存档"),
    ("Capture", "抓包"),
    ("Reading UID {uid}…", "正在读取 UID {uid}…"),
    ("Log in to the game", "请登录游戏"),
    ("Already in? Log out to the title screen and back in.", "已进入游戏？请注销回到标题界面后重新登录。"),
    ("Log in", "登录"),
    ("Load account", "加载账号"),
    ("Administrator rights needed", "需要管理员权限"),
    ("Restart as administrator", "以管理员身份重启"),
    ("No-admin version", "免管理员版本"),
    ("No network traffic", "未检测到网络流量"),
    ("{message}. Trying again…", "{message}。正在重试…"),
    ("Check for updates", "检查更新"),
    ("Ask on Discord", "在 Discord 上提问"),
    ("This game version isn't supported yet", "暂不支持此游戏版本"),
    ("Wait for an archiver update.", "请等待归档器更新。"),
    ("Capture interrupted", "抓包已中断"),
    ("Log out to the title screen and back in.", "请注销回到标题界面后重新登录。"),
    ("Installed Npcap?", "已安装 Npcap？"),
    ("Restart the archiver to start capturing.", "请重启归档器以开始抓包。"),
    ("Restart", "重启"),
    ("Set up once", "一次配置"),
    ("With Npcap, the archiver doesn't need admin.", "使用 Npcap 后，归档器无需管理员权限。"),
    ("Get the installer from npcap.com.", "请从 npcap.com 获取安装程序。"),
    ("Install Npcap", "安装 Npcap"),
    ("Nothing to install", "无需安装"),
    ("Windows asks for permission each time you start the archiver.", "每次启动归档器时，Windows 都会请求权限。"),
    ("Restart as admin", "以管理员身份重启"),
    ("The archiver can't see the game yet", "归档器还看不到游戏流量"),
    ("Missing recent changes", "缺少最近的变动"),
    ("Log out to the title screen and back in to catch up.", "请注销回到标题界面后重新登录，以同步最新数据。"),
    ("Archive ready", "存档已就绪"),
    ("Updates live as you play.", "游玩时数据会实时更新。"),
    ("Account", "账号"),
    ("Relics", "遗器"),
    ("Light cones", "光锥"),
    ("Characters", "角色"),
    ("Materials", "材料"),

    // ---- optimizer and export ----------------------------------------------------------------
    ("Optimizer", "优化器"),
    ("Starting…", "正在启动…"),
    ("Waiting for the optimizer", "等待优化器连接"),
    ("Optimizer connected", "优化器已连接"),
    ("{clients} optimizer tabs connected", "已连接 {clients} 个优化器标签页"),
    ("Couldn't start: {error}", "无法启动：{error}"),
    ("Paused for update", "已暂停以进行更新"),
    ("Address copied", "地址已复制"),
    ("Paste it into the optimizer", "粘贴到优化器中"),
    ("Change port", "更改端口"),
    ("Live sync", "实时同步"),
    ("JSON for the optimizer's import", "供优化器导入的 JSON"),
    ("Available after login", "登录后可用"),
    ("Export file", "导出文件"),

    // ---- the warps plate and its sync status -------------------------------------------------
    ("Open the warp screen", "打开跃迁记录"),
    ("Warps", "跃迁"),
    ("warps", "抽"),
    ("guaranteed", "大保底"),
    ("Can't save warps: {error}", "无法保存跃迁记录：{error}"),
    ("Log in, or add your UID on the warp screen", "请登录，或在跃迁界面添加 UID"),
    (" · next check {time}", " · 下次检查 {time}"),
    ("{count} pulls pending{when}", "有 {count} 抽待确认{when}"),
    ("{count} pulls pending · open Warp → View Details to sync", "有 {count} 抽待确认 · 请打开游戏「跃迁 → 查看详情」进行同步"),
    ("Synced {ago}", "已同步（{ago}）"),
    ("Tracking new warps", "正在记录新的跃迁"),
    ("{pulls} pulls · open Warp → View Details to sync", "{pulls} 抽 · 打开游戏「跃迁 → 查看详情」进行同步"),
    ("Reading your warps…", "正在读取跃迁记录…"),
    ("{count} waiting", "{count} 抽待确认"),
    ("Not logged in", "未登录"),
    ("just now", "刚刚"),
    ("{n} min ago", "{n} 分钟前"),
    ("{n} h ago", "{n} 小时前"),
    ("{n} days ago", "{n} 天前"),

    // ---- the settings sheet ------------------------------------------------------------------
    ("Port", "端口"),
    ("Switching to port {port}…", "正在切换到端口 {port}…"),
    ("Port 0 picks a free port.", "端口 0 会自动选择空闲端口。"),
    ("Window", "窗口"),
    ("Close to tray", "关闭到托盘"),
    ("Live sync keeps running", "实时同步会继续运行"),
    ("Start minimized", "最小化启动"),
    ("Start with Windows", "开机时启动"),
    ("Couldn't update: {error}", "无法更新：{error}"),
    ("Start as administrator", "以管理员身份启动"),
    ("Works without Npcap, but Windows asks every time", "无需 Npcap，但每次启动时 Windows 都会询问"),
    ("Appearance", "外观"),
    ("Theme", "主题"),
    ("Accent", "强调色"),
    ("Card position", "卡片位置"),
    ("Language", "语言"),
    ("Dark", "深色"),
    ("Light", "浅色"),
    ("Gold", "金色"),
    ("Silver", "银色"),
    ("Ruby", "红宝石"),
    ("Amethyst", "紫水晶"),
    ("Emerald", "翡翠"),
    ("Sapphire", "蓝宝石"),
    ("Top left", "左上"),
    ("Top", "上"),
    ("Top right", "右上"),
    ("Left", "左"),
    ("Center", "居中"),
    ("Right", "右"),
    ("Bottom left", "左下"),
    ("Bottom", "下"),
    ("Bottom right", "右下"),
    ("Background", "背景"),
    ("Background fit", "背景适应方式"),
    ("Cover", "覆盖"),
    ("Fit", "适应"),
    ("Stretch", "拉伸"),
    ("Shrink", "缩小"),
    ("Original", "原始尺寸"),
    ("Shown faded behind the window.", "以淡化效果显示在窗口后方。"),
    ("Couldn't load that image: {error}", "无法加载该图片：{error}"),
    ("Zoom", "缩放"),
    ("Opacity", "不透明度"),
    ("Background {name}", "背景{name}"),
    ("Reset {name} to {default}", "将{name}重置为{default}"),
    ("Fade top and bottom", "上下边缘渐隐"),
    ("Darkens the image behind the header and footer so they stay readable.", "压暗页眉和页脚后方的图片，让文字保持清晰。"),
    ("No image", "未选择图片"),
    ("Change…", "更换…"),
    ("Choose image…", "选择图片…"),
    ("Where the image sits in the window", "图片在窗口中的位置"),
    ("Unpin", "取消固定"),
    ("Back to this window", "回到当前窗口"),
    ("Drag to move. Drag the pin to change the anchor point. Resize from the corner to preview.", "拖动可移动图片，拖动图钉可更改锚点，拖动窗口角可预览不同窗口尺寸。"),
    ("Drag to move. Drag the pin to set an anchor point. Resize from the corner to preview.", "拖动可移动图片，拖动图钉可设置锚点，拖动窗口角可预览不同窗口尺寸。"),
    ("Zoom to reposition a stretched image.", "缩放后即可重新调整拉伸图片的位置。"),
    ("Around the image", "图片周围"),
    ("Not visible at this fit. Try Fit, Shrink, Original, or zoom out.", "当前适应方式下不可见。请尝试「适应」「缩小」「原始尺寸」或缩小画面。"),
    ("Fills the space around the image.", "填充图片周围的空白。"),
    ("Color around the image", "图片周围的颜色"),
    ("Pick a color from the image", "从图片中取色"),
    ("Click to pick a color.", "点击以取色。"),
    ("Updates", "更新"),
    ("Install updates automatically", "自动安装更新"),
    ("Version {version} is the latest", "版本 {version} 已是最新"),
    ("Version {latest} available (you have {version})", "版本 {latest} 可用（当前为 {version}）"),
    ("Checking for updates…", "正在检查更新…"),
    ("Installing…", "正在安装…"),
    ("Check now", "立即检查"),
    ("{version} is the latest", "{version} 已是最新"),
    ("None", "无"),
    ("Blur", "模糊"),
    ("Edge color", "边缘颜色"),
    ("Color", "纯色"),
    ("Extend", "延伸"),
    ("Mirror", "镜像"),
    ("Mirror, blurred", "镜像（模糊）"),
    ("Repeat", "平铺"),

    // ---- the logs sheet ----------------------------------------------------------------------
    ("Detail", "详细程度"),
    ("Info", "信息"),
    ("Debug", "调试"),
    ("Trace", "追踪"),
    ("Last {lines} lines. Copy or save the full log for bug reports.", "显示最近 {lines} 行。提交问题报告时请复制或保存完整日志。"),

    // ---- the warp screen: banners, pity and odds ---------------------------------------------
    ("Warp", "跃迁"),
    ("Character", "角色"),
    ("Light cone", "光锥"),
    ("Light Cone", "光锥"),
    ("Standard", "常驻"),
    ("Collab", "联动"),
    ("Collab cone", "联动光锥"),
    ("Departure", "始发"),
    ("Collab Character", "联动角色"),
    ("Collab Light Cone", "联动光锥"),
    ("Stellar Warp", "群星跃迁"),
    ("Departure Warp", "始发跃迁"),
    ("Character event warp", "角色活动跃迁"),
    ("Light cone event warp", "光锥活动跃迁"),
    ("Stellar warp", "群星跃迁"),
    ("Collab warp", "联动跃迁"),
    ("Collab light cone warp", "联动光锥跃迁"),
    ("Departure warp", "始发跃迁"),
    ("History", "历史"),
    ("Banner", "卡池"),
    ("Reading the banners…", "正在读取卡池…"),
    ("The warp database couldn't be opened: {error}", "无法打开跃迁数据库：{error}"),
    ("won the 50/50", "小保底命中"),
    ("lost the 50/50", "小保底歪了"),
    ("Won the 50/50", "小保底命中"),
    ("Lost the 50/50", "小保底歪了"),
    ("won", "命中"),
    ("lost", "歪了"),
    ("Won", "命中"),
    ("Lost", "歪了"),
    ("50/50", "小保底"),
    ("50/50?", "小保底？"),
    ("Guaranteed", "大保底"),
    (", {words}", "，{words}"),
    (" ({words})", "（{words}）"),
    ("{pool} warp", "{pool}跃迁"),
    ("{pool} warp, finished", "{pool}跃迁，已完成"),
    ("{pool} warp, pity {pity} of {hard}", "{pool}跃迁，保底 {pity}/{hard}"),
    ("Special Passes", "星轨专票"),
    ("Passes", "星轨通票"),
    ("Stellar Jade", "星琼"),
    ("Oneiric Shards", "古老梦华"),
    ("Undying Starlight", "未熄的星芒"),
    ("Total", "总计"),
    ("{n} warps", "{n} 抽"),
    ("Sync", "同步"),
    ("{status}. Press to sync", "{status}。点击同步"),
    ("The whole history", "查看完整历史"),
    ("No rate-up banner seen yet", "尚未见到概率提升卡池"),
    ("Every standard 5-star", "所有常驻 5 星"),
    ("Finished", "已完成"),
    ("of {total} warps", "共 {total} 抽"),
    ("of {hard} pity", "保底上限 {hard}"),
    ("Hard {hard}", "硬保底 {hard}"),
    ("Soft {from}", "软保底 {from}"),
    ("In soft pity", "已进入软保底"),
    ("{left} to soft pity, {to_hard} to hard pity", "距软保底 {left} 抽，距硬保底 {to_hard} 抽"),
    ("{to_hard} to hard pity", "距硬保底 {to_hard} 抽"),
    ("  ·  next 4-star featured", "  ·  下个 4 星必为当期"),
    ("  ·  next 4-star a 50/50", "  ·  下个 4 星为小保底"),
    ("{left}  ·  4-star within {within}{four}", "{left}  ·  4 星保底还剩 {within} 抽{four}"),
    ("a 5-star", "获得 5 星"),
    ("the featured one", "当期角色"),
    ("covered", "已足够"),
    ("{n} short", "还差 {n}"),
    ("at most, {note}", "最多，{note}"),
    ("to a 5-star", "平均获得 5 星所需抽数"),
    ("to the featured one", "平均获得当期角色所需抽数"),
    ("at most", "最多所需抽数"),
    ("Your odds", "你的概率"),
    ("Average warps needed", "平均所需抽数"),
    ("{level}: about {n} warps on average", "{level}：平均约 {n} 抽"),
    ("{level}: owned", "已拥有 {level}"),
    ("Not owned yet", "尚未拥有"),
    ("{level} maxed", "{level} 已满"),
    ("You have {level}", "已拥有 {level}"),
    ("Log in to see owned copies", "登录后查看拥有情况"),
    ("Copies", "星魂 / 叠影"),
    ("Featured 5-star", "当期 5 星"),
    ("5-star", "5 星"),
    ("Latest 5-star  ·  pity {pity}{outcome}", "最新 5 星  ·  保底 {pity}{outcome}"),
    ("Not owned", "未拥有"),
    ("Owned  ·  {level}", "已拥有  ·  {level}"),
    ("{name}  ·  pity {pity}{outcome}  ·  {when}", "{name}  ·  保底 {pity}{outcome}  ·  {when}"),
    ("avg {avg}", "平均 {avg}"),
    ("won {won} of {played}", "小保底命中 {won}/{played}"),
    ("1 5-star", "1 个 5 星"),
    ("{n} 5-stars", "{n} 个 5 星"),
    ("5-star history", "5 星历史"),
    ("No 5-stars here yet", "这里还没有 5 星记录"),
    ("LIVE", "实时"),
    ("  ·  {name} at {pity}", "  ·  {name} 于第 {pity} 抽"),
    ("This session  ·  {n} warp{extras}", "本次会话 · {n} 抽{extras}"),
    ("This session  ·  {n} warps{extras}", "本次会话 · {n} 抽{extras}"),
    ("{waiting} waiting for the game's history", "还有 {waiting} 抽等待游戏历史记录"),
    ("Ended {date}", "已结束 {date}"),
    ("{days}d {hours}h left", "剩余 {days} 天 {hours} 小时"),
    ("{hours}h {minutes}m left", "剩余 {hours} 小时 {minutes} 分钟"),

    // ---- the warp screen: history, import and export ----------------------------------------
    ("Import into UID", "导入到 UID"),
    ("Accounts", "账号列表"),
    ("Warp history", "跃迁历史"),
    ("Import / Export", "导入 / 导出"),
    ("No warps yet", "还没有跃迁记录"),
    (
        "New warps are saved automatically. For the last 6 months, open Warp → View Details in the game. For older ones, import a Star Rail Station backup.",
        "新的跃迁会自动保存。最近 6 个月的记录，请在游戏内打开「跃迁 → 查看详情」。更早的记录可导入 Star Rail Station 备份。",
    ),("5-stars", "5 星"),
    ("4-stars", "4 星"),
    ("average 5-star pity", "平均 5 星保底"),
    ("won {won} of {played} 50/50s", "{played} 次小保底中命中 {won} 次"),
    ("Set pity", "设置保底"),
    ("Set the pity and guarantee from now on, when the history is missing pulls", "历史记录缺少跃迁时，设置从此往后的保底数和大保底状态"),
    ("Import a backup, or export the history", "导入备份，或导出历史记录"),
    ("  ·  seen live, not in the game's history yet", "  ·  实时记录，尚未出现在游戏历史中"),
    ("  ·  corrected", "  ·  已修正"),
    ("{name}  ·  pity {pity}{outcome}  ·  {when}{live}{edited}", "{name}  ·  保底 {pity}{outcome}  ·  {when}{live}{edited}"),
    ("Pity set to {set}", "保底设为 {set}"),
    ("Before the first pull: {set}", "首次跃迁之前：{set}"),
    ("Not yet in the game's history", "尚未出现在游戏历史中"),
    ("Correct its pity or 50/50", "修正保底或小保底结果"),
    ("The history may start partway, so its first pity can be short.", "历史记录可能不是从头开始，因此最早的保底数可能偏小。"),
    ("No pulls yet", "还没有跃迁记录"),
    ("Latest pulls", "最近跃迁"),
    ("Remove this correction", "移除此修正"),
    ("Corrected by hand", "已手动修正"),
    ("Authkey from {origin}, {ago} · valid ~24h", "认证密钥来自{origin}，{ago} · 有效期约 24 小时"),
    ("the game", "游戏"),
    ("the game's cache", "游戏缓存"),
    ("a pasted link", "粘贴的链接"),
    (
        "The authkey has expired. Open Warp → View Details in the game for a new one.",
        "认证密钥已过期。请在游戏内打开「跃迁 → 查看详情」获取新的认证密钥。",
    ),
    ("Open Warp → View Details in the game to sync.", "请在游戏内打开「跃迁 → 查看详情」进行同步。"),
    ("Last synced {at}", "上次同步：{at}"),
    ("Warp history link", "跃迁历史链接"),
    ("Paste a warp history link", "粘贴跃迁历史链接"),
    ("From game cache", "从游戏缓存获取"),
    ("{pulls} pulls in {requests} requests", "{pulls} 抽，共 {requests} 次请求"),
    (" (next check {time})", "（下次检查 {time}）"),
    ("{n} pending{when}", "{n} 抽待确认{when}"),
    ("Complete", "完整"),
    (
        "{missing} of {total} requests missing. Import a Star Rail Station backup to fill in older pulls.",
        "{total} 次请求中缺少 {missing} 次。导入 Star Rail Station 备份以补全更早的跃迁记录。",
    ),
    ("Backups and CSV files are imported into this account", "备份和 CSV 文件将导入到此账号"),
    ("The account to import backups and CSV files into", "要将备份和 CSV 文件导入到的账号"),
    ("A UID is 9 or 10 digits", "UID 为 9 或 10 位数字"),
    ("Import into", "导入到"),
    ("Game history", "游戏历史记录"),
    ("Import a .dat backup for older pulls", "导入 .dat 备份以补全更早的记录"),
    ("Export or re-import your history", "导出或重新导入你的历史记录"),
    (" · latest {date}", " · 最近 {date}"),
    (" · another account's", " · 属于其他账号"),
    ("{pulls} pulls{latest}{fits}", "{pulls} 抽{latest}{fits}"),
    ("Which profile is this account?", "哪个档案属于此账号？"),
    ("Several profiles could match UID {uid}. Duplicates are skipped.", "多个档案都可能匹配 UID {uid}，重复项将被跳过。"),

    // ---- pity corrections --------------------------------------------------------------------
    ("Pity Correction", "保底修正"),
    ("Auto", "自动"),
    ("4-star pity", "4 星保底"),
    ("Pity", "保底"),
    ("5-star pity", "5 星保底"),
    ("Next 5-star", "下个 5 星"),
    ("How its 50/50 went", "小保底结果"),
    ("Whether the next 5-star is guaranteed", "下个 5 星是否为大保底"),
    ("The pity you got {subject} at.", "获得 {subject} 时的保底数。"),
    (
        "Your pity before the first pull in your history. This will change the pity on your oldest pulls.",
        "历史中首次跃迁之前的保底数。这会改变最早几条跃迁记录的保底数。",
    ),
    (
        "Your pity right now. This won't change the pity on past pulls.",
        "你当前的保底数。这不会改变过去跃迁记录的保底数。",
    ),
    ("Pity now", "当前保底"),
    ("Before the first pull", "首次跃迁之前"),

    // ---- notices: files, dialogs and the optimizer's exports --------------------------------
    ("Save export", "保存导出"),
    ("JSON files", "JSON 文件"),
    ("Packet captures", "抓包文件"),
    ("Couldn't export", "无法导出"),
    ("The account's data isn't complete yet", "该账号的数据尚未完整"),
    ("Can't read that file", "无法读取该文件"),
    ("{name} isn't a capture file this version can read", "「{name}」不是此版本可读取的抓包文件"),
    ("Saved logs", "日志已保存"),
    ("Couldn't save logs", "无法保存日志"),
    ("Export saved", "导出已保存"),
    ("Couldn't save the export", "无法保存导出"),
    ("The update reported no changes", "更新未报告任何变更"),
    ("Only available on Windows", "仅 Windows 可用"),
    ("Syncing…", "正在同步…"),
    ("Looking in the game's cache…", "正在查找游戏缓存…"),
    ("Checking the link…", "正在检查链接…"),
    ("Import a Star Rail Station backup", "导入 Star Rail Station 备份"),
    ("Star Rail Station backups", "Star Rail Station 备份文件"),
    ("Export the warp history", "导出跃迁历史"),
    ("CSV files", "CSV 文件"),
    ("Import a warp history", "导入跃迁历史"),
    ("Save logs", "保存日志"),
    ("Choose a background image", "选择背景图片"),
    ("Images", "图片文件"),
    ("No complete login found. Start capturing before logging in.", "未找到完整的登录记录。请在登录游戏前开始抓包。"),
    ("No account found in that file", "该文件中未找到账号"),
    ("Couldn't show the file dialog", "无法显示文件选择对话框"),
    ("{text} isn't a number", "「{text}」不是数字"),
    ("A pity is from 1 to {most}", "保底数范围为 1 到 {most}"),
    (
        "Port {port} is in use. Close other copies or choose another port.",
        "端口 {port} 已被占用。请关闭其他实例，或选择其他端口。",
    ),
    (
        "\"{text}\" isn't a port, use a number from 0 to 65535",
        "「{text}」不是有效端口，请输入 0 到 65535 之间的数字",
    ),
    ("There's no folder to keep it in", "没有可用于保存数据的文件夹"),
    ("Couldn't open {path}: {error}", "无法打开 {path}：{error}"),
    ("Checking the authkey…", "正在验证认证密钥…"),
    ("Reading the backup…", "正在读取备份…"),
    ("Syncing {label} warps… {done}", "正在同步{label}跃迁… {done}"),
    ("Couldn't open the startup programs list: {error}", "无法打开开机启动程序列表：{error}"),
    ("Couldn't find where the app is: {error}", "无法确定应用所在位置：{error}"),
    ("Couldn't add the app to the startup programs: {error}", "无法将应用添加到开机启动项：{error}"),
    ("Couldn't remove the app from the startup programs: {error}", "无法从开机启动项中移除应用：{error}"),

    // ---- notices: the warp service's messages -------------------------------------------------
    ("No authkey found", "未找到认证密钥"),
    ("That isn't a warp history link", "这不是跃迁历史链接"),
    ("No warps on this account", "该账号没有跃迁记录"),
    ("The authkey has expired", "认证密钥已过期"),
    ("The authkey didn't work", "认证密钥无效"),
    ("Couldn't save the authkey", "无法保存认证密钥"),
    ("No authkey to sync with", "没有可用于同步的认证密钥"),
    ("That authkey belongs to another account", "该认证密钥属于另一个账号"),
    ("The authkey was refused", "认证密钥被拒绝"),
    ("Couldn't sync warps", "无法同步跃迁记录"),
    ("Warps synced", "跃迁记录已同步"),
    ("Couldn't save the synced warps", "无法保存已同步的跃迁记录"),
    ("The backup has no warps in it", "备份中没有跃迁记录"),
    ("Couldn't import that file", "无法导入该文件"),
    ("That profile is another account's", "该档案属于另一个账号"),
    ("Imported from Star Rail Station", "已从 Star Rail Station 导入"),
    ("Couldn't import the backup", "无法导入备份"),
    ("Couldn't read the warps to export", "无法读取要导出的跃迁记录"),
    ("Exported the warp history", "已导出跃迁历史"),
    ("Couldn't write the CSV", "无法写入 CSV 文件"),
    ("The file has no warps with ids in it", "文件中没有带 ID 的跃迁记录"),
    ("Those are another account's warps", "这些是另一个账号的跃迁记录"),
    ("Imported the warp history", "已导入跃迁历史"),
    ("Couldn't import the CSV", "无法导入 CSV 文件"),
    ("Couldn't save the change", "无法保存修改"),
    ("Open Warp → View Details in the game for a new one", "请打开游戏「跃迁 → 查看详情」获取新的认证密钥"),
    ("It needs to have an authkey in it", "链接中必须包含认证密钥"),
    (
        "Open Warp → View Details in the game while the archiver runs",
        "请在归档器运行时打开游戏「跃迁 → 查看详情」",
    ),
    ("It belongs to UID {other}", "它属于 UID {other}"),
    (
        "{error}. What synced so far is saved, the rest is tried again in a few minutes.",
        "{error}。已同步的部分已保存，其余部分会在几分钟后重试。",
    ),
    ("{n} new pulls", "新增 {n} 抽"),
    ("{n} live pulls confirmed", "已确认 {n} 条实时记录"),
    ("{n} still waiting for the history", "仍有 {n} 抽等待历史记录"),
    ("Already up to date", "已是最新"),
    ("Pull IDs don't match UID {uid}", "跃迁 ID 与 UID {uid} 不匹配"),
    ("{new} new pulls, {known} already saved", "新增 {new} 抽，{known} 抽已保存"),
    ("{pulls} pulls to {path}", "已导出 {pulls} 抽至 {path}"),
    ("It isn't a warp history: {error}", "这不是跃迁历史文件：{error}"),
    ("Pull {pull} doesn't match UID {uid}", "跃迁记录 {pull} 与 UID {uid} 不匹配"),
    (
        ", {n} without an id skipped (the game's history fills those in)",
        "，跳过 {n} 条没有 ID 的记录（游戏历史记录会补全它们）",
    ),

    // ---- what the history server says when a sync fails ---------------------------------------
    ("the authkey has expired", "认证密钥已过期"),
    ("the authkey was refused ({message})", "认证密钥被拒绝（{message}）"),
    ("the server asks to slow down", "服务器要求放慢请求速度"),
    ("couldn't reach the server: {message}", "无法连接服务器：{message}"),
    ("the server's answer didn't make sense: {message}", "服务器返回了无法解析的响应：{message}"),
    ("the server said {message} ({code})", "服务器返回：{message}（{code}）"),
    ("Address already in use", "地址已被占用"),

    // ---- the command line's own prompts --------------------------------------------------------
    ("Administrator rights are needed to capture packets", "抓包需要管理员权限"),
    (
        "Without Npcap, the archiver captures with Windows's own pktmon, which only works for administrators.",
        "没有 Npcap 时，归档器会使用 Windows 自带的 pktmon 抓包，而它仅管理员可用。",
    ),
    (
        "If you'd rather not, install Npcap from https://npcap.com and use the archiver from",
        "如果不想使用管理员权限，请从 https://npcap.com 安装 Npcap，并使用以下地址的归档器：",
    ),
    (
        "If you'd rather not, install Npcap from https://npcap.com and start the archiver again.",
        "如果不想使用管理员权限，请从 https://npcap.com 安装 Npcap 后重新启动归档器。",
    ),
    ("Restart as administrator? (Y/n): ", "是否以管理员身份重启？(Y/n)： "),
    ("skipped writing output", "已跳过写入输出"),
    ("wrote logs to {path}", "日志已写入 {path}"),
    ("WebSocket server starting on port {port}…", "WebSocket 服务器正在端口 {port} 启动…"),
    (
        "Could not start the WebSocket server on port {port}: {error}",
        "无法在端口 {port} 启动 WebSocket 服务器：{error}",
    ),
    ("Cannot start capturing: {error}", "无法开始抓包：{error}"),
    (
        "WebSocket streaming enabled - capture will run until manually stopped",
        "已启用 WebSocket 流式传输——抓包会持续运行，直到手动停止",
    ),
    ("listening with a timeout of {seconds} seconds…", "正在监听，超时时间为 {seconds} 秒…"),
    (
        "instructions: go to main menu screen and go to the \"Click to Start\" screen",
        "请进入游戏主菜单，并停留在「点击开始」界面",
    ),
    ("Auto-selected account for WebSocket streaming", "已为 WebSocket 流式传输自动选择账号"),
    ("detected login end, assume initialization is finished", "检测到登录结束，视为初始化完成"),
    (
        "This game version is not supported yet. It usually takes a few days for Reliquary Archiver to get updated for new versions. Please try again at a later point.",
        "暂不支持此游戏版本。归档器通常需要几天时间来适配新版本，请稍后再试。",
    ),
    ("retrieved all relevant packets, stop listening", "已获取所有相关数据包，停止监听"),
    ("not keeping warps: {why}", "未保存跃迁记录：{why}"),
    ("exporting collected data", "正在导出收集到的数据"),
    ("wrote output to {path}", "已输出到 {path}"),
    ("Failed to write to {path}: {error}", "无法写入 {path}：{error}"),
    ("No alternative path selected, aborting write", "未选择其他路径，已中止写入"),
    ("Select output file location", "选择输出文件位置"),
    ("could not open capture source: {error}", "无法打开抓包源：{error}"),
    ("could not apply capture filter: {error}", "无法应用抓包过滤器：{error}"),
    ("capture failed: {error}", "抓包失败：{error}"),
    (
        "Address already in use, please close any other instances of the application or try another address",
        "地址已被占用，请关闭其他应用实例或尝试其他地址",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_locales_pick_chinese_and_the_rest_english() {
        assert_eq!(Language::from_locale("zh_CN.UTF-8"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("zh-Hans-CN"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("zh_TW"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("zh"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("en_US.UTF-8"), Some(Language::English));
        assert_eq!(Language::from_locale("C"), None);
        assert_eq!(Language::from_locale("POSIX"), None);
        assert_eq!(Language::from_locale("fr_FR.UTF-8"), None);
        assert_eq!(Language::from_locale("ja_JP:zh_CN"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("(\n    \"zh-Hans-CN\",\n    \"en-US\"\n)"), Some(Language::Chinese));
        assert_eq!(Language::from_locale("( \"en-US\", \"zh-Hans-CN\" )"), Some(Language::English));
        assert_eq!(Language::from_langid(0x0804), Language::Chinese);
        assert_eq!(Language::from_langid(0x0404), Language::Chinese);
        assert_eq!(Language::from_langid(0x0409), Language::English);
    }

    #[test]
    fn the_system_language_comes_from_the_environment_then_the_platform() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |key: &str| vars.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_string())
        };
        assert_eq!(
            system_language_from(env(&[("LC_ALL", "zh_CN.UTF-8")]), || Some(Language::English)),
            Language::Chinese
        );
        assert_eq!(
            system_language_from(env(&[("LANG", "en_US.UTF-8")]), || Some(Language::Chinese)),
            Language::English
        );
        assert_eq!(
            system_language_from(env(&[("LANG", "C")]), || Some(Language::Chinese)),
            Language::Chinese
        );
        assert_eq!(system_language_from(env(&[]), || Some(Language::Chinese)), Language::Chinese);
        assert_eq!(system_language_from(env(&[]), || None), Language::English);
    }

    #[test]
    fn templates_fill_named_placeholders() {
        let args = [("version", "1.2.3".to_string())];
        assert_eq!(format_template("Version {version} is available", &args), "Version 1.2.3 is available");
        assert_eq!(format_template("版本 {version} 可用", &args), "版本 1.2.3 可用");
        assert_eq!(format_template("a {{literal}} {unknown} {version}", &args), "a {literal} {unknown} 1.2.3");
    }

    #[test]
    fn catalog_has_no_duplicates_or_empty_wording() {
        let mut seen = std::collections::HashSet::new();
        for &(english, chinese) in CATALOG {
            assert!(!english.is_empty(), "empty English entry");
            assert!(!chinese.is_empty(), "empty Chinese wording for {english:?}");
            assert!(seen.insert(english), "duplicate catalog entry {english:?}");
        }
    }

    #[test]
    fn every_translation_keeps_the_placeholders_its_template_takes() {
        fn placeholders(text: &str) -> std::collections::BTreeSet<&str> {
            let mut names = std::collections::BTreeSet::new();
            let mut rest = text;
            while let Some(start) = rest.find('{') {
                rest = &rest[start + 1..];
                let Some(end) = rest.find('}') else { break };
                let name = &rest[..end];
                if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.is_empty() {
                    names.insert(name);
                }
                rest = &rest[end + 1..];
            }
            names
        }
        for &(english, chinese) in CATALOG {
            assert_eq!(
                placeholders(english),
                placeholders(chinese),
                "placeholders differ for {english:?}"
            );
        }
    }
}
