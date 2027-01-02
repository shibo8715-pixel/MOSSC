//! 实例/路径解析、实例配置定位与启动上下文构建。

use super::super::*;

pub struct ResolvedContext {
    /// 当前实例绑定的数据目录（mods / profiles / overwrite / downloads 等所在的根）。
    pub data_root: PathBuf,
    pub profile_name: String,
    pub profile_dir: PathBuf,
    pub instance_ini: PathBuf,
    /// 当前实例的实例级游戏配置目录：与 MOSSC.ini 同目录的 `game-config/`。
    pub game_config_dir: PathBuf,
    pub instance_file: InstanceFile,
    pub instance: InstanceConfig,
    pub mods_dir: PathBuf,
    pub overwrite_dir: PathBuf,
    pub game_dir: PathBuf,
    pub local_appdata_dir: PathBuf,
    pub documents_dir: PathBuf,
    pub profiles: Vec<String>,
}

pub fn env_dir(name: &str) -> Option<PathBuf> {
    let v = std::env::var_os(name)?;
    if v.is_empty() {
        None
    } else {
        Some(PathBuf::from(v))
    }
}

pub fn default_documents_dir() -> Option<PathBuf> {
    if let Some(d) = env_dir("MOSSC_DOCUMENTS_DIR") {
        return Some(d);
    }
    let home = env_dir("USERPROFILE")?;
    let candidates = [
        home.join("Documents"),
        home.join("OneDrive").join("Documents"),
        home.join("文档"),
    ];
    for c in &candidates {
        if c.is_dir() {
            return Some(c.clone());
        }
    }
    Some(candidates[0].clone())
}

pub fn list_subdirs(dir: &Path) -> Result<Vec<String>, AppError> {
    let rd = fs::read_dir(dir)
        .map_err(|e| AppError(format!("无法读取目录 {}：{e}", dir.display())))?;
    let mut names = Vec::new();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

pub fn resolve_settings_path(root: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        root.join(p)
    }
}

fn is_instance_ini_name(path: &Path, expected: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(expected))
}

/// 把旧版 `ModOrganizer.ini` 原地无损更名为 `MOSSC.ini`；若新文件已存在则直接复用新文件。
fn migrate_legacy_instance_ini(path: &Path) -> PathBuf {
    if !is_instance_ini_name(path, LEGACY_INSTANCE_INI_FILE) {
        return path.to_path_buf();
    }
    let Some(dir) = path.parent() else {
        return path.to_path_buf();
    };
    let target = dir.join(INSTANCE_INI_FILE);
    if target.is_file() {
        return target;
    }
    if path.is_file() && fs::rename(path, &target).is_ok() {
        return target;
    }
    path.to_path_buf()
}

/// 在实例目录中定位配置文件：优先 `MOSSC.ini`；旧版文件自动迁移后返回新路径。
pub fn existing_instance_ini_in_dir(dir: &Path) -> Option<PathBuf> {
    let target = dir.join(INSTANCE_INI_FILE);
    if target.is_file() {
        return Some(target);
    }
    let legacy = dir.join(LEGACY_INSTANCE_INI_FILE);
    if legacy.is_file() {
        return Some(migrate_legacy_instance_ini(&legacy));
    }
    None
}

/// 解析并规范化已存在的实例配置路径（兼容旧 settings.toml 仍保存 `ModOrganizer.ini` 的情况）。
pub fn resolve_existing_instance_ini(path: &Path) -> PathBuf {
    if path.is_file() {
        return migrate_legacy_instance_ini(path);
    }
    if let Some(dir) = path.parent() {
        if is_instance_ini_name(path, LEGACY_INSTANCE_INI_FILE) {
            let target = dir.join(INSTANCE_INI_FILE);
            if target.is_file() {
                return target;
            }
        } else if is_instance_ini_name(path, INSTANCE_INI_FILE) {
            let legacy = dir.join(LEGACY_INSTANCE_INI_FILE);
            if legacy.is_file() {
                return migrate_legacy_instance_ini(&legacy);
            }
        }
    }
    path.to_path_buf()
}

