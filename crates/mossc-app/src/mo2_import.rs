//! MO2 迁移导入逻辑：只读识别 MO2 便携版根目录（`mods` / `profiles` / `overwrite`
//! 与 `ModOrganizer.ini`），把原数据复制到 MOSSC 配置的数据目录下并适配为本软件布局，
//! 再基于当前实例配置模板生成新实例的 `MOSSC.ini`。
//!
//! 导入策略：**复制而非直接沿用**原 MO2 数据，原 MO2 目录全程只读不动；
//! 目标数据目录由服务层指定（数据根同级的 `mods/profiles/overwrite/...`）。

use std::fs;
use std::path::{Path, PathBuf};

use mossc_core::instance::{ExecutableEdit, ExecutableEntry, InstanceFile};
use mossc_core::modlist::ModList;
use mossc_core::plugin_list::LoadOrder;
use mossc_core::plugins::PluginsTxt;
use mossc_core::profile::ProfileSettingsFile;

/// 从 MO2 根目录识别出的导入信息（只读探测结果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mo2Source {
    /// 规范化后的 MO2 根目录。
    pub root: PathBuf,
    /// 全部配置档案名称（按名称排序）。
    pub profiles: Vec<String>,
    /// 导入后默认选中的档案：MO2 当前档案（若仍存在）→ Default → 第一个档案。
    pub selected_profile: String,
    /// MO2 配置的游戏根目录（仅当其目录真实存在时保留）。
    pub game_path: Option<String>,
    /// MO2 配置的游戏名称（用于 gameName）。
    pub game_name: Option<String>,
    /// MO2 `[customExecutables]` 白名单可执行项（binary 非空）。
    pub executables: Vec<ExecutableEntry>,
    /// 模组文件夹顶层子目录数量。
    pub mod_count: usize,
}

/// 在 `parent` 下查找名称忽略大小写匹配的子目录。
fn find_child_dir(parent: &Path, name: &str) -> Option<PathBuf> {
    let direct = parent.join(name);
    if direct.is_dir() {
        return Some(direct);
    }
    let rd = fs::read_dir(parent).ok()?;
    for entry in rd.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return Some(entry.path());
        }
    }
    None
}

/// 在 `parent` 下查找名称忽略大小写匹配的普通文件。
fn find_child_file(parent: &Path, name: &str) -> Option<PathBuf> {
    let direct = parent.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let rd = fs::read_dir(parent).ok()?;
    for entry in rd.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return Some(entry.path());
        }
    }
    None
}

/// 根据用户选择（MO2 根目录，或其下的 `mods` / `profiles` 子目录）推断 MO2 根目录。
pub fn resolve_root(selected: &Path) -> Result<PathBuf, String> {
    if !selected.is_dir() {
        return Err(format!("所选路径不是文件夹：{}", selected.display()));
    }
    // 用户可能直接点进了 mods 或 profiles：若上一级同时具备 mods 与 profiles，则取上一级。
    if let (Some(name), Some(parent)) = (
        selected.file_name().and_then(|n| n.to_str()),
        selected.parent(),
    ) {
        let lower = name.to_ascii_lowercase();
        if (lower == "mods" || lower == "profiles")
            && find_child_dir(parent, "mods").is_some()
            && find_child_dir(parent, "profiles").is_some()
        {
            return Ok(parent.to_path_buf());
        }
    }
    Ok(selected.to_path_buf())
}

