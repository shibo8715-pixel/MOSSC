//! 多语言文案层：内置简体中文 / 美式英语，并支持安装外部语言包。
//!
//! 界面主干标签显式调用 `tr("中文")` / `tr_static("中文")`；外部语言包以中文原文为键
//! 覆盖译文，未收录的条目自动回退中文，避免出现空白或半截句子。

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use mossc_app::LanguagePackageInfo;

#[derive(Default)]
struct LangState {
    en: bool,
    /// 外部语言包：中文原文 → 译文（字符串在切换语言时一次性泄漏为 `'static`，
    /// 保证大量既有的 `tr_static -> &'static str` 调用点无需改动；每次切语言只有数百条）。
    custom: Option<HashMap<&'static str, &'static str>>,
}

fn lang_state() -> &'static RwLock<LangState> {
    static CELL: OnceLock<RwLock<LangState>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(LangState::default()))
}

pub fn set_language(raw: &str) {
    set_language_with_packages(raw, &[]);
}

/// 按语言代码应用内置语言或已安装语言包；未知代码回退简体中文。
pub fn set_language_with_packages(raw: &str, packages: &[LanguagePackageInfo]) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase().replace('_', "-");
    let (en, custom): (bool, Option<HashMap<&'static str, &'static str>>) =
        if matches!(lower.as_str(), "en-us" | "en" | "english" | "英语" | "美式英语") {
            (true, None)
        } else if matches!(lower.as_str(), "zh-cn" | "zh" | "中文" | "简体中文" | "") {
            (false, None)
        } else if let Some(pkg) = packages
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(trimmed) || p.name.trim() == trimmed)
        {
            let mut map = HashMap::with_capacity(pkg.translations.len());
            for (k, v) in &pkg.translations {
                let ks: &'static str = Box::leak(k.clone().into_boxed_str());
                let vs: &'static str = Box::leak(v.clone().into_boxed_str());
                map.insert(ks, vs);
            }
            (false, Some(map))
        } else {
            (false, None)
        };
    if let Ok(mut guard) = lang_state().write() {
        guard.en = en;
        guard.custom = custom;
    }
}

pub fn is_en() -> bool {
    lang_state().read().map(|s| s.en).unwrap_or(false)
}

pub fn is_custom_language() -> bool {
    lang_state()
        .read()
        .map(|s| s.custom.is_some())
        .unwrap_or(false)
}

/// 把中文主文案翻译为当前语言；未收录则原样返回中文。
pub fn tr(zh: &str) -> String {
    if let Ok(guard) = lang_state().read() {
        if guard.en {
            return translate(zh).map(str::to_owned).unwrap_or_else(|| zh.to_owned());
        }
        if let Some(custom) = guard.custom.as_ref() {
            if let Some(value) = custom.get(zh) {
                return (*value).to_owned();
            }
        }
    }
    zh.to_owned()
}

pub fn tr_static(zh: &'static str) -> &'static str {
    if let Ok(guard) = lang_state().read() {
        if guard.en {
            return static_translate(zh).unwrap_or(zh);
        }
        if let Some(custom) = guard.custom.as_ref() {
            if let Some(value) = custom.get(zh) {
                return *value;
            }
        }
    }
    zh
}

fn translate(zh: &str) -> Option<&'static str> {
    static_translate(zh)
}