pub fn find_instance_ini(root: &Path, profile: &str) -> Result<PathBuf, AppError> {
    let inst_dir = root.join("instance");
    let rd = fs::read_dir(&inst_dir)
        .map_err(|e| AppError(format!("无法读取实例目录 {}：{e}", inst_dir.display())))?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(ini) = existing_instance_ini_in_dir(&p) {
                candidates.push(ini);
            }
        } else if is_instance_ini_name(&p, INSTANCE_INI_FILE)
            || is_instance_ini_name(&p, LEGACY_INSTANCE_INI_FILE)
        {
            let resolved = migrate_legacy_instance_ini(&p);
            if resolved.is_file() {
                candidates.push(resolved);
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    match candidates.len() {
        0 => Err(AppError(format!(
            "在 {} 下没有找到 {}",
            inst_dir.display(),
            INSTANCE_INI_FILE
        ))),
        1 => Ok(candidates.remove(0)),
        _ => {
            for c in &candidates {
                if let Ok(raw) = fs::read(c) {
                    if let Ok(f) = InstanceFile::parse(&raw) {
                        if f.config().selected_profile.as_deref() == Some(profile) {
                            return Ok(c.clone());
                        }
                    }
                }
            }
            Err(AppError(format!(
                "{} 下存在多个实例配置，无法确定与 profile“{profile}”对应的一份",
                inst_dir.display()
            )))
        }
    }
}

pub fn write_empty_profile_files(dir: &Path) -> Result<(), AppError> {
    fs::create_dir_all(dir.join("saves"))
        .map_err(|e| AppError(format!("创建配置档案目录失败：{e}")))?;
    fs::create_dir_all(dir.join("documents"))
        .map_err(|e| AppError(format!("创建配置档案文档目录失败：{e}")))?;
    let mut pf = ProfileSettingsFile::empty();
    pf.set_general_bool("LocalSaves", true);
    pf.set_general_bool("LocalSettings", true);
    pf.set_general_bool("AutomaticArchiveInvalidation", true);
    AtomicStore::save(&dir.join("settings.ini"), &pf.to_bytes())
        .map_err(|e| AppError(format!("写入配置档案 settings.ini 失败：{e}")))?;
    AtomicStore::save(&dir.join("modlist.txt"), &ModList::empty().to_bytes())
        .map_err(|e| AppError(format!("写入 modlist.txt 失败：{e}")))?;
    AtomicStore::save(&dir.join("plugins.txt"), &PluginsTxt::empty().to_bytes())
        .map_err(|e| AppError(format!("写入 plugins.txt 失败：{e}")))?;
    AtomicStore::save(&dir.join("loadorder.txt"), &LoadOrder::empty().to_bytes())
        .map_err(|e| AppError(format!("写入 loadorder.txt 失败：{e}")))?;
    let _ = fs::create_dir_all(dir.join("saves"));
    let _ = fs::create_dir_all(dir.join("documents"));
    let _ = fs::create_dir_all(dir.join("localdata"));
    Ok(())
}

/// 把旧布局可能遗留在 `profile/documents/Saves` 的存档合并回 `profile/saves`：
/// 仅补复制目标中不存在的文件（不删除来源），避免切换映射顺序后历史存档丢失。
pub fn migrate_stray_document_saves(profile_dir: &Path) -> Result<usize, String> {
    fn merge(src: &Path, dst: &Path, copied: &mut usize) -> Result<(), String> {
        let rd = fs::read_dir(src)
            .map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let target = dst.join(entry.file_name());
            if ft.is_dir() {
                fs::create_dir_all(&target)
                    .map_err(|e| format!("创建 {} 失败：{e}", target.display()))?;
                merge(&entry.path(), &target, copied)?;
            } else if ft.is_file() && !target.exists() {
                fs::create_dir_all(dst)
                    .map_err(|e| format!("创建 {} 失败：{e}", dst.display()))?;
                fs::copy(entry.path(), &target)
                    .map_err(|e| format!("复制存档到 {} 失败：{e}", target.display()))?;
                *copied += 1;
            }
        }
        Ok(())
    }
    let stray = profile_dir.join("documents").join("Saves");
    if !stray.is_dir() {
        return Ok(0);
    }
    let saves = profile_dir.join("saves");
    fs::create_dir_all(&saves)
        .map_err(|e| format!("创建 saves 目录失败：{e}"))?;
    let mut copied = 0usize;
    merge(&stray, &saves, &mut copied)?;
    // 移走遗留目录，避免 My Games 父目录递归映射继续把旧 Saves 内容带进虚拟树。
    let mut backup = profile_dir.join(".legacy-document-saves");
    let mut seq = 1u32;
    while backup.exists() {
        backup = profile_dir.join(format!(".legacy-document-saves-{seq}"));
        seq += 1;
    }
    fs::rename(&stray, &backup).map_err(|e| {
        format!(
            "移走遗留存档目录 {} 失败：{e}",
            stray.display()
        )
    })?;
    Ok(copied)
}

