//! 安装流程的核心实现（纯逻辑、可无头测试）：
//! 游戏自动发现与校验、数据目录校验、首次数据初始化、已有数据保护、负载解压、
//! 快捷方式与卸载登记、默认安装位置与数据根指针。

use std::collections::VecDeque;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use mossc_app::settings::migrate_legacy_logs;
use mossc_app::LauncherSettings;
use mossc_core::atomic::AtomicStore;
use mossc_core::instance::{
    normalize_windows_path_str, InstanceFile, INSTANCE_INI_FILE, LEGACY_INSTANCE_INI_FILE,
};
use mossc_core::modlist::ModList;
use mossc_core::plugin_list::LoadOrder;
use mossc_core::plugins::PluginsTxt;
use mossc_core::profile::ProfileSettingsFile;

use crate::i18n::t;
use crate::payload::{safe_relative_path, PayloadEntry};
use crate::trfmt;

pub const PRODUCT_NAME: &str = "MOSSC";
pub const PRODUCT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const NEXUS_API_PAGE: &str = "https://www.nexusmods.com/users/myaccount?tab=api";

/// 软件独立安装根目录名与默认数据根目录名。
pub const INSTALL_FOLDER_NAME: &str = PRODUCT_NAME;
pub const DATA_FOLDER_NAME: &str = "MOSSC Mod";

/// 创建不弹出控制台窗口的子进程命令（Windows 下对 reg.exe / powershell 等必需）。
pub fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[derive(Clone)]
pub struct GameCandidate {
    pub exe: PathBuf,
    pub root: PathBuf,
    pub source: String,
}

#[derive(Clone)]
pub struct InstallRequest {
    pub install_dir: PathBuf,
    pub data_dir: PathBuf,
    pub game_dir: PathBuf,
    pub preferred_agent: String,
    pub nexus_username: String,
    pub nexus_api_key: String,
    pub create_shortcuts: bool,
}

#[derive(Clone)]
pub struct InstallSummary {
    pub install_dir: PathBuf,
    pub data_dir: PathBuf,
    pub existing_data: bool,
    pub file_count: usize,
    pub shortcuts_created: bool,
}

/// 默认按当前用户安装，无需管理员权限。
pub fn default_install_dir() -> PathBuf {
    if let Some(base) = env_var_path("LOCALAPPDATA") {
        return base.join("Programs").join(PRODUCT_NAME);
    }
    if let Some(home) = env_var_path("USERPROFILE") {
        return home
            .join("AppData")
            .join("Local")
            .join("Programs")
            .join(PRODUCT_NAME);
    }
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("MOSSC")
}

/// 默认数据目录：优先沿用已有数据根指针，否则使用“文档\MOSSC Mod”。
pub fn default_data_dir() -> PathBuf {
    for key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = env_var_path(key) {
            let pointer = base.join(PRODUCT_NAME).join("data_root.txt");
            if let Ok(text) = fs::read_to_string(pointer) {
                if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                    let p = PathBuf::from(line.trim_matches('"'));
                    if !p.as_os_str().is_empty() {
                        return p;
                    }
                }
            }
        }
    }
    if let Some(home) = env_var_path("USERPROFILE") {
        let docs = home.join("Documents");
        if docs.is_dir() {
            return docs.join("MOSSC Mod");
        }
        return home.join("MOSSC Mod");
    }
    if let Some(base) = env_var_path("LOCALAPPDATA") {
        return base.join(PRODUCT_NAME).join("Data");
    }
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("MOSSC Mod")
}

fn env_var_path(key: &str) -> Option<PathBuf> {
    env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// 展开 `%VAR%` 并去掉首尾引号；不做目录创建。
pub fn expand_user_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim();
    let mut out = String::with_capacity(trimmed.len());
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(rel) = trimmed[i + 1..].find('%') {
                let end = i + 1 + rel;
                let name = &trimmed[i + 1..end];
                if !name.is_empty() {
                    if let Some(value) = env::var_os(name) {
                        out.push_str(&value.to_string_lossy());
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let ch = trimmed[i..].chars().next().unwrap_or('%');
        out.push(ch);
        i += ch.len_utf8();
    }
    PathBuf::from(out.trim())
}

fn absolute_clean(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn comparable(path: &Path) -> String {
    absolute_clean(path)
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
        .trim_end_matches('\\')
        .to_owned()
}

fn path_inside_or_equal(child: &Path, parent: &Path) -> bool {
    let c = comparable(child);
    let p = comparable(parent);
    c == p || c.starts_with(&(p + "\\"))
}

fn find_file_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let want = name.to_lowercase();
    let rd = fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        if entry.file_name().to_string_lossy().to_lowercase() == want {
            let p = entry.path();
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// 在给定目录集合中查找 SkyrimSE.exe（供测试复用）。
#[cfg(test)]
pub fn find_game_in_dirs(dirs: &[PathBuf], source: &str) -> Vec<GameCandidate> {
    let mut out: Vec<GameCandidate> = Vec::new();
    for dir in dirs {
        add_game_candidate(&mut out, dir, source);
    }
    out
}

fn add_game_candidate(out: &mut Vec<GameCandidate>, dir: &Path, source: &str) {
    let dir = absolute_clean(dir);
    if !dir.is_dir() {
        return;
    }
    let Some(exe) = find_file_ci(&dir, "SkyrimSE.exe") else {
        return;
    };
    let key = comparable(&dir);
    if out.iter().any(|c| comparable(&c.root) == key) {
        return;
    }
    out.push(GameCandidate {
        exe,
        root: dir,
        source: source.to_owned(),
    });
}

fn reg_query_values(key: &str, value: Option<&str>) -> Vec<String> {
    let mut cmd = hidden_command("reg");
    cmd.args(["query", key]);
    if let Some(v) = value {
        cmd.args(["/v", v]);
    } else {
        cmd.arg("/s");
    }
    let Ok(out) = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut values = Vec::new();
    for line in text.lines() {
        let Some((_, rest)) = line.split_once("REG_SZ") else {
            continue;
        };
        let val = rest.trim().trim_matches('"').trim();
        if !val.is_empty() {
            values.push(val.to_owned());
        }
    }
    values
}

fn steam_library_dirs() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for (key, value) in [
        ("HKCU\\Software\\Valve\\Steam", Some("SteamPath")),
        (
            "HKLM\\SOFTWARE\\WOW6432Node\\Valve\\Steam",
            Some("InstallPath"),
        ),
        ("HKLM\\SOFTWARE\\Valve\\Steam", Some("InstallPath")),
    ] {
        for v in reg_query_values(key, value) {
            roots.push(PathBuf::from(v.replace('/', "\\")));
        }
    }
    let mut libs: Vec<PathBuf> = Vec::new();
    for root in roots {
        let mut push = |p: PathBuf| {
            let k = comparable(&p);
            if !libs.iter().any(|q| comparable(q) == k) {
                libs.push(p);
            }
        };
        push(root.clone());
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(vdf) {
            for line in text.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("\"path\"") {
                    if let Some(first) = rest.find('"') {
                        let after = &rest[first + 1..];
                        if let Some(end) = after.find('"') {
                            let p = after[..end].replace("\\\\", "\\");
                            if !p.trim().is_empty() {
                                push(PathBuf::from(p));
                            }
                        }
                    }
                }
            }
        }
    }
    libs
}

fn epic_manifests() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Some(program_data) = env_var_path("ProgramData") else {
        return out;
    };
    let dir = program_data
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let lower = text.to_lowercase();
        if !lower.contains("skyrim") {
            continue;
        }
        if let Some(pos) = text.find("\"InstallLocation\"") {
            let after = &text[pos + "\"InstallLocation\"".len()..];
            if let Some(start_q) = after.find('"') {
                let rest = &after[start_q + 1..];
                if let Some(end_q) = rest.find('"') {
                    let raw = rest[..end_q].replace("\\\\", "\\");
                    if !raw.trim().is_empty() {
                        out.push(PathBuf::from(raw));
                    }
                }
            }
        }
    }
    out
}

