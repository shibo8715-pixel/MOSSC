//! 可扩展包：外部主题（`.mossc-theme.toml`）、外部语言（`.mossc-lang.toml`）
//! 与工具插件（目录 + `plugin.toml`）的解析、校验、安装与扫描。
//!
//! 三类扩展只存在于软件本体安装根目录（`mossc-ui.exe` 同级的 `themes/`、
//! `languages/`、`plugins/`），不会写入或扫描数据根目录。
//!
//! 所有文件均为纯文本 TOML 子集；解析器不依赖额外 crate，规则与
//! `docs/EXTENSIONS.md` 中公开的格式规范保持一致。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

use mossc_core::atomic::AtomicStore;

use crate::model::{
    AppError, LanguagePackageInfo, ThemePackageInfo, ToolPluginInfo,
};

/// 主题文件可选的颜色 Token 名称（与 `mossc-ui` 的 `theme::palette` 一一对应）。
pub const THEME_COLOR_KEYS: &[&str] = &[
    "PANE",
    "SURFACE",
    "PANEL",
    "SURFACE_LOW",
    "BORDER",
    "SCRIM",
    "BORDER_SOFT",
    "TEXT",
    "MUTED",
    "HOVER",
    "SELECT_BG",
    "SELECT_BAR",
    "SELECT_STRONG",
    "GREEN_BG",
    "GREEN_BAR",
    "GREEN_HOVER",
    "GREEN_ACTIVE",
    "ORANGE_BG",
    "ORANGE_BAR",
    "OVERWRITE_BG",
    "OVERWRITE_MID",
    "OVERWRITE_GLOW",
    "OVERWRITE_DEEP",
    "OVERWRITE_SHINE",
    "OVERWRITE_BORDER",
    "CYAN_BG",
    "CYAN_BAR",
    "TERTIARY_BG",
    "TERTIARY_BAR",
    "DANGER",
    "DANGER_CONTAINER",
    "DANGER_HOVER",
    "DANGER_ACTIVE",
    "WARN",
    "WARN_CONTAINER",
    "WARN_HOVER",
    "WARN_ACTIVE",
    "THUMB_BG",
    "OUTLINE",
    "ON_PRIMARY",
    "ON_TINT",
    "ON_SELECT",
    "ACCENT_COLOR",
    "ACCENT_HOVER",
    "ACCENT_ACTIVE",
    "ACRYLIC_LEFT",
    "ACRYLIC_RIGHT",
    "ROW_LINE",
    "COL_GUIDE",
    "CANVAS_COLOR",
    "LOCK_SURFACE",
    "LOCK_TEXT",
    "LOCK_ACCENT",
];

/// 主题/插件根目录。
pub fn themes_dir(root: &Path) -> PathBuf {
    root.join("themes")
}

pub fn languages_dir(root: &Path) -> PathBuf {
    root.join("languages")
}

pub fn plugins_dir(root: &Path) -> PathBuf {
    root.join("plugins")
}

// ───────────────────────── 主题 ─────────────────────────