/// 确保实例级 `game-config/` 存在且三份游戏 INI 文件齐全：
/// 优先从当前档案迁移，其次从其它档案中按修改时间迁移，最后创建空文件；
/// 迁移完成后清理旧档案级 INI（内容不同者先备份到 `cache/legacy-profile-ini/`）。
pub fn ensure_instance_game_config(
    game_config_dir: &Path,
    data_root: &Path,
    profile_name: &str,
    profiles: &[String],
) -> Result<(), AppError> {
    fs::create_dir_all(game_config_dir)
        .map_err(|e| AppError(format!("创建实例 game-config 目录失败：{e}")))?;
    let profiles_dir = data_root.join("profiles");
    let mut all_profiles = profiles.to_vec();
    if let Ok(names) = list_subdirs(&profiles_dir) {
        for n in names {
            if !all_profiles.iter().any(|p| p.eq_ignore_ascii_case(&n)) {
                all_profiles.push(n);
            }
        }
    }
    for name in mossc_core::launch::SYRIM_INI_FILES {
        let target = game_config_dir.join(name);
        if !target.is_file() {
            // 当前档案优先；其它档案按修改时间从新到旧。
            let mut candidates: Vec<PathBuf> = Vec::new();
            if !profile_name.trim().is_empty() {
                candidates.push(profiles_dir.join(profile_name).join(name));
            }
            let mut others: Vec<(Option<std::time::SystemTime>, PathBuf)> = all_profiles
                .iter()
                .filter(|p| !p.eq_ignore_ascii_case(profile_name))
                .map(|p| {
                    let path = profiles_dir.join(p).join(name);
                    let mtime = fs::metadata(&path).ok().and_then(|m| m.modified().ok());
                    (mtime, path)
                })
                .filter(|(_, p)| p.is_file())
                .collect();
            others.sort_by(|a, b| b.0.cmp(&a.0));
            candidates.extend(others.into_iter().map(|(_, p)| p));
            let bytes = candidates
                .iter()
                .find_map(|p| fs::read(p).ok())
                .unwrap_or_default();
            AtomicStore::save(&target, &bytes)
                .map_err(|e| AppError(format!("写入实例游戏配置 {name} 失败：{e}")))?;
        }
        let target_bytes = fs::read(&target).unwrap_or_default();
        for profile in &all_profiles {
            let old = profiles_dir.join(profile).join(name);
            if !old.is_file() {
                continue;
            }
            let old_bytes = fs::read(&old).unwrap_or_default();
            if old_bytes != target_bytes {
                let backup = data_root
                    .join("cache")
                    .join("legacy-profile-ini")
                    .join(profile)
                    .join(name);
                let _ = AtomicStore::save(&backup, &old_bytes);
            }
            let _ = fs::remove_file(&old);
        }
    }
    Ok(())
}

fn merge_copy_missing(src: &Path, dst: &Path) {
    let Ok(rd) = fs::read_dir(src) else {
        return;
    };
    let _ = fs::create_dir_all(dst);
    for entry in rd.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let to = dst.join(entry.file_name());
        if meta.is_dir() {
            merge_copy_missing(&entry.path(), &to);
        } else if meta.is_file() && !to.exists() {
            if let Some(parent) = to.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::copy(entry.path(), to);
        }
    }
}

