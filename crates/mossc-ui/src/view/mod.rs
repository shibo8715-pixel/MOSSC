//! 主窗口会话状态、命令派发、视图缓存、对话框调度与交互逻辑。
//!
//! 数据层级：
//! - 领域层：`service: AppService`（唯一事实来源）+ `state: AppState`（只读渲染快照）；
//! - UI 模型层：`ui_model` 中的标签页/浮层/对话框/摘要等纯数据；
//! - 布局层：`layout` 中的尺寸与几何计算；
//! - 本模块只保存“本次窗口会话内”的 UI 状态，并把所有写操作发成 `AppCommand`。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{ScrollbarHandle as _, VirtualListScrollHandle};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::select::{SearchableVec, SelectState};
use gpui_kit::*;
use mossc_app::{
    AgentChoice, AppCommand, AppEvent, AppService, AppState, DownloadInfoData, ExtensionKind,
    ExplorerPickerData, InstallMode, InstallPreviewData, InstallProgressData,
    LanguagePackageInfo, ModInfoData, ModKind, Phase, PickerPurpose,
    SaveInfoData, ThemePackageInfo,
};

use crate::i18n::tr;
use crate::layout::*;
use crate::ui_model::{
    build_mod_view_filtered, build_plugin_view, row_visual, ActiveDialog,
    DropdownKind, InlineEditField, MainTab, ModSummary, ModViewItem, PendingAction, PluginGroup,
    PluginSummary, RowVisual, SettingsToggles, SummaryHover,
};
use crate::ui_model::plugin_is_selectable;

/// 对话框底部可选的自定义动作按钮（如安装同名冲突时的 替换/覆盖/新增）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtraActionStyle {
    Primary,
    Danger,
    Outline,
}

#[derive(Clone)]
pub(crate) struct DialogExtraAction {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) style: ExtraActionStyle,
    pub(crate) on_click: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
}

/// 自定义居中模态窗口内容（无边框、可拖拽；渲染由 `render/dialogs/` 统一负责）。
#[derive(Clone)]
pub(crate) struct DialogView {
    pub(crate) title: &'static str,
    pub(crate) ok_text: &'static str,
    pub(crate) danger: bool,
    pub(crate) show_cancel: bool,
    /// 是否显示底部按钮栏（安装进度弹窗不显示，只展示进度条）。
    pub(crate) show_footer: bool,
    /// 是否为内容区自动加内边距（设置面板自带边距，其余对话框默认带内边距）。
    pub(crate) padded: bool,
    pub(crate) width: Option<f32>,
    /// 非空时替代默认“确定”按钮（用于多选一动作）。
    pub(crate) actions: Vec<DialogExtraAction>,
    pub(crate) content: Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>,
}

/// 当前按住对话框标题栏拖动时的起点与初始偏移。
#[derive(Debug, Clone, Copy)]
pub(crate) struct DialogDrag {
    pub(crate) start_x: f32,
    pub(crate) start_y: f32,
    pub(crate) base_x: f32,
    pub(crate) base_y: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScrollbarAnim {
    pub expanded: bool,
    /// 每次展开/收拢目标切换自增；动画元素 id 带上它，保证每次切换都从 0 重新播放。
    pub seq: u64,
}

#[derive(Debug, Clone)]
pub(crate) enum DragKind {
    Split,
    Col {
        plugin: bool,
        idx: usize,
        start_x: f32,
        start_cols: [f32; 4],
    },
    Mod { from_id: i64, start_y: f32, active: bool },
    Plugin { from_name: String, start_y: f32, active: bool },
    ModScrollbar,
    PluginScrollbar,
    PackagesScrollbar,
    DataScrollbar,
}

/// 右侧非虚拟列表（封装包 / 数据）的自绘滚动条槽位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuxScroll {
    Packages,
    Data,
}

/// 主窗口持有的全部输入实体（筛选框、对话框输入框）。
///
/// 这些实体由 GPUI 管理生命周期，统一收拢在此结构里，避免窗口结构体平铺 10 个字段
/// 以及在多个构造路径里重复初始化。
pub(crate) struct UiInputs {
    pub(crate) mod_filter: Entity<InputState>,
    pub(crate) plugin_filter: Entity<InputState>,
    pub(crate) data_filter: Entity<InputState>,
    pub(crate) archive_filter: Entity<InputState>,
    /// 下载页：手动粘贴 N 网 nxm:// 链接输入框。
    pub(crate) nxm_link: Entity<InputState>,
    pub(crate) mod_name: Entity<InputState>,
    pub(crate) sep_name: Entity<InputState>,
    pub(crate) meta_version: Entity<InputState>,
    pub(crate) meta_notes: Entity<TextareaState>,
    pub(crate) exe_title: Entity<InputState>,
    pub(crate) exe_binary: Entity<InputState>,
    pub(crate) exe_args: Entity<InputState>,
    pub(crate) exe_workdir: Entity<InputState>,
    pub(crate) exe_output: Entity<InputState>,
    pub(crate) settings_mods: Entity<InputState>,
    pub(crate) settings_overwrite: Entity<InputState>,
    pub(crate) settings_instance: Entity<InputState>,
    /// 设置面板：主题下拉框（浅色 / 深色）。
    pub(crate) settings_theme_select: Entity<SelectState<SearchableVec<String>>>,
    /// 设置面板：语言下拉框（简体中文 / 美式英语）。
    pub(crate) settings_language_select: Entity<SelectState<SearchableVec<String>>>,
    pub(crate) settings_nexus_user: Entity<InputState>,
    pub(crate) settings_nexus_key: Entity<InputState>,
    /// 配置档案/实例管理器弹窗内联操作输入框（新建、重命名、游戏位置、数据目录等共用）。
    pub(crate) manager_name: Entity<InputState>,
    /// 新建实例：该实例绑定的数据目录与游戏根目录。
    pub(crate) manager_data_dir: Entity<InputState>,
    pub(crate) manager_game_path: Entity<InputState>,
}

