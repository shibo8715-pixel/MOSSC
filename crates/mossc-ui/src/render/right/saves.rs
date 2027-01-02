//! 存档页签渲染。

use super::*;

impl MosscWindow {
    pub(crate) fn render_saves_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let saves = state.saves.clone();
        let backups = state.save_backups.clone();
        let selected_save = self.selected_save.clone();
        let save_info = self.save_info.clone();
        let save_info_loading = self.save_info_loading;

        let mut col = div()
            .id("saves-tab")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .px(px(16.))
            .py(px(12.))
            .gap(px(8.))
            .child(section_header(
                IconName::Save,
                format!("当前存档（{}）", saves.len()),
                Some(tr_static("点击上方存档可查看角色信息与缩略图。").to_owned()),
                Some(
                    Button::new("btn-backup-saves")
                        .primary()
                        .compact()
                        .rounded(px(m3::SHAPE_FULL))
                        .icon(IconName::Save)
                        .label("备份当前存档")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch(AppCommand::BackupSaves, window, cx);
                        }))
                        .into_any_element(),
                ),
            ));
        let mut saves_list = div()
            .id("saves-list")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .max_h(px(324.))
            .overflow_y_scroll();
        if saves.is_empty() {
            saves_list = saves_list.child(
                div()
                    .py(px(12.))
                    .text_size(px(m3::TYPE_BODY_M))
                    .text_color(rgb(MUTED()))
                    .child("当前 profile 没有存档文件"),
            );
        }
        for (ix, r) in saves.iter().enumerate() {
            let selected = selected_save.as_deref() == Some(r.name.as_str());
            let save_name = r.name.clone();
            let delete_name = r.name.clone();
            saves_list = saves_list.child(
                div()
                    .id(ElementId::Name(format!("save-row-{ix}").into()))
                    .test_support()
                    .aria_selected(selected)
                    .h(px(44.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .rounded(px(m3::SHAPE_M))
                    .bg(if selected {
                        glass(SELECT_BG(), 0xCC)
                    } else {
                        glass(PANEL(), 0x8C)
                    })
                    .border_1()
                    .border_color(if selected {
                        rgb(ACCENT_COLOR())
                    } else {
                        glass(BORDER_SOFT(), 0x66)
                    })
                    .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                    .active(|s| s.bg(glass(SELECT_BG(), 0xB8)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected_save = Some(save_name.clone());
                        this.save_info = None;
                        this.save_info_loading = true;
                        this.dispatch(AppCommand::LoadSaveInfo(save_name.clone()), window, cx);
                        cx.notify();
                    }))
                    .child(
                        Icon::new(IconName::Save)
                            .w(px(18.))
                            .h(px(18.))
                            .flex_shrink_0()
                            .text_color(rgb(if selected { ACCENT_COLOR() } else { MUTED() })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_medium()
                            .when(selected, |d| d.text_color(rgb(ON_SELECT())))
                            .child(r.name.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(r.detail.clone()),
                    )
                    .child(row_action_button(
                        ElementId::Name(format!("delete-save-{ix}").into()),
                        "删除",
                        ActionStyle::Danger,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_confirm(
                                PendingAction::DeleteSave(delete_name.clone()),
                                window,
                                cx,
                            );
                        })),
                    )),
            );
        }
        col = col.child(saves_list);

        // 存档详情区：点击上方存档后显示角色信息与缩略图。
        let mut detail = div()
            .id("save-info-panel")
            .test_support()
            .w_full()
            .min_h(px(148.))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(m3::SHAPE_M))
            .bg(glass(PANEL(), 0xA6))
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0xCC))
            .shadow_sm()
            .child(sub_heading(format!(
                "{}（{}）",
                tr_static("存档信息"),
                saves.len()
            )));
        match (&selected_save, &save_info) {
            (None, _) => {
                detail = detail.child(
                    div()
                        .py(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(m3::TYPE_BODY_M))
                        .text_color(rgb(MUTED()))
                        .child(tr_static("点击上方存档查看信息")),
                );
            }
            (Some(_), None) if save_info_loading => {
                detail = detail.child(
                    div()
                        .py(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(m3::TYPE_BODY_M))
                        .text_color(rgb(MUTED()))
                        .child(tr_static("正在读取存档…")),
                );
            }
            (Some(_), None) => {}
            (Some(_), Some(info)) => {
                if let Some(err) = &info.error {
                    detail = detail.child(
                        div()
                            .p_2()
                            .rounded(px(10.))
                            .bg(rgb(DANGER_CONTAINER()))
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(DANGER()))
                            .whitespace_normal()
                            .child(format!("存档解析失败：{err}")),
                    );
                }
                let thumb = if let Some(bytes) = info.thumbnail_bmp.clone() {
                    div()
                        .w(px(320.))
                        .h(px(192.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(rgb(SURFACE_LOW()))
                        .border_1()
                        .border_color(rgb(BORDER_SOFT()))
                        .overflow_hidden()
                        .child(
                            img(std::sync::Arc::new(Image::from_bytes(ImageFormat::Bmp, bytes)))
                                .w_full()
                                .h_full()
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                } else {
                    div()
                        .w(px(320.))
                        .h(px(192.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(rgb(SURFACE_LOW()))
                        .border_1()
                        .border_color(rgb(BORDER_SOFT()))
                        .text_size(px(m3::TYPE_BODY_S))
                        .text_color(rgb(MUTED()))
                        .child(tr_static("暂无预览图"))
                        .into_any_element()
                };
                let mut info_rows: Vec<(&'static str, String)> = Vec::new();
                info_rows.push((
                    tr_static("角色"),
                    info.player_name.clone().unwrap_or_else(|| "—".into()),
                ));
                info_rows.push((
                    tr_static("等级"),
                    info.level.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                ));
                info_rows.push((
                    tr_static("地点"),
                    info.location.clone().unwrap_or_else(|| "—".into()),
                ));
                info_rows.push((
                    tr_static("游戏日期"),
                    info.game_date.clone().unwrap_or_else(|| "—".into()),
                ));
                info_rows.push((
                    tr_static("种族"),
                    info.race.clone().unwrap_or_else(|| "—".into()),
                ));
                info_rows.push((
                    tr_static("性别"),
                    match info.sex {
                        Some(0) => tr_static("男").to_owned(),
                        Some(1) => tr_static("女").to_owned(),
                        Some(v) => format!("{v}"),
                        None => "—".into(),
                    },
                ));
                info_rows.push((tr_static("文件大小"), format_archive_size(info.file_size)));
                if let Some(m) = &info.modified {
                    info_rows.push((tr_static("保存时间"), m.clone()));
                }
                let info_col = div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(info_rows.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(76.))
                                    .flex_shrink_0()
                                    .text_size(px(m3::TYPE_BODY_S))
                                    .text_color(rgb(MUTED()))
                                    .child(k),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .whitespace_normal()
                                    .text_size(px(m3::TYPE_BODY_S))
                                    .text_color(rgb(TEXT()))
                                    .child(v),
                            )
                    }));
                detail = detail
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(info.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(14.))
                            .w_full()
                            .child(thumb)
                            .child(info_col),
                    );
            }
        }
        col = col.child(detail);

        // 存档备份区：作为弹性卡片填满页面剩余高度，空态居中提示，避免下方出现无归属的大片空白。
        let mut backup_panel = div()
            .id("save-backups-panel")
            .test_support()
            .w_full()
            .flex_1()
            .min_h(px(132.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(m3::SHAPE_M))
            .bg(glass(PANEL(), 0xA6))
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0xCC))
            .shadow_sm()
            .child(sub_heading(format!("存档备份（{}）", backups.len())));
        if backups.is_empty() {
            backup_panel = backup_panel.child(
                div()
                    .flex_1()
                    .min_h(px(72.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .child(
                        Icon::new(IconName::Save)
                            .w(px(22.))
                            .h(px(22.))
                            .text_color(rgb(MUTED())),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child("暂无存档备份"),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child("点击右上角“备份当前存档”即可保留一份可还原的存档副本。"),
                    ),
            );
        } else {
            let mut backup_rows = div()
                .id("save-backup-list")
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .overflow_y_scroll();
            for (ix, r) in backups.iter().enumerate() {
                let name = r.name.clone();
                backup_rows = backup_rows.child(
                    div()
                        .id(ElementId::Name(format!("backup-row-{ix}").into()))
                        .test_support()
                        .h(px(48.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(14.))
                        .rounded(px(m3::SHAPE_M))
                        .bg(glass(PANEL(), 0x96))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0x80))
                        .hover(|s| s.bg(glass(HOVER(), 0xA6)).border_color(glass(ACCENT_COLOR(), 0x55)))
                        .active(|s| s.bg(glass(SELECT_BG(), 0xA8)))
                        .child(Icon::new(IconName::Inbox).w(px(18.)).h(px(18.)).flex_shrink_0().text_color(rgb(MUTED())))
                        .child(div().flex_1().min_w(px(0.)).truncate().font_medium().child(r.name.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(MUTED()))
                                .child(r.detail.clone()),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("restore-backup-{ix}").into()))
                                .outline()
                                .compact()
                                .rounded(px(m3::SHAPE_FULL))
                                .label("还原…")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_confirm(
                                        PendingAction::RestoreSaveBackup(name.clone()),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
            }
            backup_panel = backup_panel.child(backup_rows);
        }
        col = col.child(backup_panel);
        col.into_any_element()
    }
}