/// 兼容迁移旧版 `<数据根>/instances/<实例名>/` 数据目录：
/// 将数据合并到数据根同级 `mods/profiles/overwrite/downloads/cache`，
/// 同步把匹配实例 `instance/<实例名>/MOSSC.ini` 的 `base_directory` 改回数据根，最后清理旧目录。
pub fn migrate_legacy_instances_dir(manager_root: &Path) {
    let old_root = manager_root.join("instances");
    if !old_root.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(&old_root) else {
        return;
    };
    let root_norm = normalize_windows_path_str(&manager_root.to_string_lossy());
    for entry in rd.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let dir = entry.path();
        merge_copy_missing(&dir, manager_root);
        if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
            let ini = manager_root.join("instance").join(name).join(INSTANCE_INI_FILE);
            if let Ok(bytes) = fs::read(&ini) {
                if let Ok(mut f) = InstanceFile::parse(&bytes) {
                    if f.set_setting_string("base_directory", &root_norm).is_ok() {
                        let _ = AtomicStore::save(&ini, &f.to_bytes());
                    }
                }
            }
        }
        let _ = mossc_vfs::remove_tree_fast(&dir);
    }
    if fs::read_dir(&old_root).map(|mut it| it.next().is_none()).unwrap_or(false) {
        let _ = fs::remove_dir(&old_root);
    }
}

/// 为新实例准备数据目录：补齐顶层目录；若已有配置档案则复用，否则创建空的 Default 档案。
pub fn ensure_instance_data_dir(data_root: &Path, preferred: Option<&str>) -> Result<String, AppError> {
    for sub in ["mods", "overwrite", "downloads", "cache", "tool"] {
        fs::create_dir_all(data_root.join(sub))
            .map_err(|e| AppError(format!("创建数据目录子文件夹失败（{sub}）：{e}")))?;
    }
    let profiles_dir = data_root.join("profiles");
    fs::create_dir_all(&profiles_dir)
        .map_err(|e| AppError(format!("创建 profiles 目录失败：{e}")))?;
    let mut names = list_subdirs(&profiles_dir)?;
    names.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    if names.is_empty() {
        write_empty_profile_files(&profiles_dir.join("Default"))?;
        return Ok("Default".to_owned());
    }
    if let Some(p) = preferred.filter(|p| names.iter().any(|n| n == *p)) {
        return Ok(p.to_owned());
    }
    Ok(names.remove(0))
}

/// 在游戏根目录中探测本体主程序，用于实例管理器中直观展示“游戏本体程序位置”。
pub fn detect_game_executable(game_path: &str, game_name: &str) -> String {
    let root = Path::new(game_path.trim());
    if game_path.trim().is_empty() || !root.is_dir() {
        return String::new();
    }
    let lower = game_name.to_ascii_lowercase();
    let candidates: &[&str] = if lower.contains("skyrim special edition") || lower.contains("skyrimse") {
        &["SkyrimSE.exe", "SkyrimSELauncher.exe"]
    } else if lower.contains("skyrim vr") {
        &["SkyrimVR.exe"]
    } else if lower.contains("skyrim") {
        &["TESV.exe", "SkyrimLauncher.exe"]
    } else if lower.contains("fallout 4") {
        &["Fallout4.exe"]
    } else if lower.contains("new vegas") {
        &["FalloutNV.exe"]
    } else if lower.contains("fallout 3") {
        &["Fallout3.exe"]
    } else if lower.contains("oblivion") {
        &["Oblivion.exe"]
    } else {
        &["SkyrimSE.exe", "TESV.exe", "Fallout4.exe", "FalloutNV.exe", "Fallout3.exe", "Oblivion.exe"]
    };
    for name in candidates {
        let p = root.join(name);
        if p.is_file() {
            return normalize_windows_path_str(&p.to_string_lossy());
        }
    }
    String::new()
}

