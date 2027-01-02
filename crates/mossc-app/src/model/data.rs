//! 应用层数据模型：`AppState`、列表行、命令与事件。
//!
//! `mossc-app` 是纯 Rust 服务层，不依赖 GPUI；界面只消费 [`AppState`] 与 [`AppEvent`]。

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use mossc_core::conflict::ConflictReport;
use mossc_core::modlist::ModListStats;
use mossc_core::plugin_list::PluginListStats;


/// 应用层错误（中文、面向用户）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppError(pub String);

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AppError {}

impl From<String> for AppError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for AppError {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// 双阶段状态机：编辑态 / 运行态（运行态锁定一切编辑与写盘）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Editing,
    Running,
}

impl Phase {
    pub fn is_running(self) -> bool {
        matches!(self, Phase::Running)
    }
}

/// profile 摘要（来自 modlist 统计，不含 virtual Overwrite 行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProfileStats {
    pub total: usize,
    pub enabled: usize,
    pub disabled: usize,
    pub separators: usize,
    pub unmanaged: usize,
}

impl From<ModListStats> for ProfileStats {
    fn from(s: ModListStats) -> Self {
        Self {
            total: s.total,
            enabled: s.enabled,
            disabled: s.disabled,
            separators: s.separators,
            unmanaged: s.unmanaged,
        }
    }
}

/// 左侧模组列表行类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Enabled,
    Disabled,
    SeparatorExpanded,
    SeparatorCollapsed,
    Unmanaged,
    Overwrite,
}

impl ModKind {
    pub fn is_separator(self) -> bool {
        matches!(self, ModKind::SeparatorExpanded | ModKind::SeparatorCollapsed)
    }
    pub fn is_ordinary(self) -> bool {
        matches!(self, ModKind::Enabled | ModKind::Disabled)
    }
}

/// 模组版本与 N 网最新版本（`meta.ini newestVersion`）的比较结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModVersionStatus {
    /// 无可比较的版本数据（无本地版本或未记录 N 网最新版本）。
    #[default]
    Unknown,
    /// 已是最新版本（版本列使用主题色）。
    UpToDate,
    /// 存在更新版本（版本列使用警告色）。
    Outdated,
}


/// 左侧模组行（按显示顺序：优先级 1..N，Overwrite 固定末尾 id=-1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRow {
    /// 显示顺序稳定下标（0..N-1；Overwrite 恒为 -1）。写回时映射为文件条目序号。
    pub id: i64,
    pub name: String,
    /// 兼容/诊断用合并说明（版本 + 备注首行摘要 / 分组符 / 非托管 / Overwrite 状态）。
    pub detail: String,
    /// 模组版本（来自 meta.ini `[General] version`，仅普通模组；界面“版本”列使用）。
    pub version: Option<String>,
    /// N 网最新版本（来自 meta.ini `newestVersion`，仅普通模组）。
    pub newest_version: Option<String>,
    /// N 网最新版本（来自 meta.ini `newestVersion`）与本地版本的比较结果。
    pub version_status: ModVersionStatus,
    /// 模组备注（来自 meta.ini `[General] notes`，仅普通模组；界面“备注”列使用）。
    pub notes: Option<String>,
    /// 界面优先级 1..N（Overwrite 为 -1）。
    pub priority: i32,
    pub kind: ModKind,
    pub badge: Option<String>,
    /// 普通模组是否启用（Overwrite/分组符/非托管为 false）。
    pub active: bool,
    /// 分组符是否折叠（仅 UI 会话状态，不写盘）。
    pub collapsed: bool,
    pub conflict_wins: usize,
    pub conflict_loses: usize,
    /// 冲突关系位：1=选中行覆盖本行，2=本行覆盖选中行，3=双向；当前选中由 UI 决定。
    pub related: u8,
    pub hidden: bool,
    /// 源目录是否存在（普通模组/Overwrite；其余为 false）。
    pub dir_exists: bool,
}

impl ModRow {
    /// 是否允许启停（普通模组）。
    pub fn can_toggle(&self) -> bool {
        self.kind.is_ordinary()
    }
    /// 是否允许卸载（普通模组且目录存在）。
    pub fn can_uninstall(&self) -> bool {
        self.kind.is_ordinary() && self.dir_exists
    }
}

/// 右侧插件行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    pub name: String,
    /// 来自 LOOT masterlist/userlist 的脏插件清理提示（ITM/UDR/NAV）；无则为 None。
    pub dirty: Option<String>,
    pub detail: String,
    /// 列表顺序（1 起）。
    pub order: usize,
    pub badge: Option<String>,
    pub badges: Vec<String>,
    /// 生效状态。
    pub active: bool,
    /// 强制加载或强制启用。
    pub forced: bool,
    pub missing: bool,
    /// 运行时索引：`00`、`01`… 或 `FE:000`。
    pub mod_index: Option<String>,
    /// 来源模组名（游戏本体文件为 None）。
    pub source_mod: Option<String>,
    pub related: bool,
    // ── 以下为详细能力字段（供 UI/诊断） ──
    pub ext: String,
    pub is_master: bool,
    pub is_light: bool,
    pub is_espfe: bool,
    pub forced_load: bool,
    pub forced_enabled: bool,
    pub explicit_listed: bool,
    pub explicit_active: bool,
    pub missing_masters: Vec<String>,
    pub header_error: Option<String>,
    /// 插件头中声明的 master 列表（按出现顺序；头解析失败时为空）。
    pub masters: Vec<String>,
    /// TES4 记录头 Form Version（44 = 天际特别版，43 = 旧版天际；0/None 表示未标注）。
    pub form_version: Option<u16>,
    /// TES4 的 HEDR 格式版本 ×1000（1700+ = 天际特别版；0/None 表示未标注）。
    pub hedr_version: Option<u32>,
}