/// 探测 MO2 目录（只读）：要求标准便携版布局（根目录下含 `mods` 与 `profiles`）。
pub fn inspect(selected: &Path) -> Result<Mo2Source, String> {
    let root = resolve_root(selected)?;
    let mods_dir = find_child_dir(&root, "mods").ok_or_else(|| {
        format!(
            "所选文件夹不是 MO2 根目录：未找到 mods 文件夹（应选择包含 mods、overwrite、downloads、profiles 和 webcache 文件夹的 MO2 数据根目录）：{}",
            root.display()
        )
    })?;
    let profiles_dir = find_child_dir(&root, "profiles").ok_or_else(|| {
        format!(
            "所选文件夹不是 MO2 根目录：未找到 profiles 文件夹：{}",
            root.display()
        )
    })?;
    let mut profiles: Vec<String> = fs::read_dir(&profiles_dir)
        .map_err(|e| format!("读取 MO2 profiles 目录失败：{e}"))?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    profiles.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    if profiles.is_empty() {
        return Err(format!(
            "MO2 profiles 目录中没有任何配置档案：{}",
            profiles_dir.display()
        ));
    }

    // ModOrganizer.ini 可选：解析失败或缺失时退回到安全的默认值。
    let cfg = find_child_file(&root, "ModOrganizer.ini")
        .and_then(|p| fs::read(p).ok())
        .and_then(|bytes| InstanceFile::parse(&bytes).ok())
        .map(|f| f.config());

    let selected_profile = cfg
        .as_ref()
        .and_then(|c| c.selected_profile.clone())
        .filter(|name| profiles.iter().any(|p| p == name))
        .or_else(|| {
            profiles
                .iter()
                .find(|p| p.eq_ignore_ascii_case("Default"))
                .cloned()
        })
        .unwrap_or_else(|| profiles[0].clone());
    let game_path = cfg
        .as_ref()
        .and_then(|c| c.game_path.clone())
        .filter(|p| Path::new(p).is_dir());
    let game_name = cfg
        .as_ref()
        .and_then(|c| c.game_name.clone())
        .filter(|n| !n.trim().is_empty());
    let executables = cfg
        .map(|c| {
            c.executables
                .into_iter()
                .filter(|e| !e.binary.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mod_count = fs::read_dir(&mods_dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    !n.starts_with('.') && !crate::prefix_core::is_separator_name(&n)
                })
                .count()
        })
        .unwrap_or(0);

    Ok(Mo2Source {
        root,
        profiles,
        selected_profile,
        game_path,
        game_name,
        executables,
        mod_count,
    })
}

/// 复制 MO2 数据到目标数据目录后的统计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mo2CopySummary {
    pub mod_count: usize,
    pub profile_count: usize,
    pub overwrite_copied: bool,
}

