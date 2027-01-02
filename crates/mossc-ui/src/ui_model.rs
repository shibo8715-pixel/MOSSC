//! UI 纯数据模型：标签页、浮层、对话框、筛选视图项、冲突视觉与汇总统计。
//!
//! 这里不保存任何会变化的全局状态，也不直接调用 `AppService`；
//! 所有函数都是 `&AppState` → 只读视图数据，便于单测与复用。

use gpui_kit::assets::IconName;
use crate::i18n::tr_static;
use mossc_app::{AppState, InstallMode, LaunchPreview, ModKind, ModRow, Phase, PluginRow, SettingsData};
/// 设置面板中的行为开关草稿（确认保存时随 `SaveSettings` 一起提交）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsToggles {
    pub show_download_details: bool,
    pub compact_download_list: bool,
    pub collapse_separators_on_start: bool,
    pub show_unmanaged_mods: bool,
    pub show_dirty_plugin_flags: bool,
}

impl Default for SettingsToggles {
    fn default() -> Self {
        Self {
            show_download_details: true,
            compact_download_list: false,
            collapse_separators_on_start: true,
            show_unmanaged_mods: true,
            show_dirty_plugin_flags: true,
        }
    }
}

impl SettingsToggles {
    pub fn from_settings(data: &SettingsData) -> Self {
        Self {
            show_download_details: data.show_download_details,
            compact_download_list: data.compact_download_list,
            collapse_separators_on_start: data.collapse_separators_on_start,
            show_unmanaged_mods: data.show_unmanaged_mods,
            show_dirty_plugin_flags: data.show_dirty_plugin_flags,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTab {
    Plugins,
    Packages,
    Data,
    Saves,
    Downloads,
    LaunchDiag,
}

impl MainTab {
    pub const ALL: [MainTab; 6] = [
        MainTab::Plugins,
        MainTab::Packages,
        MainTab::Data,
        MainTab::Saves,
        MainTab::Downloads,
        MainTab::LaunchDiag,
    ];

    pub fn label(self) -> &'static str {
        tr_static(match self {
            MainTab::Plugins => "插件",
            MainTab::Packages => "封装包",
            MainTab::Data => "数据",
            MainTab::Saves => "存档",
            MainTab::Downloads => "下载",
            MainTab::LaunchDiag => "启动诊断",
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            MainTab::Plugins => "tab-plugins",
            MainTab::Packages => "tab-packages",
            MainTab::Data => "tab-data",
            MainTab::Saves => "tab-saves",
            MainTab::Downloads => "tab-downloads",
            MainTab::LaunchDiag => "tab-launch-diag",
        }
    }

    /// Material Symbols / Lucide 线性图标（GPUI Kit 1.1.0 内置图标集，24dp 网格）。
    pub fn icon(self) -> IconName {
        match self {
            MainTab::Plugins => IconName::Plug,
            MainTab::Packages => IconName::Package,
            MainTab::Data => IconName::Database,
            MainTab::Saves => IconName::Save,
            MainTab::Downloads => IconName::Download,
            MainTab::LaunchDiag => IconName::Activity,
        }
    }
}


/// 展开中的下拉浮层/通知浮层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownKind {
    Profile,
    Executable,
    /// 顶栏左侧实例显示框：下拉切换不同实例。
    Instance,
    UnmanagedGroup,
    Warnings,
    /// 顶栏“操作记录”历史列表浮层：可对任一条目单独撤回/前进。
    History,
    /// 左侧模组工具（三点）菜单。
    ModMore,
    /// 右侧插件分组筛选菜单。
    PluginGroup,
    /// 左侧工作区“管理文件”菜单（打开游戏/文档/实例/模组/日志等文件夹）。
    ManageFiles,
        /// 左侧“执行插件”按钮弹出的插件选择菜单。
    RunPlugin,
    /// 顶栏“主题”按钮直接展开的主题选择菜单。
    Theme,
    /// 顶栏“语言”按钮直接展开的语言选择菜单。
    Language,
}

/// 插件分组筛选维度（会话状态，不写盘；与搜索框叠加生效）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginGroup {
    /// 全部分组（不筛选）。
    #[default]
    All,
    /// 来自模组的插件（`source_mod` 为启用模组）。
    FromMods,
    /// 游戏本体 Data（本体 master / DLC / CC 等非缺失、无模组来源）。
    GameBase,
    /// 强制加载或强制启用（本体 master + `Skyrim.ccc`）。
    Forced,
    /// 未启用插件。
    Disabled,
    /// 缺失文件、缺失 Master 或插件头错误。
    Issues,
    /// LOOT masterlist/userlist 标记的脏插件（ITM/UDR/NAV）。
    Dirty,
}

impl PluginGroup {
    /// 菜单展示顺序。
    pub const ALL: [PluginGroup; 7] = [
        PluginGroup::All,
        PluginGroup::FromMods,
        PluginGroup::GameBase,
        PluginGroup::Forced,
        PluginGroup::Disabled,
        PluginGroup::Issues,
        PluginGroup::Dirty,
    ];