/// 依赖与前置检查的类别（决定通知面板分组与显示顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckCategory {
    /// 缺失前置模组：Master 或前置插件已安装但未启用。
    MissingPrerequisite,
    /// 缺失 Master：启用插件依赖的 Master 在所有目录中都不存在。
    MissingMaster,
    /// 缺失插件文件：已启用但找不到磁盘文件。
    MissingPlugin,
    /// 排序异常：插件排在其 Master 之前，或超出运行时索引上限。
    LoadOrder,
    /// 插件文件头损坏或无法解析。
    HeaderError,
    /// 脏插件（ITM/UDR/NAV，可用 xEdit 清理）。
    DirtyPlugin,
    /// 游戏版本不匹配：模组 meta.ini 声明的游戏版本约束或插件格式版本与当前游戏不符。
    GameVersion,
}

impl CheckCategory {
    /// 面板展示顺序（越靠前越需要先处理）。
    pub const ALL: [CheckCategory; 7] = [
        CheckCategory::MissingPrerequisite,
        CheckCategory::MissingMaster,
        CheckCategory::MissingPlugin,
        CheckCategory::LoadOrder,
        CheckCategory::HeaderError,
        CheckCategory::DirtyPlugin,
        CheckCategory::GameVersion,
    ];
}

/// 一条依赖/前置检查问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckIssue {
    pub category: CheckCategory,
    /// 简短标题，例如“缺失 Master：Foo.esm”。
    pub title: String,
    /// 影响范围或处理建议，例如“被 Bar.esp 依赖”。
    pub detail: String,
}

/// 警告通知中“依赖与前置检查”问题的稳定忽略键。
pub fn health_warning_key(issue: &CheckIssue) -> String {
    format!("health:{:?}:{}", issue.category, issue.title)
}

/// 警告通知中“其他警告”文案的稳定忽略键。
pub fn other_warning_key(text: &str) -> String {
    format!("other:{text}")
}

/// 计算未被忽略的警告总数（依赖与前置检查 + 其他警告）。
pub fn count_visible_warnings(
    health: &HealthReport,
    warnings: &[String],
    ignored_warnings: &[String],
) -> usize {
    let ignored: std::collections::HashSet<&str> =
        ignored_warnings.iter().map(String::as_str).collect();
    let health_count = health
        .issues()
        .filter(|issue| !ignored.contains(health_warning_key(issue).as_str()))
        .count();
    let other_count = warnings
        .iter()
        .filter(|text| !ignored.contains(other_warning_key(text).as_str()))
        .count();
    health_count + other_count
}

/// 同一类别的检查问题集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckGroup {
    pub category: CheckCategory,
    pub issues: Vec<CheckIssue>,
}

/// 依赖与前置检查汇总（仅包含有问题的类别）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HealthReport {
    pub groups: Vec<CheckGroup>,
}

impl HealthReport {
    /// 问题总条数。
    pub fn total_issues(&self) -> usize {
        self.groups.iter().map(|g| g.issues.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.total_issues() == 0
    }

    /// 按分组顺序遍历全部问题。
    pub fn issues(&self) -> impl Iterator<Item = &CheckIssue> {
        self.groups.iter().flat_map(|g| g.issues.iter())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableInfo {
    pub id: u16,
    pub title: String,
    pub binary: String,
    pub arguments: String,
    pub working_directory: String,
    /// 从可执行程序提取并缓存的图标文件（.ico），不存在时为 None。
    pub icon_path: Option<String>,
}

/// 外部扩展包类型（主题 / 语言 / 工具插件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionKind {
    Theme,
    Language,
    Plugin,
}

/// 已安装的外部主题包（`<软件安装根目录>/themes/<id>.toml`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemePackageInfo {
    pub id: String,
    pub name: String,
    /// `light` 或 `dark`：未覆盖的 Token 回退基调。
    pub base: String,
    /// 调色板 Token 名称 → 0xRRGGBB。
    pub colors: BTreeMap<String, u32>,
    pub file_path: String,
}

/// 已安装的外部语言包（`<数据根>/languages/<id>.toml`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguagePackageInfo {
    pub id: String,
    pub name: String,
    /// 中文原文 → 目标语言文案。
    pub translations: BTreeMap<String, String>,
    pub file_path: String,
}

/// 已安装的工具插件（`<软件安装根目录>/plugins/<id>/plugin.toml`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// 工具栏按钮显示文字。
    pub button: String,
    /// `python` 或 `native`。
    pub runtime: String,
    /// 相对插件目录的入口文件（如 `main.py` / `tool.exe`）。
    pub entry: String,
    pub args: Vec<String>,
    pub dir: String,
}

/// 可执行程序编辑框数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableEditorData {
    /// 在 `AppState.executables` 中的下标；`None` 表示新增程序。
    pub index: Option<usize>,
    pub title: String,
    pub binary: String,
    pub arguments: String,
    pub working_directory: String,
    /// 自定义输出模组（`[custom_overwrites]`）；空串由界面转 `None`。
    pub output_mod: Option<String>,
}

/// 数据页“实时预览”的内容类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataPreviewKind {
    /// 可解码文本（INI / txt / json 等）。
    Text,
    /// 图片（PNG / JPG / BMP / GIF / WebP 等可由界面直接渲染的格式）。
    Image,
    /// 二进制或其他暂不支持解码的格式（展示文件头十六进制）。
    Binary,
}

