//! 后台任务与异步结果处理：后台扫描/虚拟 Data 重建、下载任务轮询、安装完成收尾与后台事件汇总。

use super::*;

impl AppService {
    /// 后台线程重建虚拟 Data 树（启用模组顺序变化时），零拷贝共享已扫描的分层缓存。
    pub(super) fn spawn_virtual_rebuild(&mut self, enabled: Vec<String>) {
        let dir_scans = self.caches.dir_scans.clone();
        let game_files = self
            .caches
            .game_data_files
            .clone()
            .unwrap_or_else(|| Arc::new(Vec::new()));
        let game_data_dir = self.game_dir.join("Data");
        let mods_dir = self.mods_dir.clone();
        let overwrite_dir = self.overwrite_dir.clone();
        let task = self.task_queue.enqueue(TaskKind::ConflictRescan);
        let kind = task.kind;
        let (tx, rx) = mpsc::channel::<BackgroundOutcome>();
        let thread_enabled = enabled.clone();
        let spawned = std::thread::Builder::new()
            .name("mossc-virtual".into())
            .spawn(move || {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    build_virtual_data_result(
                        &game_data_dir,
                        &game_files,
                        &mods_dir,
                        &overwrite_dir,
                        &thread_enabled,
                        &dir_scans,
                    )
                })) {
                    Ok((tree, archives)) => {
                        let _ = tx.send(BackgroundOutcome::VirtualDataReady {
                            key: enabled,
                            tree,
                            archives,
                        });
                    }
                    Err(_) => {
                        let _ = tx.send(BackgroundOutcome::VirtualDataFailed(
                            "后台线程异常终止".to_owned(),
                        ));
                    }
                }
            });
        match spawned {
            Ok(_) => {
                self.background.push(BackgroundJob { kind, task, rx });
                self.scan.virtual_job_inflight = true;
                self.state_mut().background_jobs = self.background.len();
            }
            Err(e) => {
                self.task_queue.finish(&task);
                self.load_warnings.push(format!("无法启动虚拟 Data 后台线程：{e}"));
            }
        }
    }

    /// 启动后台索引线程：递归扫描各启用模组 + 构建冲突目录/报告与虚拟 Data 树。
    pub(super) fn spawn_initial_scan(&mut self) {
        let layers = self.conflict_layers();
        let enabled = self.modlist.enabled_mods_low_to_high();
        let game_data_dir = self.game_dir.join("Data");
        let mods_dir = self.mods_dir.clone();
        let overwrite_dir = self.overwrite_dir.clone();
        let task = self.task_queue.enqueue(TaskKind::ConflictRescan);
        let kind = task.kind;
        let (tx, rx) = mpsc::channel::<BackgroundOutcome>();
        let spawned = std::thread::Builder::new()
            .name("mossc-scan".into())
            .spawn(move || {
                let started = Instant::now();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    build_prepared_scan(
                        layers,
                        enabled,
                        game_data_dir,
                        mods_dir,
                        overwrite_dir,
                    )
                }))
                .unwrap_or_else(|_| Err("后台索引线程异常终止".to_owned()));
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.;
                let result = result.map(|mut scan| {
                    scan.elapsed_ms = elapsed_ms;
                    scan
                });
                let _ = tx.send(BackgroundOutcome::ScanPrepared(result));
            });
        match spawned {
            Ok(_) => {
                self.background.push(BackgroundJob { kind, task, rx });
                self.state_mut().background_jobs = self.background.len();
            }
            Err(e) => {
                self.task_queue.finish(&task);
                self.scan.pending = false;
                self.load_warnings.push(format!("无法启动后台索引线程：{e}"));
            }
        }
    }

    pub(super) fn apply_prepared_scan(&mut self, scan: PreparedScan) {
        self.scan.elapsed_ms = Some(scan.elapsed_ms);
        self.caches.dir_scans = scan.dir_scans;
        self.caches.conflict_catalog = Some(scan.catalog);
        self.caches.catalog_members = scan.members;
        self.caches.catalog_warnings = scan.warnings;
        self.caches.conflict_report = Some(scan.report);
        self.caches.conflict_report_key = Some(scan.report_key);
        self.caches.conflict_relations = None;
        self.caches.game_plugins = scan.game_plugins;
        self.caches.game_data_files = Some(scan.game_data_files);
        self.caches.overwrite_usage = scan.overwrite_usage;
        self.caches.virtual_data = Some(scan.virtual_data);
        if !scan.dirty_plugins.is_empty() {
            self.dirty_plugins = scan.dirty_plugins;
        }
        self.caches.plugin_view = None;
        self.scan.pending = false;
        self.refresh_full();
    }

    /// 最近一次构建的状态快照。
    /// 轮询后台线程（启动监视 + 封装包预览/安装）；有结果时汇总为事件。
    pub fn poll_background_events(&mut self) -> Vec<AppEvent> {
        let mut events = Vec::new();
        let (download_events, mut state_dirty) = self.poll_download_jobs();
        events.extend(download_events);
        let launch_events = self.poll_launch_preparation();
        if !launch_events.is_empty() {
            events.extend(launch_events);
            state_dirty = true;
        }
        if self.poll_vfs_restore() {
            state_dirty = true;
        }
        let exit = self.monitor.as_ref().and_then(|m| m.try_recv_code());
        if let Some(exit) = exit {
            self.monitor = None;
            if self.phase.is_running() {
                let outcome_events = match exit {
                    Ok(code) => self.finish_launch_internal(code),
                    Err(reason) => self.finish_launch_monitor_failed(reason),
                };
                events.extend(outcome_events);
                state_dirty = true;
            }
        }
        // 收集安装后台任务消息：进度消息不结束任务，终态消息（Prepared/Installed）才结束。
        let mut virtual_retry_needed = false;
        let mut virtual_applied = false;
        let mut i = 0usize;
        while i < self.background.len() {
            let mut outcomes = Vec::new();
            let mut terminal = false;
            loop {
                match self.background[i].rx.try_recv() {
                    Ok(outcome) => {
                        let is_terminal = !matches!(
                            outcome,
                            BackgroundOutcome::InstallProgress(_)
                                | BackgroundOutcome::UninstallProgress(_)
                                | BackgroundOutcome::ModUpdateProgress(_)
                                | BackgroundOutcome::ModUpdateItem { .. }
                        );
                        outcomes.push(outcome);
                        if is_terminal {
                            terminal = true;
                            break;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        outcomes.push(BackgroundOutcome::Prepared(Err(
                            "后台任务异常中断".to_owned(),
                        )));
                        terminal = true;
                        break;
                    }
                }
            }
            if outcomes.is_empty() {
                i += 1;
                continue;
            }
            let mut finish_ok = false;
            if terminal {
                let job = self.background.remove(i);
                let was_mod_update = matches!(job.kind, TaskKind::ModUpdate);
                if was_mod_update {
                    self.mod_update_running = false;
                }
                let _ = job.task.kind;
                finish_ok = self.task_queue.finish(&job.task);
                if was_mod_update && self.background.iter().all(|j| !matches!(j.kind, TaskKind::ModUpdate)) {
                    events.push(AppEvent::ModUpdateRunning(false));
                }
            }
            for outcome in outcomes {
                match outcome {
                BackgroundOutcome::Prepared(Ok(prepared)) => {
                    if let Some(old) = self.pending_install.replace(prepared) {
                        if let Some(staging) = old.source.staging_dir() {
                            cleanup_staging_async(staging.to_path_buf());
                        }
                    }
                    if let Some(p) = self.pending_install.as_ref() {
                        events.push(AppEvent::InstallPreview(preview_to_data(
                            p.source.archive_name(),
                            &p.install_name,
                            p.conflict_with.as_deref(),
                            p.source.is_folder(),
                            &p.preview,
                        )));
                        let kind = if p.source.is_folder() { "文件夹" } else { "封装包" };
                        let conflict_hint = if p.conflict_with.is_some() {
                            "（模组列表已存在同名模组，等待选择替换/覆盖/新增）"
                        } else {
                            "（等待确认安装）"
                        };
                        events.push(AppEvent::Status(format!(
                            "已解析{kind}：{}{conflict_hint}",
                            p.source.archive_name()
                        )));
                    }
                }
                BackgroundOutcome::Prepared(Err(msg)) => {
                    events.push(AppEvent::Error(format!("解析安装来源失败：{msg}")));
                }
                BackgroundOutcome::Installed(Ok(installed)) => {
                    state_dirty = true;
                    match self.finish_install(installed) {
                        Ok(msg) => {
                            events.push(AppEvent::InstallFinished {
                                name: msg.0,
                                file_count: msg.1,
                                is_fomod: msg.2,
                                mode: msg.3,
                            });
                            events.push(AppEvent::StateUpdated(self.state.clone()));
                        }
                        Err(e) => {
                            events.push(AppEvent::Error(e.0));
                            events.push(AppEvent::StateUpdated(self.state.clone()));
                        }
                    }
                }
                BackgroundOutcome::Installed(Err(msg)) => {
                    state_dirty = true;
                    if let Some(p) = self.pending_install.take() {
                        if let Some(staging) = p.source.staging_dir() {
                            cleanup_staging_async(staging.to_path_buf());
                        }
                    }
                    events.push(AppEvent::Error(format!("安装失败：{msg}")));
                }
                BackgroundOutcome::InstallProgress(progress) => {
                    events.push(AppEvent::InstallProgress(progress));
                }
                BackgroundOutcome::UninstallProgress(progress) => {
                    events.push(AppEvent::TaskProgress(progress));
                }
                BackgroundOutcome::Uninstalled(Ok(done)) => {
                    state_dirty = true;
                    events.push(AppEvent::TaskProgressDone);
                    match self.finish_uninstalled(done) {
                        Ok(msg) => events.push(AppEvent::Status(msg)),
                        Err(e) => events.push(AppEvent::Error(e.0)),
                    }
                }
                BackgroundOutcome::Uninstalled(Err(msg)) => {
                    events.push(AppEvent::TaskProgressDone);
                    events.push(AppEvent::Error(msg));
                }
                BackgroundOutcome::NexusChecked(res) => {
                    self.nexus_link_status = match res {
                        Ok(()) => NexusLinkStatus::Ok,
                        Err(msg) => NexusLinkStatus::Failed(msg),
                    };
                    self.state_mut().nexus_link_status = self.nexus_link_status.clone();
                    state_dirty = true;
                }
                BackgroundOutcome::ModUpdateProgress(msg) => {
                    events.push(AppEvent::Status(msg));
                }
                BackgroundOutcome::ModUpdateItem { name, latest } => {
                    events.push(AppEvent::ModVersionUpdated {
                        name,
                        newest_version: latest,
                    });
                }
                BackgroundOutcome::ModUpdateChecked(res) => {
                    match res {
                        Ok((name, latest)) => {
                            self.caches.meta_cache.clear();
                            events.push(AppEvent::ModVersionUpdated {
                                name: name.clone(),
                                newest_version: latest.clone(),
                            });
                            let msg = self
                                .state
                                .mods
                                .iter()
                                .find(|m| m.name.eq_ignore_ascii_case(&name))
                                .map(|m| match m.version.as_deref() {
                                    Some(local) if mod_version_is_outdated(local, &latest) => {
                                        format!("“{name}”有新版本：{local} → {latest}")
                                    }
                                    Some(local) => {
                                        format!("“{name}”已是最新版本（{local}）")
                                    }
                                    None => format!("“{name}”最新版本：{latest}"),
                                })
                                .unwrap_or_else(|| format!("“{name}”最新版本：{latest}"));
                            events.push(AppEvent::Status(msg));
                        }
                        Err(msg) => {
                            events.push(AppEvent::Error(format!("检查更新失败：{msg}")));
                        }
                    }
                }
                BackgroundOutcome::ModUpdatesChecked { result } => {
                    match result {
                        Ok(summary) => {
                            self.caches.meta_cache.clear();
                            let mut msg = format!(
                                "更新检查完成：检查 {} 个，发现 {} 个可更新，{} 个跳过，{} 个失败",
                                summary.checked, summary.outdated, summary.skipped, summary.failed
                            );
                            if !summary.notes.is_empty() {
                                msg.push_str("（");
                                msg.push_str(&summary.notes.join("；"));
                                msg.push('）');
                            }
                            events.push(AppEvent::Status(msg));
                        }
                        Err(msg) => {
                            events.push(AppEvent::Error(format!("更新检查失败：{msg}")));
                        }
                    }
                }
                BackgroundOutcome::ScanPrepared(Ok(scan)) => {
                    if finish_ok {
                        self.apply_prepared_scan(scan);
                        events.push(AppEvent::Status(
                            "后台索引完成：冲突统计与虚拟 Data 目录已更新".into(),
                        ));
                        state_dirty = true;
                    }
                }
                BackgroundOutcome::ScanPrepared(Err(msg)) => {
                    if finish_ok {
                        self.scan.pending = false;
                        self.refresh_full();
                        events.push(AppEvent::Error(format!("后台索引失败：{msg}")));
                        state_dirty = true;
                    }
                }
                BackgroundOutcome::VirtualDataReady { key, tree, archives } => {
                    self.scan.virtual_job_inflight = false;
                    let current = self.modlist.enabled_mods_low_to_high();
                    if current == key {
                        self.caches.virtual_data = Some(CachedVirtualData {
                            key,
                            tree,
                            archives,
                        });
                        state_dirty = true;
                        virtual_applied = true;
                    } else {
                        // 后台计算期间用户又改了启用/排序：丢弃旧结果，按最新顺序再算一次。
                        state_dirty = true;
                        virtual_retry_needed = true;
                    }
                }
                BackgroundOutcome::VirtualDataFailed(msg) => {
                    self.scan.virtual_job_inflight = false;
                    self.load_warnings
                        .push(format!("虚拟 Data 后台重建失败：{msg}"));
                    events.push(AppEvent::Error(format!(
                        "虚拟 Data 后台重建失败：{msg}"
                    )));
                    state_dirty = true;
                }
                }
            }
            if !terminal {
                i += 1;
            }
        }
        if virtual_retry_needed || virtual_applied {
            self.refresh_full();
        }
        let visible_jobs = self
            .background
            .iter()
            .filter(|j| !matches!(j.kind, TaskKind::ModUpdate))
            .count();
        let jobs_changed = self.state.background_jobs != visible_jobs;
        // 仅当真实状态变化（安装完成/后台索引完成/任务数变化）时才克隆完整 AppState；
        // 纯安装进度与手动更新检查不再触发全量 UI 重建。
        if state_dirty || jobs_changed {
            self.state_mut().background_jobs = visible_jobs;
            events.push(AppEvent::StateUpdated(self.state.clone()));
        }
        self.record_recent_events(&events);
        events
    }

    /// 汇总下载任务快照，处理完成/失败/取消。
    /// 返回值第二项表示是否需要推送完整 StateUpdated（仅下载成功完成并重建了数据列表时为 true；
    /// 普通进度/速度变化只推送轻量 `DownloadTasksUpdated`，避免克隆整份状态）。
    pub(super) fn poll_download_jobs(&mut self) -> (Vec<AppEvent>, bool) {
        let mut events = Vec::new();
        let mut active: Vec<DownloadTaskData> = Vec::with_capacity(self.downloads.jobs.len());
        let mut done_indices: Vec<(usize, DownloadTaskData)> = Vec::new();
        for (i, job) in self.downloads.jobs.iter().enumerate() {
            let snap = job.snapshot();
            if snap.done {
                done_indices.push((i, snap));
            } else {
                active.push(snap);
            }
        }
        let mut any_success = false;
        if !done_indices.is_empty() {
            // 从后往前移除，避免索引失效。
            for (idx, snap) in done_indices.into_iter().rev() {
                self.downloads.jobs.remove(idx);
                if snap.succeeded {
                    any_success = true;
                    // 能完成经 N 网的解析与下载即证明 API 与链路可用，同步刷新左下角状态。
                    if !matches!(self.nexus_link_status, NexusLinkStatus::Ok) {
                        self.nexus_link_status = NexusLinkStatus::Ok;
                        self.state_mut().nexus_link_status = NexusLinkStatus::Ok;
                    }
                    let completed_meta = self.downloads.links.get(&snap.id).map(|link| DownloadMeta {
                        url: Some(link.mod_page_url()),
                        mod_id: Some(link.mod_id.to_string()),
                        mod_name: (!snap.mod_name.starts_with("模组 #"))
                            .then(|| snap.mod_name.clone()),
                        author: None,
                        version: snap.version.clone(),
                    });
                    if let Some(meta) = completed_meta {
                        self.remember_download_source(&snap.file_name, meta);
                    }
                    events.push(AppEvent::Status(format!(
                        "下载完成：{}（{}）",
                        snap.file_name,
                        format_size(snap.downloaded)
                    )));
                } else {
                    let msg = snap
                        .error
                        .clone()
                        .unwrap_or_else(|| "下载失败（未知原因）".into());
                    if snap.phase == DownloadPhase::Canceled {
                        events.push(AppEvent::Status(format!("已取消下载：{}", snap.file_name)));
                    } else {
                        events.push(AppEvent::Error(format!(
                            "下载“{}”失败：{msg}",
                            snap.file_name
                        )));
                    }
                    self.downloads.finished_tasks.push(snap);
                }
            }
        }
        // 释放了并发槽位：从批量队列拉起等待任务。
        self.pump_download_queue();
        for job in &self.downloads.jobs {
            if !active.iter().any(|t| t.id == job.id) {
                active.push(job.snapshot());
            }
        }
        let active_count = self.downloads.jobs.len();
        let queued_count = self.downloads.queue.len();
        self.state_mut().downloads_active = active_count + queued_count;
        let mut tasks = active;
        for (qid, qlink) in &self.downloads.queue {
            tasks.push(DownloadTaskData {
                id: *qid,
                mod_id: qlink.mod_id,
                file_id: qlink.file_id,
                mod_name: format!("模组 #{}", qlink.mod_id),
                file_name: format!("文件 #{}", qlink.file_id),
                version: None,
                phase: DownloadPhase::Queued,
                downloaded: 0,
                total: 0,
                speed_bps: 0,
                connections: 0,
                link_count: 0,
                error: None,
                done: false,
                succeeded: false,
            });
        }
        tasks.extend(self.downloads.finished_tasks.iter().cloned());
        let changed = tasks != self.state.download_tasks;
        self.state_mut().download_tasks = tasks.clone();
        if any_success {
            // 下载完成后重新扫描下载目录/封装包列表（其余缓存复用，速度很快）。
            self.refresh_full();
        } else if changed {
            events.push(AppEvent::DownloadTasksUpdated {
                tasks,
                active: active_count,
            });
        }
        (events, any_success)
    }

    pub(super) fn finish_install(
        &mut self,
        installed: InstalledMod,
    ) -> Result<(String, usize, bool, InstallMode), AppError> {
        let staging = self
            .pending_install
            .as_ref()
            .and_then(|p| p.source.staging_dir().map(Path::to_path_buf));
        let mut next = self.modlist.clone();
        // 替换/覆盖已有模组时保留原 modlist 条目与启停状态；新增时追加。
        let has_entry = next
            .entries()
            .iter()
            .any(|e| e.kind == EntryKind::Mod && e.name.eq_ignore_ascii_case(&installed.install_name));
        if !has_entry {
            next.append_mod(&installed.install_name, true)
                .map_err(|e| AppError(format!("追加模组条目失败：{e}")))?;
            let bytes = next.to_bytes();
            let path = self.profile_dir.join("modlist.txt");
            if let Err(e) = AtomicStore::save(&path, &bytes) {
                if !installed.existed_before {
                    let _ = mossc_vfs::remove_tree_fast(&installed.dest_dir);
                }
                return Err(AppError(format!("写入 modlist.txt 失败：{e}")));
            }
        }
        self.modlist = next;
        // 失效目标目录缓存（替换/覆盖会改变文件集合）。
        let dest = installed.dest_dir.clone();
        self.caches.dir_scans.remove(&dest);
        self.caches.top_level_scans.remove(&dest);
        self.caches.meta_cache.remove(&dest);
        self.caches.mod_dir_exists.insert(installed.install_name.clone(), true);
        self.caches.plugin_meta_cache.retain(|p, _| !p.starts_with(&dest));
        self.caches.conflict_catalog = None;
        self.caches.catalog_members.clear();
        self.caches.catalog_warnings.clear();
        self.caches.conflict_report = None;
        self.caches.conflict_report_key = None;
        self.caches.conflict_relations = None;
        self.caches.plugin_view = None;
        self.caches.virtual_data = None;
        self.pending_install = None;
        if let Some(staging) = staging {
            cleanup_staging_async(staging);
        }
        self.refresh_full();
        Ok((installed.install_name, installed.file_count, installed.is_fomod, installed.mode))
    }

}