pub fn resolve_context(manager_root: &Path, s: &LauncherSettings) -> Result<ResolvedContext, AppError> {
    if !manager_root.is_dir() {
        return Err(AppError(format!("数据根目录不存在：{}", manager_root.display())));
    }
    let raw_instance_ini = if !s.instance_ini.trim().is_empty() {
        resolve_settings_path(manager_root, s.instance_ini.trim())
    } else {
        let p = if s.profile.trim().is_empty() {
            list_subdirs(&manager_root.join("profiles"))?
                .into_iter()
                .next()
                .unwrap_or_default()
        } else {
            s.profile.trim().to_owned()
        };
        find_instance_ini(manager_root, &p)?
    };
    let instance_ini = resolve_existing_instance_ini(&raw_instance_ini);
    let game_config_dir = instance_ini
        .parent()
        .map(|p| p.join("game-config"))
        .unwrap_or_else(|| manager_root.join("game-config"));
    let raw = fs::read(&instance_ini)
        .map_err(|e| AppError(format!("读取实例配置 {} 失败：{e}", instance_ini.display())))?;
    let instance_file = InstanceFile::parse(&raw)
        .map_err(|e| AppError(format!("解析实例配置 {} 失败：{e}", instance_ini.display())))?;
    let instance = instance_file.config();

    // 实例的 base_directory 就是该实例的数据目录；每个实例可指向不同文件夹，
    // 从而在不复制游戏、不复制管理器程序的前提下分开管理多个整合包。
    let active_root = match instance.base_directory.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(base) => {
            let pb = PathBuf::from(base);
            let abs = if pb.is_absolute() { pb } else { manager_root.join(pb) };
            if !abs.is_dir() {
                return Err(AppError(format!(
                    "实例数据目录不存在：{}（请在“管理实例”中重新创建或选择有效目录）",
                    abs.display()
                )));
            }
            abs
        }
        None => manager_root.to_path_buf(),
    };
    let is_shared_root = same_normalized_path(&active_root, manager_root);

    let profiles_dir = active_root.join("profiles");
    let profiles = list_subdirs(&profiles_dir)?;
    let wanted = instance
        .selected_profile
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty() && profiles.iter().any(|x| x == p))
        .map(str::to_owned)
        .or_else(|| {
            let p = s.profile.trim();
            (!p.is_empty() && profiles.iter().any(|x| x == p)).then(|| p.to_owned())
        })
        .or_else(|| (profiles.len() == 1).then(|| profiles[0].clone()))
        .or_else(|| profiles.first().cloned())
        .ok_or_else(|| {
            AppError(format!(
                "实例数据目录缺少配置档案：{}（请创建至少一个 profile）",
                profiles_dir.display()
            ))
        })?;
    let profile_name = wanted;
    let profile_dir = profiles_dir.join(&profile_name);
    if !profile_dir.is_dir() {
        return Err(AppError(format!("profile 目录不存在：{}", profile_dir.display())));
    }

    let game_dir = instance
        .game_path
        .clone()
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let pb = PathBuf::from(p.trim());
            if pb.is_absolute() {
                pb
            } else {
                manager_root.join(pb)
            }
        })
        .ok_or_else(|| AppError("实例配置缺少 gamePath（无法确定游戏目录）".into()))?;
    // 目录解析优先级：实例级覆写（设置→路径修改后写入 MOSSC.ini）→ 共享根旧版
    // settings.toml 覆盖 → 实例数据目录下的默认 mods / overwrite。
    let mods_override = instance
        .mods_directory
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let mods_dir = if let Some(p) = mods_override {
        resolve_settings_path(&active_root, p)
    } else if is_shared_root && !s.mods_dir.trim().is_empty() {
        resolve_settings_path(&active_root, s.mods_dir.trim())
    } else {
        active_root.join("mods")
    };
    let overwrite_override = instance
        .overwrite_directory
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let overwrite_dir = if let Some(p) = overwrite_override {
        resolve_settings_path(&active_root, p)
    } else if is_shared_root && !s.overwrite_dir.trim().is_empty() {
        resolve_settings_path(&active_root, s.overwrite_dir.trim())
    } else {
        active_root.join("overwrite")
    };
    let local_appdata_dir = env_dir("LOCALAPPDATA")
        .or_else(|| env_dir("USERPROFILE").map(|h| h.join("AppData").join("Local")))
        .unwrap_or_default();
    let documents_dir = default_documents_dir().unwrap_or_default();

    Ok(ResolvedContext {
        data_root: active_root,
        profile_name,
        profile_dir,
        instance_ini,
        game_config_dir,
        instance_file,
        instance,
        mods_dir,
        overwrite_dir,
        game_dir,
        local_appdata_dir,
        documents_dir,
        profiles,
    })
}