/// 数据页“实时预览”快照（只读）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPreviewData {
    /// 虚拟 Data 中的相对路径（正斜杠）。
    pub path: String,
    /// 实际生效来源文件在磁盘上的完整路径。
    pub full_path: String,
    /// 生效来源层：`游戏本体` / 模组名 / `Overwrite`。
    pub source: String,
    pub size: u64,
    pub modified: Option<String>,
    pub kind: DataPreviewKind,
    /// 文本内容（`kind = Text` 时，最多前 64 KiB）。
    pub text: Option<String>,
    /// 文本是否因长度被截断。
    pub truncated: bool,
    /// 十六进制摘要文本（`kind = Binary` 时）。
    pub hex: Option<String>,
    /// 补充说明（例如“二进制文件”“暂不支持 DDS 贴图预览”）。
    pub note: Option<String>,
    /// 是否为 Windows 可执行程序（.exe）。
    pub is_program: bool,
}

/// 模组只读信息面板数据（由 `LoadModInfo` 读取；不写盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfoData {
    pub id: i64,
    pub name: String,
    pub kind: ModKind,
    pub active: bool,
    pub priority: i32,
    pub hidden: bool,
    pub dir_exists: bool,
    /// 模组/输出层实际路径（分组符、非托管条目为 None）。
    pub path: Option<String>,
    pub conflict_wins: usize,
    pub conflict_loses: usize,
    /// 该模组在插件清单中的来源插件（按加载顺序）。
    pub plugin_names: Vec<String>,
    pub meta_ini_present: bool,
    pub meta_error: Option<String>,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub modid: Option<String>,
    pub comments: Option<String>,
    pub url: Option<String>,
    pub installation_file: Option<String>,
    pub repository: Option<String>,
    pub game_name: Option<String>,
    pub category: Option<String>,
    pub nexus_category: Option<String>,
    pub tracked: Option<String>,
    pub endorsed: Option<String>,
    /// 已发现的可用 ESP（未放入可选列表）。
    pub available_esps: Vec<String>,
    /// 已移到可选列表的 ESP（不在右侧插件列表显示）。
    pub optional_esps: Vec<String>,
    pub meta_path: Option<String>,
    /// meta.ini 原文（用于“INI 文件”页只读显示）。
    pub meta_raw: Option<String>,
    pub readme_name: Option<String>,
    pub readme_text: Option<String>,
    /// 模组目录里找到的第一张预览图片。
    pub preview_image: Option<String>,
    pub file_count: usize,
    pub total_size: u64,
}

/// 存档详情面板数据（只读；缩略图转为 BMP 字节）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInfoData {
    pub name: String,
    pub path: String,
    pub file_size: u64,
    pub modified: Option<String>,
    pub player_name: Option<String>,
    pub level: Option<u32>,
    pub location: Option<String>,
    pub game_date: Option<String>,
    pub race: Option<String>,
    pub sex: Option<u16>,
    pub shot_width: u32,
    pub shot_height: u32,
    pub thumbnail_bmp: Option<Vec<u8>>,
    pub error: Option<String>,
}

/// 软件设置只读快照（数据根 / 路径 / 当前选择；不重复模组与插件统计）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsData {
    pub data_root: String,
    pub settings_file: String,
    pub profile_name: String,
    pub selected_executable: String,
    pub mods_dir: String,
    pub overwrite_dir: String,
    pub instance_path: String,
    pub theme: String,
    pub language: String,
    /// 已安装的外部主题/语言包（供设置面板下拉列表使用）。
    pub themes: Vec<ThemePackageInfo>,
    pub languages: Vec<LanguagePackageInfo>,
    pub nexus_username: String,
    pub nexus_api_key: String,
    /// 只读派生路径（路径/诊断面板展示用）。
    pub game_dir: String,
    pub downloads_dir: String,
    pub profiles_dir: String,
    pub profile_dir: String,
    pub logs_dir: String,
    pub usvfs_log: String,
    pub loot_dir: String,
    /// 常规：下载列表显示元信息 / 紧凑下载列表。
    pub show_download_details: bool,
    pub compact_download_list: bool,
    /// 模组列表：启动时折叠全部分组符 / 显示非托管（游戏本体、DLC、CC）条目。
    pub collapse_separators_on_start: bool,
    pub show_unmanaged_mods: bool,
    /// 插件：显示 LOOT 脏插件（ITM / UDR / NAV）标志。
    pub show_dirty_plugin_flags: bool,
    /// 下载限速（KB/s，0 不限速）、失败重试次数、并发队列上限。
    pub download_speed_limit_kbps: u32,
    pub download_retry_count: u32,
    pub download_max_concurrent: u32,
}

/// 虚拟 Data 目录树节点（Data 页）。
///
/// 目录默认折叠，只有展开时才逐层渲染；避免把数十万文件一次性铺到界面上。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDataNode {
    /// 当前层名字（目录名或文件名）。
    pub name: String,
    /// 相对 Data 的完整路径（正斜杠，保留最高优先级层的大小写；用于展开状态与搜索）。
    pub path: String,
    /// 是否目录。
    pub is_dir: bool,
    /// 文件最终生效来源：`游戏本体` / 模组名 / `Overwrite`；目录为空。
    pub source: String,
    /// 文件是否被多个层提供；目录表示其子树内存在冲突文件。
    pub conflict: bool,
    /// 文件提供层数；目录为 0。
    pub providers: usize,
    /// 目录后代文件数；文件为 1。
    pub file_count: usize,
    /// 目录后代冲突文件数；文件为 0/1。
    pub conflict_count: usize,
    /// 子节点（目录在前、文件在后，各自按名称排序；文件为空）。
    pub children: Vec<VirtualDataNode>,
}

