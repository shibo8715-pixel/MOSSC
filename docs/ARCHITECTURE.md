# MOSSC 架构与数据结构

本文档描述当前代码结构、核心数据流、缓存与性能设计，是后续维护的唯一架构说明。

## 1. 分层与依赖方向

```text
mossc-ui (GPUI Kit 1.1.0)
  │  AppCommand / AppEvent / AppState
  ▼
mossc-app（应用服务层，纯 Rust，不依赖 GPUI）
  ├─▶ mossc-core（纯数据/解析/写入）
  └─▶ mossc-vfs（Parallel USVFS 封装，唯一允许 unsafe）
mossc-cli → mossc-app / mossc-core / mossc-vfs（只读诊断）
mossc-installer → mossc-ui / mossc-app / mossc-core（安装向导与卸载器）
```

- **mossc-core**：不进行后台调度，不依赖 UI；提供所有文件格式解析与构建算法。
- **mossc-vfs**：通过 FFI 调用 `usvfs_x64.dll`，管理受管进程生命周期（启动、等待、挂起、恢复、日志）。
- **mossc-app**：唯一事实来源，持有 `AppService`；同步 `handle_command` 返回事件，后台任务通过 `poll_background_events` 回传。
- **mossc-ui**：只保存会话 UI 状态（`MosscWindow`），所有写操作经 `AppCommand` 交给服务层；渲染只读借用状态与视图缓存。

### 1.1 模块与目录结构（当前）

- **`mossc-vfs/src/patch/`**：围绕 Parallel USVFS 1.1.0 Portable 的单一运行期兼容层，**独立封装、集中整合**；子模块不对外公开，只由 `mod.rs` 暴露受控公共接口（`prepare_suspended_process`、`runtime_dll_for`、`runtime_default_dll_path`、`CompatStatus`）：
  - `mod.rs`：兼容层说明、受控重导出与唯一入口 `prepare_suspended_process(process, thread, dll_path)`（在 `usvfsCreateProcessHooked` 挂起窗口内判断 32 位目标、确认运行副本是否含静态修复并恢复主线程；`CompatStatus::{Applied, Unpatched, NotX64}`）；
  - `runtime_dll.rs`：运行时临时 DLL 副本替换 `hook_SetFileAttributesW`，并静态修复内嵌 udis86 `clear_insn`（同时清零四个操作数的 type/base，随 DLL 副本作用于顶层进程与 USVFS 自动注入的子进程）；同时把上游原件配套的 `usvfs_x86.dll`、`usvfs_proxy_x64.exe`、`usvfs_proxy_x86.exe` 原子复制/刷新到同一临时运行目录，确保 32 位目标与 32 位子进程注入可用（文件名保持上游原名，不改动原件）。原件识别与运行副本校验只读取文件大小和两处补丁区域，已存在有效运行副本时直接复用，不重复整份读取 1.6 MiB DLL。
  - `third_party/parallel-usvfs` 为当前 Parallel USVFS 1.1.0 Portable 预构建与源码归档，保持只读原件不修改；`third_party/faster-usvfs` 作为历史 Faster USVFS 原件保留且不修改；其他业务代码不得再各自散落补丁分支。
- **VFS 运行库**：当前唯一 VFS 启动链路为 Parallel USVFS 1.1.0 Portable，`mossc-vfs` 提供 USVFS 封装与运行期兼容补丁层；`third_party/faster-usvfs` 作为历史上游原件保留，不参与启动。
- **工程文本规范**：仓库内源码、TOML、脚本、Markdown 文档与示例配置统一使用 UTF-8（无 BOM）+ LF 换行；运行时读取外部扩展与旧数据时仍兼容 UTF-8 BOM/CRLF 及旧格式。
- **`mossc-vfs` 其余模块**：`fastfs.rs`（快速文件层：`FindFirstFileExW` 大块枚举、并行目录树遍历/统计、并行复制与彻底删除、同卷无替换 `MoveFileExW`，业务层经安全接口调用，unsafe 仍只在本 crate）；`recycle.rs`（回收站：本地固定盘 NTFS 且回收站归属/容量/非重解析点/非云占位均满足时直写 `$I` 版本 2 记录并改名到 `$R`，其余回退 `SHFileOperationW`）；`worker.rs`（`VfsWorker`/`VfsConfig`，启动时只调用 `patch::prepare_suspended_process`；映射更新含 `UpdateCoordinator` 代次取消、异步 `update_mappings_async`/`link_mappings_async`/`spawn_async`）、`process_control.rs`（受管进程挂起/恢复/系统语言提示）、`process_tree.rs`（Toolhelp 快照 `ProcessTreeTracker`）、`registry.rs`（Advapi32 直接写 HKCU，替代 `reg.exe` 防闪窗）、`logging.rs`、`probe.rs`、`ffi.rs`。
- **`mossc-app/src/service/`**：`AppService` 按领域拆分，`mod.rs` 负责生命周期、基础命令与对外接口，`dispatch.rs` 只保留安全模式/运行态/启动准备门禁、历史接入与顶层链式转发，具体 `AppCommand` 按业务域拆到 `dispatch/{agent,downloads,install,launch,mods,plugins,profiles,saves,settings}.rs` 的 `Handler` 路由；`background.rs` 集中后台扫描/虚拟 Data 重建调度、下载任务轮询、安装收尾与后台事件汇总，`mod.rs` 专注服务生命周期、装载与基础刷新/重载；所有服务模块统一通过 `refresh_full()`/`refresh_state(ChangeSet)` 刷新状态，不直接调用底层 `rebuild_state`；`data.rs` 负责数据页来源路径解析（含路径穿越防护）、文件实时预览（图片/文本/二进制十六进制摘要；文本支持 UTF-8/UTF-16 BOM 自动解码）与“添加为可执行程序”路径解析；`history.rs` 实现最多 20 条显式操作条目记录（稳定 ID、FileEdit/RenamePath/CreatedDir 操作、任意条目单独撤回/前进、后续步骤路径冲突校验、文件内容外部改动校验、`cache/undo-hold` 暂存，批量操作单步可撤回，写盘失败整批回滚）；`file_tx.rs` 提供统一文件写事务（期望内容校验、整批预校验、原子写与失败回滚），供历史与批量元数据编辑复用；`state.rs` 负责索引更新与状态快照拼装，纯投影/扫描构建函数（虚拟 Data 树、归档列表、`build_prepared_scan`、FNV 哈希、`project_meta_row` 模组行字段投影）拆到 `state_build.rs`；`rebuild_state_after_meta_dirs` 为仅 `meta.ini` 编辑提供增量刷新（只更新受影响模组行、健康报告、可见警告与诊断文本，不重建冲突/虚拟 Data/下载/存档缓存）；命令与历史通过 `model/change.rs` 的 `ChangeSet`/`RefreshScope` 声明刷新范围，统一经 `refresh_state` 路由到增量或全量刷新；命令历史标签与捕获范围集中声明在 `model/command_meta.rs`；`helpers/` 拆为 `values/platform/gates/plugins/mod_content/files/order_backups/instance/agent`，`mods/` 拆为 `mod/core/backups/meta/manage/batch`；`state.rs`、`plugins.rs`、`profiles.rs`、`settings.rs`、`saves.rs`、`downloads.rs`、`updates.rs`（GraphQL v2 批量更新检查与 REST 回退）、`archive.rs`、`install_ops.rs`、`launch.rs`、`vfs.rs`、`diagnostics.rs`、`agent_bridge.rs`、`agent_fs.rs`、`tests.rs`。`AppService` 区分数据根 `root` 与设置根 `settings_root`。
- **诊断、MO2 迁移与依赖检查模块（`mossc-app` 顶层）**：`checks.rs` 纯函数依赖与前置检查（`collect_disabled_mod_plugins`、`build_health_report`、`build_health_report_full`、`collect_mod_game_version_issues`、`compare_versions`（委托 `mossc-core::version` 统一语义比较）、`category_label`，输出 `HealthReport`；`CheckCategory::GameVersion` 同时检查启用模组 `meta.ini` 的 `gameVersion`/`minGameVersion`/`maxGameVersion` 约束与启用插件 TES4 头 Form Version/HEDR 旧格式）；`game_version.rs` 纯 Rust 只读解析 PE 资源 `VS_FIXEDFILEINFO` 读取 `SkyrimSE.exe` 当前版本（不使用 unsafe）；`diag_package.rs` 诊断包内容收集与固定条目写入（`DIAG_DIR = "diagnostics"`、日志上限 4 MiB/24 MiB、`environment_text`、`write_package`），配套 `zip_store.rs` 提供无依赖的最小 ZIP store 写入器，`time_util.rs` 提供 UTC 时间换算；三者均不读取 `settings.toml` 或凭据文件。`mo2_import.rs` 只读探测 MO2 便携版数据根目录（`resolve_root`/`inspect`）、生成唯一实例名（`unique_instance_name`）、`copy_mo2_data` 只读复制原 `mods/profiles/overwrite/downloads`（兼容 `download`）到目标数据根、把 `webcache` 复制到 `cache` 并创建 `tool` 与补齐缺失档案文件（跳过符号链接），并基于当前实例模板构建 `MOSSC.ini`（`build_instance_ini(..., data_root_display)`，`base_directory` 指向数据根，实例配置与 `game-config/` 写入 `instance/<实例名>/`，经 `mossc-core::instance::InstanceFile::add_executable` 追加 MO2 自定义可执行程序）；`copy_c_drive_game_data` 把 My Games 三份 `Skyrim*.ini` 复制到实例 `game-config/`、`Saves` 到当前档案 `saves/`、其余文档到 `documents/`、`%LOCALAPPDATA%/Skyrim Special Edition` 到 `localdata/`；`thorough` 的 `cleanup_thorough_sources` 在复制成功后删除原 MO2 目录与 C 盘游戏文档/本地数据目录（清理失败只记录警告）。
- **`mossc-app/src/mo2_compat.rs`**：Faster Archives / MO2 兼容占位正式模块，集中管理 `compat-shim` 参数判定与驻留循环（`run_shim_if_invoked`）、纯文本 `ModOrganizer.ini` 生成（`ini_content`）与异步占位控制器 `Mo2CompatShim`（`start_staging`/`ensure_async`/`has_pending`/`poll`/`stop`）；主程序入口与服务层只调用该模块，不再分散实现。
- **`mossc-app` 其他顶层模块**：`prefix_core.rs`（前缀管理器纯数据逻辑/计划计算/`modlist.txt` 与模组文件夹读写，供 `prefix-manager` 二进制复用；重排/改字母时对存在的 `*_separator` 占位目录与普通模组目录同步改名，结果回写 modlist 时与原目录名保持一致）；`statement.rs` 集中保存软件声明原文（本人声明、基本介绍、开源协议导语、第三方组件与感谢条目），主程序“声明”弹窗与安装程序协议页共用；`model/` 拆为 `mod/data/command/event`；`platform.rs` 统一隐藏控制台、隐藏子进程、默认程序打开与 Windows 版本文本；`settings.rs`（安装版/便携版设置根与数据根解析）、`game_version.rs`、`index.rs`、`install.rs`（数据根 `downloads/.mossc-*` 解压工作目录；普通封装包智能内容根识别：冗余顶层包装目录在内部存在游戏内容目录/插件/BSA/DLL 时自动剥离并继续剥离一层 `Data/`）、`sevenz.rs`（原生 7z 列表/单条提取/多线程解码与并发落盘）、`zip_extract.rs`（原生 ZIP 中央目录/单条提取/多线程并发解压与 CRC-32 校验）、`launch.rs`、`loot.rs`、`download.rs`（N 网 REST/GraphQL v2 客户端、并发 CDN 探测/分片下载/断点续传，并在落盘前对 ZIP/7Z/RAR 做归档完整性校验）、`download_sources.rs`（`<数据根>/cache/download_sources.ini` 持久化下载项的 N 网来源元数据，运行期同时保留内存表）、`nxm.rs`、`agent.rs`、`agent_discovery.rs`、`extensions.rs`、`exe_icon.rs`、`tasks.rs`，以及 `checks.rs`、`diag_package.rs`、`modlist_export.rs`、`mo2_import.rs`、`zip_store.rs`、`time_util.rs`。下载来源持久化在 `<数据根>/cache/download_sources.ini` 并在安装时写入模组 `meta.ini`，旧 `download_meta.ini` 缓存不再生成（启动时清理遗留文件）。
- **`mossc-ui/src/view/`**：`mod.rs` 窗口交互总入口、`mouse.rs` 鼠标事件、`events.rs` 服务事件到界面状态同步、`dialogs.rs` 对话框公共流程与确认动作，以及 `dialogs/{mods,install,system}.rs` 三个领域的对话框确认处理器（`DialogFlow::{Continue, Abort}` 控制早退）；`theme_lang.rs` 主题/语言指纹与刷新、`scrollbar.rs` 自绘滚动条状态。