fn looks_like_game_tree_dir(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n.starts_with('$') {
        return false;
    }
    matches!(n.as_str(), "game" | "games" | "gog games")
        || n.contains("skyrim")
        || n.contains("stockgame")
        || n.contains("stock game")
}

/// 在起始目录下有限深度查找游戏：只进入名称与游戏/库相关的子目录，避免扫描海量模组文件。
fn add_game_tree(
    out: &mut Vec<GameCandidate>,
    start: &Path,
    source: &str,
    max_depth: usize,
) {
    let start = absolute_clean(start);
    if !start.is_dir() {
        return;
    }
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((start, 0));
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        if !dir.is_dir() {
            continue;
        }
        visited += 1;
        if visited > 256 {
            break;
        }
        add_game_candidate(out, &dir, source);
        if depth >= max_depth {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if looks_like_game_tree_dir(&name) {
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
}

fn nearest_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut cur: Option<PathBuf> = Some(path.to_path_buf());
    for _ in 0..4 {
        let p = cur?;
        if p.is_dir() {
            return Some(p);
        }
        cur = p.parent().map(Path::to_path_buf);
    }
    None
}

fn add_config_game_path(dirs: &mut Vec<(PathBuf, &'static str)>, raw: &str) {
    let raw = raw.trim().trim_matches('"');
    if raw.is_empty() {
        return;
    }
    let p = PathBuf::from(raw.replace('/', "\\"));
    if p.is_dir() {
        dirs.push((p, t("已有 MOSSC 配置")));
    }
}

/// 从已有 MOSSC 数据根读取实例配置中的 gamePath，便于沿用旧配置时直接定位游戏。
fn game_paths_from_data_root(data_dir: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut dirs = Vec::new();
    if let Ok(settings) = LauncherSettings::load(data_dir) {
        let raw = PathBuf::from(&settings.instance_ini);
        let ini = if raw.is_absolute() {
            raw
        } else {
            data_dir.join(raw)
        };
        if let Ok(bytes) = fs::read(&ini) {
            if let Ok(inst) = InstanceFile::parse(&bytes) {
                if let Some(gp) = inst.config().game_path {
                    add_config_game_path(&mut dirs, &gp);
                }
            }
        }
    }
    let inst_root = data_dir.join("instance");
    if let Ok(rd) = fs::read_dir(&inst_root) {
        for entry in rd.flatten() {
            let dir = entry.path();
            let ini = [INSTANCE_INI_FILE, LEGACY_INSTANCE_INI_FILE]
                .into_iter()
                .map(|name| dir.join(name))
                .find(|path| path.is_file());
            let Some(ini) = ini else { continue };
            if let Ok(bytes) = fs::read(&ini) {
                if let Ok(inst) = InstanceFile::parse(&bytes) {
                    if let Some(gp) = inst.config().game_path {
                        add_config_game_path(&mut dirs, &gp);
                    }
                }
            }
        }
    }
    dirs
}

/// 在游戏目录及其父目录附近寻找已有的 `MOSSC Mod` 数据根（含 settings.toml 或档案/模组目录）。
pub fn detect_existing_data_root_near(game_root: &Path) -> Option<PathBuf> {
    let mut cur = Some(game_root);
    for _ in 0..5 {
        let dir = cur?;
        if is_existing_data_root(dir) {
            return Some(dir.to_path_buf());
        }
        for name in [DATA_FOLDER_NAME, "MOSSC_Mod", "MOSSC", "mossc mod"] {
            let p = dir.join(name);
            if is_existing_data_root(&p) {
                return Some(p);
            }
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for entry in rd.flatten() {
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if !is_dir {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("mossc") && is_existing_data_root(&entry.path()) {
                    return Some(entry.path());
                }
            }
        }
        cur = dir.parent();
    }
    None
}

/// 自动搜索 Steam / GOG / Epic / 注册表与常见目录中的《上古卷轴 5：特别版》。
pub fn detect_game_candidates() -> Vec<GameCandidate> {
    let mut out: Vec<GameCandidate> = Vec::new();
    let mut dirs: Vec<(PathBuf, &'static str)> = Vec::new();

    // 已有 MOSSC 数据配置中记录的 gamePath（若有）
    dirs.extend(game_paths_from_data_root(&default_data_dir()));

    // Steam 注册表与库配置
    for lib in steam_library_dirs() {
        let common = lib.join("steamapps").join("common");
        dirs.push((
            common.join("Skyrim Special Edition"),
            "Steam",
        ));
        if let Ok(rd) = fs::read_dir(&common) {
            for entry in rd.flatten() {
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if !is_dir {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("skyrim") {
                    dirs.push((entry.path(), t("Steam 库")));
                }
            }
        }
    }

    // Bethesda 注册表（路径可能失效或指向父目录，继续在邻近目录中查找）
    for key in [
        "HKLM\\SOFTWARE\\WOW6432Node\\Bethesda Softworks\\Skyrim Special Edition",
        "HKLM\\SOFTWARE\\Bethesda Softworks\\Skyrim Special Edition",
        "HKCU\\Software\\Bethesda Softworks\\Skyrim Special Edition",
    ] {
        for val in reg_query_values(key, None) {
            let p = PathBuf::from(val.replace('/', "\\"));
            if p.is_dir() {
                dirs.push((p.clone(), t("Bethesda 注册表")));
            }
            if let Some(base) = nearest_existing_ancestor(&p) {
                let depth = if p.is_dir() { 1 } else { 2 };
                add_game_tree(&mut out, &base, t("Bethesda 注册表附近"), depth);
            }
        }
    }

    // Epic 清单
    for p in epic_manifests() {
        dirs.push((p.clone(), "Epic Games"));
        if let Some(base) = nearest_existing_ancestor(&p) {
            add_game_tree(&mut out, &base, "Epic Games", 1);
        }
    }

    // 常见安装目录（不递归扫描整盘）
    let mut letters = Vec::new();
    for letter in 'C'..='Z' {
        let root = PathBuf::from(format!("{letter}:\\"));
        if root.is_dir() {
            letters.push(letter);
        }
    }
    let patterns: &[(&str, &str)] = &[
        ("SteamLibrary\\steamapps\\common\\Skyrim Special Edition", t("Steam 库")),
        ("Steam\\steamapps\\common\\Skyrim Special Edition", "Steam"),
        (
            "Program Files (x86)\\Steam\\steamapps\\common\\Skyrim Special Edition",
            "Steam",
        ),
        (
            "Games\\SteamLibrary\\steamapps\\common\\Skyrim Special Edition",
            t("Steam 库"),
        ),
        (
            "Games\\Steam\\steamapps\\common\\Skyrim Special Edition",
            "Steam",
        ),
        ("GOG Games\\Skyrim Anniversary Edition", "GOG"),
        ("GOG Games\\Skyrim Special Edition", "GOG"),
        ("Games\\GOG Games\\Skyrim Anniversary Edition", "GOG"),
        ("Games\\Skyrim Special Edition", t("常见安装目录")),
        ("Skyrim Special Edition", t("常见安装目录")),
    ];
    for letter in letters {
        let root = PathBuf::from(format!("{letter}:\\"));
        for (rel, source) in patterns {
            dirs.push((root.join(rel), source));
        }
        // 顶层名称像游戏目录的文件夹（如 X:\Games、X:\GAME），有限深度查找
        if let Ok(rd) = fs::read_dir(&root) {
            for entry in rd.flatten() {
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if !is_dir {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if looks_like_game_tree_dir(&name) {
                    add_game_tree(&mut out, &entry.path(), t("常见游戏目录"), 3);
                }
            }
        }
    }

    for (dir, source) in dirs {
        let before = out.len();
        add_game_candidate(&mut out, &dir, source);
        if out.len() == before && dir.is_dir() {
            add_game_tree(&mut out, &dir, source, 1);
        }
    }
    out
}

/// 校验游戏路径：接受 `SkyrimSE.exe` 或包含它的游戏根目录；返回（exe，游戏根目录）。
pub fn validate_game_path(raw: &str) -> Result<(PathBuf, PathBuf), String> {
    let p = expand_user_path(raw);
    if p.as_os_str().is_empty() {
        return Err(t("请选择或输入《上古卷轴 5：特别版》的游戏路径。").to_owned());
    }
    let p = absolute_clean(&p);
    if p.is_file() {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name == "skyrimse.exe" {
            let root = p
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| t("无法识别游戏根目录。").to_owned())?;
            return Ok((p, root));
        }
        return Err(t("请选择 SkyrimSE.exe，或包含它的游戏根目录。").to_owned());
    }
    if p.is_dir() {
        if let Some(exe) = find_file_ci(&p, "SkyrimSE.exe") {
            return Ok((exe, p));
        }
        return Err(
            t("所选文件夹中未找到 SkyrimSE.exe，请选择《上古卷轴 5：特别版》的游戏根目录。")
                .to_owned(),
        );
    }
    Err(trfmt!("路径不存在：{}", p.display()))
}

fn final_component_eq(path: &Path, name: &str) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
        .unwrap_or(false)
}

fn is_old_mossc_install_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if dir.join("mossc-ui.exe").is_file()
        || dir.join("tools").join("uninstall.exe").is_file()
        || dir.join("uninstall.exe").is_file()
    {
        return true;
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name == "mossc-ui.exe" || name == "uninstall.exe" {
                return true;
            }
        }
    }
    false
}

/// 安装位置自动落到独立的 `MOSSC` 根目录：若用户选的是上级文件夹则追加 `MOSSC`；
/// 若已经命名为 `MOSSC` 或已是旧安装目录则直接沿用。
fn install_root_candidate(p: &Path) -> PathBuf {
    if final_component_eq(p, INSTALL_FOLDER_NAME) || is_old_mossc_install_dir(p) {
        p.to_path_buf()
    } else {
        p.join(INSTALL_FOLDER_NAME)
    }
}

/// 预览安装根目录（不创建目录、不校验），用于界面提示与选择文件夹后回填。
pub fn resolve_install_dir(raw: &str) -> PathBuf {
    let p = expand_user_path(raw);
    if p.as_os_str().is_empty() || p.is_file() {
        return p;
    }
    let abs = absolute_clean(&p);
    if abs.parent().is_none() {
        return abs;
    }
    install_root_candidate(&abs)
}

/// 预览数据根目录（不创建目录、不校验）。
pub fn resolve_data_dir(raw: &str) -> PathBuf {
    let p = expand_user_path(raw);
    if p.as_os_str().is_empty() || p.is_file() {
        return p;
    }
    let abs = absolute_clean(&p);
    if abs.parent().is_none() {
        return abs;
    }
    abs
}

/// 校验软件安装位置：用户选择上级文件夹时自动解析到 `MOSSC` 独立根目录；
/// 根目录不能是磁盘根目录、不能与游戏目录重叠；已有目录必须是空的或旧 MOSSC 安装目录，
/// 避免误删用户文件。
pub fn validate_install_dir(raw: &str, game_root: &Path) -> Result<PathBuf, String> {
    let p = expand_user_path(raw);
    if p.as_os_str().is_empty() {
        return Err(t("请选择软件安装位置。").to_owned());
    }
    let p = absolute_clean(&p);
    if p.parent().is_none() {
        return Err(t("软件安装位置不能直接使用磁盘根目录，请选择其下的子文件夹。").to_owned());
    }
    if p.exists() && !p.is_dir() {
        return Err(t("软件安装位置不能是文件，请选择文件夹。").to_owned());
    }
    let actual = install_root_candidate(&p);
    if path_inside_or_equal(&actual, game_root) || path_inside_or_equal(game_root, &actual) {
        return Err(
            t("软件安装位置不能位于游戏目录内，也不能包含游戏目录，请另选文件夹。").to_owned(),
        );
    }
    if actual.exists() {
        if !actual.is_dir() {
            return Err(trfmt!(
                "无法创建独立安装根目录 {}：同名位置已是文件，请另选文件夹。",
                actual.display()
            ));
        }
        if let Ok(rd) = fs::read_dir(&actual) {
            let mut has_any = false;
            for _ in rd.flatten() {
                has_any = true;
                break;
            }
            if has_any && !is_old_mossc_install_dir(&actual) {
                return Err(trfmt!(
                    "独立安装根目录 {} 中已有其他文件，请选择其他位置或空的 MOSSC 文件夹。",
                    actual.display()
                ));
            }
        }
    }
    Ok(actual)
}

/// 校验数据存储位置：直接使用用户选择的文件夹作为独立数据根；
/// 不能位于软件安装目录或游戏目录内，也不能包含软件安装目录或游戏目录（避免互相嵌套），
/// 唯一例外是默认 `<安装根>/data` 数据目录。
pub fn validate_data_dir(raw: &str, install_dir: &Path, game_root: &Path) -> Result<PathBuf, String> {
    let p = expand_user_path(raw);
    if p.as_os_str().is_empty() {
        return Err(t("请选择游戏数据存储位置。").to_owned());
    }
    let p = absolute_clean(&p);
    if p.parent().is_none() {
        return Err(
            t("数据存储位置不能直接使用磁盘根目录，请选择其下的子文件夹。").to_owned(),
        );
    }
    if p.exists() && !p.is_dir() {
        return Err(t("数据存储位置不能是文件，请选择文件夹。").to_owned());
    }
    let install_abs = absolute_clean(install_dir);
    if comparable(&p) == comparable(&install_abs.join("data")) {
        if path_inside_or_equal(&p, game_root) || path_inside_or_equal(game_root, &p) {
            return Err(
                t("数据存储位置不能与游戏目录重叠，以保持游戏目录干净不被修改。").to_owned(),
            );
        }
        if p.exists() && !p.is_dir() {
            return Err(t("数据存储位置不能是文件，请选择文件夹。").to_owned());
        }
        if p.exists() {
            if let Ok(rd) = fs::read_dir(&p) {
                let has_any = rd.flatten().next().is_some();
                if has_any && !is_existing_data_root(&p) {
                    return Err(trfmt!(
                        "数据目录 {} 中已有其他文件，请选择其他安装位置或先清理该文件夹。",
                        p.display()
                    ));
                }
            }
        }
        return Ok(p);
    }
    let actual = p;
    if path_inside_or_equal(&actual, install_dir) {
        return Err(
            t("数据存储位置不能位于软件安装目录内（卸载程序会删除安装目录）。").to_owned(),
        );
    }
    if path_inside_or_equal(install_dir, &actual) {
        return Err(
            t("数据存储位置不能包含软件安装目录，请为两者选择互不重叠的文件夹。").to_owned(),
        );
    }
    if path_inside_or_equal(&actual, game_root) {
        return Err(t("数据存储位置不能位于游戏目录内，以保持游戏目录干净不被修改。").to_owned());
    }
    if path_inside_or_equal(game_root, &actual) {
        return Err(
            t("数据存储位置不能包含游戏目录，请选择与游戏目录互不重叠的文件夹。").to_owned(),
        );
    }
    if actual.exists() {
        if !actual.is_dir() {
            return Err(trfmt!(
                "无法创建独立数据根目录 {}：同名位置已是文件，请另选文件夹。",
                actual.display()
            ));
        }
        if let Ok(rd) = fs::read_dir(&actual) {
            let mut has_any = false;
            for _ in rd.flatten() {
                has_any = true;
                break;
            }
            if has_any && !is_existing_data_root(&actual) {
                return Err(trfmt!(
                    "独立数据根目录 {} 中已有其他文件，请选择其他位置或已有的 MOSSC 数据文件夹。",
                    actual.display()
                ));
            }
        }
    }
    Ok(actual)
}

/// 判断目录是否已有 MOSSC 数据（存在设置文件，或已有档案/模组目录）。
pub fn is_existing_data_root(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    dir.join("settings.toml").is_file()
        || (dir.join("profiles").is_dir() && dir.join("mods").is_dir())
        || (dir.join("instance").is_dir() && dir.join("profiles").is_dir())
}

fn write_empty_profile_files(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir.join("saves")).map_err(|e| trfmt!("创建档案 saves 目录失败：{}", e))?;
    fs::create_dir_all(dir.join("documents"))
        .map_err(|e| trfmt!("创建档案 documents 目录失败：{}", e))?;
    let mut pf = ProfileSettingsFile::empty();
    pf.set_general_bool("LocalSaves", true);
    pf.set_general_bool("LocalSettings", true);
    pf.set_general_bool("AutomaticArchiveInvalidation", true);
    AtomicStore::save(&dir.join("settings.ini"), &pf.to_bytes())
        .map_err(|e| trfmt!("写入配置档案 settings.ini 失败：{}", e))?;
    AtomicStore::save(&dir.join("modlist.txt"), &ModList::empty().to_bytes())
        .map_err(|e| trfmt!("写入 modlist.txt 失败：{}", e))?;
    AtomicStore::save(&dir.join("plugins.txt"), &PluginsTxt::empty().to_bytes())
        .map_err(|e| trfmt!("写入 plugins.txt 失败：{}", e))?;
    AtomicStore::save(&dir.join("loadorder.txt"), &LoadOrder::empty().to_bytes())
        .map_err(|e| trfmt!("写入 loadorder.txt 失败：{}", e))?;
    Ok(())
}

fn create_fresh_data_root(
    data_dir: &Path,
    settings_root: &Path,
    game_root: &Path,
    preferred_agent: &str,
    nexus_username: &str,
    nexus_api_key: &str,
) -> Result<(), String> {
    for sub in [
        "mods",
        "overwrite",
        "downloads",
        "cache",
        "profiles",
        "instance",
        "tool",
    ] {
        fs::create_dir_all(data_dir.join(sub))
            .map_err(|e| trfmt!("创建数据目录 {} 失败：{}", sub, e))?;
    }
    // 日志目录统一放在管理器根目录（软件安装根），数据根不创建 logs。
    fs::create_dir_all(settings_root.join("logs"))
        .map_err(|e| trfmt!("创建管理器日志目录失败：{}", e))?;
    write_empty_profile_files(&data_dir.join("profiles").join("Default"))?;

    let mut inst = InstanceFile::empty();
    inst.set_general_string("selected_profile", "Default")
        .map_err(|e| trfmt!("生成实例配置失败：{}", format!("{e:?}")))?;
    inst.set_general_string(
        "gamePath",
        &normalize_windows_path_str(&game_root.to_string_lossy()),
    )
    .map_err(|e| trfmt!("生成实例配置失败：{}", format!("{e:?}")))?;
    inst.set_setting_string(
        "base_directory",
        &normalize_windows_path_str(&data_dir.to_string_lossy()),
    )
    .map_err(|e| trfmt!("生成实例配置失败：{}", format!("{e:?}")))?;
    let instance_dir = data_dir.join("instance").join("Default");
    fs::create_dir_all(&instance_dir).map_err(|e| trfmt!("创建实例目录失败：{}", e))?;
    AtomicStore::save(&instance_dir.join(INSTANCE_INI_FILE), &inst.to_bytes())
        .map_err(|e| trfmt!("写入实例配置失败：{}", e))?;

    let mut settings = LauncherSettings::default();
    settings.profile = "Default".into();
    settings.instance_ini = format!("instance/Default/{INSTANCE_INI_FILE}");
    settings.preferred_agent = preferred_agent.trim().to_owned();
    settings.nexus_username = nexus_username.trim().to_owned();
    settings.nexus_api_key = nexus_api_key.trim().to_owned();
    // 安装版设置文件统一放在软件安装根目录，数据目录只保存用户数据。
    LauncherSettings::save(settings_root, &settings).map_err(|e| e.0)?;
    Ok(())
}

fn prepare_existing_data_root(
    data_dir: &Path,
    settings_root: &Path,
    preferred_agent: &str,
    nexus_username: &str,
    nexus_api_key: &str,
) -> Result<(), String> {
    let agent = preferred_agent.trim();
    let user = nexus_username.trim();
    let key = nexus_api_key.trim();

    // 若旧版把 settings.toml 放在数据目录里，迁到软件根目录并清理旧文件。
    let new_settings_path = LauncherSettings::path(settings_root);
    let old_settings_path = LauncherSettings::path(data_dir);
    let legacy_migrated = settings_root != data_dir
        && !new_settings_path.is_file()
        && old_settings_path.is_file();
    if legacy_migrated {
        let text = fs::read(&old_settings_path)
            .map_err(|e| trfmt!("读取旧版设置失败：{}", e))?;
        if let Err(e) = AtomicStore::save(&new_settings_path, &text) {
            return Err(trfmt!("迁移设置到软件根目录失败：{}", e));
        }
        let _ = fs::remove_file(&old_settings_path);
        let _ = fs::remove_file(AtomicStore::autosave_path(&old_settings_path));
    }

    // 日志统一迁到管理器根目录（软件安装根）的 logs，数据根不再保留 logs 文件夹。
    let logs_root = settings_root.join("logs");
    let _ = fs::create_dir_all(&logs_root);
    migrate_legacy_logs(&data_dir.join("logs"), &logs_root);

    if agent.is_empty() && user.is_empty() && key.is_empty() {
        return Ok(());
    }
    let mut settings = LauncherSettings::load(settings_root).map_err(|e| e.0)?;
    if !agent.is_empty() {
        settings.preferred_agent = agent.to_owned();
    }
    if !user.is_empty() {
        settings.nexus_username = user.to_owned();
    }
    if !key.is_empty() {
        settings.nexus_api_key = key.to_owned();
    }
    LauncherSettings::save(settings_root, &settings).map_err(|e| e.0)?;
    Ok(())
}

fn write_pointer_file_at(base: &Path, data_dir: &Path) -> Result<(), String> {
    let dir = base.join(PRODUCT_NAME);
    fs::create_dir_all(&dir).map_err(|e| trfmt!("无法创建数据根指针目录：{}", e))?;
    let text = format!("{}\n", data_dir.display());
    AtomicStore::save(&dir.join("data_root.txt"), text.as_bytes())
        .map_err(|e| trfmt!("无法写入数据根指针文件：{}", e))?;
    Ok(())
}

fn write_data_root_pointer(data_dir: &Path) -> Result<(), String> {
    for key in ["APPDATA", "LOCALAPPDATA"] {
        let Some(base) = env_var_path(key) else {
            continue;
        };
        return write_pointer_file_at(&base, data_dir);
    }
    Err(t("无法定位当前用户的配置目录（APPDATA / LOCALAPPDATA 均未设置）").to_owned())
}

fn extract_payload(
    entries: &[PayloadEntry],
    install_dir: &Path,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<usize, String> {
    fs::create_dir_all(install_dir)
        .map_err(|e| trfmt!("无法创建安装目录 {}：{}", install_dir.display(), e))?;
    let total = entries.len().max(1);
    for (i, entry) in entries.iter().enumerate() {
        let rel = safe_relative_path(&entry.name)?;
        let dest = install_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| trfmt!("无法创建子目录 {}：{}", parent.display(), e))?;
        }
        AtomicStore::save(&dest, &entry.data).map_err(|e| {
            trfmt!(
                "写入 {} 失败（如正在运行 MOSSC 或前缀管理器，请先关闭后重试）：{}",
                rel.display(),
                e
            )
        })?;
        on_progress((i + 1) as f32 / total as f32, &trfmt!("正在写入 {}", rel.display()));
    }
    Ok(entries.len())
}

fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn run_hidden_powershell(script: &str) -> bool {
    hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn create_shortcuts(install_dir: &Path) -> bool {
    let exe = install_dir.join("mossc-ui.exe");
    let script_template = r#"
$ErrorActionPreference = 'Stop'
$ws = New-Object -ComObject WScript.Shell
$exe = __EXE__
$work = __WORK__
foreach ($folder in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
  if ($folder -and (Test-Path -LiteralPath $folder)) {
    $lnk = Join-Path $folder 'MOSSC.lnk'
    $s = $ws.CreateShortcut($lnk)
    $s.TargetPath = $exe
    $s.WorkingDirectory = $work
    $s.IconLocation = ($exe + ',0')
    $s.Description = 'MOSSC - Skyrim Special Edition Mod Manager'
    $s.Save()
  }
}
"#;
    let script = script_template
        .replace("__EXE__", &ps_single_quote(&exe.to_string_lossy()))
        .replace("__WORK__", &ps_single_quote(&install_dir.to_string_lossy()));
    run_hidden_powershell(&script)
}

fn register_uninstall(install_dir: &Path) -> bool {
    let exe = install_dir.join("mossc-ui.exe");
    let uninstaller = install_dir.join("tools").join("uninstall.exe");
    let script_template = r#"
$ErrorActionPreference = 'Stop'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MOSSC'
New-Item -Path $key -Force | Out-Null
Set-ItemProperty -Path $key -Name DisplayName -Value 'MOSSC'
Set-ItemProperty -Path $key -Name Publisher -Value 'MOSSC Open Source'
Set-ItemProperty -Path $key -Name DisplayVersion -Value __VERSION__
Set-ItemProperty -Path $key -Name InstallLocation -Value __INSTALL__
Set-ItemProperty -Path $key -Name DisplayIcon -Value __ICON__
Set-ItemProperty -Path $key -Name UninstallString -Value __UNINSTALL__
Set-ItemProperty -Path $key -Name NoModify -Value 1 -Type DWord
Set-ItemProperty -Path $key -Name NoRepair -Value 1 -Type DWord
"#;
    let script = script_template
        .replace("__VERSION__", &ps_single_quote(PRODUCT_VERSION))
        .replace(
            "__INSTALL__",
            &ps_single_quote(&install_dir.to_string_lossy()),
        )
        .replace(
            "__ICON__",
            &ps_single_quote(&format!("{},0", exe.display())),
        )
        .replace(
            "__UNINSTALL__",
            &ps_single_quote(&format!("\"{}\"", uninstaller.display())),
        );
    run_hidden_powershell(&script)
}

/// 执行完整安装流程。`on_progress` 回调的进度范围为 0.0–1.0。
pub fn install_all(
    request: &InstallRequest,
    entries: &[PayloadEntry],
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<InstallSummary, String> {
    install_with_side_effects(request, entries, on_progress, true)
}

fn install_with_side_effects(
    request: &InstallRequest,
    entries: &[PayloadEntry],
    on_progress: &mut dyn FnMut(f32, &str),
    system_side_effects: bool,
) -> Result<InstallSummary, String> {
    let existing_data = is_existing_data_root(&request.data_dir);
    on_progress(0.02, t("正在准备安装目录…"));
    let file_count = extract_payload(entries, &request.install_dir, &mut |frac, msg| {
        on_progress(0.05 + frac * 0.55, msg);
    })?;
    // 安装根目录保留三个外部配置目录（主题 / 语言包 / 工具插件）。
    for sub in ["plugins", "languages", "themes"] {
        fs::create_dir_all(request.install_dir.join(sub))
            .map_err(|e| trfmt!("无法创建安装目录下的 {} 文件夹：{}", sub, e))?;
    }

    on_progress(0.64, t("正在准备游戏数据目录…"));
    fs::create_dir_all(&request.data_dir)
        .map_err(|e| trfmt!("无法创建数据存储位置 {}：{}", request.data_dir.display(), e))?;
    // 安装版设置文件统一放在软件安装根目录，数据目录只保存用户数据（mods/profiles 等）。
    let settings_root = request.install_dir.as_path();
    if existing_data {
        prepare_existing_data_root(
            &request.data_dir,
            settings_root,
            &request.preferred_agent,
            &request.nexus_username,
            &request.nexus_api_key,
        )?;
    } else {
        create_fresh_data_root(
            &request.data_dir,
            settings_root,
            &request.game_dir,
            &request.preferred_agent,
            &request.nexus_username,
            &request.nexus_api_key,
        )?;
    }

    if system_side_effects {
        on_progress(0.82, t("正在记录数据根位置…"));
        write_data_root_pointer(&request.data_dir)?;
        on_progress(0.9, t("正在创建快捷方式与卸载信息…"));
    }
    let shortcuts_created = system_side_effects
        && request.create_shortcuts
        && create_shortcuts(&request.install_dir);
    if system_side_effects {
        let _ = register_uninstall(&request.install_dir);
    }

    on_progress(1.0, t("安装完成"));
    Ok(InstallSummary {
        install_dir: request.install_dir.clone(),
        data_dir: request.data_dir.clone(),
        existing_data,
        file_count,
        shortcuts_created,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "mossc-installer-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_nested_game_near_stale_parent_and_detects_sibling_data_root() {
        let tmp = temp_dir("nested-game");
        let parent = tmp.join("Games");
        let game = parent.join("Skyrim Special Edition");
        let data_root = parent.join("MOSSC Mod");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("SkyrimSE.exe"), b"fake").unwrap();
        fs::create_dir_all(data_root.join("mods").join("Deep")).unwrap();
        fs::create_dir_all(data_root.join("profiles")).unwrap();
        fs::write(data_root.join("settings.toml"), b"").unwrap();
        // 模组目录里即使有同名文件，也不应被当成游戏（不进入非游戏目录）。
        fs::write(data_root.join("mods").join("Deep").join("SkyrimSE.exe"), b"fake").unwrap();

        let mut found = Vec::new();
        add_game_tree(&mut found, &parent, "测试", 2);
        assert_eq!(found.len(), 1);
        assert_eq!(comparable(&found[0].root), comparable(&game));

        let detected = detect_existing_data_root_near(&game).expect("应发现同级 MOSSC Mod 数据根");
        assert_eq!(comparable(&detected), comparable(&data_root));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validate_game_path_accepts_exe_and_root() {
        let tmp = temp_dir("game");
        let game = tmp.join("Skyrim Special Edition");
        fs::create_dir_all(&game).unwrap();
        let exe = game.join("SkyrimSE.exe");
        fs::write(&exe, b"fake").unwrap();

        let (got_exe, got_root) = validate_game_path(&exe.to_string_lossy()).unwrap();
        assert_eq!(comparable(&got_root), comparable(&game));
        assert_eq!(comparable(&got_exe), comparable(&exe));

        let (got_exe2, got_root2) = validate_game_path(&game.to_string_lossy()).unwrap();
        assert_eq!(comparable(&got_root2), comparable(&game));
        assert_eq!(comparable(&got_exe2), comparable(&exe));

        assert!(validate_game_path("").is_err());
        assert!(validate_game_path(&tmp.join("nope").to_string_lossy()).is_err());
        assert!(validate_game_path(&tmp.join("not-skyrim.exe").to_string_lossy()).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn find_game_in_dirs_rejects_unrelated_and_dedupes() {
        let tmp = temp_dir("find");
        let game = tmp.join("GameA");
        let other = tmp.join("Other");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(game.join("SkyrimSE.exe"), b"x").unwrap();
        fs::write(other.join("Other.exe"), b"x").unwrap();
        let dirs = vec![other.clone(), game.clone(), game.join(".")];
        let found = find_game_in_dirs(&dirs, "测试");
        assert_eq!(found.len(), 1);
        assert_eq!(comparable(&found[0].root), comparable(&game));
        assert_eq!(found[0].source, "测试");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validate_install_dir_rejects_unsafe_locations_and_allows_empty_or_old_install() {
        let tmp = temp_dir("install-dir");
        let game = tmp.join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("SkyrimSE.exe"), b"fake").unwrap();

        assert!(validate_install_dir("", &game).is_err());
        assert!(validate_install_dir("C:\\", &game).is_err());
        assert!(validate_install_dir(&game.join("sub").to_string_lossy(), &game).is_err());
        assert!(validate_install_dir(&game.to_string_lossy(), &game).is_err());
        let file = tmp.join("file.txt");
        fs::write(&file, b"x").unwrap();
        assert!(validate_install_dir(&file.to_string_lossy(), &game).is_err());

        // 手动选择上级文件夹时，自动落到独立的 MOSSC 根目录；已有其他文件的上级目录也可安全使用。
        let parent = tmp.join("apps");
        fs::create_dir_all(&parent).unwrap();
        fs::write(parent.join("other-app.txt"), b"keep").unwrap();
        let resolved_parent = validate_install_dir(&parent.to_string_lossy(), &game).unwrap();
        assert_eq!(comparable(&resolved_parent), comparable(&parent.join("MOSSC")));
        assert_eq!(
            comparable(&resolve_install_dir(&parent.to_string_lossy())),
            comparable(&parent.join("MOSSC"))
        );

        // 若目标 MOSSC 子目录已有其他文件，拒绝覆盖。
        let blocked_parent = tmp.join("blocked");
        fs::create_dir_all(blocked_parent.join("MOSSC")).unwrap();
        fs::write(blocked_parent.join("MOSSC").join("keep.txt"), b"keep").unwrap();
        assert!(validate_install_dir(&blocked_parent.to_string_lossy(), &game).is_err());

        let fresh = tmp.join("fresh");
        assert_eq!(
            comparable(&validate_install_dir(&fresh.to_string_lossy(), &game).unwrap()),
            comparable(&fresh.join("MOSSC"))
        );
        // 已命名为 MOSSC 的新目录直接沿用。
        let named = tmp.join("named").join("MOSSC");
        assert_eq!(
            comparable(&validate_install_dir(&named.to_string_lossy(), &game).unwrap()),
            comparable(&named)
        );
        let old = tmp.join("old");
        fs::create_dir_all(old.join("tools")).unwrap();
        fs::write(old.join("mossc-ui.exe"), b"MZ").unwrap();
        assert!(validate_install_dir(&old.to_string_lossy(), &game).is_ok());
        // 选择上级目录且其中已有旧 MOSSC 安装时，解析回旧安装根目录以便覆盖升级。
        let old_parent = tmp.join("upgrade-parent");
        let old_layout = old_parent.join("MOSSC");
        fs::create_dir_all(old_layout.join("tools")).unwrap();
        fs::write(old_layout.join("mossc-ui.exe"), b"MZ").unwrap();
        assert_eq!(
            comparable(&validate_install_dir(&old_parent.to_string_lossy(), &game).unwrap()),
            comparable(&old_layout)
        );

        // 数据位置直接使用用户选择的独立文件夹，不再自动追加子目录。
        let data_parent = tmp.join("docs");
        fs::create_dir_all(&data_parent).unwrap();
        let resolved_data = validate_data_dir(&data_parent.to_string_lossy(), &old, &game).unwrap();
        assert_eq!(
            comparable(&resolved_data),
            comparable(&data_parent)
        );
        assert_eq!(
            comparable(&resolve_data_dir(&data_parent.to_string_lossy())),
            comparable(&data_parent)
        );
        // 安装版的默认数据位置 `<安装根>/data` 允许使用；其他安装目录内部路径仍然拒绝。
        let fixed_data = validate_data_dir(&old.join("data").to_string_lossy(), &old, &game).unwrap();
        assert_eq!(comparable(&fixed_data), comparable(&old.join("data")));
        assert!(validate_data_dir(&old.join("other").to_string_lossy(), &old, &game).is_err());
        // 数据文件夹不能包含游戏目录。
        let game_parent = tmp.join("game-parent");
        fs::create_dir_all(game_parent.join("Skyrim")).unwrap();
        assert!(validate_data_dir(&game_parent.to_string_lossy(), &old, &game_parent.join("Skyrim")).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validate_data_dir_rejects_files_and_game_or_install_inside() {
        let tmp = temp_dir("data");
        let install = tmp.join("install");
        let game = tmp.join("game");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&game).unwrap();
        let file = tmp.join("a.txt");
        fs::write(&file, b"x").unwrap();
        let data = tmp.join("data");

        assert!(validate_data_dir("", &install, &game).is_err());
        assert!(validate_data_dir("C:\\", &install, &game).is_err());
        assert!(validate_data_dir(&file.to_string_lossy(), &install, &game).is_err());
        // 安装版默认数据根 `<安装根>/data` 放行；游戏目录和其他安装子目录仍拒绝。
        assert_eq!(
            comparable(&validate_data_dir(&install.join("data").to_string_lossy(), &install, &game).unwrap()),
            comparable(&install.join("data"))
        );
        assert!(validate_data_dir(&install.join("sub").to_string_lossy(), &install, &game).is_err());
        assert!(validate_data_dir(&game.join("data").to_string_lossy(), &install, &game).is_err());
        let ok = validate_data_dir(&data.to_string_lossy(), &install, &game).unwrap();
        assert_eq!(comparable(&ok), comparable(&data));
        let named = tmp.join("MOSSC Mod");
        assert_eq!(
            comparable(&validate_data_dir(&named.to_string_lossy(), &install, &game).unwrap()),
            comparable(&named)
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn fresh_data_root_is_ready_and_preserves_existing_data() {
        let tmp = temp_dir("seed");
        let game_dir = tmp.join("game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("SkyrimSE.exe"), b"fake").unwrap();
        fs::create_dir_all(game_dir.join("Data")).unwrap();
        fs::write(game_dir.join("Data").join("Skyrim.esm"), b"TES4").unwrap();
        // 模拟用户手动选择：安装位置选择上级目录自动创建 MOSSC，数据位置严格使用所选文件夹。
        let install_parent = tmp.join("install-parent");
        let data_parent = tmp.join("data-parent");
        let install_dir = validate_install_dir(&install_parent.to_string_lossy(), &game_dir).unwrap();
        let data_dir =
            validate_data_dir(&data_parent.to_string_lossy(), &install_dir, &game_dir).unwrap();
        assert!(install_dir.ends_with("MOSSC"));
        assert_eq!(comparable(&data_dir), comparable(&data_parent));

        let entries = vec![
            PayloadEntry {
                name: "mossc-ui.exe".into(),
                data: b"MZ-fake".to_vec(),
            },
            PayloadEntry {
                name: "tools/mossc-cli.exe".into(),
                data: b"CLI".to_vec(),
            },
        ];
        let request = InstallRequest {
            install_dir: install_dir.clone(),
            data_dir: data_dir.clone(),
            game_dir: game_dir.clone(),
            preferred_agent: "app-doubao".into(),
            nexus_username: "test-user".into(),
            nexus_api_key: "test-key".into(),
            create_shortcuts: false,
        };
        let mut last = 0.0f32;
        let summary = install_with_side_effects(&request, &entries, &mut |p, _| {
            assert!(p >= last);
            last = p;
        }, false)
        .unwrap();
        assert_eq!(summary.file_count, 2);
        assert!(!summary.existing_data);
        assert!(install_dir.join("mossc-ui.exe").is_file());
        assert!(install_dir.join("tools").join("mossc-cli.exe").is_file());
        for sub in ["plugins", "languages", "themes"] {
            assert!(install_dir.join(sub).is_dir(), "missing install {sub}");
        }
        for sub in ["mods", "profiles", "downloads", "overwrite", "cache", "instance", "tool"] {
            assert!(data_dir.join(sub).is_dir(), "missing data {sub}");
        }
        assert!(
            !data_dir.join("logs").exists(),
            "日志目录应位于管理器根目录，不应出现在数据根"
        );
        assert!(install_dir.join("logs").is_dir(), "安装根目录应创建 logs 目录");
        for sub in ["themes", "languages", "plugins"] {
            assert!(
                !data_dir.join(sub).exists(),
                "扩展目录 {sub} 只应位于安装根目录，不应出现在数据根"
            );
        }
        let settings = LauncherSettings::load(&install_dir).unwrap();
        assert_eq!(settings.profile, "Default");
        assert_eq!(settings.instance_ini, "instance/Default/MOSSC.ini");
        assert_eq!(settings.preferred_agent, "app-doubao");
        assert_eq!(settings.nexus_username, "test-user");
        assert_eq!(settings.nexus_api_key, "test-key");
        assert!(
            !data_dir.join("settings.toml").exists(),
            "安装版设置文件应放在软件安装根目录，数据根只保存用户数据"
        );

        let ini = fs::read(data_dir.join("instance/Default/MOSSC.ini")).unwrap();
        let inst = InstanceFile::parse(&ini).unwrap();
        let cfg = inst.config();
        assert_eq!(cfg.selected_profile.as_deref(), Some("Default"));
        assert_eq!(
            cfg.game_path.as_deref().map(|p| p.replace('\\', "/").to_lowercase()),
            Some(normalize_windows_path_str(&game_dir.to_string_lossy()).to_lowercase())
        );
        // 启动路径能正常打开（不触发 GUI / 网络）。
        assert!(mossc_app::AppService::open(&data_dir).is_ok());

        // 再次安装到已有数据根：不覆盖已有模组/档案/设置；只按输入更新指定偏好。
        let marker = data_dir.join("mods").join("KeepMe.txt");
        fs::write(&marker, b"keep").unwrap();
        let settings_before = fs::read(install_dir.join("settings.toml")).unwrap();
        let existing_req = InstallRequest {
            install_dir: install_dir.clone(),
            data_dir: data_dir.clone(),
            game_dir: game_dir.clone(),
            preferred_agent: String::new(),
            nexus_username: String::new(),
            nexus_api_key: String::new(),
            create_shortcuts: false,
        };
        let summary2 =
            install_with_side_effects(&existing_req, &entries, &mut |_, _| {}, false).unwrap();
        assert!(summary2.existing_data);
        assert_eq!(fs::read(&marker).unwrap(), b"keep");
        assert_eq!(fs::read(install_dir.join("settings.toml")).unwrap(), settings_before);

        // 已有数据时显式填写新账号才更新，不清空其他已有设置。
        let update_req = InstallRequest {
            nexus_username: "new-user".into(),
            nexus_api_key: String::new(),
            ..existing_req
        };
        install_with_side_effects(&update_req, &entries, &mut |_, _| {}, false).unwrap();
        let s2 = LauncherSettings::load(&install_dir).unwrap();
        assert_eq!(s2.nexus_username, "new-user");
        assert_eq!(s2.nexus_api_key, "test-key");

        // 数据根指针写入独立目录（不触碰真实用户配置）。
        let pointer_base = tmp.join("appdata");
        write_pointer_file_at(&pointer_base, &data_dir).unwrap();
        let pointer = fs::read_to_string(pointer_base.join("MOSSC").join("data_root.txt")).unwrap();
        assert_eq!(PathBuf::from(pointer.trim()), data_dir);

        let _ = fs::remove_dir_all(&tmp);
    }
}