/// 虚拟 Data 目录树根集合。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VirtualDataTree {
    pub roots: Vec<VirtualDataNode>,
    pub total_files: usize,
    pub total_conflicts: usize,
}

impl VirtualDataTree {
    /// 在树中按完整相对路径查找节点（大小写不敏感）。
    pub fn find(&self, path: &str) -> Option<&VirtualDataNode> {
        fn walk<'a>(nodes: &'a [VirtualDataNode], lower: &str) -> Option<&'a VirtualDataNode> {
            for node in nodes {
                let np = node.path.to_ascii_lowercase();
                if np == lower {
                    return Some(node);
                }
                if node.is_dir && lower.starts_with(&format!("{np}/")) {
                    if let Some(found) = walk(&node.children, lower) {
                        return Some(found);
                    }
                }
            }
            None
        }
        let lower = path.replace('\\', "/").to_ascii_lowercase();
        walk(&self.roots, &lower)
    }
}

/// 封装包（归档）页只读行：虚拟 Data 中的 BSA/BA2 归档。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRow {
    pub path: String,
    pub source: String,
    pub format: String,
    pub size: u64,
    /// 归档在磁盘上的绝对路径（解压 BSA 时使用）。
    pub full_path: String,
}

/// 安装预览中的一个 FOMOD 选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptionData {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub selected: bool,
    pub file_count: usize,
}

/// 安装预览中的一个 FOMOD 选择组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallGroupData {
    pub name: String,
    pub rule: String,
    pub options: Vec<InstallOptionData>,
}

/// 安装预览中的一个 FOMOD 步骤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallStepData {
    pub name: String,
    pub groups: Vec<InstallGroupData>,
}

/// 安装写入方式：模组列表已存在同名模组时由用户选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstallMode {
    /// 新增：使用不冲突的新名称追加并启用。
    #[default]
    New,
    /// 替换：清空同名模组目录后重新安装（保留 modlist 条目与启停状态）。
    Replace,
    /// 覆盖：把新文件合并进同名模组目录（同名覆盖、其余保留）。
    Merge,
}

/// 封装包 / 文件夹安装预览（确认前不写模组目录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPreviewData {
    /// 来源显示名：zip 文件名或所选文件夹名。
    pub archive_name: String,
    /// 目标模组基础名（未去重；冲突时界面提供替换/覆盖/新增三种方式）。
    pub install_name: String,
    /// 模组列表或模组目录中已存在的同名模组名（原大小写）；无冲突为 None。
    pub conflict_with: Option<String>,
    /// 来源是否为自定义安装所选文件夹（true）或下载封装包（false）。
    pub is_folder: bool,
    pub module_name: String,
    pub is_fomod: bool,
    pub file_count: usize,
    pub summary: String,
    pub steps: Vec<InstallStepData>,
}

/// 下载项来源元信息（已下载未安装项的文件名 → 来源）；安装时写入目标模组自身 `meta.ini`，
/// 同时持久化在 `<数据根>/cache/download_sources.ini`。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadMeta {
    pub url: Option<String>,
    pub mod_id: Option<String>,
    pub mod_name: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
}

/// 从显式 modid 或来源 URL（`.../mods/<数字>`）提取 N 网模组 ID。
/// MO2 `meta.ini` 常用 `modid=0` 表示“无 N 网来源”，0 不是有效模组 ID。
pub fn mod_id_from_raw(modid: Option<&str>, url: Option<&str>) -> Option<String> {
    if let Some(id) = modid.map(str::trim).filter(|s| !s.is_empty()) {
        if id.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(num) = id.parse::<u64>() {
                if num > 0 {
                    return Some(id.to_owned());
                }
            }
        }
    }
    let url = url?.trim();
    let lower = url.to_ascii_lowercase();
    let marker = "/mods/";
    let start = lower.find(marker)? + marker.len();
    let digits: String = url[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    let num = digits.parse::<u64>().ok()?;
    if num == 0 {
        None
    } else {
        Some(digits)
    }
}

impl DownloadMeta {
    /// 稳定的 N 网模组 ID（优先 mod_id，其次从 url 提取）。
    pub fn nexus_mod_id(&self) -> Option<String> {
        mod_id_from_raw(self.mod_id.as_deref(), self.url.as_deref())
    }

    /// 可直接打开的来源网页：优先记录的 url，其次按 mod_id 拼 N 网 SE 模组页。
    pub fn source_url(&self) -> Option<String> {
        if let Some(url) = self.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(url.to_owned());
        }
        if let Some(id) = self.nexus_mod_id() {
            return Some(format!(
                "https://www.nexusmods.com/skyrimspecialedition/mods/{id}"
            ));
        }
        None
    }
}

/// “全部检查更新”结果摘要。
#[derive(Debug, Clone, Default)]
pub struct ModUpdateCheckSummary {
    pub checked: usize,
    pub outdated: usize,
    pub failed: usize,
    pub skipped: usize,
    pub notes: Vec<String>,
}


/// 排序备份类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderBackupKind {
    Mods,
    Plugins,
}

/// 单份排序备份信息（按修改时间倒序展示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderBackupItem {
    pub file_name: String,
    pub modified: String,
    pub entry_count: usize,
    pub size_bytes: u64,
}