    /// 菜单项文案。
    pub fn label(self) -> &'static str {
        tr_static(match self {
            PluginGroup::All => "全部插件",
            PluginGroup::FromMods => "来自模组的插件",
            PluginGroup::GameBase => "游戏本体（本体 / DLC / CC）",
            PluginGroup::Forced => "强制加载或强制启用",
            PluginGroup::Disabled => "已禁用插件",
            PluginGroup::Issues => "缺失或异常插件",
            PluginGroup::Dirty => "脏插件（ITM / UDR / NAV）",
        })
    }

    /// 底部触发器上的短文案。
    pub fn trigger_label(self) -> &'static str {
        tr_static(match self {
            PluginGroup::All => "全部分组",
            PluginGroup::FromMods => "来自模组",
            PluginGroup::GameBase => "游戏本体",
            PluginGroup::Forced => "强制插件",
            PluginGroup::Disabled => "已禁用",
            PluginGroup::Issues => "缺失/异常",
            PluginGroup::Dirty => "脏插件",
        })
    }

    /// 稳定的测试/元素 id 片段。
    pub fn key(self) -> &'static str {
        match self {
            PluginGroup::All => "all",
            PluginGroup::FromMods => "from-mods",
            PluginGroup::GameBase => "game-base",
            PluginGroup::Forced => "forced",
            PluginGroup::Disabled => "disabled",
            PluginGroup::Issues => "issues",
            PluginGroup::Dirty => "dirty",
        }
    }

    /// 某插件是否属于该分组。
    pub fn matches(self, p: &PluginRow) -> bool {
        match self {
            PluginGroup::All => true,
            PluginGroup::FromMods => p
                .source_mod
                .as_deref()
                .is_some_and(|m| !m.eq_ignore_ascii_case("Overwrite")),
            PluginGroup::GameBase => p.source_mod.is_none() && !p.missing,
            PluginGroup::Forced => p.forced,
            PluginGroup::Disabled => !p.active,
            PluginGroup::Issues => {
                p.missing
                    || !p.missing_masters.is_empty()
                    || p.badges.iter().any(|b| b == "头错误")
            }
            PluginGroup::Dirty => p.dirty.is_some(),
        }
    }
}

/// 列表顶部“已激活”统计的悬浮明细类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SummaryHover {
    #[default]
    None,
    Mods,
    Plugins,
}

/// 左侧模组统计悬浮明细（全部）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModSummary {
    pub enabled: usize,
    pub mods: usize,
    pub unmanaged: usize,
    pub separators: usize,
    pub backups: usize,
}

/// 右侧插件统计悬浮明细（已激活 / 总计）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PluginSummary {
    pub active: usize,
    pub total: usize,
    pub esm_active: usize,
    pub esm: usize,
    pub esp_active: usize,
    pub esp: usize,
    pub esh_active: usize,
    pub esh: usize,
    pub esl_active: usize,
    pub esl: usize,
}