- **`mossc-ui/src/render/`**：`mod.rs`（窗口根布局与状态栏）、`widgets.rs`（共享主题自适应动作按钮 `action_button` / `row_action_button` 与 `ActionStyle`）、`sidebar.rs`、`topbar.rs`、`mods/{mod,row,scrollbar}.rs`、`right/{mod,plugins,packages,data,saves,downloads,diagnostics}.rs`、`overlays/{mod,summary,dropdown,history,warnings}.rs` 与 `overlays/dropdown/*.rs`（10 个下拉内容模块，宿主只负责面板底壳、锚定与动画）、`dialogs/{mod,common,profiles,instances,mod_info,overlay,install_dialogs,order_backups}.rs`；`dialogs/settings/` 拆为 `mod.rs`（外壳、导航、辅助方法）与 `sections.rs`（九类表单）；`dialogs/modals/` 拆为 `{mod,app,forms,panels}.rs`；`dialogs/common.rs` 集中公共卡片/说明组件。
- **`mossc-ui/src/bin/prefix_manager/`**：内置前缀管理器的独立可执行程序入口，`main.rs`（窗口与主逻辑）、`widgets.rs`（通用小部件）、`tabs.rs`（四个功能页签）。
- **`mossc-vfs` 进程树跟踪**：见上。
- **`mossc-installer/`**：安装分发层。`src/main.rs` 为 `mossc-wizard` 窗口入口（含无窗口 `--verify-payload` 自检）；`src/i18n.rs` 为安装器双语层（复用 `mossc-vfs` 系统语言检测，中文系统显示中文、非中文一律英文，提供 `t()`/`trfmt!()` 与安装器英文协议全文）；`ui.rs` 为七页 GPUI 向导；`install.rs` 为纯逻辑的游戏搜索/路径校验/数据初始化/已有数据保护/负载解压/快捷方式与卸载登记；`payload.rs` 为尾部负载容器解析与安全路径校验；`src/bin/uninstall.rs` 为仅删除程序文件、快捷方式和 HKCU 卸载项的卸载器（自带两段精简中英确认文案与 `mossc-vfs` 系统语言判断，不再编译整份安装器 i18n）。打包由根目录 `build_installer.cmd` 驱动 `scripts/pack_installer.ps1` 生成单文件 `target\release\MOSSC-Setup.exe`。

### 1.2 UI 层级

```text
窗口根（render/mod.rs）
├─ 顶栏（topbar.rs）：实例/档案切换 · 品牌标题 · 设置/主题/语言/N网/声明 · 窗口控制
├─ 左侧栏（sidebar.rs）：主操作（启动框 + 可执行程序选择）· 工作区入口 · 信息面板
├─ 主区域
│  ├─ 模组列表面板（render/mods/）
│  └─ 右侧面板（render/right/）：插件 / 封装包 / 数据 / 存档 / 下载 / 警告诊断
└─ 状态栏
浮层（render/overlays/）：统一挂在窗口根之下，由锚定规格表定位
模态框（render/dialogs/）：统一挂在窗口根之下，覆盖舞台区域
```

层级约束：浮层与模态框不嵌入列表面板内部；浮层位置只由触发控件包围盒和窗口尺寸决定；列表行保持虚拟化渲染。

### 1.3 安装程序与目录布局

七页向导：开源协议与安全声明（与软件内“声明”共用 `mossc-app/src/statement.rs` 原文，必须同意）→ 软件特色（8 张等高功能卡片铺满页面）→ 游戏路径（后台自动搜索 + 校验 `SkyrimSE.exe`）→ 安装位置与数据存储位置（两个独立文件夹选择器，数据页提供“为什么要单独设置数据文件夹”说明块：集中整理、游戏目录保持干净、备份迁移清理方便、多实例自由切换）→ 配置 Agent（可选，仅记录偏好）→ N 网账号与 API Key（可选，五步指引：复制账户名称、右侧栏滑到底部“开发个人程序”同意条款后获取 API Key；可打开页面/粘贴/测试）→ 摘要、进度与祝福完成页（安装完成页署名“兴趣使然的普通人”）。

