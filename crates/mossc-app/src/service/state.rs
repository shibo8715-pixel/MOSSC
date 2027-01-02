//! 索引与状态重建：冲突目录/报告、虚拟 Data 树、插件视图、状态快照、诊断文本与统计汇总。

use super::*;
use super::helpers::*;
use crate::model::{ChangeSet, RefreshScope};

impl AppService {
    pub(super) fn conflict_layers(&self) -> Vec<ConflictLayer> {
        let mut layers: Vec<ConflictLayer> = self
            .modlist
            .enabled_mods_low_to_high()
            .into_iter()
            .map(|name| ConflictLayer {
                dir: self.mods_dir.join(&name),
                name,
            })
            .collect();
        layers.push(ConflictLayer {
            name: "Overwrite".to_owned(),
            dir: self.overwrite_dir.clone(),
        });
        layers
    }

    /// 生成冲突层缺失警告：普通模组复用目录存在性缓存，仅 Overwrite 做一次 stat。
    pub(super) fn cached_layer_warnings(&self, layers: &[ConflictLayer]) -> Vec<String> {
        let mut out = Vec::new();
        for layer in layers {
            let exists = if layer.name == "Overwrite" {
                layer.dir.is_dir()
            } else {
                self.caches
                    .mod_dir_exists
                    .get(&layer.name)
                    .copied()
                    .unwrap_or_else(|| layer.dir.is_dir())
            };
            if !exists {
                out.push(format!(
                    "[{}] 目录不存在或不是目录：{}",
                    layer.name,
                    layer.dir.display()
                ));
            }
        }
        out
    }

    /// 确保冲突目录、冲突报告与插件视图与当前 `modlist`/profile 文本一致（增量复用缓存）。
    pub(super) fn update_indexes(&mut self) -> Result<(), AppError> {
        let enabled = self.modlist.enabled_mods_low_to_high();
        let layers = self.conflict_layers();
        let names: Vec<String> = layers.iter().map(|l| l.name.clone()).collect();
        // 轻量启动阶段先跳过重型冲突索引，等待后台线程返回 PreparedScan 后一次性填充。
        if !self.scan.pending {
            if catalog_covers(&self.caches, &layers) {
                // 层顺序不变（例如只改 meta/启停插件/主题设置）时复用报告，避免重算数万条冲突关系。
                let report_is_current = self
                    .caches
                    .conflict_report_key
                    .as_deref()
                    .is_some_and(|k| k == names.as_slice());
                if !report_is_current {
                    if let Some(catalog) = self.caches.conflict_catalog.as_ref() {
                        let report = catalog.report(&names);
                        self.caches.conflict_report = Some(report);
                        self.caches.conflict_report_key = Some(names);
                        self.caches.conflict_relations = None;
                    }
                }
            } else {
                let warnings = self.cached_layer_warnings(&layers);
                let catalog = catalog_from_cached_layers_with_warnings(&layers, &mut self.caches, warnings);
                let report = catalog.report(&names);
                self.caches.conflict_report = Some(report);
                self.caches.conflict_report_key = Some(names);
                self.caches.conflict_relations = None;
            }
        }

        // 插件视图：以「启用模组低→高 + 三份 profile 文本哈希」作为键。
        let enabled_low_to_high = enabled;
        let ccc_joined = self.ccc.join("\n");
        let key = PluginViewKey {
            enabled_low_to_high: enabled_low_to_high.clone(),
            plugins_hash: hash_bytes(&self.plugins_txt.to_bytes()),
            loadorder_hash: hash_bytes(&self.loadorder.to_bytes()),
            ccc_hash: hash_bytes(ccc_joined.as_bytes()),
        };
        if self
            .caches
            .plugin_view
            .as_ref()
            .is_some_and(|v| v.key == key)
        {
            return Ok(());
        }
        let view = self.build_plugin_view(enabled_low_to_high, key)?;
        self.caches.plugin_view = Some(view);
        Ok(())
    }

