//! mods 领域对话框确认处理。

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
            ActiveDialog::NewMod => {
                let name = self.inputs.mod_name.read(cx).value().to_string();
                self.dispatch(AppCommand::CreateMod { name }, window, cx);
            }
            ActiveDialog::NewSeparator => {
                let name = self.inputs.sep_name.read(cx).value().to_string();
                self.dispatch(AppCommand::CreateSeparator(name), window, cx);
            }
            ActiveDialog::RenameSeparator { id } => {
                let name = self.inputs.sep_name.read(cx).value().to_string();
                self.dispatch(AppCommand::RenameSeparator { id, name }, window, cx);
            }
            ActiveDialog::RenameMod { id } => {
                let name = self.inputs.sep_name.read(cx).value().to_string();
                self.dispatch(AppCommand::RenameMod { id, name }, window, cx);
            }
            ActiveDialog::MoveOverwrite => {
                let entries: Vec<String> = self
                    .move_overwrite_entries
                    .iter()
                    .filter(|n| self.move_overwrite_checked.contains(*n))
                    .cloned()
                    .collect();
                let target_mod = self.move_overwrite_target.clone().unwrap_or_default();
                self.dispatch(
                    AppCommand::MoveOverwriteData { entries, target_mod },
                    window,
                    cx,
                );
            }
            ActiveDialog::Meta { id, .. } => {
                let version = self.inputs.meta_version.read(cx).value().to_string();
                let notes = self.inputs.meta_notes.read(cx).value().to_string();
                self.dispatch(AppCommand::SaveMeta { id, version, notes }, window, cx);
            }
            ActiveDialog::BatchMeta { ids } => {
                let version = self.inputs.meta_version.read(cx).value().to_string();
                let notes = self.inputs.meta_notes.read(cx).value().to_string();
                self.dispatch(
                    AppCommand::SaveMetaBatch { ids, version, notes },
                    window,
                    cx,
                );
            }
            other => return Err(other),
        }
        Ok(DialogFlow::Continue)
    }
}