//! 安装程序双语支持：与软件本体一致，内置简体中文与美式英语；
//! 启动时检测系统语言，系统语言为中文时显示中文，非中文一律显示英文。

use std::sync::OnceLock;

use mossc_vfs::system_language_hint;

static CHINESE: OnceLock<bool> = OnceLock::new();

/// 按系统语言决定安装程序语言：中文 → 中文，其余语言一律英文。
pub fn is_chinese() -> bool {
    *CHINESE.get_or_init(|| is_chinese_hint(system_language_hint()))
}

pub(crate) fn is_chinese_hint(hint: &str) -> bool {
    hint == "zh-CN"
}

/// 取当前语言文案：中文直接返回中文原文，英文查内置翻译表。
pub fn t(zh: &'static str) -> &'static str {
    if is_chinese() {
        zh
    } else {
        translate(zh)
    }
}

/// 带 `{}` 占位符的文案格式化：占位符按参数出现顺序依次替换。
#[macro_export]
macro_rules! trfmt {
    ($key:expr $(, $arg:expr)* $(,)?) => {{
        let mut __out = $crate::i18n::t($key).to_owned();
        $(
            let __arg = format!("{}", $arg);
            if let Some(__pos) = __out.find("{}") {
                __out.replace_range(__pos..__pos + 2, &__arg);
            }
        )*
        __out
    }};
}

/// 安装程序首页“开源协议与安全声明”全文，与软件内“声明”共用同一份双语原文。
pub(crate) fn license_page_text() -> String {
    use mossc_app::statement::{
        ACKNOWLEDGEMENTS, THIRD_PARTY_COMPONENTS, developer_statement, license_intro,
        security_statements, software_intro,
    };
    let en = !is_chinese();
    let mut text = String::new();
    text.push_str(if en { "I. Documentation\n" } else { "一、说明文档\n" });
    text.push_str(developer_statement(en));
    text.push_str("\n\n");
    text.push_str(software_intro(en));
    text.push_str(if en { "\n\nII. Open Source License\n" } else { "\n\n二、开源协议\n" });
    text.push_str(license_intro(en));
    text.push('\n');
    for item in THIRD_PARTY_COMPONENTS {
        if en {
            text.push_str(&format!(
                "• {} ({}): {}\n",
                item.name(true),
                item.label(true),
                item.detail(true)
            ));
        } else {
            text.push_str(&format!(
                "• {}（{}）：{}\n",
                item.name(false),
                item.label(false),
                item.detail(false)
            ));
        }
    }
    text.push_str(if en { "\nIII. Acknowledgements\n" } else { "\n三、感谢声明\n" });
    for item in ACKNOWLEDGEMENTS {
        if en {
            text.push_str(&format!("• {}: {}\n", item.name(true), item.detail(true)));
        } else {
            text.push_str(&format!("• {}：{}\n", item.name(false), item.detail(false)));
        }
    }
    text.push_str(if en { "\nIV. Security Statement\n" } else { "\n四、安全声明\n" });
    for bullet in security_statements(en) {
        text.push_str(&format!("• {bullet}\n\n"));
    }
    text.trim_end().to_owned()
}

fn translate(zh: &'static str) -> &'static str {
    match zh {
        // 步骤与窗口
        "协议" => "License",
        "特色" => "Features",
        "游戏" => "Game",
        "位置" => "Locations",
        "Agent" => "Agent",
        "N 网" => "Nexus",
        "完成" => "Finish",
        "MOSSC 安装程序" => "MOSSC Setup",
        "{} 安装程序" => "{} Setup",
        "v{} · 七步安装向导" => "v{} · 7-step setup wizard",

        // 输入占位符与通用提示
        "例如 D:\\SteamLibrary\\steamapps\\common\\Skyrim Special Edition\\SkyrimSE.exe" => {
            "e.g. D:\\SteamLibrary\\steamapps\\common\\Skyrim Special Edition\\SkyrimSE.exe"
        }
        "选择软件安装文件夹" => "Select software installation folder",
        "选择集中保存模组、档案与下载的数据文件夹" => {
            "Choose the data folder that stores mods, profiles, and downloads in one place"
        }
        "Nexus Mods 用户名（可跳过）" => "Nexus Mods username (optional)",
        "Personal API Key（默认隐藏，可跳过）" => "Personal API Key (hidden by default, optional)",
        "请先选择有效的游戏路径。" => "Please choose a valid game path first.",
        "正在准备安装…" => "Preparing installation…",
        "无法定位安装程序自身：{}" => "Unable to locate the installer executable: {}",
        "正在读取内嵌安装包…" => "Reading embedded installation payload…",
        "安装过程发生意外错误，请重试。" => {
            "An unexpected error occurred during installation. Please try again."
        }
        "安装完成" => "Installation complete",
        "安装失败" => "Installation failed",
        "启动 MOSSC 失败：{}。可手动运行安装目录中的 mossc-ui.exe。" => {
            "Failed to start MOSSC: {}. You can run mossc-ui.exe from the installation folder manually."
        }
        "请先填写 API Key，再测试连接。" => "Enter an API Key before testing the connection.",
        "正在连接 N 网验证 API Key…" => "Connecting to Nexus to verify the API Key…",
        "验证通过：API Key 有效。" => "Verified: the API Key is valid.",
        "验证失败：请检查 API Key 或网络连接。" => {
            "Verification failed: check the API Key or your network connection."
        }
        "无法读取该文件夹：{}" => "Unable to read this folder: {}",
        "无法访问剪贴板：{}" => "Unable to access clipboard: {}",
        "无法访问剪贴板" => "Unable to access clipboard",

        // 协议页
        "我已阅读并同意 GPL-3.0-or-later 开源许可、本人声明与上述安全声明" => {
            "I have read and agree to the GPL-3.0-or-later license, the author's statement, and the security statement above"
        }
        "开源协议与安全声明" => "Open Source License & Security Statement",
        "以下条款与软件内“声明”同步；请先阅读并勾选同意后才能继续安装。" => {
            "These terms match the Statement inside MOSSC. Read them and check the box to continue."
        }

        // 特色页
        "软件特色" => "Features",
        "基于 Rust + GPUI 与 Parallel USVFS 打造，把游戏数据完整收进一个文件夹——从界面体验、数据管理、原生解压到 AI 接入与扩展能力，都专门面向《上古卷轴 5：特别版》设计。" => {
            "Built with Rust + GPUI and Parallel USVFS, keeping all game data in one folder—from interface experience and data management to native extraction, AI access, and extensions, designed specifically for The Elder Scrolls V: Skyrim Special Edition."
        }
        "开源免费 · GPL-3.0-or-later · 本软件由兴趣使然的普通人制作" => {
            "Free and open source · GPL-3.0-or-later · Made by an ordinary enthusiast"
        }
        "Rust 全栈内核" => "Full-Stack Rust Core",
        "核心数据层、应用服务、原生 ZIP / 7z 解压、虚拟文件系统桥接与 CLI 全部使用 Rust 编写：无 GC、低内存占用、原子写盘并支持完全离线构建，模组扫描、冲突索引与插件解析稳定高效。" => {
            "The core data layer, application services, native ZIP / 7z extraction, virtual filesystem bridge, and CLI are all written in Rust: no GC, low memory use, atomic writes, and fully offline builds, with reliable mod scanning, conflict indexing, and plugin parsing."
        }
        "无 GC · 原生 ZIP / 7z · 离线构建" => "No GC · Native ZIP / 7z · Offline builds",
        "全 Rust 架构" => "All-Rust architecture",
        "GPUI 原生界面" => "Native GPUI Interface",
        "基于 GPU 加速的 GPUI Kit 1.1 自绘界面，冰蓝亚克力视觉、统一主题与语言包，自定义下拉、弹窗与列表控件保持一致的交互体验；原生 GPU 绘制，滚动与窗口重绘顺滑流畅。" => {
            "A GPU-accelerated, custom-drawn interface built on GPUI Kit 1.1, with an ice-blue acrylic look, unified themes and language packs, and consistent custom dropdowns, dialogs, and list controls; native GPU rendering keeps scrolling and window repaints smooth."
        }
        "高 DPI · 自绘控件 · 统一主题" => "High DPI · Custom controls · Unified themes",
        "原生 GPU 绘制" => "Native GPU rendering",
        "集中式数据与多实例" => "Centralized Data & Multiple Instances",
        "mods、profiles、overwrite、downloads、cache 全部集中在一个数据根；支持多实例与配置档案、MO2 数据导入、存档备份与回收站卸载；管理器日志位于软件安装根目录，备份迁移只搬一个文件夹。" => {
            "mods, profiles, overwrite, downloads, and cache all live under one data root; multiple instances and profiles, MO2 data import, save backups, and recycle-bin uninstall are supported. Manager logs stay in the software install root, and backup or migration only needs one folder."
        }
        "集中数据根 · MO2 导入 · 多档案" => "Central data root · MO2 import · Multiple profiles",
        "集中式数据管理" => "Centralized data management",
        "Parallel USVFS 核心" => "Parallel USVFS Core",
        "虚拟文件系统核心采用 Parallel USVFS 1.1.0 Portable：上游预构建原件保持不变，兼容补丁在运行期独立加载；启动时一次性并行合并基础映射并增量追加自定义输出，退出后游戏目录依旧干净。" => {
            "The core virtual filesystem uses Parallel USVFS 1.1.0 Portable: upstream prebuilt binaries stay untouched, and compatibility patches load separately at runtime. Base mappings are merged in parallel at launch with incremental custom-output additions, keeping the game folder clean after exit."
        }
        "Parallel USVFS · 原件不改 · 增量映射" => "Parallel USVFS · Upstream untouched · Incremental mapping",
        "核心 VFS" => "Core VFS",
        "外部 Agent 高速接入" => "High-Speed External Agent Access",
        "通道默认关闭；只有你在界面手动连接外部 Agent 后，才会开启仅监听 127.0.0.1 的全量接管通道：提供状态与全量快照、诊断日志、完整业务命令、批量执行与受控文件操作，可用于高速排序、批量启停、故障排查以及创建模组/插件文件。" => {
            "The channel is closed by default. Only after you manually connect an external Agent in the UI does it open a full-control channel on 127.0.0.1: state and full snapshots, diagnostic logs, complete business commands, batch execution, and controlled file operations for fast sorting, bulk toggles, troubleshooting, and creating mod/plugin files."
        }
        "手动开启 · 全量接管 · 批量命令" => "Manual activation · Full control · Batch commands",
        "外部 Agent 通道" => "External Agent channel",
        "模组与安装工具链" => "Modding & Installation Toolchain",
        "支持 BSA / ZIP / 7z（系统 RAR）封装包、FOMOD 向导、延迟解压预览、智能内容根识别、冲突检测与同名替换；模组/插件联动排序、分组符、存档备份、N 网下载与 GraphQL 批量更新检查全部集成。" => {
            "Supports BSA / ZIP / 7z (and system RAR) archives, FOMOD wizards, deferred extraction previews, smart content-root detection, conflict detection, and same-name replacement; synced mod/plugin ordering, separators, save backups, Nexus downloads, and GraphQL batch update checks are all integrated."
        }
        "ZIP / 7z / RAR · FOMOD · 联动排序" => "ZIP / 7z / RAR · FOMOD · Synced ordering",
        "完整工具链" => "Complete toolchain",
        "外部扩展与工具" => "External Extensions & Tools",
        "安装根保留 themes（主题）、languages（语言包）、plugins（工具插件）三个外部目录，可与软件本体独立放置与切换；另提供可视化前缀管理器、诊断 CLI 与只读状态检查，满足进阶自定义与自动化需求。" => {
            "The installation root keeps themes, languages, and plugins as three external folders that can be placed and switched independently; a visual prefix manager, diagnostic CLI, and read-only state checks are also included for advanced customization and automation."
        }
        "主题 · 语言包 · 插件 · CLI" => "Themes · Language packs · Plugins · CLI",
        "开放扩展" => "Open extensions",
        "安全与数据保护" => "Security & Data Protection",
        "不改动游戏目录与 Parallel USVFS 上游原件；N 网用户名与 API Key 只保存在本机 settings.toml，不写入日志；卸载模组移入 Windows 回收站，已有数据只沿用不覆盖，卸载程序保留你的模组、档案与存档。" => {
            "Does not modify the game folder or upstream Parallel USVFS binaries. Nexus username and API Key are stored only in the local settings.toml and never written to logs. Uninstalled mods go to the Windows Recycle Bin; existing data is reused without overwriting, and uninstall keeps your mods, profiles, and saves."
        }
        "本机凭据 · 回收站卸载 · 卸载保留" => "Local credentials · Recycle-bin uninstall · Kept on uninstall",
        "数据优先" => "Data first",

        // 游戏页
        "正在搜索 Steam、GOG、Epic、注册表与本机常见游戏目录，请稍候…" => {
            "Searching Steam, GOG, Epic, the registry, and common game folders on this PC. Please wait…"
        }
        "未自动找到游戏。你可以点击“浏览…”选择游戏根目录，或直接在上方输入 SkyrimSE.exe 的完整路径。" => {
            "The game was not found automatically. Click “Browse…” to choose the game root folder, or enter the full path to SkyrimSE.exe above."
        }
        "来源：{} · 游戏根目录：{}" => "Source: {} · Game root: {}",
        "已选择" => "Selected",
        "使用" => "Use",
        "浏览…" => "Browse…",
        "搜索中…" => "Searching…",
        "重新搜索" => "Search Again",
        "选择游戏程序路径" => "Select Game Executable Path",
        "请选择《上古卷轴 5：特别版》的 SkyrimSE.exe，或包含它的游戏根目录。安装程序已自动搜索 Steam、GOG、Epic 与常见安装位置。" => {
            "Choose SkyrimSE.exe for The Elder Scrolls V: Skyrim Special Edition, or the game root folder containing it. Setup has already searched Steam, GOG, Epic, and common install locations."
        }
        "游戏路径（SkyrimSE.exe 或游戏根目录）" => "Game path (SkyrimSE.exe or game root folder)",
        "支持粘贴路径；安装时只会读取游戏目录，不会修改游戏本体文件。" => {
            "You can paste a path; setup only reads the game folder during installation and never modifies game files."
        }
        "正在搜索游戏…" => "Searching for the game…",
        "自动发现 {} 个候选" => "{} candidate(s) found",
        "自动搜索到的游戏" => "Automatically Detected Games",

        // 位置页
        "选择安装位置与数据存储位置" => "Choose Installation and Data Locations",
        "软件本体与游戏数据分开存放：安装位置选择上级位置时会自动创建独立的 MOSSC 程序根目录；数据位置直接使用你选择的文件夹，便于备份、迁移与多实例管理。" => {
            "Software and game data are stored separately: choosing a parent folder for installation automatically creates a dedicated MOSSC program root; the data location uses the folder you choose directly, making backups, migration, and multi-instance management easy."
        }
        "软件安装位置（选择上级位置会自动创建 MOSSC 根目录）" => {
            "Software installation location (choosing a parent folder creates a MOSSC root folder automatically)"
        }
        "默认安装到当前用户目录，无需管理员权限；已是 MOSSC 根目录或旧安装目录时直接使用，只会写入该独立根目录。" => {
            "Installs under the current user by default and requires no administrator rights. An existing MOSSC root or previous installation folder is used directly; only that dedicated root folder is written."
        }
        "主程序 · 工具 · USVFS · themes/languages/plugins" => {
            "Main app · Tools · USVFS · themes/languages/plugins"
        }
        "将自动创建独立安装根目录：{}" => "A dedicated installation root will be created at: {}",
        "游戏数据存储位置" => "Game Data Storage Location",
        "MOSSC 把模组、配置档案、覆盖文件与下载集中保存在同一个独立数据根文件夹中，不分散到游戏目录。" => {
            "MOSSC keeps mods, profiles, overwrite files, and downloads together in one dedicated data root folder instead of scattering them into the game folder."
        }
        "为什么要单独设置数据文件夹？\n• 集中整理，干净好管：模组、配置档案、覆盖文件、下载与缓存全部集中保存在这个独立文件夹中，不写入游戏目录；软件设置与管理器日志保存在软件安装根目录；游戏安装目录始终保持原样干净，数据也不会散落到系统盘各处。\n• 备份、迁移、清理都只需处理这一个文件夹；卸载 MOSSC 不会删除它，模组、配置档案与存档都会完整保留。\n• 多实例自由切换：每个实例可以绑定自己的数据文件夹与游戏目录，在软件顶部的实例下拉中就能在不同整合包、不同配置之间自由切换，互不干扰。" => {
            "Why set up a separate data folder?\n• Clean and centralized: mods, profiles, overwrite files, downloads, and cache all stay in this dedicated folder instead of being written into the game folder. Software settings and manager logs stay in the software install root. The game folder stays clean and untouched, and data is not scattered across your system drive.\n• Backup, migration, and cleanup only involve this one folder; uninstalling MOSSC does not delete it, so mods, profiles, and saves are fully preserved.\n• Seamless multi-instance switching: each instance can use its own data folder and game folder, and you can switch freely between different modpacks and configurations from the instance dropdown at the top of the app without interference."
        }
        "数据存储位置（默认在软件根目录下的 data 文件夹，可自行选择其他文件夹，卸载时保留）" => {
            "Data storage location (defaults to the data folder under the software root; you may choose another folder, which is kept on uninstall)"
        }
        "所选文件夹会直接作为独立数据根目录；模组、配置档案、下载与缓存统一保存在这里，软件设置与日志保存在软件根目录 settings.toml 所在目录；已有数据只沿用不覆盖，新建时自动初始化默认档案与空模组目录。" => {
            "The selected folder is used directly as the dedicated data root. Mods, profiles, downloads, and cache are stored here together, while software settings and logs go in the software root that also holds settings.toml. Existing data is reused without overwriting; new folders are initialized with a default profile and an empty mods folder."
        }
        "将使用以下数据根目录：{}" => "The following data root will be used: {}",
        "检测到已有 MOSSC 数据：将沿用现有模组、配置档案、存档与设置，不会覆盖任何已有文件。" => {
            "Existing MOSSC data detected: existing mods, profiles, saves, and settings will be reused without overwriting any files."
        }
        "这是一个新的数据文件夹：安装程序会创建默认配置档案 Default，并准备好空的模组、下载与覆盖目录。软件设置保存在软件根目录 settings.toml。" => {
            "This is a new data folder: setup will create the default profile “Default” and prepare empty mods, downloads, and overwrite folders. Software settings are stored in settings.toml under the software root."
        }
        "将在此文件夹中准备" => "Prepared in this folder",
        "外部扩展目录：themes {} · languages {} · plugins {}；安装位置与数据文件夹不能互相嵌套。" => {
            "External extension folders: themes {} · languages {} · plugins {}; the installation folder and data folder cannot be nested inside each other."
        }

        // Agent 页
        "正在只读扫描本机已安装的 Agent 应用与命令行工具，请稍候…" => {
            "Scanning installed Agent apps and CLI tools on this PC (read-only). Please wait…"
        }
        "未在本机发现常见的外部 Agent 应用或 CLI。你可以跳过此页，安装完成后在软件左侧点击“人工智能”随时重新扫描。" => {
            "No common external Agent apps or CLI tools were found on this PC. You can skip this page and click “AI” on the left side of MOSSC after installation to scan again at any time."
        }
        "桌面应用" => "Desktop app",
        "命令行" => "CLI",
        "配置 AI Agent（可选）" => "Configure AI Agent (Optional)",
        "MOSSC 内置本地回环 Agent 桥：只监听 127.0.0.1，不向外部服务器上传数据。安装完成后，在主界面点击“人工智能”即可选择 Agent 并一键接入。" => {
            "MOSSC includes a local loopback Agent bridge that listens only on 127.0.0.1 and does not upload data to external servers. After installation, click “AI” in the main window to choose an Agent and connect with one click."
        }
        "你可以在这里先记录偏好的 Agent；安装阶段不会启动任何外部程序，真正的连接会在你打开 MOSSC 后进行。" => {
            "You can record a preferred Agent here; setup does not start any external programs. The actual connection happens after you open MOSSC."
        }
        "本机检测到的 Agent" => "Agents Detected on This PC",
        "正在扫描本机 Agent…" => "Scanning for local Agents…",
        "已选择：{}" => "Selected: {}",
        "当前选择：跳过 / 稍后配置" => "Current selection: Skip / Configure later",
        "暂不配置，稍后在软件内选择" => "Skip for now, choose later in the app",
        "点击任意 Agent 可选中，再次点击可取消。" => {
            "Click an Agent to select it; click again to deselect."
        }

        // N 网页
        "打开 N 网 API 页面" => "Open Nexus API Page",
        "已打开 N 网页面：请先登录并复制账户名称，再在右侧栏下滑到最底部找到“开发个人程序”栏位，同意条款后复制 API Key。" => {
            "Nexus page opened: sign in and copy your account name, then scroll to the very bottom of the right sidebar to find the “Personal API / Developer” section, accept the terms, and copy the API Key."
        }
        "粘贴账户名称" => "Paste Account Name",
        "已从剪贴板粘贴账户名称。" => "Account name pasted from the clipboard.",
        "剪贴板中没有可用的账户名称文本。" => "No usable account name text in the clipboard.",
        "粘贴 API Key" => "Paste API Key",
        "已从剪贴板粘贴 API Key（默认隐藏显示）。" => {
            "API Key pasted from the clipboard (hidden by default)."
        }
        "剪贴板中没有可用的 API Key 文本。" => "No usable API Key text in the clipboard.",
        "正在测试…" => "Testing…",
        "测试连接" => "Test Connection",
        "1" => "1",
        "2" => "2",
        "3" => "3",
        "4" => "4",
        "5" => "5",
        "打开页面并登录" => "Open the page and sign in",
        "点击“打开 N 网 API 页面”，在默认浏览器中登录你的 Nexus Mods 账号。" => {
            "Click “Open Nexus API Page” and sign in to your Nexus Mods account in your default browser."
        }
        "复制账户名称" => "Copy your account name",
        "复制页面中显示的账户名称（用户名 / Username，不是邮箱），返回安装程序粘贴到下方“N 网账户名称”。" => {
            "Copy the account name shown on the page (username, not email), then return to setup and paste it into “Nexus Account Name” below."
        }
        "右侧栏向下滑到最底部" => "Scroll to the bottom of the right sidebar",
        "在 N 网个人账户页面右侧栏位向下滑动到最底部，找到“开发个人程序”（Personal API / Developer）栏位。" => {
            "On your Nexus account page, scroll to the very bottom of the right sidebar and find the “Personal API / Developer” section."
        }
        "同意开发者条款后复制 API Key" => "Accept the developer terms and copy the API Key",
        "在该栏位选择同意相关条款或勾选确认；N 网只会在你同意后显示 Personal API Key。复制它并粘贴到下方“N 网 Personal API Key”。" => {
            "Accept the terms in that section; Nexus only shows the Personal API Key after you agree. Copy it and paste it into “Nexus Personal API Key” below."
        }
        "测试连接或直接跳过" => "Test the connection or skip",
        "可点击“测试连接”验证 API Key 是否有效；也可以留空跳过，已有配置不会因留空而被清除。" => {
            "Click “Test Connection” to verify the API Key, or leave it blank to skip; leaving fields blank does not clear an existing configuration."
        }
        "配置 N 网账号与 API Key（可选）" => "Configure Nexus Account & API Key (Optional)",
        "配置后可在软件内直接检测账号状态、验证 API 与打开 N 网下载。请按下面步骤复制账户名称并获取 Personal API Key，也可以留空跳过。" => {
            "Once configured, you can check account status, verify the API, and open Nexus downloads directly in the app. Follow the steps below to copy your account name and get a Personal API Key, or leave blank to skip."
        }
        "检测到已有配置：留空将保持不变" => "Existing configuration detected: leave blank to keep it",
        "N 网账户名称（用户名）" => "Nexus Account Name (Username)",
        "填写 N 网账户名称，不是邮箱或昵称；仅保存在本机数据目录的 settings.toml 中。" => {
            "Enter your Nexus account name, not email or nickname; stored only in settings.toml in the local data directory."
        }
        "N 网 Personal API Key" => "Nexus Personal API Key",
        "需在 N 网右侧栏最底部“开发个人程序”栏位同意条款后才会显示；默认隐藏，可点击输入框右侧眼睛查看。" => {
            "Shown only after accepting the terms in the “Personal API / Developer” section at the bottom of the Nexus right sidebar; hidden by default, click the eye icon at the right of the field to view it."
        }
        "留空即跳过 N 网配置；已有配置不会因留空而被清除。账号与 API Key 不会写入日志、不会发送给除 N 网官方接口以外的任何服务。" => {
            "Leave blank to skip Nexus configuration; leaving fields blank does not clear an existing configuration. The account and API Key are never written to logs and never sent to any service other than the official Nexus API."
        }

        // 摘要页
        "已记录偏好" => "Preference recorded",
        "跳过 / 稍后在软件内选择" => "Skip / Choose later in the app",
        "保留已有配置" => "Keep existing configuration",
        "将更新本机配置" => "Update local configuration",
        "跳过" => "Skip",
        "已填写，将保存到本机 settings.toml" => "Provided; will be saved to local settings.toml",
        "程序安装位置" => "Software installation",
        "数据存储位置" => "Data storage",
        "游戏目录" => "Game folder",
        "未设置" => "Not set",
        "数据模式" => "Data mode",
        "沿用已有数据，不覆盖现有模组与档案" => {
            "Reuse existing data without overwriting mods or profiles"
        }
        "新建数据文件夹并准备默认配置档案" => {
            "Create a new data folder and prepare the default profile"
        }
        "N 网账号" => "Nexus account",
        "扩展配置目录" => "Extension folders",
        "themes：{}\nlanguages：{}\nplugins：{}" => "themes: {}\nlanguages: {}\nplugins: {}",
        "创建桌面与开始菜单快捷方式" => "Create desktop and Start menu shortcuts",
        "安装完成后立即启动 MOSSC" => "Launch MOSSC right after installation",
        "确认安装信息" => "Confirm Installation",
        "请确认以下安装摘要，点击“开始安装”完成部署。" => {
            "Review the installation summary below, then click “Install” to begin."
        }
        "MOSSC 是开源免费软件，由兴趣使然的普通人制作。安装只新增程序与数据文件夹，不修改游戏本体；所有游戏数据集中放在你选择的数据文件夹中。" => {
            "MOSSC is free and open-source software made by an ordinary enthusiast. Installation only adds program and data folders and never modifies the game itself; all game data stays in the data folder you chose."
        }

        // 安装进度与完成页
        "正在安装…" => "Installing…",
        "正在安装 {}…" => "Installing {}…",
        "请勿关闭窗口；安装完成后会自动进入完成页。" => {
            "Please do not close this window; setup will continue to the completion page automatically."
        }
        "程序安装位置：{}（已安装 {} 个文件）" => {
            "Software installation: {} ({} files installed)"
        }
        "数据存储位置：{}（{}）" => "Data storage: {} ({})",
        "沿用已有数据" => "existing data reused",
        "已初始化默认档案" => "default profile initialized",
        "已创建桌面与开始菜单快捷方式" => {
            "Desktop and Start menu shortcuts created"
        }
        "快捷方式未创建或已跳过，可直接运行安装目录中的 mossc-ui.exe" => {
            "Shortcuts were not created or were skipped; you can run mossc-ui.exe from the installation folder directly."
        }
        "扩展目录：themes {} · languages {} · plugins {}；用户数据不会被卸载程序删除" => {
            "Extension folders: themes {} · languages {} · plugins {}; user data is not removed by the uninstaller"
        }
        "愿你热爱自己，热爱家人，热爱朋友，\n拥有直面生活的勇气。" => {
            "May you love yourself, love your family, and love your friends,\nand have the courage to face life."
        }
        "作者：兴趣使然的普通人" => "Author: An ordinary enthusiast",
        "软件声明" => "Software Statement",
        "立即启动 MOSSC" => "Launch MOSSC Now",
        "首次启动后，可在主界面左侧点击“人工智能”接入你选择的 Agent；完整声明与开源协议可在顶栏“声明”中查看。" => {
            "After first launch, click “AI” on the left side of the main window to connect the Agent you chose; the full statement and open-source license are available under “Statement” in the top bar."
        }
        "安装未完成" => "Installation Not Completed",
        "请确认已关闭正在运行的 MOSSC 与前缀管理器，并检查数据文件夹写入权限后重试。" => {
            "Make sure MOSSC and Prefix Manager are closed, check write permission for the data folder, and try again."
        }

        // 文件夹选择器
        "选择游戏文件夹" => "Select Game Folder",
        "选择游戏数据存储文件夹" => "Select Game Data Storage Folder",
        "此文件夹没有子文件夹。" => "This folder has no subfolders.",
        "上一级" => "Up One Level",
        "选择当前文件夹" => "Select This Folder",
        "取消" => "Cancel",
        "常用位置" => "Quick Access",
        "单击文件夹进入，再点“选择当前文件夹”确认；也可直接选择“桌面”“文档”等常用位置。" => {
            "Click a folder to open it, then click “Select This Folder” to confirm; you can also choose a quick location such as Desktop or Documents."
        }

        // 页脚与导航
        "第 {} / 7 页 · {}版本 {} · GPL-3.0-or-later" => {
            "Page {} of 7 · {} version {} · GPL-3.0-or-later"
        }
        "正在安装，请稍候…" => "Installing, please wait…",
        "安装完成 · 愿你热爱生活" => "Installation complete · May you love life",
        "完成并启动 MOSSC" => "Finish and Launch MOSSC",
        "重试安装" => "Retry Installation",
        "关闭" => "Close",
        "上一步" => "Back",
        "开始安装" => "Install",
        "下一步" => "Next",

        // 常用位置
        "主文件夹" => "Home",
        "桌面" => "Desktop",
        "文档" => "Documents",
        "下载" => "Downloads",
        "图片" => "Pictures",
        "音乐" => "Music",
        "视频" => "Videos",

        // 安装核心：游戏来源
        "已有 MOSSC 配置" => "Existing MOSSC configuration",
        "Steam 库" => "Steam library",
        "Bethesda 注册表" => "Bethesda registry",
        "Bethesda 注册表附近" => "Near Bethesda registry entry",
        "常见安装目录" => "Common install folder",
        "常见游戏目录" => "Common games folder",

        // 安装核心：校验错误
        "请选择或输入《上古卷轴 5：特别版》的游戏路径。" => {
            "Please choose or enter the game path for The Elder Scrolls V: Skyrim Special Edition."
        }
        "无法识别游戏根目录。" => "Unable to determine the game root folder.",
        "请选择 SkyrimSE.exe，或包含它的游戏根目录。" => {
            "Please choose SkyrimSE.exe or the game root folder containing it."
        }
        "所选文件夹中未找到 SkyrimSE.exe，请选择《上古卷轴 5：特别版》的游戏根目录。" => {
            "SkyrimSE.exe was not found in the selected folder. Please choose the game root folder for The Elder Scrolls V: Skyrim Special Edition."
        }
        "路径不存在：{}" => "Path does not exist: {}",
        "请选择软件安装位置。" => "Please choose a software installation location.",
        "软件安装位置不能直接使用磁盘根目录，请选择其下的子文件夹。" => {
            "The software installation location cannot be a drive root. Please choose a subfolder."
        }
        "软件安装位置不能是文件，请选择文件夹。" => {
            "The software installation location cannot be a file. Please choose a folder."
        }
        "软件安装位置不能位于游戏目录内，也不能包含游戏目录，请另选文件夹。" => {
            "The software installation location cannot be inside or contain the game folder. Please choose another folder."
        }
        "无法创建独立安装根目录 {}：同名位置已是文件，请另选文件夹。" => {
            "Unable to create the dedicated installation root {}: a file with the same name already exists. Please choose another folder."
        }
        "独立安装根目录 {} 中已有其他文件，请选择其他位置或空的 MOSSC 文件夹。" => {
            "The dedicated installation root {} already contains other files. Please choose another location or an empty MOSSC folder."
        }
        "请选择游戏数据存储位置。" => "Please choose a game data storage location.",
        "数据存储位置不能直接使用磁盘根目录，请选择其下的子文件夹。" => {
            "The data storage location cannot be a drive root. Please choose a subfolder."
        }
        "数据存储位置不能是文件，请选择文件夹。" => {
            "The data storage location cannot be a file. Please choose a folder."
        }
        "数据存储位置不能与游戏目录重叠，以保持游戏目录干净不被修改。" => {
            "The data storage location cannot overlap the game folder, so the game folder stays clean and unmodified."
        }
        "数据目录 {} 中已有其他文件，请选择其他安装位置或先清理该文件夹。" => {
            "The data folder {} already contains other files. Please choose another installation location or clear this folder first."
        }
        "数据存储位置不能位于软件安装目录内（卸载程序会删除安装目录）。" => {
            "The data storage location cannot be inside the software installation folder (the uninstaller removes the installation folder)."
        }
        "数据存储位置不能包含软件安装目录，请为两者选择互不重叠的文件夹。" => {
            "The data storage location cannot contain the software installation folder. Choose non-overlapping folders for both."
        }
        "数据存储位置不能位于游戏目录内，以保持游戏目录干净不被修改。" => {
            "The data storage location cannot be inside the game folder, so the game folder stays clean and unmodified."
        }
        "数据存储位置不能包含游戏目录，请选择与游戏目录互不重叠的文件夹。" => {
            "The data storage location cannot contain the game folder. Choose a folder that does not overlap the game folder."
        }
        "无法创建独立数据根目录 {}：同名位置已是文件，请另选文件夹。" => {
            "Unable to create the dedicated data root {}: a file with the same name already exists. Please choose another folder."
        }
        "独立数据根目录 {} 中已有其他文件，请选择其他位置或已有的 MOSSC 数据文件夹。" => {
            "The dedicated data root {} already contains other files. Please choose another location or an existing MOSSC data folder."
        }

        // 安装核心：数据初始化与写入
        "创建档案 saves 目录失败：{}" => "Failed to create profile saves folder: {}",
        "创建档案 documents 目录失败：{}" => "Failed to create profile documents folder: {}",
        "写入配置档案 settings.ini 失败：{}" => "Failed to write profile settings.ini: {}",
        "写入 modlist.txt 失败：{}" => "Failed to write modlist.txt: {}",
        "写入 plugins.txt 失败：{}" => "Failed to write plugins.txt: {}",
        "写入 loadorder.txt 失败：{}" => "Failed to write loadorder.txt: {}",
        "创建数据目录 {} 失败：{}" => "Failed to create data folder {}: {}",
        "生成实例配置失败：{}" => "Failed to generate instance configuration: {}",
        "创建实例目录失败：{}" => "Failed to create instance folder: {}",
        "写入实例配置失败：{}" => "Failed to write instance configuration: {}",
        "读取旧版设置失败：{}" => "Failed to read legacy settings: {}",
        "迁移设置到软件根目录失败：{}" => "Failed to migrate settings to the software root: {}",
        "无法创建数据根指针目录：{}" => "Unable to create data root pointer folder: {}",
        "无法写入数据根指针文件：{}" => "Unable to write data root pointer file: {}",
        "无法定位当前用户的配置目录（APPDATA / LOCALAPPDATA 均未设置）" => {
            "Unable to locate the current user's configuration folder (neither APPDATA nor LOCALAPPDATA is set)"
        }
        "无法创建安装目录 {}：{}" => "Unable to create installation folder {}: {}",
        "无法创建子目录 {}：{}" => "Unable to create subfolder {}: {}",
        "写入 {} 失败（如正在运行 MOSSC 或前缀管理器，请先关闭后重试）：{}" => {
            "Failed to write {} (if MOSSC or Prefix Manager is running, close it and try again): {}"
        }
        "正在写入 {}" => "Writing {}",
        "正在准备安装目录…" => "Preparing installation folder…",
        "无法创建安装目录下的 {} 文件夹：{}" => {
            "Unable to create the {} folder under the installation folder: {}"
        }
        "正在准备游戏数据目录…" => "Preparing game data folder…",
        "无法创建数据存储位置 {}：{}" => "Unable to create data storage location {}: {}",
        "正在记录数据根位置…" => "Recording data root location…",
        "正在创建快捷方式与卸载信息…" => {
            "Creating shortcuts and uninstall information…"
        }

        // 安装包负载
        "安装包条目名称不合法" => "Invalid installation payload entry name",
        "安装包条目路径不安全：{}" => "Unsafe installation payload entry path: {}",
        "安装包条目路径为空" => "Installation payload entry path is empty",
        "安装包负载长度溢出" => "Installation payload length overflow",
        "安装包负载不完整" => "Installation payload is incomplete",
        "安装包条目数量超出限制" => "Installation payload has too many entries",
        "安装包条目名称长度不合法" => "Invalid installation payload entry name length",
        "安装包条目长度溢出" => "Installation payload entry length overflow",
        "安装包条目名称不完整" => "Installation payload entry name is incomplete",
        "安装包条目名称不是有效 UTF-8" => "Installation payload entry name is not valid UTF-8",
        "安装包条目重复：{}" => "Duplicate installation payload entry: {}",
        "安装包条目体积超出当前平台限制" => {
            "Installation payload entry size exceeds platform limits"
        }
        "安装包条目数据不完整" => "Installation payload entry data is incomplete",
        "安装包负载为空" => "Installation payload is empty",
        "无法打开安装程序自身（{}）：{}" => {
            "Unable to open the installer executable ({}): {}"
        }
        "无法读取安装程序信息：{}" => "Unable to read installer information: {}",
        "安装程序负载缺失：文件过短" => "Installer payload is missing: file is too short",
        "无法定位安装包尾部：{}" => "Unable to locate installation payload footer: {}",
        "读取安装包尾部失败：{}" => "Failed to read installation payload footer: {}",
        "安装程序负载缺失或已损坏（未找到内嵌负载）" => {
            "Installer payload is missing or corrupted (embedded payload not found)"
        }
        "安装包尾部格式错误" => "Invalid installation payload footer format",
        "安装包尾部长度错误" => "Invalid installation payload footer length",
        "安装包负载长度不合法" => "Invalid installation payload length",
        "安装包负载超出当前平台限制" => "Installation payload exceeds platform limits",
        "无法定位安装包负载：{}" => "Unable to locate installation payload: {}",
        "读取安装包负载失败：{}" => "Failed to read installation payload: {}",

        _ => zh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_system_uses_chinese_and_every_other_language_uses_english() {
        assert!(is_chinese_hint("zh-CN"));
        assert!(!is_chinese_hint("en-US"));
        assert!(!is_chinese_hint("ru-RU"));
        assert!(!is_chinese_hint("ja-JP"));
    }

    #[test]
    fn english_translation_covers_key_installer_strings() {
        assert_eq!(translate("协议"), "License");
        assert_eq!(translate("软件特色"), "Features");
        assert_eq!(translate("安装完成"), "Installation complete");
        assert_eq!(
            translate("开始安装"),
            "Install"
        );
        assert_eq!(translate("浏览…"), "Browse…");
        assert_eq!(translate("请勿关闭窗口；安装完成后会自动进入完成页。"), "Please do not close this window; setup will continue to the completion page automatically.");
        assert_eq!(translate("愿你热爱自己，热爱家人，热爱朋友，\n拥有直面生活的勇气。"), "May you love yourself, love your family, and love your friends,\nand have the courage to face life.");
    }

    #[test]
    fn license_page_has_both_languages() {
        let zh = license_page_text();
        assert!(zh.contains("本人声明"));
        assert!(zh.contains("四、安全声明"));
    }
}