/// 需要确认的运维动作（确认框点击“确认”后才会发命令）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    CleanOverwrite,
    UninstallMod(i64),
    /// 批量卸载选中模组（需确认）。
    UninstallMods(Vec<i64>),
    DeleteDownload(String),
    RestoreSaveBackup(String),
    /// 删除存档（当前 profile 的 saves 下相对路径，需确认）。
    DeleteSave(String),
    /// 解压 BSA 到 Overwrite 同名文件夹（需确认）。
    ExtractBsa(String),
    /// 将选定文件夹压缩为 BSA 写入 Overwrite（需确认）。
    PackBsa(String),
    /// 删除非当前实例文件夹（需确认）。
    DeleteInstance(String),
    /// 彻底导入 MO2：复制成功后删除原 MO2 数据和 C 盘游戏数据（需确认）。
    ImportMo2Thorough { source: String },
    /// 从实例的可执行程序列表中移除指定程序（需确认，不删除磁盘文件）。
    RemoveExecutable { index: usize, title: String },
}

/// 当前打开的模态对话框。
#[derive(Debug, Clone)]
pub enum ActiveDialog {
    NewMod,
    NewSeparator,
    RenameSeparator { id: i64 },
    /// 重命名普通模组（输入框预填当前名称）。
    RenameMod { id: i64 },
    /// 自定义安装/扩展安装：应用内资源管理器视角选择弹窗。
    ExplorerPicker,
    /// 同名模组冲突：选择 替换 / 覆盖 / 新增。
    InstallConflict,
    /// 安装命名弹窗：新增模式下确认（或修改）模组名称。
    InstallName { mode: InstallMode },
    /// 普通安装进度条（无 FOMOD 时的精简安装弹窗）。
    InstallProgress,
    /// 通用长任务进度条（删除模组、准备启动程序等）。
    TaskProgress,
    /// Overwrite 右键“移动数据…”：勾选条目 + 选择目标模组。
    MoveOverwrite,
    /// 下载项只读信息面板。
    DownloadInfo,
    Meta { id: i64, name: String },
    /// 多选模组批量编辑版本与备注（统一覆盖，留空即清空）。
    BatchMeta { ids: Vec<i64> },
    /// 可执行程序编辑/新增（index 为 None 表示新增程序）。
    Executable { index: Option<usize>, title: String },
    /// 数据页文件实时预览（只读）。
    DataPreview,
    /// 模组只读信息面板（关闭时仅清空状态，不派发命令）。
    ModInfo,
    /// 实例管理器弹窗。
    InstanceManager,
    /// 配置档案管理器弹窗。
    ProfileManager,
    /// 实例 Skyrim*.ini 受控编辑弹窗。
    GameIni {
        file: mossc_app::GameIniFile,
    },
    /// 关于/声明面板。
    About,
    /// 安全模式警告弹窗（重大故障后返回主界面时弹出）。
    SafeMode,
    /// 本机 Agent 选择弹窗（人工智能按钮触发）。
    AgentChoices,
    Settings,
    /// 排序备份选择弹窗（列出当前档案全部备份，确认后还原）。
    OrderBackupPicker,
    InstallPreview,
    Confirm(PendingAction),
    LaunchConfirm(LaunchPreview),
}

