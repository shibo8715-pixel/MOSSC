# MOSSC

**《上古卷轴 5：天际特别版》模组管理器**，使用 Rust 与 GPUI Kit 1.1.0 原生编写，面向 Windows 10/11 x64。

MOSSC 以“快速启动、交互顺滑、运行稳定”为核心目标：启动首帧不等待全量扫描、后台扫描期间列表框架保持稳定并在完成后一次性填入最终结果、列表渲染只借用缓存数据、全量写盘采用原子替换、异常自动进入安全模式。

---

## 一、核心能力

- **模组与插件管理**：左右双栏模组/插件列表，拖拽排序、Ctrl/Shift 多选与批量启停/移入分组/卸载、启用/停用联动、分组符与折叠、模组右键菜单（单选与批量均提供“移入分组”子菜单）、Overwrite 独立输出层、同名模组替换/覆盖/新增、备注与 N 网版本对比（统一语义版本比较：自然数字段、尾部 .0 等价与预发布后缀，本地版本更高不误报落后）、可选 ESP 管理；ESP/插件列表支持批量选中、批量启停与批量拖拽排序（保持相对顺序并遵守本体 master 前置约束）；支持最多 20 步操作记录（显式独立条目，经顶栏历史列表任选撤回/前进，覆盖批量操作）。
- **配置档案与实例**：多实例创建/切换/重命名/删除，每个实例独立绑定数据目录与游戏根目录，多配置档案切换与管理，顶部实例显示框可随时下拉切换；实例配置统一为 `instance/<名称>/MOSSC.ini`（旧 `ModOrganizer.ini` 自动无损迁移）；支持档案 `Skyrim.ini` / `SkyrimPrefs.ini` 受控编辑。
- **MO2 适配导入**：设置→高级中可从现有 MO2 数据根目录导入，复制 `mods`、`overwrite`、`downloads`、`profiles`、`webcache`（→`cache`）到数据根目录 `Mossc Mod`（含 `mods`、`overwrite`、`downloads`、`instance`、`profiles`、`cache`、`tool`），并把 C 盘游戏实例配置复制到 `instance`；普通导入不改原 MO2 与 C 盘数据，彻底导入复制成功后删除原 MO2 数据与 C 盘游戏数据。
- **安装与下载**：ZIP/文件夹模组安装、FOMOD 向导（完整解析 `alwaysInstall`/`installIfUsable`、`moduleDependencies` 校验与隐藏步骤矩阵对齐）、命名弹窗、安装后自动排在列表最下方（Overwrite 之前）；支持 `.zip` / `.7z` / `.rar` 与 ZIP64 大包；普通封装包自动识别并剥离冗余顶层包装目录与一层 `Data/`；ZIP 支持 Info-ZIP Unicode Path 中文文件名；N 网 `nxm://` 关联、多线程分片与最快 CDN 链路选择、断点续传、失败重试、限速、并发队列与下载项右键安装；N 网检查更新优先走 GraphQL API v2 批量查询（每批最多 50 个模组、不占 REST v1 配额，失败回退 REST v1）与语义版本比较，只保留检查更新，不执行自动替换安装；所有 N 网连接（API 验证、信息查询、检查更新、下载与测速）自动跟随 Windows 系统代理或环境代理，配合 VPN 系统代理/TUN 模式使用；下载落盘前校验 ZIP/7Z/RAR 归档完整性。
- **封装包与数据页**：BSA 读取/解压/打包、虚拟 Data 目录树（游戏本体 → 已启用模组 → Overwrite）、冲突标记、封装包列表、数据快速搜索；数据页右键支持实时预览（图片/文本/BOM 编码自动识别/二进制摘要）、定位来源文件，`.exe` 程序文件使用独立图标并可“添加为可执行程序”。
- **运行与虚拟文件系统**：当前 VFS 链路为 **Parallel USVFS 1.1.0 Portable**（基于 Faster USVFS / 上游 USVFS PR #99，只读集成 `third_party/parallel-usvfs` 预构建原件，不修改、不替换）；软件启动与日常编辑不创建 VFS 会话，映射计划在 Rust 侧按需准备并缓存基础映射快照；启动程序时一次性提交基础映射，由 Parallel 原生 `usvfsCreateProcessHooked` 并行扫描合并，映射未变化时跨程序复用已有 VFS 树；自定义输出仅做增量追加/恢复；启动诊断区分复用已有基础映射会话与重新提交基础映射；可执行程序配置（支持手动选择路径添加新程序与卸载程序）、设置界面修改模组目录/Overwrite 目录立即生效（按实例写入 `MOSSC.ini` 覆写键）、启动安全校验、运行态锁定（等待程序及其全部子进程退出）、异常退出诊断与安全模式；USVFS 运行期兼容补丁只作用于临时副本，并配套 `usvfs_x64.dll` / `usvfs_x86.dll` / `usvfs_proxy_x64.exe` / `usvfs_proxy_x86.exe` 支持 SKSE 与 32 位工具/子进程。
- **存档页**：存档列表、角色/等级/游戏内时长/文件时间与缩略图（流式读取存档头与缩略图，不整份载入内存）、存档备份管理；每条存档行尾提供红色“删除”按钮（确认后删除 `.ess` 及同名 `.skse`）。
- **诊断与提示**：侧栏“警告通知”统一汇总依赖/前置/游戏版本匹配检查与其他警告，支持忽略与恢复；设置→诊断支持一键诊断包与可分享模组清单导出（不含本机路径与凭据）。
- **外部 Agent 通道**：通道默认关闭，用户在软件内手动连接外部 Agent 后开启本地回环 JSON Lines 协议 v2；支持状态/全量快照/诊断读取、完整业务命令、批量执行与受控数据文件操作，用于高速排序、批量启停、故障排查及创建模组/插件文件。详见 [`docs/AGENT-BRIDGE.md`](docs/AGENT-BRIDGE.md)。
- **扩展系统**：外部主题（`.mossc-theme.toml`）、语言包（`.mossc-lang.toml`）、工具插件（`plugin.toml` + 外部进程），均带应用内资源管理器风格安装弹窗；内置前缀管理器以工具插件形式提供，其界面配色会跟随主程序当前主题（含外部主题包）。详见 [`docs/EXTENSIONS.md`](docs/EXTENSIONS.md)；生成扩展可直接按 [`docs/EXTENSION_SPEC.md`](docs/EXTENSION_SPEC.md) 与完整中文键清单 [`docs/language-keys-zh.txt`](docs/language-keys-zh.txt) 编写，无需再查源码。
- **界面与主题**：白底蓝/紫/红/绿与深色主题、冰蓝亚克力材质、统一自绘滚动条、Material 3 语义令牌、中文/英文界面并跟随系统语言（中文系统显示中文，其他语言默认英文）、俄语示例语言包、小分辨率与高 DPI 自适应、紧凑顶栏操作记录胶囊（历史列表浮层）。
- **数据根整洁**：安装解压与扩展安装只在数据根 `downloads/` 内隐藏短生命周期目录（`.mossc-install-*` / `.mossc-ext-*`）进行，完成后立即清理；下载来源持久化在 `cache/download_sources.ini` 并在安装时写入目标模组 `meta.ini`；安装版设置文件与数据根分离。