/// 模组行内编辑会话：双击名称/备注/版本进入，Enter 或失焦提交，切换编辑对象时替换旧会话。
pub(crate) struct InlineEdit {
    pub(crate) mod_id: i64,
    pub(crate) mod_name: String,
    pub(crate) field: InlineEditField,
    pub(crate) input: Entity<InputState>,
    /// 输入框事件订阅；丢弃会话时随结构体一起释放，避免旧输入框回调残留。
    _sub: Subscription,
}

/// 主窗口会话状态（`MosscWindow` 的字段按职责分组，便于后续扩展时定位）：
///
/// 1. **领域连接**：`service`、`state`、`init_error` —— 只读消费 `mossc-app`，写操作全部走 `dispatch`；
/// 2. **操作反馈**：`status_text`、`status_is_error`；
/// 3. **选择与筛选**：`selected_mod`、`selected_plugin`、`mod_filter`、`plugin_filter`、`active_tab`；
/// 4. **布局会话**：`left_ratio`、`mod_cols`、`plugin_cols`、`last_*_width/height`（几何计算统一在 `layout`）；
/// 5. **派生视图缓存**：`mod_view`、`plugin_view`、`*_row_sizes`、`*_scroll`、`*_summary`；
/// 6. **浮层与对话框**：`inputs`、`open_dropdown`、`hover_summary`、`dialog`、`launch_diag_text`；
/// 7. **交互与运行时**：`drag*`、`window_drag_armed`、`scrollbar_hover_*`、`startup_ms`、`last_refresh_ms`、`poll_task`、`_subs`。
pub struct MosscWindow {
    // 领域连接（AppService 是唯一事实来源）
    pub(crate) service: Option<AppService>,
    pub(crate) state: Option<Arc<AppState>>,
    /// 下载任务高频进度覆盖（只存在于界面会话；避免为每个进度事件修改共享 `Arc<AppState>`）。
    pub(crate) live_download_tasks: Option<Vec<mossc_app::DownloadTaskData>>,
    /// 与 `live_download_tasks` 配套的活动任务数覆盖（驱动轮询频率）。
    pub(crate) live_downloads_active: Option<usize>,
    /// 手动更新检查是否进行中（仅用于轮询，不改动下载后台状态）。
    pub(crate) mod_update_running: bool,
    /// 手动更新检查得到的模组最新版本覆盖（键为小写模组名，避免替换整份 AppState）。
    pub(crate) live_mod_versions: std::collections::BTreeMap<String, String>,
    /// 当前行内编辑会话（名称 / 备注 / 版本）。
    pub(crate) inline_edit: Option<InlineEdit>,
    pub(crate) init_error: Option<String>,

    pub(crate) status_text: String,
    pub(crate) status_is_error: bool,

    pub(crate) selected_mod: Option<String>,
    /// Ctrl/Shift 多选中的模组名称集合（始终包含主选中项）。
    pub(crate) selected_mods: Vec<String>,
    pub(crate) selected_plugin: Option<String>,
    /// Ctrl/Shift 多选中的插件名称集合（仅包含可参与批量操作的插件；主选中项可额外为强制/缺失插件）。
    pub(crate) selected_plugins: Vec<String>,
    pub(crate) mod_filter: String,
    pub(crate) plugin_filter: String,
    pub(crate) data_filter: String,
    pub(crate) archive_filter: String,
    /// Data 页已展开的目录路径（小写；默认全部折叠，仅根级条目可见）。
    pub(crate) data_expanded: HashSet<String>,
    /// Data 页是否只显示冲突条目（冲突筛选）。
    pub(crate) data_conflicts_only: bool,
    /// 左侧模组前缀分组筛选（`None` = 无分组）。
    pub(crate) mod_group: Option<String>,
    /// 右侧插件分组筛选维度（会话状态，默认全部分组）。
    pub(crate) plugin_group: PluginGroup,
    pub(crate) active_tab: MainTab,
    pub(crate) left_ratio: f32,
    pub(crate) mod_cols: [f32; 4],
    pub(crate) plugin_cols: [f32; 4],

    pub(crate) mod_view: Vec<ModViewItem>,
    pub(crate) plugin_view: Vec<usize>,
    pub(crate) mod_row_sizes: Rc<Vec<Size<Pixels>>>,
    pub(crate) plugin_row_sizes: Rc<Vec<Size<Pixels>>>,
    pub(crate) mod_scroll: VirtualListScrollHandle,
    pub(crate) plugin_scroll: VirtualListScrollHandle,
    pub(crate) packages_scroll: ScrollHandle,
    pub(crate) data_scroll: ScrollHandle,

    pub(crate) inputs: UiInputs,

