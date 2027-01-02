//! 数据根与 `settings.toml`：MOSSC 自身设置的读取与原子写回。
//!
//! 数据目录（`mods` / `profiles` / `overwrite` / 实例配置等）只读优先；本模块维护
//! `<设置根>\settings.toml`（安装版为软件安装根目录，便携版与数据根同目录）。

use std::fs;
use std::path::{Path, PathBuf};

use mossc_core::atomic::AtomicStore;

use crate::model::AppError;

/// 判断目录是否像一个可用的 MOSSC 数据根（存在设置文件或标准数据子目录）。
pub fn is_data_root(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    dir.join("settings.toml").is_file()
        || (dir.join("profiles").is_dir() && dir.join("mods").is_dir())
}

/// 数据根指针文件（可选）：`%APPDATA%\MOSSC\data_root.txt` 或
/// `%LOCALAPPDATA%\MOSSC\data_root.txt`，第一行写入数据根绝对路径即可免去自动探测。
fn pointer_data_root() -> Option<PathBuf> {
    for key in ["APPDATA", "LOCALAPPDATA"] {
        let Ok(base) = std::env::var(key) else { continue };
        if base.trim().is_empty() {
            continue;
        }
        let file = PathBuf::from(base).join("MOSSC").join("data_root.txt");
        let Ok(text) = fs::read_to_string(file) else { continue };
        if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
            let path = PathBuf::from(line.trim_matches('"'));
            if is_data_root(&path) {
                return Some(path);
            }
        }
    }
    None
}

/// 在候选目录中返回第一个满足 [`is_data_root`] 且不等于 `exclude` 的目录（抽成纯函数便于测试）。
fn pick_data_root_excluding(candidates: &[PathBuf], exclude: Option<&Path>) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|p| {
            let excluded = exclude.is_some_and(|e| same_path_ci(p, e));
            !excluded && is_data_root(p)
        })
        .cloned()
}

/// 在候选目录中返回第一个满足 [`is_data_root`] 的目录（抽成纯函数便于测试）。
pub fn pick_data_root(candidates: &[PathBuf]) -> Option<PathBuf> {
    pick_data_root_excluding(candidates, None)
}

/// 便携启动候选目录：程序自身所在目录、上级目录、当前工作目录与常用文档目录。
fn portable_data_root_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.iter().any(|q| q == &p) {
            out.push(p);
        }
    };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            push(dir.to_path_buf());
            push(dir.join("MOSSC Mod"));
            push(dir.join("MOSSC"));
            if let Some(parent) = dir.parent() {
                push(parent.join("MOSSC Mod"));
                push(parent.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        push(cwd.join("MOSSC Mod"));
        push(cwd);
    }
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if let Some(home) = home {
        push(home.join("Documents").join("MOSSC Mod"));
        push(home.join("Documents").join("MOSSC"));
        push(home.join("MOSSC Mod"));
    }
    out
}

/// 非系统盘轻量自动发现：最多向下看两级目录（例如 `X:\GAME\<目录>\MOSSC Mod`），
/// 仅在环境变量与便携候选都不存在时执行，避免硬编码任何个人路径。
fn discover_data_root_on_drives() -> Option<PathBuf> {
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('C');
    let skip_names = [
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "users",
        "$recycle.bin",
        "system volume information",
        "recovery",
        "perflogs",
        "config.msi",
    ];
    let mut second_level_budget = 1024usize;
    for letter in 'D'..='Z' {
        if letter == system_drive {
            continue;
        }
        let root = PathBuf::from(format!("{letter}:\\"));
        if !root.is_dir() {
            continue;
        }
        let direct = [root.join("MOSSC Mod"), root.join("MOSSC")];
        if let Some(found) = direct.into_iter().find(|p| is_data_root(p)) {
            return Some(found);
        }
        let Ok(top_rd) = fs::read_dir(&root) else { continue };
        let mut top_dirs: Vec<PathBuf> = top_rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                if skip_names.contains(&name.as_str()) {
                    return None;
                }
                e.file_type().ok().filter(|t| t.is_dir()).map(|_| e.path())
            })
            .collect();
        top_dirs.sort();
        for top in top_dirs {
            for name in ["MOSSC Mod", "MOSSC"] {
                let p = top.join(name);
                if is_data_root(&p) {
                    return Some(p);
                }
            }
            if second_level_budget == 0 {
                continue;
            }
            let Ok(rd) = fs::read_dir(&top) else { continue };
            let mut second: Vec<PathBuf> = rd
                .flatten()
                .filter_map(|e| {
                    if second_level_budget == 0 {
                        return None;
                    }
                    let ft = e.file_type().ok()?;
                    if !ft.is_dir() {
                        return None;
                    }
                    Some(e.path())
                })
                .collect();
            second.sort();
            for dir in second {
                second_level_budget = second_level_budget.saturating_sub(1);
                for name in ["MOSSC Mod", "MOSSC"] {
                    let p = dir.join(name);
                    if is_data_root(&p) {
                        return Some(p);
                    }
                }
                if second_level_budget == 0 {
                    break;
                }
            }
        }
    }
    None
}