/// 递归复制目录内容（跳过符号链接，避免循环）；只读源目录。
fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建目标目录失败（{}）：{e}", dst.display()))?;
    let rd = fs::read_dir(src).map_err(|e| format!("读取目录失败（{}）：{e}", src.display()))?;
    for entry in rd.flatten() {
        let meta = match fs::symlink_metadata(entry.path()) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let from = entry.path();
        let to = dst.join(&name);
        if meta.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else if meta.is_file() {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("创建目标目录失败（{}）：{e}", parent.display()))?;
            }
            fs::copy(&from, &to).map_err(|e| {
                format!("复制文件失败（{} → {}）：{e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// 把 MO2 的 mods / profiles / overwrite / downloads / webcache 复制到 MOSSC 目标数据目录，
/// 并补齐本软件需要的标准目录与档案文件（downloads、cache、overwrite、tool、缺失的空排序文件与默认 settings.ini）。
/// 日志统一由管理器根目录维护，不在数据根创建 `logs`。
pub fn copy_mo2_data(source: &Mo2Source, dest_root: &Path) -> Result<Mo2CopySummary, String> {
    let src_mods = find_child_dir(&source.root, "mods")
        .ok_or_else(|| "源 MO2 目录缺少 mods 文件夹".to_owned())?;
    let src_profiles = find_child_dir(&source.root, "profiles")
        .ok_or_else(|| "源 MO2 目录缺少 profiles 文件夹".to_owned())?;
    for sub in ["mods", "profiles", "overwrite", "downloads", "cache", "tool"] {
        fs::create_dir_all(dest_root.join(sub))
            .map_err(|e| format!("创建目标数据目录失败（{sub}）：{e}"))?;
    }
    copy_dir_contents(&src_mods, &dest_root.join("mods"))?;
    let src_downloads = find_child_dir(&source.root, "downloads")
        .or_else(|| find_child_dir(&source.root, "download"));
    if let Some(src_dl) = src_downloads {
        copy_dir_contents(&src_dl, &dest_root.join("downloads"))?;
    }
    if let Some(src_webcache) = find_child_dir(&source.root, "webcache") {
        copy_dir_contents(&src_webcache, &dest_root.join("cache"))?;
    }
    for profile in &source.profiles {
        let from = src_profiles.join(profile);
        let to = dest_root.join("profiles").join(profile);
        copy_dir_contents(&from, &to)?;
        // 适配为 MOSSC 档案：补齐缺失的标准排序文件与默认设置文件。
        if !to.join("modlist.txt").is_file() {
            fs::write(to.join("modlist.txt"), ModList::empty().to_bytes())
                .map_err(|e| format!("写入档案 {profile} 的 modlist.txt 失败：{e}"))?;
        }
        if !to.join("plugins.txt").is_file() {
            fs::write(to.join("plugins.txt"), PluginsTxt::empty().to_bytes())
                .map_err(|e| format!("写入档案 {profile} 的 plugins.txt 失败：{e}"))?;
        }
        if !to.join("loadorder.txt").is_file() {
            fs::write(to.join("loadorder.txt"), LoadOrder::empty().to_bytes())
                .map_err(|e| format!("写入档案 {profile} 的 loadorder.txt 失败：{e}"))?;
        }
        if !to.join("settings.ini").is_file() {
            let mut pf = ProfileSettingsFile::empty();
            pf.set_general_bool("LocalSaves", true);
            pf.set_general_bool("LocalSettings", true);
            pf.set_general_bool("AutomaticArchiveInvalidation", true);
            fs::write(to.join("settings.ini"), pf.to_bytes())
                .map_err(|e| format!("写入档案 {profile} 的 settings.ini 失败：{e}"))?;
        }
    }
    let overwrite_copied = match find_child_dir(&source.root, "overwrite") {
        Some(src_ow) => {
            copy_dir_contents(&src_ow, &dest_root.join("overwrite"))?;
            true
        }
        None => false,
    };
    let mod_count = fs::read_dir(dest_root.join("mods"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    !n.starts_with('.') && !crate::prefix_core::is_separator_name(&n)
                })
                .count()
        })
        .unwrap_or(0);
    Ok(Mo2CopySummary {
        mod_count,
        profile_count: source.profiles.len(),
        overwrite_copied,
    })
}

/// 彻底迁移前校验待删除目录安全性：
/// - 原 MO2 根目录不能是磁盘根、当前管理根的数据目录祖先/子目录；
/// - 目标数据目录不能位于原 MO2 目录内部。
pub fn validate_thorough_delete(
    source_root: &Path,
    manager_root: &Path,
    dest_root: &Path,
) -> Result<(), String> {
    let norm = |p: &Path| {
        fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
    };
    let src = norm(source_root);
    let manager = norm(manager_root);
    let dest = norm(dest_root);
    if source_root.parent().is_none() {
        return Err("拒绝彻底迁移：原 MO2 目录是磁盘根目录".into());
    }
    if manager == src || manager.starts_with(&format!("{src}/")) || src.starts_with(&format!("{manager}/")) {
        return Err("拒绝彻底迁移：原 MO2 目录与当前软件数据目录重叠，无法安全删除".into());
    }
    if dest == src || dest.starts_with(&format!("{src}/")) {
        return Err("拒绝彻底迁移：目标数据目录位于原 MO2 目录内部".into());
    }
    Ok(())
}

/// 彻底迁移清理结果：返回被删除的原目录与清理警告（复制已完成时清理失败不撤销导入）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mo2CleanupReport {
    pub removed: Vec<PathBuf>,
    pub errors: Vec<String>,
}