/// 排序备份列表（弹窗选择还原目标）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderBackupListData {
    pub kind: OrderBackupKind,
    pub profile: String,
    pub backups: Vec<OrderBackupItem>,
}

/// 下载任务当前阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadPhase {
    /// 批量队列中等待空闲下载槽位。
    Queued,
    Resolving,
    Downloading,
    Merging,
    Completed,
    Failed,
    Canceled,
}

impl DownloadPhase {
    pub fn label(self) -> &'static str {
        match self {
            DownloadPhase::Queued => "排队等待…",
            DownloadPhase::Resolving => "正在解析下载地址…",
            DownloadPhase::Downloading => "下载中",
            DownloadPhase::Merging => "正在合并分片…",
            DownloadPhase::Completed => "下载完成",
            DownloadPhase::Failed => "下载失败",
            DownloadPhase::Canceled => "已取消",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            DownloadPhase::Queued
                | DownloadPhase::Resolving
                | DownloadPhase::Downloading
                | DownloadPhase::Merging
        )
    }
}

/// 下载页的活动/失败任务展示数据（由后台下载线程更新快照）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTaskData {
    pub id: u64,
    pub mod_id: u64,
    pub file_id: u64,
    pub mod_name: String,
    pub file_name: String,
    /// N 网文件接口返回的版本号（用于安装时写入模组 meta.ini）。
    pub version: Option<String>,
    pub phase: DownloadPhase,
    pub downloaded: u64,
    pub total: u64,
    pub speed_bps: u64,
    /// 当前并发连接数（多线程分片数；未开始或单线程为 1）。
    pub connections: u32,
    /// 本次解析到的可用 CDN 链路数（多链路）。
    pub link_count: u32,
    pub error: Option<String>,
    pub done: bool,
    pub succeeded: bool,
}

impl DownloadTaskData {
    pub fn percent(&self) -> f32 {
        if self.total > 0 {
            ((self.downloaded.min(self.total) as f64 / self.total as f64) * 100.0) as f32
        } else {
            0.0
        }
    }
}

/// 下载项只读信息面板数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadInfoData {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<String>,
    pub meta: DownloadMeta,
    /// 由该下载项安装出的模组名（mods meta.ini 的 installationFile 匹配）。
    pub installed_mod: Option<String>,
    /// 是否可作为封装包安装（zip 文件）。
    pub is_zip: bool,
}

/// 内置资源管理器视角选择弹窗的用途。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerPurpose {
    /// 自定义安装：选择 Mod 文件夹。
    InstallMod,
    /// 安装工具插件：选择包含 plugin.toml 的文件夹。
    InstallPlugin,
    /// 安装主题：选择 `.mossc-theme.toml` / `.toml` 主题文件。
    InstallTheme,
    /// 安装语言：选择 `.mossc-lang.toml` / `.toml` 语言文件。
    InstallLanguage,
    /// 压缩 BSA：选择要打包为 BSA 的源文件夹。
    PackBsa,
    /// 新建实例：选择该实例的数据目录。
    InstanceDataDir,
    /// 新建实例：选择游戏根目录。
    InstanceGameDir,
    /// 从 MO2 迁移导入：选择已有 MO2 根目录（含 mods / profiles）。
    Mo2Import,
    /// 程序配置：选择要添加的可执行程序（.exe 文件）。
    ExecutableBinary,
}

/// 新建实例时文件夹选择器的目标类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceFolderKind {
    DataDir,
    GameDir,
}

impl PickerPurpose {
    /// 是否允许直接选择文件（主题/语言本来就选文件；模组/插件同时支持文件夹和 .zip；可执行程序只选 .exe 文件）。
    pub fn allows_file(self) -> bool {
        matches!(
            self,
            PickerPurpose::InstallMod
                | PickerPurpose::InstallPlugin
                | PickerPurpose::InstallTheme
                | PickerPurpose::InstallLanguage
                | PickerPurpose::ExecutableBinary
        )
    }

    /// 是否必须选择文件后才能确认（主题/语言/可执行程序只接受文件）。
    pub fn is_file(self) -> bool {
        matches!(
            self,
            PickerPurpose::InstallTheme
                | PickerPurpose::InstallLanguage
                | PickerPurpose::ExecutableBinary
        )
    }

    /// 安装类选择器是否隐藏 Windows 隐藏属性项与点开头隐藏项。
    pub fn hides_hidden_entries(self) -> bool {
        matches!(
            self,
            PickerPurpose::InstallMod
                | PickerPurpose::InstallPlugin
                | PickerPurpose::InstallTheme
                | PickerPurpose::InstallLanguage
        )
    }

    /// 该用途可选择哪些文件。
    pub fn accepts_file_name(self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        match self {
            PickerPurpose::InstallMod => crate::install::is_supported_archive_name(name),
            PickerPurpose::InstallPlugin => lower.ends_with(".zip"),
            PickerPurpose::InstallTheme => lower.ends_with(".toml"),
            PickerPurpose::InstallLanguage => {
                lower.ends_with(".toml") || lower.ends_with(".zip")
            }
            PickerPurpose::ExecutableBinary => lower.ends_with(".exe"),
            _ => false,
        }
    }
}

/// 资源管理器视角选择弹窗中的一个条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// 文件字节数（目录为 0）。
    pub size: u64,
}

/// 资源管理器视角选择弹窗左侧的快捷位置（桌面 / 下载 / 文档 / 磁盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerPlace {
    pub name: String,
    pub path: String,
}