/// 安装版软件根目录（由当前可执行程序位置推断；无头测试程序返回 None）。
pub fn installed_app_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let file_name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if file_name.eq_ignore_ascii_case("mossc-ui.exe") {
        return Some(dir);
    }
    if file_name.eq_ignore_ascii_case("mossc-cli.exe")
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("tools"))
    {
        return dir.parent().map(Path::to_path_buf);
    }
    None
}

/// 旧版数据根探测（settings 与数据同目录，或指定了环境变量/指针文件）。
fn legacy_existing_data_root() -> Option<PathBuf> {
    legacy_existing_data_root_excluding(None)
}

/// 旧版数据根探测，跳过指定的软件根目录（避免把刚写入 `settings.toml` 的开发构建目录
/// 误判成数据根）。
fn legacy_existing_data_root_excluding(exclude: Option<&Path>) -> Option<PathBuf> {
    if let Ok(v) = std::env::var("MOSSC_DATA_ROOT") {
        let v = v.trim();
        if !v.is_empty() {
            return Some(PathBuf::from(v));
        }
    }
    if let Some(p) = pointer_data_root() {
        return Some(p);
    }
    let candidates = portable_data_root_candidates();
    if let Some(p) = pick_data_root_excluding(&candidates, exclude) {
        return Some(p);
    }
    discover_data_root_on_drives().filter(|p| {
        exclude.is_none_or(|e| !same_path_ci(p, e))
    })
}

/// 安装版/主程序同目录布局的数据根选择：只有 `<软件根>/data/instance` 存在时才把
/// `<软件根>/data` 当成正式数据根；否则继续寻找旧版数据根（例如开发构建首次启动时
/// 命中的旧数据根）。找不到旧数据根时仍返回 `<软件根>/data`，由后续启动流程给出明确错误。
fn resolve_installed_data_root(
    app_root: &Path,
    legacy: impl FnOnce() -> Option<PathBuf>,
) -> PathBuf {
    let new_data = app_root.join("data");
    if new_data.join("instance").is_dir() {
        return new_data;
    }
    if app_root.join("instance").is_dir() {
        return app_root.to_path_buf();
    }
    if let Some(legacy_root) = legacy() {
        return legacy_root;
    }
    new_data
}

