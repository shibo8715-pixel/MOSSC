//! ModMore 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel.w(px(312.));
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(m3::TYPE_LABEL_M))
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child("模组工具"),
                );
                panel = panel
                    .child(self.more_menu_item(
                        "mod-more-create-mod",
                        "创建新模组…",
                        IconName::Plus,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.open_new_mod_dialog(window, cx);
                        },
                    ))
                    .child(self.more_menu_item(
                        "mod-more-create-separator",
                        "创建分组符…",
                        IconName::Plus,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.open_new_separator_dialog(window, cx);
                        },
                    ))
                    .child(
                        div()
                            .h(px(1.))
                            .mx(px(8.))
                            .my(px(4.))
                            .bg(rgb(BORDER())),
                    )
                    .child(self.more_menu_item(
                        "mod-more-enable-all",
                        "启用所有模组",
                        IconName::CircleCheck,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.dispatch(AppCommand::SetAllModsEnabled(true), window, cx);
                        },
                    ))
                    .child(self.more_menu_item(
                        "mod-more-disable-all",
                        "禁用所有模组",
                        IconName::CircleAlert,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.dispatch(AppCommand::SetAllModsEnabled(false), window, cx);
                        },
                    ))
                    .child(
                        div()
                            .h(px(1.))
                            .mx(px(8.))
                            .my(px(4.))
                            .bg(rgb(BORDER())),
                    )
                    .child(self.more_menu_item(
                        "mod-more-collapse-all",
                        "折叠全部分组符",
                        IconName::ChevronDown,
                        cx,
                        |this, _, cx| {
                            this.open_dropdown = None;
                            this.set_all_separators_collapsed(true, cx);
                        },
                    ))
                    .child(self.more_menu_item(
                        "mod-more-expand-all",
                        "展开全部分组符",
                        IconName::ChevronRight,
                        cx,
                        |this, _, cx| {
                            this.open_dropdown = None;
                            this.set_all_separators_collapsed(false, cx);
                        },
                    ))
                    .child(
                        div()
                            .h(px(1.))
                            .mx(px(8.))
                            .my(px(4.))
                            .bg(rgb(BORDER())),
                    )
                    .child(self.more_menu_item(
                        "mod-more-backup",
                        "备份模组排序",
                        IconName::Archive,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.dispatch(AppCommand::BackupModOrder, window, cx);
                        },
                    ))
                    .child(self.more_menu_item(
                        "mod-more-restore",
                        "还原模组排序",
                        IconName::RotateCcw,
                        cx,
                        |this, window, cx| {
                            this.open_dropdown = None;
                            this.dispatch(
                                AppCommand::LoadOrderBackups(mossc_app::OrderBackupKind::Mods),
                                window,
                                cx,
                            );
                        },
                    ));
        panel
    }
}