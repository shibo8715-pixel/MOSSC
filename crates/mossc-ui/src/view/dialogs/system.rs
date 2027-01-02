//! system 领域对话框确认处理。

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
            ActiveDialog::GameIni { file } => {
                let content = self
                    .game_ini_editor
                    .as_ref()
                    .map(|e| e.read(cx).value().to_string())
                    .unwrap_or_default();
                self.dispatch(
                    AppCommand::SaveGameIni { file, content },
                    window,
                    cx,
                );
                if !matches!(self.dialog, Some(ActiveDialog::InstanceManager)) {
                    if let Some(data) = self.instance_manager.clone() {
                        self.open_instance_manager_dialog(data, window, cx);
                    }
                }
            }
            ActiveDialog::Executable { index, .. } => {
                let title = self.inputs.exe_title.read(cx).value().to_string();
                let binary = self.inputs.exe_binary.read(cx).value().to_string();
                let arguments = self.inputs.exe_args.read(cx).value().to_string();
                let working_directory = self.inputs.exe_workdir.read(cx).value().to_string();
                let out = self.inputs.exe_output.read(cx).value().to_string();
                let output_mod = if out.trim().is_empty() {
                    None
                } else {
                    Some(out.trim().to_owned())
                };
                match index {
                    Some(index) => self.dispatch(
                        AppCommand::SaveExecutable {
                            index,
                            title,
                            binary,
                            arguments,
                            working_directory,
                            output_mod,
                        },
                        window,
                        cx,
                    ),
                    None => self.dispatch(
                        AppCommand::AddExecutable {
                            title,
                            binary,
                            arguments,
                            working_directory,
                            output_mod,
                        },
                        window,
                        cx,
                    ),
                }
            }
            ActiveDialog::Confirm(action) => {
                self.execute_pending_action(action, window, cx);
            }
                        ActiveDialog::OrderBackupPicker => {
                self.order_backup_list = None;
            }
            ActiveDialog::SafeMode => {
                self.dispatch(AppCommand::ExitSafeMode, window, cx);
            }
            ActiveDialog::Settings => {
                let mods_dir = self.inputs.settings_mods.read(cx).value().to_string();
                let overwrite_dir = self.inputs.settings_overwrite.read(cx).value().to_string();
                let instance_ini = self.inputs.settings_instance.read(cx).value().to_string();
                let theme_label = self
                    .inputs
                    .settings_theme_select
                    .read(cx)
                    .selected_value()
                    .cloned()
                    .unwrap_or_default();
                let theme_index = self
                    .inputs
                    .settings_theme_select
                    .read(cx)
                    .selected_index(cx)
                    .map(|p| p.row);
                let language_label = self
                    .inputs
                    .settings_language_select
                    .read(cx)
                    .selected_value()
                    .cloned()
                    .unwrap_or_default();
                let language_index = self
                    .inputs
                    .settings_language_select
                    .read(cx)
                    .selected_index(cx)
                    .map(|p| p.row);
                let (themes, languages, current_theme, current_language) = self
                    .state
                    .as_ref()
                    .map(|s| {
                        (
                            s.themes.as_ref().clone(),
                            s.languages.as_ref().clone(),
                            s.theme.clone(),
                            s.language.clone(),
                        )
                    })
                    .unwrap_or_default();
                // 优先按固定顺序索引取规范化代码：外部语言包可能翻译了下拉显示文案（如俄语“紫色”），
                // 不能依赖翻译后的文字反查，否则会回退到默认蓝色 / 简体中文。索引缺失时再按原始/翻译标签回退到当前值。
                let theme = theme_index
                    .and_then(|ix| theme_code_from_index(ix, &themes))
                    .or_else(|| {
                        let t = theme_label.trim();
                        if t.is_empty() {
                            None
                        } else {
                            Some(theme_code_from_label(t, &themes))
                        }
                    })
                    .unwrap_or(current_theme);
                let language = language_index
                    .and_then(|ix| language_code_from_index(ix, &languages))
                    .or_else(|| {
                        let l = language_label.trim();
                        if l.is_empty() {
                            None
                        } else {
                            Some(language_code_from_label(l, &languages))
                        }
                    })
                    .unwrap_or(current_language);
                let nexus_username = self.inputs.settings_nexus_user.read(cx).value().to_string();
                let nexus_api_key = self.inputs.settings_nexus_key.read(cx).value().to_string();
                let toggles = self.settings_toggles;
                self.dispatch(
                    AppCommand::SaveSettings {
                        mods_dir,
                        overwrite_dir,
                        instance_ini,
                        theme,
                        language,
                        nexus_username,
                        nexus_api_key,
                        show_download_details: toggles.show_download_details,
                        compact_download_list: toggles.compact_download_list,
                        collapse_separators_on_start: toggles.collapse_separators_on_start,
                        show_unmanaged_mods: toggles.show_unmanaged_mods,
                        show_dirty_plugin_flags: toggles.show_dirty_plugin_flags,
                    },
                    window,
                    cx,
                );
            }
            ActiveDialog::ModInfo
            | ActiveDialog::DataPreview
            | ActiveDialog::InstanceManager
            | ActiveDialog::ProfileManager
            | ActiveDialog::About
            | ActiveDialog::AgentChoices
            | ActiveDialog::DownloadInfo => {
                // 只读信息面板：关闭仅清空对话框状态，不派发命令。
            }
            ActiveDialog::LaunchConfirm(_) => {
                self.dispatch(AppCommand::LaunchConfirmed, window, cx);
            }
            other => return Err(other),
        }
        Ok(DialogFlow::Continue)
    }
}