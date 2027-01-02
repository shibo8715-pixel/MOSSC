//! 设置、主题、语言、扩展与工具插件、安全模式、Nexus 页面与资源管理器入口。

use super::*;
use super::helpers::*;

impl AppService {
    /// 读取软件设置只读快照（不写盘，不触发扫描）。
    pub(super) fn cmd_load_settings(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let settings_file = LauncherSettings::path(&self.state.data_root);
        let loot_dir = crate::loot::loot_data_dir();
        let logs_dir = self.logs_dir();
        Ok(vec![AppEvent::Settings(SettingsData {
            data_root: normalize_windows_path_str(&self.state.data_root.to_string_lossy()),
            settings_file: normalize_windows_path_str(&settings_file.to_string_lossy()),
            profile_name: self.state.profile_name.clone(),
            selected_executable: self.state.selected_executable_title.clone(),
            mods_dir: normalize_windows_path_str(&self.mods_dir.to_string_lossy()),
            overwrite_dir: normalize_windows_path_str(&self.overwrite_dir.to_string_lossy()),
            instance_path: normalize_windows_path_str(&self.state.instance_path.to_string_lossy()),
            theme: self.state.theme.clone(),
            language: self.settings.language.clone(),
            themes: self.state.themes.as_ref().clone(),
            languages: self.state.languages.as_ref().clone(),
            nexus_username: self.settings.nexus_username.clone(),
            nexus_api_key: self.settings.nexus_api_key.clone(),
            game_dir: normalize_windows_path_str(&self.game_dir.to_string_lossy()),
            downloads_dir: normalize_windows_path_str(
                &self.root.join("downloads").to_string_lossy(),
            ),
            profiles_dir: normalize_windows_path_str(
                &self.root.join("profiles").to_string_lossy(),
            ),
            profile_dir: normalize_windows_path_str(&self.profile_dir.to_string_lossy()),
            logs_dir: normalize_windows_path_str(&logs_dir.to_string_lossy()),
            usvfs_log: normalize_windows_path_str(
                &logs_dir.join("usvfs-session.log").to_string_lossy(),
            ),
            loot_dir: loot_dir
                .as_ref()
                .map(|p| normalize_windows_path_str(&p.to_string_lossy()))
                .unwrap_or_default(),
            show_download_details: self.settings.show_download_details,
            compact_download_list: self.settings.compact_download_list,
            collapse_separators_on_start: self.settings.collapse_separators_on_start,
            show_unmanaged_mods: self.settings.show_unmanaged_mods,
            show_dirty_plugin_flags: self.settings.show_dirty_plugin_flags,
            download_speed_limit_kbps: self.settings.download_speed_limit_kbps,
            download_retry_count: self.settings.download_retry_count,
            download_max_concurrent: self.settings.download_max_concurrent,
        })])
    }