    pub(crate) open_dropdown: Option<DropdownKind>,
    /// 各下拉/弹出菜单触发控件的最近一次布局包围盒（窗口坐标）；由触发控件内的
    /// `canvas` 在预绘制阶段写入，浮层据此紧贴触发器定位并自动收边。
    pub(crate) dropdown_anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    pub(crate) hover_summary: SummaryHover,
    pub(crate) mod_summary: ModSummary,
    pub(crate) plugin_summary: PluginSummary,
    pub(crate) dialog: Option<ActiveDialog>,
    /// “人工智能”弹窗：本机可用 Agent 列表。
    pub(crate) agent_choices: Vec<AgentChoice>,
    /// 当前对话框的标题/按钮/内容构建器（自定义可拖拽居中模态）。
    pub(crate) dialog_view: Option<DialogView>,
    /// 对话框相对屏幕居中的偏移（拖动标题栏改变；每次打开归零）。
    pub(crate) dialog_offset: (f32, f32),
    pub(crate) dialog_drag: Option<DialogDrag>,
    /// 应用内资源管理器视角选择弹窗（Mod 文件夹 / 主题文件 / 语言文件 / 插件文件夹）。
    pub(crate) explorer_picker: Option<ExplorerPickerData>,
    /// 文件选择模式下当前高亮的文件路径。
    pub(crate) explorer_selected_file: Option<String>,
        /// 排序备份选择弹窗数据（模组/插件排序备份列表）。
    pub(crate) order_backup_list: Option<mossc_app::OrderBackupListData>,
    /// 当前安装预览数据（FOMOD 向导 / 同名冲突选择共用）。
    pub(crate) install_preview: Option<InstallPreviewData>,
    /// FOMOD 向导当前步骤下标（从 0 开始）。
    pub(crate) fomod_step: usize,
    /// 普通安装进度（进度条弹窗）。
    pub(crate) install_progress: Option<InstallProgressData>,
    /// 通用长任务进度（删除模组/启动程序进度条弹窗）。
    pub(crate) task_progress: Option<mossc_app::TaskProgressData>,
    /// 可执行程序配置：输出到模组输入框正在输入时展示匹配模组菜单（与对话框内容共享）。
    pub(crate) exe_output_suggest_open: Rc<Cell<bool>>,
    /// 下载项只读信息面板数据。
    pub(crate) download_info: Option<DownloadInfoData>,
    /// 模组信息弹窗当前标签页与数据快照（用于刷新后保留页面、上下切换模组）。
    pub(crate) mod_info_tab: usize,
    pub(crate) mod_info_data: Option<ModInfoData>,
    /// 配置档案管理器快照与面板实体。
    pub(crate) profile_manager: Option<mossc_app::ProfileManagerData>,
    pub(crate) profile_panel: Option<Entity<crate::render::dialogs::ProfileManagerPanel>>,
    /// 实例管理器快照与面板实体。
    pub(crate) instance_manager: Option<mossc_app::InstanceManagerData>,
    pub(crate) instance_panel: Option<Entity<crate::render::dialogs::InstanceManagerPanel>>,
    /// 点击顶栏实例框请求实例快照后：收到 `InstanceManager` 事件时展开下拉切换浮层。
    pub(crate) pending_instance_dropdown: bool,
    /// 点击“管理实例”请求实例快照后：收到 `InstanceManager` 事件时打开管理器弹窗。
    pub(crate) pending_instance_dialog: bool,
    /// 最近一次导出诊断包的路径（设置 → 诊断页展示；仅本次会话有效）。
    pub(crate) last_diag_export: Option<String>,
    /// 最近一次导出可分享模组清单的路径（设置 → 诊断页展示；仅本次会话有效）。
    pub(crate) last_modlist_export: Option<String>,
    /// 档案 INI 受控编辑器的多行文本框（仅在打开 Skyrim.ini / SkyrimPrefs.ini 编辑弹窗时存在）。
    pub(crate) game_ini_editor: Option<Entity<TextareaState>>,
    /// 存档页当前选中的存档（相对路径）与解析结果。
    pub(crate) selected_save: Option<String>,
    pub(crate) save_info: Option<SaveInfoData>,
    pub(crate) save_info_loading: bool,
    /// 下一次打开设置对话框时直接定位到 Nexus Mods 页（未配置 API Key 时由 nxm 链接触发）。
    pub(crate) open_settings_nexus_next: bool,
    /// Overwrite“移动数据…”对话框：全部顶层条目与勾选集合。
    pub(crate) move_overwrite_entries: Vec<String>,
    pub(crate) move_overwrite_checked: HashSet<String>,
    /// Overwrite“移动数据…”对话框：目标模组名。
    pub(crate) move_overwrite_target: Option<String>,
    /// 设置面板行为开关草稿（打开设置时从 SettingsData 载入，确认时提交）。
    pub(crate) settings_toggles: SettingsToggles,
    /// MO2 导入弹窗中的“彻底导入”勾选状态（复制成功后删除原 MO2 数据和 C 盘游戏数据）。
    pub(crate) mo2_thorough_import: bool,
    pub(crate) launch_diag_text: String,