impl ActiveDialog {
    /// 弹窗入场动画的稳定键：只区分弹窗种类，不包含序号/标题等内容，
    /// 从而在同一弹窗内切换程序、排序备份等数据时不会重播整窗淡入导致闪烁。
    pub fn animation_key(&self) -> &'static str {
        match self {
            ActiveDialog::NewMod => "new-mod",
            ActiveDialog::NewSeparator => "new-separator",
            ActiveDialog::RenameSeparator { .. } => "rename-separator",
            ActiveDialog::RenameMod { .. } => "rename-mod",
            ActiveDialog::ExplorerPicker => "explorer-picker",
            ActiveDialog::InstallConflict => "install-conflict",
            ActiveDialog::InstallName { .. } => "install-name",
            ActiveDialog::InstallProgress => "install-progress",
            ActiveDialog::TaskProgress => "task-progress",
            ActiveDialog::MoveOverwrite => "move-overwrite",
            ActiveDialog::DownloadInfo => "download-info",
            ActiveDialog::Meta { .. } => "meta",
            ActiveDialog::BatchMeta { .. } => "batch-meta",
            ActiveDialog::Executable { .. } => "executable",
            ActiveDialog::DataPreview => "data-preview",
            ActiveDialog::ModInfo => "mod-info",
            ActiveDialog::InstanceManager => "instance-manager",
            ActiveDialog::ProfileManager => "profile-manager",
            ActiveDialog::GameIni { .. } => "game-ini",
            ActiveDialog::About => "about",
            ActiveDialog::SafeMode => "safe-mode",
            ActiveDialog::AgentChoices => "agent-choices",
            ActiveDialog::Settings => "settings",
            ActiveDialog::OrderBackupPicker => "order-backup-picker",
            ActiveDialog::InstallPreview => "install-preview",
            ActiveDialog::Confirm(_) => "confirm",
            ActiveDialog::LaunchConfirm(_) => "launch-confirm",
        }
    }
}

/// 模组行内双击编辑的字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineEditField {
    Name,
    Notes,
    Version,
}

/// 左侧模组列表的一行（经过筛选/折叠后的视图项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModViewItem {
    /// `AppState.mods` 下标。
    pub row_idx: usize,
    /// 稳定显示 id（Overwrite 为 -1）。
    pub id: i64,
}

/// 冲突关联视觉语义（纯数据，供渲染与单测断言）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowVisual {
    pub selected: bool,
    /// 选中行覆盖其它 → 对应其它行绿色；其它行覆盖选中 → 橙色；0 无关系。
    pub relation: u8,
    pub is_related: bool,
    pub wins: usize,
    pub loses: usize,
}

/// 在选中某模组后计算另一行的覆盖关系视觉语义（未选中时不显示任何冲突信息）。
pub fn row_visual(selected: Option<&str>, state: &AppState, row: &ModRow) -> RowVisual {
    let Some(sel) = selected else {
        return RowVisual::default();
    };
    if sel.eq_ignore_ascii_case(&row.name) {
        return RowVisual {
            selected: true,
            relation: 0,
            is_related: false,
            wins: row.conflict_wins,
            loses: row.conflict_loses,
        };
    }
    let relation = state.conflict_relation(sel, &row.name);
    RowVisual {
        selected: false,
        relation,
        is_related: relation != 0,
        wins: 0,
        loses: 0,
    }
}

/// 模组列表中的分组符分组：分组符名称 + 其下方直属普通模组数量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSeparatorGroup {
    pub name: String,
    pub count: usize,
}

/// 判断文件名是否为 Windows 可执行程序（.exe，不区分大小写）。
pub fn is_program_file_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
}

/// 插件是否可参与批量启停与批量拖拽（强制插件与缺失文件不参与）。
pub fn plugin_is_selectable(plugin: &PluginRow) -> bool {
    !plugin.forced && !plugin.missing
}

/// 当前状态中所有可用的模组分组符分组（按 modlist 显示顺序）。
pub fn available_mod_separators(state: &AppState) -> Vec<ModSeparatorGroup> {
    let mods = &state.mods;
    let mut groups = Vec::new();
    for (idx, row) in mods.iter().enumerate() {
        if row.kind.is_separator() {
            let count = mods[idx + 1..]
                .iter()
                .take_while(|r| !r.kind.is_separator())
                .filter(|r| r.kind.is_ordinary())
                .count();
            groups.push(ModSeparatorGroup {
                name: row.name.clone(),
                count,
            });
        }
    }
    groups
}