/// 扫描 `<软件安装根目录>/themes/*.toml`；非法文件忽略，按名称/ID 排序。
pub fn load_themes(root: &Path) -> Vec<ThemePackageInfo> {
    let dir = themes_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file()
            || !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let text = text.trim_start_matches('\u{feff}');
        if let Ok(info) = parse_theme_text(text, &path.to_string_lossy()) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// 解析并校验主题文本。
pub fn parse_theme_text(text: &str, file_path: &str) -> Result<ThemePackageInfo, AppError> {
    let doc = parse_document(text)?;
    let format = doc
        .top_int("format")
        .ok_or_else(|| AppError("主题文件缺少整数 format = 1".into()))?;
    if format != 1 {
        return Err(AppError(format!(
            "不支持的主题格式版本 {format}：当前仅支持 format = 1"
        )));
    }
    let id = doc
        .top_str("id")
        .ok_or_else(|| AppError("主题文件缺少 id".into()))?;
    validate_package_id(&id, "主题")?;
    let lower = id.to_ascii_lowercase();
    if matches!(lower.as_str(), "light" | "dark" | "blue" | "purple" | "red" | "green") {
        return Err(AppError(format!(
            "主题 id“{id}”为内置保留值，请改用其他 id（例如 my-theme）"
        )));
    }
    let name = doc
        .top_str("name")
        .ok_or_else(|| AppError("主题文件缺少 name".into()))?;
    validate_display_name(&name, "主题")?;
    let base = doc.top_str("base").unwrap_or_else(|| "dark".into());
    let base = match base.trim().to_ascii_lowercase().as_str() {
        "light" => "light",
        "dark" => "dark",
        other => {
            return Err(AppError(format!(
                "主题 base 只能是 light 或 dark，实际为“{other}”"
            )));
        }
    };
    let entries = doc.section("colors");
    if entries.is_empty() {
        return Err(AppError(
            "主题文件缺少 [colors] 颜色表（至少填写一个颜色 Token）".into(),
        ));
    }
    let mut colors = BTreeMap::new();
    for (key, value) in entries {
        if !THEME_COLOR_KEYS.contains(&key.as_str()) {
            return Err(AppError(format!(
                "未知的颜色 Token“{key}”：请对照 docs/EXTENSIONS.md 中的 Token 列表"
            )));
        }
        let Some(raw) = value.as_str() else {
            return Err(AppError(format!(
                "颜色 {key} 的值必须是带引号的十六进制颜色，例如 \"#3A6EA5\""
            )));
        };
        let color = parse_hex_color(&raw)
            .ok_or_else(|| AppError(format!("颜色 {key} 的值“{raw}”不是 #RRGGBB 格式")))?;
        if colors.insert(key.clone(), color).is_some() {
            return Err(AppError(format!("颜色 {key} 重复定义")));
        }
    }
    Ok(ThemePackageInfo {
        id,
        name,
        base: base.to_owned(),
        colors,
        file_path: file_path.to_owned(),
    })
}

/// 安装主题文件：校验后复制到 `<软件安装根目录>/themes/<id>.toml`（同 id 覆盖）。
pub fn install_theme_file(root: &Path, source: &Path) -> Result<ThemePackageInfo, AppError> {
    if !source.is_file() {
        return Err(AppError(format!("主题文件不存在：{}", source.display())));
    }
    let bytes = fs::read(source)
        .map_err(|e| AppError(format!("读取主题文件失败（{}）：{e}", source.display())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| AppError(format!("主题文件不是有效 UTF-8：{}", source.display())))?;
    let text = text.trim_start_matches('\u{feff}');
    let dir = themes_dir(root);
    let parsed = parse_theme_text(text, "")?;
    let dest = dir.join(format!("{}.toml", parsed.id));
    fs::create_dir_all(&dir)
        .map_err(|e| AppError(format!("无法创建主题目录 {}：{e}", dir.display())))?;
    AtomicStore::save(&dest, text.as_bytes())
        .map_err(|e| AppError(format!("写入主题文件失败：{e}")))?;
    let mut info = parsed;
    info.file_path = dest.to_string_lossy().to_string();
    Ok(info)
}

// ───────────────────────── 语言 ─────────────────────────

/// 扫描 `<软件安装根目录>/languages/*.toml`。
pub fn load_languages(root: &Path) -> Vec<LanguagePackageInfo> {
    let dir = languages_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file()
            || !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let text = text.trim_start_matches('\u{feff}');
        if let Ok(info) = parse_language_text(text, &path.to_string_lossy()) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// 解析并校验外部语言文本。
pub fn parse_language_text(
    text: &str,
    file_path: &str,
) -> Result<LanguagePackageInfo, AppError> {
    let doc = parse_document(text)?;
    let format = doc
        .top_int("format")
        .ok_or_else(|| AppError("语言文件缺少整数 format = 1".into()))?;
    if format != 1 {
        return Err(AppError(format!(
            "不支持的语言格式版本 {format}：当前仅支持 format = 1"
        )));
    }
    let id = doc
        .top_str("id")
        .ok_or_else(|| AppError("语言文件缺少 id".into()))?;
    validate_package_id(&id, "语言")?;
    let lower = id.to_ascii_lowercase().replace('_', "-");
    if lower == "zh-cn" || lower == "en-us" {
        return Err(AppError(format!(
            "语言 id“{id}”为内置保留值，请改用其他 id（例如 ja-JP-custom）"
        )));
    }
    let name = doc
        .top_str("name")
        .ok_or_else(|| AppError("语言文件缺少 name".into()))?;
    validate_display_name(&name, "语言")?;
    let base = doc.top_str("base").unwrap_or_else(|| "zh-CN".into());
    if !base.trim().eq_ignore_ascii_case("zh-cn") && !base.trim().is_empty() {
        return Err(AppError(format!(
            "语言包 base 目前仅支持 zh-CN（以中文原文为键），实际为“{base}”"
        )));
    }
    let entries = doc.section("strings");
    if entries.is_empty() {
        return Err(AppError(
            "语言文件缺少 [strings] 翻译表（至少填写一条“中文原文 = 译文”）".into(),
        ));
    }
    if entries.len() > 10_000 {
        return Err(AppError("语言文件 [strings] 条目过多（上限 10000 条）".into()));
    }
    let mut translations = BTreeMap::new();
    for (key, value) in entries {
        if key.is_empty() {
            return Err(AppError("语言文件 [strings] 存在空键".into()));
        }
        let Some(text) = value.as_str() else {
            return Err(AppError(format!(
                "语言条目“{key}”的值必须是带引号的字符串"
            )));
        };
        if text.chars().count() > 4000 {
            return Err(AppError(format!("语言条目“{key}”的译文过长")));
        }
        translations.insert(key, text);
    }
    Ok(LanguagePackageInfo {
        id,
        name,
        translations,
        file_path: file_path.to_owned(),
    })
}

/// 安装语言文件：校验后复制到 `<软件安装根目录>/languages/<id>.toml`（同 id 覆盖）。
pub fn install_language_file(
    root: &Path,
    source: &Path,
) -> Result<LanguagePackageInfo, AppError> {
    if !source.is_file() {
        return Err(AppError(format!("语言文件不存在：{}", source.display())));
    }
    let bytes = fs::read(source)
        .map_err(|e| AppError(format!("读取语言文件失败（{}）：{e}", source.display())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| AppError(format!("语言文件不是有效 UTF-8：{}", source.display())))?;
    let text = text.trim_start_matches('\u{feff}');
    let dir = languages_dir(root);
    let parsed = parse_language_text(text, "")?;
    let dest = dir.join(format!("{}.toml", parsed.id));
    fs::create_dir_all(&dir)
        .map_err(|e| AppError(format!("无法创建语言目录 {}：{e}", dir.display())))?;
    AtomicStore::save(&dest, text.as_bytes())
        .map_err(|e| AppError(format!("写入语言文件失败：{e}")))?;
    let mut info = parsed;
    info.file_path = dest.to_string_lossy().to_string();
    Ok(info)
}

/// 语言安装入口：支持单个 `.toml` 或包含语言文件的 `.zip` 压缩包。
pub fn install_language_package(
    root: &Path,
    source: &Path,
    work_base: &Path,
) -> Result<LanguagePackageInfo, AppError> {
    if is_zip_file(source) {
        let staging = make_ext_staging(work_base, "lang")?;
        let result = (|| {
            crate::install::extract_zip(source, &staging).map_err(AppError)?;
            let file = find_language_file(&staging)?;
            install_language_file(root, &file)
        })();
        let _ = mossc_vfs::remove_tree_fast(&staging);
        return result;
    }
    install_language_file(root, source)
}

fn is_zip_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

fn make_ext_staging(work_base: &Path, prefix: &str) -> Result<PathBuf, AppError> {
    crate::install::make_work_dir_in(work_base, &format!("ext-{prefix}")).map_err(AppError)
}

/// 在解压目录中寻找第一个合法的语言 TOML（最多 4 层，按路径排序保证可重复）。
fn find_language_file(root: &Path) -> Result<PathBuf, AppError> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), AppError> {
        if depth > 4 || out.len() >= 200 {
            return Ok(());
        }
        let rd = fs::read_dir(dir)
            .map_err(|e| AppError(format!("读取语言压缩包目录失败：{e}")))?;
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                walk(&path, depth + 1, out)?;
            } else if ft.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, 0, &mut files)?;
    let mut first_err: Option<AppError> = None;
    for path in files {
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(text) = String::from_utf8(bytes) else { continue };
        let text = text.trim_start_matches('\u{feff}');
        match parse_language_text(text, &path.to_string_lossy()) {
            Ok(_) => return Ok(path),
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| AppError("压缩包中没有找到语言 TOML 文件".into())))
}

// ───────────────────────── 工具插件 ─────────────────────────

/// 扫描 `<软件安装根目录>/plugins/<id>/plugin.toml`。
pub fn load_plugins(root: &Path) -> Vec<ToolPluginInfo> {
    let dir = plugins_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let pdir = entry.path();
        if !pdir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if let Ok(info) = parse_plugin_dir(&pdir) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// 解析软件本体根目录：`themes/`、`languages/`、`plugins/` 只位于此目录。
///
/// - 安装版 / 发布版以主程序 `mossc-ui.exe` 所在目录为准；
/// - 若从安装根 `tools/` 下的 `mossc-cli.exe` 调用，则上溯到安装根；
/// - 无头测试或其他辅助可执行程序没有主程序文件时，沿用传入的管理器目录，
///   避免把扩展写进编译输出目录。
pub fn resolve_app_root(manager_root: &Path) -> PathBuf {
    match std::env::current_exe() {
        Ok(exe) => app_root_from_exe(manager_root, &exe),
        Err(_) => manager_root.to_path_buf(),
    }
}

fn app_root_from_exe(manager_root: &Path, exe: &Path) -> PathBuf {
    let Some(dir) = exe.parent() else {
        return manager_root.to_path_buf();
    };
    let file_name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if file_name.eq_ignore_ascii_case("mossc-ui.exe") {
        return dir.to_path_buf();
    }
    if file_name.eq_ignore_ascii_case("mossc-cli.exe") {
        if dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("tools"))
        {
            if let Some(parent) = dir.parent() {
                return parent.to_path_buf();
            }
        }
        return dir.to_path_buf();
    }
    manager_root.to_path_buf()
}

fn parse_plugin_dir(dir: &Path) -> Result<ToolPluginInfo, AppError> {
    let manifest = dir.join("plugin.toml");
    if !manifest.is_file() {
        return Err(AppError("插件目录缺少 plugin.toml".into()));
    }
    let text = fs::read_to_string(&manifest)
        .map_err(|e| AppError(format!("读取 plugin.toml 失败：{e}")))?;
    parse_plugin_text(text.trim_start_matches('\u{feff}'), dir)
}

/// 解析并校验单个插件目录。
pub fn parse_plugin_text(text: &str, dir: &Path) -> Result<ToolPluginInfo, AppError> {
    let doc = parse_document(text)?;
    let format = doc
        .top_int("format")
        .ok_or_else(|| AppError("插件清单缺少整数 format = 1".into()))?;
    if format != 1 {
        return Err(AppError(format!(
            "不支持的插件格式版本 {format}：当前仅支持 format = 1"
        )));
    }
    let id = doc
        .top_str("id")
        .ok_or_else(|| AppError("插件清单缺少 id".into()))?;
    validate_package_id(&id, "插件")?;
    let name = doc
        .top_str("name")
        .ok_or_else(|| AppError("插件清单缺少 name".into()))?;
    validate_display_name(&name, "插件")?;
    if name.contains('/') || name.contains('\\') {
        return Err(AppError("插件 name 不能包含路径分隔符".into()));
    }
    let version = doc
        .top_str("version")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "0.0.0".into());
    let author = doc.top_str("author").unwrap_or_default();
    let description = doc.top_str("description").unwrap_or_default();
    let button = doc
        .top_str("button")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| name.clone());
    let runtime_raw = doc
        .top_str("runtime")
        .ok_or_else(|| AppError("插件清单缺少 runtime（python 或 native）".into()))?;
    let runtime = match runtime_raw.trim().to_ascii_lowercase().as_str() {
        "python" | "py" | "python3" => "python",
        "native" | "exe" | "executable" => "native",
        other => {
            return Err(AppError(format!(
                "不支持的插件 runtime“{other}”：可选 python 或 native"
            )));
        }
    };
    let entry = doc
        .top_str("entry")
        .ok_or_else(|| AppError("插件清单缺少 entry（入口文件）".into()))?;
    validate_relative_entry(&entry, runtime)?;
    let entry_path = dir.join(&entry);
    if !entry_path.is_file() {
        return Err(AppError(format!(
            "插件入口文件不存在：{}",
            entry_path.display()
        )));
    }
    let args = match doc.top.get("args") {
        None => Vec::new(),
        Some(TomlValue::Array(items)) => items.clone(),
        Some(TomlValue::Str(s)) if s.trim().is_empty() => Vec::new(),
        Some(TomlValue::Str(s)) => vec![s.clone()],
        Some(_) => return Err(AppError("插件 args 必须是字符串数组，例如 [\"--foo\"]".into())),
    };
    if args.len() > 32 || args.iter().any(|a| a.chars().count() > 1000) {
        return Err(AppError("插件 args 参数过多或过长".into()));
    }
    Ok(ToolPluginInfo {
        id,
        name,
        version,
        author,
        description,
        button,
        runtime: runtime.to_owned(),
        entry,
        args,
        dir: dir.to_string_lossy().to_string(),
    })
}