    pub(crate) drag: Option<DragKind>,
    /// 在窗口空白区域按下左键后是否允许拖动窗口（真正移动需等鼠标移动，避免吞掉点击）。
    pub(crate) window_drag_armed: bool,
    pub(crate) drag_mod_hover: Option<usize>,
    pub(crate) drag_plugin_hover: Option<usize>,
    /// 自绘滚动条是否因鼠标悬停而展开（按左右两个列表分别记录）。
    pub(crate) scrollbar_hover_mods: bool,
    pub(crate) scrollbar_hover_plugins: bool,
    pub(crate) scrollbar_hover_packages: bool,
    pub(crate) scrollbar_hover_data: bool,
    /// 滚动条展开/收拢动画状态：[模组列表, 插件列表]。
    pub(crate) scrollbar_anim: [ScrollbarAnim; 2],
    /// 右侧非虚拟列表滚动条动画状态：[封装包, 数据]。
    pub(crate) scrollbar_anim_aux: [ScrollbarAnim; 2],
    /// 启动加载耗时（毫秒，`AppService::open` 实测）与最近一次手动刷新耗时。
    pub(crate) startup_ms: f64,
    pub(crate) last_refresh_ms: Option<f64>,
    /// Running 阶段是否释放过列表缓存；下一次 StateUpdated 需要无条件重建视图。
    pub(crate) ui_caches_released: bool,
    /// 右侧标签切换代数：每次切换递增，驱动内容淡入/指示条生长动画重播。
    pub(crate) tab_switch_seq: u64,
    pub(crate) last_window_width: f32,
    pub(crate) last_window_height: f32,
    /// 主区域左右面板实际可用宽度（用于内部列自适应重排）。
    pub(crate) last_left_width: f32,
    pub(crate) last_right_width: f32,
    /// 已应用到 GPUI 的主题/语言指纹：状态刷新未改变时跳过昂贵的全局主题刷新与语言切换。
    pub(crate) applied_theme_sig: String,
    pub(crate) applied_language_sig: String,
    pub(crate) poll_task: Option<Task<()>>,
    /// 启动准备阶段的短周期轮询任务（约 30ms）；准备完成或失败后自动清空。
    pub(crate) launch_poll_task: Option<Task<()>>,
    pub(crate) _subs: Vec<Subscription>,
}

mod dialogs;
mod events;
mod mouse;
mod scrollbar;
mod theme_lang;
#[cfg(test)]
mod tests;

pub(crate) use theme_lang::*;

impl UiInputs {
    /// 创建全部输入实体（占位符文案集中在此处维护）。
    fn new(window: &mut Window, cx: &mut Context<MosscWindow>) -> Self {
        Self {
            mod_filter: cx.new(|cx| InputState::new(window, cx).placeholder(tr("筛选模组…"))),
            plugin_filter: cx.new(|cx| InputState::new(window, cx).placeholder(tr("筛选插件…"))),
            data_filter: cx.new(|cx| InputState::new(window, cx).placeholder(tr("筛选数据文件…"))),
            archive_filter: cx.new(|cx| InputState::new(window, cx).placeholder(tr("筛选封装包…"))),
            nxm_link: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("粘贴 N 网 nxm:// 下载链接（如 nxm://skyrimspecialedition/mods/…/files/…）")
            }),
            mod_name: cx.new(|cx| InputState::new(window, cx).placeholder("新模组名称")),
            sep_name: cx.new(|cx| {
                InputState::new(window, cx).placeholder("分组名称（自动补 _separator）")
            }),
            meta_version: cx.new(|cx| InputState::new(window, cx).placeholder("版本（可留空）")),
            meta_notes: cx.new(|cx| TextareaState::new(window, cx).placeholder("备注（可留空）")),
            exe_title: cx.new(|cx| InputState::new(window, cx).placeholder("标题")),
            exe_binary: cx.new(|cx| InputState::new(window, cx).placeholder("程序路径")),
            exe_args: cx.new(|cx| InputState::new(window, cx).placeholder("启动参数（可留空）")),
            exe_workdir: cx.new(|cx| InputState::new(window, cx).placeholder("工作目录（可留空）")),
            exe_output: cx.new(|cx| {
                InputState::new(window, cx).placeholder("输出到模组（留空表示不输出）")
            }),
            settings_mods: cx.new(|cx| InputState::new(window, cx).placeholder("模组目录")),
            settings_overwrite: cx.new(|cx| InputState::new(window, cx).placeholder("Overwrite 目录")),
            settings_instance: cx.new(|cx| {
                InputState::new(window, cx).placeholder("实例配置文件（MOSSC.ini）")
            }),
            settings_theme_select: cx.new(|cx| {
                SelectState::new(SearchableVec::new(theme_select_items(&[])), None, window, cx)
            }),
            settings_language_select: cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(language_select_items(&[])),
                    None,
                    window,
                    cx,
                )
            }),
            settings_nexus_user: cx.new(|cx| InputState::new(window, cx).placeholder("N 网用户名")),
            settings_nexus_key: cx.new(|cx| {
                InputState::new(window, cx).placeholder("N 网个人 API Key")
            }),
            manager_name: cx.new(|cx| InputState::new(window, cx).placeholder("输入名称或路径")),
            manager_data_dir: cx.new(|cx| {
                InputState::new(window, cx).placeholder("该实例的数据目录（mods / profiles / overwrite 等）")
            }),
            manager_game_path: cx.new(|cx| {
                InputState::new(window, cx).placeholder("游戏根目录（包含游戏本体 exe）")
            }),
        }
    }
}

impl Drop for MosscWindow {
    fn drop(&mut self) {
        // 先取消界面轮询任务，释放其持有的窗口/实体引用，避免退出时等待下一次定时器唤醒。
        self.launch_poll_task = None;
        self.poll_task = None;
        if let Some(svc) = self.service.as_mut() {
            svc.shutdown();
        }
    }
}

