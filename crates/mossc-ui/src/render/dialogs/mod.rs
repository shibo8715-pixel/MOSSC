//! 模态对话框模块：统一遮罩层/确认框（overlay）、通用模态框（modals）、安装类对话框（install_dialogs）与各管理面板。
//!
//! 对话框只负责收集输入并写回 `MosscWindow` 的输入实体；真正的确认动作由
//! `view::MosscWindow::confirm_active_dialog` 派发为 `AppCommand`。

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::scroll::ScrollableElement as _;
use mossc_app::{
    DataPreviewData, DataPreviewKind, ExecutableEditorData, InstallMode, InstanceEntryData,
    InstanceManagerData, LaunchPreview, ModInfoData, PickerPurpose, GameIniEditorData,
    GameIniFile, ProfileManagerData, SettingsData,
};

use super::*;
use crate::view::{DialogDrag, DialogExtraAction, DialogView, ExtraActionStyle};

mod common;
mod install_dialogs;
mod instances;
mod mod_info;
mod modals;
mod order_backups;
mod overlay;
mod profiles;
mod settings;

use common::*;

pub(crate) use instances::InstanceManagerPanel;
use mod_info::ModInfoPanel;
pub(crate) use modals::open_move_overwrite_dialog_impl;
pub(crate) use profiles::ProfileManagerPanel;
use settings::{SettingsPanel, SettingsSection};
