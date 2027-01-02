//! 诊断与迁移服务命令：一键导出诊断包、从 MO2 根目录导入为 MOSSC 实例。

use super::*;

impl AppService {
    /// 一键导出诊断包到 `<数据根>/diagnostics/`：日志、模组列表、插件顺序、实例信息与系统环境。
    pub(super) fn cmd_export_diagnostics(&mut self) -> Result<Vec<AppEvent>, AppError> {
        self.refresh_diagnostics_text();
        let state = &self.state;
        let summary = diagnostic_summary_text(state);
        let checks = diagnostic_checks_text(state);
        let instance = self.diagnostic_instance_text();
        let environment = crate::diag_package::environment_text(
            crate::VERSION,
            crate::CORE_VERSION,
            crate::VFS_VERSION,
        );
        let mut profile_files: Vec<(String, Vec<u8>)> = Vec::new();
        for name in ["modlist.txt", "plugins.txt", "loadorder.txt"] {
            let path = self.profile_dir.join(name);
            if let Ok(bytes) = fs::read(&path) {
                profile_files.push((name.to_owned(), bytes));
            }
        }
        let log_files = crate::diag_package::collect_log_files(&self.logs_dir());
        let content = crate::diag_package::DiagContent {
            summary,
            environment,
            instance,
            checks,
            profile_files,
            log_files,
        };
        let res = crate::diag_package::write_package(&self.root, &content).map_err(AppError)?;
        let path_text = res.path.to_string_lossy().to_string();
        let message = format!(
            "诊断包已导出：{}（{} 个文件，{}）",
            path_text,
            res.entries,
            format_size(res.bytes)
        );
        Ok(vec![
            AppEvent::DiagnosticsExported {
                path: path_text,
                entries: res.entries,
                bytes: res.bytes,
            },
            AppEvent::Status(message),
        ])
    }

    /// 导出可分享的轻量模组清单到 `<数据根>/diagnostics/`。
    pub(super) fn cmd_export_modlist(&mut self) -> Result<Vec<AppEvent>, AppError> {
        self.refresh_diagnostics_text();
        let res = crate::modlist_export::write_modlist_export(
            &self.root,
            &self.state,
            &self.mods_dir,
        )
        .map_err(AppError)?;
        let path_text = res.path.to_string_lossy().to_string();
        let message = format!(
            "模组清单已导出：{}（{} 个已启用模组，{} 项插件，{}）",
            path_text,
            res.mods,
            res.plugins,
            format_size(res.bytes)
        );
        Ok(vec![
            AppEvent::ModListExported {
                path: path_text,
                mods: res.mods,
                plugins: res.plugins,
                bytes: res.bytes,
            },
            AppEvent::Status(message),
        ])
    }

