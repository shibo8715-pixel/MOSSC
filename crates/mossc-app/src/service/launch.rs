//! 可执行程序配置与运行链路：编辑/保存可执行项、启动预览、运行态进入与结束、启动诊断。
//! VFS 会话与映射预热/增量切换在 `service/vfs.rs`，MO2 兼容占位在 `crate::mo2_compat`。

use super::*;
use super::helpers::*;

/// 最近一次受管程序的退出结果（诊断展示：区分真实退出码与监视线程失败）。
#[derive(Debug, Clone)]
pub(super) struct LaunchExitRecord {
    pub title: String,
    pub outcome: Result<u32, String>,
}

/// 最近一次启动分段耗时（毫秒，诊断面板展示）。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct LaunchTiming {
    pub total_ms: f64,
    pub plan_ms: f64,
    pub mapping_ms: f64,
    pub compat_ms: f64,
    pub spawn_ms: f64,
    pub mapping_reused: bool,
}

enum LaunchPrepareStage {
    Mapping(LaunchMappingTask),
    WaitCompat { started: Instant },
    /// 瞬态占位：调用 `issue_launch_spawn` 前使用，不会停留在该阶段。
    Starting,
    Spawning {
        rx: mpsc::Receiver<Result<mossc_vfs::SpawnedProcess, VfsError>>,
        started: Instant,
    },
}

/// 正在准备启动的请求：计划构建、映射准备、兼容占位与进程创建全程非阻塞，
/// 由 `poll_launch_preparation` 在界面轮询中推进；期间锁定编辑命令，避免状态竞争。
pub(super) struct PreparingLaunch {
    plan: LaunchPlan,
    started: Instant,
    plan_ms: f64,
    stage: LaunchPrepareStage,
    mapping_ms: f64,
    mapping_reused: bool,
    compat_ms: f64,
    /// 最近一次上报给进度弹窗的阶段与百分比（避免轮询重复刷新弹窗）。
    progress_stage: String,
    progress_percent: f32,
}

impl PreparingLaunch {
    fn emit_progress(&mut self, events: &mut Vec<AppEvent>, stage: &str, percent: f32) {
        let pct = percent.clamp(0.0, 100.0);
        if self.progress_stage == stage && (self.progress_percent - pct).abs() < 0.1 {
            return;
        }
        self.progress_stage = stage.to_owned();
        self.progress_percent = pct;
        events.push(AppEvent::TaskProgress(TaskProgressData {
            kind: TaskProgressKind::Launch,
            title: "正在启动程序".into(),
            subject: self.plan.executable_title.clone(),
            badge: "启动".into(),
            stage: stage.to_owned(),
            done: 0,
            total: 0,
            percent: pct,
        }));
    }
}

/// 启动前的可执行文件存在性与 PE 头校验（只读少量文件元数据/文件头，不扫映射源）。
fn validate_launch_binary(plan: &LaunchPlan) -> Result<(), AppError> {
    let binary = Path::new(&plan.executable_binary);
    if !binary.is_file() {
        return Err(AppError(format!(
            "可执行程序不存在：{}",
            plan.executable_binary
        )));
    }
    if !is_valid_windows_executable(binary) {
        return Err(AppError(format!(
            "可执行程序不是有效的 Windows 可执行文件（缺少 MZ/PE 头）：{}",
            plan.executable_binary
        )));
    }
    Ok(())
}

impl AppService {
    // ───────────────────────── 可执行程序配置 ─────────────────────────

    pub(super) fn cmd_select_executable(&mut self, index: usize) -> Result<Vec<AppEvent>, AppError> {
        let exe = self
            .state
            .executables
            .get(index)
            .ok_or_else(|| AppError(format!("可执行程序序号无效：{index}")))?;
        let title = exe.title.clone();
        let new_settings = LauncherSettings {
            executable: title.clone(),
            ..self.settings.clone()
        };
        LauncherSettings::save(&self.settings_root, &new_settings)?;
        self.settings = new_settings;
        self.pending_launch = None;
        // 仅更新选中项，不重扫模组/冲突/下载等无关数据。
        self.state_mut().selected_executable = Some(index);
        self.state_mut().selected_executable_title = title.clone();
        Ok(self.ok_state(format!("已选择可执行程序“{title}”")))
    }