// ───────────────────────── Agent 通道辅助函数 ─────────────────────────

pub fn shell_state(ctx: &ResolvedContext) -> AppState {
    AppState {
        data_root: PathBuf::new(),
        instance_path: ctx.instance_ini.clone(),
        profile_name: ctx.profile_name.clone(),
        profile_dir: ctx.profile_dir.clone(),
        game_path: ctx.game_dir.clone(),
        mods_dir: ctx.mods_dir.clone(),
        overwrite_dir: ctx.overwrite_dir.clone(),
        profiles: ctx.profiles.clone(),
        executables: Vec::new(),
        selected_executable: None,
        selected_executable_title: String::new(),
        mods: Vec::new(),
        plugins: Vec::new(),
        stats: ProfileStats::default(),
        mod_active_count: 0,
        plugin_active_count: 0,
        mod_order_backup_count: 0,
        plugin_order_backup_count: 0,
        plugin_stats: Default::default(),
        warning_count: 0,
        visible_warning_count: 0,
        conflict_unique_files: 0,
        conflict_files: 0,
        conflict_summary: String::new(),
        conflict_text: String::new(),
        conflict_relations: Arc::new(BTreeMap::new()),
        warnings: Vec::new(),
        health: HealthReport::default(),
        ignored_warnings: Vec::new(),
        history_entries: Vec::new(),
        diagnostics: Vec::new(),
        downloads: Vec::new(),
        download_tasks: Vec::new(),
        downloads_active: 0,
        download_meta: BTreeMap::new(),
        download_installed: BTreeMap::new(),
        saves: Vec::new(),
        save_backups: Vec::new(),
        data_entries: Vec::new(),
        data_tree: Arc::new(VirtualDataTree::default()),
        archives: Vec::new(),
        theme: "blue".into(),
        language: "zh-CN".into(),
        themes: Arc::new(Vec::new()),
        languages: Arc::new(Vec::new()),
        tool_plugins: Arc::new(Vec::new()),
        nexus_username: String::new(),
        nexus_api_key_configured: false,
        nexus_link_status: NexusLinkStatus::Unknown,
        agent_name: DEFAULT_AGENT_NAME.to_owned(),
        agent_link_status: AgentLinkStatus::Disabled,
        agent_port: None,
        scan_elapsed_ms: None,
        initial_scan_pending: false,
        show_download_details: true,
        compact_download_list: false,
        collapse_separators_on_start: true,
        show_unmanaged_mods: true,
        show_dirty_plugin_flags: true,
        custom_overwrites: BTreeMap::new(),
        safe_mode: false,
        safe_mode_reason: String::new(),
        background_jobs: 0,
        launch_preparing: false,
        phase: Phase::Editing,
        running_pid: None,
        running_title: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_arg_strips_verbatim_prefix_and_uses_backslashes() {
        let p = Path::new(r"\\?\UNC\server\share\mods\A");
        assert_eq!(normalize_explorer_dir_arg(p), r"\\server\share\mods\A");
        let p2 = Path::new(r"\\?\F:\Games\MOSSC Mod\mods");
        assert_eq!(normalize_explorer_dir_arg(p2), r"F:\Games\MOSSC Mod\mods");
        let p3 = Path::new(r"C:\");
        assert_eq!(normalize_explorer_dir_arg(p3), r"C:\");
    }

    #[test]
    fn explorer_arg_resolves_existing_dir_with_forward_slashes() {
        let root = std::env::temp_dir().join(format!(
            "mossc-explorer-arg-{}",
            std::process::id()
        ));
        let dir = root.join("mods").join("示例 模组");
        fs::create_dir_all(&dir).unwrap();
        let slash_path = PathBuf::from(dir.to_string_lossy().replace('\\', "/"));
        let arg = normalize_explorer_dir_arg(&slash_path);
        assert!(arg.ends_with(r"mods\示例 模组"), "arg = {arg}");
        assert!(!arg.contains('/'));
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}