/// C 盘游戏文档目录（`Documents/My Games/Skyrim Special Edition`）。
pub fn game_documents_game_dir(documents_dir: &Path) -> PathBuf {
    documents_dir
        .join("My Games")
        .join("Skyrim Special Edition")
}

/// C 盘游戏本地数据目录（`%LOCALAPPDATA%/Skyrim Special Edition`）。
pub fn game_local_appdata_game_dir(local_appdata_dir: &Path) -> PathBuf {
    local_appdata_dir.join("Skyrim Special Edition")
}

/// C 盘游戏数据复制统计。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mo2GameDataSummary {
    pub config_count: usize,
    pub saves_copied: bool,
    pub localdata_copied: bool,
}

/// 把 C 盘游戏实例数据复制进导入实例：
/// - `Skyrim.ini / SkyrimPrefs.ini / SkyrimCustom.ini` → 实例 `game-config/`；
/// - `Saves/` → 当前档案 `saves/`；
/// - My Games 下其余文件与目录 → 当前档案 `documents/`；
/// - `%LOCALAPPDATA%/Skyrim Special Edition` → 当前档案 `localdata/`。
/// 源目录不存在或缺失时跳过，不报错；全程只读源目录。
pub fn copy_c_drive_game_data(
    documents_dir: &Path,
    local_appdata_dir: &Path,
    game_config_dir: &Path,
    profile_dir: &Path,
) -> Result<Mo2GameDataSummary, String> {
    let mut summary = Mo2GameDataSummary::default();
    let docs = game_documents_game_dir(documents_dir);
    if docs.is_dir() {
        fs::create_dir_all(game_config_dir)
            .map_err(|e| format!("创建实例 game-config 目录失败：{e}"))?;
        for name in ["Skyrim.ini", "SkyrimPrefs.ini", "SkyrimCustom.ini"] {
            if let Some(src) = find_child_file(&docs, name) {
                let dst = game_config_dir.join(name);
                fs::copy(&src, &dst).map_err(|e| {
                    format!(
                        "复制游戏配置失败（{} → {}）：{e}",
                        src.display(),
                        dst.display()
                    )
                })?;
                summary.config_count += 1;
            }
        }
        if let Some(src_saves) = find_child_dir(&docs, "Saves") {
            copy_dir_contents(&src_saves, &profile_dir.join("saves"))?;
            summary.saves_copied = true;
        }
        if let Ok(rd) = fs::read_dir(&docs) {
            for entry in rd.flatten() {
                let meta = match fs::symlink_metadata(entry.path()) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let name = entry.file_name();
                let lower = name.to_string_lossy().to_ascii_lowercase();
                if lower == "saves"
                    || lower == "skyrim.ini"
                    || lower == "skyrimprefs.ini"
                    || lower == "skyrimcustom.ini"
                {
                    continue;
                }
                let dst = profile_dir.join("documents").join(&name);
                if meta.is_dir() {
                    copy_dir_contents(&entry.path(), &dst)?;
                } else if meta.is_file() {
                    if let Some(parent) = dst.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("创建档案 documents 目录失败：{e}"))?;
                    }
                    fs::copy(entry.path(), &dst).map_err(|e| {
                        format!(
                            "复制游戏文档失败（{} → {}）：{e}",
                            entry.path().display(),
                            dst.display()
                        )
                    })?;
                }
            }
        }
    }
    let local = game_local_appdata_game_dir(local_appdata_dir);
    if local.is_dir() {
        copy_dir_contents(&local, &profile_dir.join("localdata"))?;
        summary.localdata_copied = true;
    }
    Ok(summary)
}