- **后台扫描与无控制台闪烁**：游戏发现与 Agent 发现放在后台线程，主窗口立即显示；`reg.exe`、PowerShell 与剪贴板子进程统一使用 `CREATE_NO_WINDOW`。`mossc-wizard --detect-game` 为无窗口诊断入口，只读取并输出搜索到的游戏路径。
- **安装器双语**：`src/i18n.rs` 使用 `mossc_vfs::system_language_hint()` 检测系统语言并缓存：中文系统（`zh-CN`）使用简体中文，其余语言一律使用英文；启动时同步设置 `mossc_ui::i18n` 与 GPUI Kit locale，窗口标题、向导全部页面/按钮/错误/进度文案及卸载确认框均为中英双语；英文协议页翻译 `statement.rs` 对应声明、第三方组件、感谢与安全声明，中文协议页继续直接引用共享声明常量。
- **游戏自动发现**：Steam 库（`libraryfolders.vdf`）、Bethesda 注册表（路径失效时回退到最近存在祖先目录并有限深度搜索）、Epic 清单、常见目录与顶层 `Game/Games/Skyrim` 类目录；只进入名称与游戏相关的子目录，不扫描模组文件；同时读取已有 MOSSC 实例配置的 `gamePath`，找到游戏后会探测同级 `MOSSC Mod` 数据根并默认沿用。
- **程序安装位置**：第 4 页可修改，默认 `%LOCALAPPDATA%\Programs\MOSSC`；用户选择上级文件夹时自动创建 `MOSSC` 子目录作为独立安装根目录（已是 `MOSSC` 或旧安装目录则沿用），拒绝磁盘根目录、与游戏目录或数据目录嵌套、目标 `MOSSC` 文件夹已有无关文件。安装根目录保留 `plugins`、`languages`、`themes` 三个外部配置目录；卸载器保留三个扩展目录及其中文件。
- **数据位置**：第 4 页可自由选择独立数据文件夹（默认 `<安装根>\data`），所选文件夹直接作为数据根，不再自动追加 `MOSSC Mod` 子目录；拒绝与游戏目录或软件安装目录重叠、互相包含及已有无关文件的非数据目录。修改安装位置时默认数据路径自动跟随新的 `<安装根>\data`，手动改选后保持用户选择。文件夹选择弹窗为资源管理器式布局，左侧提供主文件夹、桌面、文档、下载、图片、音乐、视频快捷入口。
- **USVFS 运行库**：安装负载在 `tools\usvfs\` 提供 `usvfs_x64.dll`、`usvfs_x86.dll`、`usvfs_proxy_x64.exe`、`usvfs_proxy_x86.exe`（均来自 `third_party/parallel-usvfs/prebuilt/v1.1.0-portable`，不改原件；文件名保持原样以满足兼容与白名单约束）；`mossc-vfs::worker::default_dll_path()` 同时支持安装布局与开发布局，运行期补丁副本及 x86/proxy 配套文件生成到系统临时运行目录。补丁副本同时修复 `hook_SetFileAttributesW` 与 `clear_insn`（按 Parallel USVFS 1.1.0 Portable `usvfs_x64.dll` 的大小、入口与尾部机器码精确识别，未知版本原样加载）；后者写在 DLL 文件层面，USVFS 将同一副本注入 `skse64_loader.exe` 拉起的 `SkyrimSE.exe` 等子进程时同样生效。
- **VFS 启动优化体系（Parallel 原生按需模型）**：
  - **启动零 VFS 开销**：软件启动、浏览、模组启停与设置编辑不创建 VfsWorker，不连接 USVFS DLL，也不在后台清空/构建 VFS 树；`VfsRuntime` 只保存懒创建的工作线程、当前会话已提交的基础映射 `applied_mappings`、最近基础映射快照 `base_snapshot`、最近映射准备耗时/错误与自定义输出增量恢复列表。`handle_command` 不再对每条命令检查或重建映射。
  - **会话复用与原生并行建树**：启动程序时由启动映射任务构建基础映射计划；若与当前 `applied_mappings` 相同则直接复用，不同则一次性调用 `usvfsClearVirtualMappings` + `usvfsVirtualLinkDirectoryStatic`/`usvfsVirtualLinkFile` 提交 Parallel 批量队列，随后由 `usvfsCreateProcessHooked` 内部 `flushPendingLinks` 完成多线程目录扫描与共享内存合并。映射不变时切换 SKSE/xEdit/Pandora 等程序只复用同一棵 VFS 树；修改模组/档案后下一次启动才按需重建一次。启动映射准备不调用 `usvfsCreateVFSDump` 强制提交，而由 `usvfsCreateProcessHooked` 一次性完成批量队列构建。
  - **基础映射与自定义输出分离**：基础映射只包含启用普通模组、Overwrite、本地存档/文档与 profile 文件，不含程序专属 CustomOverwrite。无自定义输出时直接使用基础映射；有自定义输出时在基础映射之上追加目录创建目标重定向与冲突文件精确覆盖（flags=4/0），退出后追加恢复基础映射；无法增量时才回退完整映射。
  - **无损失败恢复**：恢复基础映射或增量追加失败时清空 `applied_mappings` 并记录 `mapping_error`，下一次启动重新提交并重建；不会把半成品会话误判为就绪。
  - **启动诊断**：区分映射准备（Rust 侧计划+提交+增量）与进程创建阶段；Parallel 原生建树耗时体现在首次 `usvfsCreateProcessHooked` 的“进程创建”分段中，后续复用会话时该分段显著降低；另输出“最近一次启动映射：复用已有基础映射会话/本次重新提交基础映射”。MO2 兼容占位 `ensure_staged_exe` 已按主程序路径/大小/mtime 签名比对 `shim-source.txt`，签名未变且副本存在时跳过约 30MB 的主程序复制，仅后台首次 staging 需要实际复制。

- **单文件打包**：`mossc-wizard.exe` 尾部追加若干条目（`u32 name_len` + UTF-8 相对路径 + `u64 data_len` + 字节），最后 16 字节为 `MOSSCPK1` 魔数与 `u64 payload_len`；运行时读取自身尾部，解析只接受无 `..`/绝对路径/盘符的安全相对路径并拒绝重复条目。负载包含 `mossc-ui.exe`、`prefix-manager.exe`、`tools/mossc-cli.exe`、`tools/uninstall.exe`、`tools/LICENSE.txt` 与 `tools/usvfs/` 下 `usvfs_x64.dll`、`usvfs_x86.dll`、`usvfs_proxy_x64.exe`、`usvfs_proxy_x86.exe`（打包脚本已包含上述文件）。
- **安装目录（默认 `%LOCALAPPDATA%\Programs\MOSSC`，当前用户免管理员）**：仅保留 `mossc-ui.exe`、`prefix-manager.exe`、`tools/` 子目录（`mossc-cli.exe`、`uninstall.exe`、`LICENSE.txt`、`usvfs/` 四个运行库文件）以及 `plugins/`、`languages/`、`themes/` 三个外部配置文件夹，避免大量离散文件。
- **数据目录（第 4 页选择，默认 `<安装根>\data`）**：即管理器数据根（`manager_root`），集中保存 `mods/profiles/overwrite/downloads/cache/instance`，不创建也不扫描 `themes/languages/plugins`，也不创建 `logs`（日志统一放在软件安装根目录 `<软件安装根>/logs`，旧版数据根中的 `logs` 在启动或安装时迁移过去并清理空目录）；安装时写入 `%APPDATA%\MOSSC\data_root.txt` 指针，主程序启动优先按指针定位自定义数据根。安装版 `settings.toml` 同样保存在软件安装根目录（与数据根分离；旧数据根内设置会自动迁移，旧版外部数据根布局仍兼容读取）。外部扩展目录只位于软件安装根目录（`mossc-ui.exe` 所在目录），主程序按 `extensions::resolve_app_root()` 解析该根目录并只在此读取/安装扩展。
- **程序入口子系统**：`mossc-ui` 与 `prefix-manager` 使用 Windows GUI 子系统（`#![windows_subsystem = "windows"]`），通过快捷方式或直接运行时不会弹出空白控制台窗口。
- **已有数据保护**：检测到已有 `settings.toml` 或 `instance`/`profiles`/`mods` 结构时只沿用，不覆盖既有游戏路径、实例、档案、模组与设置；仅当用户在向导中显式填写 Agent 偏好或 N 网凭据时更新相应字段。
- **安装副作用隔离**：快捷方式与 HKCU 卸载项由 PowerShell 隐藏执行；`install_with_side_effects(..., false)` 供单元测试跳过一切系统副作用并使用临时目录夹具。

## 2. 核心数据结构

### 2.1 服务层（`mossc-app/src/model.rs`）