---

## 二、快速开始

1. 从 Releases 下载并运行 `MOSSC-Setup.exe`，按七页向导选择安装位置与数据存储位置（可配置 Agent 与 N 网账号）；或直接运行 `target\release\mossc-ui.exe` 使用便携/开发布局。
2. 数据根解析顺序：
   - 安装版：优先使用 `%APPDATA%\MOSSC\data_root.txt` 指针；否则默认 `<安装根>\data/`，若检测到旧版数据根则继续沿用；
   - 便携/开发布局：环境变量 `MOSSC_DATA_ROOT=<数据根绝对路径>`；
   - `%APPDATA%\MOSSC\data_root.txt` 或 `%LOCALAPPDATA%\MOSSC\data_root.txt` 写入一行数据根路径；
   - 程序同级/上级/当前/文档目录内的 `MOSSC Mod` 或 `MOSSC`，以及非系统盘两级目录内的已有数据根。
3. 在顶栏切换实例与配置档案，在左侧“主操作”上方点击运行按钮（下方选择可执行程序），即可通过虚拟文件系统运行游戏或工具，不修改游戏安装目录。
4. 左侧“管理实例”可创建多个实例：每个实例绑定各自的数据目录与游戏根目录，管理器本体不保存任何游戏或模组文件，多个实例可共用同一份游戏，也可指向不同版本的游戏。