    /// 统一状态刷新入口：按变更声明的范围路由到全量或增量刷新。
    pub(super) fn refresh_state(&mut self, change: ChangeSet) {
        match change.into_refresh_scope() {
            RefreshScope::None => {}
            RefreshScope::MetaDirs(dirs) => {
                if dirs.is_empty() {
                    return;
                }
                self.pending_launch = None;
                self.rebuild_state_after_meta_dirs(&dirs);
            }
            RefreshScope::Full => {
                self.pending_launch = None;
                self.rebuild_state();
            }
        }
    }

    /// 全量刷新快捷入口：所有复杂写操作统一经变更管线走这里，不再直接调用底层 `rebuild_state`。
    pub(super) fn refresh_full(&mut self) {
        self.refresh_state(ChangeSet::full());
    }

    pub(super) fn rebuild_state(&mut self) {
        // 0) 模组目录存在性并行预取（放到索引前，后续冲突警告与模组行共享同一份内存缓存）。
        let ordinary_names: Vec<String> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state != ModState::Unmanaged)
            .map(|e| e.name.clone())
            .collect();
        ensure_mod_dir_exists(
            &mut self.caches.mod_dir_exists,
            &self.mods_dir,
            &ordinary_names,
        );
        // 1) 冲突目录 + 报告 + 插件视图（增量）
        if let Err(_e) = self.update_indexes() {
            // 理论上不会失败；保底为空视图
            self.caches.conflict_report = None;
        }
        let default_report = ConflictReport::default();
        // 冲突关系只随冲突报告顺序键变化而变化；命中缓存时共享 Arc，避免每次刷新重建与深拷贝。
        let relations = {
            let report_key = self.caches.conflict_report_key.clone().unwrap_or_default();
            let cached = match self.caches.conflict_relations.as_ref() {
                Some((key, relations)) if *key == report_key => Some(relations.clone()),
                _ => None,
            };
            match cached {
                Some(relations) => relations,
                None => {
                    let relations = {
                        let report = self.caches.conflict_report.as_ref().unwrap_or(&default_report);
                        AppState::relations_from_report(report)
                    };
                    self.caches.conflict_relations = Some((report_key, relations.clone()));
                    relations
                }
            }
        };
        let report = self.caches.conflict_report.as_ref().unwrap_or(&default_report);
        let conflict_unique_files = report.unique_files;
        let conflict_files = report.conflicting_files;
        let report_warnings = report.warnings.clone();
        let conflict_stats: HashMap<String, (usize, usize)> = report
            .mods
            .iter()
            .map(|m| (m.name.clone(), (m.wins, m.loses)))
            .collect();
        let mods_with_conflicts = report
            .mods
            .iter()
            .filter(|m| m.wins > 0 || m.loses > 0)
            .count();
        let layer_count = self.modlist.enabled_mods_low_to_high().len() + 1;
        let (conflict_summary, conflict_text) = if self.scan.pending {
            let msg = "正在后台建立冲突索引与虚拟 Data 目录，完成后会自动刷新…".to_owned();
            (msg.clone(), msg)
        } else {
            let summary = format!(
                "不同文件 {} 个（唯一 {} / 冲突 {}）；冲突层 {} 个，参与冲突模组 {} 个",
                conflict_unique_files + conflict_files,
                conflict_unique_files,
                conflict_files,
                layer_count,
                mods_with_conflicts
            );
            let text = self.render_conflict_text(report, &summary);
            (summary, text)
        };

        let (plugin_rows, plugin_stats) = {
            let view = self.caches.plugin_view.as_ref();
            (
                view.map(|v| v.rows.clone()).unwrap_or_default(),
                view.map(|v| v.stats).unwrap_or_default(),
            )
        };