- `AppState`：界面消费的完整只读快照（`AppService` 以 `Arc<AppState>` 持有，`AppEvent::StateUpdated(Arc<AppState>)` 与界面会话共享同一份，服务层写入经 `state_mut()` 写时复制，高频下载进度由界面会话 `live_download_tasks` 覆盖），包含路径、阶段 `Phase`、安全模式、Agent 状态、N 网连接状态、统计、警告、预计算的未忽略警告数 `visible_warning_count`、依赖检查 `health: HealthReport`（`CheckCategory::{MissingPrerequisite, MissingMaster, MissingPlugin, LoadOrder, HeaderError, DirtyPlugin, GameVersion}` 分组问题列表，`rebuild_state` 中由插件行 + 复用 `top_level_scans` 的已停用模组顶层插件清单 + 复用 `meta_cache` 的已启用模组元数据生成，刷新过程不额外读盘）、`initial_scan_pending`（首次后台索引未完成时为 true，界面据此显示固定占位并在完成后一次性填入最终数据）、诊断、模组/插件行、虚拟 Data 树、下载任务、存档行、以 `Arc<Vec<_>>` 共享的主题/语言/插件扩展列表、设置数据。`AppService` 的运行时字段按领域分组为 `DownloadRuntime`（下载任务/队列/失败提示/来源）、`ScanRuntime`（索引与虚拟 Data 异步状态/扫描耗时）、`AgentRuntime`（通道/名称/连接状态/连接表/Agent 数据版本号 `revision`）与 `SafeModeRuntime`（开关/原因/挂起进程）。
- `AppCommand`：全部用户与 Agent 意图的统一入口（刷新、切换档案/实例、模组/插件操作、安装、下载、BSA 打包解包、安全模式、扩展安装/启动、诊断包 `ExportDiagnostics`、MO2 导入 `BrowseMo2ImportDirectory`/`ImportMo2Instance`、配置等）；`ExportDiagnostics` 与 `BrowseMo2ImportDirectory` 为只读命令，运行态/准备态/安全模式均放行；`LoadGameIni` 为只读命令（运行态/准备态/安全模式放行），`SaveGameIni` 仅写当前实例 `game-config/` 固定 INI 文件并保留未识别内容。
- `AppEvent`：命令结果与异步事件（`StateUpdated`、`Status`、`InstallProgress`、`DownloadProgress`、`VirtualDataReady`、`VirtualDataFailed`、`AgentLinkStatusChanged`、`DiagnosticsExported { path, entries, bytes }`、`LaunchStarted/Finished` 等）。
- `AppCaches`（`index.rs`）：会话级缓存，包括游戏插件映射、Overwrite 统计、模组顶层扫描 `top_level_scans`（禁用模组插件检查与插件视图在模组目录变更时定向失效）、模组目录完整扫描 `Arc<Vec<String>>`、冲突目录与报告键、冲突关系 `Arc` 映射、插件视图、虚拟 Data 缓存、存档备份文件数缓存 `save_backup_counts`、外部扩展包缓存 `extensions`（主题/语言/工具插件只解析一次并共享 `Arc`）、prefetch 结果与 `meta_cache`。下载目录封装包摘要与外部归档列表不再进入会话缓存，也不在状态重建或后台预热时读取（界面封装包页直接消费虚拟 Data 的 `archives`）。
- `VfsRuntime`（`service/vfs.rs`）：`AppService` 的 VFS 运行态（懒创建的工作线程、当前会话已生效的基础映射 `applied_mappings`、最近一次基础映射快照 `base_snapshot`、映射耗时/错误、增量恢复列表与在途通道），由 `service/vfs.rs` 的 `ensure_vfs_worker`/`start_launch_mapping_task`/`poll_launch_mapping_task`/`poll_vfs_restore`/`restore_incremental_mappings` 统一维护；启动映射准备全程非阻塞。`base_snapshot` 以基础映射计划指纹为键，只缓存 Rust 侧映射向量、不触发任何 VFS 操作，切换程序或重复启动时避免重新拼装全部映射（不含程序专属 CustomOverwrite，忽略其变化）；启动诊断记录本次是复用已有会话还是重新提交基础映射。自定义输出的增量映射在后台线程按输出模组文件树快照与高优先级层扫描缓存计算，结果缓存（最多 8 条，按基础映射指纹 + 程序键 + 输出模组来源键区分）持久化在 `<数据根>/cache/launch/incremental_mapping.bin`（魔数 + 版本 + 二进制条目，临时文件原子替换；文件缺失或损坏时忽略并回退重算），重启后仍需现场扫描输出模组生成快照并校验高优先级层缓存完整后才复用。目录扫描缓存 `AppCaches.dir_scans` 与冲突目录缓存只保存在内存，不落盘。
- `Mo2CompatShim`（`mo2_compat.rs`）：`ModOrganizer.exe` 兼容占位异步控制器（后台预置副本、异步准备配置与子进程、轮询结果），`shutdown`/`Drop` 时自动取消并结束占位进程。
- `Phase`：`Editing` / `Running`；运行态拒绝写操作并锁定界面。

### 2.2 核心层（`mossc-core`）

| 模块 | 职责 | 关键点 |
| --- | --- | --- |
| `text.rs` / `atomic.rs` | 文本保编码/行尾读写、原子写回 | 写前 `.autosave` 快照、内容相同跳过、临时文件 + 原子替换 |
| `modlist.rs` / `plugin_list.rs` / `plugins.rs` | 模组与插件列表解析/写回/排序 | 保留未知行与注释；分组符统一 `-名称_separator`；ESM/ESP/ESL 识别与轻量标记 |
| `instance.rs` / `profile.rs` / `ini.rs` | 实例与档案配置解析 | 新实例统一为 `instance/<名称>/MOSSC.ini` 与同目录 `game-config/`（三份 Skyrim INI）；加载时兼容旧版 `ModOrganizer.ini` 文件名并原地无损迁移；`[Settings]`（兼容 `[General]`）支持 `mods_directory` / `overwrite_directory` 实例级目录覆写键；`InstanceFile::{add_executable, set_executable, remove_executable}` 维护 `[customExecutables]` 并同步 `size`；`Faster Archives` 的 `cache/mo2-compat/ModOrganizer.ini` 为独立外部兼容文件 |
| `conflict.rs` | 冲突目录构建 | 按层扫描缓存、小写路径归并、冲突胜者/败者统计 |
| `plugin_header.rs` | 插件头解析 | TES4 记录解析 master 依赖、版本、标志 |
| `launch.rs` | 启动计划 | 目录/文件映射、工作目录、校验、游戏文档重定向 |
| `bsa.rs` / `archive.rs` | BSA v103/104/105、ZIP/ZIP64 读取 | LZ4 解压/压缩；ZIP 只读尾部与中央目录，支持 ZIP64 EOCD/扩展字段，避免整包解压或整包读入内存 |
| `fomod.rs` | FOMOD 配置解析 | XML 规则、步骤依赖、安装路径校验（防路径穿越） |
| `save.rs` | 存档解析与缩略图 | ESS 头信息、RGBA→BMP |
| `meta.rs` | `meta.ini` | 备注/版本/来源/安装文件/可选插件等读写 |
| `version.rs` | 版本语义比较 | 自然数字段（`1.10` > `1.9`）、尾部 `.0` 等价、`-beta`/`-rc` 预发布低于正式版、忽略 `v` 前缀与 `+` 元数据；模组版本列、更新检查与游戏版本约束共用 |
| `batch_names.rs` | 批量改名命名算法 | 统一基础名按扩展名分组、冲突自动编号 `名称 (N).ext`、跳过已占用编号、自身旧名视为可用，不覆盖已有文件 |

> 只读 LOOT 脏插件数据（`loot.rs`）属于应用层，位于 `mossc-app/src/loot.rs`，不在 `mossc-core` 中。

## 3. 启动与后台索引

0. 数据根分两层：`manager_root`（管理器数据根，如 `Mossc Mod`）下 `mods/`、`profiles/`、`overwrite/`、`downloads/`、`cache/` 与 `instance/` 同级；`instance/<实例名>/` 只保存实例配置 `MOSSC.ini` 与实例级 `game-config/`（`Skyrim.ini` / `SkyrimPrefs.ini` / `SkyrimCustom.ini` 与 `MOSSC.ini` 同目录）。当前实例的数据目录由实例 INI 的 `base_directory` 决定，保存该整合包的 `mods/`、`profiles/`、`overwrite/`、`downloads/` 等业务数据；旧版 `instances/<实例名>/` 在启动时并入数据根同级目录并清理。日志统一位于管理器根目录 `app_root/logs`（安装版即软件安装根；旧版/测试布局若 `app_root` 与数据根相同则保持在根下 `logs`），启动时自动迁移 `manager_root/logs` 与当前 `active data root/logs` 中的旧日志。创建实例时可为每个实例指定不同数据目录与游戏根目录，多个实例共用同一份管理器程序与（可选的）同一份游戏；`resolve_context` 负责解析并校验数据目录、档案优先级与游戏主程序位置。目录解析优先级为：实例 INI 的 `mods_directory` / `overwrite_directory` 覆写 > 共享根布局下 `settings.toml` 的旧版 `mods_dir` / `overwrite_dir` > 实例数据目录下的 `mods` / `overwrite` 默认目录；设置界面保存路径时写入目标实例覆写键（与默认目录一致则清除），独立数据根实例不保留全局目录字段。
1. `main.rs`：解析数据根 → 转发 `nxm://` 到已运行实例（单实例 IPC）→ 后台线程注册 `nxm` 协议关联 → 启动 NXM 监听 → 创建 GPUI 窗口。
2. `AppService::open_default_deferred()`：
   - 同步读取轻量配置：settings、modlist、plugins、下载/存档目录、实例列表、扩展列表；
   - 同步扫描游戏 Data 顶层插件（仅顶层目录读取，开销小，首屏插件/主文件解析需要）；
   - **跳过** Overwrite 递归统计与全量模组目录递归扫描；
   - 旧日志目录迁移改由后台线程执行，不阻塞首屏；
   - 返回首个可用界面状态，窗口立即显示。