/// 内置资源管理器视角选择弹窗的目录快照（纯应用内模态，跟随当前主题）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerPickerData {
    pub purpose: PickerPurpose,
    pub current: String,
    pub parent: Option<String>,
    pub entries: Vec<ExplorerEntry>,
    pub places: Vec<ExplorerPlace>,
}

/// 安装进度（后台安装线程按阶段/文件数上报，界面显示进度条）。
#[derive(Debug, Clone, PartialEq)]
pub struct InstallProgressData {
    pub name: String,
    pub mode: InstallMode,
    pub is_fomod: bool,
    /// 当前阶段：准备安装 / 解压封装包 / 写入模组文件 / 写入模组信息。
    pub stage: String,
    pub done: usize,
    pub total: usize,
    /// 0..=100。
    pub percent: f32,
}

/// 通用长任务进度类型（删除模组、启动程序等）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskProgressKind {
    Uninstall,
    Launch,
}

/// 通用长任务进度（后台线程按阶段上报，界面显示模态进度条弹窗）。
#[derive(Debug, Clone, PartialEq)]
pub struct TaskProgressData {
    pub kind: TaskProgressKind,
    /// 弹窗标题，例如“正在删除模组”“正在启动程序”。
    pub title: String,
    /// 目标对象显示名（模组名/多个模组/可执行程序标题）。
    pub subject: String,
    /// 右上角短标签，例如“卸载”“启动”。
    pub badge: String,
    /// 当前阶段说明。
    pub stage: String,
    pub done: usize,
    pub total: usize,
    /// 0..=100。
    pub percent: f32,
}

/// 文件/备份/数据页顶部只读行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub name: String,
    pub detail: String,
    pub is_dir: bool,
    /// 文件字节数（目录为 0）。
    pub size: u64,
}

/// 本地 Agent 控制通道（仅绑定 127.0.0.1，供外部智能体诊断/修复）的连接状态。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AgentLinkStatus {
    /// 通道未启动（例如禁用或启动失败）。
    #[default]
    Disabled,
    /// 通道已监听，等待 Agent 连接。
    Waiting,
    /// 已有 Agent 连接（携带连接的 Agent 名称）。
    Connected(String),
}

/// 默认 Agent 显示名称（外部客户端可在 hello 中上报自己的名称）。
pub const DEFAULT_AGENT_NAME: &str = "外部 Agent";

/// N 网 API 连通性检测状态（侧栏“链接是否成功”行）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NexusLinkStatus {
    /// 尚未检测（或未配置 API Key）。
    #[default]
    Unknown,
    /// 后台正在请求 N 网 API。
    Checking,
    /// 连接成功（API 返回 2xx）。
    Ok,
    /// 连接失败（携带原因）。
    Failed(String),
}

/// 操作历史条目的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryEntryState {
    /// 已生效，可撤回。
    Applied,
    /// 已撤回，可前进（重做）。
    Undone,
    /// 不可自动撤回（例如目录已移入系统回收站）。
    Blocked,
}

/// 界面展示用的操作历史条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntryView {
    pub id: u64,
    pub label: String,
    pub state: HistoryEntryState,
    pub blocked_reason: Option<String>,
}

/// 应用状态快照。
#[derive(Debug, Clone)]
pub struct AppState {