/// 安装插件（支持文件夹或 `.zip` 压缩包；压缩包会自动解压并识别根目录/单层子目录）。
pub fn install_plugin_folder(
    root: &Path,
    folder: &Path,
    work_base: &Path,
) -> Result<ToolPluginInfo, AppError> {
    if is_zip_file(folder) {
        let staging = make_ext_staging(work_base, "plugin")?;
        let result = (|| {
            crate::install::extract_zip(folder, &staging).map_err(AppError)?;
            let source = resolve_plugin_source(&staging)?;
            install_plugin_directory(root, &source)
        })();
        let _ = mossc_vfs::remove_tree_fast(&staging);
        return result;
    }
    if !folder.is_dir() {
        return Err(AppError(format!(
            "所选路径不是文件夹或 .zip 压缩包：{}",
            folder.display()
        )));
    }
    let source = resolve_plugin_source(folder)?;
    install_plugin_directory(root, &source)
}

fn install_plugin_directory(root: &Path, source: &Path) -> Result<ToolPluginInfo, AppError> {
    let info = parse_plugin_dir(source)?;
    if info.id != info.id.trim() {
        return Err(AppError("插件 id 不能包含首尾空白".into()));
    }
    let dest_root = plugins_dir(root);
    fs::create_dir_all(&dest_root)
        .map_err(|e| AppError(format!("无法创建插件目录 {}：{e}", dest_root.display())))?;
    let dest = dest_root.join(&info.id);
    if dest.exists() {
        mossc_vfs::remove_tree_fast(&dest)
            .map_err(|e| AppError(format!("替换旧插件目录失败：{e}")))?;
    }
    if let Err(e) = copy_dir_recursive(source, &dest) {
        let _ = mossc_vfs::remove_tree_fast(&dest);
        return Err(AppError(format!("写入插件目录失败：{e}")));
    }
    let mut installed = info;
    installed.dir = dest.to_string_lossy().to_string();
    Ok(installed)
}

