//! 批量模组操作：批量启停、批量移入分组、批量卸载（单次操作占 1 步撤回）。

use super::super::*;

impl AppService {
    /// 批量启停多个指定模组：一次写盘并统一处理插件联动。
    pub(crate) fn cmd_set_mods_enabled(
        &mut self,
        ids: &[i64],
        enabled: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        if ids.is_empty() {
            return Err(AppError("未选择任何模组".into()));
        }
        let mut ml = self.modlist.clone();
        let mut changed_names: Vec<(String, bool)> = Vec::new();
        let mut skipped = 0usize;
        for &id in ids {
            let Ok((entry_idx, entry)) = self.resolve_entry(id) else {
                skipped += 1;
                continue;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                skipped += 1;
                continue;
            }
            if (entry.state == ModState::Enabled) == enabled {
                if !changed_names.iter().any(|(n, _)| n == &entry.name) {
                    changed_names.push((entry.name.clone(), false));
                }
                continue;
            }
            if ml
                .set_enabled(entry_idx, enabled)
                .map_err(|e| AppError(e.to_string()))?
            {
                if !changed_names.iter().any(|(n, _)| n == &entry.name) {
                    changed_names.push((entry.name.clone(), true));
                }
            }
        }
        let changed: Vec<(String, bool)> = changed_names
            .into_iter()
            .filter(|(_, changed)| *changed)
            .collect();
        if changed.is_empty() {
            return Ok(vec![AppEvent::Status(if skipped > 0 {
                format!("所选 {} 项中没有需要{}的普通模组", ids.len(), if enabled { "启用" } else { "禁用" })
            } else {
                format!("所选模组已全部处于{}状态", if enabled { "启用" } else { "禁用" })
            })]);
        }
        self.save_modlist(ml, if enabled { "批量启用模组" } else { "批量禁用模组" })?;
        let mut ptx = self.plugins_txt.clone();
        let mut ptx_changed = false;
        for (name, _) in &changed {
            let mod_plugins = top_level_plugins(&self.mods_dir.join(name));
            if mod_plugins.is_empty() {
                continue;
            }
            let optional = self
                .mod_optional_esps(name)
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect::<HashSet<_>>();
            for plugin in &mod_plugins {
                let is_optional = optional.contains(&plugin.to_ascii_lowercase());
                ptx_changed |= self.apply_plugin_state(&mut ptx, plugin, enabled, is_optional);
            }
        }
        if ptx_changed {
            self.save_plugins_txt(ptx)?;
        }
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已批量{} {} 个模组{}",
            if enabled { "启用" } else { "禁用" },
            changed.len(),
            if skipped > 0 {
                format!("（跳过 {skipped} 个不可操作项）")
            } else {
                String::new()
            }
        )))
    }

    /// 把多个普通模组移到指定分组符所在分组（紧邻分组符下方）。
    pub(crate) fn cmd_move_mods_to_group(
        &mut self,
        ids: &[i64],
        separator_id: i64,
    ) -> Result<Vec<AppEvent>, AppError> {
        if ids.is_empty() {
            return Err(AppError("未选择任何模组".into()));
        }
        let (_, sep) = self.resolve_entry(separator_id)?;
        if sep.kind != EntryKind::Separator {
            return Err(AppError(format!("“{}”不是分组符", sep.name)));
        }
        let sep_name = sep.name.clone();
        let mut names: Vec<String> = Vec::new();
        for &id in ids {
            let Ok((_, entry)) = self.resolve_entry(id) else {
                continue;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                continue;
            }
            if !names.iter().any(|n| n == &entry.name) {
                names.push(entry.name.clone());
            }
        }
        if names.is_empty() {
            return Err(AppError("所选项目中没有可移入分组的普通模组".into()));
        }
        let mut ml = self.modlist.clone();
        let mut moved = 0usize;
        for name in &names {
            let Some(sep_idx) = ml
                .entries()
                .iter()
                .position(|e| e.kind == EntryKind::Separator && e.name == sep_name)
            else {
                break;
            };
            let Some(mod_idx) = ml
                .entries()
                .iter()
                .position(|e| e.kind == EntryKind::Mod && e.name == *name)
            else {
                continue;
            };
            if sep_idx == 0 {
                continue;
            }
            let target = sep_idx - 1;
            if mod_idx != target {
                ml.move_entry(mod_idx, target)
                    .map_err(|e| AppError(e.to_string()))?;
                moved += 1;
            }
        }
        // 移入分组的模组按名称自然排序，避免逐个插到分组最前导致倒序。
        if let Some(sep_idx) = ml
            .entries()
            .iter()
            .position(|e| e.kind == EntryKind::Separator && e.name == sep_name)
        {
            ml.sort_group_mods_by_name(sep_idx)
                .map_err(|e| AppError(e.to_string()))?;
        }
        if ml.to_bytes() == self.modlist.to_bytes() {
            return Ok(vec![AppEvent::Status(format!(
                "所选模组已在分组“{sep_name}”中"
            ))]);
        }
        self.save_modlist(ml, "批量移入分组")?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已将 {moved} 个模组移入分组“{sep_name}”"
        )))
    }

    /// 批量卸载：后台线程把选中模组目录移入系统回收站并一次性更新 modlist，同时推送进度。
    pub(crate) fn cmd_uninstall_mods(&mut self, ids: &[i64]) -> Result<Vec<AppEvent>, AppError> {
        if ids.is_empty() {
            return Err(AppError("未选择任何模组".into()));
        }
        let mut targets: Vec<UninstallTarget> = Vec::new();
        let mut skipped = 0usize;
        for &id in ids {
            let Ok((_, entry)) = self.resolve_entry(id) else {
                skipped += 1;
                continue;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                skipped += 1;
                continue;
            }
            if targets.iter().any(|t| t.name == entry.name) {
                continue;
            }
            let mod_dir = self.mods_dir.join(&entry.name);
            if !mod_dir.is_dir() {
                return Err(AppError(format!("模组目录不存在，无法卸载：{}", mod_dir.display())));
            }
            targets.push(UninstallTarget {
                name: entry.name,
                dir: mod_dir,
            });
        }
        if targets.is_empty() {
            return Err(AppError("所选项目中没有可卸载的普通模组".into()));
        }
        let mut ml = self.modlist.clone();
        let mut indices: Vec<usize> = targets
            .iter()
            .filter_map(|t| {
                ml.entries()
                    .iter()
                    .position(|e| e.kind == EntryKind::Mod && e.name == t.name)
            })
            .collect();
        indices.sort_unstable();
        indices.dedup();
        for idx in indices.into_iter().rev() {
            ml.remove_entry(idx).map_err(|e| AppError(e.to_string()))?;
        }
        self.start_uninstall(targets, ml, skipped, true)
    }

    pub(crate) fn cmd_uninstall_mod(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        match entry.kind {
            EntryKind::Separator => return Err(AppError("分组符不能卸载，请使用“移除行”".into())),
            EntryKind::Unmanaged => {
                return Err(AppError(format!(
                    "“{}”是非托管条目（游戏本体/DLC），不能卸载",
                    entry.name
                )))
            }
            EntryKind::Mod => {}
        }
        if entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”是非托管条目，不能卸载", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        if !mod_dir.is_dir() {
            return Err(AppError(format!("模组目录不存在，无法卸载：{}", mod_dir.display())));
        }
        let mut ml = self.modlist.clone();
        ml.remove_entry(entry_idx)
            .map_err(|e| AppError(e.to_string()))?;
        self.start_uninstall(
            vec![UninstallTarget {
                name: entry.name,
                dir: mod_dir,
            }],
            ml,
            0,
            false,
        )
    }

    /// 启动后台卸载任务：写 modlist → 逐模组移入系统回收站（失败恢复 modlist）→ 回报终态。
    fn start_uninstall(
        &mut self,
        targets: Vec<UninstallTarget>,
        new_modlist: ModList,
        skipped: usize,
        batch: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        let original_bytes = self.modlist.to_bytes();
        let new_bytes = new_modlist.to_bytes();
        let modlist_path = self.modlist_path();
        let removed_names: Vec<String> = targets.iter().map(|t| t.name.clone()).collect();
        let removed_dirs: Vec<PathBuf> = targets.iter().map(|t| t.dir.clone()).collect();
        let removed_plugins: Vec<String> = targets
            .iter()
            .flat_map(|t| top_level_plugins(&t.dir))
            .collect();
        let subject = if batch {
            format!("{} 个模组", targets.len())
        } else {
            targets
                .first()
                .map(|t| t.name.clone())
                .unwrap_or_default()
        };
        let total = targets.len();
        let thread_subject = subject.clone();
        let (tx, rx) = mpsc::channel();
        let task = self.task_queue.enqueue(TaskKind::Uninstall);
        let spawn_result = std::thread::Builder::new()
            .name("mossc-uninstall".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<UninstallDone, String> {
                        if let Err(e) = AtomicStore::save(&modlist_path, &new_bytes) {
                            return Err(format!(
                                "写入 modlist.txt 失败（{e}），模组目录未改动"
                            ));
                        }
                        for (i, target) in targets.iter().enumerate() {
                            let percent =
                                10.0 + (i as f32 / total.max(1) as f32) * 80.0;
                            let _ = tx.send(BackgroundOutcome::UninstallProgress(
                                TaskProgressData {
                                    kind: TaskProgressKind::Uninstall,
                                    title: "正在删除模组".into(),
                                    subject: thread_subject.clone(),
                                    badge: "卸载".into(),
                                    stage: format!("正在移入系统回收站：{}", target.name),
                                    done: i,
                                    total,
                                    percent,
                                },
                            ));
                            if let Err(e) = recycle_mod_paths(std::slice::from_ref(&target.dir)) {
                                let _ = AtomicStore::save(&modlist_path, &original_bytes);
                                return Err(format!(
                                    "移入回收站失败（已恢复 modlist.txt）：{e}"
                                ));
                            }
                        }
                        let _ = tx.send(BackgroundOutcome::UninstallProgress(
                            TaskProgressData {
                                kind: TaskProgressKind::Uninstall,
                                title: "正在删除模组".into(),
                                subject: thread_subject.clone(),
                                badge: "卸载".into(),
                                stage: "正在更新模组列表".into(),
                                done: total,
                                total,
                                percent: 95.0,
                            },
                        ));
                        Ok(UninstallDone {
                            modlist: new_modlist,
                            removed_names,
                            removed_dirs,
                            removed_plugins,
                            skipped,
                            batch,
                        })
                    },
                ))
                .unwrap_or_else(|_| Err("卸载线程异常终止".to_owned()));
                let _ = tx.send(BackgroundOutcome::Uninstalled(result));
            });
        if let Err(e) = spawn_result {
            self.task_queue.finish(&task);
            return Err(AppError(format!("启动卸载线程失败：{e}")));
        }
        self.background.push(BackgroundJob {
            kind: TaskKind::Uninstall,
            task,
            rx,
        });
        self.state_mut().background_jobs = self.background.len();
        Ok(vec![
            AppEvent::TaskProgress(TaskProgressData {
                kind: TaskProgressKind::Uninstall,
                title: "正在删除模组".into(),
                subject: subject.clone(),
                badge: "卸载".into(),
                stage: "准备删除".into(),
                done: 0,
                total,
                percent: 5.0,
            }),
            AppEvent::Status(format!("正在后台删除“{subject}”…")),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    /// 后台卸载成功后提交：同步 modlist、清理插件登记与缓存并刷新界面状态。
    pub(crate) fn finish_uninstalled(&mut self, done: UninstallDone) -> Result<String, AppError> {
        self.modlist = done.modlist;
        let plugin_cleanup_error = self
            .cleanup_uninstalled_mod_plugins(&done.removed_names, &done.removed_plugins)
            .err();
        for mod_dir in &done.removed_dirs {
            self.caches.dir_scans.remove(mod_dir);
            self.caches.top_level_scans.remove(mod_dir);
            self.caches.meta_cache.remove(mod_dir);
            self.caches
                .plugin_meta_cache
                .retain(|p, _| !p.starts_with(mod_dir));
        }
        for name in &done.removed_names {
            self.caches.mod_dir_exists.remove(name);
        }
        self.caches.conflict_catalog = None;
        self.caches.catalog_members.clear();
        self.caches.catalog_warnings.clear();
        self.caches.conflict_report = None;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        self.history.clear();
        self.history.push_blocked("移除模组（已移入系统回收站）");
        self.sync_history_labels();
        let mut message = if done.batch {
            format!(
                "已批量卸载 {} 个模组（已移入系统回收站）{}",
                done.removed_names.len(),
                if done.skipped > 0 {
                    format!("，跳过 {} 个不可操作项", done.skipped)
                } else {
                    String::new()
                }
            )
        } else {
            format!(
                "已卸载模组“{}”（已移入系统回收站）",
                done.removed_names
                    .first()
                    .map(String::as_str)
                    .unwrap_or_default()
            )
        };
        if let Some(e) = plugin_cleanup_error {
            message.push_str(&format!("；清理插件登记失败：{}", e.0));
        }
        Ok(message)
    }
}

struct UninstallTarget {
    name: String,
    dir: PathBuf,
}

/// 模组目录移入系统回收站；测试构建直接删除临时夹具目录，避免污染真实回收站。
pub(super) fn recycle_mod_paths(paths: &[PathBuf]) -> Result<(), String> {
    #[cfg(test)]
    {
        for path in paths {
            if path.is_dir() {
                mossc_vfs::remove_tree_fast(path)
                    .map_err(|e| format!("删除测试模组目录失败（{}）：{e}", path.display()))?;
            } else if path.exists() {
                std::fs::remove_file(path)
                    .map_err(|e| format!("删除测试模组文件失败（{}）：{e}", path.display()))?;
            }
        }
        Ok(())
    }
    #[cfg(not(test))]
    {
        mossc_vfs::recycle_paths(paths)
    }
}
