//! install 领域对话框确认处理。

use super::*;

pub(super) trait Handler {
    fn confirm(
        &mut self,
        dialog: ActiveDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<DialogFlow, ActiveDialog> where Self: Sized;
}

impl Handler for MosscWindow {
    fn confirm(
        &mut self,
        dialog: ActiveDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<DialogFlow, ActiveDialog> {
        match dialog {
            ActiveDialog::ExplorerPicker => {
                let Some(picker) = self.explorer_picker.clone() else {
                    return Ok(DialogFlow::Abort);
                };
                match picker.purpose {
                    PickerPurpose::InstallMod => {
                        let file = self.explorer_selected_file.clone();
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        if let Some(file) = file {
                            self.dispatch(AppCommand::PreviewInstallArchive(file), window, cx);
                        } else {
                            self.dispatch(AppCommand::PreviewInstallFolder(picker.current), window, cx);
                        }
                    }
                    PickerPurpose::InstallPlugin => {
                        let target = self
                            .explorer_selected_file
                            .clone()
                            .unwrap_or_else(|| picker.current.clone());
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        self.dispatch(AppCommand::InstallPluginFolder(target), window, cx);
                    }
                    PickerPurpose::PackBsa => {
                        self.explorer_picker = None;
                        self.open_confirm(PendingAction::PackBsa(picker.current), window, cx);
                    }
                    PickerPurpose::InstanceDataDir | PickerPurpose::InstanceGameDir => {
                        let target = if picker.purpose == PickerPurpose::InstanceDataDir {
                            self.inputs.manager_data_dir.clone()
                        } else {
                            self.inputs.manager_game_path.clone()
                        };
                        target.update(cx, |state, cx| {
                            state.set_value(picker.current.clone(), window, cx);
                        });
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        self.dialog = Some(ActiveDialog::ExplorerPicker);
                        if let Some(data) = self.instance_manager.clone() {
                            self.open_instance_manager_dialog(data, window, cx);
                        }
                    }
                    PickerPurpose::Mo2Import => {
                        let source = picker.current.clone();
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        if self.mo2_thorough_import {
                            self.open_confirm(
                                PendingAction::ImportMo2Thorough { source },
                                window,
                                cx,
                            );
                        } else {
                            self.dispatch(
                                AppCommand::ImportMo2Instance {
                                    source,
                                    thorough: false,
                                },
                                window,
                                cx,
                            );
                        }
                    }
                    PickerPurpose::ExecutableBinary => {
                        let Some(file) = self.explorer_selected_file.clone() else {
                            self.status_text = "请先在列表中点击选择一个 .exe 程序文件".into();
                            self.status_is_error = true;
                            self.open_explorer_dialog(window, cx);
                            return Ok(DialogFlow::Abort);
                        };
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        self.dispatch(
                            AppCommand::NewExecutable { binary: Some(file) },
                            window,
                            cx,
                        );
                    }
                    PickerPurpose::InstallTheme | PickerPurpose::InstallLanguage => {
                        let Some(file) = self.explorer_selected_file.clone() else {
                            self.status_text = "请先在列表中点击选择一个文件".into();
                            self.status_is_error = true;
                            self.open_explorer_dialog(window, cx);
                            return Ok(DialogFlow::Abort);
                        };
                        let kind = match picker.purpose {
                            PickerPurpose::InstallTheme => ExtensionKind::Theme,
                            PickerPurpose::InstallLanguage => ExtensionKind::Language,
                            _ => unreachable!(),
                        };
                        self.explorer_picker = None;
                        self.explorer_selected_file = None;
                        self.dispatch(
                            AppCommand::InstallExtensionFile { kind, path: file },
                            window,
                            cx,
                        );
                    }
                }
            }
            ActiveDialog::InstallPreview => {
                self.confirm_fomod_install(window, cx);
            }
            ActiveDialog::InstallName { mode } => {
                let raw = self.inputs.mod_name.read(cx).value().trim().to_string();
                if raw.is_empty() {
                    self.status_text = "模组名称不能为空，请输入名称".into();
                    self.status_is_error = true;
                    self.open_install_name_dialog(mode, window, cx);
                    return Ok(DialogFlow::Abort);
                }
                if raw.eq_ignore_ascii_case("Overwrite") || raw.ends_with("_separator") {
                    self.status_text = "该名称为保留名称（Overwrite / *_separator），请换一个名称".into();
                    self.status_is_error = true;
                    self.open_install_name_dialog(mode, window, cx);
                    return Ok(DialogFlow::Abort);
                }
                self.begin_install_with_progress(mode, Some(raw), window, cx);
            }
            ActiveDialog::InstallConflict | ActiveDialog::InstallProgress | ActiveDialog::TaskProgress => {
                // 冲突/进度选择使用底部自定义按钮或无底部操作。
            }
            other => return Err(other),
        }
        Ok(DialogFlow::Continue)
    }
}