fn static_translate(zh: &str) -> Option<&'static str> {
    if let Some((_, en)) = NEW_LABEL_TRANSLATIONS.iter().find(|(k, _)| *k == zh) {
        return Some(en);
    }
    Some(match zh {
        // 顶栏与菜单
        "设置" => "Settings",
        "主题" => "Theme",
        "语言" => "Language",
        "N网" => "Nexus",
        "文件" => "File",
        "视图" => "View",
        "工具" => "Tools",
        "刷新列表" => "Refresh lists",
        "折叠全部分组符" => "Collapse all group separators",
        "展开全部分组符" => "Expand all group separators",
        "启动诊断" => "Launch diagnostics",
        "MOSSC · 模组管理器" => "MOSSC · Mod Manager",
        "查看软件设置" => "Open settings",
        // 标签页
        "插件" => "Plugins",
        "封装包" => "Archives",
        "数据" => "Data",
        "存档" => "Saves",
        "下载" => "Downloads",
        // 依赖与前置检查
        "依赖与前置检查" => "Dependency & prerequisite checks",
        "依赖与前置检查：未发现问题" => "Dependency & prerequisite checks: no issues found",
        "汇总缺失前置模组、缺失 Master、排序异常与插件检查结果" => {
            "Summarizes missing prerequisite mods, missing masters, load order anomalies and plugin checks"
        }
        "汇总依赖与前置检查、缺失 Master、排序异常与其他警告" => {
            "Summarizes dependency and prerequisite checks, missing masters, load order anomalies and other warnings"
        }
        "未发现依赖、缺失或排序问题" => "No dependency, missing file or load order issues found",
        "其他警告" => "Other warnings",
        "缺失前置模组" => "Missing prerequisite mod",
        "缺失 Master" => "Missing master",
        "缺失插件文件" => "Missing plugin file",
        "排序异常" => "Load order anomaly",
        "插件文件头异常" => "Plugin header error",
        // 诊断包与 MO2 迁移导入
        "诊断包" => "Diagnostics package",
        "导出诊断包" => "Export diagnostics package",
        "导出模组清单" => "Export mod list",
        "可分享模组清单" => "Shareable mod list",
        "打开诊断目录" => "Open diagnostics folder",
        "上次导出" => "Last export",
        "导出当前配置档案的可分享纯文本清单：已启用模组的名称、优先级、版本与 N 网 ID，以及插件顺序；不包含本机路径、账号、API Key 或 Cookie。" => {
            "Export a shareable plain-text list for the current profile: enabled mod names, priorities, versions and Nexus IDs, plus plugin order. It never includes local paths, accounts, API keys or cookies."
        }
        "导出位置：数据根下的 diagnostics 文件夹（带 UTC 时间戳的 MOSSC-modlist-*.txt）。" => {
            "Exported to the diagnostics folder under the data root (MOSSC-modlist-*.txt with a UTC timestamp)."
        }
        "撤回" => "Undo",
        "前进" => "Redo",
        "把日志、模组列表、插件顺序、实例信息与系统环境打成一个 ZIP 压缩包，出问题时可直接发给排查人员；压缩包不包含账号、API Key 或 Cookie。" => {
            "Pack logs, mod list, plugin order, instance info and system environment into a single ZIP you can send for troubleshooting. The package never includes accounts, API keys or cookies."
        }
        "导出位置：数据根下的 diagnostics 文件夹（带 UTC 时间戳的 MOSSC-diagnostics-*.zip）。" => {
            "Exported to the diagnostics folder under the data root (MOSSC-diagnostics-*.zip with a UTC timestamp)."
        }
        "一键导出诊断包，以及日志、USVFS 与 LOOT 数据目录等只读诊断信息。" => {
            "One-click diagnostics package export, plus read-only diagnostics such as logs, USVFS and LOOT data folders."
        }
        "当前实例与运行环境只读信息，以及从 MO2 迁移导入。" => {
            "Read-only current instance and environment info, plus MO2 migration import."
        }
        "从 MO2 迁移导入" => "Import from MO2",
        "选择 MO2 数据根目录并导入…" => "Choose MO2 data root and import…",
        "选择 MO2 数据根目录（包含 mods、overwrite、downloads、profiles 和 webcache 文件夹），MOSSC 会将其复制到本管理器的数据根目录 Mossc Mod（包含 mods、overwrite、downloads、instance、profiles、cache 和 tool 文件夹），并将 C 盘的游戏实例配置复制到 instance 文件夹。普通导入不会改动原 MO2 数据文件和 C 盘游戏文件；勾选“彻底导入”后，会删除原 MO2 数据和 C 盘游戏数据，由 MOSSC 彻底接管全部数据。" => {
            "Choose the MO2 data root folder (containing mods, overwrite, downloads, profiles and webcache). MOSSC copies it into this manager's data root, Mossc Mod (containing mods, overwrite, downloads, instance, profiles, cache and tool), and copies the C-drive game instance configuration into the instance folder. A normal import leaves the original MO2 data files and C-drive game files untouched. With Thorough import enabled, the original MO2 data and C-drive game data are deleted so MOSSC takes over all data completely."
        }
        "彻底导入（复制后删除原 MO2 数据和 C 盘游戏数据）" => {
            "Thorough import (delete original MO2 data and C-drive game data after copying)"
        }
        "复制完成后，删除原 MO2 数据和 C 盘游戏数据；删除后无法恢复，点击导入后会再次确认。" => {
            "After copying completes, the original MO2 data and C-drive game data are deleted. This cannot be undone; you will be asked to confirm again after choosing import."
        }
        "导入后可在顶栏实例下拉中切换使用。" => {
            "After importing, switch to it from the instance dropdown in the top bar."
        }
        "彻底导入 MO2 数据" => "Thoroughly import MO2 data",
        "彻底导入并删除原数据" => "Thoroughly import and delete original data",
        "导入为 MOSSC 实例" => "Import as MOSSC instance",
        // 实例游戏 INI 受控编辑
        "编辑 Skyrim.ini" => "Edit Skyrim.ini",
        "编辑 SkyrimPrefs.ini" => "Edit SkyrimPrefs.ini",
        "编辑 SkyrimCustom.ini" => "Edit SkyrimCustom.ini",
        "（文件尚不存在，保存后创建）" => " (file does not exist yet; it will be created on save)",
        "仅编辑当前实例 game-config 下的该文件；未识别的节、键与注释保持原样，保存时保留原编码与行尾。" => {
            "Only this file under the current instance's game-config folder is edited; unrecognized sections, keys and comments are kept intact, and the original encoding and line endings are preserved on save."
        }
        "在此输入 INI 内容…" => "Enter INI content…",
        // 侧栏
        "主操作" => "Launch",
        "工作区" => "Workspace",
        "安装模组" => "Install mod",
        "浏览模组" => "Browse mods",
        "管理实例" => "Manage instance",
        "切换实例" => "Switch instance",
        "切换档案" => "Switch profile",
        "当前实例" => "Current instance",
        "当前" => "Current",
        "没有可用实例" => "No instances available",
        "没有可用档案" => "No profiles available",
        "实例" => "Instance",
        "刷新" => "Refresh",
        "配置可执行程序" => "Configure executables",
        "通知" => "Notifications",
        "运行信息" => "Run info",
        "配置档案" => "Profile",
        "试验版 V1.0" => "Experimental V1.0",
        "管理档案" => "Manage profiles",
        "声明" => "Statement",
        "开源协议、感谢声明与说明文档" => "Licenses, acknowledgements and documentation",
        "MOSSC 模组管理器 · 声明" => "MOSSC Mod Manager · Statement",
        "一、说明文档" => "I. Documentation",
        "二、开源协议" => "II. Open Source License",
        "三、感谢声明" => "III. Acknowledgements",
        "四、安全声明" => "IV. Security Statement",
        "重命名" => "Rename",
        "移除" => "Remove",
        "选择" => "Select",
        "创建新实例" => "Create new instance",
        "打开配置" => "Open Config",
        "切换到此实例" => "Switch to this instance",
        "浏览游戏位置" => "Browse game location",
        // 模组工具栏
        "筛选模组…" => "Filter mods…",
        "筛选插件…" => "Filter plugins…",
        "无分组" => "No group",
        "全部模组" => "All mods",
        "全部检查更新" => "Check all updates",
        "全部更新…" => "Update all…",
        "全部更新" => "Update all",
        "开始更新" => "Start update",
        "检查更新" => "Check for updates",
        "更新此模组…" => "Update this mod…",
        "取消更新任务" => "Cancel update task",
        "还原模组排序备份" => "Restore mod order backup",
        "还原插件排序备份" => "Restore plugin order backup",
        "点击上方存档查看信息" => "Click a save above to view details",
        "全部展开" => "Expand all",
        "全部折叠" => "Collapse all",
        "启用所有" => "Enable all",
        "禁用所有" => "Disable all",
        "创建分组符…" => "Create group separator…",
        "还原排序" => "Restore order",
        "模组" => "Mods",
        "备注" => "Notes",
        "版本" => "Version",
        "优先级" => "Priority",
        // 插件工具
        "全部插件" => "All plugins",
        "来自模组的插件" => "Plugins from mods",
        "游戏本体（本体 / DLC / CC）" => "Game base (master / DLC / CC)",
        "强制加载或强制启用" => "Forced load / forced enabled",
        "已禁用插件" => "Disabled plugins",
        "缺失或异常插件" => "Missing or broken plugins",
        "脏插件（ITM / UDR / NAV）" => "Dirty plugins (ITM / UDR / NAV)",
        "全部分组" => "All groups",
        "来自模组" => "From mods",
        "游戏本体" => "Game base",
        "强制插件" => "Forced",
        "已禁用" => "Disabled",
        "缺失/异常" => "Missing / broken",
        "脏插件" => "Dirty",
        "插件分组筛选（与搜索叠加，不写盘）" => "Plugin group filter",
        // 对话框通用
        "取消" => "Cancel",
        "关闭" => "Close",
        "保存并重载" => "Save & reload",
        "软件设置" => "Settings",
        "新建模组" => "New empty mod",
        "新建分组符" => "New group separator",
        "重命名分组符" => "Rename group separator",
        "创建" => "Create",
        "保存" => "Save",
        "实例信息" => "Instance info",
        "模组信息" => "Mod info",
        "安装封装包" => "Install archive",
        "确认" => "Confirm",
        "名称" => "Name",
        "路径" => "Path",
        "状态" => "State",
        "操作" => "Action",
        "大小" => "Size",
        "来源" => "Source",
        "当前档案" => "Current profile",
        "游戏目录" => "Game directory",
        "模组目录" => "Mods directory",
        "Overwrite 目录" => "Overwrite directory",
        "档案目录" => "Profile directory",
        "实例配置文件" => "Instance config file",
        "数据根" => "Data root",
        "设置文件" => "Settings file",
        "新建" => "New",
        "复制" => "Copy",
        "删除" => "Delete",
        "恢复" => "Restore",
        "备份" => "Back up",
        // 数据/归档页
        "筛选数据文件…" => "Filter data files…",
        "筛选封装包…" => "Filter archives…",
        "数据页" => "Data",
        "封装包页" => "Archives",
        // 状态
        "就绪" => "Ready",
        "编辑态" => "Editing",
        "运行中" => "Running",
        "暂无下载项" => "No downloads",
        "暂无存档" => "No saves",
        // 侧栏与信息面板
        "（未选择）" => "(none)",
        "Skyrim SE 模组管理" => "Skyrim SE mod manager",
        "启动" => "Launch",
        "启动所选可执行程序" => "Launch selected executable",
        "执行工具" => "Run tools",
        "警告通知" => "Warnings & Notices",
        "冲突警告" => "Conflict warnings",
        "启动速度" => "Startup time",
        "扫描耗时" => "Scan time",
        "Agent" => "Agent",
        "人工智能" => "AI Assistant",
        "等待连接" => "Waiting for connection",
        "已连接" => "Connected",
        "未启用" => "Disabled",
        "本地通道" => "Local channel",
        "本地通道未启动" => "Local channel not started",
        "外部 Agent" => "External Agent",
        "选择 Agent" => "Select Agent",
        "通用接入（仅复制提示词）" => "Generic connection (copy prompt only)",
        "通用" => "Generic",
        "不绑定软件 · 粘贴到任意外部 Agent 的工作模式或新任务" => "No app-specific binding · paste into any external Agent's work mode or new task",
        "选择已检测到的 Agent 会打开该软件并把接入提示词复制到剪贴板；请在其工作模式或新任务中按 Ctrl+V 粘贴发送。也可选择「通用接入」，只复制提示词到任意 Agent。命令行 Agent 会携带提示词直接启动。" => "Selecting a detected Agent opens the app and copies the connection prompt to the clipboard; switch to its work mode or a new task, then paste and send with Ctrl+V. You can also choose Generic connection to only copy the prompt for any Agent. CLI agents start directly with the prompt.",
        "重新扫描" => "Rescan",
        "未检测到本机已安装的 Agent 软件或命令行 Agent；安装后点击“重新扫描”。" => "No installed Agent app or CLI agent detected. Install one and click Rescan.",
        "未检测到桌面 Agent 软件，仅列出本机命令行 Agent。" => "No desktop Agent app detected; showing local CLI agents only.",
        "应用" => "App",
        "安装目录" => "Install dir",
        "运行阶段" => "Run phase",
        "N 网账号" => "Nexus account",
        "账号" => "User",
        "API Key 已配置" => "API key configured",
        "已激活：" => "Active:",
        // 插件列与空状态
        "标志" => "Flags",
        "Mod 索引" => "Mod index",
        "来源模组" => "Source mod",
        "当前分组或搜索条件下没有插件" => "No plugins match this group or search",
        "没有插件" => "No plugins",
        // 模组列
        "冲突" => "Conflicts",
        "说明" => "Description",
        // 编辑器与设置
        "编辑版本与备注" => "Edit version & notes",
        "编辑可执行程序" => "Edit executable",
        "确认启动" => "Confirm launch",
        "安装" => "Install",
        "清理" => "Clean",
        "卸载" => "Uninstall",
        "标题" => "Title",
        "程序路径" => "Program path",
        "启动参数" => "Arguments",
        "工作目录" => "Working directory",
        "分组符名称" => "Group separator name",
        "路径配置（保存后会校验并重新加载；留空会被拒绝）" => {
            "Paths (validated and reloaded on save; empty values rejected)"
        }
        "Nexus Mods 账号" => "Nexus Mods account",
        "N 网用户名" => "Nexus username",
        "个人 API Key" => "Personal API key",
        "顶栏“主题”“语言”可一键切换；修改可执行程序请使用左侧“配置可执行程序”。" => {
            "Use Theme / Language in the top bar for one-click switching; configure executables from the left sidebar."
        }
        "模组分组（按分组符筛选，不写盘）" => "Mod groups (filter by group separator, read-only)",
        "全部模组（无分组）" => "All mods",
        "未检测到分组符（modlist.txt 中未定义分组）" => {
            "No group separators detected (no groups defined in modlist.txt)"
        }
        "选择语言" => "Choose language",
        "跟随系统（自动检测系统语言）" => "Follow system (auto-detect)",
        "选择界面主题" => "Choose UI theme",
        "选择界面语言" => "Choose UI language",
        // 设置面板（分类 + 下拉框）
        "浅色" => "Light",
        "深色" => "Dark",
        "简体中文" => "Simplified Chinese",
        "美式英语" => "American English",
        "常规" => "General",
        "设置分类" => "Settings",
        "外观与语言：选择界面主题与显示语言，保存后立即生效。" => {
            "Appearance & language: choose the UI theme and display language; applied immediately after save."
        }
        "配置实例与数据目录；保存时会校验路径并重新加载当前实例。" => {
            "Configure instance and data directories; paths are validated and the instance reloaded on save."
        }
        "配置 N 网账号信息，用于后续下载与账号相关功能。" => {
            "Configure your Nexus Mods account for downloads and related features."
        }
        "当前实例与运行环境只读信息。" => "Read-only information about the current instance and runtime.",
        "仅支持简体中文与美式英语两种界面语言。" => {
            "Only Simplified Chinese and American English are supported."
        }
        "提示：保存后会写入 settings.toml 并立即重新加载当前实例；取消不会修改任何配置。" => {
            "Tip: saving writes settings.toml and reloads the current instance; Cancel changes nothing."
        }
        "目录配置" => "Directories",
        "路径为必填项，留空会被拒绝；保存时会确认目录/配置文件有效后重载实例。" => {
            "All paths are required; empty values are rejected and paths are validated before reloading."
        }
        "Nexus Mods" => "Nexus Mods",
        "账号信息仅保存在本机 settings.toml 中；API Key 可在 Nexus Mods 账户设置页面获取。" => {
            "Account details are stored only in local settings.toml; an API key can be obtained from Nexus Mods account settings."
        }
        "实例概况" => "Instance overview",
        "功能状态" => "Feature status",
        "• 启动加速：虚拟文件映射未变化时复用缓存；USVFS 日志默认 Info 级。" => {
            "• Startup acceleration: cached VFS mappings are reused when unchanged; USVFS log level defaults to Info."
        }
        "• 脏插件：读取本机 LOOT 的 masterlist.yaml / userlist.yaml。" => {
            "• Dirty plugins: read from local LOOT masterlist.yaml / userlist.yaml."
        }
        "• 安装与修改：始终经过原子写与可回滚流程。" => {
            "• Installs and edits always use atomic writes with rollback."
        }
        "• 可执行程序：请在左侧“配置可执行程序”中编辑。" => {
            "• Executables: edit them from \"Configure executables\" in the left sidebar."
        }
        // 设置面板（扩展分类）
        "界面语言与下载列表显示方式；保存后立即生效。" => {
            "Interface language and download list display; applied immediately on save."
        }
        "选择浅色或深色亚克力主题，并查看当前语义配色。" => {
            "Choose a Light or Dark acrylic theme and preview the semantic palette."
        }
        "分组符折叠、非托管条目显示等模组列表行为。" => {
            "Mod list behavior such as group separator collapsing and unmanaged entries."
        }
        "LOOT 脏插件标志与插件诊断环境。" => "LOOT dirty plugin flags and plugin diagnostics.",
        "窗口结构重置与当前版本固定启用的问题规避策略。" => {
            "Reset window layout and fixed workaround strategies in this version."
        }
        "日志、USVFS 与 LOOT 数据目录等只读诊断信息。" => {
            "Read-only diagnostics such as logs, USVFS and LOOT data directories."
        }
        "模组列表" => "Mod List",
        "解决方案" => "Workarounds",
        "列表" => "List",
        "策略" => "Strategies",
        "自动下载失效时，请手动粘贴。" => "If automatic download fails, please paste the link manually.",
        "诊断" => "Diagnostics",
        "显示元信息" => "Show metadata",
        "在下载列表显示文件大小、类型等附加信息。" => {
            "Show extra details such as file size and type in the download list."
        }
        "紧凑列表" => "Compact list",
        "缩小下载项行高，一屏显示更多条目。" => {
            "Reduce download row height to show more entries on one screen."
        }
        "下载列表" => "Download list",
        "颜色" => "Colors",
        "主强调色" => "Primary accent",
        "选中背景" => "Selection background",
        "覆盖提示" => "Winning overlap",
        "被覆盖提示" => "Losing overlap",
        "警告" => "Warning",
        "危险操作" => "Danger",
        "配色随浅色/深色主题自动切换；颜色预览为只读展示。" => {
            "Colors follow the Light/Dark theme automatically; the preview is read-only."
        }
        "启动时折叠全部分组符" => "Collapse all group separators on startup",
        "启动后自动折叠分组符分组；展开/折叠仅会话状态，不写盘。" => {
            "Automatically collapse group separator groups on startup; expand/collapse is session-only."
        }
        "显示非托管条目" => "Show unmanaged entries",
        "在模组列表显示游戏本体、DLC 与 Creation Club 条目。" => {
            "Show game, DLC and Creation Club entries in the mod list."
        }
        "可折叠分组符" => "Collapsible group separators",
        "分组符默认折叠状态仅保存在当前会话" => {
            "Group separator collapsed state is kept only for the current session"
        }
        "分组符与 Overwrite 居中磁贴式展示" => {
            "Group separators and Overwrite use centered tile presentation"
        }
        "选中模组时仅在折叠状态高亮相关分组符" => {
            "Related group separators are highlighted only while collapsed when a mod is selected"
        }
        "派生路径（只读）" => "Derived paths (read-only)",
        "下载目录" => "Downloads directory",
        "配置档案根" => "Profiles root",
        "当前档案目录" => "Current profile directory",
        "受管理游戏" => "Managed game",
        "打开 N 网账户设置" => "Open Nexus account settings",
        "Nexus 连接" => "Nexus connection",
        "检测连接" => "Test connection",
        "当前为本地配置模式：账号信息仅保存在本机 settings.toml 中，不会自动联网或上传；下载与点赞等 N 网接口将在后续版本接入。" => {
            "Local configuration mode: account details are stored only in local settings.toml and are not uploaded. Nexus API features such as downloads and endorsements will be added later."
        }
        "插件标志" => "Plugin flags",
        "显示 LOOT 脏插件标志" => "Show LOOT dirty plugin flags",
        "在插件“标志”列显示 ITM / UDR / NAV 琥珀色徽章。" => {
            "Show amber ITM / UDR / NAV badges in the plugin Flags column."
        }
        "插件诊断" => "Plugin diagnostics",
        "LOOT 数据目录" => "LOOT data directory",
        "masterlist" => "masterlist",
        "userlist" => "userlist",
        "已找到" => "found",
        "未找到" => "not found",
        "未检测到 LOOT 数据目录" => "LOOT data directory not detected",
        "脏插件标志只读解析自本机 LOOT YAML，不会自动清理插件；排序与清理请通过左侧可执行程序启动 LOOT / SSEEdit。" => {
            "Dirty flags are parsed read-only from local LOOT YAML; plugins are never cleaned automatically. Use LOOT / SSEEdit from the left sidebar to sort or clean."
        }
        "固定启用" => "Always on",
        "程序运行时锁定界面并暂停渲染" => "Lock the UI and pause rendering while a program is running",
        "启动执行程序不再弹出确认框" => "Launch executables without a confirmation dialog",
        "USVFS 映射未变化时复用缓存" => "Reuse cached USVFS mappings when unchanged",
        "窗口结构" => "Window layout",
        "恢复默认左右分栏比例与模组/插件列宽；不会修改 modlist、插件顺序或任何游戏文件。" => {
            "Restore the default split ratio and mod/plugin column widths without touching modlist, plugin order or game files."
        }
        "重置窗口结构" => "Reset window layout",
        "当前版本不提供自定义代理、Steam 登录或可执行程序黑名单；如遇启动异常请查看“诊断”页日志路径。" => {
            "Custom proxies, Steam login and executable blacklists are not available in this version; see Diagnostics for log paths if launch fails."
        }
        "日志和崩溃日志" => "Logs and crash logs",
        "日志目录" => "Logs directory",
        "USVFS 日志" => "USVFS log",
        "日志等级" => "Log level",
        "Info（推荐默认）" => "Info (recommended default)",
        "Debug（环境变量覆盖）" => "Debug (overridden by env var)",
        "Warning（环境变量覆盖）" => "Warning (overridden by env var)",
        "Error（环境变量覆盖）" => "Error (overridden by env var)",
        "日志保存在软件安装根目录（管理器根目录）的 logs 文件夹中；排查问题时可压缩日志后提供。" => {
            "Logs are stored in the logs folder under the software install root (manager root); archive them when reporting issues."
        }
        "内置 LOOT" => "Built-in LOOT",
        "脏插件标志读取自 masterlist.yaml / userlist.yaml（只读，不运行 LOOT）。" => {
            "Dirty flags are read from masterlist.yaml / userlist.yaml (read-only, LOOT is not run)."
        }
        "虚拟文件系统" => "Virtual file system",
        "按启用模组顺序缓存，Overwrite 变化时失效" => {
            "Cached by enabled mod order; invalidated when Overwrite changes"
        }
        "数据根目录" => "Data root",
        // Data 页（虚拟目录树）
        "仅冲突" => "Conflicts only",
        "虚拟 Data 目录树：游戏本体 → 已启用模组（低→高）→ Overwrite；默认只展开根级条目，点击文件夹查看下一层。" => {
            "Virtual Data tree: game → enabled mods (low→high) → Overwrite. Only root entries are shown by default; click a folder to expand."
        }
        "没有符合条件的条目" => "No matching entries",
        "没有匹配筛选条件的数据条目" => "No data entries match the filter",
        "条目过多，仅显示前一部分；请展开具体文件夹或输入关键词缩小范围。" => {
            "Too many entries; only the first part is shown. Expand a folder or refine the search."
        }
        // 本批：主题变体 / 安装向导 / 资源管理器弹窗 / 扩展安装
        "蓝色" => "Blue",
        "紫色" => "Purple",
        "红色" => "Red",
        "绿色" => "Green",
        "安装主题" => "Install theme",
        "安装语言" => "Install language",
        "恢复默认蓝色主题" => "Reset to default Blue theme",
        "内置白底蓝/紫/红/绿主题与深色主题，或已安装的外部主题文件；可使用左侧栏“安装主题”安装。" => {
            "Built-in white-based Blue/Purple/Red/Green themes and Dark theme, or installed theme files; use Install theme in the left sidebar."
        }
        "内置简体中文与美式英语；可使用左侧栏“安装语言”安装外部语言文件后在此切换。" => {
            "Built-in Simplified Chinese and American English; use Install language in the left sidebar to add external language files."
        }
        "白底为主题底色，主题色用于按钮、选中、边框与亚克力区域；外部主题可通过左侧栏“安装主题”安装。" => {
            "White is the theme background; the accent color is used for buttons, selection, borders and acrylic areas. External themes can be installed via Install theme in the left sidebar."
        }
        "界面语言与下载列表显示方式；支持安装外部语言包，保存后立即生效。" => {
            "Interface language and download list display; supports external language packs and applies immediately on save."
        }
        "选择内置浅色/深色或已安装的外部主题包，并查看当前语义配色。" => {
            "Choose a built-in light/dark theme or an installed theme pack and preview the current semantic palette."
        }
        "FOMOD 安装向导" => "FOMOD install wizard",
        "上一步" => "Back",
        "下一步" => "Next",
        "该 FOMOD 没有可选步骤，将按默认选择安装。" => {
            "This FOMOD has no optional steps; default selections will be installed."
        }
        "选项会按 FOMOD 条件即时重算最终文件；若模组列表已存在同名模组，点击“安装”后会询问 替换 / 覆盖 / 新增。" => {
            "Options recalculate the final files immediately; if a mod with the same name exists, you will be asked to Replace, Overwrite or Add new."
        }
        "模组已存在" => "Mod already exists",
        "替换" => "Replace",
        "覆盖" => "Overwrite",
        "新增" => "Add new",
        "替换：清空原模组目录后重新安装（保留启停状态）" => {
            "Replace: clear the existing mod folder and reinstall (keep enabled state)"
        }
        "覆盖：同位置文件覆盖，原模组其余内容保留" => {
            "Overwrite: overwrite matching files and keep the rest of the mod"
        }
        "新增：可为新模组命名（弹窗确认），并追加为新模组" => {
            "Add new: name the new mod in a dialog and append it as a new mod"
        }
        "管理文件" => "Manage files",
        "打开游戏文件夹" => "Open Game Folder",
        "打开 My Games 文件夹" => "Open My Games Folder",
        "打开 INI 配置文件夹" => "Open INI Folder",
        "打开实例文件夹" => "Open Instance Folder",
        "打开模组文件夹" => "Open Mods Folder",
        "打开配置档案文件夹" => "Open Profiles Folder",
        "打开下载文件夹" => "Open Downloads Folder",
        "打开主题文件夹" => "Open Themes Folder",
        "打开语言文件夹" => "Open Languages Folder",
        "打开插件文件夹" => "Open Plugins Folder",
        "打开日志文件夹" => "Open Logs Folder",
        "程序配置" => "Program Configuration",
        "命名模组" => "Name Mod",
        "链接状态" => "Link Status",
        "链接成功" => "Link OK",
        "链接失败" => "Link failed",
        "点赞" => "Like",
        "已点赞" => "Liked",
        "收藏" => "Favorite",
        "已收藏" => "Favorited",
        "关注" => "Follow",
        "已关注" => "Following",
        "网速" => "Speed",
        "可选 ESP" => "Optional ESPs",
        "可用 ESP" => "Available ESPs",
        "文本文档" => "Text Files",
        "INI 文件" => "INI Files",
        "图片" => "Images",
        "类别" => "Categories",
        "Nexus 信息" => "Nexus Info",
        "文件目录" => "File Tree",
        "上一个模组" => "Previous mod",
        "下一个模组" => "Next mod",
        "解压" => "Extract",
        "压缩 BSA…" => "Pack BSA…",
        "存档信息" => "Save Info",
        "角色" => "Character",
        "等级" => "Level",
        "地点" => "Location",
        "游戏日期" => "Game date",
        "种族" => "Race",
        "性别" => "Sex",
        "缩略图" => "Thumbnail",
        "保存时间" => "Modified",
        "文件大小" => "File size",
        "暂无预览图" => "No preview image",
        "暂无文本文档" => "No text files",
        "未找到 INI 文件" => "No INI file found",
        "该模组没有可选插件" => "No optional plugins",
        "全部可用" => "All available",
        "点击左侧存档查看信息" => "Click a save on the left to view details",
        "正在读取存档…" => "Loading save…",
        "压缩为 BSA" => "Pack as BSA",
        "解压到 Overwrite" => "Extract to Overwrite",
        "女" => "Female",
        "男" => "Male",
        "未检测" => "Not tested",
        "未配置 API Key" => "API Key not configured",
        "正在检测…" => "Checking…",
        "成功" => "Success",
        "失败" => "Failed",
        "正在安装" => "Installing",
        "完成" => "Done",
        "选择 Mod 文件夹" => "Choose mod folder",
        "选择插件文件夹" => "Choose plugin folder",
        "选择主题文件" => "Choose theme file",
        "选择语言文件" => "Choose language file",
        "安装此文件夹" => "Install this folder",
        "安装此插件" => "Install this plugin",
        "上一级" => "Up",
        "快捷位置" => "Quick places",
        "此文件夹为空" => "This folder is empty",
        "点击列表中的文件将其选中，然后点击右下角按钮安装。" => {
            "Click a file to select it, then click the button at the bottom right to install."
        }
        "进入包含内容的文件夹后，点击右下角按钮确认选择。" => {
            "Open the folder containing the content, then click the button at the bottom right to confirm."
        }
        "桌面" => "Desktop",
        "文档" => "Documents",
        "用户目录" => "User folder",
        "手动粘贴 nxm:// 下载链接" => "Paste nxm:// download link manually",
        "解析并下载" => "Resolve & download",
        "需先在设置 → Nexus Mods 配置 API Key；解析成功后会多线程、多链路下载到下载目录，并自动显示进度、速度与容量。" => {
            "Configure an API key in Settings → Nexus Mods first; the file will be downloaded with multi-threaded, multi-link transfers and show progress, speed and size."
        }
        // 本批：系统运行信息 / 模组列表标签与菜单
        "毫秒" => "ms",
        "秒" => "s",
        "小时" => "h",
        "分" => "min",
        "约" => "~",
        "无" => "None",
        "未检测到加载或冲突警告" => "No load or conflict warnings detected",
        "条" => "warnings",
        "点击左侧通知可查看" => "Click notifications on the left to view",
        "条警告详情" => "warning details",
        "最近手动刷新" => "Last manual refresh",
        "启动冷加载实测 · 尚未刷新" => "Cold startup timing · not refreshed yet",
        "共读取" => "Read",
        "个文件" => "files",
        "尚无扫描数据" => "No scan data yet",
        "已锁定编辑并暂停界面渲染" => "Editing locked and rendering paused",
        "编辑态 · 界面可自由操作" => "Editing · interface is free to use",
        "非托管" => "Unmanaged",
        "非托管（游戏本体/DLC）" => "Unmanaged (base game/DLC)",
        "输出层" => "Overwrite layer",
        "目录缺失" => "Folder missing",
        "空组" => "Empty group",
        "项" => "items",
        "分组" => "Group",
        "全部启用" => "Enable all",
        "全部关闭" => "Disable all",
        "批量移除所选" => "Remove selected",
        "折叠分组" => "Collapse group",
        "展开分组" => "Expand group",
        "重新命名" => "Rename",
        "移除分组" => "Remove group",
        "移动数据…" => "Move data…",
        "创建模组…" => "Create mod…",
        "清理数据…" => "Clean data…",
        "来源文件" => "Source file",
        "非托管条目不可操作" => "Unmanaged entries cannot be modified",
        "禁用模组" => "Disable mod",
        "启用模组" => "Enable mod",
        "版本备注" => "Version & notes",
        "重新安装" => "Reinstall",
        "创建备份" => "Create backup",
        "移除模组" => "Remove mod",
        "访问网页" => "Open webpage",
        "被覆盖" => "Overwritten",
        "互有覆盖" => "Mutual overwrite",
        "备份模组排序（UTC 时间戳，保留最近 10 份）" => {
            "Back up mod order (UTC timestamp, keep latest 10)"
        }
        "还原最近一次模组排序备份" => "Restore latest mod order backup",
        "跟随系统" => "Follow system",
        "执行插件" => "Run plugin",
        "选择要执行的插件" => "Choose a plugin to run",
        "尚未安装工具插件" => "No tool plugins installed",
        "安全模式" => "Safe Mode",
        "软件运行时检测到重大故障" => "A critical failure was detected while running",
        "已强制暂停所有受管进程并停止后台轮询，界面已返回主界面。" => {
            "All managed processes have been forcefully suspended and background polling stopped. The interface has returned to the main screen."
        }
        "软件运行时发生未预期的重大故障" => "An unexpected critical failure occurred while running",
        "退出安全模式并恢复进程" => "Exit Safe Mode and resume processes",
        "请先检查环境或日志（管理器根目录 logs 目录）。确认安全后点击下方按钮退出安全模式并恢复被暂停的进程；若问题持续出现，建议重启 MOSSC。" => {
            "Check the environment or logs (logs folder under the manager root) first. Once it is safe, click the button below to exit Safe Mode and resume suspended processes. If the problem persists, restart MOSSC."
        }
        "默认跟随系统语言（简体中文/英语/俄语）；其他系统语言回退英语；安装外部语言包后可在下拉框选择。" => {
            "Follows the system language by default (Simplified Chinese / English / Russian); other system languages fall back to English. Installed language packs can be selected in the dropdown."
        }
        _ => return None,
    })
}