/// 应用左侧模组分组符分组筛选：`group = None` 为全部视图；否则只显示所选分组符
/// 及其下方、下一个分组符之前的普通模组（忽略折叠状态，隐藏非托管项与 Overwrite）。
pub fn build_mod_view_filtered(
    state: &AppState,
    query: &str,
    group: Option<&str>,
) -> Vec<ModViewItem> {
    let Some(separator) = group else {
        return build_mod_view(state, query);
    };
    let q = query.trim().to_lowercase();
    let Some(start) = state
        .mods
        .iter()
        .position(|row| row.kind.is_separator() && row.name.eq_ignore_ascii_case(separator))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (row_idx, row) in state.mods.iter().enumerate().skip(start) {
        if row_idx > start && row.kind.is_separator() {
            break;
        }
        if row_idx == start || row.kind.is_ordinary() {
            if q.is_empty() || matches_mod(row, &q) {
                out.push(ModViewItem { row_idx, id: row.id });
            }
        }
    }
    out
}

fn matches_mod(row: &ModRow, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    let kind = match row.kind {
        ModKind::Enabled => "启用",
        ModKind::Disabled => "禁用",
        ModKind::SeparatorExpanded => "分组符 分组",
        ModKind::SeparatorCollapsed => "分组符 分组",
        ModKind::Unmanaged => "非托管 dlc 本体",
        ModKind::Overwrite => "overwrite 输出",
    };
    row.name.to_lowercase().contains(query_lower)
        || row.detail.to_lowercase().contains(query_lower)
        || row
            .version
            .as_deref()
            .is_some_and(|v| v.to_lowercase().contains(query_lower))
        || row
            .notes
            .as_deref()
            .is_some_and(|n| n.to_lowercase().contains(query_lower))
        || row.badge.as_deref().unwrap_or("").to_lowercase().contains(query_lower)
        || kind.contains(query_lower)
}

/// 根据筛选词与折叠状态构建左侧可见行（优先级升序显示顺序；Overwrite 恒在末尾可见）。
pub fn build_mod_view(state: &AppState, query: &str) -> Vec<ModViewItem> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    let mut hidden_by_separator = false;
    for (row_idx, row) in state.mods.iter().enumerate() {
        if row.kind.is_separator() {
            hidden_by_separator = row.collapsed;
            if q.is_empty() || matches_mod(row, &q) {
                out.push(ModViewItem { row_idx, id: row.id });
            }
            continue;
        }
        if row.kind == ModKind::Overwrite {
            if q.is_empty() || matches_mod(row, &q) {
                out.push(ModViewItem { row_idx, id: row.id });
            }
            continue;
        }
        if hidden_by_separator {
            continue;
        }
        if q.is_empty() || matches_mod(row, &q) {
            out.push(ModViewItem { row_idx, id: row.id });
        }
    }
    out
}

fn matches_plugin(row: &PluginRow, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    row.name.to_lowercase().contains(query_lower)
        || row.detail.to_lowercase().contains(query_lower)
        || row.badge.as_deref().unwrap_or("").to_lowercase().contains(query_lower)
        || row.source_mod.as_deref().unwrap_or("").to_lowercase().contains(query_lower)
}

/// 右侧插件可见下标（指向 `AppState.plugins`）；分组筛选与搜索框叠加生效。
pub fn build_plugin_view(state: &AppState, query: &str, group: PluginGroup) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    state
        .plugins
        .iter()
        .enumerate()
        .filter(|(_, p)| group.matches(p) && matches_plugin(p, &q))
        .map(|(i, _)| i)
        .collect()
}

/// 从来源模组全名中提取短前缀（如 `A03 - 高清...` → `A03`），仅用于列表显示；
/// 定位模组仍使用完整 `source_mod`。没有分组符时回退整个名称。
pub fn source_mod_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    let bracketed = trimmed.starts_with(['[', '(', '（', '【']);
    let cleaned = trimmed.trim_start_matches(['[', '(', '（', '【']);
    let closing = bracketed
        .then(|| cleaned.find([']', ')', '）', '】']))
        .flatten();
    let search = closing.map(|end| &cleaned[..end]).unwrap_or(cleaned);
    let end = search
        .char_indices()
        .find(|(_, c)| {
            c.is_whitespace()
                || matches!(c, '-' | '—' | '_' | ':' | '：' | '·' | '|' | '/' | '\\')
        })
        .map(|(i, _)| i)
        .unwrap_or(search.len());
    let prefix = &search[..end];
    if prefix.is_empty() {
        trimmed
    } else {
        prefix
    }
}