3. 窗口启动后台初始索引线程（`spawn`，独立 OS 线程）：
   - 扫描所有已启用/相关模组目录与 Overwrite，构建冲突报告与虚拟 Data 树；
   - 计算 Overwrite 文件数与占用字节；
   - 后台初始索引不再预读 `downloads/` 顶层封装包摘要：扫描阶段 `PreparedScan` 不再携带下载包摘要，`scan_elapsed_ms` 只统计模组目录/Overwrite/冲突/虚拟 Data 索引本身；
   - 启动/扫描/状态重建不预热或同步解析下载目录封装包摘要；下载列表只列出 `downloads/` 顶层条目，ZIP 中央目录/7z 列表只在用户实际预览或安装封装包时读取一次；
   - 初始扫描期间 `AppState.initial_scan_pending=true`：模组/插件可见行仍立即显示，插件 flags 列用固定尺寸中性占位代替动态脏插件徽章，冲突/虚拟 Data 等动态统计不展示半成品；完成后通过 `ScanPrepared(Ok)` 一次性调用 `apply_prepared_scan` + `rebuild_state()`，`poll_background_events` 在同一批事件中只推送一次完整 `StateUpdated`（与完成状态文本合并），随后 `initial_scan_pending=false`；扫描失败分支也会 `rebuild_state()` 复位占位状态。
4. 切换模组后虚拟 Data 树走后台重建（`spawn_virtual_rebuild` → `VirtualDataReady` / `VirtualDataFailed`），不阻塞 UI；大量只读数据通过 `Arc` 共享，避免整份 clone。

## 4. 异步与轮询

- 后台任务统一通过 `mpsc` 通道回传事件，`AppService::poll_background_events()` 非阻塞收集。
- Agent 通道默认关闭（启动不监听端口、不写端点文件），仅用户手动连接外部 Agent 后开启，并通过 `poll_agent_bridge()` 非阻塞处理 JSON Lines v2 请求（`state/snapshot/diagnostics/command/batch/fs`，业务命令统一映射到 `AppCommand`）。
- 启动准备采用非阻塞状态机：`AppService::poll_launch_preparation()` 在界面轮询中推进映射准备、兼容占位等待与异步进程创建；准备期间状态 `launch_preparing=true`、锁定编辑/写盘命令，界面另启约 30ms 短周期轮询任务，完成后自动退出。
- UI 轮询采用**自适应间隔**：
  - 活跃状态（下载/后台索引/运行态/Agent 已连接/N 网检测）120ms；空闲（含 Agent 仅等待连接）600ms；
  - 空闲状态 600ms；
  - 仅 NXM 监听存在时也保持低频轮询，无任务且无监听时自动退出并清空任务句柄。
- 所有命令派发与轮询均带 `catch_unwind` 兜底：后台 panic 转为进入安全模式，不让整个窗口崩溃。
- 启动监视：`LaunchMonitor` 在独立线程等待顶层进程退出，并通过 `ProcessTreeTracker` 持续跟踪其子孙进程；只有进程树真实存活的后代全部退出后才结束运行态（例如 SKSE loader 拉起 `SkyrimSE.exe` 后自身先退出，运行态仍由游戏子进程维持）。进程树跟踪按 PID/父 PID 与进程映像名过滤 `WerFault.exe`/`WerFaultSecure.exe`/`dwwin.exe` 等系统崩溃报告进程，并为发现的后代打开同步句柄记录崩溃退出码；`preferred_exit_code` 在顶层启动器正常退出而游戏子进程以 Windows 异常码崩溃时上报游戏崩溃码，避免游戏闪退后仍保持运行锁定。程序退出后的自定义输出增量映射恢复在后台异步进行，由 `poll_vfs_restore` 回收，不阻塞界面。
- 窗口关闭路径不做阻塞等待：先取消启动准备短轮询与通用轮询任务；`AppService::shutdown()` 对 Agent 监听线程与 VFS 工作线程采用“发停止信号 + 限时等待后分离”，安装工作目录清理交由后台线程执行。

## 5. 渲染与交互性能

