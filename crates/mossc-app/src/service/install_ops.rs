//! 安装流程：安装预览、浏览来源、确认/切换选项、取消安装。

use super::*;
use super::helpers::*;
use std::collections::BTreeSet;

/// 记录一个 FOMOD 可见文件路径（小写、兼容 `Data/` 前缀两种写法）。
fn add_fomod_visible_path(set: &mut BTreeSet<String>, rel: &str) {
    let norm = rel.replace('\\', "/").trim().trim_start_matches('/').to_ascii_lowercase();
    if norm.is_empty() {
        return;
    }
    if let Some(stripped) = norm.strip_prefix("data/") {
        set.insert(stripped.to_owned());
        set.insert(norm);
    } else {
        set.insert(norm.clone());
        set.insert(format!("data/{norm}"));
    }
}

impl AppService {
    pub(super) fn install_job_busy(&self) -> bool {
        self.background
            .iter()
            .any(|j| matches!(j.kind, TaskKind::Install))
    }

    /// 收集 FOMOD `fileDependency` 判定所需的当前虚拟 Data 可见文件集合：
    /// 游戏本体 Data、游戏根目录顶层文件（如 SkyrimSE.exe，用于自动识别游戏版本）、
    /// 已启用模组与 Overwrite 的扫描结果；复用目录扫描缓存，未扫描的层即时补扫一次。
    fn fomod_existing_files(&mut self) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let game_files = match &self.caches.game_data_files {
            Some(v) => v.clone(),
            None => {
                let v = Arc::new(scan_layer_fast(&self.game_dir.join("Data")));
                self.caches.game_data_files = Some(v.clone());
                v
            }
        };
        for rel in game_files.iter() {
            add_fomod_visible_path(&mut set, rel);
        }
        if let Ok(rd) = fs::read_dir(&self.game_dir) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    if let Some(name) = e.file_name().to_str() {
                        add_fomod_visible_path(&mut set, name);
                    }
                }
            }
        }
        let enabled = self.modlist.enabled_mods_low_to_high();
        for name in enabled {
            let dir = self.mods_dir.join(&name);
            if !self.caches.dir_scans.contains_key(&dir) {
                let scanned = scan_layer_fast(&dir);
                self.caches.dir_scans.insert(dir.clone(), Arc::new(scanned));
            }
            if let Some(list) = self.caches.dir_scans.get(&dir).cloned() {
                for rel in list.iter() {
                    add_fomod_visible_path(&mut set, rel);
                }
            }
        }
        if !self.caches.dir_scans.contains_key(&self.overwrite_dir) {
            let scanned = scan_layer_fast(&self.overwrite_dir);
            self.caches.dir_scans.insert(self.overwrite_dir.clone(), Arc::new(scanned));
        }
        if let Some(list) = self.caches.dir_scans.get(&self.overwrite_dir).cloned() {
            for rel in list.iter() {
                add_fomod_visible_path(&mut set, rel);
            }
        }
        set
    }

    /// 后台解压并解析封装包（仅生成预览，不写模组目录）。
    pub(super) fn cmd_preview_install(&mut self, file_name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        if self.install_job_busy() {
            return Err(AppError("已有安装任务进行中，请稍候".into()));
        }
        let archive = self.root.join("downloads").join(&file_name);
        if !archive.is_file() {
            return Err(AppError(format!("下载目录中不存在封装包：{file_name}")));
        }
        if !crate::install::is_supported_archive_name(&file_name) {
            return Err(AppError("当前仅支持 .zip / .7z / .rar 压缩包".into()));
        }
        self.start_preview_archive(archive, file_name)
    }

    /// 从资源管理器选择任意位置的 .zip 作为安装源。
    pub(super) fn cmd_preview_install_archive(
        &mut self,
        path: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        if self.install_job_busy() {
            return Err(AppError("已有安装任务进行中，请稍候".into()));
        }
        let archive = PathBuf::from(path.trim());
        if !archive.is_file() {
            return Err(AppError(format!("所选路径不是压缩包：{}", archive.display())));
        }
        if !archive
            .file_name()
            .and_then(|e| e.to_str())
            .is_some_and(crate::install::is_supported_archive_name)
        {
            return Err(AppError("当前仅支持 .zip / .7z / .rar 压缩包".into()));
        }
        let label = archive
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| archive.to_string_lossy().to_string());
        self.start_preview_archive(archive, label)
    }

    fn start_preview_archive(
        &mut self,
        archive: PathBuf,
        label: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let existing = self.existing_mods();
        let fomod_files = self.fomod_existing_files();
        let source_meta = self.install_source_meta(&label);
        let work_base = self.root.join("downloads");
        self.start_preview_job("解析压缩包", &label, move || {
            prepare_archive(&archive, &existing, &fomod_files, source_meta, &work_base)
        })
    }

    /// 安装预览的统一后台任务入口：清理旧预览、登记 Install 任务并返回一致的进行中事件。
    fn start_preview_job<F>(
        &mut self,
        verb: &str,
        label: &str,
        prepare: F,
    ) -> Result<Vec<AppEvent>, AppError>
    where
        F: FnOnce() -> Result<PreparedInstall, String> + Send + 'static,
    {
        if let Some(old) = self.pending_install.take() {
            if let Some(staging) = old.source.staging_dir() {
                cleanup_staging_async(staging.to_path_buf());
            }
        }
        let (tx, rx) = mpsc::channel();
        let task = self.task_queue.enqueue(TaskKind::Install);
        std::thread::spawn(move || {
            let result = prepare();
            let _ = tx.send(BackgroundOutcome::Prepared(result));
        });
        self.background.push(BackgroundJob {
            kind: TaskKind::Install,
            task,
            rx,
        });
        self.state_mut().background_jobs = self.background.len();
        Ok(vec![
            AppEvent::Status(format!("正在后台{verb}：{label}…")),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    /// 自定义安装：打开应用内“资源管理器视角”选择弹窗（跟随管理器主题，无外部窗口）。
    /// `None` 从默认起始目录开始；`Some(path)` 浏览指定目录（用于导航/测试）。
    pub(super) fn cmd_browse_install_folder(&mut self, path: Option<String>) -> Result<Vec<AppEvent>, AppError> {
        let dir = path
            .map(PathBuf::from)
            .unwrap_or_else(|| default_install_browse_dir(&self.root));
        let picker = explore_directory_with_places(&dir, PickerPurpose::InstallMod, &self.root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    /// 自定义安装：后台解析用户所选 Mod 文件夹（只读，不写模组目录）。
    pub(super) fn cmd_preview_install_folder(&mut self, path: String) -> Result<Vec<AppEvent>, AppError> {
        if self.install_job_busy() {
            return Err(AppError("已有安装任务进行中，请稍候".into()));
        }
        let folder = PathBuf::from(path.trim());
        if !folder.is_dir() {
            return Err(AppError(format!("所选路径不是文件夹：{}", folder.display())));
        }
        let existing = self.existing_mods();
        let fomod_files = self.fomod_existing_files();
        let label = folder
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| folder.to_string_lossy().to_string());
        self.start_preview_job("解析文件夹", &label, move || {
            prepare_folder(&folder, &existing, &fomod_files)
        })
    }

    pub(super) fn cmd_confirm_install(
        &mut self,
        mode: InstallMode,
        custom_name: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        if self.install_job_busy() {
            return Err(AppError("安装任务正在运行，请稍候".into()));
        }
        let Some(prepared) = self.pending_install.clone() else {
            return Err(AppError("当前没有待确认的安装预览".into()));
        };
        // 新增模式：支持用户在命名弹窗中自定义名称（空白/非法/保留名拒绝）。
        let custom_new_name: Option<String> = match mode {
            InstallMode::New => match custom_name.as_deref().map(str::trim) {
                Some(raw) if !raw.is_empty() => {
                    let sanitized = sanitize_mod_name(raw);
                    if sanitized.eq_ignore_ascii_case("Overwrite")
                        || sanitized.ends_with("_separator")
                        || sanitized == "."
                        || sanitized == ".."
                    {
                        return Err(AppError(format!("模组名称不可使用保留名：{sanitized}")));
                    }
                    Some(sanitized)
                }
                Some(_) => return Err(AppError("模组名称不能为空".into())),
                None => None,
            },
            InstallMode::Replace | InstallMode::Merge => None,
        };
        let existing = self.existing_mod_names();
        // 命名弹窗中输入了已有模组名（忽略大小写）：不直接按新增安装并自动加 -2，
        // 而是把冲突目标回传给界面，进入 替换 / 覆盖 / 新增 选择流程。
        if let Some(new_name) = custom_new_name.as_deref() {
            if let Some(existing_name) = existing
                .iter()
                .find(|n| n.trim().eq_ignore_ascii_case(new_name.trim()))
                .cloned()
            {
                if let Some(pending) = self.pending_install.as_mut() {
                    pending.conflict_with = Some(existing_name.clone());
                }
                return Ok(vec![
                    AppEvent::Status(format!(
                        "模组列表已存在同名模组“{existing_name}”，请选择替换、覆盖或新增"
                    )),
                    AppEvent::InstallNameConflict {
                        existing: existing_name,
                    },
                ]);
            }
        }
        let mods_dir = self.mods_dir.clone();
        let (tx, rx) = mpsc::channel();
        let task = self.task_queue.enqueue(TaskKind::Install);
        let progress_name = match mode {
            InstallMode::Replace | InstallMode::Merge => prepared
                .conflict_with
                .clone()
                .unwrap_or_else(|| prepared.install_name.clone()),
            InstallMode::New => custom_new_name
                .clone()
                .unwrap_or_else(|| prepared.install_name.clone()),
        };
        let is_fomod = prepared.preview.is_fomod;
        let install_custom_name = custom_new_name.clone();
        std::thread::spawn(move || {
            let send_progress = |tx: &mpsc::Sender<BackgroundOutcome>,
                                 stage: &str,
                                 done: usize,
                                 total: usize,
                                 percent: f32| {
                let _ = tx.send(BackgroundOutcome::InstallProgress(InstallProgressData {
                    name: progress_name.clone(),
                    mode,
                    is_fomod,
                    stage: stage.to_owned(),
                    done,
                    total,
                    percent,
                }));
            };
            send_progress(&tx, "准备安装", 0, 0, 0.0);
            if prepared.source.extraction_pending() {
                send_progress(&tx, "解压封装包", 0, 0, 0.0);
            }
            let mut last_progress: (String, i32) = (String::new(), -1);
            let result = install_prepared_with_progress(
                &mods_dir,
                &prepared,
                mode,
                &existing,
                install_custom_name.as_deref(),
                &mut |stage, done, total| {
                    let percent = if total > 0 {
                        ((done.min(total) as f64 / total as f64) * 100.0).floor() as i32
                    } else {
                        0
                    };
                    if last_progress.0 != stage
                        || last_progress.1 != percent
                        || done == total
                    {
                        last_progress = (stage.to_owned(), percent);
                        send_progress(&tx, stage, done, total, percent as f32);
                    }
                },
            );
            if result.is_ok() {
                send_progress(&tx, "写入模组信息", 1, 1, 100.0);
            }
            let _ = tx.send(BackgroundOutcome::Installed(result));
        });
        self.background.push(BackgroundJob {
            kind: TaskKind::Install,
            task,
            rx,
        });
        self.state_mut().background_jobs = self.background.len();
        let mode_label = match mode {
            InstallMode::New => "新增",
            InstallMode::Replace => "替换",
            InstallMode::Merge => "覆盖",
        };
        Ok(vec![
            AppEvent::Status(format!("正在后台安装（{mode_label}）…")),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    pub(super) fn cmd_toggle_install_option(
        &mut self,
        step: usize,
        group: usize,
        plugin: usize,
    ) -> Result<Vec<AppEvent>, AppError> {
        if self.install_job_busy() {
            return Err(AppError("安装任务正在运行，暂时无法修改选项".into()));
        }
        let Some(prepared) = self.pending_install.as_mut() else {
            return Err(AppError("当前没有待确认的安装预览".into()));
        };
        toggle_fomod_option(prepared, step, group, plugin).map_err(AppError)?;
        let preview = preview_to_data(
            prepared.source.archive_name(),
            &prepared.install_name,
            prepared.conflict_with.as_deref(),
            prepared.source.is_folder(),
            &prepared.preview,
        );
        Ok(vec![AppEvent::InstallPreview(preview)])
    }

    pub(super) fn cmd_cancel_install(&mut self) -> Result<Vec<AppEvent>, AppError> {
        if self.install_job_busy() {
            return Err(AppError("安装任务正在运行，无法取消".into()));
        }
        if let Some(p) = self.pending_install.take() {
            if let Some(staging) = p.source.staging_dir() {
                // 解压预览可能有上万个文件，后台删除，避免取消时界面卡死。
                cleanup_staging_async(staging.to_path_buf());
            }
        }
        self.state_mut().background_jobs = self.background.len();
        Ok(vec![
            AppEvent::Status("已取消安装预览".into()),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }
}
