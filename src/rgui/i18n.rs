//! Localization (i18n) for user-facing GUI strings.
//!
//! The GUI can be shown in English or Simplified Chinese. Strings are looked up by a short,
//! stable key through [`Language::t`]. Missing Chinese translations fall back to the English
//! string, and unknown keys fall back to the key itself, so a typo in a key never panics the
//! renderer.

/// The language the GUI is displayed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Language {
    /// Simplified Chinese (default)
    #[default]
    Chinese,
    /// English
    English,
}

impl Language {
    /// Returns the translation of `key` in this language.
    pub fn t(self, key: &'static str) -> &'static str {
        match self {
            Language::English => en(key),
            Language::Chinese => zh(key),
        }
    }
}

/// English translations (the canonical source strings).
fn en(key: &'static str) -> &'static str {
    match key {
        // Main view
        "help" => "have questions or issues?",
        "ws.starting" => "starting server...",
        "ws.clients.one" => "ws://localhost:{}/ws ({} client)",
        "ws.clients.many" => "ws://localhost:{}/ws ({} clients)",
        "ws.clients.none" => "ws://localhost:{}/ws (no clients)",
        "ws.failed" => "failed to start server: {}",
        "conn.connected" => "connected, {}/{} pkts/cmds received",
        "conn.disconnected" => "disconnected",
        "log.info" => "Info",
        "log.debug" => "Debug",
        "log.trace" => "Trace",
        "export" => "Export",
        "update.checking" => "Checking for updates...",

        // Waiting screen
        "waiting.title" => "Waiting for login...",
        "waiting.instructions" => "Please log into the game. If you are already in-game, you must log out and log back in.",
        "waiting.alternative" => "Alternatively, if you have a packet capture file, you can upload it.",
        "upload.capture" => "Upload capture",
        "capture.filter" => "Packet Capture",
        "capture.dialog" => "Select packet capture file",

        // Active screen
        "account" => "Account:",
        "stalled.title" => "Capture interrupted",
        "stalled.body" => "Some game data was missed, so the rest of this login can't be read. Log out to the title screen and log back in to capture again.",
        "check.updates" => "Check for updates",
        "unsupported.title" => "Unsupported Game Version",
        "unsupported.body1" => "This version of Reliquary Archiver is not yet compatible with the latest game version.",
        "unsupported.body2" => "Every new game version requires an update, which may not be available yet.",
        "unsupported.body3" => "Please check Discord and/or the Optimizer website for status updates.",
        "stat.relics" => "Relics",
        "stat.characters" => "Characters",
        "stat.light_cones" => "Light Cones",
        "stat.materials" => "Materials",
        "connected" => "Connected!",

        // Settings modal
        "settings.title" => "Settings",
        "settings.port.label" => "Configure Websocket port",
        "settings.port.explain" => "Setting port to 0 will make windows assign you a port of its choosing.",
        "settings.port.restart" => "Restart server",
        "settings.image.select" => "Select Image",
        "settings.image.filter" => "Image files",
        "settings.image.dialog" => "Select background image",
        "settings.image.label" => "Background Image",
        "settings.image.current" => "Current: {}",
        "settings.image.none" => "None",
        "settings.fit.fill" => "Fill",
        "settings.fit.contain" => "Contain",
        "settings.fit.cover" => "Cover",
        "settings.fit.scaledown" => "Scale Down",
        "settings.fit.none" => "None",
        "settings.fit.label" => "Image Fit Mode",
        "settings.opacity.label" => "Background Opacity",
        "settings.text_shadow" => "Text Shadow",
        "settings.text_shadow.desc" => "Add a text-shadow to text for better readability",
        "settings.update_auto" => "Update Automatically",
        "settings.update_auto.desc" => "When an update is available, update automatically without waiting for confirmation",
        "settings.tray_close" => "Minimize to Tray on Close",
        "settings.tray_close.desc" => "Hide to system tray instead of closing when clicking the X button",
        "settings.tray_minimize" => "Minimize to Tray on Minimize",
        "settings.tray_minimize.desc" => "Hide to system tray instead of taskbar when minimizing",
        "settings.run_on_start" => "Run on startup",
        "settings.run_on_start.desc" => "Run automatically when your computer starts",
        "settings.start_minimized" => "Start minimized",
        "settings.start_minimized.desc" => "The app will launch already minimized to the taskbar/system tray",
        "settings.panel.graphics" => "Graphics",
        "settings.panel.update" => "Update",
        "settings.panel.misc" => "Misc",
        "settings.language.label" => "Language",

        // Update modal
        "update.updating" => "Updating...",
        "update.available" => "Update Available!",
        "update.wait" => "Please wait while the update is being installed...",
        "update.current" => "Current version:",
        "update.new" => "New version:",
        "update.now" => "Update Now",
        "update.later" => "Later",

        // File download component
        "download.outdated" => "Export is out of date. Please refresh.",
        "download.not_ready" => "Export not ready",

        // Log viewer
        "log.show_more" => "Show more ({})",

        // Tray menu
        "tray.show" => "Show Window",
        "tray.minimize" => "Minimize to Tray",
        "tray.quit" => "Quit",

        // Save dialog filter
        "filetype.json" => "JSON files",

        _ => key,
    }
}

/// Simplified Chinese translations. Falls back to English for anything not yet translated.
fn zh(key: &'static str) -> &'static str {
    match key {
        // Main view
        "help" => "有问题或疑问吗？",
        "ws.starting" => "正在启动服务器...",
        "ws.clients.one" => "ws://localhost:{}/ws（{} 个客户端）",
        "ws.clients.many" => "ws://localhost:{}/ws（{} 个客户端）",
        "ws.clients.none" => "ws://localhost:{}/ws（无客户端）",
        "ws.failed" => "启动服务器失败：{}",
        "conn.connected" => "已连接，已接收 {}/{} 个包/命令",
        "conn.disconnected" => "未连接",
        "log.info" => "信息",
        "log.debug" => "调试",
        "log.trace" => "跟踪",
        "export" => "导出",
        "update.checking" => "正在检查更新...",

        // Waiting screen
        "waiting.title" => "等待登录...",
        "waiting.instructions" => "请登录游戏。如果你已经在游戏中，需要先退出到标题界面再重新登录。",
        "waiting.alternative" => "或者，如果你有抓包文件，也可以上传。",
        "upload.capture" => "上传抓包",
        "capture.filter" => "抓包文件",
        "capture.dialog" => "选择抓包文件",

        // Active screen
        "account" => "账号：",
        "stalled.title" => "捕获已中断",
        "stalled.body" => "部分游戏数据已丢失，本次登录的剩余部分无法读取。请退出到标题界面并重新登录以再次捕获。",
        "check.updates" => "检查更新",
        "unsupported.title" => "不支持的游戏版本",
        "unsupported.body1" => "此版本的 Reliquary Archiver 尚不兼容最新的游戏版本。",
        "unsupported.body2" => "每次游戏版本更新都需要相应更新，而更新可能尚未发布。",
        "unsupported.body3" => "请查看 Discord 和/或优化器网站以了解最新状态。",
        "stat.relics" => "遗器",
        "stat.characters" => "角色",
        "stat.light_cones" => "光锥",
        "stat.materials" => "材料",
        "connected" => "已连接！",

        // Settings modal
        "settings.title" => "设置",
        "settings.port.label" => "配置 WebSocket 端口",
        "settings.port.explain" => "将端口设为 0 会让系统自动分配一个端口。",
        "settings.port.restart" => "重启服务器",
        "settings.image.select" => "选择图片",
        "settings.image.filter" => "图片文件",
        "settings.image.dialog" => "选择背景图片",
        "settings.image.label" => "背景图片",
        "settings.image.current" => "当前：{}",
        "settings.image.none" => "无",
        "settings.fit.fill" => "填充",
        "settings.fit.contain" => "适应",
        "settings.fit.cover" => "覆盖",
        "settings.fit.scaledown" => "缩小",
        "settings.fit.none" => "原始",
        "settings.fit.label" => "图片适应模式",
        "settings.opacity.label" => "背景不透明度",
        "settings.text_shadow" => "文字阴影",
        "settings.text_shadow.desc" => "为文字添加阴影以提高可读性",
        "settings.update_auto" => "自动更新",
        "settings.update_auto.desc" => "有可用更新时自动更新，无需等待确认",
        "settings.tray_close" => "关闭时最小化到托盘",
        "settings.tray_close.desc" => "点击 X 按钮时隐藏到系统托盘，而不是退出",
        "settings.tray_minimize" => "最小化时最小化到托盘",
        "settings.tray_minimize.desc" => "最小化时隐藏到系统托盘，而不是任务栏",
        "settings.run_on_start" => "开机启动",
        "settings.run_on_start.desc" => "在计算机启动时自动运行",
        "settings.start_minimized" => "启动时最小化",
        "settings.start_minimized.desc" => "应用启动时即最小化到任务栏/系统托盘",
        "settings.panel.graphics" => "图形",
        "settings.panel.update" => "更新",
        "settings.panel.misc" => "其他",
        "settings.language.label" => "语言",

        // Update modal
        "update.updating" => "正在更新...",
        "update.available" => "有可用更新！",
        "update.wait" => "正在安装更新，请稍候...",
        "update.current" => "当前版本：",
        "update.new" => "新版本：",
        "update.now" => "立即更新",
        "update.later" => "稍后",

        // File download component
        "download.outdated" => "导出已过期，请刷新。",
        "download.not_ready" => "导出尚未就绪",

        // Log viewer
        "log.show_more" => "显示更多（{}）",

        // Tray menu
        "tray.show" => "显示窗口",
        "tray.minimize" => "最小化到托盘",
        "tray.quit" => "退出",

        // Save dialog filter
        "filetype.json" => "JSON 文件",

        _ => en(key),
    }
}