- 虚拟列表按行缓存尺寸；行渲染只借用 `state`/`mod_view`/`plugin_view` 数据，不复制大对象。
- 状态更新时仅在**主题指纹或语言指纹变化**时刷新全局 GPUI Theme / i18n，普通模组勾选不再触发全量主题重绘；`AppState` 以 `Arc` 共享，事件与界面不深拷贝整份快照，下载进度高频事件只更新界面会话覆盖字段。
- 列表稳定更新（`view/events.rs::on_state_updated`）：比较新旧状态的 `mods`/`plugins`/`show_unmanaged_mods`，仅相关数据变化时才重建对应派生视图；`rebuild_mod_view`/`rebuild_plugin_view` 先比较筛选结果，行集合未变时保留原 `mod_view`/`plugin_view` 与 `mod_row_sizes`/`plugin_row_sizes`（仅长度变化才重建尺寸 Rc），选中项与滚动句柄保持原样。后台扫描完成后仅补充冲突统计/脏插件字段时，虚拟列表不会重建导致闪烁或滚动跳动（Running 阶段释放缓存后由 `ui_caches_released` 在下次状态更新时强制重建）。插件行在 `initial_scan_pending` 时为 flags 列渲染固定尺寸占位（`plugin-dirty-placeholder-<插件名>`），扫描结束后原地替换为真实徽章。
- 入场动画 `app-entrance` 使用固定元素 id，依赖 GPUI 按元素路径保存的动画状态只播放一次；不能在动画结束后条件移除包裹层，否则会改变元素树路径并重置列表/输入控件状态。
- 列表滚动条、右侧封装包/数据区滚动条均为自绘动画，悬停/拖动时展开并切换主题色。模组/插件搜索框与数据/封装包筛选框外层注册 `on_mouse_down_out`，点击输入框之外区域时主动 `window.blur` 退出编辑态。`AppCommand::Refresh` 重新读盘后立即执行全量 `build_prepared_scan`，刷新 `scan_elapsed_ms`、冲突目录与虚拟 Data 缓存。
- FOMOD、资源管理器安装、设置、模组信息、实例管理、Agent 选择等弹窗均为舞台内自绘，不打开系统对话框（除选择安装文件/文件夹时的系统文件选择器）。
- 分隔符（分组符）磁盘约定与原 MO2/MOSSC 数据一致：`profiles/<档案>/modlist.txt` 中为 `-<名称>_separator` 行，同时 `mods/<名称>_separator/` 必须存在占位空目录并含标准 `meta.ini`（`[General] modid=0 version= newestVersion= category=0 installationFile=`、`[installedFiles] size=0`，CRLF 无 BOM）；新建分组符同时创建占位目录与 meta（失败回滚目录），重命名同步改目录与 meta，移除分组符在确认占位目录仅含 `meta.ini` 后随列表行移入回收站（失败恢复 modlist.txt）；前缀管理器重排/改字母时同步重命名已存在的分隔符目录；安装判重扫描、启动输出模组候选与 MO2 导入模组计数均排除 `*_separator` 占位目录；`mod_id_from_raw` 将 `modid=0` 及 URL `/mods/0` 视为无 N 网来源，避免占位 meta 污染更新检查、判重与清单导出。
- 模组更新检查由 `mossc-app/src/service/updates.rs` 负责：按 `meta.ini` 的 N 网 ID（`modid` 或 `url` 提取）优先通过 N 网 GraphQL API v2 批量查询最新版本（每批最多 50 个 `(modId, gameId)` OR 分支、一次 HTTP 请求、不占用 REST v1 配额；响应缺失 ID 或 GraphQL 不可用时回退 REST v1 并保留 429 退避重试）并写回 `newestVersion`，只提示可更新版本，不执行自动替换安装。版本比较统一使用 `mossc_core::version` 语义比较，本地版本高于 N 网记录时不会误报落后。冲突判定 `install::conflict_for` 先按目标目录同名（忽略大小写）匹配已安装模组，名称不同时再按来源 N 网 ID 唯一匹配（改名后仍可按 `meta.ini` 的 `modid`/`url` 识别，同一 N 网 ID 对应多个目录时仅在目标目录同名时匹配）；命名弹窗提交自定义名称时由 `service::install_ops::cmd_confirm_install` 用 `existing_mod_names()` 做同名检查，命中已有模组则更新 `pending_install.conflict_with` 并返回 `AppEvent::InstallNameConflict` 由界面弹出替换/覆盖/新增选择，不再静默新增 `-2`；命名弹窗在冲突场景预填不冲突名称；替换安装沿用原模组完整 `meta.ini` 文档（备注、版本、N 网来源与自定义字段），仅更新压缩包信息 `installationFile` 与本次新来源明确提供的版本/N 网字段（新来源缺版本时保留原版本），并保持原优先级位置；已安装模组的身份/版本/备注都以自身 `meta.ini` 为唯一事实来源，`cache/download_sources.ini` 只记录已下载未安装封装包的 N 网来源用于安装判重；安装来源元数据写入受信任字段门禁。资源管理器安装选择器支持文件夹/ZIP 混合选择并过滤隐藏项，插件/语言 ZIP 由 `extensions::install_plugin_folder` / `install_language_package` 解压后识别目标。
- 模组/插件排序还原通过 `LoadOrderBackups` 返回当前档案的全部排序备份列表（修改时间倒序），由界面 `OrderBackupPicker` 选择具体文件后派发 `RestoreModOrderBackup` / `RestorePluginOrderBackup`；多份备份沿用每类最近 10 份与去重命名。
- 安装选择器支持文件夹/ZIP 混合选择并过滤隐藏项，插件与语言 ZIP 由 `extensions.rs` 解压校验后安装；模组/插件排序还原通过备份列表弹窗选择具体备份（`OrderBackupPicker`）。
- 顶栏“主题”“语言”按钮直接展开下拉菜单，不经过设置弹窗首页；顶栏实例与配置档案下拉框只负责切换、采用同一行格式（标题、勾选/图标、名称与路径副标题、当前标记）。
- 所有自定义下拉/弹出菜单由触发控件的 `anchor_capture(id)` 在预绘制阶段记录包围盒；`render/overlays/mod.rs` 用 `dropdown_spec(kind)` 统一登记每类浮层的锚点、宽度、弹出方向与对齐方式，再由 `place_floating(spec, bounds, win_w, win_h)` 统一贴边定位并收进窗口，`overlays/dropdown.rs::render_dropdown` 只按规格渲染内容（操作历史列表浮层渲染拆在 `overlays/history.rs`，警告通知浮层渲染拆在 `overlays/warnings.rs`）；统计悬浮明细（`overlays/summary.rs`）同样走这套锚定定位。禁止新增硬编码坐标的弹层；尚未捕获到锚点包围盒时该帧不渲染浮层。右键菜单按鼠标位置锚定并自动收边。
- 模组底部分组下拉直接取自 `modlist.txt` 中各分组符（`ui_model::available_mod_separators`），选中后只显示该分组符及展示顺序下方、下一分组符前的普通模组，可与搜索叠加；已废弃名称前缀分组。
- 模组与插件列表工具栏不再保留刷新按钮；右侧“已激活”统计胶囊固定不压缩，确保数字完整显示。
- 左侧边栏：主操作/工作区/工具/工具插件的分组标题与按钮作为同一弹性导航列的同级子项（`justify_between` 均匀分配剩余空间）；“运行信息”卡片按内容自适应高度，不再预留固定高度空白。启动按钮沿用下方选择框的胶囊轮廓与主题色底，金色素材 `assets/btn-gold-rosette.png` 只绘制包边与两端向内延伸的对称卷草，中央图标与文字区域留空。顶栏右侧为与顶栏配置胶囊同风格的紧凑“操作记录”单按钮胶囊（`topbar-history` 内 `topbar-history-capsule`，只保留 `tb-history-list` 展开操作历史列表按钮；历史列表浮层 `dropdown-panel-history` 锚定 `topbar-history-capsule`，列最多 20 条记录并逐条撤回或前进显示阻塞原因）；宽度 114px（`topbar_history_width`），中央配置胶囊保持居中。
- 操作记录：`service/history.rs` 的 `OperationHistory` 最多保留 20 条（生效、已撤回与阻塞合计），以显式操作条目（`FileEdit` 文件前后内容、`RenamePath` 目录改名、`CreatedDir` 新建目录）记录，每条有单调递增且不复用的稳定 ID；`AppCommand::{UndoHistory, RedoHistory}` 为顶栏快捷撤回/前进，`AppCommand::{UndoHistoryEntry(id), RedoHistoryEntry(id)}` 供历史列表浮层任选一条操作；撤回/前进前检查后续仍生效条目是否触碰同一路径（含父子目录）并校验文件内容未被外部修改，冲突时拒绝并提示先处理后续步骤；撤回新增目录暂存 `<数据根>/cache/undo-hold/action-<id>/` 并按文件数/字节数校验外部改动；多文件修改整批生效、失败回滚；模组卸载移入系统回收站（本地 NTFS 快速路径直写 `$I/$R`，其余回退 `SHFileOperationW`）后留下不可撤回阻塞条目；卸载成功后通过 `cleanup_uninstalled_mod_plugins` 从 `plugins.txt`/`loadorder.txt` 移除仅由被卸载模组提供的顶层插件登记（游戏本体、`Skyrim.ccc` 或其它启用模组仍提供的插件保留），避免已删除模组的 ESP 残留。`AppState.history_entries`（`HistoryEntryView` 列表）是界面操作历史的唯一数据来源；存档每行行尾红色“删除”按钮经确认弹窗删除 `.ess` 及同名 `.skse` 伴生文件（安全路径校验、当前选中状态清理）。
- 侧栏“警告通知”为全部检查与警告的唯一汇总入口：铃铛 `tb-bell` 角标（`tb-bell-badge`）按 `AppState::visible_warning_count` 显示可见警告数；点击展开的 `DropdownKind::Warnings` 浮层（`dropdown-panel-warnings`，以 `anchor_capture` 锚定铃铛）标题为“警告通知（N）”，按类别分组展示未忽略的 `HealthReport` 问题（含“游戏版本不匹配”`GameVersion` 类：`warning-group-*`、`warning-issue-*-title`、`warning-issue-*-detail`），再列“其他警告”条目（`warning-row-*`），底部提供已忽略恢复区；无问题时显示空态。模组列表顶部不再单独放置依赖检查按钮。
- 实例管理器的“编辑 Skyrim.ini / 编辑 SkyrimPrefs.ini / 编辑 SkyrimCustom.ini”按钮派发 `LoadGameIni`，服务层限定 `instance/<实例名>/game-config/` 三个固定文件名无损读取原文（`AppEvent::GameIniEditor`），界面以 `ActiveDialog::GameIni` 多行编辑弹窗（`profile-ini-editor`）展示；确认后 `SaveGameIni` 校验空字符与 512 KiB 上限并按原 BOM/行尾原子写回，未识别节、键与注释原样保留；关闭/取消或保存完成（包括保存失败）均返回上一级 `ActiveDialog::InstanceManager`。旧 profile 级 `Skyrim*.ini` 在启动/实例加载时迁移到 `game-config/`，不同内容会备份到 `cache/legacy-profile-ini/` 后清理。
- 安装封装包支持 `.zip` / `.7z` / `.rar`：ZIP 与 7Z 均为原生实现，RAR 仍由系统 bsdtar（`tar.exe -tf` 列表逐项路径安全校验后 `-xvm -f` 解压到工作目录）处理。ZIP 中央目录解析支持 ZIP64 大型封装包且只读尾部不整包读入内存（`ZipEntryInfo` 包含 flags/crc32/本地头偏移与 ZIP64 偏移恢复），并支持 Info-ZIP Unicode Path 扩展字段（`0x7075`，校验原始名称 CRC-32 后采用 UTF-8 名称）以兼容未设置 UTF-8 标志的中文文件名；`mossc-app/src/zip_extract.rs` 按 CPU 并行度（2..8 线程）对 ZIP 条目多线程独立句柄解压与写盘（stored/deflate 纯 Rust `flate2`/`miniz_oxide`，逐条校验 CRC-32 与解压字节数，失败清理不完整文件），FOMOD 配置单条提取也走原生实现，ZIP 不再经系统 bsdtar。7Z 由 `mossc-app/src/sevenz.rs` 基于 `sevenz-turbo` 原生解析头部、多线程 LZMA/LZMA2 解码，解出的文件块经有界队列交给独立写入线程池并发落盘（7z 不再经系统 bsdtar 列表/解压，不支持的方法、加密或损坏归档直接报错，不保留 bsdtar 回退）；`install::ArchiveKind` 与 `is_supported_archive_name` 统一安装选择器、重装与下载页可安装判断。解压工作目录统一创建在数据根 `downloads/` 内（隐藏 `.mossc-install-*` / 扩展包 `.mossc-ext-*`），确认后移动内容到最终目录并立即清理，下载列表过滤该前缀并在启动时清理遗留项。下载器由设置中的 `download_speed_limit_kbps` / `download_retry_count` / `download_max_concurrent` 控制：持久化断点目录 `cache/download_tmp/resume-<modid>-<fileid>`（成功才清理，失败/取消保留供 `RetryDownload` 续传）、失败自动退避重试、`DownloadPhase::Queued` 并发队列与 `pump_download_queue`。下载来源信息随下载完成写入持久化存储 `<数据根>/cache/download_sources.ini`（`download_sources` 模块：文件名小写 + url/mod_id/mod_name/author/version 六字段 TAB 分隔并百分号编码，经 `AtomicStore` 原子写回；重启后恢复），安装时写入目标模组自身 `meta.ini`，不生成旧 `download_meta.ini`。手动检查更新（单模组/批量/全部）只由用户命令触发，仅查询 N 网模组版本并写 `meta.ini`，通过 `AppEvent::ModUpdateRunning` / `ModVersionUpdated` 轻量更新界面，不占用 `background_jobs`、不触发下载列表刷新，不下载或自动替换；启动与刷新不查询更新。界面 `on_state_updated` 仅当下载任务/数量真实变化时释放下载进度覆盖。
- BSA 归档：`mossc-core/src/bsa.rs` 支持 v103/104/105 读取（仅 Skyrim SE v105 支持 LZ4 压缩条目解压）；`pack_directory` 将目录打包为合法 v105 未压缩 BSA（跳过顶层 `meta.ini` 与 `.bsa`/`.ba2`，不跟随符号链接，先写临时文件再替换）。解压 BSA 时在 Overwrite 下自动创建与 BSA 同名的独立子文件夹（文件名去 `.bsa` 扩展名并清洗非法字符），把归档内相对路径解到该文件夹中，避免覆盖 Overwrite 根目录或其他 BSA 解压结果；压缩 BSA 输出到 Overwrite 根目录的 `<所选文件夹名>.bsa`。
- N 网网络链路（`mossc-app/src/download.rs` 统一封装全部 `curl.exe` 调用：API 验证/信息/下载链路、检查模组更新、限速检测、文件下载与探测）：优先使用 `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` 环境变量（curl 原生读取）；未设置时自动读取 Windows 系统代理 `ProxyEnable`/`ProxyServer` 并以 `--proxy` 传给 curl（支持 `host:port`、`http=`/`https=`/`socks=` 协议映射与 `socks5h` 转换，30 秒缓存；VPN 的 TUN/全局模式则天然走虚拟网卡）。下载前并发探测全部 CDN 链路（Range 0-0 + `--max-filesize 1024`，不误把 HEAD 不声明 Range 当作单连接），选择真正支持 Range 且响应最快的主链路，其余链路仅作重试备用；分片下载不再均摊到慢镜像，续传使用独立 `.rem` 片段成功后追加，不混用 `curl -C -` 与 `-r`；真正网络中断保留分片断点不整体回退单连接，只有服务端忽略 Range（curl 63 / 响应超长）才清理分片回退单连接；所有下载 curl 带连接超时（12s）、低速断开（<1KB/s 持续 20s）与代理参数。下载元数据从 N 网文件信息接口记录版本号（`DownloadTaskData.version`）并随来源持久化，供安装写入 `meta.ini`。
- 布局自适应（`layout.rs`）：`window_options` 按主显示器 bounds 用 `initial_window_size` 收缩初始窗口（最小 880×560）；`sidebar_width` / `topbar_instance_width` / `topbar_profile_width` / `topbar_history_width` / `main_outer_x` 随窗口宽度收窄，分割拖拽命中用同一套计算保持一致；弹窗按 `dialog_panel_width` / `dialog_max_height` 限制在窗口内并允许纵向滚动。
- 模组多选：`MosscWindow.selected_mods` 保存 Ctrl/Shift 多选集合（行点击读取 `ClickEvent::modifiers()`，Shift 从主选中项按当前视图范围选取普通模组）；顶部无批量工具栏，多选 >1 后右键所选行弹出批量菜单（批量启用所选、批量停用所选、批量编辑版本与备注…、批量检查更新、批量移除所选、分隔线、移入分组，无“取消多选”）；批量元数据编辑经 `LoadBatchMeta` / `SaveMetaBatch` 以一步历史整批原子写回，失败回滚。点击列表之外空白处自然清空多选。多选拖拽排序经 `AppCommand::MoveMods` 实现；拖拽释放到分组符行时派发 `AppCommand::MoveModsToGroup` 将所选/单个普通模组移入该分组，`cmd_move_mods_to_group` 移入后调用 `ModList::sort_group_mods_by_name` 按自然名称顺序（不区分大小写、数字按数值比较）整理该分组普通模组显示顺序，不改变其他分组、分组符位置、非托管条目与注释槽位；分组符行也支持拖拽：展开状态 `MoveMod` 只移动分组符单行（原组模组原地不动，按新位置重新划定归属），折叠状态经 `ModList::move_separator_group` 携带分组符及下方到下一个分组符前的整组条目移动，拖到 Overwrite 排到界面最后（Overwrite 之前）；新建分组符调用 `ModList::append_empty_separator_at_ui_end` 创建空分组并放到界面最底部，不会自动收纳已有模组；新安装模组仍由 `ModList::append_mod` 排到界面最后一位（Overwrite 之前）。批量卸载走 `PendingAction::UninstallMods` 确认框，并在后台线程执行（`TaskKind::Uninstall`，`BackgroundOutcome::UninstallProgress/Uninstalled`）：写 modlist → 逐模组移入系统回收站并上报 `TaskProgressData` 阶段/百分比 → 成功后 `finish_uninstalled` 仅在主线程提交 modlist、清理插件登记并失效被删模组缓存；启动准备阶段由 `PreparingLaunch::emit_progress` 通过 `LaunchMappingTask::progress_info` 上报 `TaskProgress`，界面统一用 `ActiveDialog::TaskProgress` 显示进度条并在 `TaskProgressDone`/`Error`/`LaunchStarted` 关闭。服务层对应 `SetModsEnabled` / `MoveModsToGroup` / `UninstallMods` / `CheckModsUpdates`，一次性写盘并统一处理插件联动与失败回滚。模组单选与批量右键菜单的“移入分组”统一由 `render/mods/row.rs::append_move_to_group_submenu` 生成子菜单（`PopupMenu::submenu`），子项列出全部普通分组符并派发 `MoveModsToGroup`。单选右键菜单不再提供“启用/禁用模组”（直接点击行首圆点）与“版本备注”；模组名称、备注、版本栏位支持双击行内编辑（`MosscWindow.inline_edit` 保存当前 `InputState` 会话，Enter/失焦提交，且点击编辑框之外任意位置（左键或右键，包括其他模组行/面板/空白处）在根鼠标事件中立即提交并关闭编辑；名称走 `RenameMod`，备注/版本合并另一字段后走 `SaveMeta`）。操作记录仅由顶栏“撤回 / 前进 / 历史列表”按钮触发，不占用 Ctrl+Z / Ctrl+Y 全局快捷键。
- 启动游戏映射：`build_launch_plan` 始终把 `profile\documents`、`profile\saves` 与 `profile\localdata` 分别映射到 `Documents\My Games\Skyrim Special Edition`、`Documents\My Games\Skyrim Special Edition\Saves` 与 `%LOCALAPPDATA%\Skyrim Special Edition`（不再允许通过 LocalSaves/LocalSettings 关闭回退写入 C 盘）；映射顺序先提交较宽的 `profile\documents` 父目录映射、再提交 `profile\saves` 子目录映射，使显式存档映射覆盖父目录递归扫描可能带出的同名 `Saves` 节点；启动前若 `profile/saves` 内容指纹（文件名/大小/修改时间）相对当前基础映射生效时发生变化，`VfsRuntime` 会放弃会话复用并重建基础映射树，避免已删除存档旧节点残留或新存档缺失；加载档案时把遗留 `profile/documents/Saves` 中缺失存档合并回 `profile/saves` 并把遗留目录改名移出映射源（档案根 `.legacy-document-saves*`）。`instance/<实例名>/game-config/` 三份 INI 映射到 `My Games`、`profile` 的 `plugins.txt`/`loadorder.txt` 映射到 `%LOCALAPPDATA%`；启动前预建全部映射源，禁止游戏在 C 盘创建数据；对应映射来源类型为 `GameIni` 与 `ProfileLocalAppData`。
- 程序配置增删：`ExecutableEditorData.index: Option<usize>`（`Some` 编辑、`None` 新增）；弹窗左侧列出全部程序并提供“添加程序”按钮（`PickerPurpose::ExecutableBinary` 选择 `.exe` 后派发 `NewExecutable`），右侧编辑区提供标题/程序路径/启动参数/工作目录/输出到模组与“卸载程序”按钮；确认新增派发 `AddExecutable`（写 `[customExecutables]`、可选 `custom_overwrites`，失败回滚），确认卸载经 `PendingAction::RemoveExecutable` 派发 `RemoveExecutable`（移除实例配置、清理 profile 输出映射、必要时回退 settings 选中程序，不删除磁盘文件）。
- 数据页右键菜单与实时预览：`render/right/data.rs::build_data_context_menu` 为数据树目录与文件/搜索结果提供统一右键菜单（目录：展开/折叠文件夹、禁用的来源说明；文件：实时预览、来源文件，`.exe` 额外“添加为可执行程序”）；`service/data.rs::cmd_load_data_preview` 解析生效来源层（`游戏本体` / `Overwrite` / 模组名）并校验路径穿越后生成 `AppEvent::DataPreview`（图片扩展名交给 GPUI `img` 渲染，文本按 64 KiB 截断（支持 UTF-8 / UTF-16 LE / UTF-16 BE BOM 自动解码），二进制前 256 字节十六进制摘要），界面以 `ActiveDialog::DataPreview` 只读弹窗展示；“来源文件”通过 `ExplorerTarget::DataSource` 调用 `explorer.exe /select` 定位并选中真实文件；`ui_model::is_program_file_name` 让 `.exe` 使用 `IconName::SquareTerminal` 与主题强调色区分。
- 设置面板卡片：诊断页首卡为“诊断包”（`settings-export-diagnostics` / `settings-open-diagnostics-dir`，成功后显示“上次导出：路径”），第二卡为“可分享模组清单”（`settings-export-modlist`，导出到 `<数据根>/diagnostics/MOSSC-modlist-*.txt`，成功后显示上次导出路径）；高级页含“从 MO2 迁移导入”（`settings-import-mo2`，经 `PickerPurpose::Mo2Import` 选择器确认后派发 `ImportMo2Instance`；说明为纯用户文案，彻底导入勾选后二次确认并删除原 MO2 数据与 C 盘游戏数据）。
- 存档页：外层固定为整页高度；当前存档列表与备份列表各自在卡片/容器内滚动，存档信息空态卡片使用紧凑最小高度，存档备份卡片以 `flex_1` 填满剩余高度并居中展示空态提示，避免底部大片空白。存档头解析（`mossc-core/src/save.rs::parse_ess_file`）使用 `BufReader` 流式读取头部与缩略图区域，不再把整份 `.ess` 读入内存。