    pub(super) fn cmd_load_executable_editor(&mut self, index: usize) -> Result<Vec<AppEvent>, AppError> {
        let info = self
            .state
            .executables
            .get(index)
            .cloned()
            .ok_or_else(|| AppError(format!("可执行程序序号无效：{index}")))?;
        let output_mod = self
            .profile_settings
            .custom_overwrites
            .get(&info.title)
            .cloned();
        Ok(vec![AppEvent::ExecutableEditor(ExecutableEditorData {
            index: Some(index),
            title: info.title,
            binary: info.binary,
            arguments: info.arguments,
            working_directory: info.working_directory,
            output_mod,
        })])
    }

    /// 收集当前实例可选的普通模组名（供“输出到模组”校验与自动补全）。
    fn collect_mod_names_for_overwrites(&self) -> Vec<String> {
        let mut mod_names: Vec<String> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state != ModState::Unmanaged)
            .map(|e| e.name.clone())
            .collect();
        if let Ok(rd) = fs::read_dir(&self.mods_dir) {
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if !ft.is_dir() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(|s| s.to_owned()) else {
                    continue;
                };
                // 分隔符占位目录不是真实模组，不进入“输出到模组”候选。
                if crate::prefix_core::is_separator_name(&name) {
                    continue;
                }
                if !mod_names.iter().any(|m| m.eq_ignore_ascii_case(&name)) {
                    mod_names.push(name);
                }
            }
        }
        mod_names
    }

    /// 生成不与现有程序重名的新程序标题建议。
    fn unique_executable_title(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "新程序" } else { base };
        if !self
            .instance
            .executables
            .iter()
            .any(|e| e.title.eq_ignore_ascii_case(base))
        {
            return base.to_owned();
        }
        for n in 2..10_000u32 {
            let candidate = format!("{base} ({n})");
            if !self
                .instance
                .executables
                .iter()
                .any(|e| e.title.eq_ignore_ascii_case(&candidate))
            {
                return candidate;
            }
        }
        base.to_owned()
    }

    /// 打开内置文件选择器，为“添加程序”选择 .exe 文件。
    pub(super) fn cmd_browse_executable_binary(
        &mut self,
        path: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let dir = path
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.state
                    .selected_executable_info()
                    .and_then(|e| Path::new(&e.binary).parent().map(Path::to_path_buf))
                    .filter(|p| p.is_dir())
            })
            .unwrap_or_else(|| {
                if self.game_dir.is_dir() {
                    self.game_dir.clone()
                } else {
                    self.root.clone()
                }
            });
        let picker = explore_directory_with_places(&dir, PickerPurpose::ExecutableBinary, &self.root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    /// 打开“新增可执行程序”编辑框（可预填 .exe 路径）。
    pub(super) fn cmd_new_executable(
        &mut self,
        binary: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let raw = binary.as_deref().map(str::trim).unwrap_or("");
        let data = if raw.is_empty() {
            ExecutableEditorData {
                index: None,
                title: String::new(),
                binary: String::new(),
                arguments: String::new(),
                working_directory: String::new(),
                output_mod: None,
            }
        } else {
            let norm = normalize_windows_path_str(raw);
            let path = Path::new(&norm);
            let base_title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            let title = self.unique_executable_title(&base_title);
            let workdir = path
                .parent()
                .map(|p| normalize_windows_path_str(&p.to_string_lossy()))
                .unwrap_or_default();
            ExecutableEditorData {
                index: None,
                title,
                binary: norm,
                arguments: String::new(),
                working_directory: workdir,
                output_mod: None,
            }
        };
        Ok(vec![AppEvent::ExecutableEditor(data)])
    }

    /// 从数据页的程序文件打开新增可执行程序编辑框（解析生效来源的真实磁盘路径）。
    pub(super) fn cmd_new_executable_from_data(
        &mut self,
        path: String,
        source: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let full = self.resolve_data_source_path(&path, &source)?;
        if !full.is_file() {
            return Err(AppError(format!("程序文件不存在：{}", full.display())));
        }
        self.cmd_new_executable(Some(full.to_string_lossy().to_string()))
    }

    /// 保存新增的可执行程序：写入实例配置 `[customExecutables]`，可选写入自定义输出模组。
    pub(super) fn cmd_add_executable(
        &mut self,
        title: String,
        binary: String,
        arguments: String,
        working_directory: String,
        output_mod: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let new_title = title.trim().to_owned();
        let new_binary = binary.trim().to_owned();
        let new_working = working_directory.trim().to_owned();
        if new_title.is_empty() {
            return Err(AppError("程序标题不能为空".into()));
        }
        if new_binary.is_empty() {
            return Err(AppError("程序路径不能为空".into()));
        }
        for exe in &self.instance.executables {
            if exe.title.eq_ignore_ascii_case(&new_title) {
                return Err(AppError(format!("已存在同名可执行程序：{new_title}")));
            }
        }
        let mod_names = self.collect_mod_names_for_overwrites();
        let normalized_output = output_mod.and_then(|s| {
            let t = s.trim().to_owned();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        });
        let old_instance_bytes = self.instance_file.to_bytes();
        let old_profile_bytes = self.profile_file.to_bytes();
        let mut new_instance = self.instance_file.clone();
        let edit = ExecutableEdit::new(&new_title, &new_binary, &arguments, &new_working);
        new_instance
            .add_executable(&edit)
            .map_err(|e| AppError(e.to_string()))?;
        let mut new_profile = self.profile_file.clone();
        let profile_changed = new_profile
            .set_custom_overwrite(&new_title, normalized_output.as_deref(), &mod_names)
            .map_err(|e| AppError(e.to_string()))?;
        let mut new_settings = self.settings.clone();
        let mut settings_changed = false;
        if self.instance.executables.is_empty() && new_settings.executable.trim().is_empty() {
            new_settings.executable = new_title.clone();
            settings_changed = true;
        }
        AtomicStore::save(&self.instance_ini, &new_instance.to_bytes())
            .map_err(|e| AppError(format!("写入 {} 失败：{e}", INSTANCE_INI_FILE)))?;
        let profile_settings_path = self.profile_dir.join("settings.ini");
        if profile_changed {
            if let Err(e) = AtomicStore::save(&profile_settings_path, &new_profile.to_bytes()) {
                let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
                return Err(AppError(format!("写入 profile settings.ini 失败，已回滚：{e}")));
            }
        }
        if settings_changed {
            if let Err(e) = LauncherSettings::save(&self.settings_root, &new_settings) {
                let _ = AtomicStore::save(&profile_settings_path, &old_profile_bytes);
                let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
                return Err(AppError(format!("写入 settings.toml 失败，已回滚：{e}")));
            }
            self.settings = new_settings;
        }
        self.instance_file = new_instance;
        self.instance = self.instance_file.config();
        self.profile_file = new_profile;
        self.profile_settings = self.profile_file.settings();
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已添加可执行程序“{new_title}”")))
    }

    /// 从当前实例的可执行程序列表中移除指定程序（不删除磁盘文件）。
    pub(super) fn cmd_remove_executable(&mut self, index: usize) -> Result<Vec<AppEvent>, AppError> {
        let info = self
            .state
            .executables
            .get(index)
            .cloned()
            .ok_or_else(|| AppError(format!("可执行程序序号无效：{index}")))?;
        if self.instance.executable(info.id).is_none() {
            return Err(AppError("当前实例配置中找不到该可执行程序".into()));
        }
        let old_instance_bytes = self.instance_file.to_bytes();
        let old_profile_bytes = self.profile_file.to_bytes();
        let mut new_instance = self.instance_file.clone();
        new_instance
            .remove_executable(info.id)
            .map_err(|e| AppError(e.to_string()))?;
        let mut new_profile = self.profile_file.clone();
        let profile_changed = new_profile
            .set_custom_overwrite(&info.title, None, &[])
            .unwrap_or(false);
        let mut new_settings = self.settings.clone();
        let mut settings_changed = false;
        if new_settings.executable.eq_ignore_ascii_case(&info.title) {
            let fallback = new_instance
                .config()
                .executables
                .first()
                .map(|e| e.title.clone())
                .unwrap_or_default();
            new_settings.executable = fallback;
            settings_changed = true;
        }
        AtomicStore::save(&self.instance_ini, &new_instance.to_bytes())
            .map_err(|e| AppError(format!("写入 {} 失败：{e}", INSTANCE_INI_FILE)))?;
        let profile_settings_path = self.profile_dir.join("settings.ini");
        if profile_changed {
            if let Err(e) = AtomicStore::save(&profile_settings_path, &new_profile.to_bytes()) {
                let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
                return Err(AppError(format!("写入 profile settings.ini 失败，已回滚：{e}")));
            }
        }
        if settings_changed {
            if let Err(e) = LauncherSettings::save(&self.settings_root, &new_settings) {
                let _ = AtomicStore::save(&profile_settings_path, &old_profile_bytes);
                let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
                return Err(AppError(format!("写入 settings.toml 失败，已回滚：{e}")));
            }
            self.settings = new_settings;
        }
        self.instance_file = new_instance;
        self.instance = self.instance_file.config();
        self.profile_file = new_profile;
        self.profile_settings = self.profile_file.settings();
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已卸载可执行程序“{}”（仅从实例配置移除，不会删除磁盘文件）",
            info.title
        )))
    }

    pub(super) fn cmd_save_executable(
        &mut self,
        index: usize,
        title: String,
        binary: String,
        arguments: String,
        working_directory: String,
        output_mod: Option<String>,
    ) -> Result<Vec<AppEvent>, AppError> {
        let info = self
            .state
            .executables
            .get(index)
            .cloned()
            .ok_or_else(|| AppError(format!("可执行程序序号无效：{index}")))?;
        let old_title = info.title.clone();
        let new_title = title.trim().to_owned();
        let new_binary = binary.trim().to_owned();
        let new_working = working_directory.trim().to_owned();
        if new_title.is_empty() {
            return Err(AppError("程序标题不能为空".into()));
        }
        if new_binary.is_empty() {
            return Err(AppError("程序路径不能为空".into()));
        }
        // 重名检查（不区分大小写，排除自身）
        for (i, exe) in self.instance.executables.iter().enumerate() {
            if i != index && exe.title.eq_ignore_ascii_case(&new_title) {
                return Err(AppError(format!("已存在同名可执行程序：{new_title}")));
            }
        }
        let mod_names = self.collect_mod_names_for_overwrites();
        let normalized_output = output_mod.and_then(|s| {
            let t = s.trim().to_owned();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        });

        let old_instance_bytes = self.instance_file.to_bytes();
        let old_profile_bytes = self.profile_file.to_bytes();

        let mut new_instance = self.instance_file.clone();
        let edit = ExecutableEdit::new(&new_title, &new_binary, &arguments, &new_working);
        new_instance
            .set_executable(info.id, &edit)
            .map_err(|e| AppError(e.to_string()))?;
        let mut new_profile = self.profile_file.clone();
        if new_title != old_title {
            new_profile
                .rename_overwrite_executable(&old_title, &new_title, &mod_names)
                .map_err(|e| AppError(e.to_string()))?;
        }
        new_profile
            .set_custom_overwrite(&new_title, normalized_output.as_deref(), &mod_names)
            .map_err(|e| AppError(e.to_string()))?;

        let mut new_settings = self.settings.clone();
        let mut settings_changed = false;
        if new_title != old_title && new_settings.executable == old_title {
            new_settings.executable = new_title.clone();
            settings_changed = true;
        }

        // 先原子写实例配置，再写 profile settings.ini，最后写 settings.toml（失败回滚先前写入）。
        AtomicStore::save(&self.instance_ini, &new_instance.to_bytes())
            .map_err(|e| AppError(format!("写入 {} 失败：{e}", INSTANCE_INI_FILE)))?;
        let profile_settings_path = self.profile_dir.join("settings.ini");
        if let Err(e) = AtomicStore::save(&profile_settings_path, &new_profile.to_bytes()) {
            let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
            return Err(AppError(format!("写入 profile settings.ini 失败，已回滚：{e}")));
        }
        if settings_changed {
            if let Err(e) = LauncherSettings::save(&self.settings_root, &new_settings) {
                let _ = AtomicStore::save(&profile_settings_path, &old_profile_bytes);
                let _ = AtomicStore::save(&self.instance_ini, &old_instance_bytes);
                return Err(AppError(format!("写入 settings.toml 失败，已回滚：{e}")));
            }
            self.settings = new_settings;
        }
        self.instance_file = new_instance;
        self.instance = self.instance_file.config();
        self.profile_file = new_profile;
        self.profile_settings = self.profile_file.settings();
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已保存可执行程序“{new_title}”")))
    }

    // ───────────────────────── 启动与运行态 ─────────────────────────

    pub(super) fn selected_executable_entry(&self) -> Result<ExecutableEntry, AppError> {
        let idx = self
            .state
            .selected_executable
            .or_else(|| {
                self.instance
                    .executables
                    .iter()
                    .position(|e| e.title.eq_ignore_ascii_case("SKSE"))
            })
            .or_else(|| {
                if self.instance.executables.is_empty() {
                    None
                } else {
                    Some(0)
                }
            })
            .ok_or_else(|| AppError("实例配置中没有可执行程序".into()))?;
        self.instance
            .executables
            .get(idx)
            .cloned()
            .ok_or_else(|| AppError("当前选中的可执行程序不存在，请重新选择".into()))
    }

    pub(super) fn launch_context(&self) -> LaunchContext {
        LaunchContext {
            mods_dir: fwd(&self.mods_dir),
            overwrite_dir: fwd(&self.overwrite_dir),
            profile_dir: fwd(&self.profile_dir),
            game_config_dir: fwd(&self.game_config_dir),
            game_dir: fwd(&self.game_dir),
            local_appdata_dir: fwd(&self.local_appdata_dir),
            documents_dir: fwd(&self.documents_dir),
        }
    }

    pub(super) fn cmd_run(&mut self) -> Result<Vec<AppEvent>, AppError> {
        if self.preparing_launch.is_some() {
            return Err(AppError("正在准备启动，请稍候".into()));
        }
        let started = Instant::now();
        let exe = self.selected_executable_entry()?;
        let ctx = self.launch_context();
        let mut plan = build_launch_plan(&ctx, &self.modlist, &self.profile_settings, &exe);
        plan.working_directory = crate::launch::effective_working_directory(
            &plan.executable_binary,
            &plan.working_directory,
        );
        // 热路径只做纯内存安全校验与可执行文件头检查（不逐条扫映射源磁盘）。
        crate::launch::validate_launch_plan(&plan)?;
        validate_launch_binary(&plan)?;
        let plan_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.begin_preparing_launch(plan, started, plan_ms)
    }

    pub(super) fn cmd_launch_confirmed(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let Some(plan) = self.pending_launch.take() else {
            return Err(AppError("没有等待确认的启动计划，请先点击运行".into()));
        };
        if self.preparing_launch.is_some() {
            return Err(AppError("正在准备启动，请稍候".into()));
        }
        let started = Instant::now();
        crate::launch::validate_launch_plan(&plan)?;
        validate_launch_binary(&plan)?;
        let plan_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.begin_preparing_launch(plan, started, plan_ms)
    }

    /// 创建非阻塞启动准备状态机并立即返回事件，不在界面线程等待映射/兼容占位/进程创建。
    fn begin_preparing_launch(
        &mut self,
        plan: LaunchPlan,
        started: Instant,
        plan_ms: f64,
    ) -> Result<Vec<AppEvent>, AppError> {
        if self.phase.is_running() {
            return Err(AppError("已有程序正在运行，同一时间只允许一个进程".into()));
        }
        // 启动前确保全部映射源存在：实例级 game-config 三份 INI、档案 saves/documents/localdata，
        // 以及 plugins.txt/loadorder.txt；避免游戏因源缺失回退写入 C 盘。
        let _ = fs::create_dir_all(&self.game_config_dir);
        for file in mossc_core::launch::SYRIM_INI_FILES {
            let path = self.game_config_dir.join(file);
            if !path.exists() {
                let _ = fs::write(&path, b"");
            }
        }
        for sub in ["saves", "documents", "localdata"] {
            let _ = fs::create_dir_all(self.profile_dir.join(sub));
        }
        for file in ["plugins.txt", "loadorder.txt"] {
            let path = self.profile_dir.join(file);
            if !path.exists() {
                let _ = fs::write(&path, b"");
            }
        }
        let mapping_task = match self.start_launch_mapping_task(&plan) {
            Ok(task) => task,
            Err(e) => {
                self.vfs.restore_rx = None;
                self.vfs.applied_mappings = None;
                self.vfs.mapping_error = Some(e.0.clone());
                return Err(e);
            }
        };
        if self.gui_session {
            // 映射准备在 VFS 线程进行时，兼容占位同时在后台线程准备配置/进程，二者并行不阻塞界面。
            if let Err(e) = self.mo2_compat.ensure_async(
                &self.root,
                &self.mods_dir,
                &self.overwrite_dir,
                &self.game_dir,
                &self.profile_name,
            ) {
                self.push_recent_message(format!("MO2 兼容占位进程启动失败：{e}"));
            }
        }
        let title = plan.executable_title.clone();
        let mapping_reused = mapping_task.mapping_reused;
        let (progress_stage, progress_percent) = mapping_task.progress_info();
        self.preparing_launch = Some(PreparingLaunch {
            plan,
            started,
            plan_ms,
            stage: LaunchPrepareStage::Mapping(mapping_task),
            mapping_ms: 0.0,
            mapping_reused,
            compat_ms: 0.0,
            progress_stage: progress_stage.to_owned(),
            progress_percent,
        });
        self.state_mut().launch_preparing = true;
        self.refresh_diagnostics_text();
        Ok(vec![
            AppEvent::TaskProgress(TaskProgressData {
                kind: TaskProgressKind::Launch,
                title: "正在启动程序".into(),
                subject: title.clone(),
                badge: "启动".into(),
                stage: progress_stage.to_owned(),
                done: 0,
                total: 0,
                percent: progress_percent,
            }),
            AppEvent::LaunchPreparing(format!("正在准备启动“{title}”…")),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    /// 非阻塞推进启动准备：映射任务 → 兼容占位等待 → 异步创建进程 → 进入运行态。
    /// 由界面轮询（准备阶段短间隔）调用；任何一步失败都会清理状态并恢复后台预热。
    pub fn poll_launch_preparation(&mut self) -> Vec<AppEvent> {
        let mut events = Vec::new();
        if let Some(res) = self.mo2_compat.poll() {
            if let Err(e) = res {
                self.push_recent_message(format!("MO2 兼容占位进程启动失败：{e}"));
            }
        }
        let Some(mut pending) = self.preparing_launch.take() else {
            return events;
        };
        loop {
            if let LaunchPrepareStage::Mapping(task) = &pending.stage {
                let (stage_text, percent) = task.progress_info();
                pending.emit_progress(&mut events, stage_text, percent);
            }
            let stage = std::mem::replace(&mut pending.stage, LaunchPrepareStage::Starting);
            match stage {
                LaunchPrepareStage::Mapping(mut task) => {
                    match self.poll_launch_mapping_task(&mut task) {
                        MappingTaskPoll::Waiting => {
                            pending.stage = LaunchPrepareStage::Mapping(task);
                            self.preparing_launch = Some(pending);
                            return events;
                        }
                        MappingTaskPoll::Ready { elapsed_ms, mapping_reused } => {
                            pending.mapping_ms = elapsed_ms;
                            pending.mapping_reused = mapping_reused;
                            if self.gui_session && self.mo2_compat.has_pending() {
                                pending.stage = LaunchPrepareStage::WaitCompat {
                                    started: Instant::now(),
                                };
                                pending.emit_progress(
                                    &mut events,
                                    "正在等待兼容占位就绪",
                                    75.0,
                                );
                                events.push(AppEvent::Status(
                                    "虚拟文件系统映射已就绪，正在等待兼容占位就绪…".into(),
                                ));
                            } else {
                                pending.stage = LaunchPrepareStage::Starting;
                            }
                        }
                        MappingTaskPoll::Failed { message, elapsed_ms } => {
                            pending.mapping_ms = elapsed_ms;
                            self.finish_preparing_launch_failure(pending, message, &mut events);
                            return events;
                        }
                    }
                }
                LaunchPrepareStage::WaitCompat { started } => {
                    pending.emit_progress(&mut events, "正在等待兼容占位就绪", 75.0);
                    if self.mo2_compat.has_pending() {
                        pending.stage = LaunchPrepareStage::WaitCompat { started };
                        self.preparing_launch = Some(pending);
                        return events;
                    }
                    pending.compat_ms = started.elapsed().as_secs_f64() * 1000.0;
                    pending.stage = LaunchPrepareStage::Starting;
                }
                LaunchPrepareStage::Starting => {
                    pending.emit_progress(&mut events, "正在创建程序进程", 90.0);
                    match self.issue_launch_spawn(&pending.plan) {
                        Ok((rx, started)) => {
                            pending.stage = LaunchPrepareStage::Spawning { rx, started };
                        }
                        Err(e) => {
                            self.finish_preparing_launch_failure(
                                pending,
                                format!("启动程序失败：{}", e.0),
                                &mut events,
                            );
                            return events;
                        }
                    }
                }
                LaunchPrepareStage::Spawning { rx, started } => {
                    pending.emit_progress(&mut events, "正在等待进程启动", 96.0);
                    let outcome = match rx.try_recv() {
                        Ok(res) => res,
                        Err(TryRecvError::Empty) => {
                            pending.stage = LaunchPrepareStage::Spawning { rx, started };
                            self.preparing_launch = Some(pending);
                            return events;
                        }
                        Err(TryRecvError::Disconnected) => {
                            Err(VfsError("VFS 工作线程已退出".into()))
                        }
                    };
                    match outcome {
                        Ok(process) => {
                            self.finish_preparing_launch_success(pending, process, started, &mut events);
                        }
                        Err(e) => {
                            self.finish_preparing_launch_failure(
                                pending,
                                format!("启动程序失败：{e}"),
                                &mut events,
                            );
                        }
                    }
                    return events;
                }
            }
        }
    }

    fn issue_launch_spawn(
        &mut self,
        plan: &LaunchPlan,
    ) -> Result<
        (
            mpsc::Receiver<Result<mossc_vfs::SpawnedProcess, VfsError>>,
            Instant,
        ),
        AppError,
    > {
        let req = SpawnRequest::new(PathBuf::from(&plan.executable_binary), plan.arguments.clone());
        let req = if plan.working_directory.is_empty() {
            req
        } else {
            req.working_dir(PathBuf::from(&plan.working_directory))
        };
        let worker = self
            .vfs
            .worker
            .as_ref()
            .ok_or_else(|| AppError("建立 USVFS 映射失败：VFS 工作线程不存在".into()))?;
        let started = Instant::now();
        let rx = worker
            .spawn_async(req)
            .map_err(|e| AppError(e.to_string()))?;
        Ok((rx, started))
    }

    fn finish_preparing_launch_success(
        &mut self,
        pending: PreparingLaunch,
        process: mossc_vfs::SpawnedProcess,
        spawn_started: Instant,
        events: &mut Vec<AppEvent>,
    ) {
        let spawn_ms = spawn_started.elapsed().as_secs_f64() * 1000.0;
        let pid = process.pid();
        let compat = process.compat().to_string();
        let title = pending.plan.executable_title.clone();
        let monitor = match LaunchMonitor::start_with_title(process, title.clone()) {
            Ok(monitor) => monitor,
            Err(e) => {
                self.finish_preparing_launch_failure(
                    pending,
                    format!("启动程序失败：{e}"),
                    events,
                );
                return;
            }
        };
        let total_ms = pending.started.elapsed().as_secs_f64() * 1000.0;
        self.last_launch_timing = Some(LaunchTiming {
            total_ms,
            plan_ms: pending.plan_ms,
            mapping_ms: pending.mapping_ms,
            compat_ms: pending.compat_ms,
            spawn_ms,
            mapping_reused: pending.mapping_reused,
        });
        self.monitor = Some(monitor);
        self.task_queue.enqueue(TaskKind::LaunchMonitor);
        self.state_mut().launch_preparing = false;
        self.enter_running_phase(pid, title.clone());
        events.extend([
            AppEvent::TaskProgressDone,
            AppEvent::LaunchStarted {
                pid,
                title: title.clone(),
                compat,
            },
            AppEvent::Status(format!(
                "已启动“{title}”（PID {pid}），运行期间已锁定编辑操作"
            )),
            AppEvent::StateUpdated(self.state.clone()),
        ]);
    }

    fn finish_preparing_launch_failure(
        &mut self,
        pending: PreparingLaunch,
        message: String,
        events: &mut Vec<AppEvent>,
    ) {
        let total_ms = pending.started.elapsed().as_secs_f64() * 1000.0;
        self.last_launch_timing = Some(LaunchTiming {
            total_ms,
            plan_ms: pending.plan_ms,
            mapping_ms: pending.mapping_ms,
            compat_ms: pending.compat_ms,
            spawn_ms: 0.0,
            mapping_reused: pending.mapping_reused,
        });
        self.state_mut().launch_preparing = false;
        self.restore_incremental_mappings();
        self.refresh_diagnostics_text();
        events.push(AppEvent::TaskProgressDone);
        events.push(AppEvent::Error(message.clone()));
        events.push(AppEvent::StateUpdated(self.state.clone()));
    }

    /// 进入运行态：释放非必要缓存并锁定编辑；只更新状态中的阶段字段，不做全量扫描/重绘。
    pub(super) fn enter_running_phase(&mut self, pid: u32, title: String) {
        self.phase = Phase::Running;
        self.running_pid = Some(pid);
        self.running_title = Some(title.clone());
        // 释放非必要缓存（保留目录扫描与插件头缓存，便于退出后增量刷新）。
        self.caches.conflict_catalog = None;
        self.caches.catalog_members.clear();
        self.caches.catalog_warnings.clear();
        self.caches.conflict_report = None;
        self.caches.plugin_view = None;
        self.caches.meta_cache.clear();
        self.state_mut().phase = Phase::Running;
        self.state_mut().running_pid = Some(pid);
        self.state_mut().running_title = Some(title);
        self.refresh_diagnostics_text();
    }

    pub(super) fn cmd_launch_finished(&mut self, code: u32) -> Result<Vec<AppEvent>, AppError> {
        if !self.phase.is_running() {
            return Err(AppError("当前没有正在运行的程序".into()));
        }
        Ok(self.finish_launch_internal(code))
    }

    pub(super) fn finish_launch_internal(&mut self, code: u32) -> Vec<AppEvent> {
        let title = self.running_title.clone().unwrap_or_default();
        self.last_launch_exit = Some(LaunchExitRecord {
            title,
            outcome: Ok(code),
        });
        let mut key_lines: Vec<String> = Vec::new();
        if code != 0 && !is_benign_exit_code(code) {
            if let Some(worker) = self.vfs.worker.as_ref() {
                if let Ok(diag) = worker.diagnostics() {
                    for line in diag.recent_lines.iter().rev() {
                        let t = line.trim();
                        if !t.is_empty() {
                            key_lines.push(t.to_owned());
                            if key_lines.len() >= 3 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        key_lines.reverse();
        let message = finish_message(code, &key_lines);
        self.reset_launch_runtime();
        self.refresh_full();
        vec![
            AppEvent::LaunchFinished { code, message },
            AppEvent::StateUpdated(self.state.clone()),
        ]
    }

    /// 监视线程未能返回真实退出码时结束运行态：不伪造退出码，单独报告监视失败原因。
    pub(super) fn finish_launch_monitor_failed(&mut self, reason: String) -> Vec<AppEvent> {
        let title = self.running_title.clone().unwrap_or_default();
        let message = format!("无法获取程序退出码：{reason}");
        self.last_launch_exit = Some(LaunchExitRecord {
            title,
            outcome: Err(reason),
        });
        self.reset_launch_runtime();
        self.refresh_full();
        vec![
            AppEvent::LaunchMonitorFailed { message },
            AppEvent::StateUpdated(self.state.clone()),
        ]
    }

    /// 结束运行态并释放运行期缓存，退出后增量刷新 Overwrite 与自定义输出增量映射。
    fn reset_launch_runtime(&mut self) {
        self.monitor = None;
        self.phase = Phase::Editing;
        self.running_pid = None;
        self.running_title = None;
        // 退出后增量刷新：Overwrite 可能被游戏/工具写入，重新扫描 Overwrite 与插件/保存/诊断。
        self.caches.invalidate_overwrite(&self.overwrite_dir);
        self.caches.overwrite_usage = directory_usage(&self.overwrite_dir);
        self.caches.plugin_view = None;
        self.caches.meta_cache.clear();
        self.pending_launch = None;
        // 程序退出后只恢复自定义输出增量映射；基础映射会话保持不变，后续启动直接复用。
        self.restore_incremental_mappings();
    }

    pub(super) fn cmd_request_launch_diagnostics(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let mut s = String::new();
        let _ = writeln!(s, "── 启动链路 ──");
        let selected = self.state.selected_executable_info();
        if let Some(exe) = selected {
            let _ = writeln!(s, "当前程序：{}", exe.title);
            let exists = Path::new(&exe.binary).is_file();
            let _ = writeln!(
                s,
                "程序路径：{}（{}）",
                exe.binary,
                if exists { "存在" } else { "不存在" }
            );
            let _ = writeln!(s, "参数：{}", exe.arguments);
            let _ = writeln!(
                s,
                "工作目录：{}",
                if exe.working_directory.is_empty() {
                    "（未设置）"
                } else {
                    exe.working_directory.as_str()
                }
            );
        } else {
            let _ = writeln!(s, "当前程序：未选择");
        }
        let dll = mossc_vfs::patch::runtime_default_dll_path();
        let _ = writeln!(
            s,
            "USVFS DLL：{}（{}）",
            dll.display(),
            if dll.is_file() { "存在" } else { "不存在" }
        );
        let log_path = self.logs_dir().join("usvfs-session.log");
        let _ = writeln!(s, "日志路径：{}", log_path.display());
        match (&self.phase, self.running_pid, &self.running_title) {
            (Phase::Running, Some(pid), Some(title)) => {
                let _ = writeln!(s, "当前运行：{title}（PID {pid}）");
            }
            _ => {
                let _ = writeln!(s, "当前运行：无（编辑态）");
            }
        }
        if let Some(record) = &self.last_launch_exit {
            match &record.outcome {
                Ok(code) => {
                    let _ = writeln!(
                        s,
                        "最近一次退出：{}，{}",
                        record.title,
                        decode_exit_code(*code)
                    );
                }
                Err(reason) => {
                    let _ = writeln!(
                        s,
                        "最近一次退出：{}，未能获取退出码：{reason}",
                        record.title
                    );
                }
            }
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "── VFS 会话诊断 ──");
        match self.vfs.worker.as_ref() {
            Some(worker) => match worker.diagnostics() {
                Ok(diag) => {
                    if !diag.session_active {
                        let _ = writeln!(s, "尚未建立 USVFS 会话（还未启动过程序）");
                    }
                    s.push_str(&diag.format_report());
                }
                Err(e) => {
                    let _ = writeln!(s, "读取 VFS 诊断失败：{e}");
                }
            },
            None => {
                let _ = writeln!(s, "尚未建立 USVFS 会话（还未启动过程序）");
            }
        }
        self.append_launch_optimization_diagnostics(&mut s);
        Ok(vec![AppEvent::LaunchDiagnostics(s)])
    }
}