/// 如果所选目录根没有 `plugin.toml`，但恰好含一个带 `plugin.toml` 的子目录，则使用该子目录。
fn resolve_plugin_source(folder: &Path) -> Result<PathBuf, AppError> {
    if folder.join("plugin.toml").is_file() {
        return Ok(folder.to_path_buf());
    }
    let mut candidates = Vec::new();
    if let Ok(rd) = fs::read_dir(folder) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("plugin.toml").is_file() {
                candidates.push(p);
            }
        }
    }
    match candidates.len() {
        1 => Ok(candidates.remove(0)),
        0 => Err(AppError(
            "所选文件夹中没有找到 plugin.toml（请选择插件根目录，或包含单个插件目录的文件夹）"
                .into(),
        )),
        _ => Err(AppError(
            "所选文件夹包含多个插件，请进入其中一个插件目录后重新选择".into(),
        )),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("插件目录不支持符号链接：{}", entry.path().display()),
            ));
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

// ───────────────────────── 公共校验 ─────────────────────────

fn validate_package_id(raw: &str, what: &str) -> Result<(), AppError> {
    if raw.trim() != raw || raw.is_empty() {
        return Err(AppError(format!("{what} id 不能为空或包含首尾空白")));
    }
    if raw.len() > 48 {
        return Err(AppError(format!("{what} id 过长（上限 48 字符）")));
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return Err(AppError(format!("{what} id 不能为空")));
    };
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return Err(AppError(format!(
            "{what} id 只能包含英文字母、数字、下划线和短横线，且以字母/数字/下划线开头"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(AppError(format!(
            "{what} id 只能包含英文字母、数字、下划线和短横线：{raw}"
        )));
    }
    Ok(())
}

fn validate_display_name(raw: &str, what: &str) -> Result<(), AppError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(AppError(format!("{what} name 不能为空")));
    }
    if name.chars().count() > 60 {
        return Err(AppError(format!("{what} name 过长（上限 60 字符）")));
    }
    let reserved = [
        "蓝色",
        "Blue",
        "紫色",
        "Purple",
        "红色",
        "Red",
        "绿色",
        "Green",
        "浅色",
        "Light",
        "深色",
        "Dark",
        "简体中文",
        "Simplified Chinese",
        "美式英语",
        "American English",
    ];
    if reserved.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(AppError(format!(
            "{what} name“{name}”与内置项重名，请换一个名称"
        )));
    }
    Ok(())
}

