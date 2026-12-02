# PR 提交概要 / Pull Request Summary

> 本文件是提交 PR 时复制粘贴用的概要，提交后可从仓库删除（属 untracked 文件，不会被误提交进 diff）。
> This file is a copy-paste helper for the PR; delete it after submitting (it is untracked, so it will not be swept into the diff).

---

## 标题 / Title

```
feat(rgui): 增加 i18n 语言资源层，支持中文界面（默认中文）
```

```
feat(rgui): add i18n resource layer with Chinese UI (default zh-CN)
```

## 提交信息 / Commit Message

```
feat(rgui): add i18n resource layer, default to Chinese UI

- Add src/rgui/i18n.rs: Language enum + t() lookup, en/zh tables (79 keys)
- Add Settings.language field + SettingsMessage::LanguageChanged
- Add language switcher (中文 / English) to Settings → Misc tab
- Localize all static GUI text across view/screens/components
- Keep brand name "Reliquary Archiver" and log output in English
```

---

## PR 描述（中文）

### 概述

为 GUI 界面建立 i18n 语言资源层，新增中文界面，**默认语言为中文**，可在设置面板自由切换中/英。仅处理静态界面文案，不涉及运行时日志输出。

### 变更内容

**新增**

| 文件 | 说明 |
|---|---|
| `src/rgui/i18n.rs` | 语言资源层：`enum Language { Chinese, English }` + `fn t(key) -> &'static str`，en/zh 各 79 个 key，缺失时安全回退（zh→en→key，不 panic） |

**修改（11 个文件）**

| 文件 | 变更 |
|---|---|
| `src/rgui/settings.rs` | `Settings` 增加 `language: Language` 字段（`Language::default()` = 中文），随设置持久化 |
| `src/rgui/messages.rs` | `SettingsMessage` 增加 `LanguageChanged(Language)` 变体 |
| `src/rgui/mod.rs` | 声明 `pub mod i18n;`；托盘右键菜单（显示窗口/最小化到托盘/退出）改为 `lang.t()` |
| `src/rgui/view.rs` | WebSocket 状态、连接统计、日志级别、导出按钮、更新检测文案接入 i18n |
| `src/rgui/screens/waiting.rs` | 等待登录界面文案 + 抓包文件对话框过滤名/标题接入 i18n |
| `src/rgui/screens/active.rs` | 账号、中断提示、版本不支持提示、四类统计标签、已连接文案接入 i18n；`stalled_notice` 改收 `&Store` |
| `src/rgui/components/settings_modal.rs` | 全部设置项 label/描述 + 背景图/适应模式/面板标签接入 i18n；Misc 面板新增「中文 / English」语言切换器 |
| `src/rgui/components/update.rs` | 更新弹窗文案接入 i18n；签名增加 `lang` 参数 |
| `src/rgui/components/file_download.rs` | 导出下载提示接入 i18n；签名增加 `lang` 参数 |
| `src/rgui/components/log_view.rs` | “Show more” 文案接入 i18n；签名增加 `lang` 参数 |
| `src/rgui/handlers.rs` | 保存对话框过滤名 `"JSON files"` 改用 `language.t("filetype.json")` |

### 设计决策（取舍说明）

- **默认中文**，`Settings.language` 持久化，重启后保持用户选择。
- **品牌名保留英文**：窗口标题、托盘 tooltip 的 `"Reliquary Archiver"` 不译（品牌一致性）。
- **日志不译**：`info!/warn!/error!` 输出保持英文，便于定位上游 issue。
- **不译项**：URL 字面量（`ws://0.0.0.0:`、`/ws`）、符号/emoji（`✕`/`⏳`/`🎉`）、文件大小单位（B/KB/MB）、语言切换器内名（中文/English 直接显示内名，不经过翻译表）。
- **兼容 Rust 2024 edition**：`format!` 格式串必须为字面量，含占位符的翻译串改用 `.replace()/.replacen()` 链式替换；`Task::future(async {…})` 捕获 `lang` 需 `async move` 以满足 `'static`。

### 验证

| 命令 | 结果 |
|---|---|
| `cargo check --features "gui,pcap"` | ✅ exit 0 |
| `cargo build --features "gui,pcap"` | ✅ exit 0（25.3 MB） |
| `cargo build --no-default-features --features "gui,pktmon"` | ✅ exit 0（25.4 MB） |

> 注：编译期有 2 条与本次改动无关的既有 warning（`unused dependency ctrlc` / `ureq`），在 `gui` 特性下未使用。

---

## PR Description (English)

### Summary

Adds an i18n resource layer to the GUI with a Chinese localization, enabled by default. Users can switch between 中文 and English from the settings panel. Only static UI text is localized; runtime log output remains in English.

### Changes

**New**

| File | Description |
|---|---|
| `src/rgui/i18n.rs` | Language resource layer: `enum Language { Chinese, English }` (default `Chinese`) + `fn t(key) -> &'static str`, with 79 keys in both `en()` and `zh()` tables. Safe fallback (zh → en → key) so an unknown key never panics. |

**Modified (11 files)**

| File | Change |
|---|---|
| `src/rgui/settings.rs` | Add `language: Language` field to `Settings` (`Language::default()` = Chinese), persisted with the other settings |
| `src/rgui/messages.rs` | Add `SettingsMessage::LanguageChanged(Language)` variant |
| `src/rgui/mod.rs` | Declare `pub mod i18n;`; localize the tray context menu (Show Window / Minimize to Tray / Quit) |
| `src/rgui/view.rs` | Localize WebSocket status, connection stats, log-level labels, Export button, update-check text |
| `src/rgui/screens/waiting.rs` | Localize the waiting screen + capture-file dialog filter/title |
| `src/rgui/screens/active.rs` | Localize account, stall notice, unsupported-version notice, stat labels, connected text; `stalled_notice` now takes `&Store` |
| `src/rgui/components/settings_modal.rs` | Localize all settings labels/descriptions, background image, fit mode, panel tabs; add a 中文/English language switcher to the Misc tab |
| `src/rgui/components/update.rs` | Localize the update modal; add `lang` parameter |
| `src/rgui/components/file_download.rs` | Localize download hints; add `lang` parameter |
| `src/rgui/components/log_view.rs` | Localize "Show more"; add `lang` parameter |
| `src/rgui/handlers.rs` | Localize the `"JSON files"` save-dialog filter via `language.t("filetype.json")` |

### Design notes

- Defaults to Chinese; `Settings.language` persists across restarts.
- Brand name "Reliquary Archiver" (window title + tray tooltip) stays in English.
- Log messages (`info!`/`warn!`/`error!`) are intentionally not translated.
- Not translated: URL literals (`ws://0.0.0.0:`, `/ws`), symbols/emoji (`✕`/`⏳`/`🎉`), byte-size units (B/KB/MB), and the language switcher's endonyms.
- Rust 2024 edition compatibility: `format!` format strings must be literals, so interpolated translation strings use `.replace()/.replacen()`; `Task::future(async {…})` capturing `lang` requires `async move` to satisfy `'static`.

### Testing

| Command | Result |
|---|---|
| `cargo check --features "gui,pcap"` | ✅ exit 0 |
| `cargo build --features "gui,pcap"` | ✅ exit 0 (25.3 MB) |
| `cargo build --no-default-features --features "gui,pktmon"` | ✅ exit 0 (25.4 MB) |

> Two pre-existing warnings unrelated to this change remain (`unused dependency ctrlc` / `ureq` under the `gui` feature).