/// 安装版默认布局：软件根目录保存 `settings.toml`，用户数据默认在 `<软件根>/data/`；
/// 若安装器写入了数据根指针（用户选择了其他数据文件夹），优先使用指针指向的数据根。
/// 旧版便携布局（如 `Documents/MOSSC Mod`、`<盘符>:\GAME\<整合包>\MOSSC Mod`）仍可
/// 继续使用，避免升级或开发构建启动后找不到原有数据。
pub fn default_data_root() -> PathBuf {
    if let Some(app_root) = installed_app_root() {
        // 安装器选择独立数据文件夹时会写入 data_root.txt，必须优先于 `<软件根>/data`。
        if let Some(p) = pointer_data_root() {
            return p;
        }
        return resolve_installed_data_root(&app_root, || {
            legacy_existing_data_root_excluding(Some(&app_root))
        });
    }
    if let Some(legacy) = legacy_existing_data_root() {
        return legacy;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("MOSSC Mod");
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("MOSSC Mod")
}

fn same_path_ci(a: &Path, b: &Path) -> bool {
    let a = a.to_string_lossy().replace('/', "\\");
    let b = b.to_string_lossy().replace('/', "\\");
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// 计算 `settings.toml` 应存放的目录（纯函数，便于测试）。
/// 安装版：默认与软件根 `settings.toml` 分仓；仅当外部自定义数据根仍使用旧布局
/// （软件根无 settings.toml 且数据根有 settings.toml）时沿用旧布局。
fn settings_root_for(data_root: &Path, installed_app_root: Option<&Path>) -> PathBuf {
    if let Some(app_root) = installed_app_root {
        let legacy_external_layout = !same_path_ci(data_root, &app_root.join("data"))
            && !app_root.join("settings.toml").is_file()
            && data_root.join("settings.toml").is_file();
        if legacy_external_layout {
            return data_root.to_path_buf();
        }
        return app_root.to_path_buf();
    }
    if data_root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("data"))
    {
        if let Some(parent) = data_root.parent() {
            if parent.join("settings.toml").is_file() {
                return parent.to_path_buf();
            }
        }
    }
    data_root.to_path_buf()
}

/// 给定数据根，返回 `settings.toml` 应存放的目录：
/// 安装版设置文件与软件根同目录（兼容旧版外部数据根布局）；旧版/测试数据根与数据同目录。
pub fn settings_root_for_data_root(data_root: &Path) -> PathBuf {
    let installed = installed_app_root();
    settings_root_for(data_root, installed.as_deref())
}

/// 从目录名生成迁移日志时的不冲突目标路径（同秒/同名追加 `-migrated-N`）。
fn unique_migrated_log_path(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let name_path = Path::new(name);
    let stem = name_path.to_string_lossy();
    for n in 1..=9999u32 {
        let candidate = dir.join(format!("{stem}-migrated-{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-migrated-{}-{}", std::process::id(), 9999))
}

fn move_log_entry(from: &Path, to: &Path) {
    if from.is_dir() {
        let target = if to.exists() && !to.is_dir() {
            unique_migrated_log_path(to.parent().unwrap_or_else(|| Path::new(".")), to.file_name().unwrap_or_default())
        } else {
            to.to_path_buf()
        };
        if fs::create_dir_all(&target).is_err() {
            return;
        }
        if let Ok(rd) = fs::read_dir(from) {
            for entry in rd.flatten() {
                move_log_entry(&entry.path(), &target.join(entry.file_name()));
            }
        }
        let _ = fs::remove_dir(from);
    } else if from.is_file() {
        let target = if to.exists() {
            unique_migrated_log_path(
                to.parent().unwrap_or_else(|| Path::new(".")),
                to.file_name().unwrap_or_default(),
            )
        } else {
            to.to_path_buf()
        };
        if fs::rename(from, &target).is_err() {
            if fs::copy(from, &target).is_ok() {
                let _ = fs::remove_file(from);
            }
        }
    }
}

/// 将旧版数据目录中的 `logs` 文件夹迁移到管理器根目录下的 `logs`：
/// 日志文件跨盘时使用“复制成功后删除旧文件”，同名冲突保留旧日志为 `-migrated-N`；
/// 迁移完成后若旧目录为空则删除，避免数据目录继续出现空 `logs` 文件夹。
pub fn migrate_legacy_logs(old_logs: &Path, new_logs: &Path) {
    if same_path_ci(old_logs, new_logs) || !old_logs.is_dir() {
        return;
    }
    if fs::create_dir_all(new_logs).is_err() {
        return;
    }
    if let Ok(rd) = fs::read_dir(old_logs) {
        for entry in rd.flatten() {
            let from = entry.path();
            let name = entry.file_name();
            move_log_entry(&from, &new_logs.join(&name));
        }
    }
    let _ = fs::remove_dir(old_logs);
}

/// `settings.toml` 内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherSettings {
    pub version: u32,
    pub profile: String,
    pub executable: String,
    pub mods_dir: String,
    pub overwrite_dir: String,
    pub instance_ini: String,
    /// 主题：`blue`（蓝色，默认）/ `purple` / `red` / `green` / `dark` 或已安装主题 id。
    pub theme: String,
    /// 界面语言：`auto`（默认，跟随系统显示语言自动选择）/ `zh-CN` / `en-US` 或已安装语言包 id。
    pub language: String,
    /// N 网（Nexus Mods）账号用户名（仅本地配置与展示）。
    pub nexus_username: String,
    /// N 网个人 API Key（仅保存在本机 settings.toml）。
    pub nexus_api_key: String,
    /// 安装向导记录的默认外部 Agent id（空表示稍后在软件内选择；仅本机偏好）。
    pub preferred_agent: String,
    /// 下载列表显示元信息（大小/类型等细节）。
    pub show_download_details: bool,
    /// 下载列表紧凑模式。
    pub compact_download_list: bool,
    /// 启动时折叠全部分组符（仅会话状态，不写盘）。
    pub collapse_separators_on_start: bool,
    /// 模组列表显示非托管条目（游戏本体 / DLC / CC）。
    pub show_unmanaged_mods: bool,
    /// 插件列表显示 LOOT 脏插件（ITM / UDR / NAV）标志。
    pub show_dirty_plugin_flags: bool,
    /// 下载限速（KB/s，0 表示不限速）。
    pub download_speed_limit_kbps: u32,
    /// 单个下载任务失败后的自动重试次数。
    pub download_retry_count: u32,
    /// 同时进行的下载任务上限（批量队列）。
    pub download_max_concurrent: u32,
    /// 用户在警告通知中主动忽略的警告键（健康检查/其他警告）。
    pub ignored_warnings: Vec<String>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            version: 1,
            profile: String::new(),
            executable: String::new(),
            mods_dir: String::new(),
            overwrite_dir: String::new(),
            instance_ini: String::new(),
            theme: "blue".into(),
            language: "auto".into(),
            nexus_username: String::new(),
            nexus_api_key: String::new(),
            preferred_agent: String::new(),
            show_download_details: true,
            compact_download_list: false,
            collapse_separators_on_start: true,
            show_unmanaged_mods: true,
            show_dirty_plugin_flags: true,
            download_speed_limit_kbps: 0,
            download_retry_count: 3,
            download_max_concurrent: 2,
            ignored_warnings: Vec::new(),
        }
    }
}