## 6. 写盘与崩溃安全

- 所有核心文本文件写回均经 `AtomicStore`：写 `.autosave` 快照、临时文件、原子替换，失败回滚。下载落盘前对已知归档格式执行完整性校验（ZIP 中央目录/EOCD、7z 头部条目、RAR 文件头），校验失败不移动为最终下载且清理损坏断点。
- 安装模组统一在数据根 `downloads/` 内的隐藏短生命周期工作目录（`.mossc-install-*`）解压（预览/FOMOD/重复安装冲突选择），确认后把内容写入 `mods/`；预览阶段采用延迟解压，只读取压缩包条目摘要并仅取出 `ModuleConfig.xml` 生成 FOMOD 向导，确认安装后的后台线程才解压 staging 并回报“解压封装包 / 写入模组文件”进度：普通封装包全量解压，FOMOD 按最终选中条目的源路径生成成员模式列表（最多 128 条且总长受限，否则回退全量解压），只写出选中的目录/文件，避免解出大量未选项：7z 与 ZIP 均由原生匹配器过滤条目并仅把选中文件送入并发写入/解压线程池，仅 RAR 走 bsdtar 成员模式并带 `-m`（不逐文件还原修改时间）。`mossc-core/src/archive.rs` 统一提供 `normalize_archive_entry_name`、`archive_entry_dest_path`、`archive_entry_matches_patterns` 共享辅助，`sevenz.rs`/`zip_extract.rs` 均复用同一套条目路径校验与模式匹配规则（7z 额外拒绝符号链接）；7z 解码/写入线程与 ZIP 解压线程数按 CPU 并行度取 2..8；7z 文件块通道容量 4、任务队列容量为写入线程数×2；两者均校验实际写入字节数与声明大小一致（ZIP 另校验 CRC-32），任一错误即中止解压并清理不完整文件。`PreparedInstall` 用 `InstallSource` 枚举区分封装包（staging/延迟解压/条目数）与文件夹来源，内容根统一为 `root_dir`；封装包 staging 文件落盘直接移动（失败回退复制），文件夹来源始终复制。冲突识别只使用 `ExistingMod { name, nexus_id }`：`conflict_for` 先按目标目录同名（忽略大小写）匹配已有模组，名称不同时再按来源 N 网 ID 唯一匹配（改名后仍可识别；同一 N 网 ID 多个候选时仅当目标目录同名才匹配，不猜测）；来源无 N 网 ID 的手动封装包与文件夹安装按目标目录同名（不区分大小写）匹配已有模组，以进入替换/覆盖/新增选择。旧下载没有持久化来源时，`install_source_meta` 仅在下载文件名中的纯数字 token 能与某已安装模组 `meta.ini` 的 N 网 ID 精确匹配时恢复并写回 `cache/download_sources.ini`（排除 1990..=2100 的 4 位年份，多个不同 ID 放弃），仍不按名称/包名判身份。FOMOD 预览/选项切换共用安装时收集的 `fomod_existing_files`（游戏本体 Data 递归文件、游戏根目录顶层文件、已启用模组与 Overwrite 文件；小写并同时兼容 `Data/` 前缀），用于 `fileDependency` 与 `dependencyType/patterns`（首个满足条件的 pattern 决定选项类型，否则回退 defaultType）判定，从而自动识别游戏版本与已安装主模组提供的补丁依赖并默认勾选；`moduleDependencies` 在预览/安装前校验，不满足时阻止并给出中文原因；不可见步骤保留占位矩阵保持步骤/组/选项下标对齐；支持文件级 `alwaysInstall`（未选中也安装）与 `installIfUsable`（所在选项非 `NotUsable` 时安装），最终安装文件按源路径+目标路径去重。目标目录替换时在 `mods/` 内建立一次性事务目录并在成功后改名、失败回滚，完成后立即后台清理；替换写入 `meta.ini` 时直接以原模组完整 `meta.ini` 为底本，只更新 `installationFile` 与本次新来源明确提供的版本/N 网字段，完整保留备注、版本（新来源无版本时）、分类、可选插件与自定义字段。主题/语言/插件 ZIP 同样统一在 `downloads/.mossc-ext-*` 解压后移动/复制到软件根对应目录，插件目录不再额外经 `.install-*` 临时名中转；下载列表过滤 `.mossc-*` 隐藏目录，启动时只快照异常退出遗留项并交给后台线程清理，不阻塞首屏。
- 下载采用 `.part` 与断点目录 `cache/download_tmp/resume-*`，完成后原子改名；下载来源持久化在 `cache/download_sources.ini`（`download_sources` 模块，重启后仍可按 N 网 ID 识别重复安装并保留元数据），安装时随其他元数据写入目标模组 `meta.ini`，不生成旧 `download_meta.ini` 缓存。
- `AtomicStore` 的 `.autosave` 仅用于写盘中途崩溃恢复快照，写入成功后保留为上一版安全副本（不是额外业务中转层）。
- 安全模式：记录原因、挂起受管进程、拒绝写命令，允许只读诊断与恢复退出。