impl MosscWindow {
    /// 打开默认数据根（`MOSSC_DATA_ROOT` / 数据根指针 / 默认路径）。
    pub fn new_default(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let started = Instant::now();
        // 真实启动走快速首屏：先展示模组/插件/下载等轻量数据，重型冲突索引与虚拟 Data 树在后台线程完成后增量刷新。
        match AppService::open_default_deferred() {
            Ok(mut svc) => {
                let startup_ms = started.elapsed().as_secs_f64() * 1000.;
                // 设置“启动时折叠全部分组符”开启时，启动默认折叠全部分组符（仅会话状态，不写盘）。
                if svc.settings().collapse_separators_on_start {
                    svc.set_all_separators_collapsed_session(true);
                }
                Self::with_service(svc, startup_ms, window, cx)
            }
            Err(e) => Self::with_error(format!("无法打开应用服务：{e}"), window, cx),
        }
    }

    /// 打开指定数据根（供测试与多实例扩展）。
    pub fn new_with_root(root: impl Into<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = root.into();
        let started = Instant::now();
        match AppService::open(root) {
            Ok(mut svc) => {
                let startup_ms = started.elapsed().as_secs_f64() * 1000.;
                if svc.settings().collapse_separators_on_start {
                    svc.set_all_separators_collapsed_session(true);
                }
                Self::with_service(svc, startup_ms, window, cx)
            }
            Err(e) => Self::with_error(format!("无法打开应用服务：{e}"), window, cx),
        }
    }

    /// 测试辅助：把启动默认折叠的分组符全部展开（不改变状态文本）。
    #[doc(hidden)]
    pub fn expand_all_separators_for_test(&mut self, cx: &mut Context<Self>) {
        let Some(svc) = self.service.as_mut() else { return };
        svc.set_all_separators_collapsed_session(false);
        self.state = Some(svc.state_arc());
        self.rebuild_views();
        cx.notify();
    }

    /// 测试辅助：按 Ctrl/Shift 规则模拟点击模组行以建立多选。
    #[doc(hidden)]
    pub fn select_mod_with_modifiers_for_test(
        &mut self,
        name: &str,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        self.select_mod_with_modifiers(name, ctrl, shift, cx);
    }

    /// 测试辅助：读取当前批量选择中的模组名称（按选择顺序）。
    #[doc(hidden)]
    pub fn selected_mods_for_test(&self) -> Vec<String> {
        self.selected_mods.clone()
    }

    /// 测试辅助：注入单个后台事件（安装预览 / 进度 / 错误等），不启动后台线程或写盘。
    #[doc(hidden)]
    pub fn simulate_event_for_test(
        &mut self,
        event: AppEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_events(vec![event], window, cx);
        cx.notify();
    }

    /// 测试辅助：注入下载任务展示数据并切到下载页（不启动网络/后台线程）。
    #[doc(hidden)]
    pub fn set_download_tasks_for_test(
        &mut self,
        tasks: Vec<mossc_app::DownloadTaskData>,
        cx: &mut Context<Self>,
    ) {
        self.live_downloads_active = Some(tasks.iter().filter(|t| t.phase.is_active()).count());
        self.live_download_tasks = Some(tasks);
        self.active_tab = MainTab::Downloads;
        cx.notify();
    }