    /// 保存可编辑设置（路径 + 主题/语言 + N 网账号）：先解析并校验目标实例上下文，
    /// 目录覆写写入当前实例的 MOSSC.ini（`mods_directory` / `overwrite_directory`），
    /// 再原子写回 settings.toml，最后重载会话。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cmd_save_settings(
        &mut self,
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
    ) -> Result<Vec<AppEvent>, AppError> {
        let mods_dir_input = mods_dir.trim().to_owned();
        let overwrite_dir_input = overwrite_dir.trim().to_owned();
        let instance_ini_input = instance_ini.trim().to_owned();
        if mods_dir_input.is_empty() || overwrite_dir_input.is_empty() || instance_ini_input.is_empty() {
            return Err(AppError("模组目录、Overwrite 目录和实例配置文件均不能为空".into()));
        }
        for (label, raw) in [
            ("模组目录", mods_dir_input.as_str()),
            ("Overwrite 目录", overwrite_dir_input.as_str()),
            ("实例配置文件", instance_ini_input.as_str()),
        ] {
            if raw.contains('\n') || raw.contains('\r') || raw.contains('\0') {
                return Err(AppError(format!("{label}路径不能包含换行或非法字符")));
            }
        }
        let installed_themes = extensions::load_themes(&self.app_root);
        let installed_languages = extensions::load_languages(&self.app_root);
        let theme = normalize_theme_value(&theme, &installed_themes)?;
        let language = normalize_language_value(&language, &installed_languages)?;
        let manager_root = self.manager_root.clone();

        // 目标实例配置：支持在“路径”页把实例配置文件改为另一个实例的 MOSSC.ini。
        let raw_target = resolve_settings_path(&manager_root, &instance_ini_input);
        let target_ini = resolve_existing_instance_ini(&raw_target);
        if !target_ini.is_file() {
            return Err(AppError(format!(
                "实例配置文件不存在：{}",
                target_ini.display()
            )));
        }
        let target_bytes = fs::read(&target_ini)
            .map_err(|e| AppError(format!("读取实例配置 {} 失败：{e}", target_ini.display())))?;
        let same_instance = same_normalized_path(&target_ini, &self.instance_ini);
        let mut target_file = if same_instance {
            self.instance_file.clone()
        } else {
            InstanceFile::parse(&target_bytes)
                .map_err(|e| AppError(format!("解析实例配置 {} 失败：{e}", target_ini.display())))?
        };
        let target_config = target_file.config();
        let target_active_root = match target_config
            .base_directory
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            Some(base) => {
                let pb = PathBuf::from(base);
                let abs = if pb.is_absolute() { pb } else { manager_root.join(pb) };
                if !abs.is_dir() {
                    return Err(AppError(format!(
                        "实例数据目录不存在：{}（请在“管理实例”中重新选择有效目录）",
                        abs.display()
                    )));
                }
                abs
            }
            None => manager_root.clone(),
        };
        let target_is_shared = same_normalized_path(&target_active_root, &manager_root);
        let default_mods = target_active_root.join("mods");
        let default_overwrite = target_active_root.join("overwrite");
        let existing_mods = match target_config
            .mods_directory
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            Some(p) => resolve_settings_path(&target_active_root, p),
            None if target_is_shared && !self.settings.mods_dir.trim().is_empty() => {
                resolve_settings_path(&target_active_root, self.settings.mods_dir.trim())
            }
            None => default_mods.clone(),
        };
        let existing_overwrite = match target_config
            .overwrite_directory
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            Some(p) => resolve_settings_path(&target_active_root, p),
            None if target_is_shared && !self.settings.overwrite_dir.trim().is_empty() => {
                resolve_settings_path(&target_active_root, self.settings.overwrite_dir.trim())
            }
            None => default_overwrite.clone(),
        };
        let input_mods_path = resolve_settings_path(&target_active_root, &mods_dir_input);
        let input_overwrite_path = resolve_settings_path(&target_active_root, &overwrite_dir_input);
        // 仅切换实例配置文件而未改动目录输入时，保留目标实例自己的目录，不把旧实例路径带过去。
        let apply_mods = same_instance
            || !same_normalized_path(&input_mods_path, &self.mods_dir);
        let apply_overwrite = same_instance
            || !same_normalized_path(&input_overwrite_path, &self.overwrite_dir);
        let final_mods = if apply_mods { input_mods_path } else { existing_mods };
        let final_overwrite = if apply_overwrite {
            input_overwrite_path
        } else {
            existing_overwrite
        };
        for (label, dir, applied) in [
            ("模组目录", &final_mods, apply_mods),
            ("Overwrite 目录", &final_overwrite, apply_overwrite),
        ] {
            if !applied {
                continue;
            }
            if dir.exists() && !dir.is_dir() {
                return Err(AppError(format!("{label}不是文件夹：{}", dir.display())));
            }
            fs::create_dir_all(dir)
                .map_err(|e| AppError(format!("创建{label}失败（{}）：{e}", dir.display())))?;
        }

        // 把目录覆写写入目标实例的 MOSSC.ini；与默认目录一致时清除覆写键。
        let mut instance_changed = false;
        let mut update_dir_override = |key: &str,
                                       current: Option<&str>,
                                       path: &Path,
                                       default_path: &Path,
                                       applied: bool|
         -> Result<bool, AppError> {
            if !applied {
                return Ok(false);
            }
            if same_normalized_path(path, default_path) {
                if current.is_some() {
                    target_file
                        .clear_setting_string(key)
                        .map_err(|e| AppError(e.to_string()))?;
                    return Ok(true);
                }
                return Ok(false);
            }
            let value = normalize_windows_path_str(&path.to_string_lossy());
            if current.map(normalize_windows_path_str).as_deref() == Some(value.as_str()) {
                return Ok(false);
            }
            target_file
                .set_setting_string(key, &value)
                .map_err(|e| AppError(e.to_string()))?;
            Ok(true)
        };
        instance_changed |= update_dir_override(
            "mods_directory",
            target_config.mods_directory.as_deref(),
            &final_mods,
            &default_mods,
            apply_mods,
        )?;
        instance_changed |= update_dir_override(
            "overwrite_directory",
            target_config.overwrite_directory.as_deref(),
            &final_overwrite,
            &default_overwrite,
            apply_overwrite,
        )?;

        let mut next = self.settings.clone();
        if target_is_shared {
            // 共享根旧版布局：settings.toml 继续保存实际路径（兼容旧版与测试约定）。
            next.mods_dir = if same_instance {
                mods_dir_input.clone()
            } else if apply_mods {
                mods_dir_input.clone()
            } else {
                normalize_windows_path_str(&final_mods.to_string_lossy())
            };
            next.overwrite_dir = if same_instance {
                overwrite_dir_input.clone()
            } else if apply_overwrite {
                overwrite_dir_input.clone()
            } else {
                normalize_windows_path_str(&final_overwrite.to_string_lossy())
            };
        } else {
            // 独立数据目录：目录由实例 MOSSC.ini 决定，清空全局字段避免切换实例时串用。
            next.mods_dir = String::new();
            next.overwrite_dir = String::new();
        }
        next.instance_ini = normalize_windows_path_str(&target_ini.to_string_lossy());
        next.theme = theme;
        next.language = language;
        next.nexus_username = nexus_username.trim().to_owned();
        next.nexus_api_key = nexus_api_key.trim().to_owned();
        next.show_download_details = show_download_details;
        next.compact_download_list = compact_download_list;
        next.collapse_separators_on_start = collapse_separators_on_start;
        next.show_unmanaged_mods = show_unmanaged_mods;
        next.show_dirty_plugin_flags = show_dirty_plugin_flags;

        if instance_changed {
            AtomicStore::save(&target_ini, &target_file.to_bytes())
                .map_err(|e| AppError(format!("写入 {} 失败：{e}", INSTANCE_INI_FILE)))?;
        }
        // 先解析确认新路径有效，避免写入后才发现无法打开；失败时回滚实例配置。
        let ctx = match resolve_context(&manager_root, &next) {
            Ok(ctx) => ctx,
            Err(e) => {
                if instance_changed {
                    let _ = AtomicStore::save(&target_ini, &target_bytes);
                }
                return Err(e);
            }
        };
        if let Err(e) = LauncherSettings::save(&self.settings_root, &next) {
            if instance_changed {
                let _ = AtomicStore::save(&target_ini, &target_bytes);
            }
            return Err(e.into());
        }
        let paths_same = same_normalized_path(&ctx.mods_dir, &self.mods_dir)
            && same_normalized_path(&ctx.overwrite_dir, &self.overwrite_dir)
            && same_normalized_path(&ctx.instance_ini, &self.instance_ini)
            && same_normalized_path(&ctx.profile_dir, &self.profile_dir)
            && same_normalized_path(&ctx.game_dir, &self.game_dir)
            && ctx.profile_name == self.profile_name;
        if paths_same {
            let nexus_changed = next.nexus_username != self.settings.nexus_username
                || next.nexus_api_key != self.settings.nexus_api_key;
            // 路径未变（只改主题/语言/N 网账号/行为开关）：原地更新字段，避免重新加载并全量扫描。
            self.settings = next;
            self.state_mut().theme = self.settings.theme.clone();
            self.state_mut().language =
                effective_language_from_setting(&self.settings.language, &installed_languages);
            self.state_mut().themes = Arc::new(installed_themes);
            self.state_mut().languages = Arc::new(installed_languages);
            self.caches.extensions = None;
            self.state_mut().nexus_username = self.settings.nexus_username.clone();
            self.state_mut().nexus_api_key_configured = !self.settings.nexus_api_key.trim().is_empty();
            if nexus_changed {
                self.nexus_link_status = NexusLinkStatus::Unknown;
                self.state_mut().nexus_link_status = NexusLinkStatus::Unknown;
                if self.gui_session && !self.settings.nexus_api_key.trim().is_empty() {
                    self.start_nexus_link_check();
                }
            }
            self.state_mut().show_download_details = self.settings.show_download_details;
            self.state_mut().compact_download_list = self.settings.compact_download_list;
            self.state_mut().collapse_separators_on_start = self.settings.collapse_separators_on_start;
            self.state_mut().show_unmanaged_mods = self.settings.show_unmanaged_mods;
            self.state_mut().show_dirty_plugin_flags = self.settings.show_dirty_plugin_flags;
            return Ok(self.ok_state("已保存软件设置"));
        }
        let collapsed = self.collapsed.clone();
        let settings_root = self.settings_root.clone();
        let reloaded = Self::load_with_deferred_roots(
            manager_root,
            settings_root.clone(),
            next.clone(),
            collapsed,
            false,
        );
        let mut reopened = match reloaded {
            Ok(r) => r,
            Err(e) => {
                if instance_changed {
                    let _ = AtomicStore::save(&target_ini, &target_bytes);
                }
                let _ = LauncherSettings::save(&settings_root, &self.settings);
                return Err(e);
            }
        };
        reopened.state_mut().background_jobs = reopened.background.len();
        reopened.gui_session = self.gui_session;
        *self = reopened;
        if self.gui_session && !self.settings.nexus_api_key.trim().is_empty() {
            self.start_nexus_link_check();
        }
        Ok(self.ok_state("已保存软件设置并重新加载"))
    }

    pub(super) fn cmd_set_theme(&mut self, theme: String) -> Result<Vec<AppEvent>, AppError> {
        let themes = extensions::load_themes(&self.app_root);
        let theme = normalize_theme_value(&theme, &themes)?;
        self.settings.theme = theme.clone();
        LauncherSettings::save(&self.settings_root, &self.settings)?;
        // 仅主题字段变化，不重扫模组/插件/下载目录。
        self.state_mut().theme = theme;
        let msg = match self.state.theme.as_str() {
            "dark" => "已切换为深色主题".to_owned(),
            "blue" => "已切换为蓝色主题".to_owned(),
            "purple" => "已切换为紫色主题".to_owned(),
            "red" => "已切换为红色主题".to_owned(),
            "green" => "已切换为绿色主题".to_owned(),
            id => {
                let name = self
                    .state
                    .themes
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| id.to_owned());
                format!("已切换为主题“{name}”")
            }
        };
        Ok(self.ok_state(msg))
    }

    pub(super) fn cmd_set_language(&mut self, language: String) -> Result<Vec<AppEvent>, AppError> {
        let languages = extensions::load_languages(&self.app_root);
        let language = normalize_language_value(&language, &languages)?;
        self.settings.language = language.clone();
        LauncherSettings::save(&self.settings_root, &self.settings)?;
        self.state_mut().language = effective_language_from_setting(&language, &languages);
        let msg = match self.state.language.as_str() {
            "en-US" => "Language switched to English (US)".to_owned(),
            "zh-CN" => "已切换为简体中文".to_owned(),
            id => {
                let name = self
                    .state
                    .languages
                    .iter()
                    .find(|l| l.id == id)
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| id.to_owned());
                format!("已切换为语言“{name}”")
            }
        };
        Ok(self.ok_state(msg))
    }

    /// 忽略或恢复某条警告通知；持久化到 settings.toml 并同步到状态快照。
    pub(super) fn cmd_set_warning_ignored(
        &mut self,
        key: String,
        ignored: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        let key = key.trim().to_owned();
        if key.is_empty() {
            return Err(AppError("警告键不能为空".into()));
        }
        let mut settings = self.settings.clone();
        let existed = settings.ignored_warnings.iter().any(|k| k == &key);
        if ignored {
            if !existed {
                settings.ignored_warnings.push(key.clone());
            }
        } else {
            settings.ignored_warnings.retain(|k| k != &key);
        }
        if existed != ignored {
            LauncherSettings::save(&self.settings_root, &settings)?;
            self.settings = settings;
            self.state_mut().ignored_warnings = self.settings.ignored_warnings.clone();
            self.state_mut().warning_count = self
                .state
                .health
                .total_issues()
                + self.state.warnings.len();
            self.state_mut().visible_warning_count = crate::model::count_visible_warnings(
                &self.state.health,
                &self.state.warnings,
                &self.state.ignored_warnings,
            );
        }
        let msg = if ignored {
            "已忽略该警告；可在警告通知底部“已忽略”中恢复".to_owned()
        } else {
            "已恢复显示该警告".to_owned()
        };
        Ok(self.ok_state(msg))
    }

    pub(super) fn cmd_browse_extension(
        &mut self,
        kind: ExtensionKind,
        path: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let purpose = match kind {
            ExtensionKind::Theme => PickerPurpose::InstallTheme,
            ExtensionKind::Language => PickerPurpose::InstallLanguage,
            ExtensionKind::Plugin => PickerPurpose::InstallPlugin,
        };
        let dir = path
            .map(PathBuf::from)
            .unwrap_or_else(|| default_install_browse_dir(&self.manager_root));
        let picker = explore_directory_with_places(&dir, purpose, &self.manager_root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    /// 从资源管理器视角弹窗确认选择主题/语言文件后安装（同步，小文件）。
    pub(super) fn cmd_install_extension_file(
        &mut self,
        kind: ExtensionKind,
        path: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let src = PathBuf::from(path.trim());
        if !src.is_file() {
            return Err(AppError(format!("所选文件不存在：{}", src.display())));
        }
        let (label, installed) = match kind {
            ExtensionKind::Theme => {
                if !src
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                {
                    return Err(AppError("主题目前仅支持 .toml 文件".into()));
                }
                (
                    "主题",
                    extensions::install_theme_file(&self.app_root, &src).map(|i| (i.id, i.name)),
                )
            }
            ExtensionKind::Language => (
                "语言",
                extensions::install_language_package(
                    &self.app_root,
                    &src,
                    &self.root.join("downloads"),
                )
                .map(|i| (i.id, i.name)),
            ),
            ExtensionKind::Plugin => {
                return Err(AppError("工具插件请使用文件夹或 .zip 压缩包安装".into()));
            }
        };
        match installed {
            Ok((id, name)) => {
                self.caches.extensions = None;
                self.refresh_full();
                let hint = match kind {
                    ExtensionKind::Theme => "可在顶栏“主题”下拉中选择使用",
                    ExtensionKind::Language => "可在顶栏“语言”下拉中选择使用",
                    ExtensionKind::Plugin => "",
                };
                Ok(vec![
                    AppEvent::Status(format!("已安装{label}“{name}”，{hint}")),
                    AppEvent::StateUpdated(self.state.clone()),
                    AppEvent::ExtensionInstalled { kind, id, name },
                ])
            }
            Err(e) => Err(AppError(format!("安装{label}失败：{}", e.0))),
        }
    }

    /// 从资源管理器视角弹窗确认选择插件文件夹或 ZIP 压缩包后安装。
    pub(super) fn cmd_install_plugin_folder(&mut self, path: String) -> Result<Vec<AppEvent>, AppError> {
        let folder = PathBuf::from(path.trim());
        if !folder.is_dir()
            && !(folder.is_file()
                && folder
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip")))
        {
            return Err(AppError(format!(
                "所选路径不是文件夹或 .zip 压缩包：{}",
                folder.display()
            )));
        }
        let work_base = self.root.join("downloads");
        match extensions::install_plugin_folder(&self.app_root, &folder, &work_base) {
            Ok(info) => {
                self.caches.extensions = None;
                self.refresh_full();
                Ok(vec![
                    AppEvent::Status(format!(
                        "已安装工具插件“{}”（{}），可在左侧“工具插件”区域点击按钮启动",
                        info.name, info.id
                    )),
                    AppEvent::StateUpdated(self.state.clone()),
                    AppEvent::ExtensionInstalled {
                        kind: ExtensionKind::Plugin,
                        id: info.id,
                        name: info.name,
                    },
                ])
            }
            Err(e) => Err(AppError(format!("安装工具插件失败：{}", e.0))),
        }
    }

    pub(super) fn cmd_run_tool_plugin(&mut self, id: String) -> Result<Vec<AppEvent>, AppError> {
        let plugin = self
            .state
            .tool_plugins
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| AppError(format!("未找到已安装的工具插件：{id}")))?;
        let dir = PathBuf::from(&plugin.dir);
        let entry = dir.join(&plugin.entry);
        if !entry.is_file() {
            return Err(AppError(format!(
                "插件入口文件不存在：{}",
                entry.display()
            )));
        }
        let logs = self.logs_dir();
        fs::create_dir_all(&logs)
            .map_err(|e| AppError(format!("无法创建日志目录：{e}")))?;
        let log_path = logs.join(format!("plugin-{}.log", plugin.id));
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| AppError(format!("无法打开插件日志 {}：{e}", log_path.display())))?;
        let _ = writeln!(
            log,
            "\n===== MOSSC 启动工具插件 {}（{}）=====",
            plugin.name, plugin.version
        );
        let build = |program: &str,
                     extra_pre: &[&str],
                     include_entry: bool|
         -> std::io::Result<std::process::Child> {
            let mut cmd = Command::new(program);
            if !extra_pre.is_empty() {
                cmd.args(extra_pre);
            }
            if include_entry {
                cmd.arg(&entry);
            }
            cmd.args(&plugin.args);
            cmd.current_dir(&dir)
                .stdin(Stdio::null())
                .stdout(Stdio::from(log.try_clone()?))
                .stderr(match log.try_clone() {
                    Ok(f) => Stdio::from(f),
                    Err(_) => Stdio::null(),
                });
            crate::platform::hide_console(&mut cmd);
            apply_plugin_env(&mut cmd, &self.manager_root, &self.app_root, &self.state, &plugin);
            cmd.spawn()
        };
        let spawned = if plugin.runtime == "python" {
            match build("python", &[], true) {
                Ok(child) => Ok(child),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    build("py", &["-3"], true).or_else(|e2| build("python3", &[], true).map_err(|_| e2))
                }
                Err(e) => Err(e),
            }
        } else {
            build(entry.to_string_lossy().as_ref(), &[], false)
        };
        match spawned {
            Ok(child) => {
                // 记录插件进程 PID，安全模式时可一并挂起/恢复。
                self.plugin_pids.push(child.id());
                Ok(vec![
                    AppEvent::Status(format!(
                        "已启动工具插件“{}”（PID {}），输出写入 logs/plugin-{}.log",
                        plugin.name,
                        child.id(),
                        plugin.id
                    )),
                    AppEvent::StateUpdated(self.state.clone()),
                ])
            }
            Err(e) => Err(AppError(format!(
                "启动工具插件“{}”失败：{e}（Python 插件需要系统已安装 Python 3 并在 PATH 中）",
                plugin.name
            ))),
        }
    }

    pub(super) fn cmd_enter_safe_mode(&mut self, reason: String) -> Result<Vec<AppEvent>, AppError> {
        let reason = reason.trim().to_owned();
        if self.safe.enabled {
            self.state_mut().safe_mode = true;
            self.state_mut().safe_mode_reason = self.safe.reason.clone();
            return Ok(vec![
                AppEvent::SafeMode {
                    reason: self.safe.reason.clone(),
                },
                AppEvent::StateUpdated(self.state.clone()),
            ]);
        }
        // 收集所有受管外部进程：当前受管主进程 + 通过“执行插件”启动的插件进程。
        let mut pids: Vec<u32> = Vec::new();
        if let Some(pid) = self.running_pid {
            pids.push(pid);
        }
        for pid in &self.plugin_pids {
            if !pids.contains(pid) {
                pids.push(*pid);
            }
        }
        let mut suspended = Vec::new();
        let mut failed = Vec::new();
        for pid in &pids {
            match mossc_vfs::suspend_process(*pid) {
                Ok(()) => suspended.push(*pid),
                Err(e) => failed.push(format!("PID {pid}: {e}")),
            }
        }
        self.plugin_pids.retain(|p| suspended.contains(p));
        self.safe.suspended_pids = suspended;
        self.safe.enabled = true;
        self.safe.reason = if reason.is_empty() {
            "软件运行时发生未预期的重大故障".to_owned()
        } else {
            reason
        };
        self.state_mut().safe_mode = true;
        self.state_mut().safe_mode_reason = self.safe.reason.clone();
        let paused = self.safe.suspended_pids.len();
        let mut status = format!(
            "已进入安全模式：已强制暂停 {paused} 个受管进程，写操作已锁定"
        );
        if !failed.is_empty() {
            status.push_str(&format!("；部分进程无法挂起：{}", failed.join("；")));
        }
        Ok(vec![
            AppEvent::SafeMode {
                reason: self.safe.reason.clone(),
            },
            AppEvent::Status(status),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    pub(super) fn cmd_exit_safe_mode(&mut self) -> Result<Vec<AppEvent>, AppError> {
        if !self.safe.enabled {
            return Ok(self.ok_state("当前未处于安全模式"));
        }
        let mut failed = Vec::new();
        for pid in self.safe.suspended_pids.drain(..) {
            if let Err(e) = mossc_vfs::resume_process(pid) {
                failed.push(format!("PID {pid}: {e}"));
            }
        }
        self.plugin_pids.clear();
        self.safe.enabled = false;
        self.safe.reason.clear();
        self.state_mut().safe_mode = false;
        self.state_mut().safe_mode_reason.clear();
        let msg = if failed.is_empty() {
            "已退出安全模式，受管进程已恢复".to_owned()
        } else {
            format!(
                "已退出安全模式，但部分进程恢复失败：{}",
                failed.join("；")
            )
        };
        Ok(self.ok_state(msg))
    }

    pub(super) fn cmd_open_nexus_page(&mut self) -> Result<Vec<AppEvent>, AppError> {
        open_in_browser(NEXUS_SKYRIM_SE_URL)?;
        Ok(vec![AppEvent::Status(
            "已在浏览器打开 N 网《上古卷轴 5：特别版》模组主页".into(),
        )])
    }

    pub(super) fn cmd_open_nexus_account_page(&mut self) -> Result<Vec<AppEvent>, AppError> {
        open_in_browser(NEXUS_API_PAGE_URL)?;
        Ok(vec![AppEvent::Status(
            "已在浏览器打开 N 网账户设置页（API Key 管理）".into(),
        )])
    }

    /// 解析“来源文件 / 在资源管理器中打开”对应的磁盘目录。
    pub(super) fn resolve_explorer_target(&mut self, target: &ExplorerTarget) -> Result<PathBuf, AppError> {
        match target {
            ExplorerTarget::Overwrite => Ok(self.overwrite_dir.clone()),
            ExplorerTarget::Mod(id) => {
                let (_, entry) = self.resolve_entry(*id)?;
                if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                    return Err(AppError(format!("“{}”没有可打开的来源文件夹", entry.name)));
                }
                Ok(self.mods_dir.join(&entry.name))
            }
            ExplorerTarget::PluginSource(source) => {
                let s = source.trim();
                if s.is_empty() || s == "游戏本体" || s == "游戏本体 Data" {
                    Ok(self.game_dir.join("Data"))
                } else if s == "Overwrite" {
                    Ok(self.overwrite_dir.clone())
                } else if s == "缺失" {
                    Err(AppError("插件来源文件缺失，无法打开来源文件夹".into()))
                } else {
                    Ok(self.mods_dir.join(s))
                }
            }
            ExplorerTarget::DataSource { path, source } => {
                let full = self.resolve_data_source_path(path, source)?;
                if full.exists() {
                    Ok(full)
                } else {
                    Err(AppError(format!("来源文件不存在：{}", full.display())))
                }
            }
            ExplorerTarget::GameFolder => Ok(self.game_dir.clone()),
            ExplorerTarget::MyGamesFolder => {
                let shared_docs = self.profile_dir.join("documents");
                if self.profile_settings.local_settings && shared_docs.is_dir() {
                    Ok(shared_docs)
                } else {
                    Ok(self
                        .documents_dir
                        .join("My Games")
                        .join("Skyrim Special Edition"))
                }
            }
            ExplorerTarget::IniFolder => Ok(self.profile_dir.clone()),
            ExplorerTarget::InstanceFolder => self
                .instance_ini
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| AppError("无法定位实例配置目录".into())),
            ExplorerTarget::ModsFolder => Ok(self.mods_dir.clone()),
            ExplorerTarget::ProfilesFolder => Ok(self.root.join("profiles")),
            ExplorerTarget::DownloadsFolder => Ok(self.root.join("downloads")),
            ExplorerTarget::ThemesFolder => Ok(self.app_root.join("themes")),
            ExplorerTarget::LanguagesFolder => Ok(self.app_root.join("languages")),
            ExplorerTarget::PluginsFolder => Ok(self.app_root.join("plugins")),
            ExplorerTarget::LogsFolder => Ok(self.logs_dir()),
            ExplorerTarget::DiagnosticsFolder => Ok(self.root.join(crate::diag_package::DIAG_DIR)),
        }
    }

    pub(super) fn cmd_open_explorer(&mut self, target: ExplorerTarget) -> Result<Vec<AppEvent>, AppError> {
        let path = self.resolve_explorer_target(&target)?;
        if matches!(target, ExplorerTarget::DataSource { .. }) && path.is_file() {
            open_in_explorer_select(&path)?;
            return Ok(vec![AppEvent::Status(format!(
                "已在资源管理器中定位文件：{}",
                path.display()
            ))]);
        }
        open_in_explorer(&path)?;
        Ok(vec![AppEvent::Status(format!(
            "已在资源管理器中打开：{}",
            path.display()
        ))])
    }
}