        // 2) 左侧模组行
        let entries: Vec<ModListEntry> = self.modlist.entries().to_vec();
        // 已停用普通模组的顶层插件清单：复用顶层目录扫描缓存（首次并行扫描缺失目录，后续零读盘）。
        let disabled_dirs: Vec<PathBuf> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state == ModState::Disabled)
            .filter(|e| self.caches.mod_dir_exists.get(&e.name).copied().unwrap_or(false))
            .map(|e| self.mods_dir.join(&e.name))
            .collect();
        ensure_top_level_scans(&mut self.caches.top_level_scans, &disabled_dirs);
        let disabled_mod_plugins: Vec<(String, Vec<String>)> = entries
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state == ModState::Disabled)
            .filter_map(|e| {
                let dir = self.mods_dir.join(&e.name);
                let files = self.caches.top_level_scans.get(&dir)?;
                let plugins = crate::checks::plugin_names_from_top_level(files);
                (!plugins.is_empty()).then(|| (e.name.clone(), plugins))
            })
            .collect();
        // meta.ini 并行预取一次，后续循环只走内存缓存（避免每次刷新 400+ 次读盘）。
        let meta_dirs: Vec<PathBuf> = ordinary_names
            .iter()
            .filter(|n| self.caches.mod_dir_exists.get(*n).copied().unwrap_or(false))
            .map(|n| self.mods_dir.join(n))
            .collect();
        self.prefetch_meta_cache(&meta_dirs);
        let len = entries.len();
        let mut mods: Vec<ModRow> = Vec::with_capacity(len + 1);
        for entry_idx in (0..len).rev() {
            let entry = &entries[entry_idx];
            let display_id = (len - 1 - entry_idx) as i64;
            let priority = (len - entry_idx) as i32;
            let (wins, loses) = conflict_stats
                .get(&entry.name)
                .copied()
                .unwrap_or((0, 0));
            match entry.kind {
                EntryKind::Separator => {
                    let key = self.separator_key(&entry.name);
                    let collapsed = self.collapsed.contains(&key);
                    mods.push(ModRow {
                        id: display_id,
                        name: entry.name.clone(),
                        detail: "分组符".into(),
                        version: None,
                        newest_version: None,
                        version_status: ModVersionStatus::Unknown,
                        notes: None,
                        priority,
                        kind: if collapsed {
                            ModKind::SeparatorCollapsed
                        } else {
                            ModKind::SeparatorExpanded
                        },
                        badge: None,
                        active: false,
                        collapsed,
                        conflict_wins: 0,
                        conflict_loses: 0,
                        related: 0,
                        hidden: false,
                        dir_exists: false,
                    });
                }
                EntryKind::Unmanaged => {
                    mods.push(ModRow {
                        id: display_id,
                        name: entry.name.clone(),
                        detail: "非托管（游戏本体/DLC）".into(),
                        version: None,
                        newest_version: None,
                        version_status: ModVersionStatus::Unknown,
                        notes: None,
                        priority,
                        kind: ModKind::Unmanaged,
                        badge: None,
                        active: false,
                        collapsed: false,
                        conflict_wins: 0,
                        conflict_loses: 0,
                        related: 0,
                        hidden: false,
                        dir_exists: false,
                    });
                }
                EntryKind::Mod => {
                    let dir = self.mods_dir.join(&entry.name);
                    let dir_exists = self
                        .caches
                        .mod_dir_exists
                        .get(&entry.name)
                        .copied()
                        .unwrap_or(false);
                    let kind = match entry.state {
                        ModState::Enabled => ModKind::Enabled,
                        ModState::Disabled => ModKind::Disabled,
                        ModState::Unmanaged => ModKind::Unmanaged,
                    };
                    let ordinary = kind.is_ordinary();
                    let mc = if ordinary && dir_exists {
                        Some(self.meta_cache_entry(&dir))
                    } else {
                        None
                    };
                    let proj = project_meta_row(dir_exists, ordinary, mc.as_ref());
                    mods.push(ModRow {
                        id: display_id,
                        name: entry.name.clone(),
                        detail: proj.detail,
                        version: proj.version,
                        newest_version: proj.newest_version,
                        version_status: proj.version_status,
                        notes: proj.notes,
                        priority,
                        kind,
                        badge: proj.badge,
                        active: ordinary && kind == ModKind::Enabled,
                        collapsed: false,
                        conflict_wins: if ordinary { wins } else { 0 },
                        conflict_loses: if ordinary { loses } else { 0 },
                        related: 0,
                        hidden: false,
                        dir_exists: ordinary && dir_exists,
                    });
                }
            }
        }
        // 虚拟 Overwrite 行固定末尾
        let overwrite_exists = self.overwrite_dir.is_dir();
        let (ow_wins, ow_loses) = conflict_stats
            .get("Overwrite")
            .copied()
            .unwrap_or((0, 0));
        mods.push(ModRow {
            id: -1,
            name: "Overwrite".into(),
            detail: if overwrite_exists {
                format!("输出目录：{}", fwd(&self.overwrite_dir))
            } else {
                format!("输出目录缺失：{}", fwd(&self.overwrite_dir))
            },
            version: None,
            newest_version: None,
            version_status: ModVersionStatus::Unknown,
            notes: None,
            priority: -1,
            kind: ModKind::Overwrite,
            badge: None,
            active: false,
            collapsed: false,
            conflict_wins: ow_wins,
            conflict_loses: ow_loses,
            related: 0,
            hidden: false,
            dir_exists: overwrite_exists,
        });

        // 3) 可执行程序（含真实图标缓存）与选择
        let icon_root = self.root.clone();
        let mut missing_icons: Vec<String> = Vec::new();
        for e in &self.instance.executables {
            if !self.caches.exe_icons.contains_key(&e.binary)
                && !missing_icons.contains(&e.binary)
            {
                missing_icons.push(e.binary.clone());
            }
        }
        if !missing_icons.is_empty() {
            let extracted = parallel_map(&missing_icons, |binary| {
                (
                    binary.clone(),
                    crate::exe_icon::executable_icon_path(binary, &icon_root),
                )
            });
            for (binary, path) in extracted {
                self.caches.exe_icons.entry(binary).or_insert(path);
            }
        }
        let exe_icons = &mut self.caches.exe_icons;
        let executables: Vec<ExecutableInfo> = self
            .instance
            .executables
            .iter()
            .map(|e| {
                let icon_path = exe_icons
                    .entry(e.binary.clone())
                    .or_insert_with(|| {
                        crate::exe_icon::executable_icon_path(&e.binary, &icon_root)
                    })
                    .clone();
                ExecutableInfo {
                    id: e.id,
                    title: e.title.clone(),
                    binary: e.binary.clone(),
                    arguments: e.arguments.clone(),
                    working_directory: e.working_directory.clone(),
                    icon_path,
                }
            })
            .collect();
        let selected_executable = resolve_selected_executable(&executables, &self.settings.executable);
        let selected_title = selected_executable
            .and_then(|i| executables.get(i))
            .map(|e| e.title.clone())
            .unwrap_or_default();

        // 4) 下载 / 存档 / 备份 / 数据页 / 封装包只读
        let downloads = self.collect_downloads();
        let download_meta = self.downloads.sources.clone();
        let download_installed = self.download_installed_map();
        let saves = self.collect_saves();
        let save_backups = self.collect_save_backups();
        let data_entries = self.collect_data_entries();
        let (data_tree, archives) = self.collect_virtual_data();
        // 外部扩展包只读一次磁盘并解析，后续状态刷新直接共享 Arc 快照。
        let ext = match &self.caches.extensions {
            Some(cached) => cached.clone(),
            None => {
                let loaded = ExtensionCaches {
                    themes: Arc::new(extensions::load_themes(&self.app_root)),
                    languages: Arc::new(extensions::load_languages(&self.app_root)),
                    tool_plugins: Arc::new(extensions::load_plugins(&self.app_root)),
                };
                self.caches.extensions = Some(loaded.clone());
                loaded
            }
        };
        let themes = ext.themes;
        let languages = ext.languages;
        let tool_plugins = ext.tool_plugins;
        let theme =
            normalize_theme_value(&self.settings.theme, &themes).unwrap_or_else(|_| "blue".into());
        let language = effective_language_from_setting(&self.settings.language, &languages);

        let profile_stats: ProfileStats = self.modlist.stats().into();
        let mod_active_count = profile_stats.enabled;
        let plugin_active_count = plugin_stats.effective_active;
        let mut warnings = self.load_warnings.clone();
        warnings.extend(report_warnings);
        let warning_count = warnings.len();
        // 依赖与前置检查：复用已预取的 meta.ini 缓存与停用模组顶层扫描缓存，刷新过程零额外读盘。
        let health = {
            let mod_metas: Vec<(&str, Option<&mossc_core::meta::ModMeta>)> = mods
                .iter()
                .filter(|m| m.kind == ModKind::Enabled && m.dir_exists)
                .map(|m| {
                    let dir = self.mods_dir.join(&m.name);
                    let meta = self
                        .caches
                        .meta_cache
                        .get(&dir)
                        .and_then(|entry| entry.meta.as_ref());
                    (m.name.as_str(), meta)
                })
                .collect();
            crate::checks::build_health_report_with_metas(
                &plugin_rows,
                &disabled_mod_plugins,
                &mod_metas,
                self.game_version.as_deref(),
            )
        };
        let ignored_warnings = self.settings.ignored_warnings.clone();
        let visible_warning_count =
            crate::model::count_visible_warnings(&health, &warnings, &ignored_warnings);
        let custom_overwrites = self.profile_settings.custom_overwrites.clone();

        self.state = Arc::new(AppState {
            data_root: self.root.clone(),
            instance_path: self.instance_ini.clone(),
            profile_name: self.profile_name.clone(),
            profile_dir: self.profile_dir.clone(),
            game_path: self.game_dir.clone(),
            mods_dir: self.mods_dir.clone(),
            overwrite_dir: self.overwrite_dir.clone(),
            profiles: self.profiles.clone(),
            executables,
            selected_executable,
            selected_executable_title: selected_title,
            mods,
            plugins: plugin_rows,
            stats: profile_stats,
            mod_active_count,
            plugin_active_count,
            mod_order_backup_count: order_backup_files(
                &self.profile_dir.join("order_backups").join("mods"),
                "modlist",
            )
            .len(),
            plugin_order_backup_count: order_backup_files(
                &self.profile_dir.join("order_backups").join("plugins"),
                "loadorder",
            )
            .len(),
            plugin_stats,
            warning_count,
            visible_warning_count,
            conflict_unique_files,
            conflict_files,
            conflict_summary,
            conflict_text,
            conflict_relations: relations,
            warnings,
            health,
            ignored_warnings,
            history_entries: self.history.views(),
            diagnostics: Vec::new(),
            downloads,
            download_tasks: {
                let mut tasks: Vec<DownloadTaskData> = self.downloads.jobs
                    .iter()
                    .map(|j| j.snapshot())
                    .collect();
                tasks.extend(self.downloads.finished_tasks.iter().cloned());
                tasks
            },
            downloads_active: self.downloads.jobs.len(),
            download_meta,
            download_installed,
            saves,
            save_backups,
            data_entries,
            data_tree,
            archives,
            theme,
            language,
            themes,
            languages,
            tool_plugins,
            nexus_username: self.settings.nexus_username.clone(),
            nexus_api_key_configured: !self.settings.nexus_api_key.trim().is_empty(),
            nexus_link_status: self.nexus_link_status.clone(),
            agent_name: self.agent.name.clone(),
            agent_link_status: self.agent.link_status.clone(),
            agent_port: self.agent.bridge.as_ref().map(|b| b.port()),
            scan_elapsed_ms: self.scan.elapsed_ms,
            initial_scan_pending: self.scan.pending,
            show_download_details: self.settings.show_download_details,
            compact_download_list: self.settings.compact_download_list,
            collapse_separators_on_start: self.settings.collapse_separators_on_start,
            show_unmanaged_mods: self.settings.show_unmanaged_mods,
            show_dirty_plugin_flags: self.settings.show_dirty_plugin_flags,
            custom_overwrites,
            safe_mode: self.safe.enabled,
            launch_preparing: self.preparing_launch.is_some(),
            safe_mode_reason: self.safe.reason.clone(),
            background_jobs: self.background.len(),
            phase: self.phase,
            running_pid: self.running_pid,
            running_title: self.running_title.clone(),
        });
        self.refresh_diagnostics_text();
    }

    /// 仅 meta.ini 被编辑时的增量状态刷新：只更新受影响模组行的版本/备注等字段并重算健康检查，
    /// 不重新扫描目录、冲突报告、虚拟 Data 树或下载/存档列表。
    pub(super) fn rebuild_state_after_meta_dirs(&mut self, dirs: &[PathBuf]) {
        if dirs.is_empty() {
            return;
        }
        let mut updates: Vec<(String, MetaCacheEntry)> = Vec::new();
        for dir in dirs {
            let entry = Self::read_meta_cache_entry(dir);
            self.caches.meta_cache.insert(dir.clone(), entry.clone());
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                updates.push((name.to_owned(), entry));
            }
        }
        let projections: Vec<(String, MetaRowProjection)> = {
            let state = &*self.state;
            updates
                .iter()
                .filter_map(|(name, entry)| {
                    let row = state
                        .mods
                        .iter()
                        .find(|m| m.name.eq_ignore_ascii_case(name) && m.kind.is_ordinary())?;
                    Some((
                        name.clone(),
                        project_meta_row(row.dir_exists, true, Some(entry)),
                    ))
                })
                .collect()
        };
        {
            let state = self.state_mut();
            for (name, proj) in &projections {
                if let Some(row) = state
                    .mods
                    .iter_mut()
                    .find(|m| m.name.eq_ignore_ascii_case(name) && m.kind.is_ordinary())
                {
                    row.detail = proj.detail.clone();
                    row.version = proj.version.clone();
                    row.newest_version = proj.newest_version.clone();
                    row.version_status = proj.version_status;
                    row.notes = proj.notes.clone();
                    row.badge = proj.badge.clone();
                }
            }
        }
        let disabled_mod_plugins: Vec<(String, Vec<String>)> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state == ModState::Disabled)
            .filter_map(|e| {
                let dir = self.mods_dir.join(&e.name);
                let files = self.caches.top_level_scans.get(&dir)?;
                let plugins = crate::checks::plugin_names_from_top_level(files);
                (!plugins.is_empty()).then(|| (e.name.clone(), plugins))
            })
            .collect();
        let (health, visible_warning_count) = {
            let state = &*self.state;
            let mod_metas: Vec<(&str, Option<&mossc_core::meta::ModMeta>)> = state
                .mods
                .iter()
                .filter(|m| m.kind == ModKind::Enabled && m.dir_exists)
                .map(|m| {
                    let dir = self.mods_dir.join(&m.name);
                    let meta = self
                        .caches
                        .meta_cache
                        .get(&dir)
                        .and_then(|entry| entry.meta.as_ref());
                    (m.name.as_str(), meta)
                })
                .collect();
            let health = crate::checks::build_health_report_with_metas(
                &state.plugins,
                &disabled_mod_plugins,
                &mod_metas,
                self.game_version.as_deref(),
            );
            let visible = crate::model::count_visible_warnings(
                &health,
                &state.warnings,
                &self.settings.ignored_warnings,
            );
            (health, visible)
        };
        let ignored_warnings = self.settings.ignored_warnings.clone();
        {
            let state = self.state_mut();
            state.health = health;
            state.visible_warning_count = visible_warning_count;
            state.ignored_warnings = ignored_warnings;
        }
        self.refresh_diagnostics_text();
    }

    pub(super) fn render_conflict_text(&self, report: &ConflictReport, summary: &str) -> String {
        let mut lines = vec![summary.to_owned()];
        lines.push(format!(
            "冲突明细（按小写路径排序，最多显示前 30 条；共 {} 条）",
            report.conflicts.len()
        ));
        for cf in report.conflicts.iter().take(30) {
            let losers = if cf.losers.len() <= 4 {
                cf.losers.join("、")
            } else {
                format!(
                    "{} 等 {} 个",
                    cf.losers.iter().take(3).cloned().collect::<Vec<_>>().join("、"),
                    cf.losers.len()
                )
            };
            lines.push(format!("{} ← {}（覆盖：{}）", cf.path, cf.winner, losers));
        }
        if report.conflicts.len() > 30 {
            lines.push(format!("… 其余 {} 条冲突已省略", report.conflicts.len() - 30));
        }
        lines.join("\n")
    }

    pub(super) fn refresh_diagnostics_text(&mut self) {
        let q = self.task_queue.stats();
        let mut lines = vec![
            format!("数据根：{}", self.root.display()),
            format!("实例配置：{}", self.instance_ini.display()),
            format!(
                "profile：{}（目录 {}）；可用 profile {} 个",
                self.state.profile_name,
                self.state.profile_dir.display(),
                self.state.profiles.len()
            ),
            format!("游戏目录：{}", self.state.game_path.display()),
            format!("模组目录：{}", self.state.mods_dir.display()),
            format!("Overwrite：{}", self.state.overwrite_dir.display()),
            match (&self.phase, self.running_pid, &self.running_title) {
                (Phase::Running, Some(pid), Some(title)) => {
                    format!("阶段：运行态（{title}，PID {pid}）— 编辑与写盘已锁定")
                }
                _ if self.preparing_launch.is_some() => {
                    "阶段：正在准备启动（映射/兼容占位/进程创建）— 编辑暂时锁定".to_owned()
                }
                _ => "阶段：编辑态".to_owned(),
            },
            format!(
                "模组：总 {} ｜ 启用 {} ｜ 禁用 {} ｜ 分组符 {} ｜ 非托管 {}",
                self.state.stats.total,
                self.state.stats.enabled,
                self.state.stats.disabled,
                self.state.stats.separators,
                self.state.stats.unmanaged
            ),
            format!(
                "插件：总 {} ｜ 生效 {} ｜ 显式启用 {} ｜ 强制加载 {} ｜ 强制启用 {} ｜ ESPFE {} ｜ 头错误 {} ｜ 缺失文件 {} ｜ 缺 Master {}",
                self.state.plugin_stats.total,
                self.state.plugin_stats.effective_active,
                self.state.plugin_stats.explicit_active,
                self.state.plugin_stats.forced_load,
                self.state.plugin_stats.forced_enabled,
                self.state.plugin_stats.espfe,
                self.state.plugin_stats.header_errors,
                self.state.plugin_stats.missing_files,
                self.state.plugin_stats.missing_masters
            ),
            format!("冲突：{}", self.state.conflict_summary),
            format!(
                "缓存：层扫描 {} 个 ｜ 冲突目录 {} ｜ 插件视图 {} ｜ meta 缓存 {} ｜ 插件头缓存 {}",
                self.caches.dir_scans.len(),
                if self.caches.conflict_catalog.is_some() { "已建立" } else { "无" },
                if self.caches.plugin_view.is_some() { "已缓存" } else { "无" },
                self.caches.meta_cache.len(),
                self.caches.plugin_meta_cache.len()
            ),
            format!(
                "后台任务：代次 {} ｜ 登记 {} ｜ 完成 {} ｜ 取消 {} ｜ 丢弃过期 {}",
                q.generation, q.enqueued, q.finished, q.canceled, q.stale_dropped
            ),
            format!("警告：{} 条", self.state.warning_count),
            format!("依赖与前置检查：{} 项", self.state.health.total_issues()),
        ];
        for w in &self.state.warnings {
            lines.push(format!("警告详情：{w}"));
        }
        for issue in self.state.health.issues() {
            lines.push(format!("检查提示：{}｜{}", issue.title, issue.detail));
        }
        self.state_mut().diagnostics = lines;
    }

    pub(super) fn collect_data_entries(&self) -> Vec<FileRow> {
        let mut rows = Vec::new();
        let (ow_files, ow_bytes) = self.caches.overwrite_usage;
        rows.push(FileRow {
            name: "Overwrite（MOSSC 输出层）".into(),
            detail: format!(
                "{} ｜ {ow_files} 个文件 · {}",
                fwd(&self.overwrite_dir),
                format_size(ow_bytes)
            ),
            is_dir: true,
            size: ow_bytes,
        });
        let data_dir = self.game_dir.join("Data");
        let mut dirs: Vec<FileRow> = Vec::new();
        let mut files: Vec<FileRow> = Vec::new();
        if let Ok(rd) = fs::read_dir(&data_dir) {
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                let Some(name) = entry.file_name().to_str().map(|s| s.to_owned()) else {
                    continue;
                };
                if ft.is_dir() {
                    dirs.push(FileRow {
                        name,
                        detail: "目录".into(),
                        is_dir: true,
                        size: 0,
                    });
                } else if ft.is_file() {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    files.push(FileRow {
                        name,
                        detail: format!("文件 · {}", format_size(size)),
                        is_dir: false,
                        size,
                    });
                }
            }
        }
        let cmp = |a: &FileRow, b: &FileRow| {
            a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.name.cmp(&b.name))
        };
        dirs.sort_by(cmp);
        files.sort_by(cmp);
        rows.extend(dirs);
        rows.extend(files);
        rows
    }

        /// 构建虚拟 Data 目录树（游戏本体 Data → 已启用模组（低→高）→ Overwrite）
        /// 以及其中的 BSA/BA2 归档列表。复用层扫描缓存；按已启用模组顺序缓存结果，
        /// 启用顺序不变（例如只改 meta/插件启停）时不重复合并数十万文件。
    pub(super) fn collect_virtual_data(&mut self) -> (Arc<VirtualDataTree>, Vec<ArchiveRow>) {
            if self.scan.pending && self.caches.virtual_data.is_none() {
                return (Arc::new(VirtualDataTree::default()), Vec::new());
            }
            let enabled = self.modlist.enabled_mods_low_to_high();
            if let Some(cache) = &self.caches.virtual_data {
                if cache.key == enabled {
                    return (cache.tree.clone(), cache.archives.clone());
                }
            }
            self.collect_virtual_data_inner(enabled)
        }

    pub(super) fn collect_virtual_data_inner(
        &mut self,
        enabled: Vec<String>,
    ) -> (Arc<VirtualDataTree>, Vec<ArchiveRow>) {
        if self.caches.game_data_files.is_none() {
            let scanned = scan_layer_fast(&self.game_dir.join("Data"));
            self.caches.game_data_files = Some(Arc::new(scanned));
        }
        if self.scan.virtual_async {
            // GUI：虚拟 Data 树较重建大（数十万文件），改为后台重建，先返回现有树保证切换操作即时响应。
            if !self.scan.virtual_job_inflight {
                self.spawn_virtual_rebuild(enabled);
            }
            if let Some(cache) = &self.caches.virtual_data {
                return (cache.tree.clone(), cache.archives.clone());
            }
            return (Arc::new(VirtualDataTree::default()), Vec::new());
        }
        let game_files = self
            .caches
            .game_data_files
            .as_ref()
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        let (tree, archives) = build_virtual_data_result(
            &self.game_dir.join("Data"),
            game_files,
            &self.mods_dir,
            &self.overwrite_dir,
            &enabled,
            &self.caches.dir_scans,
        );
        self.caches.virtual_data = Some(CachedVirtualData {
            key: enabled,
            tree: tree.clone(),
            archives: archives.clone(),
        });
        (tree, archives)
    }
}


pub(super) use super::state_build::*;

