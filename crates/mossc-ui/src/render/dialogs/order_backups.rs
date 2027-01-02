//! 排序备份选择弹窗：列出当前档案全部模组/插件排序备份，点击条目后还原所选备份。

use super::*;
use mossc_app::{OrderBackupKind, OrderBackupListData};

impl MosscWindow {
    pub(crate) fn open_order_backup_dialog(
        &mut self,
        data: OrderBackupListData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = data.kind;
        let title = match kind {
            OrderBackupKind::Mods => tr_static("还原模组排序备份"),
            OrderBackupKind::Plugins => tr_static("还原插件排序备份"),
        };
        let view = cx.entity();
        let backups = data.backups.clone();
        let profile = data.profile.clone();
        self.set_dialog_and_open(
            ActiveDialog::OrderBackupPicker,
            title,
            tr_static("关闭"),
            false,
            move |_w, _cx| {
                let mut list = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED()))
                            .child(format!("配置档案：{profile} · 点击一份备份立即还原")),
                    );
                for (i, item) in backups.iter().enumerate() {
                    let v = view.clone();
                    let file_name = item.file_name.clone();
                    let meta = format!(
                        "{} · {} 个条目 · {:.1} KB",
                        item.modified,
                        item.entry_count,
                        item.size_bytes as f64 / 1024.0
                    );
                    list = list.child(
                        div()
                            .id(format!("order-backup-{i}"))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(item.file_name.clone())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .w_full()
                            .px(px(12.))
                            .py(px(9.))
                            .rounded(px(m3::SHAPE_S))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .bg(rgb(SURFACE()))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER())))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_medium()
                                            .text_color(rgb(TEXT()))
                                            .truncate()
                                            .child(item.file_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(MUTED()))
                                            .child(meta),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(10.))
                                    .py(px(4.))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(rgb(CYAN_BG()))
                                    .text_size(px(11.5))
                                    .font_medium()
                                    .text_color(rgb(ON_TINT()))
                                    .child(tr_static("还原")),
                            )
                            .on_click(move |_, window, cx| {
                                let v = v.clone();
                                let file = file_name.clone();
                                v.update(cx, |this, cx| {
                                    this.dialog = None;
                                    this.dialog_view = None;
                                    this.dialog_drag = None;
                                    this.order_backup_list = None;
                                    let cmd = match kind {
                                        OrderBackupKind::Mods => {
                                            AppCommand::RestoreModOrderBackup(file)
                                        }
                                        OrderBackupKind::Plugins => {
                                            AppCommand::RestorePluginOrderBackup(file)
                                        }
                                    };
                                    this.dispatch(cmd, window, cx);
                                    cx.notify();
                                });
                            }),
                    );
                }
                list.into_any_element()
            },
            Some(640.),
            window,
            cx,
        );
        if let Some(dv) = self.dialog_view.as_mut() {
            dv.show_cancel = false;
        }
    }
}