/// 分组符行视觉语义：仅当“选中了某个模组 + 该分组符处于折叠状态 + 折叠区内存在
/// 与选中模组有覆盖关系的模组”时高亮；其它情况保持中性样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeparatorVisual {
    /// 0=不高亮；1=选中覆盖折叠区内模组（绿）；2=折叠区内模组覆盖选中（橙）；3=互有（第三色）。
    pub relation: u8,
}

impl SeparatorVisual {
    pub fn highlighted(self) -> bool {
        self.relation != 0
    }
}

/// 计算折叠分组符内隐藏模组与选中模组的聚合覆盖关系。
/// 展开状态直接高亮内部具体模组，分组符本身不再高亮。
pub fn separator_visual(
    selected: Option<&str>,
    state: &AppState,
    row_idx: usize,
    collapsed: bool,
) -> SeparatorVisual {
    let Some(sel) = selected else {
        return SeparatorVisual::default();
    };
    if !collapsed {
        return SeparatorVisual::default();
    }
    let Some(row) = state.mods.get(row_idx) else {
        return SeparatorVisual::default();
    };
    if !row.kind.is_separator() {
        return SeparatorVisual::default();
    }
    let mut relation = 0u8;
    for next in state.mods.iter().skip(row_idx + 1) {
        if next.kind.is_separator() {
            break;
        }
        if next.kind == ModKind::Overwrite {
            break;
        }
        relation |= state.conflict_relation(sel, &next.name);
        if relation == 3 {
            break;
        }
    }
    SeparatorVisual { relation }
}

/// 分组符在界面上的展示名：去掉存储用的英文后缀 `_separator`（大小写不敏感）。
pub fn separator_display_name(name: &str) -> &str {
    let trimmed = name.trim();
    const SUFFIX: &str = "_separator";
    if trimmed.len() >= SUFFIX.len()
        && trimmed.as_bytes()[trimmed.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX.as_bytes())
    {
        let base = trimmed[..trimmed.len() - SUFFIX.len()].trim_end();
        if !base.is_empty() {
            return base;
        }
    }
    trimmed
}

/// 某个分组符“母级”直接管辖的成员数量（其后直到下一个分组符之前的模组行，不含 Overwrite）。
pub fn separator_child_count(state: &AppState, row_idx: usize) -> usize {
    let Some(row) = state.mods.get(row_idx) else {
        return 0;
    };
    if !row.kind.is_separator() {
        return 0;
    }
    state
        .mods
        .iter()
        .skip(row_idx + 1)
        .take_while(|next| !next.kind.is_separator() && next.kind != ModKind::Overwrite)
        .count()
}

/// 运行信息面板的耗时文本：小于 1 秒用毫秒，否则用两位小数的秒。
pub fn format_elapsed_ms(ms: f64) -> String {
    if !ms.is_finite() || ms < 0. {
        return "—".into();
    }
    if ms < 1000. {
        format!("{ms:.0} {}", crate::i18n::tr("毫秒"))
    } else {
        format!("{:.2} {}", ms / 1000., crate::i18n::tr("秒"))
    }
}

/// 千分位整数格式（运行信息面板展示扫描文件总数）。
pub fn format_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 下载页字节数文本（B / KB / MB / GB）。
pub fn format_download_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * 1024.;
    const GB: f64 = 1024. * 1024. * 1024.;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

/// 下载速度文本（字节/秒）。
pub fn format_download_speed(bps: u64) -> String {
    if bps == 0 {
        "0 B/s".into()
    } else {
        format!("{}/s", format_download_bytes(bps))
    }
}