/// 彻底导入成功后删除原 MO2 目录与 C 盘已复制的游戏数据目录（My Games 游戏目录与
/// LocalAppData 游戏目录）；清理失败只记录警告，不撤销已完成的复制导入。
pub fn cleanup_thorough_sources(
    source_root: &Path,
    documents_dir: &Path,
    local_appdata_dir: &Path,
) -> Mo2CleanupReport {
    let mut report = Mo2CleanupReport::default();
    if source_root.is_dir() {
        match mossc_vfs::remove_tree_fast(source_root) {
            Ok(()) => report.removed.push(source_root.to_path_buf()),
            Err(e) => report.errors.push(format!(
                "删除原 MO2 目录失败（{}）：{e}",
                source_root.display()
            )),
        }
    }
    for dir in [
        game_documents_game_dir(documents_dir),
        game_local_appdata_game_dir(local_appdata_dir),
    ] {
        if dir.is_dir() {
            match mossc_vfs::remove_tree_fast(&dir) {
                Ok(()) => report.removed.push(dir),
                Err(e) => report.errors.push(format!(
                    "删除 C 盘游戏数据失败（{}）：{e}",
                    dir.display()
                )),
            }
        }
    }
    report
}

/// 在已有实例名集合中为新导入的 MO2 实例生成唯一名称：
/// `MO2-<源目录名>`；重名时依次追加 `-2`、`-3`…（忽略大小写比较）。
pub fn unique_instance_name(source_root: &Path, existing: &[String]) -> String {
    let dir_name = source_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("MO2");
    let sanitized: String = dir_name
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .take(40)
        .collect();
    let mut base = format!("MO2-{}", sanitized.trim().trim_end_matches(['.', ' ']));
    if sanitized.trim().is_empty() {
        base = "MO2 导入".to_owned();
    }
    if !existing.iter().any(|n| n.eq_ignore_ascii_case(&base)) {
        return base;
    }
    let mut seq = 2u32;
    loop {
        let candidate = format!("{base}-{seq}");
        if !existing.iter().any(|n| n.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
        seq += 1;
    }
}

/// 基于当前实例配置模板生成导入实例的 `MOSSC.ini` 字节：
/// - 保留模板原有节与未知键结构；
/// - 写入 `selected_profile` / `gamePath` / `gameName` 与 `base_directory`（指向复制后的目标数据目录）；
/// - 把 MO2 的自定义可执行程序（与模板不重复者）追加到 `[customExecutables]`。
pub fn build_instance_ini(
    template: &InstanceFile,
    source: &Mo2Source,
    profile: &str,
    game_path: &str,
    data_root_display: &str,
) -> Result<Vec<u8>, String> {
    let mut inst = template.clone();
    inst.set_general_string("selected_profile", profile)
        .map_err(|e| format!("写入实例配置失败：{e}"))?;
    inst.set_general_string("gamePath", game_path)
        .map_err(|e| format!("写入实例配置失败：{e}"))?;
    if let Some(name) = &source.game_name {
        inst.set_general_string("gameName", name)
            .map_err(|e| format!("写入实例配置失败：{e}"))?;
    }
    inst.set_setting_string("base_directory", data_root_display)
        .map_err(|e| format!("写入实例配置失败：{e}"))?;
    inst.clear_setting_string("mods_directory")
        .map_err(|e| format!("写入实例配置失败：{e}"))?;
    inst.clear_setting_string("overwrite_directory")
        .map_err(|e| format!("写入实例配置失败：{e}"))?;
    let existing = template.config().executables;
    for (i, exe) in source.executables.iter().enumerate() {
        if existing.iter().any(|e| {
            e.title.eq_ignore_ascii_case(&exe.title) && e.binary.eq_ignore_ascii_case(&exe.binary)
        }) {
            continue;
        }
        let title = if exe.title.trim().is_empty() {
            format!("MO2 程序 {}", i + 1)
        } else {
            exe.title.clone()
        };
        let edit = ExecutableEdit::new(&title, &exe.binary, &exe.arguments, &exe.working_directory);
        inst.add_executable(&edit)
            .map_err(|e| format!("写入 MO2 可执行程序失败：{e}"))?;
    }
    Ok(inst.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mossc_core::instance::normalize_windows_path_str;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mossc-mo2-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_portable_mo2(root: &Path, game_dir: &Path) {
        fs::create_dir_all(root.join("mods/SkyUI")).unwrap();
        fs::create_dir_all(root.join("mods/Pack")).unwrap();
        fs::create_dir_all(root.join("profiles/Default")).unwrap();
        fs::create_dir_all(root.join("profiles/MyList")).unwrap();
        fs::write(
            root.join("profiles/MyList/modlist.txt"),
            "+SkyUI\n-Pack\n",
        )
        .unwrap();
        fs::write(root.join("profiles/MyList/plugins.txt"), "*SkyUI.esp\n").unwrap();
        fs::write(root.join("profiles/MyList/loadorder.txt"), "Skyrim.esm\nSkyUI.esp\n").unwrap();
        fs::create_dir_all(game_dir).unwrap();
        let game_fwd = normalize_windows_path_str(&game_dir.to_string_lossy());
        fs::write(
            root.join("ModOrganizer.ini"),
            format!(
                "[General]\r\ngameName=Skyrim Special Edition\r\nselected_profile=@ByteArray(MyList)\r\ngamePath=@ByteArray({})\r\n\r\n[customExecutables]\r\nsize=1\r\n1\\title=SKSE\r\n1\\binary={}/skse64_loader.exe\r\n1\\arguments=\r\n1\\workingDirectory={}\r\n",
                game_fwd.replace('/', "\\\\"),
                game_fwd,
                game_fwd
            ),
        )
        .unwrap();
    }

    #[test]
    fn inspect_reads_profiles_selection_game_path_and_executables() {
        let base = temp_dir("inspect");
        let root = base.join("MO2");
        let game = base.join("Game");
        make_portable_mo2(&root, &game);
        let src = inspect(&root).unwrap();
        assert_eq!(src.root, root);
        assert_eq!(src.profiles, vec!["Default".to_owned(), "MyList".to_owned()]);
        assert_eq!(src.selected_profile, "MyList");
        assert_eq!(
            src.game_path.as_deref(),
            Some(normalize_windows_path_str(&game.to_string_lossy()).as_str())
        );
        assert_eq!(src.game_name.as_deref(), Some("Skyrim Special Edition"));
        assert_eq!(src.mod_count, 2);
        assert_eq!(src.executables.len(), 1);
        assert_eq!(src.executables[0].title, "SKSE");
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn selecting_mods_or_profiles_subfolder_resolves_to_root() {
        let base = temp_dir("subdir");
        let root = base.join("MO2");
        let game = base.join("Game");
        make_portable_mo2(&root, &game);
        assert_eq!(resolve_root(&root.join("mods")).unwrap(), root);
        assert_eq!(resolve_root(&root.join("profiles")).unwrap(), root);
        assert_eq!(inspect(&root.join("mods")).unwrap().root, root);
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn non_mo2_folder_is_rejected_with_clear_message() {
        let base = temp_dir("reject");
        let err = inspect(&base).unwrap_err();
        assert!(err.contains("不是 MO2 根目录"), "{err}");
        assert!(err.contains("mods"), "{err}");
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn empty_profiles_dir_is_rejected() {
        let base = temp_dir("empty-profiles");
        fs::create_dir_all(base.join("mods")).unwrap();
        fs::create_dir_all(base.join("profiles")).unwrap();
        let err = inspect(&base).unwrap_err();
        assert!(err.contains("没有任何配置档案"), "{err}");
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn missing_ini_falls_back_to_default_profile_and_no_game_path() {
        let base = temp_dir("no-ini");
        fs::create_dir_all(base.join("mods")).unwrap();
        fs::create_dir_all(base.join("profiles/Default")).unwrap();
        fs::create_dir_all(base.join("profiles/Other")).unwrap();
        let src = inspect(&base).unwrap();
        assert_eq!(src.selected_profile, "Default");
        assert_eq!(src.game_path, None);
        assert_eq!(src.game_name, None);
        assert!(src.executables.is_empty());
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn build_instance_ini_writes_root_profile_game_and_appends_executables() {
        let base = temp_dir("build");
        let root = base.join("MO2");
        let game = base.join("Game");
        make_portable_mo2(&root, &game);
        let src = inspect(&root).unwrap();
        let game_fwd = normalize_windows_path_str(&game.to_string_lossy());
        let template = InstanceFile::from_str(
            "[General]\r\ngameName=Skyrim Special Edition\r\nselected_profile=Default\r\ngamePath=C:/old\r\nversion=2.5.2\r\n\r\n[Settings]\r\nbase_directory=C:/old-data\r\nlanguage=zh_CN\r\n\r\n[customExecutables]\r\nsize=1\r\n1\\title=SKSE\r\n1\\binary=C:/old/skse64_loader.exe\r\n1\\arguments=\r\n1\\workingDirectory=C:/old\r\n",
        );
        let bytes = build_instance_ini(
            &template,
            &src,
            "MyList",
            &game_fwd,
            "D:/MOSSC/data/instances/MO2-MO2",
        )
        .unwrap();
        let parsed = InstanceFile::parse(&bytes).unwrap();
        let cfg = parsed.config();
        assert_eq!(cfg.selected_profile.as_deref(), Some("MyList"));
        assert_eq!(cfg.game_path.as_deref(), Some(game_fwd.as_str()));
        assert_eq!(
            cfg.base_directory.as_deref(),
            Some("D:/MOSSC/data/instances/MO2-MO2")
        );
        assert_eq!(cfg.game_name.as_deref(), Some("Skyrim Special Edition"));
        // 模板自带的 1 号 SKSE（不同 binary）保留；MO2 的 SKSE 追加为 2 号。
        assert_eq!(cfg.executables.len(), 2);
        assert_eq!(cfg.executable(1).unwrap().binary, "C:/old/skse64_loader.exe");
        let e2 = cfg.executable(2).unwrap();
        assert_eq!(e2.title, "SKSE");
        assert_eq!(e2.binary, format!("{game_fwd}/skse64_loader.exe"));
        // 模板自己的 profile 与 language 设置保留。
        assert!(String::from_utf8(bytes).unwrap().contains("language=zh_CN"));
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn unique_instance_name_sanitizes_and_dedupes() {
        let root = Path::new(r"D:\MO2\Skyrim Library");
        let name = unique_instance_name(root, &[]);
        assert_eq!(name, "MO2-Skyrim Library");
        let existing = vec!["MO2-Skyrim Library".to_owned(), "mo2-skyrim library-2".to_owned()];
        assert_eq!(unique_instance_name(root, &existing), "MO2-Skyrim Library-3");
        let weird = Path::new(r"D:\A");
        assert!(unique_instance_name(weird, &[]).starts_with("MO2-"));
    }

    #[test]
    fn copy_mo2_data_copies_mods_profiles_overwrite_and_adapts_profile_files() {
        let base = temp_dir("copy");
        let root = base.join("MO2");
        let game = base.join("Game");
        make_portable_mo2(&root, &game);
        fs::write(root.join("mods/SkyUI/skyui.txt"), b"skyui").unwrap();
        fs::write(root.join("profiles/MyList/notes.txt"), b"keep").unwrap();
        fs::create_dir_all(root.join("overwrite/saves")).unwrap();
        fs::write(root.join("overwrite/saves/a.ess"), b"save").unwrap();
        fs::create_dir_all(root.join("downloads")).unwrap();
        fs::write(root.join("downloads/pack.7z"), b"download").unwrap();
        fs::create_dir_all(root.join("webcache")).unwrap();
        fs::write(root.join("webcache/cache.bin"), b"cache").unwrap();
        // 移除 Default 档案的排序文件，模拟旧数据缺失；导入后应补齐。
        let _ = mossc_vfs::remove_tree_fast(&root.join("profiles/Default"));
        fs::create_dir_all(root.join("profiles/Default")).unwrap();
        let src = inspect(&root).unwrap();
        let dest = base.join("MOSSCData");
        let summary = copy_mo2_data(&src, &dest).unwrap();
        assert_eq!(summary.mod_count, 2);
        assert_eq!(summary.profile_count, 2);
        assert!(summary.overwrite_copied);
        assert_eq!(fs::read(dest.join("mods/SkyUI/skyui.txt")).unwrap(), b"skyui");
        assert_eq!(fs::read(dest.join("downloads/pack.7z")).unwrap(), b"download");
        assert_eq!(fs::read(dest.join("cache/cache.bin")).unwrap(), b"cache");
        assert_eq!(fs::read(dest.join("profiles/MyList/notes.txt")).unwrap(), b"keep");
        assert_eq!(
            fs::read(dest.join("profiles/MyList/modlist.txt")).unwrap(),
            fs::read(root.join("profiles/MyList/modlist.txt")).unwrap()
        );
        // Default 档案缺失的标准文件与默认 settings.ini 已补齐，标准数据目录已创建。
        for name in ["modlist.txt", "plugins.txt", "loadorder.txt", "settings.ini"] {
            assert!(dest.join("profiles/Default").join(name).is_file(), "{name}");
        }
        let settings = fs::read(dest.join("profiles/Default/settings.ini")).unwrap();
        assert!(String::from_utf8_lossy(&settings).contains("LocalSaves=true"));
        for sub in ["downloads", "cache", "overwrite", "tool"] {
            assert!(dest.join(sub).is_dir(), "{sub}");
        }
        assert_eq!(fs::read(dest.join("overwrite/saves/a.ess")).unwrap(), b"save");
        // 原 MO2 目录保持只读不动（未被补齐/改写）。
        assert!(!root.join("profiles/Default/modlist.txt").exists());
        let _ = mossc_vfs::remove_tree_fast(&base);
    }

    #[test]
    fn copy_and_cleanup_c_drive_game_data_maps_into_instance_and_profile() {
        let base = temp_dir("c-drive");
        let docs = base.join("Documents");
        let local = base.join("LocalAppData");
        let game_docs = docs.join("My Games").join("Skyrim Special Edition");
        fs::create_dir_all(game_docs.join("Saves")).unwrap();
        fs::write(game_docs.join("Skyrim.ini"), b"ini").unwrap();
        fs::write(game_docs.join("SkyrimPrefs.ini"), b"prefs").unwrap();
        fs::write(game_docs.join("Saves/a.ess"), b"save").unwrap();
        fs::write(game_docs.join("readme.txt"), b"doc").unwrap();
        let local_game = local.join("Skyrim Special Edition");
        fs::create_dir_all(local_game.join("SKSE")).unwrap();
        fs::write(local_game.join("SKSE/log.txt"), b"local").unwrap();
        let config_dir = base.join("instance/MO2-MO2/game-config");
        let profile_dir = base.join("profiles/MyList");
        let sum = copy_c_drive_game_data(&docs, &local, &config_dir, &profile_dir).unwrap();
        assert_eq!(sum.config_count, 2);
        assert!(sum.saves_copied && sum.localdata_copied);
        assert_eq!(fs::read(config_dir.join("Skyrim.ini")).unwrap(), b"ini");
        assert_eq!(fs::read(profile_dir.join("saves/a.ess")).unwrap(), b"save");
        assert_eq!(fs::read(profile_dir.join("documents/readme.txt")).unwrap(), b"doc");
        assert_eq!(fs::read(profile_dir.join("localdata/SKSE/log.txt")).unwrap(), b"local");
        assert!(game_docs.join("Skyrim.ini").is_file(), "复制阶段不改动 C 盘源文件");
        let report = cleanup_thorough_sources(&base.join("MO2"), &docs, &local);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(!game_docs.exists() && !local_game.exists());
        let _ = mossc_vfs::remove_tree_fast(&base);
    }
}