    /// 完整操作历史列表（按时间从旧到新，最多 20 条；界面可对任意条目撤回/前进）。
    pub history_entries: Vec<HistoryEntryView>,
    pub data_root: PathBuf,
    pub instance_path: PathBuf,
    pub profile_name: String,
    pub profile_dir: PathBuf,
    pub game_path: PathBuf,
    pub mods_dir: PathBuf,
    pub overwrite_dir: PathBuf,
    pub profiles: Vec<String>,
    pub executables: Vec<ExecutableInfo>,
    pub selected_executable: Option<usize>,
    pub selected_executable_title: String,
    pub mods: Vec<ModRow>,
    pub plugins: Vec<PluginRow>,
    pub stats: ProfileStats,
    pub mod_active_count: usize,
    pub plugin_active_count: usize,
    /// 排序显式备份份数（位于自有数据根 order_backups/ 下，保留最近 10 份）。
    pub mod_order_backup_count: usize,
    pub plugin_order_backup_count: usize,
    pub plugin_stats: PluginListStats,
    pub warning_count: usize,
    /// 未被用户忽略的警告总数（依赖与前置检查 + 其他警告），预计算供界面角标直接读取。
    pub visible_warning_count: usize,
    pub conflict_unique_files: usize,
    pub conflict_files: usize,
    pub conflict_summary: String,
    pub conflict_text: String,
    /// 冲突关系（模组名 → 对方模组名 → 位值 1/2/3，键均存在时双向各存一份；会话内按报告缓存共享）。
    pub conflict_relations: Arc<BTreeMap<String, BTreeMap<String, u8>>>,
    /// 后台任务（安装预览/安装落盘/启动监视）数量，用于驱动 UI 轮询。
    pub background_jobs: usize,
    /// 首次后台索引（冲突统计 / 虚拟 Data / 脏插件标志）尚未完成。
    /// 为 true 时界面用固定占位代替动态徽章/数值，扫描完成后一次性填入最终结果。
    pub initial_scan_pending: bool,
    pub warnings: Vec<String>,
    /// 依赖与前置检查汇总（缺失前置模组、缺失 Master、排序异常等）。
    pub health: HealthReport,
    /// 用户在警告通知中主动忽略的警告键（与 settings.toml 同步）。
    pub ignored_warnings: Vec<String>,
    /// 多行诊断文本。
    pub diagnostics: Vec<String>,
    pub downloads: Vec<FileRow>,
    /// 下载页活动/失败任务（进行中会持续刷新速度与进度）。
    pub download_tasks: Vec<DownloadTaskData>,
    /// 正在运行的下载任务数（>0 时界面保持后台轮询）。
    pub downloads_active: usize,
    /// 下载项来源元信息（键为下载项文件名，大小写不敏感查找请用 `download_meta_for`）。
    pub download_meta: BTreeMap<String, DownloadMeta>,
    /// 下载项 → 已安装模组名（由各模组 meta.ini 的 installationFile 反查，键为小写文件名）。
    pub download_installed: BTreeMap<String, String>,
    pub saves: Vec<FileRow>,
    pub save_backups: Vec<FileRow>,
    /// 数据页顶部只读列表：首行 Overwrite（MOSSC 输出层），其后游戏 `Data` 顶层条目。
    pub data_entries: Vec<FileRow>,
    /// 虚拟 Data 目录树（游戏本体 + 已启用模组 + Overwrite 合并结果，默认折叠）。
    pub data_tree: std::sync::Arc<VirtualDataTree>,
    /// 虚拟 Data 中的 BSA/BA2 归档列表（封装包页）。
    pub archives: Vec<ArchiveRow>,
    /// 界面主题（`light` / `dark` / 外部主题包 id）。
    pub theme: String,
    /// 界面语言（`zh-CN` / `en-US` / 外部语言包 id）。
    pub language: String,
    /// 已安装的外部主题包（不含内置浅色/深色；会话内共享只读快照）。
    pub themes: Arc<Vec<ThemePackageInfo>>,
    /// 已安装的外部语言包（不含内置简体中文/美式英语；会话内共享只读快照）。
    pub languages: Arc<Vec<LanguagePackageInfo>>,
    /// 已安装的工具插件（侧栏“工具插件”区显示按钮；会话内共享只读快照）。
    pub tool_plugins: Arc<Vec<ToolPluginInfo>>,
    /// N 网用户名。
    pub nexus_username: String,
    /// N 网 API Key 是否已配置（不把密钥本身暴露给界面常规状态）。
    pub nexus_api_key_configured: bool,
    /// N 网 API 连通性检测状态。
    pub nexus_link_status: NexusLinkStatus,
    /// 左下角 Agent 面板：Agent 名称（默认“外部 Agent”，连接后可显示客户端上报名称）。
    pub agent_name: String,
    /// 本地 Agent 通道连接状态。
    pub agent_link_status: AgentLinkStatus,
    /// 本地 Agent 通道监听端口（未启动时为 None）。
    pub agent_port: Option<u16>,
    /// 后台文件扫描耗时（毫秒）；尚未完成首次扫描时为 None。
    pub scan_elapsed_ms: Option<f64>,
    /// 设置项（界面表现开关）。
    pub show_download_details: bool,
    pub compact_download_list: bool,
    pub collapse_separators_on_start: bool,
    pub show_unmanaged_mods: bool,
    pub show_dirty_plugin_flags: bool,
    pub custom_overwrites: BTreeMap<String, String>,
    /// 安全模式：运行时发生重大故障后为 true，受管进程已挂起，所有写命令被拒绝。
    pub safe_mode: bool,
    /// 进入安全模式的原因（展示在警告弹窗中）。
    pub safe_mode_reason: String,
    /// 是否正在准备启动（映射准备/兼容占位/进程创建），准备期间锁定编辑命令与启动按钮。
    pub launch_preparing: bool,
    pub phase: Phase,
    pub running_pid: Option<u32>,
    pub running_title: Option<String>,
}

impl AppState {
    /// 某个警告键是否已被用户忽略。
    pub fn warning_is_ignored(&self, key: &str) -> bool {
        self.ignored_warnings.iter().any(|k| k == key)
    }

    /// 未被忽略的警告总数（依赖与前置检查 + 其他警告），用于提示角标。
    pub fn visible_warning_count(&self) -> usize {
        self.visible_warning_count
    }

    /// 当前选中的可执行程序。
    pub fn selected_executable_info(&self) -> Option<&ExecutableInfo> {
        self.selected_executable
            .and_then(|i| self.executables.get(i))
    }

    pub fn mod_by_id(&self, id: i64) -> Option<&ModRow> {
        self.mods.iter().find(|m| m.id == id)
    }

