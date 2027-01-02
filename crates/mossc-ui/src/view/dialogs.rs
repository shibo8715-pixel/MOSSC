//! 对话框确认/取消处理、待执行动作、安装/FOMOD 确认、资源管理器浏览与 Overwrite 迁移交互。

use super::*;

mod install;
mod mods;
mod system;

/// 对话框确认后的流向：Abort 表示保留窗口状态且不继续后续处理。
pub(super) enum DialogFlow {
    Continue,
    Abort,
}

impl MosscWindow {
    /// 同名冲突弹窗中点击 替换/覆盖/新增 后：
    /// 替换/覆盖直接进入进度条安装；新增先弹出命名弹窗，确认后再安装。
    pub(crate) fn confirm_install_with_mode(
        &mut self,
        mode: InstallMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == InstallMode::New {
            self.open_install_name_dialog(mode, window, cx);
        } else {
            self.begin_install_with_progress(mode, None, window, cx);
        }
    }

    /// 立即开始安装：先打开进度条弹窗（等待后台进度事件），再派发确认安装命令。
    pub(crate) fn begin_install_with_progress(
        &mut self,
        mode: InstallMode,
        custom_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.install_preview.clone() else {
            return;
        };
        let name = match mode {
            InstallMode::Replace | InstallMode::Merge => preview
                .conflict_with
                .clone()
                .unwrap_or_else(|| preview.install_name.clone()),
            InstallMode::New => custom_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| preview.install_name.clone()),
        };
        self.install_progress = Some(InstallProgressData {
            name,
            mode,
            is_fomod: preview.is_fomod,
            stage: "准备安装".into(),
            done: 0,
            total: 0,
            percent: 0.0,
        });
        self.open_install_progress_dialog(window, cx);
        self.dispatch(
            AppCommand::ConfirmInstall {
                mode,
                name: custom_name,
            },
            window,
            cx,
        );
    }

    /// FOMOD 向导点击“上一步/下一步”：切换步骤并重建向导内容（保留弹窗拖动位置）。
    pub(crate) fn change_fomod_step(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let max_step = self
            .install_preview
            .as_ref()
            .map(|p| p.steps.len().saturating_sub(1))
            .unwrap_or(0);
        let next = (self.fomod_step as i32 + delta).clamp(0, max_step as i32) as usize;
        self.fomod_step = next;
        self.open_fomod_wizard(window, cx);
    }

    /// FOMOD 向导最后一步点击“安装”：若同名冲突先弹出 替换/覆盖/新增 选择，否则直接进度条安装。
    pub(crate) fn confirm_fomod_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_conflict = self
            .install_preview
            .as_ref()
            .is_some_and(|p| p.conflict_with.is_some());
        if has_conflict {
            self.open_install_conflict_dialog(window, cx);
        } else {
            self.open_install_name_dialog(InstallMode::New, window, cx);
        }
    }

    /// 资源管理器视角弹窗：点击文件夹 / 快捷位置 / 上一级，重新列出该目录。
    pub(crate) fn navigate_explorer(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(purpose) = self.explorer_picker.as_ref().map(|p| p.purpose) else {
            return;
        };
        let cmd = match purpose {
            PickerPurpose::InstallMod => AppCommand::BrowseInstallFolder(Some(path)),
            PickerPurpose::InstallPlugin => AppCommand::BrowseExtension {
                kind: ExtensionKind::Plugin,
                path: Some(path),
            },
            PickerPurpose::InstallTheme => AppCommand::BrowseExtension {
                kind: ExtensionKind::Theme,
                path: Some(path),
            },
            PickerPurpose::InstallLanguage => AppCommand::BrowseExtension {
                kind: ExtensionKind::Language,
                path: Some(path),
            },
            PickerPurpose::PackBsa => AppCommand::BrowseBsaPackFolder(Some(path)),
            PickerPurpose::InstanceDataDir => AppCommand::BrowseInstanceFolder {
                kind: mossc_app::InstanceFolderKind::DataDir,
                path: Some(path),
            },
            PickerPurpose::InstanceGameDir => AppCommand::BrowseInstanceFolder {
                kind: mossc_app::InstanceFolderKind::GameDir,
                path: Some(path),
            },
            PickerPurpose::Mo2Import => AppCommand::BrowseMo2ImportDirectory(Some(path)),
            PickerPurpose::ExecutableBinary => AppCommand::BrowseExecutableBinary(Some(path)),
        };
        self.dispatch(cmd, window, cx);
    }

    /// 资源管理器视角弹窗（文件模式）：点击某个文件后高亮选中并重建弹窗。
    pub(crate) fn select_explorer_file(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer_selected_file = Some(path);
        self.open_explorer_dialog(window, cx);
    }

    /// 打开 Overwrite“移动数据…”对话框（重建内容以刷新勾选状态）。
    pub(crate) fn open_move_overwrite_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::render::dialogs::open_move_overwrite_dialog_impl(self, window, cx);
    }

    pub(crate) fn toggle_move_overwrite_entry(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.move_overwrite_checked.contains(name) {
            self.move_overwrite_checked.remove(name);
        } else {
            self.move_overwrite_checked.insert(name.to_owned());
        }
        self.open_move_overwrite_dialog(window, cx);
    }

    pub(crate) fn set_move_overwrite_target(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_overwrite_target = Some(name.to_owned());
        self.open_move_overwrite_dialog(window, cx);
    }

    // ───────────────────────── 对话框 ─────────────────────────

    pub(crate) fn dialog_ok_handler(
        view: Entity<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static {
        move |_, window, cx| {
            view.update(cx, |this, cx| {
                this.confirm_active_dialog(window, cx);
            });
            true
        }
    }

    pub(crate) fn dialog_cancel_handler(
        view: Entity<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        move |_, window, cx| {
            view.update(cx, |this, cx| {
                if let Some(ActiveDialog::LaunchConfirm(_)) = &this.dialog {
                    this.status_text = "已取消启动（未创建进程、未加载 USVFS）".into();
                    this.status_is_error = false;
                }
                if matches!(
                    this.dialog,
                    Some(ActiveDialog::InstallProgress | ActiveDialog::TaskProgress)
                ) {
                    // 安装/删除/启动进行中不允许关闭进度弹窗（完成/失败后自动关闭）。
                    return;
                }
                if matches!(this.dialog, Some(ActiveDialog::SafeMode)) {
                    // 安全模式警告弹窗：关闭即退出安全模式并恢复被暂停的进程。
                    this.dialog = None;
                    this.dialog_view = None;
                    this.dialog_drag = None;
                    this.dispatch(AppCommand::ExitSafeMode, window, cx);
                    return;
                }
                let was_install_preview = matches!(
                    this.dialog,
                    Some(
                        ActiveDialog::InstallPreview
                            | ActiveDialog::InstallConflict
                            | ActiveDialog::InstallName { .. }
                    )
                );
                let was_explorer = matches!(this.dialog, Some(ActiveDialog::ExplorerPicker));
                let was_game_ini = matches!(this.dialog, Some(ActiveDialog::GameIni { .. }));
                this.dialog = None;
                this.dialog_view = None;
                this.dialog_drag = None;
                this.install_preview = None;
                this.install_progress = None;
                this.task_progress = None;
                this.fomod_step = 0;
                if was_explorer {
                    this.explorer_picker = None;
                    this.explorer_selected_file = None;
                }
                if was_install_preview {
                    this.dispatch(AppCommand::CancelInstall, window, cx);
                }
                if was_game_ini {
                    // 关闭/取消 INI 编辑窗时返回实例管理器。
                    if let Some(data) = this.instance_manager.clone() {
                        this.open_instance_manager_dialog(data, window, cx);
                    } else {
                        this.dispatch(AppCommand::LoadInstanceManager, window, cx);
                    }
                }
                cx.notify();
            });
        }
    }

    pub(super) fn confirm_active_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.dialog_view = None;
        self.dialog_drag = None;
        let flow = match mods::Handler::confirm(self, dialog, window, cx) {
            Ok(flow) => flow,
            Err(dialog) => match install::Handler::confirm(self, dialog, window, cx) {
                Ok(flow) => flow,
                Err(dialog) => match system::Handler::confirm(self, dialog, window, cx) {
                    Ok(flow) => flow,
                    Err(_) => unreachable!("所有对话框均应被领域处理器处理"),
                },
            },
        };
        if matches!(flow, DialogFlow::Abort) {
            return;
        }
        cx.notify();
    }

    pub(super) fn execute_pending_action(
        &mut self,
        action: PendingAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cmd = match action {
            PendingAction::CleanOverwrite => AppCommand::CleanOverwrite,
            PendingAction::UninstallMod(id) => AppCommand::UninstallMod(id),
            PendingAction::UninstallMods(ids) => AppCommand::UninstallMods(ids),
            PendingAction::DeleteDownload(name) => AppCommand::DeleteDownload(name),
            PendingAction::RestoreSaveBackup(name) => AppCommand::RestoreSaveBackup(name),
            PendingAction::DeleteSave(name) => AppCommand::DeleteSave(name),
            PendingAction::ExtractBsa(path) => AppCommand::ExtractBsa(path),
            PendingAction::PackBsa(path) => AppCommand::PackBsa(path),
            PendingAction::DeleteInstance(path) => AppCommand::DeleteInstance(path),
            PendingAction::ImportMo2Thorough { source } => AppCommand::ImportMo2Instance {
                source,
                thorough: true,
            },
            PendingAction::RemoveExecutable { index, .. } => AppCommand::RemoveExecutable(index),
        };
        self.dispatch(cmd, window, cx);
        // 确认弹窗期间保留的管理器快照同步刷新（DeleteInstance 命令会触发重新打开实例管理器）。
        if let Some(panel) = self.profile_panel.clone() {
            if matches!(self.dialog, Some(ActiveDialog::ProfileManager)) {
                panel.update(cx, |p, cx| p.sync_from_view(cx));
            }
        }
        if let Some(panel) = self.instance_panel.clone() {
            if matches!(self.dialog, Some(ActiveDialog::InstanceManager)) {
                panel.update(cx, |p, cx| p.sync_from_view(cx));
            }
        }
    }

    // ───────────────────────── 鼠标拖拽 ─────────────────────────
}