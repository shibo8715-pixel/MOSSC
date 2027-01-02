//! 应用命令与命令级策略。

use super::data::*;

/// 应用命令（全部通过 [`crate::AppService::handle_command`] 分发）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCommand {
    SwitchProfile(String),
    Refresh,
    /// 快捷撤回最近一条操作（最多保留 20 步操作记录）。
    UndoHistory,
    /// 快捷前进最近一条已撤回的操作。
    RedoHistory,
    /// 撤回指定 ID 的历史条目（可任选历史列表中的一步）。
    UndoHistoryEntry(u64),
    /// 前进指定 ID 的历史条目。
    RedoHistoryEntry(u64),
    /// 读取配置档案管理器数据（只读）。
    LoadProfileManager,
    /// 新建空配置档案（含默认 settings.ini 与空列表文件）。
    CreateProfile { name: String },
    /// 复制指定配置档案目录到新名称。
    CopyProfile { source: String, name: String },
    /// 重命名配置档案（当前档案会同步改写 settings.toml 并重载）。
    RenameProfile { old: String, new: String },
    /// 移除配置档案目录（拒绝移除当前使用中的档案）。
    RemoveProfile(String),
    /// 修改指定配置档案的三个开关。
    UpdateProfileSettings {
        profile: String,
        local_saves: bool,
        local_settings: bool,
        automatic_archive_invalidation: bool,
    },
    /// 只读读取当前实例 game-config 下的游戏 INI 原文供受控编辑（运行态也允许）。
    LoadGameIni { file: GameIniFile },
    /// 保存受控编辑后的实例游戏 INI（保留未识别的节/键、原编码与行尾）。
    SaveGameIni {
        file: GameIniFile,
        content: String,
    },
    /// 读取实例管理器快照（只读）。
    LoadInstanceManager,
    /// 新建实例：实例名称 + 独立数据目录 + 游戏根目录；不自动切换当前实例。
    CreateInstance {
        name: String,
        data_dir: String,
        game_path: String,
    },
    /// 打开内置文件夹选择器为新建实例挑选数据目录或游戏根目录。
    BrowseInstanceFolder {
        kind: InstanceFolderKind,
        path: Option<String>,
    },
    /// 重命名数据根 instance 下的实例文件夹。
    RenameInstance { ini_path: String, new_name: String },
    /// 删除非当前实例文件夹。
    DeleteInstance(String),
    /// 切换当前实例（写入 settings.toml 并重载）。
    SwitchInstance(String),
    /// 修改指定实例的游戏目录。
    UpdateInstanceGamePath { ini_path: String, game_path: String },
    /// 导出诊断包（日志、模组列表、插件顺序、实例信息与系统环境）到 `<数据根>/diagnostics/`。
    ExportDiagnostics,
    /// 导出可分享的轻量模组清单（启用模组与插件顺序，纯文本，不含本机路径与凭据）。
    ExportModList,
    /// 打开内置文件夹选择器为 MO2 迁移导入挑选 MO2 根目录。
    BrowseMo2ImportDirectory(Option<String>),
    /// 把已有 MO2 数据根目录的数据（含 C 盘游戏实例配置）导入为 MOSSC 实例；
    /// thorough 为 true 时复制成功后删除原 MO2 目录。
    ImportMo2Instance { source: String, thorough: bool },
    /// 用系统默认关联打开实例 MOSSC.ini。
    OpenInstanceIni(String),
    /// 读取模组只读信息面板数据（不写盘，Running 阶段也允许）。
    LoadModInfo(i64),
    ToggleMod(i64),
    MoveMod { from: i64, to: i64 },
    /// 批量拖拽多个选中模组：把 ids 整体移动到目标行 to 之前（保持相对顺序）。
    MoveMods { ids: Vec<i64>, to: i64 },
    ToggleSeparator(i64),
    /// 在模组目录创建空模组文件夹并追加启用条目到 modlist.txt。
    CreateMod { name: String },
    CreateSeparator(String),
    RenameSeparator { id: i64, name: String },
    RemoveSeparator(i64),
    /// 批量启用/禁用模组（跳过分组符与非托管项）。
    SetAllModsEnabled(bool),
    /// 批量启用/禁用指定的模组行（多选后操作）。
    SetModsEnabled { ids: Vec<i64>, enabled: bool },
    /// 批量启用/禁用指定插件（强制/缺失插件自动跳过，单次写盘）。
    SetPluginsEnabled { names: Vec<String>, enabled: bool },
    /// 批量拖拽多个选中插件：把 names 整体移动到目标行 to 之前（保持相对顺序）。
    MovePlugins { names: Vec<String>, to: usize },
    /// 把多个模组移入指定分组符所在分组。
    MoveModsToGroup { ids: Vec<i64>, separator_id: i64 },
    /// 批量卸载指定模组（目录直接移入系统回收站，再写 modlist）。
    UninstallMods(Vec<i64>),
    /// 批量检查指定模组的更新。
    CheckModsUpdates(Vec<i64>),
    /// 启用/禁用某个分组符组内的全部普通模组。
    SetSeparatorModsEnabled { id: i64, enabled: bool },
    /// 内置资源管理器视角弹窗（自定义安装 Mod）：列出指定目录（None = 默认起始目录）。
    BrowseInstallFolder(Option<String>),
    /// 内置资源管理器视角弹窗（主题/语言文件或插件文件夹）：path 为要浏览的目录。
    BrowseExtension { kind: ExtensionKind, path: Option<String> },
    /// 从资源管理器弹窗确认选择插件文件夹后安装（目录内含 `plugin.toml`）。
    InstallPluginFolder(String),
    /// 从资源管理器弹窗确认选择主题/语言文件后安装。
    InstallExtensionFile { kind: ExtensionKind, path: String },
    /// 自定义安装：从所选文件夹后台解析预览（不写模组目录）。
    PreviewInstallFolder(String),
    /// 自定义安装：解析资源管理器中选择的任意路径 .zip 封装包。
    PreviewInstallArchive(String),
    /// 重命名普通模组（文件夹 + modlist 条目）。
    RenameMod { id: i64, name: String },
    /// 重新安装模组：按 meta.ini 的 installationFile 在 downloads/ 中找封装包并进入预览。
    ReinstallMod(i64),
    /// 创建模组备份（复制到数据根 mod_backups/ 下）。
    BackupMod(i64),
    /// 在浏览器打开该模组的 N 网页面（meta.ini 的 url 或 modid）。
    OpenModNexusPage(i64),
    /// 在资源管理器打开目标文件夹（来源文件）。
    OpenExplorer(ExplorerTarget),
    /// 读取数据页文件的实时预览快照（只读，运行态也允许）。
    LoadDataPreview { path: String, source: String },
    /// 移动 Overwrite 中的选定顶层条目到指定普通模组（同名合并覆盖）。
    MoveOverwriteData { entries: Vec<String>, target_mod: String },
    /// 下载项“重新安装”：确认已有对应模组后进入安装预览。
    PreviewReinstall(String),
    /// 打开下载项记录的来源网页。
    OpenDownloadSource(String),
    /// 读取下载项只读信息面板数据。
    LoadDownloadInfo(String),
    /// 处理 N 网“模组管理器下载”生成的 nxm:// 链接（解析 API 并开始下载）。
    HandleNxmLink(String),
    /// 取消正在进行的下载任务（保留临时文件清理）。
    CancelDownload(u64),
    /// 重试/继续已失败或已取消的下载任务（从断点续传，保留同一任务行）。
    RetryDownload(u64),
    /// 保存下载器选项（限速、失败重试次数、并发队列上限）。
    SetDownloadOptions {
        speed_limit_kbps: u32,
        retry_count: u32,
        max_concurrent: u32,
    },
    /// 移除已失败/已取消的下载任务展示行。
    DismissDownloadTask(u64),
    /// 手动重新注册 nxm:// 协议关联到当前 MOSSC 程序。
    RegisterNxmProtocol,
    /// 显式备份/还原模组排序（自有数据根，UTC 时间戳，保留最近 10 份）。
    BackupModOrder,
    RestoreModOrder,
    BackupPluginOrder,
    RestorePluginOrder,
    /// 读取当前档案的模组/插件排序备份列表并打开选择弹窗。
    LoadOrderBackups(OrderBackupKind),
    /// 还原指定文件名的模组排序备份（需在列表中选择后确认）。
    RestoreModOrderBackup(String),
    /// 还原指定文件名的插件排序备份。
    RestorePluginOrderBackup(String),
    /// 在警告通知中忽略或恢复某条警告（key 来自 health_warning_key / other_warning_key）。
    SetWarningIgnored { key: String, ignored: bool },
    /// 检查单个模组的 N 网最新版本。
    CheckModUpdates(i64),
    /// 后台分批检查全部可识别 N 网 ID 的普通模组。
    CheckAllModUpdates,
    CleanOverwrite,
    /// 读取 Overwrite 输出层顶层条目（供“移动数据…”对话框展示；只读，不直接写盘）。
    LoadOverwriteEntries,
    LoadMeta(i64),
    /// 读取软件设置只读快照（不写盘，Running 阶段也允许）。
    LoadSettings,
    /// 保存可编辑的路径设置（运行态拒绝）。
    SaveSettings {
        mods_dir: String,
        overwrite_dir: String,
        instance_ini: String,
        theme: String,
        language: String,
        nexus_username: String,
        nexus_api_key: String,
        show_download_details: bool,
        compact_download_list: bool,
        collapse_separators_on_start: bool,
        show_unmanaged_mods: bool,
        show_dirty_plugin_flags: bool,
    },
    /// 切换界面主题（`blue` / `purple` / `red` / `green` / `dark` / 已安装主题 id）并写入 settings.toml。
    SetTheme(String),
    /// 切换界面语言（`zh-CN` / `en-US` / 已安装语言 id）并写入 settings.toml。
    SetLanguage(String),
    /// 启动已安装的工具插件（独立进程，非 USVFS 游戏进程）。
    RunToolPlugin(String),
    /// 在系统默认浏览器打开 N 网《上古卷轴 5：特别版》模组主页。
    OpenNexusPage,
    /// 在系统默认浏览器打开 N 网账户设置页（API Key 管理）。
    OpenNexusAccountPage,
    /// 后台解压并解析封装包（预览，不改模组目录）。
    PreviewInstall(String),
    /// 确认安装当前预览（mode = 新增 / 替换 / 覆盖；name 为新增模式下用户输入的模组名）。
    ConfirmInstall { mode: InstallMode, name: Option<String> },
    /// 后台检测 N 网 API 连接是否成功（侧栏状态提示）。
    CheckNexusConnection,
    /// 把某个模组的 ESP 移到“可选 ESP”或移回“可用 ESP”。
    SetPluginOptional { mod_id: i64, plugin: String, optional: bool },
    /// 读取存档头信息与缩略图（只读；不修改存档）。
    LoadSaveInfo(String),
    /// 解压指定 BSA 到 Overwrite 根目录。
    ExtractBsa(String),
    /// 打开内置文件夹选择器选择要压缩为 BSA 的文件夹。
    BrowseBsaPackFolder(Option<String>),
    /// 把指定文件夹压缩为 BSA 写入 Overwrite。
    PackBsa(String),
    /// 在 FOMOD 预览中切换某个选项。
    ToggleInstallOption { step: usize, group: usize, plugin: usize },
    /// 取消安装预览并清理临时区。
    CancelInstall,
    SaveMeta { id: i64, version: String, notes: String },
    /// 读取多选模组的批量元数据编辑初始值（若所选模组某字段不一致则为空串）。
    LoadBatchMeta { ids: Vec<i64> },
    /// 批量统一设置所选模组的版本与备注（留空即清空）；整批写盘失败时回滚。
    SaveMetaBatch { ids: Vec<i64>, version: String, notes: String },
    TogglePlugin(String),
    MovePlugin { from: usize, to: usize },
    SelectExecutable(usize),
    Run,
    LaunchConfirmed,
    LoadExecutableEditor(usize),
    /// 打开内置文件选择器为“添加程序”选择 .exe（None = 默认起始目录）。
    BrowseExecutableBinary(Option<String>),
    /// 打开新增可执行程序的编辑框（binary 为预填路径；None 为空白新增）。
    NewExecutable { binary: Option<String> },
    /// 从数据页的程序文件（.exe）打开新增可执行程序编辑框（自动解析生效来源的真实路径）。
    NewExecutableFromData { path: String, source: String },
    /// 保存新增的可执行程序（写入实例配置 + 可选输出模组）。
    AddExecutable {
        title: String,
        binary: String,
        arguments: String,
        working_directory: String,
        output_mod: Option<String>,
    },
    /// 从当前实例的可执行程序列表中移除指定程序（不删除磁盘文件）。
    RemoveExecutable(usize),
    SaveExecutable {
        index: usize,
        title: String,
        binary: String,
        arguments: String,
        working_directory: String,
        output_mod: Option<String>,
    },
    RequestLaunchDiagnostics,
    /// 永久删除 downloads 目录下的指定顶层下载项（文件或文件夹）。
    DeleteDownload(String),
    BackupSaves,
    RestoreSaveBackup(String),
    /// 删除指定相对路径的存档（连同同名 .skse 伴生文件）。
    DeleteSave(String),
        UninstallMod(i64),
    LaunchFinished(u32),
    /// 进入安全模式：挂起所有受管外部进程并锁定写操作（重大故障自动触发，也可手动诊断）。
    EnterSafeMode { reason: String },
    /// 退出安全模式：恢复被挂起的受管进程并解除写锁定。
    ExitSafeMode,
    /// 扫描本机可用外部 Agent（已安装桌面应用与 CLI Agent；通用接入项由界面固定提供）。
    LoadAgentChoices,
    /// 为所选 Agent 自动配置本地通道并写入接入提示词；CLI Agent 会自动启动。
    ConnectAgent { id: String },
}

