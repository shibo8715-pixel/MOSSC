//! 通用弹窗：输入表单、管理面板与应用级弹窗。

mod app;
mod forms;
mod panels;

pub(crate) use app::open_move_overwrite_dialog_impl;