impl LauncherSettings {
    pub fn path(root: &Path) -> PathBuf {
        root.join("settings.toml")
    }

    /// 解析 `settings.toml` 文本；缺失字段取默认值，未知键忽略。
    pub fn parse_str(text: &str) -> Result<Self, AppError> {
        let mut s = Self::default();
        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                return Err(AppError(format!(
                    "解析 settings.toml 失败：第 {} 行缺少 '='",
                    lineno + 1
                )));
            };
            let key = k.trim();
            if key == "ignored_warnings" {
                s.ignored_warnings = parse_toml_string_array(v.trim()).ok_or_else(|| {
                    AppError(format!(
                        "解析 settings.toml 失败：第 {} 行 ignored_warnings 不是字符串数组",
                        lineno + 1
                    ))
                })?;
                continue;
            }
            let val = parse_toml_string(v.trim())
                .or_else(|| v.trim().parse::<u32>().ok().map(|n| n.to_string()))
                .ok_or_else(|| {
                    AppError(format!(
                        "解析 settings.toml 失败：第 {} 行的值不合法",
                        lineno + 1
                    ))
                })?;
            match key {
                "version" => {
                    s.version = val.parse::<u32>().map_err(|_| {
                        AppError(format!(
                            "解析 settings.toml 失败：第 {} 行 version 不是整数",
                            lineno + 1
                        ))
                    })?;
                }
                "profile" => s.profile = val,
                "executable" => s.executable = val,
                "mods_dir" => s.mods_dir = val,
                "overwrite_dir" => s.overwrite_dir = val,
                "instance_ini" => s.instance_ini = val,
                "theme" => s.theme = val,
                "language" => s.language = val,
                "nexus_username" => s.nexus_username = val,
                "nexus_api_key" => s.nexus_api_key = val,
                "preferred_agent" => s.preferred_agent = val,
                "show_download_details" => s.show_download_details = parse_bool_str(&val),
                "compact_download_list" => s.compact_download_list = parse_bool_str(&val),
                "collapse_separators_on_start" => {
                    s.collapse_separators_on_start = parse_bool_str(&val)
                }
                "show_unmanaged_mods" => s.show_unmanaged_mods = parse_bool_str(&val),
                "show_dirty_plugin_flags" => s.show_dirty_plugin_flags = parse_bool_str(&val),
                "download_speed_limit_kbps" => {
                    s.download_speed_limit_kbps = val.parse().unwrap_or(0)
                }
                "download_retry_count" => s.download_retry_count = val.parse().unwrap_or(3),
                "download_max_concurrent" => s.download_max_concurrent = val.parse().unwrap_or(2),
                _ => {}
            }
        }
        Ok(s)
    }

    /// 读取 `<root>/settings.toml`；不存在时返回默认设置。
    pub fn load(root: &Path) -> Result<Self, AppError> {
        let path = Self::path(root);
        match fs::read(&path) {
            Ok(bytes) => {
                let text = String::from_utf8(bytes)
                    .map_err(|_| AppError(format!("settings.toml 不是有效 UTF-8：{}", path.display())))?;
                Self::parse_str(&text)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(AppError(format!("读取 settings.toml 失败：{e}"))),
        }
    }

    /// 规范化 TOML 文本（保留与真实文件一致的注释头与字段顺序）。
    pub fn to_toml_string(&self) -> String {
        format!(
            "# MOSSC 管理器设置（由 MOSSC 生成；账号与密钥仅保存在本机，不写入实例配置）\n\
             version = {}\nprofile = {}\nexecutable = {}\nmods_dir = {}\noverwrite_dir = {}\ninstance_ini = {}\ntheme = {}\nlanguage = {}\nnexus_username = {}\nnexus_api_key = {}\npreferred_agent = {}\nshow_download_details = {}\ncompact_download_list = {}\ncollapse_separators_on_start = {}\nshow_unmanaged_mods = {}\nshow_dirty_plugin_flags = {}\ndownload_speed_limit_kbps = {}\ndownload_retry_count = {}\ndownload_max_concurrent = {}\nignored_warnings = {}\n",
            self.version,
            toml_quote(&self.profile),
            toml_quote(&self.executable),
            toml_quote(&self.mods_dir),
            toml_quote(&self.overwrite_dir),
            toml_quote(&self.instance_ini),
            toml_quote(if self.theme.trim().is_empty() { "blue" } else { &self.theme }),
            toml_quote(if self.language.trim().is_empty() { "auto" } else { &self.language }),
            toml_quote(&self.nexus_username),
            toml_quote(&self.nexus_api_key),
            toml_quote(&self.preferred_agent),
            self.show_download_details,
            self.compact_download_list,
            self.collapse_separators_on_start,
            self.show_unmanaged_mods,
            self.show_dirty_plugin_flags,
            self.download_speed_limit_kbps,
            self.download_retry_count,
            self.download_max_concurrent,
            toml_string_array(&self.ignored_warnings),
        )
    }

    /// 原子写回 `<root>/settings.toml`（内容相同跳过）。
    pub fn save(root: &Path, settings: &Self) -> Result<(), AppError> {
        fs::create_dir_all(root)
            .map_err(|e| AppError(format!("无法创建数据根目录 {}：{e}", root.display())))?;
        let path = Self::path(root);
        AtomicStore::save(&path, settings.to_toml_string().as_bytes())
            .map_err(|e| AppError(format!("写入 settings.toml 失败：{e}")))?;
        Ok(())
    }
}