fn validate_relative_entry(entry: &str, runtime: &str) -> Result<(), AppError> {
    let p = Path::new(entry);
    if entry.trim().is_empty() || p.is_absolute() {
        return Err(AppError("插件 entry 必须是插件目录内的相对路径".into()));
    }
    for comp in p.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(AppError(format!(
                    "插件 entry 不合法（禁止 ..、根路径或盘符）：{entry}"
                )));
            }
        }
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if runtime == "python" && ext != "py" {
        return Err(AppError(
            "runtime = \"python\" 时 entry 必须是 .py 文件".into(),
        ));
    }
    if runtime == "native" && ext != "exe" {
        return Err(AppError(
            "runtime = \"native\" 时 entry 必须是编译好的 .exe 文件".into(),
        ));
    }
    Ok(())
}

fn parse_hex_color(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

// ───────────────────────── 轻量 TOML 子集解析 ─────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
enum TomlValue {
    Str(String),
    Int(i64),
    Array(Vec<String>),
}

impl TomlValue {
    fn as_str(&self) -> Option<String> {
        match self {
            TomlValue::Str(s) => Some(s.clone()),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct TomlDoc {
    top: HashMap<String, TomlValue>,
    sections: HashMap<String, Vec<(String, TomlValue)>>,
}

impl TomlDoc {
    fn top_str(&self, key: &str) -> Option<String> {
        self.top.get(key).and_then(TomlValue::as_str)
    }

    fn top_int(&self, key: &str) -> Option<i64> {
        match self.top.get(key) {
            Some(TomlValue::Int(n)) => Some(*n),
            _ => None,
        }
    }

    fn section(&self, name: &str) -> Vec<(String, TomlValue)> {
        self.sections.get(name).cloned().unwrap_or_default()
    }
}

fn parse_document(text: &str) -> Result<TomlDoc, AppError> {
    let mut doc = TomlDoc::default();
    let mut section: Option<String> = None;
    for (idx, raw) in text.lines().enumerate() {
        let lineno = idx + 1;
        let line = strip_inline_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.starts_with("[[") || line.len() < 3 {
                return Err(AppError(format!("第 {lineno} 行：不支持的表头格式“{line}”")));
            }
            let name = line[1..line.len() - 1].trim();
            if name.is_empty() {
                return Err(AppError(format!("第 {lineno} 行：表头不能为空")));
            }
            section = Some(name.to_owned());
            continue;
        }
        let Some((kraw, vraw)) = split_once_outside_quotes(line, '=') else {
            return Err(AppError(format!("第 {lineno} 行：缺少 '='")));
        };
        let key = parse_key(kraw.trim())
            .ok_or_else(|| AppError(format!("第 {lineno} 行：键名不合法“{}”", kraw.trim())))?;
        let value = parse_value(vraw.trim())
            .ok_or_else(|| AppError(format!("第 {lineno} 行：值不合法“{}”", vraw.trim())))?;
        match &section {
            None => {
                doc.top.insert(key, value);
            }
            Some(sec) => {
                doc.sections.entry(sec.clone()).or_default().push((key, value));
            }
        }
    }
    Ok(doc)
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '#' && !in_double && !in_single {
            return &line[..i];
        }
    }
    line
}

fn split_once_outside_quotes(line: &str, needle: char) -> Option<(&str, &str)> {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == needle && !in_double && !in_single {
            return Some((&line[..i], &line[i + ch.len_utf8()..]));
        }
    }
    None
}

fn parse_key(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('"') || raw.starts_with('\'') {
        parse_quoted(raw)
    } else {
        Some(raw.to_owned())
    }
}

fn parse_value(raw: &str) -> Option<TomlValue> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('"') || raw.starts_with('\'') {
        return parse_quoted(raw).map(TomlValue::Str);
    }
    if raw.starts_with('[') {
        if !raw.ends_with(']') {
            return None;
        }
        let inner = &raw[1..raw.len() - 1];
        let mut out = Vec::new();
        let mut rest = inner.trim();
        if rest.is_empty() {
            return Some(TomlValue::Array(out));
        }
        loop {
            rest = rest.trim_start();
            let (item, consumed) = parse_quoted_prefix(rest)?;
            out.push(item);
            rest = &rest[consumed..];
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if let Some(after) = rest.strip_prefix(',') {
                rest = after.trim_start();
                if rest.is_empty() {
                    break;
                }
            } else {
                return None;
            }
        }
        return Some(TomlValue::Array(out));
    }
    raw.parse::<i64>().ok().map(TomlValue::Int)
}