/// 新增功能文案（程序增删、分组子菜单、插件批量操作与数据实时预览）。
static NEW_LABEL_TRANSLATIONS: &[(&str, &str)] = &[
    ("添加程序", "Add program"),
    ("添加可执行程序", "Add executable"),
    ("添加", "Add"),
    ("卸载程序", "Uninstall program"),
    ("移入分组", "Move to group"),
    ("移入分组（暂无分组）", "Move to group (no groups)"),
    ("批量启用所选", "Enable selected"),
    ("批量停用所选", "Disable selected"),
    ("实时预览", "Live preview"),
    ("添加为可执行程序", "Add as executable"),
    ("选择要添加的程序（.exe）", "Choose a program to add (.exe)"),
    ("选择此程序", "Choose this program"),
    ("展开文件夹", "Expand folder"),
    ("折叠文件夹", "Collapse folder"),
    ("来源文件（虚拟目录无单一来源）", "Source file (virtual folder has no single source)"),
    ("（空文件）", "Empty file"),
    ("内容较长，仅显示前 64 KiB。", "Content is long; showing the first 64 KiB."),
];

#[cfg(test)]
pub(crate) static TEST_I18N_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zh_and_en_switch_work() {
        let _guard = TEST_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_language("zh-CN");
        assert_eq!(tr("设置"), "设置");
        set_language("en-US");
        assert_eq!(tr("设置"), "Settings");
        assert_eq!(tr("未收录文案"), "未收录文案");
        set_language("zh-CN");
    }

    #[test]
    fn external_language_pack_overrides_and_falls_back_to_chinese() {
        let _guard = TEST_I18N_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let pkg = LanguagePackageInfo {
            id: "ja-custom".into(),
            name: "日本語".into(),
            translations: [
                ("设置".to_owned(), "設定".to_owned()),
                ("主题".to_owned(), "テーマ".to_owned()),
            ]
            .into_iter()
            .collect(),
            file_path: String::new(),
        };
        set_language_with_packages("ja-custom", std::slice::from_ref(&pkg));
        assert!(is_custom_language());
        assert_eq!(tr("设置"), "設定");
        assert_eq!(tr_static("主题"), "テーマ");
        assert_eq!(tr("未收录文案"), "未收录文案");
        set_language("zh-CN");
        assert!(!is_custom_language());
        assert_eq!(tr_static("主题"), "主题");
    }
}