fn parse_toml_string_array(raw: &str) -> Option<Vec<String>> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return None;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut out = Vec::new();
    let mut chars = inner.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if c.is_whitespace() || c == ',' {
            chars.next();
            continue;
        }
        if c != '"' && c != '\'' {
            return None;
        }
        let quote = c;
        chars.next();
        let mut escaped = false;
        let mut end = None;
        for (j, ch) in chars.by_ref() {
            if quote == '"' && escaped {
                escaped = false;
                continue;
            }
            if quote == '"' && ch == '\\' {
                escaped = true;
                continue;
            }
            if ch == quote {
                end = Some(j);
                break;
            }
        }
        let end = end?;
        let token = &inner[i..=end];
        out.push(parse_toml_string(token)?);
    }
    Some(out)
}

fn toml_string_array(values: &[String]) -> String {
    let mut out = String::from("[");
    for (i, value) in values.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&toml_quote(value));
    }
    out.push(']');
    out
}

fn parse_bool_str(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

fn parse_toml_string(raw: &str) -> Option<String> {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(c);
            }
        }
        Some(out)
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        Some(raw[1..raw.len() - 1].to_string())
    } else if !raw.is_empty() && !raw.starts_with('"') && !raw.starts_with('\'') {
        Some(raw.to_string())
    } else {
        None
    }
}