fn parse_quoted(raw: &str) -> Option<String> {
    let (value, consumed) = parse_quoted_prefix(raw)?;
    if consumed == raw.len() {
        Some(value)
    } else {
        None
    }
}

fn parse_quoted_prefix(raw: &str) -> Option<(String, usize)> {
    let mut chars = raw.char_indices();
    let (_, quote) = chars.next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (i, ch) in chars {
        if quote == '"' && escaped {
            escaped = false;
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            continue;
        }
        if quote == '"' && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            return Some((out, i + ch.len_utf8()));
        }
        out.push(ch);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mossc-ext-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn app_root_uses_install_dir_and_falls_back_for_test_binaries() {
        let data = Path::new("D:/Data/MOSSC Mod");
        let main_exe = Path::new("C:/Apps/MOSSC/mossc-ui.exe");
        assert_eq!(
            app_root_from_exe(data, main_exe),
            Path::new("C:/Apps/MOSSC").to_path_buf()
        );
        let cli_exe = Path::new("C:/Apps/MOSSC/tools/mossc-cli.exe");
        assert_eq!(
            app_root_from_exe(data, cli_exe),
            Path::new("C:/Apps/MOSSC").to_path_buf()
        );
        let flat_cli = Path::new("D:/Projects/MOSSC/target/release/mossc-cli.exe");
        assert_eq!(
            app_root_from_exe(data, flat_cli),
            Path::new("D:/Projects/MOSSC/target/release").to_path_buf()
        );
        let test_exe = Path::new("D:/Projects/MOSSC/target/debug/deps/mossc_app-abc.exe");
        assert_eq!(app_root_from_exe(data, test_exe), data.to_path_buf());
    }

    #[test]
    fn theme_parse_install_and_scan_roundtrip() {
        let root = temp_root("theme");
        let src = root.join("my.mossc-theme.toml");
        fs::write(
            &src,
            "format = 1\nid = \"ocean-night\"\nname = \"深海夜色\"\nbase = \"dark\"\n\n[colors]\nPANE = \"#0B1220\"\nACCENT_COLOR = \"#4FA3E3\"\n",
        )
        .unwrap();
        let info = install_theme_file(&root, &src).unwrap();
        assert_eq!(info.id, "ocean-night");
        assert_eq!(info.base, "dark");
        assert_eq!(info.colors.get("PANE"), Some(&0x0B1220));
        assert!(root.join("themes/ocean-night.toml").is_file());
        let loaded = load_themes(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "深海夜色");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn theme_rejects_reserved_id_unknown_token_and_bad_color() {
        let bad_id = "format = 1\nid = \"dark\"\nname = \"X\"\nbase = \"dark\"\n[colors]\nPANE = \"#000000\"\n";
        assert!(parse_theme_text(bad_id, "").unwrap_err().0.contains("内置保留"));
        let bad_key = "format = 1\nid = \"x\"\nname = \"X\"\nbase = \"dark\"\n[colors]\nNOPE = \"#000000\"\n";
        assert!(parse_theme_text(bad_key, "").unwrap_err().0.contains("未知的颜色"));
        let bad_color = "format = 1\nid = \"x\"\nname = \"X\"\nbase = \"dark\"\n[colors]\nPANE = \"#12\"\n";
        assert!(parse_theme_text(bad_color, "").unwrap_err().0.contains("#RRGGBB"));
    }

    #[test]
    fn language_parse_install_and_scan_roundtrip() {
        let root = temp_root("lang");
        let src = root.join("ja.mossc-lang.toml");
        fs::write(
            &src,
            "format = 1\nid = \"ja-custom\"\nname = \"日本語\"\nbase = \"zh-CN\"\n\n[strings]\n\"设置\" = \"設定\"\n\"主题\" = \"テーマ\"\n",
        )
        .unwrap();
        let info = install_language_file(&root, &src).unwrap();
        assert_eq!(info.id, "ja-custom");
        assert_eq!(info.translations.get("设置").map(String::as_str), Some("設定"));
        assert!(root.join("languages/ja-custom.toml").is_file());
        let loaded = load_languages(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "日本語");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn plugin_folder_install_and_scan_supports_python_and_native() {
        let root = temp_root("plugin");
        let py = root.join("src/py");
        fs::create_dir_all(&py).unwrap();
        fs::write(
            py.join("plugin.toml"),
            "format = 1\nid = \"py-tool\"\nname = \"Python 工具\"\nversion = \"1.2.0\"\nauthor = \"Tester\"\nbutton = \"Python 工具\"\nruntime = \"python\"\nentry = \"main.py\"\nargs = [\"--profile\", \"UK\"]\n",
        )
        .unwrap();
        fs::write(py.join("main.py"), "print('hi')\n").unwrap();
        let installed = install_plugin_folder(&root, &py, &root.join("downloads")).unwrap();
        assert_eq!(installed.id, "py-tool");
        assert_eq!(installed.args, vec!["--profile", "UK"]);
        assert!(root.join("plugins/py-tool/main.py").is_file());

        let native = root.join("src/native");
        fs::create_dir_all(&native).unwrap();
        fs::write(
            native.join("plugin.toml"),
            "format = 1\nid = \"native-tool\"\nname = \"Rust 工具\"\nruntime = \"native\"\nentry = \"tool.exe\"\n",
        )
        .unwrap();
        fs::write(native.join("tool.exe"), b"MZfake").unwrap();
        let installed = install_plugin_folder(&root, &native, &root.join("downloads")).unwrap();
        assert_eq!(installed.runtime, "native");
        let plugins = load_plugins(&root);
        assert_eq!(plugins.len(), 2);
        assert!(plugins.iter().any(|p| p.id == "py-tool"));
        assert!(plugins.iter().any(|p| p.id == "native-tool"));
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn prefix_manager_plugin_manifest_is_valid() {
        let root = temp_root("prefixplug");
        fs::write(root.join("prefix-manager.exe"), b"MZfake").unwrap();
        let manifest = include_str!("../../mossc-ui/src/bin/prefix_manager/plugin.toml");
        let info = parse_plugin_text(manifest, &root).unwrap();
        assert_eq!(info.id, "prefix-manager");
        assert_eq!(info.name, "Mod 前缀管理器");
        assert_eq!(info.button, "前缀管理");
        assert_eq!(info.runtime, "native");
        assert_eq!(info.entry, "prefix-manager.exe");
        assert!(info.args.is_empty());
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn plugin_rejects_entry_escape_and_wrong_runtime() {
        let root = temp_root("badplug");
        fs::write(root.join("main.py"), "print(1)").unwrap();
        let bad = "format = 1\nid = \"p\"\nname = \"P\"\nruntime = \"python\"\nentry = \"../evil.py\"\n";
        assert!(parse_plugin_text(bad, &root).unwrap_err().0.contains("不合法"));
        let wrong = "format = 1\nid = \"p\"\nname = \"P\"\nruntime = \"native\"\nentry = \"main.py\"\n";
        assert!(parse_plugin_text(wrong, &root).unwrap_err().0.contains(".exe"));
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}