### 软件根与数据根布局

```text
<软件安装根目录>/                 # mossc-ui.exe 所在目录
├─ mossc-ui.exe
├─ prefix-manager.exe            # 前缀管理器可执行程序（同时以插件 ZIP 分发）
├─ settings.toml                 # 安装版设置（主题/语言/可执行程序/N 网账号等，仅本机）
├─ themes/  languages/  plugins/ # 外部主题、语言包、工具插件
├─ logs/                         # 会话日志、USVFS 日志与插件日志
└─ tools/                        # mossc-cli.exe、uninstall.exe 与 usvfs/ 运行库

<数据根>/                        # 安装版默认 <安装根>\data，也可在安装向导中另选
├─ instance/<实例>/               # 实例配置目录：MOSSC.ini
│  └─ game-config/               # 实例级 Skyrim.ini / SkyrimPrefs.ini / SkyrimCustom.ini
├─ mods/  overwrite/  profiles/  # 模组、Overwrite 输出层与配置档案
├─ downloads/                    # 下载文件与短生命周期安装工作目录
├─ cache/                        # 运行期缓存（按需创建）
├─ tool/                         # 工具目录
└─ Faster Archives/              # Faster Archives 模组运行时按需创建
```

便携/开发布局下 `settings.toml` 与数据根同目录。软件安装根目录保留 `themes/`、`languages/`、`plugins/` 三个扩展目录和统一 `logs/` 日志目录；数据根不创建也不扫描扩展目录与 `logs/`（旧版数据根里的 `logs/` 会在启动或安装时迁移到管理器根目录）。卸载程序保留用户数据、设置文件与扩展文件。

---

## 三、工程结构

```text
crates/
├─ mossc-core/      # 纯数据与算法：modlist/plugins/INI/冲突/插件头/BSA/ZIP/FOMOD/存档/LOOT/原子写
├─ mossc-vfs/       # 唯一允许 unsafe 的 crate：Parallel USVFS FFI、进程启动/等待/恢复、日志；src/patch/ 为独立封装运行期补丁层
├─ mossc-app/       # 应用服务层：service/（状态/模组/插件/实例档案/下载/安装/Agent 等）、MO2 兼容占位、迁移与诊断
├─ mossc-ui/        # GPUI Kit 1.1.0 界面：view/ 状态与事件、render/ 分区渲染、bin/prefix_manager/
├─ mossc-cli/       # 只读诊断 CLI：inspect / launch-plan / state / probe
└─ mossc-installer/ # 七页安装向导（中英文）与卸载器，打包为单文件 MOSSC-Setup.exe
third_party/
├─ faster-usvfs/    # 历史 Faster USVFS 原件（保留作对照，不修改）
├─ parallel-usvfs/  # 当前 Parallel USVFS 1.1.0 Portable 预构建与源码归档（只读集成）
├─ gpui-kit/        # GPUI Kit 许可与说明
```

详细架构见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)，扩展格式与生成规范见 [`docs/EXTENSIONS.md`](docs/EXTENSIONS.md) 与 [`docs/EXTENSION_SPEC.md`](docs/EXTENSION_SPEC.md)，Agent 通道协议见 [`docs/AGENT-BRIDGE.md`](docs/AGENT-BRIDGE.md)。

---

## 四、构建与验证