fn toml_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_layout_puts_settings_in_app_root_and_data_in_data_subfolder() {
        let base = std::env::temp_dir().join(format!(
            "mossc-settings-root-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let app_root = base.join("MOSSC");
        let data_root = app_root.join("data");
        fs::create_dir_all(&data_root).unwrap();
        fs::write(app_root.join("settings.toml"), "version = 1\n").unwrap();
        assert_eq!(settings_root_for_data_root(&data_root), app_root);
        // 没有信号表明是安装版 data 目录时（普通数据根恰好叫 data），仍与数据同目录。
        let plain = base.join("portable").join("data");
        fs::create_dir_all(&plain).unwrap();
        assert_eq!(settings_root_for_data_root(&plain), plain);
        // 自定义数据根保持原布局。
        let custom = base.join("MOSSC Mod");
        assert_eq!(settings_root_for_data_root(&custom), custom);
        // 安装版：设置文件统一与软件根同目录，数据根可独立选择。
        assert_eq!(settings_root_for(&data_root, Some(&app_root)), app_root);
        assert_eq!(settings_root_for(&custom, Some(&app_root)), app_root);
        fs::write(app_root.join("settings.toml"), "version = 1\n").unwrap();
        let external = base.join("MOSSC Mod");
        fs::create_dir_all(&external).unwrap();
        assert_eq!(settings_root_for(&external, Some(&app_root)), app_root);
        // 旧版外部数据根布局（软件根无设置、数据根有设置）继续读取数据根里的设置。
        let legacy_app = base.join("LegacyMOSSC");
        fs::create_dir_all(&legacy_app).unwrap();
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("settings.toml"), "version = 1\n").unwrap();
        assert_eq!(settings_root_for(&external, Some(&legacy_app)), external);
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn pick_data_root_finds_first_valid_directory() {
        let base = std::env::temp_dir().join(format!("mossc-root-test-{}", std::process::id()));
        let _ = mossc_vfs::remove_tree_fast(&base);
        let empty = base.join("empty");
        let with_settings = base.join("with_settings");
        let with_dirs = base.join("with_dirs");
        fs::create_dir_all(&empty).unwrap();
        fs::create_dir_all(&with_settings).unwrap();
        fs::create_dir_all(with_dirs.join("profiles")).unwrap();
        fs::create_dir_all(with_dirs.join("mods")).unwrap();
        fs::write(with_settings.join("settings.toml"), "version = 1\n").unwrap();
        assert!(!is_data_root(&empty));
        assert!(is_data_root(&with_settings));
        assert!(is_data_root(&with_dirs));
        assert_eq!(
            pick_data_root(&[empty.clone(), with_settings.clone(), with_dirs.clone()]),
            Some(with_settings.clone())
        );
        assert_eq!(
            pick_data_root(&[empty.clone(), with_dirs.clone()]),
            Some(with_dirs.clone())
        );
        assert_eq!(pick_data_root(&[empty.clone()]), None);
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn installed_data_root_requires_instance_and_falls_back_to_legacy() {
        let base = std::env::temp_dir().join(format!(
            "mossc-installed-root-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let app_root = base.join("MOSSC-P");
        let legacy = base.join("MOSSC Mod");
        fs::create_dir_all(&app_root).unwrap();
        // 开发构建场景：设置保存到软件根，但 <软件根>/data 只有缓存，没有 instance。
        fs::create_dir_all(app_root.join("data").join("cache")).unwrap();
        fs::write(app_root.join("settings.toml"), "version = 1\n").unwrap();
        fs::create_dir_all(legacy.join("profiles")).unwrap();
        fs::create_dir_all(legacy.join("mods")).unwrap();
        fs::create_dir_all(legacy.join("instance")).unwrap();
        assert_eq!(
            resolve_installed_data_root(&app_root, || Some(legacy.clone())),
            legacy
        );
        // 软件根自身若带有 instance（旧便携布局）也可直接作为数据根。
        fs::create_dir_all(app_root.join("instance")).unwrap();
        assert_eq!(
            resolve_installed_data_root(&app_root, || Some(legacy.clone())),
            app_root
        );
        // 正式安装版：<软件根>/data/instance 存在时优先使用安装版数据根。
        fs::create_dir_all(app_root.join("data").join("instance")).unwrap();
        assert_eq!(
            resolve_installed_data_root(&app_root, || Some(legacy.clone())),
            app_root.join("data")
        );
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn pick_data_root_excluding_skips_app_root_with_settings_file() {
        let base = std::env::temp_dir().join(format!(
            "mossc-root-exclude-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let app_root = base.join("MOSSC-P");
        let legacy = base.join("MOSSC Mod");
        fs::create_dir_all(app_root.join("data")).unwrap();
        fs::write(app_root.join("settings.toml"), "version = 1\n").unwrap();
        fs::create_dir_all(legacy.join("profiles")).unwrap();
        fs::create_dir_all(legacy.join("mods")).unwrap();
        fs::create_dir_all(legacy.join("instance")).unwrap();
        assert!(is_data_root(&app_root));
        assert_eq!(
            pick_data_root_excluding(&[app_root.clone(), legacy.clone()], Some(&app_root)),
            Some(legacy)
        );
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn parse_and_roundtrip_settings() {
        let text = "# comment\nversion = 1\nprofile = \"UK\"\nexecutable = \"Pandora\"\nmods_dir = \"\"\noverwrite_dir = \"D:\\\\x\\\\over\"\ninstance_ini = \"\"\n";
        let s = LauncherSettings::parse_str(text).unwrap();
        assert_eq!(s.version, 1);
        assert_eq!(s.profile, "UK");
        assert_eq!(s.executable, "Pandora");
        assert_eq!(s.mods_dir, "");
        assert_eq!(s.overwrite_dir, "D:\\x\\over");
        let again = LauncherSettings::parse_str(&s.to_toml_string()).unwrap();
        assert_eq!(s, again);
        assert!(LauncherSettings::parse_str("version = ").is_err());
    }

    #[test]
    fn parse_and_roundtrip_preferences_and_nexus_account() {
        let text = "version = 1\nprofile = \"UK\"\nmods_dir = \"M\"\noverwrite_dir = \"O\"\ninstance_ini = \"I\"\ntheme = \"dark\"\nlanguage = \"en-US\"\nnexus_username = \"alice\"\nnexus_api_key = \"key-123\"\npreferred_agent = \"app-doubao\"\n";
        let s = LauncherSettings::parse_str(text).unwrap();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.language, "en-US");
        assert_eq!(s.nexus_username, "alice");
        assert_eq!(s.nexus_api_key, "key-123");
        assert_eq!(s.preferred_agent, "app-doubao");
        let again = LauncherSettings::parse_str(&s.to_toml_string()).unwrap();
        assert_eq!(s, again);
    }

    #[test]
    fn ignored_warnings_array_roundtrips_with_escapes_and_unicode() {
        let mut s = LauncherSettings::default();
        s.ignored_warnings = vec![
            "health:MissingMaster:缺失 Master：\"Foo.esm\"".to_owned(),
            "other:插件排序异常：\\路径\\测试".to_owned(),
        ];
        let text = s.to_toml_string();
        let again = LauncherSettings::parse_str(&text).unwrap();
        assert_eq!(again.ignored_warnings, s.ignored_warnings);
        let empty = LauncherSettings::parse_str("version = 1\nignored_warnings = []\n").unwrap();
        assert!(empty.ignored_warnings.is_empty());
        assert!(LauncherSettings::parse_str("version = 1\nignored_warnings = [1, 2]\n").is_err());
    }

    #[test]
    fn legacy_logs_migrate_to_manager_root_and_keep_conflicting_old_logs() {
        let base = std::env::temp_dir().join(format!(
            "mossc-logs-migrate-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old_logs = base.join("data/logs");
        let new_logs = base.join("app/logs");
        fs::create_dir_all(old_logs.join("nested")).unwrap();
        fs::create_dir_all(&new_logs).unwrap();
        fs::write(old_logs.join("run.log"), b"legacy").unwrap();
        fs::write(old_logs.join("nested/detail.log"), b"nested").unwrap();
        fs::write(new_logs.join("run.log"), b"current").unwrap();
        migrate_legacy_logs(&old_logs, &new_logs);
        assert!(!old_logs.exists(), "旧数据目录 logs 迁移后应移除");
        assert_eq!(fs::read(new_logs.join("run.log")).unwrap(), b"current");
        assert_eq!(
            fs::read(new_logs.join("run.log-migrated-1")).unwrap(),
            b"legacy"
        );
        assert_eq!(
            fs::read(new_logs.join("nested/detail.log")).unwrap(),
            b"nested"
        );
        // 新目录与旧目录相同时不得改动。
        let same = base.join("same/logs");
        fs::create_dir_all(&same).unwrap();
        fs::write(same.join("keep.log"), b"keep").unwrap();
        migrate_legacy_logs(&same, &same);
        assert_eq!(fs::read(same.join("keep.log")).unwrap(), b"keep");
        let _ = mossc_vfs::remove_tree_fast(&base);
    }
}