    pub fn plugin_by_name(&self, name: &str) -> Option<&PluginRow> {
        self.plugins
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// 按下载项名（大小写不敏感）读取来源元信息。
    pub fn download_meta_for(&self, name: &str) -> Option<&DownloadMeta> {
        self.download_meta
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }

    /// 当前所有活动下载任务的合计实时下载速度（字节/秒）；无下载时为 0。
    pub fn active_download_speed_bps(&self) -> u64 {
        self.download_tasks
            .iter()
            .filter(|t| t.phase.is_active() && !t.done)
            .map(|t| t.speed_bps)
            .sum()
    }

    /// 查询两个模组之间的冲突关系位（1=selected 覆盖 other，2=other 覆盖 selected，3=双向）。
    pub fn conflict_relation(&self, selected: &str, other: &str) -> u8 {
        if let Some(row) = self.conflict_relations.get(selected) {
            if let Some(bits) = row.get(other) {
                return *bits;
            }
        }
        // 退化：大小写不敏感查找（真实名称通常完全一致）。
        for (name, row) in self.conflict_relations.iter() {
            if name.eq_ignore_ascii_case(selected) {
                for (other_name, bits) in row {
                    if other_name.eq_ignore_ascii_case(other) {
                        return *bits;
                    }
                }
            }
        }
        0
    }

    /// 冲突关系映射（由报告生成：仅保留非零关系，双向各记一份）。
    pub(crate) fn relations_from_report(report: &ConflictReport) -> Arc<BTreeMap<String, BTreeMap<String, u8>>> {
        let mut map: BTreeMap<String, BTreeMap<String, u8>> = BTreeMap::new();
        add_relations(report, &mut map);
        Arc::new(map)
    }
}

fn add_relations(report: &ConflictReport, map: &mut BTreeMap<String, BTreeMap<String, u8>>) {
    for c in &report.conflicts {
        for loser in &c.losers {
            if loser == &c.winner {
                continue;
            }
            *map.entry(c.winner.clone())
                .or_default()
                .entry(loser.clone())
                .or_insert(0) |= 1;
            *map.entry(loser.clone())
                .or_default()
                .entry(c.winner.clone())
                .or_insert(0) |= 2;
        }
    }
}

/// “来源文件 / 在资源管理器中打开”的目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerTarget {
    /// MOSSC 自有 Overwrite 输出目录。
    Overwrite,
    /// 普通模组目录。
    Mod(i64),
    /// 插件来源：模组目录 / 游戏本体 Data / Overwrite。
    PluginSource(String),
    /// 虚拟 Data 中的具体文件或目录（按生效来源层解析真实磁盘路径）。
    DataSource { path: String, source: String },
    /// 游戏根目录。
    GameFolder,
    /// My Games 文档目录（本地设置模式下指向共享 profile/documents）。
    MyGamesFolder,
    /// 当前配置档案的 INI 配置目录。
    IniFolder,
    /// 实例目录（MOSSC.ini 所在目录）。
    InstanceFolder,
    /// 模组根目录。
    ModsFolder,
    /// 配置档案根目录（profiles/）。
    ProfilesFolder,
    /// 下载根目录（downloads/）。
    DownloadsFolder,
    /// 外部主题目录（`<软件安装根目录>/themes`）。
    ThemesFolder,
    /// 外部语言包目录（`<软件安装根目录>/languages`）。
    LanguagesFolder,
    /// 工具插件目录（`<软件安装根目录>/plugins`）。
    PluginsFolder,
    /// 日志目录（`<管理器根目录>/logs`）。
    LogsFolder,
    /// 诊断包目录（`<数据根>/diagnostics`）。
    DiagnosticsFolder,
}

/// 配置档案管理器中的一行（读取自该档案的 settings.ini）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEntryData {
    pub name: String,
    pub local_saves: bool,
    pub local_settings: bool,
    pub automatic_archive_invalidation: bool,
    pub is_current: bool,
}

/// 配置档案管理器快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileManagerData {
    pub current: String,
    pub profiles: Vec<ProfileEntryData>,
}

/// 可由实例管理器受控编辑的实例级游戏 INI 文件（位于 instance/<实例名>/game-config）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameIniFile {
    Skyrim,
    SkyrimPrefs,
    SkyrimCustom,
}

impl GameIniFile {
    pub const ALL: [GameIniFile; 3] = [
        GameIniFile::Skyrim,
        GameIniFile::SkyrimPrefs,
        GameIniFile::SkyrimCustom,
    ];

    pub fn file_name(self) -> &'static str {
        match self {
            GameIniFile::Skyrim => "Skyrim.ini",
            GameIniFile::SkyrimPrefs => "SkyrimPrefs.ini",
            GameIniFile::SkyrimCustom => "SkyrimCustom.ini",
        }
    }

    pub fn label(self) -> &'static str {
        self.file_name()
    }
}

/// 实例游戏 INI 编辑器数据（读取自 instance/<实例名>/game-config 下的原文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameIniEditorData {
    pub instance: String,
    pub file: GameIniFile,
    pub path: String,
    pub exists: bool,
    pub content: String,
}

/// 实例管理器中的一行（读取自实例 MOSSC.ini 白名单字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceEntryData {
    pub name: String,
    /// 实例配置文件（MOSSC.ini）所在文件夹（位于管理器数据根的 instance 下）。
    pub location: String,
    pub ini_path: String,
    /// 该实例绑定的数据目录（mods / profiles / overwrite / downloads 等的根）。
    pub base_directory: String,
    pub game_name: String,
    /// 游戏根目录（SkyrimSE.exe 等所在目录）。
    pub game_path: String,
    /// 自动探测到的游戏本体主程序完整路径（未找到时为空）。
    pub game_executable: String,
    /// 该实例配置中记录的当前配置档案名称。
    pub selected_profile: String,
    pub is_current: bool,
}

/// 实例管理器快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceManagerData {
    pub data_root: String,
    pub current_ini: String,
    pub instances: Vec<InstanceEntryData>,
}

/// 通用外部 Agent 接入项：不绑定任何特定软件，只生成并复制标准接入提示词。
pub const GENERIC_AGENT_CHOICE_ID: &str = "generic";

/// 外部 Agent 的启动类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    /// 已安装的桌面 Agent 软件（唤醒应用并创建接入对话）。
    Application,
    /// 命令行 Agent（在终端中携带接入提示词启动）。
    Cli,
}

/// 本机发现的外部 Agent（桌面应用或 CLI）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChoice {
    pub id: String,
    pub name: String,
    /// 可执行文件完整路径。
    pub command: String,
    /// 来源说明（已安装应用 / PATH / 安装目录等）。
    pub origin: String,
    /// 外部 Agent 类型。
    pub kind: AgentKind,
}