/// 下载剩余时间估算；速度未知或已完成时返回 `—`。
pub fn format_download_eta(downloaded: u64, total: u64, speed_bps: u64) -> String {
    if total == 0 || speed_bps == 0 || downloaded >= total {
        return "—".into();
    }
    let secs = (total - downloaded) / speed_bps;
    if secs >= 3600 {
        format!(
            "{} {} {} {} {}",
            crate::i18n::tr("约"),
            secs / 3600,
            crate::i18n::tr("小时"),
            (secs % 3600) / 60,
            crate::i18n::tr("分")
        )
    } else if secs >= 60 {
        format!(
            "{} {} {} {} {}",
            crate::i18n::tr("约"),
            secs / 60,
            crate::i18n::tr("分"),
            secs % 60,
            crate::i18n::tr("秒")
        )
    } else {
        format!("{} {secs} {}", crate::i18n::tr("约"), crate::i18n::tr("秒"))
    }
}


/// 把 `Phase` 转成中文状态文本（顶栏阶段胶囊用）。
pub fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Editing => "编辑态",
        Phase::Running => "运行态（已锁定）",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        format_count, format_download_bytes, format_download_eta, format_download_speed,
        format_elapsed_ms, separator_display_name, source_mod_prefix, ActiveDialog,
        SeparatorVisual,
    };

    #[test]
    fn active_dialog_animation_key_is_stable_while_switching_executables() {
        let first = ActiveDialog::Executable {
            index: Some(0),
            title: "A".into(),
        };
        let second = ActiveDialog::Executable {
            index: Some(1),
            title: "B".into(),
        };
        assert_eq!(first.animation_key(), second.animation_key());
        assert_eq!(first.animation_key(), "executable");
        assert_ne!(
            ActiveDialog::ProfileManager.animation_key(),
            ActiveDialog::GameIni {
                file: mossc_app::GameIniFile::Skyrim,
            }
            .animation_key()
        );
    }

    #[test]
    fn download_formatters_are_readable() {
        assert_eq!(format_download_bytes(0), "0 B");
        assert_eq!(format_download_bytes(1536), "1.5 KB");
        assert_eq!(format_download_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_download_speed(0), "0 B/s");
        assert_eq!(format_download_speed(2 * 1024 * 1024), "2.0 MB/s");
        assert_eq!(format_download_eta(0, 10 * 1024 * 1024, 1024 * 1024), "约 10 秒");
        assert_eq!(format_download_eta(0, 100, 0), "—");
        assert_eq!(format_download_eta(100, 100, 10), "—");
    }

    #[test]
    fn separator_display_hides_storage_english_suffix() {
        assert_eq!(separator_display_name("分组_separator"), "分组");
        assert_eq!(separator_display_name("纹理大修_separator"), "纹理大修");
        assert_eq!(separator_display_name("AAA_SEPARATOR"), "AAA");
        assert_eq!(separator_display_name("普通名称"), "普通名称");
        assert_eq!(separator_display_name("_separator"), "_separator", "纯后缀不剥离为空");
        assert_eq!(separator_display_name("  带空格  "), "带空格");
    }

    #[test]
    fn source_mod_display_uses_short_prefix_only() {
        assert_eq!(source_mod_prefix("A03 - 高清地图纹理"), "A03");
        assert_eq!(source_mod_prefix("[B12] 光照大修"), "B12");
        assert_eq!(source_mod_prefix("C07: 角色美化"), "C07");
        assert_eq!(source_mod_prefix("HighMod"), "HighMod");
        assert_eq!(source_mod_prefix("  "), "");
    }

    #[test]
    fn info_panel_formatters_are_readable() {
        assert_eq!(format_elapsed_ms(850.), "850 毫秒");
        assert_eq!(format_elapsed_ms(1820.), "1.82 秒");
        assert_eq!(format_elapsed_ms(-1.), "—");
        assert_eq!(format_count(198566), "198,566");
        assert_eq!(format_count(999), "999");
        assert!(!SeparatorVisual::default().highlighted());
        assert!(SeparatorVisual { relation: 1 }.highlighted());
    }
}