## 7. Agent 通道与扩展

- Agent 协议见 [`AGENT-BRIDGE.md`](AGENT-BRIDGE.md)。
- 主题/语言/工具插件格式与目录约定见 [`EXTENSIONS.md`](EXTENSIONS.md)。
- 外部主题/语言安装到 `<软件安装根目录>/themes`、`<软件安装根目录>/languages`；工具插件安装到 `<软件安装根目录>/plugins/<id>/` 并以独立进程运行，输出写入 `<软件安装根目录>/logs/plugin-<id>.log`（管理器根目录日志）。数据根不创建、不扫描任何扩展目录。
- 工具插件启动环境变量包含 `MOSSC_APP_ROOT`、`MOSSC_THEMES_DIR`、`MOSSC_THEME`、`MOSSC_DARK`、`MOSSC_LANGUAGE` 等（完整表见 `docs/EXTENSIONS.md`）。前缀管理器等原生插件启动时读取软件根 `themes/` 下的主题包并调用与主程序相同的 `apply_theme_selection`，其界面配色与标题栏随主程序当前主题（内置主题与外部主题包）变化。

## 8. 数据根解析与隐私

`mossc_app::default_data_root()` 按以下顺序解析，不在源码或文档中硬编码任何个人路径：

1. 安装版布局：由 `installed_app_root()` 识别软件安装根（`mossc-ui.exe` 或 `tools/mossc-cli.exe` 上溯），优先使用 `data_root.txt` 指向的数据根；否则若安装根已有 `settings.toml` 或 `data/` 则使用 `<安装根>/data/`，再回退旧版数据根探测，最后默认 `<安装根>/data/`；
2. 便携/开发布局：环境变量 `MOSSC_DATA_ROOT`；
3. `%APPDATA%\MOSSC\data_root.txt` / `%LOCALAPPDATA%\MOSSC\data_root.txt` 指针文件；
4. 便携候选目录（程序自身目录、上级目录、当前工作目录、文档目录内的 `MOSSC Mod` / `MOSSC`）；
5. 非系统盘轻量自动发现（最多两级目录，仅查找已有数据根的 `MOSSC Mod` / `MOSSC`），最后回退“程序目录/MOSSC Mod”。

安装版 `settings_root_for_data_root(data_root)` 返回软件安装根目录保存 `settings.toml`；仅在旧版外部数据根布局（软件根尚无 `settings.toml` 且数据根内已有设置文件）时沿用数据根内设置，便于升级迁移。`AppService` 的 `root` 与 `settings_root` 分别指向数据根与设置根，日志目录统一由 `AppService::logs_dir()` 返回管理器根目录 `app_root/logs`（不是数据根 `logs`）；`diag_package::collect_log_files`、Agent diagnostics、USVFS 日志、插件日志与设置页“打开日志文件夹”均使用该目录。排序备份固定在 `profiles/<档案>/order_backups/{mods,plugins}`；安装临时工作目录统一位于数据根 `downloads/` 内的隐藏短生命周期目录（`.mossc-install-*` / `.mossc-ext-*`），不影响下载列表并由启动清理兜底；下载来源持久化在 `<数据根>/cache/download_sources.ini` 并在安装时写入模组 `meta.ini`；数据根顶层不生成 `install_tmp`、`logs`、`download_meta.ini`、`order_backups` 或 `cache/download_meta.ini`（启动时清理旧版遗留的 `install_tmp` 与两种旧来源缓存文件；`cache/download_sources.ini` 为当前唯一来源持久化文件）。

N 网账号与 API Key 仅存于本机 `<设置根>/settings.toml`，源码、测试与文档只使用虚构占位值（如 `alice` / `key-123`）。

