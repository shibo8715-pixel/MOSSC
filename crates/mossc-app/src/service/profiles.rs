//! 档案与实例管理：切换/新建/复制/重命名/删除档案，实例列表、创建、重命名、删除、切换游戏路径与打开配置。

use super::*;
use super::helpers::*;

impl AppService {
    pub(super) fn cmd_switch_profile(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(AppError("profile 名称不能为空".into()));
        }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            return Err(AppError(format!("profile 名称不合法：{name}")));
        }
        if name == self.profile_name {
            return Ok(self.ok_state(format!("当前已是 profile“{name}”")));
        }
        let target_dir = self.root.join("profiles").join(&name);
        if !target_dir.is_dir() || !self.profiles.iter().any(|p| p == &name) {
            return Err(AppError(format!("profile 不存在：{name}")));
        }
        let old_settings = self.settings.clone();
        let mut new_settings = old_settings.clone();
        new_settings.profile = name.clone();
        LauncherSettings::save(&self.settings_root, &new_settings)?;
        // 把选中的配置档案同步记到实例 INI，切换实例后各整合包仍记住自己的档案。
        let ini_before = fs::read(&self.instance_ini).ok();
        if let Some(raw) = &ini_before {
            if let Ok(mut f) = InstanceFile::parse(raw) {
                if f.set_general_string("selected_profile", &name).is_ok() {
                    let _ = AtomicStore::save(&self.instance_ini, &f.to_bytes());
                }
            }
        }
        if let Err(e) = self.reload_from_disk(new_settings) {
            let _ = LauncherSettings::save(&self.settings_root, &old_settings);
            if let Some(raw) = ini_before {
                let _ = AtomicStore::save(&self.instance_ini, &raw);
            }
            return Err(e);
        }
        self.task_queue.begin_epoch();
        Ok(self.ok_state(format!("已切换到 profile“{name}”")))
    }

    // ───────────────────────── 配置档案管理 ─────────────────────────

    pub(super) fn profile_manager_snapshot(&self) -> ProfileManagerData {
        let profiles_dir = self.root.join("profiles");
        let mut names = list_subdirs(&profiles_dir).unwrap_or_else(|_| self.profiles.clone());
        names.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
        let profiles = names
            .into_iter()
            .map(|name| {
                let path = profiles_dir.join(&name).join("settings.ini");
                let settings = fs::read(&path)
                    .ok()
                    .and_then(|bytes| ProfileSettingsFile::parse(&bytes).ok())
                    .map(|f| f.settings())
                    .unwrap_or_default();
                ProfileEntryData {
                    is_current: name == self.profile_name,
                    name,
                    local_saves: settings.local_saves,
                    local_settings: settings.local_settings,
                    automatic_archive_invalidation: settings
                        .automatic_archive_invalidation
                        .unwrap_or(false),
                }
            })
            .collect();
        ProfileManagerData {
            current: self.profile_name.clone(),
            profiles,
        }
    }

    pub(super) fn refresh_profile_list(&mut self) -> Result<(), AppError> {
        self.profiles = list_subdirs(&self.root.join("profiles"))?;
        Ok(())
    }

    pub(super) fn cmd_create_profile(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let name = name.trim().to_owned();
        validate_top_level_name(&name)?;
        let dir = self.root.join("profiles").join(&name);
        if dir.exists() {
            return Err(AppError(format!("配置档案已存在：{name}")));
        }
        write_empty_profile_files(&dir)?;
        self.refresh_profile_list()?;
        Ok(vec![
            AppEvent::Status(format!("已创建配置档案“{name}”")),
            AppEvent::ProfileManager(self.profile_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_copy_profile(&mut self, source: String, name: String) -> Result<Vec<AppEvent>, AppError> {
        let source = source.trim().to_owned();
        let name = name.trim().to_owned();
        validate_top_level_name(&source)?;
        validate_top_level_name(&name)?;
        let src_dir = self.root.join("profiles").join(&source);
        if !src_dir.is_dir() {
            return Err(AppError(format!("源配置档案不存在：{source}")));
        }
        let dst_dir = self.root.join("profiles").join(&name);
        if dst_dir.exists() {
            return Err(AppError(format!("目标配置档案已存在：{name}")));
        }
        copy_tree(&src_dir, &dst_dir)
            .map_err(|e| AppError(format!("复制配置档案失败：{e}")))?;
        self.refresh_profile_list()?;
        Ok(vec![
            AppEvent::Status(format!("已从“{source}”复制配置档案“{name}”")),
            AppEvent::ProfileManager(self.profile_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_rename_profile(&mut self, old: String, new: String) -> Result<Vec<AppEvent>, AppError> {
        let old = old.trim().to_owned();
        let new = new.trim().to_owned();
        validate_top_level_name(&old)?;
        validate_top_level_name(&new)?;
        if old == new {
            return Err(AppError("新旧配置档案名称相同".into()));
        }
        let old_dir = self.root.join("profiles").join(&old);
        if !old_dir.is_dir() {
            return Err(AppError(format!("配置档案不存在：{old}")));
        }
        let new_dir = self.root.join("profiles").join(&new);
        if new_dir.exists() {
            return Err(AppError(format!("目标配置档案已存在：{new}")));
        }
        let is_current = old == self.profile_name;
        if is_current {
            let old_settings = self.settings.clone();
            let mut next_settings = old_settings.clone();
            next_settings.profile = new.clone();
            LauncherSettings::save(&self.settings_root, &next_settings)?;
            if let Err(e) = fs::rename(&old_dir, &new_dir) {
                let _ = LauncherSettings::save(&self.settings_root, &old_settings);
                return Err(AppError(format!("重命名配置档案目录失败：{e}")));
            }
            if let Err(e) = self.reload_from_disk(next_settings) {
                let _ = fs::rename(&new_dir, &old_dir);
                let _ = LauncherSettings::save(&self.settings_root, &old_settings);
                return Err(e);
            }
            self.task_queue.begin_epoch();
            return Ok(vec![
                AppEvent::Status(format!("已重命名配置档案“{old}”为“{new}”")),
                AppEvent::ProfileManager(self.profile_manager_snapshot()),
                AppEvent::StateUpdated(self.state.clone()),
            ]);
        }
        fs::rename(&old_dir, &new_dir)
            .map_err(|e| AppError(format!("重命名配置档案目录失败：{e}")))?;
        self.refresh_profile_list()?;
        Ok(vec![
            AppEvent::Status(format!("已重命名配置档案“{old}”为“{new}”")),
            AppEvent::ProfileManager(self.profile_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_remove_profile(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let name = name.trim().to_owned();
        validate_top_level_name(&name)?;
        if name == self.profile_name {
            return Err(AppError("不能移除正在使用的配置档案，请先切换到其它档案".into()));
        }
        let dir = self.root.join("profiles").join(&name);
        if !dir.is_dir() {
            return Err(AppError(format!("配置档案不存在：{name}")));
        }
        mossc_vfs::remove_tree_fast(&dir).map_err(|e| AppError(format!("移除配置档案失败：{e}")))?;
        self.refresh_profile_list()?;
        Ok(vec![
            AppEvent::Status(format!("已移除配置档案“{name}”")),
            AppEvent::ProfileManager(self.profile_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_update_profile_settings(
        &mut self,
        profile: String,
        local_saves: bool,
        local_settings: bool,
        automatic_archive_invalidation: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        let profile = profile.trim().to_owned();
        validate_top_level_name(&profile)?;
        let dir = self.root.join("profiles").join(&profile);
        if !dir.is_dir() {
            return Err(AppError(format!("配置档案不存在：{profile}")));
        }
        let path = dir.join("settings.ini");
        let mut pf = match fs::read(&path) {
            Ok(bytes) => ProfileSettingsFile::parse(&bytes)
                .map_err(|e| AppError(format!("解析配置档案 settings.ini 失败：{e}")))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => ProfileSettingsFile::empty(),
            Err(e) => return Err(AppError(format!("读取配置档案 settings.ini 失败：{e}"))),
        };
        pf.set_general_bool("LocalSaves", local_saves);
        pf.set_general_bool("LocalSettings", local_settings);
        pf.set_general_bool("AutomaticArchiveInvalidation", automatic_archive_invalidation);
        AtomicStore::save(&path, &pf.to_bytes())
            .map_err(|e| AppError(format!("写入配置档案 settings.ini 失败：{e}")))?;
        let is_current = profile == self.profile_name;
        if is_current {
            self.profile_file = pf;
            self.profile_settings = self.profile_file.settings();
            self.refresh_full();
        }
        let mut events = vec![
            AppEvent::Status(format!("已更新配置档案“{profile}”选项")),
            AppEvent::ProfileManager(self.profile_manager_snapshot()),
        ];
        if is_current {
            events.push(AppEvent::StateUpdated(self.state.clone()));
        }
        Ok(events)
    }

    // ───────────────────────── 档案 INI 受控编辑 ─────────────────────────

    /// 当前实例 game-config 下的受控 INI 路径（只允许三份固定文件名）。
    fn game_ini_path(&self, file: crate::model::GameIniFile) -> PathBuf {
        self.game_config_dir.join(file.file_name())
    }

    pub(super) fn cmd_load_game_ini(
        &mut self,
        file: crate::model::GameIniFile,
    ) -> Result<Vec<AppEvent>, AppError> {
        let path = self.game_ini_path(file);
        let instance = self
            .instance_ini
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("当前实例")
            .to_owned();
        let (exists, content) = match fs::read(&path) {
            Ok(bytes) => {
                let parsed = mossc_core::text::TextFile::parse(&bytes).map_err(|e| {
                    AppError(format!("读取 {} 失败：{e}", file.file_name()))
                })?;
                (true, parsed.to_text())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (false, String::new()),
            Err(e) => {
                return Err(AppError(format!(
                    "读取 {} 失败：{e}",
                    file.file_name()
                )))
            }
        };
        Ok(vec![AppEvent::GameIniEditor(
            crate::model::GameIniEditorData {
                instance,
                file,
                path: normalize_windows_path_str(&path.to_string_lossy()),
                exists,
                content,
            },
        )])
    }

    pub(super) fn cmd_save_game_ini(
        &mut self,
        file: crate::model::GameIniFile,
        content: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        const MAX_INI_BYTES: usize = 512 * 1024;
        let path = self.game_ini_path(file);
        if content.contains('\0') {
            return Err(AppError(format!(
                "{} 包含非法空字符，未保存",
                file.file_name()
            )));
        }
        if content.len() > MAX_INI_BYTES {
            return Err(AppError(format!(
                "{} 超过 512 KiB 上限，未保存",
                file.file_name()
            )));
        }
        // 保留原文件的 BOM 编码与行尾风格；已有内容从未识别的节/键到注释均原样写回。
        let (bom, eol) = match fs::read(&path) {
            Ok(bytes) => match mossc_core::text::TextFile::parse(&bytes) {
                Ok(tf) => (tf.bom(), tf.default_ending()),
                Err(_) => (mossc_core::text::Bom::None, mossc_core::text::LineEnding::Crlf),
            },
            Err(_) => (
                mossc_core::text::Bom::None,
                mossc_core::text::LineEnding::Crlf,
            ),
        };
        let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
        let mut doc = mossc_core::text::TextFile::empty();
        doc.set_bom(bom);
        if !normalized.is_empty() {
            let parts: Vec<&str> = normalized.split('\n').collect();
            let last = parts.len().saturating_sub(1);
            for (i, part) in parts.iter().enumerate() {
                if i == last {
                    if !part.is_empty() {
                        doc.push_line(*part, None);
                    }
                } else {
                    doc.push_line(*part, Some(eol));
                }
            }
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AppError(format!("创建实例游戏配置目录失败：{e}")))?;
        }
        AtomicStore::save(&path, &doc.to_bytes())
            .map_err(|e| AppError(format!("写入 {} 失败：{e}", file.file_name())))?;
        Ok(vec![
            AppEvent::Status(format!("已保存实例游戏配置 {}", file.file_name())),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    // ───────────────────────── 实例管理 ─────────────────────────

    pub(super) fn instance_manager_snapshot(&self) -> InstanceManagerData {
        let cur = self.instance_ini.clone();
        let mut ini_paths: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = fs::read_dir(self.manager_root.join("instance")) {
            for entry in rd.flatten() {
                let dir = entry.path();
                if dir.is_dir() {
                    if let Some(ini) = existing_instance_ini_in_dir(&dir) {
                        ini_paths.push(ini);
                    }
                }
            }
        }
        if cur.is_file() && !ini_paths.iter().any(|p| same_normalized_path(p, &cur)) {
            ini_paths.push(cur.clone());
        }
        ini_paths.sort_by(|a, b| {
            let an = a.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
            let bn = b.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
            an.to_ascii_lowercase().cmp(&bn.to_ascii_lowercase())
        });
        let instances = ini_paths
            .into_iter()
            .map(|ini_path| {
                let dir = ini_path.parent().map(Path::to_path_buf).unwrap_or_default();
                let config = fs::read(&ini_path)
                    .ok()
                    .and_then(|bytes| InstanceFile::parse(&bytes).ok())
                    .map(|f| f.config())
                    .unwrap_or_default();
                let name = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("未命名实例")
                    .to_owned();
                let base_directory = config
                    .base_directory
                    .clone()
                    .unwrap_or_else(|| normalize_windows_path_str(&self.manager_root.to_string_lossy()));
                let game_name = config
                    .game_name
                    .clone()
                    .unwrap_or_else(|| "Skyrim Special Edition".to_owned());
                let game_path = config.game_path.clone().unwrap_or_default();
                let game_executable = detect_game_executable(&game_path, &game_name);
                InstanceEntryData {
                    name,
                    location: normalize_windows_path_str(&dir.to_string_lossy()),
                    base_directory,
                    game_name,
                    game_path,
                    game_executable,
                    selected_profile: config.selected_profile.clone().unwrap_or_default(),
                    is_current: same_normalized_path(&ini_path, &self.instance_ini),
                    ini_path: normalize_windows_path_str(&ini_path.to_string_lossy()),
                }
            })
            .collect();
        InstanceManagerData {
            data_root: normalize_windows_path_str(&self.manager_root.to_string_lossy()),
            current_ini: normalize_windows_path_str(&cur.to_string_lossy()),
            instances,
        }
    }

    /// 把用户传入的实例路径解析成受控目标：只允许当前实例或数据根 `instance/<名称>/MOSSC.ini`。
    pub(super) fn resolve_instance_target(&self, ini_path: &str) -> Result<(PathBuf, PathBuf, bool), AppError> {
        let raw = normalize_windows_path_str(ini_path);
        if raw.is_empty() {
            return Err(AppError("实例配置文件路径不能为空".into()));
        }
        let candidate = resolve_existing_instance_ini(Path::new(&raw));
        let norm = normalize_windows_path_str(&candidate.to_string_lossy());
        let cur_norm = normalize_windows_path_str(&self.instance_ini.to_string_lossy());
        let is_current = norm.eq_ignore_ascii_case(&cur_norm);
        if !candidate.is_file() {
            return Err(AppError(format!("实例配置文件不存在：{norm}")));
        }
        let dir = candidate
            .parent()
            .ok_or_else(|| AppError("实例配置文件缺少所在文件夹".into()))?
            .to_path_buf();
        if !is_current {
            let root_inst = self.manager_root.join("instance");
            let root_canon = fs::canonicalize(&root_inst).unwrap_or(root_inst);
            let dir_canon = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !dir_canon.starts_with(&root_canon) {
                return Err(AppError("只能管理数据根 instance 目录下的实例".into()));
            }
            let fname = candidate.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !fname.eq_ignore_ascii_case(INSTANCE_INI_FILE) {
                return Err(AppError(format!(
                    "实例配置文件必须是 {}",
                    INSTANCE_INI_FILE
                )));
            }
        }
        Ok((candidate, dir, is_current))
    }

    pub(super) fn cmd_create_instance(
        &mut self,
        name: String,
        data_dir: String,
        game_path: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let name = name.trim().to_owned();
        validate_top_level_name(&name)?;
        let dir = self.manager_root.join("instance").join(&name);
        if dir.exists() {
            return Err(AppError(format!("实例已存在：{name}")));
        }
        let data_root = if data_dir.trim().is_empty() {
            self.root.clone()
        } else {
            let norm = normalize_windows_path_str(&data_dir);
            if norm.contains('\n') || norm.contains('\r') || norm.contains('\0') {
                return Err(AppError("数据目录路径不能包含换行".into()));
            }
            PathBuf::from(norm)
        };
        if data_root.exists() && !data_root.is_dir() {
            return Err(AppError(format!("数据目录不是文件夹：{}", data_root.display())));
        }
        let registry_dir = self.manager_root.join("instance");
        let data_canon = fs::canonicalize(&data_root).ok();
        let registry_canon = fs::canonicalize(&registry_dir).unwrap_or(registry_dir);
        if let Some(c) = &data_canon {
            if c.starts_with(&registry_canon) {
                return Err(AppError("数据目录不能选在管理器的 instance 登记目录内".into()));
            }
        }
        let chosen_game = {
            let raw = if game_path.trim().is_empty() {
                self.instance
                    .game_path
                    .clone()
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| normalize_windows_path_str(&self.game_dir.to_string_lossy()))
            } else {
                normalize_windows_path_str(&game_path)
            };
            if raw.contains('\n') || raw.contains('\r') || raw.contains('\0') {
                return Err(AppError("游戏根目录路径不能包含换行".into()));
            }
            raw
        };
        if chosen_game.trim().is_empty() {
            return Err(AppError("游戏根目录不能为空".into()));
        }
        if !Path::new(&chosen_game).is_dir() {
            return Err(AppError(format!("游戏根目录不存在：{chosen_game}")));
        }
        // 初始化（或复用）实例数据目录；所有游戏/模组数据只落在用户选择的数据目录里。
        let preferred_profile = if same_normalized_path(&data_root, &self.root) {
            Some(self.profile_name.as_str())
        } else {
            self.instance.selected_profile.as_deref()
        };
        let created_data_dir = !data_root.exists();
        if let Err(e) = fs::create_dir_all(&data_root) {
            return Err(AppError(format!("创建实例数据目录失败：{e}")));
        }
        let chosen_profile = match ensure_instance_data_dir(&data_root, preferred_profile) {
            Ok(p) => p,
            Err(e) => {
                if created_data_dir {
                    let _ = mossc_vfs::remove_tree_fast(&data_root);
                }
                return Err(e);
            }
        };
        if let Err(e) = fs::create_dir_all(&dir) {
            if created_data_dir {
                let _ = mossc_vfs::remove_tree_fast(&data_root);
            }
            return Err(AppError(format!("创建实例目录失败：{e}")));
        }
        if let Err(e) = ensure_instance_game_config(
            &dir.join("game-config"),
            &data_root,
            &chosen_profile,
            std::slice::from_ref(&chosen_profile),
        ) {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            if created_data_dir {
                let _ = mossc_vfs::remove_tree_fast(&data_root);
            }
            return Err(e);
        }
        let mut inst = self.instance_file.clone();
        let data_norm = normalize_windows_path_str(&data_root.to_string_lossy());
        let edits = (|| -> Result<(), InstanceEditError> {
            inst.set_general_string("selected_profile", &chosen_profile)?;
            inst.set_general_string("gamePath", &chosen_game)?;
            inst.set_setting_string("base_directory", &data_norm)?;
            // 新实例使用自己的默认目录，不继承当前实例的目录覆写。
            inst.clear_setting_string("mods_directory")?;
            inst.clear_setting_string("overwrite_directory")?;
            Ok(())
        })();
        if let Err(e) = edits {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            if created_data_dir {
                let _ = mossc_vfs::remove_tree_fast(&data_root);
            }
            return Err(AppError(format!("生成实例配置失败：{e}")));
        }
        let ini = dir.join(INSTANCE_INI_FILE);
        if let Err(e) = AtomicStore::save(&ini, &inst.to_bytes()) {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            if created_data_dir {
                let _ = mossc_vfs::remove_tree_fast(&data_root);
            }
            return Err(AppError(format!("写入实例配置失败：{e}")));
        }
        Ok(vec![
            AppEvent::Status(format!(
                "已创建实例“{name}”（数据目录：{}）",
                data_root.display()
            )),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_browse_instance_folder(
        &mut self,
        kind: InstanceFolderKind,
        path: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let (purpose, fallback) = match kind {
            InstanceFolderKind::DataDir => {
                let p = if self.root.is_dir() {
                    self.root.clone()
                } else {
                    self.manager_root.clone()
                };
                (PickerPurpose::InstanceDataDir, p)
            }
            InstanceFolderKind::GameDir => {
                let p = if self.game_dir.is_dir() {
                    self.game_dir.clone()
                } else {
                    self.manager_root.clone()
                };
                (PickerPurpose::InstanceGameDir, p)
            }
        };
        let dir = path
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or(fallback);
        let picker = explore_directory_with_places(&dir, purpose, &self.manager_root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    pub(super) fn cmd_rename_instance(&mut self, ini_path: String, new_name: String) -> Result<Vec<AppEvent>, AppError> {
        let new_name = new_name.trim().to_owned();
        validate_top_level_name(&new_name)?;
        let (ini, dir, is_current) = self.resolve_instance_target(&ini_path)?;
        let root_inst = self.manager_root.join("instance");
        let root_canon = fs::canonicalize(&root_inst).unwrap_or_else(|_| root_inst.clone());
        let dir_canon = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !dir_canon.starts_with(&root_canon) {
            return Err(AppError("只能重命名数据根 instance 目录下的实例".into()));
        }
        let new_dir = root_inst.join(&new_name);
        if new_dir.exists() {
            return Err(AppError(format!("目标实例已存在：{new_name}")));
        }
        fs::rename(&dir, &new_dir).map_err(|e| AppError(format!("重命名实例目录失败：{e}")))?;
        let new_ini = new_dir.join(INSTANCE_INI_FILE);
        if is_current {
            let new_ini_norm = normalize_windows_path_str(&new_ini.to_string_lossy());
            let old_settings = self.settings.clone();
            let mut next = old_settings.clone();
            next.instance_ini = new_ini_norm.clone();
            if let Err(e) = LauncherSettings::save(&self.settings_root, &next) {
                let _ = fs::rename(&new_dir, &dir);
                return Err(e.into());
            }
            self.settings = next;
            self.instance_ini = PathBuf::from(&new_ini_norm);
            self.state_mut().instance_path = PathBuf::from(&new_ini_norm);
            let _ = ini;
        }
        Ok(vec![
            AppEvent::Status(format!("已重命名实例为“{new_name}”")),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_delete_instance(&mut self, ini_path: String) -> Result<Vec<AppEvent>, AppError> {
        let (_ini, dir, is_current) = self.resolve_instance_target(&ini_path)?;
        if is_current {
            return Err(AppError("不能删除当前正在使用的实例，请先切换到其它实例".into()));
        }
        let root_inst = self.manager_root.join("instance");
        let root_canon = fs::canonicalize(&root_inst).unwrap_or(root_inst);
        let dir_canon = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !dir_canon.starts_with(&root_canon) || dir_canon == root_canon {
            return Err(AppError("只能删除数据根 instance 目录下的实例".into()));
        }
        // 仅删除实例配置目录（MOSSC.ini 与 game-config）；数据根中的 mods/profiles 等不受影响。
        mossc_vfs::remove_tree_fast(&dir).map_err(|e| AppError(format!("删除实例失败：{e}")))?;
        Ok(vec![
            AppEvent::Status("已删除实例（仅实例配置与 game-config，数据根业务目录未改动）".to_owned()),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_switch_instance(&mut self, ini_path: String) -> Result<Vec<AppEvent>, AppError> {
        let (ini, dir, is_current) = self.resolve_instance_target(&ini_path)?;
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("实例")
            .to_owned();
        if is_current {
            return Ok(self.ok_state(format!("当前已是实例“{name}”")));
        }
        let normalized = normalize_windows_path_str(&ini.to_string_lossy());
        let old_settings = self.settings.clone();
        let mut next = old_settings.clone();
        next.instance_ini = normalized;
        LauncherSettings::save(&self.settings_root, &next)?;
        if let Err(e) = self.reload_from_disk(next) {
            let _ = LauncherSettings::save(&self.settings_root, &old_settings);
            return Err(e);
        }
        self.task_queue.begin_epoch();
        Ok(vec![
            AppEvent::Status(format!("已切换到实例“{name}”")),
            AppEvent::StateUpdated(self.state.clone()),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_update_instance_game_path(
        &mut self,
        ini_path: String,
        game_path: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let norm = normalize_windows_path_str(&game_path);
        if norm.is_empty() || norm.contains('\n') || norm.contains('\r') || norm.contains('\0') {
            return Err(AppError("游戏位置路径不能为空或包含换行".into()));
        }
        let (ini, _dir, is_current) = self.resolve_instance_target(&ini_path)?;
        let bytes = fs::read(&ini)
            .map_err(|e| AppError(format!("读取实例配置失败：{e}")))?;
        let mut file = InstanceFile::parse(&bytes)
            .map_err(|e| AppError(format!("解析实例配置失败：{e}")))?;
        file.set_general_string("gamePath", &norm)
            .map_err(|e| AppError(format!("更新实例游戏位置失败：{e}")))?;
        AtomicStore::save(&ini, &file.to_bytes())
            .map_err(|e| AppError(format!("写入实例配置失败：{e}")))?;
        if is_current {
            self.reload_from_disk(self.settings.clone())?;
            self.task_queue.begin_epoch();
            return Ok(vec![
                AppEvent::Status("已更新当前实例的游戏位置并重载".to_owned()),
                AppEvent::StateUpdated(self.state.clone()),
                AppEvent::InstanceManager(self.instance_manager_snapshot()),
            ]);
        }
        Ok(vec![
            AppEvent::Status("已更新实例的游戏位置".to_owned()),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    pub(super) fn cmd_open_instance_ini(&mut self, ini_path: String) -> Result<Vec<AppEvent>, AppError> {
        let (ini, _dir, _is_current) = self.resolve_instance_target(&ini_path)?;
        crate::platform::open_with_default_handler(ini.as_os_str())
            .map_err(|e| AppError(format!("无法打开实例配置文件：{e}")))?;
        Ok(vec![AppEvent::Status(format!(
            "已在默认编辑器中打开 {}",
            ini.display()
        ))])
    }
}