    pub(super) fn with_error(message: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            service: None,
            state: None,
            live_download_tasks: None,
            live_downloads_active: None,
            mod_update_running: false,
            live_mod_versions: std::collections::BTreeMap::new(),
            inline_edit: None,
            init_error: Some(message.clone()),
            status_text: message,
            status_is_error: true,
            selected_mod: None,
            selected_mods: Vec::new(),
            selected_plugin: None,
            selected_plugins: Vec::new(),
            mod_filter: String::new(),
            plugin_filter: String::new(),
            data_filter: String::new(),
            archive_filter: String::new(),
            data_expanded: HashSet::new(),
            data_conflicts_only: false,
            mod_group: None,
            plugin_group: PluginGroup::All,
            active_tab: MainTab::Plugins,
            left_ratio: DEFAULT_LEFT_RATIO,
            mod_cols: DEFAULT_MOD_COLS,
            plugin_cols: DEFAULT_PLUGIN_COLS,
            mod_view: Vec::new(),
            plugin_view: Vec::new(),
            mod_row_sizes: Rc::new(Vec::new()),
            plugin_row_sizes: Rc::new(Vec::new()),
            mod_scroll: VirtualListScrollHandle::new(),
            plugin_scroll: VirtualListScrollHandle::new(),
            packages_scroll: ScrollHandle::new(),
            data_scroll: ScrollHandle::new(),
            inputs: UiInputs::new(window, cx),
            open_dropdown: None,
            dropdown_anchors: Rc::new(RefCell::new(HashMap::new())),
            hover_summary: SummaryHover::None,
            mod_summary: ModSummary::default(),
            plugin_summary: PluginSummary::default(),
            dialog: None,
            agent_choices: Vec::new(),
            dialog_view: None,
            dialog_offset: (0., 0.),
            dialog_drag: None,
            explorer_picker: None,
            explorer_selected_file: None,
            order_backup_list: None,
                        install_preview: None,
            fomod_step: 0,
            install_progress: None,
            task_progress: None,
            exe_output_suggest_open: Rc::new(Cell::new(false)),
            download_info: None,
            mod_info_tab: 3,
            mod_info_data: None,
            profile_manager: None,
            profile_panel: None,
            instance_manager: None,
            instance_panel: None,
            pending_instance_dropdown: false,
            pending_instance_dialog: false,
            last_diag_export: None,
            last_modlist_export: None,
            game_ini_editor: None,
            selected_save: None,
            save_info: None,
            save_info_loading: false,
            open_settings_nexus_next: false,
            move_overwrite_entries: Vec::new(),
            move_overwrite_checked: HashSet::new(),
            move_overwrite_target: None,
            settings_toggles: SettingsToggles::default(),
            mo2_thorough_import: false,
            launch_diag_text: String::new(),
            drag: None,
            window_drag_armed: false,
            drag_mod_hover: None,
            drag_plugin_hover: None,
            scrollbar_hover_mods: false,
            scrollbar_hover_plugins: false,
            scrollbar_hover_packages: false,
            scrollbar_hover_data: false,
            scrollbar_anim: [ScrollbarAnim::default(); 2],
            scrollbar_anim_aux: [ScrollbarAnim::default(); 2],
            startup_ms: 0.,
            last_refresh_ms: None,
            ui_caches_released: false,
            tab_switch_seq: 0,
            last_window_width: WINDOW_WIDTH,
            last_window_height: WINDOW_HEIGHT,
            last_left_width: 760.,
            last_right_width: 800.,
            applied_theme_sig: String::new(),
            applied_language_sig: String::new(),
            poll_task: None,
            launch_poll_task: None,
            _subs: Vec::new(),
        }
    }

    pub(super) fn with_service(
        svc: AppService,
        startup_ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = svc.state_arc();
        // 启动时先同步主题（含外部主题包调色板）与语言（含外部语言包），保证首帧渲染即为用户保存的设置。
        let dark = crate::theme::apply_theme_selection(&state.theme, &state.themes);
        crate::i18n::set_language_with_packages(&state.language, &state.languages);
        crate::theme::sync_gpui_theme(cx, dark);
        let applied_theme_sig = theme_fingerprint(&state.theme, &state.themes);
        let applied_language_sig = language_fingerprint(&state.language, &state.languages);
        let inputs = UiInputs::new(window, cx);
        let status = if state.language == "en-US" {
            format!("Ready: profile {}", state.profile_name)
        } else {
            format!("就绪：profile {}", state.profile_name)
        };

        let sub_mod = cx.subscribe(&inputs.mod_filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.mod_filter = this.inputs.mod_filter.read(cx).value().to_string();
                this.rebuild_mod_view();
                cx.notify();
            }
        });
        let sub_plugin = cx.subscribe(&inputs.plugin_filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.plugin_filter = this.inputs.plugin_filter.read(cx).value().to_string();
                this.rebuild_plugin_view();
                cx.notify();
            }
        });
        let sub_data = cx.subscribe(&inputs.data_filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.data_filter = this.inputs.data_filter.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub_archive = cx.subscribe(&inputs.archive_filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.archive_filter = this.inputs.archive_filter.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub_exe_output = cx.subscribe(&inputs.exe_output, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let q = this.inputs.exe_output.read(cx).value().trim().to_string();
                this.exe_output_suggest_open.set(!q.is_empty());
                cx.notify();
            }
        });

        // 操作记录的撤回/前进仅由顶栏按钮触发，不再占用全局键盘快捷键（Ctrl+Z / Ctrl+Y）。
        let mut this = Self {
            service: Some(svc),
            state: Some(state),
            live_download_tasks: None,
            live_downloads_active: None,
            mod_update_running: false,
            live_mod_versions: std::collections::BTreeMap::new(),
            inline_edit: None,
            init_error: None,
            status_text: status,
            status_is_error: false,
            selected_mod: None,
            selected_mods: Vec::new(),
            selected_plugin: None,
            selected_plugins: Vec::new(),
            mod_filter: String::new(),
            plugin_filter: String::new(),
            data_filter: String::new(),
            archive_filter: String::new(),
            data_expanded: HashSet::new(),
            data_conflicts_only: false,
            mod_group: None,
            plugin_group: PluginGroup::All,
            active_tab: MainTab::Plugins,
            left_ratio: DEFAULT_LEFT_RATIO,
            mod_cols: DEFAULT_MOD_COLS,
            plugin_cols: DEFAULT_PLUGIN_COLS,
            mod_view: Vec::new(),
            plugin_view: Vec::new(),
            mod_row_sizes: Rc::new(Vec::new()),
            plugin_row_sizes: Rc::new(Vec::new()),
            mod_scroll: VirtualListScrollHandle::new(),
            plugin_scroll: VirtualListScrollHandle::new(),
            packages_scroll: ScrollHandle::new(),
            data_scroll: ScrollHandle::new(),
            inputs,
            open_dropdown: None,
            dropdown_anchors: Rc::new(RefCell::new(HashMap::new())),
            hover_summary: SummaryHover::None,
            mod_summary: ModSummary::default(),
            plugin_summary: PluginSummary::default(),
            dialog: None,
            agent_choices: Vec::new(),
            dialog_view: None,
            dialog_offset: (0., 0.),
            dialog_drag: None,
            explorer_picker: None,
            explorer_selected_file: None,
            order_backup_list: None,
                        install_preview: None,
            fomod_step: 0,
            install_progress: None,
            task_progress: None,
            exe_output_suggest_open: Rc::new(Cell::new(false)),
            download_info: None,
            mod_info_tab: 3,
            mod_info_data: None,
            profile_manager: None,
            profile_panel: None,
            instance_manager: None,
            instance_panel: None,
            pending_instance_dropdown: false,
            pending_instance_dialog: false,
            last_diag_export: None,
            last_modlist_export: None,
            game_ini_editor: None,
            selected_save: None,
            save_info: None,
            save_info_loading: false,
            open_settings_nexus_next: false,
            move_overwrite_entries: Vec::new(),
            move_overwrite_checked: HashSet::new(),
            move_overwrite_target: None,
            settings_toggles: SettingsToggles::default(),
            mo2_thorough_import: false,
            launch_diag_text: String::new(),
            drag: None,
            window_drag_armed: false,
            drag_mod_hover: None,
            drag_plugin_hover: None,
            scrollbar_hover_mods: false,
            scrollbar_hover_plugins: false,
            scrollbar_hover_packages: false,
            scrollbar_hover_data: false,
            scrollbar_anim: [ScrollbarAnim::default(); 2],
            scrollbar_anim_aux: [ScrollbarAnim::default(); 2],
            startup_ms,
            last_refresh_ms: None,
            ui_caches_released: false,
            tab_switch_seq: 0,
            last_window_width: WINDOW_WIDTH,
            last_window_height: WINDOW_HEIGHT,
            last_left_width: 760.,
            last_right_width: 800.,
            applied_theme_sig,
            applied_language_sig,
            poll_task: None,
            launch_poll_task: None,
            _subs: vec![
                sub_mod,
                sub_plugin,
                sub_data,
                sub_archive,
                sub_exe_output,
            ],
        };
        this.rebuild_views();
        if crate::nxm_ipc::is_listener_active()
            || this.state.as_ref().is_some_and(|s| {
                s.background_jobs > 0
                    || s.downloads_active > 0
                    || s.phase.is_running()
                    || !matches!(s.agent_link_status, mossc_app::AgentLinkStatus::Disabled)
            })
        {
            this.start_poll_task(window, cx);
        }
        this
    }
    // ───────────────────────── 只读访问（测试/渲染共用） ─────────────────────────

    /// 进入模组行内编辑（双击名称 / 备注 / 版本栏位触发）。
    pub(crate) fn start_inline_edit(
        &mut self,
        mod_id: i64,
        mod_name: &str,
        field: InlineEditField,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mod_id < 0 {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |state, cx| {
            state.set_value(current, window, cx);
            state.focus(window, cx);
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_inline_edit(input.clone(), window, cx);
                }
                _ => {}
            },
        );
        self.inline_edit = Some(InlineEdit {
            mod_id,
            mod_name: mod_name.to_owned(),
            field,
            input: input.clone(),
            _sub: sub,
        });
        cx.notify();
    }

    /// 提交当前行内编辑（Enter 或失焦）：名称走 `RenameMod`，备注/版本合并当前另一字段后走 `SaveMeta`。
    pub(crate) fn commit_inline_edit(
        &mut self,
        source: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.inline_edit.take() else {
            return;
        };
        if edit.input.entity_id() != source.entity_id() {
            self.inline_edit = Some(edit);
            return;
        }
        let value = edit.input.read(cx).value().trim().to_string();
        match edit.field {
            InlineEditField::Name => {
                if value.is_empty() || value == edit.mod_name {
                    cx.notify();
                    return;
                }
                self.dispatch(
                    AppCommand::RenameMod {
                        id: edit.mod_id,
                        name: value,
                    },
                    window,
                    cx,
                );
            }
            InlineEditField::Notes | InlineEditField::Version => {
                let Some(row) = self.state.as_ref().and_then(|s| {
                    s.mods
                        .iter()
                        .find(|m| m.id == edit.mod_id && m.kind.is_ordinary())
                }) else {
                    cx.notify();
                    return;
                };
                let mut version = row.version.clone().unwrap_or_default();
                let mut notes = row.notes.clone().unwrap_or_default();
                match edit.field {
                    InlineEditField::Notes => notes = value,
                    InlineEditField::Version => version = value,
                    InlineEditField::Name => {}
                }
                self.dispatch(
                    AppCommand::SaveMeta {
                        id: edit.mod_id,
                        version,
                        notes,
                    },
                    window,
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// 测试辅助：当前行内编辑会话（模组 id、字段名、输入文本）。
    #[doc(hidden)]
    pub fn inline_edit_state_for_test(&self, cx: &App) -> Option<(i64, &'static str, String)> {
        let edit = self.inline_edit.as_ref()?;
        let field = match edit.field {
            InlineEditField::Name => "name",
            InlineEditField::Notes => "notes",
            InlineEditField::Version => "version",
        };
        Some((
            edit.mod_id,
            field,
            edit.input.read(cx).value().to_string(),
        ))
    }

    pub fn state(&self) -> Option<&AppState> {
        self.state.as_deref()
    }

    /// 测试辅助：可执行程序“输出到模组”联想菜单当前是否展开。
    #[doc(hidden)]
    pub fn exe_output_suggest_open_for_test(&self) -> bool {
        self.exe_output_suggest_open.get()
    }

    /// 测试辅助：读取当前“输出到模组”输入框文本。
    #[doc(hidden)]
    pub fn exe_output_value_for_test(&self, cx: &App) -> String {
        self.inputs.exe_output.read(cx).value().to_string()
    }

    pub fn service(&self) -> Option<&AppService> {
        self.service.as_ref()
    }

    pub fn status_text(&self) -> &str {
        &self.status_text
    }

    pub fn status_is_error(&self) -> bool {
        self.status_is_error
    }

    pub fn selected_mod(&self) -> Option<&str> {
        self.selected_mod.as_deref()
    }

    /// 当前 Ctrl/Shift 多选中的模组名称（供界面与无头测试读取）。
    pub fn selected_mods(&self) -> &[String] {
        &self.selected_mods
    }

    pub fn selected_plugin(&self) -> Option<&str> {
        self.selected_plugin.as_deref()
    }

    pub fn active_tab(&self) -> MainTab {
        self.active_tab
    }

    pub fn left_ratio(&self) -> f32 {
        self.left_ratio
    }

    pub fn mod_filter(&self) -> &str {
        &self.mod_filter
    }

    pub fn plugin_filter(&self) -> &str {
        &self.plugin_filter
    }

    pub fn plugin_group(&self) -> PluginGroup {
        self.plugin_group
    }

    pub fn visible_mod_names(&self) -> Vec<String> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        self.mod_view
            .iter()
            .filter_map(|v| state.mods.get(v.row_idx).map(|r| r.name.clone()))
            .collect()
    }

    pub fn visual_for_mod(&self, name: &str) -> Option<RowVisual> {
        let state = self.state.as_ref()?;
        let row = state.mods.iter().find(|r| r.name == name)?;
        Some(row_visual(self.selected_mod.as_deref(), state, row))
    }

    /// Running 阶段暂停列表渲染（只保留最小锁定页，释放非必要 UI 视图缓存）。
    pub fn is_ui_paused(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.phase.is_running())
    }

    pub fn launch_diag_text(&self) -> &str {
        &self.launch_diag_text
    }

    pub fn active_dialog(&self) -> Option<&ActiveDialog> {
        self.dialog.as_ref()
    }

    /// 自定义模态窗口当前相对屏幕居中的偏移（供无头测试验证标题栏拖拽）。
    pub fn dialog_offset(&self) -> (f32, f32) {
        self.dialog_offset
    }

    pub fn open_dropdown_kind(&self) -> Option<DropdownKind> {
        self.open_dropdown
    }

    pub fn hover_summary(&self) -> SummaryHover {
        self.hover_summary
    }

    pub fn mod_summary(&self) -> ModSummary {
        self.mod_summary
    }

    pub fn plugin_summary(&self) -> PluginSummary {
        self.plugin_summary
    }

    /// 会话内折叠/展开全部分组符（不写盘，符合 S4 约定）。
    pub(crate) fn set_all_separators_collapsed(
        &mut self,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(svc) = self.service.as_mut() else { return };
        svc.set_all_separators_collapsed_session(collapsed);
        self.state = Some(svc.state_arc());
        self.rebuild_mod_view();
        self.status_text = if collapsed {
            "已折叠全部分组符（仅本次会话，不写盘）".into()
        } else {
            "已展开全部分组符（仅本次会话，不写盘）".into()
        };
        self.status_is_error = false;
        cx.notify();
    }

    pub fn mod_scroll_offset_y(&self) -> f32 {
        px_f32(self.mod_scroll.offset().y)
    }

    pub fn plugin_scroll_offset_y(&self) -> f32 {
        px_f32(self.plugin_scroll.offset().y)
    }

    /// 集成测试辅助：返回模组/插件筛选视图长度与行尺寸缓存地址，用于验证状态刷新不重建列表。
    #[doc(hidden)]
    pub fn list_cache_tokens_for_test(&self) -> (usize, usize, usize, usize) {
        (
            self.mod_view.len(),
            self.plugin_view.len(),
            Rc::as_ptr(&self.mod_row_sizes) as usize,
            Rc::as_ptr(&self.plugin_row_sizes) as usize,
        )
    }

    #[doc(hidden)]
    pub fn mod_col_widths_for_test(&self) -> [f32; 4] {
        fit_mod_cols(self.mod_cols, self.last_left_width)
    }

    #[doc(hidden)]
    pub fn plugin_col_widths_for_test(&self) -> [f32; 4] {
        fit_plugin_cols(self.plugin_cols, self.last_right_width)
    }

    /// 集成测试辅助：模拟在插件行按下左键，验证筛选时禁用拖拽的行为。
    pub fn begin_plugin_drag_for_test(&mut self, name: &str, y: f32, cx: &mut Context<Self>) {
        self.begin_plugin_drag(name, y, cx);
    }

    /// 实测启动加载耗时（毫秒）。
    pub fn startup_ms(&self) -> f64 {
        self.startup_ms
    }

    /// 最近一次手动刷新耗时（毫秒）。
    pub fn last_refresh_ms(&self) -> Option<f64> {
        self.last_refresh_ms
    }

    /// 仅测试用：模拟进入/退出 Running 阶段（不启动任何真实进程）。
    #[doc(hidden)]
    pub fn simulate_running_for_test(
        &mut self,
        pid: u32,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.state.as_mut() {
            let state = Arc::make_mut(state);
            state.phase = Phase::Running;
            state.running_pid = Some(pid);
            state.running_title = Some(title.to_owned());
        }
        cx.notify();
    }

    /// 仅测试用：从模拟的 Running 阶段恢复编辑态并重建增量视图缓存。
    #[doc(hidden)]
    pub fn simulate_editing_for_test(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.state.as_mut() {
            let state = Arc::make_mut(state);
            state.phase = Phase::Editing;
            state.running_pid = None;
            state.running_title = None;
        }
        self.rebuild_views();
        cx.notify();
    }
}