环境：Windows 10/11 x64、Rust stable（MSVC 工具链）、Windows PowerShell 7。`build.cmd` 不包含任何个人路径：若已设置 `CARGO_HOME` 则使用该目录，否则回退 `%USERPROFILE%\.cargo`。离线构建需提前准备本地 Cargo 依赖缓存。

仓库内源码、脚本、TOML、Markdown 与示例配置统一为 **UTF-8（无 BOM）+ LF**（`.gitattributes` 强制文本 LF）；运行时读取外部扩展与旧数据仍兼容 UTF-8 BOM/CRLF。

```powershell
cd <工程根目录>

# 编译检查（要求 0 警告）
.\build.cmd check --offline --workspace --all-targets

# 定向测试
.\build.cmd test --offline -p mossc-app -p mossc-ui

# 全量测试
.\build.cmd test --offline --workspace

# 构建发布版
.\build.cmd build --offline --release

# 构建单文件安装程序并重新打包前缀管理器插件 ZIP
.\build_installer.cmd
```

产物：

- `target\release\mossc-ui.exe`：主程序；
- `target\release\prefix-manager.exe`：独立界面前缀管理器（工具插件入口程序，也可直接运行）；
- `target\release\prefix-manager-plugin.zip`：前缀管理器工具插件 ZIP（内含 `prefix-manager/plugin.toml` 与 `prefix-manager/prefix-manager.exe`，在“工具插件 → 安装插件”中选择该 ZIP 安装）；
- `target\release\mossc-cli.exe`：只读诊断 CLI；
- `target\release\MOSSC-Setup.exe`：单文件七页安装程序（内嵌应用二进制、卸载器、USVFS 运行库与许可证）。

### 常用 CLI

```powershell
mossc-cli inspect --root "<数据根>"       # 只读体检
mossc-cli state --root "<数据根>"         # 应用服务层状态快照
mossc-cli launch-plan --root "<数据根>"   # 只读启动计划干跑
```

---

## 五、安全与隐私

- 不修改游戏安装目录；所有模组写入只发生在数据根内。
- `third_party/parallel-usvfs` 的 Parallel USVFS 预构建原件保持只读不修改，历史 `third_party/faster-usvfs` 原件也不修改；补丁逻辑集中在 `crates/mossc-vfs/src/patch/`，仅作用于运行期临时副本。
- 启动前拒绝启动管理器自身与 USVFS 代理进程，避免递归挂载；运行受管进程时进入锁定态，发生致命退出码或关键失败信息时自动进入安全模式。
- N 网账号与 API Key 仅保存在本机 `<设置根>/settings.toml`，不会写入项目源码、日志、诊断包或共享模组清单；可在设置面板随时清除。
- 仓库不包含任何个人路径、账号、Cookie、API Key 或本机运行数据；测试与示例只使用虚构占位值。`.gitignore` 已排除构建产物、本地设置、数据目录与密钥文件。

---

## 六、许可与致谢

- 项目按 **GNU General Public License v3.0 or later（GPL-3.0-or-later）** 发布，完整条款见 [`LICENSE`](LICENSE)，版权与第三方组件说明见 [`NOTICE.md`](NOTICE.md)。
- 感谢 GPUI Kit / GPUI、Parallel USVFS（ThePenguinT）、Faster USVFS（Illustar0）/ USVFS（Copyright (C) Sebastian Herbord，<https://github.com/ModOrganizer2/usvfs>）、libbsarch、dream_archive、LOOT 数据与 UESP / xEdit 社区文档等开源项目与文档；详细许可见程序内“声明”弹窗与各依赖 crate 的 LICENSE。
- 游戏与商标声明：《The Elder Scrolls V: Skyrim》及相关名称与内容归 Bethesda Softworks / ZeniMax Media 所有；本项目为独立第三方工具，与 Bethesda Softworks、ZeniMax Media 及 Mod Organizer 2 官方均无隶属或背书关系，不包含游戏本体文件。
- 安全声明：本软件依靠人工智能完成，使用豆包工作 Agent 与 DeepSeek V4.1 Flash 12.14 API 辅助开发；人工负责功能需求、开发计划与全流程测试。