    /// 打开内置文件夹选择器：为 MO2 迁移导入挑选 MO2 根目录。
    pub(super) fn cmd_browse_mo2_import_directory(
        &mut self,
        path: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let dir = path
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| default_install_browse_dir(&self.root));
        let picker = explore_directory_with_places(&dir, PickerPurpose::Mo2Import, &self.root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    /// 把已有 MO2 数据根目录导入为 MOSSC 实例：
    /// 复制数据根同级目录（mods/profiles/overwrite/downloads/cache/tool），把 C 盘游戏实例配置与
    /// 档案数据复制进实例与档案；实例配置与 `game-config/` 写入 `instance/<新名称>/`。
    pub(super) fn cmd_import_mo2_instance(
        &mut self,
        source: String,
        thorough: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        let selected = PathBuf::from(source.trim());
        let src = crate::mo2_import::inspect(&selected).map_err(AppError)?;
        let registry_root = self.manager_root.join("instance");
        let existing = list_subdirs(&registry_root).unwrap_or_default();
        let name = crate::mo2_import::unique_instance_name(&src.root, &existing);
        validate_top_level_name(&name)?;
        let dest_root = self.manager_root.clone();

        let current_game = self
            .instance
            .game_path
            .clone()
            .filter(|p| Path::new(p).is_dir())
            .or_else(|| Some(normalize_windows_path_str(&self.game_dir.to_string_lossy())).filter(|p| Path::new(p).is_dir()))
            .ok_or_else(|| AppError("无法确定游戏根目录：MO2 未配置有效的 gamePath，且当前实例的游戏目录不存在".into()))?;
        let (chosen_game, fallback_note) = match &src.game_path {
            Some(p) => (p.clone(), ""),
            None => (
                current_game,
                "（MO2 未配置有效游戏目录，已沿用当前实例的游戏目录）",
            ),
        };
        let data_display = normalize_windows_path_str(&dest_root.to_string_lossy());
        let bytes = crate::mo2_import::build_instance_ini(
            &self.instance_file,
            &src,
            &src.selected_profile,
            &chosen_game,
            &data_display,
        )
        .map_err(AppError)?;
        if thorough {
            crate::mo2_import::validate_thorough_delete(
                &src.root,
                &self.manager_root,
                &dest_root,
            )
            .map_err(AppError)?;
        }
        let copied = crate::mo2_import::copy_mo2_data(&src, &dest_root)
            .map_err(|e| AppError(format!("复制 MO2 数据失败：{e}")))?;
        let dir = registry_root.join(&name);
        if let Err(e) = fs::create_dir_all(&dir) {
            return Err(AppError(format!("创建实例目录失败：{e}")));
        }
        let profile_dir = dest_root.join("profiles").join(&src.selected_profile);
        let _game_copy = match crate::mo2_import::copy_c_drive_game_data(
            &self.documents_dir,
            &self.local_appdata_dir,
            &dir.join("game-config"),
            &profile_dir,
        ) {
            Ok(v) => v,
            Err(e) => {
                let _ = mossc_vfs::remove_tree_fast(&dir);
                return Err(AppError(format!("复制 C 盘游戏数据失败：{e}")));
            }
        };
        let profiles = vec![src.selected_profile.clone()];
        if let Err(e) = ensure_instance_game_config(
            &dir.join("game-config"),
            &dest_root,
            &src.selected_profile,
            &profiles,
        ) {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            return Err(AppError(format!("整理实例游戏 INI 失败：{e}")));
        }
        let ini = dir.join(INSTANCE_INI_FILE);
        if let Err(e) = AtomicStore::save(&ini, &bytes) {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            return Err(AppError(format!("写入实例配置失败：{e}")));
        }
        let mut cleanup_note = String::new();
        if thorough {
            let report = crate::mo2_import::cleanup_thorough_sources(
                &src.root,
                &self.documents_dir,
                &self.local_appdata_dir,
            );
            if !report.removed.is_empty() {
                cleanup_note = format!("；已删除原 MO2 数据与 C 盘游戏数据（{} 个目录）", report.removed.len());
            }
            if !report.errors.is_empty() {
                cleanup_note.push_str(&format!("；清理警告：{}", report.errors.join("；")));
            }
        }
        let message = format!(
            "已导入 MO2 实例“{name}”：已复制 {} 个模组、{} 个档案{} 到数据目录 {}，当前档案：{}；可在顶栏实例下拉中切换使用{}{}",
            copied.mod_count,
            copied.profile_count,
            if copied.overwrite_copied { "与 overwrite" } else { "" },
            data_display,
            src.selected_profile,
            if thorough {
                format!("（原 MO2 数据与 C 盘游戏数据已清理{cleanup_note}）")
            } else {
                "（原 MO2 数据与 C 盘游戏文件未改动）".to_owned()
            },
            fallback_note
        );
        Ok(vec![
            AppEvent::Status(message),
            AppEvent::InstanceManager(self.instance_manager_snapshot()),
        ])
    }

    /// 诊断包 `instance.txt`：实例配置白名单字段 + 可用档案与可执行程序（不含未知节/键）。
    fn diagnostic_instance_text(&self) -> String {
        let cfg = &self.instance;
        let mut lines = vec![
            format!("当前实例配置文件：{}", self.instance_ini.display()),
            format!("数据根（base_directory）：{}", self.root.display()),
            format!("管理根：{}", self.manager_root.display()),
            format!("软件目录：{}", self.app_root.display()),
            format!("profile 名称：{}", self.profile_name),
            format!("profile 目录：{}", self.profile_dir.display()),
            format!(
                "gameName：{}",
                cfg.game_name.as_deref().unwrap_or("（未设置）")
            ),
            format!("version：{}", cfg.version.as_deref().unwrap_or("（未设置）")),
            format!(
                "gamePath：{}",
                cfg.game_path.as_deref().unwrap_or("（未设置）")
            ),
            format!(
                "selected_profile：{}",
                cfg.selected_profile.as_deref().unwrap_or("（未设置）")
            ),
            format!("language：{}", cfg.language.as_deref().unwrap_or("（未设置）")),
            format!("可用 profile（{} 个）：", self.profiles.len()),
        ];
        for p in &self.profiles {
            lines.push(format!(
                "  - {p}{}",
                if *p == self.profile_name { "（当前）" } else { "" }
            ));
        }
        lines.push(format!(
            "可执行程序（{} 个）：",
            self.state.executables.len()
        ));
        for e in &self.state.executables {
            lines.push(format!(
                "  - [{}] {} ｜ binary={} ｜ arguments={} ｜ workingDirectory={}",
                e.id, e.title, e.binary, e.arguments, e.working_directory
            ));
        }
        lines.push(format!("阶段：{:?}", self.phase));
        lines.join("\n") + "\n"
    }
}

/// `summary.txt` 内容：版本与状态摘要。
fn diagnostic_summary_text(state: &AppState) -> String {
    let mut lines = vec![
        "MOSSC 诊断包".to_owned(),
        format!("生成时间（UTC）：{}", crate::diag_package::utc_iso_now()),
        format!("软件版本：{}", crate::VERSION),
        format!("core 版本：{}", crate::CORE_VERSION),
        format!("VFS 版本：{}", crate::VFS_VERSION),
        "说明：本压缩包用于问题排查，不包含账号、API Key 或 Cookie。".to_owned(),
        String::new(),
        "========== 状态摘要 ==========".to_owned(),
    ];
    lines.extend(state.diagnostics.iter().cloned());
    lines.join("\n") + "\n"
}

/// `checks.txt` 内容：按类别列出的依赖与前置检查结果 + 其他警告。
pub fn diagnostic_checks_text(state: &AppState) -> String {
    let mut lines = vec![format!(
        "依赖与前置检查：{} 项",
        state.health.total_issues()
    )];
    if state.health.is_empty() {
        lines.push("未发现依赖、缺失或排序问题。".to_owned());
    }
    for group in &state.health.groups {
        lines.push(String::new());
        lines.push(format!(
            "【{}】{} 项",
            crate::checks::category_label(group.category),
            group.issues.len()
        ));
        for issue in &group.issues {
            lines.push(format!("- {}｜{}", issue.title, issue.detail));
        }
    }
    lines.push(String::new());
    lines.push(format!("【其他警告】{} 条", state.warnings.len()));
    for w in &state.warnings {
        lines.push(format!("- {w}"));
    }
    lines.join("\n") + "\n"
}