/// 安全模式下允许执行的只读/恢复命令。
pub fn safe_mode_allows(cmd: &AppCommand) -> bool {
    matches!(
        cmd,
        AppCommand::ExitSafeMode
            | AppCommand::RequestLaunchDiagnostics
            | AppCommand::LoadSettings
            | AppCommand::LoadDataPreview { .. }
            | AppCommand::LoadInstanceManager
            | AppCommand::LoadProfileManager
            | AppCommand::LoadGameIni { .. }
            | AppCommand::LoadAgentChoices
            | AppCommand::ExportDiagnostics
            | AppCommand::ExportModList
            | AppCommand::BrowseMo2ImportDirectory(_)
    )
}

/// 判断错误文案是否属于“重大故障”，应自动进入安全模式。
pub fn is_critical_failure_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    let keywords = [
        "usvfs 映射失败",
        "usvfs 重注入失败",
        "无法建立 usvfs",
        "启动 vfs 工作线程失败",
        "启动程序失败",
        "启动监视线程失败",
        "创建进程失败",
        "usvfs 崩溃",
        "内部错误",
        "未捕获异常",
        "panic",
        "访问冲突",
        "access violation",
        "栈溢出",
        "stack overflow",
    ];
    keywords.iter().any(|k| lower.contains(k))
}

/// 判断受管进程退出码是否属于重大崩溃（Windows 异常码/快速失败等）。
pub fn is_fatal_exit_code(code: u32) -> bool {
    matches!(
        code,
        0xC0000005 // 访问冲突
            | 0xC0000006 // 写入时页错误
            | 0xC0000008 // 无效句柄
            | 0xC0000017 // 内存不足
            | 0xC000001D // 非法指令
            | 0xC0000025 // 非连续栈展开
            | 0xC0000026 // 无效展开
            | 0xC000008C // 数组越界
            | 0xC0000094 // 整数除零
            | 0xC0000096 // 特权指令
            | 0xC00000FD // 栈溢出
            | 0xC0000135 // DLL 未找到
            | 0xC0000139 // 入口点未找到
            | 0xC0000142 // DLL 初始化失败
            | 0xC0000374 // 堆损坏
            | 0xC0000409 // 快速失败（stack buffer overrun 等）
            | 0xC0000602 // 失败快速失败
    )
}
