//! 模组信息多标签面板：概览、文本文档、INI、文件列表、冲突、可选 ESP 等页签。

use super::*;

/// “模组信息”多标签面板（含可选 ESP 管理）。
pub(super) struct ModInfoPanel {
    pub(super) data: ModInfoData,
    pub(super) tab: usize,
    pub(super) view: Entity<MosscWindow>,
}

impl ModInfoPanel {
    const TABS: [&'static str; 9] = [
        "文本文档",
        "INI 文件",
        "图片",
        "可选 ESP",
        "冲突",
        "类别",
        "Nexus 信息",
        "备注",
        "文件目录",
    ];

    fn kv_box(&self, k: &'static str, v: String) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static(k)),
            )
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_M))
                    .text_color(rgb(TEXT()))
                    .whitespace_normal()
                    .child(v),
            )
            .into_any_element()
    }

    fn kv_rows(&self, rows: impl IntoIterator<Item = (&'static str, String)>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .children(rows.into_iter().map(|(k, v)| self.kv_box(k, v)))
            .into_any_element()
    }

    fn mod_kind_label(kind: ModKind) -> &'static str {
        match kind {
            ModKind::Enabled => "已启用",
            ModKind::Disabled => "已禁用",
            ModKind::SeparatorExpanded | ModKind::SeparatorCollapsed => "分组符",
            ModKind::Unmanaged => "非托管条目",
            ModKind::Overwrite => "Overwrite 输出层",
        }
    }

    fn text_block(&self, text: &str) -> AnyElement {
        div()
            .w_full()
            .max_h(px(340.))
            .overflow_y_scrollbar()
            .p_3()
            .rounded(px(10.))
            .bg(glass(PANEL(), 0x99))
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0x99))
            .text_size(px(m3::TYPE_BODY_S))
            .text_color(rgb(TEXT()))
            .whitespace_normal()
            .child(text.to_owned())
            .into_any_element()
    }

    fn render_optional_esps(&self, _cx: &mut Context<Self>) -> AnyElement {
        let data = &self.data;
        let view = self.view.clone();
        let left_rows = if data.optional_esps.is_empty() {
            div().child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_xs()
                    .text_color(rgb(MUTED()))
                    .child(tr_static("该模组没有可选插件")),
            )
            .into_any_element()
        } else {
            let mut col = div().flex().flex_col().gap_1().w_full();
            for plugin in &data.optional_esps {
                let name = plugin.clone();
                let v = view.clone();
                let id = data.id;
                col = col.child(
                    div()
                        .id(ElementId::Name(format!("opt-esp-left-{name}").into()))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(glass(PANEL(), 0x99))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0x88))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(TEXT()))
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("opt-esp-remove-{name}").into()))
                                .test_support()
                                .role(Role::Button)
                                .aria_label(format!("启用并移回可用 ESP：{name}"))
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .bg(rgb(CYAN_BG()))
                                .text_color(rgb(ACCENT_COLOR()))
                                .cursor_pointer()
                                .hover(|s| s.bg(glass(HOVER(), 0xCC)))
                                .child("+")
                                .on_click(move |_, window, cx| {
                                    let v = v.clone();
                                    let name = name.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::SetPluginOptional {
                                                mod_id: id,
                                                plugin: name,
                                                optional: false,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        ),
                );
            }
            col.into_any_element()
        };
        let right_rows = if data.available_esps.is_empty() {
            div().child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_xs()
                    .text_color(rgb(MUTED()))
                    .child(tr_static("全部可用")),
            )
            .into_any_element()
        } else {
            let mut col = div().flex().flex_col().gap_1().w_full();
            for plugin in &data.available_esps {
                let name = plugin.clone();
                let v = view.clone();
                let id = data.id;
                col = col.child(
                    div()
                        .id(ElementId::Name(format!("avail-esp-right-{name}").into()))
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(glass(PANEL(), 0x99))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0x88))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(TEXT()))
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("avail-esp-add-{name}").into()))
                                .test_support()
                                .role(Role::Button)
                                .aria_label(format!("禁用并移入可选 ESP：{name}"))
                                .size(px(22.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .bg(rgb(CYAN_BG()))
                                .text_color(rgb(ACCENT_COLOR()))
                                .cursor_pointer()
                                .hover(|s| s.bg(glass(HOVER(), 0xCC)))
                                .child("−")
                                .on_click(move |_, window, cx| {
                                    let v = v.clone();
                                    let name = name.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::SetPluginOptional {
                                                mod_id: id,
                                                plugin: name,
                                                optional: true,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        ),
                );
            }
            col.into_any_element()
        };
        let col_header = |label: &'static str| {
            div()
                .pb(px(4.))
                .text_size(px(m3::TYPE_LABEL_S))
                .font_semibold()
                .text_color(rgb(MUTED()))
                .child(tr_static(label))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED()))
                    .whitespace_normal()
                    .child("右侧“可用 ESP”点击 ➖ 禁用并移入左侧“可选 ESP”（仅从 ESP 列表隐藏、不删除文件）；左侧点击 ➕ 重新启用并放回“可用 ESP”。停用 ESP 不影响左侧模组的启用状态。"),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(col_header("可选 ESP"))
                            .child(
                                div()
                                    .max_h(px(300.))
                                    .overflow_y_scrollbar()
                                    .child(left_rows),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .pt(px(22.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_color(rgb(ACCENT_COLOR()))
                            .child("→")
                            .child("←"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(col_header("可用 ESP"))
                            .child(
                                div()
                                    .max_h(px(300.))
                                    .overflow_y_scrollbar()
                                    .child(right_rows),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_tab_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.data;
        match self.tab {
            0 => {
                let mut col = div().flex().flex_col().gap_2().w_full();
                if let Some(path) = &d.path {
                    col = col.child(self.kv_box("路径", path.clone()));
                }
                col = col.child(self.kv_box(
                    "文件",
                    format!(
                        "{} 个文件 · {}",
                        d.file_count,
                        human_size(d.total_size)
                    ),
                ));
                if let Some(readme) = &d.readme_text {
                    col = col
                        .child(self.kv_box(
                            "文档",
                            d.readme_name.clone().unwrap_or_else(|| "readme".into()),
                        ))
                        .child(self.text_block(readme));
                } else if !d.plugin_names.is_empty() {
                    col = col
                        .child(self.kv_box("来源插件", d.plugin_names.join("、")))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED()))
                                .child(tr_static("暂无文本文档")),
                        );
                } else {
                    col = col.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child(tr_static("暂无文本文档")),
                    );
                }
                col.into_any_element()
            }
            1 => {
                let mut col = div().flex().flex_col().gap_2().w_full();
                if let Some(p) = &d.meta_path {
                    col = col.child(self.kv_box("路径", p.clone()));
                }
                if let Some(raw) = &d.meta_raw {
                    col = col.child(self.text_block(raw));
                } else {
                    col = col.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child(tr_static("未找到 INI 文件")),
                    );
                }
                if let Some(err) = &d.meta_error {
                    col = col.child(
                        div()
                            .p_2()
                            .rounded(px(10.))
                            .bg(rgb(WARN_CONTAINER()))
                            .text_xs()
                            .text_color(rgb(WARN()))
                            .child(format!("meta.ini 读取异常：{err}")),
                    );
                }
                col.into_any_element()
            }
            2 => {
                let mut col = div().flex().flex_col().gap_2().w_full();
                if let Some(img_path) = &d.preview_image {
                    col = col.child(
                        div()
                            .w_full()
                            .h(px(320.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.))
                            .bg(glass(PANEL(), 0x99))
                            .border_1()
                            .border_color(glass(BORDER_SOFT(), 0x99))
                            .overflow_hidden()
                            .child(
                                img(std::path::PathBuf::from(img_path))
                                    .max_w_full()
                                    .max_h_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                    );
                    col = col.child(self.kv_box("路径", img_path.clone()));
                } else {
                    col = col.child(
                        div()
                            .py(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("暂无预览图")),
                    );
                }
                col.into_any_element()
            }
            3 => self.render_optional_esps(cx),
            4 => {
                let rows = vec![
                    ("模组", d.name.clone()),
                    ("状态", Self::mod_kind_label(d.kind).to_owned()),
                    ("覆盖", format!("{} 项", d.conflict_wins)),
                    ("被覆盖", format!("{} 项", d.conflict_loses)),
                ];
                self.kv_rows(rows)
            }
            5 => {
                let mut rows: Vec<(&'static str, String)> = Vec::new();
                if let Some(c) = d.category.as_ref().filter(|s| !s.trim().is_empty()) {
                    rows.push(("分类", c.clone()));
                }
                if let Some(c) = d.nexus_category.as_ref().filter(|s| !s.trim().is_empty()) {
                    rows.push(("Nexus 分类", c.clone()));
                }
                if let Some(c) = d.game_name.as_ref().filter(|s| !s.trim().is_empty()) {
                    rows.push(("游戏", c.clone()));
                }
                if rows.is_empty() {
                    rows.push(("类别", "未记录".to_owned()));
                }
                self.kv_rows(rows)
            }
            6 => {
                let mut rows: Vec<(&'static str, String)> = Vec::new();
                for (k, v) in [
                    ("模组 ID", &d.modid),
                    ("版本", &d.version),
                    ("链接", &d.url),
                    ("安装包", &d.installation_file),
                    ("仓库", &d.repository),
                ] {
                    if let Some(val) = v.as_ref().filter(|s| !s.trim().is_empty()) {
                        rows.push((k, val.clone()));
                    }
                }
                rows.push(("模组 ID", d.modid.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "—".into())));
                if let Some(v) = d.tracked.as_ref().filter(|s| !s.trim().is_empty()) {
                    rows.push(("已追踪", v.clone()));
                }
                if let Some(v) = d.endorsed.as_ref().filter(|s| !s.trim().is_empty()) {
                    rows.push(("已点赞", v.clone()));
                }
                self.kv_rows(rows)
            }
            7 => {
                let mut rows: Vec<(&'static str, String)> = Vec::new();
                for (k, v) in [("备注", &d.notes), ("作者说明", &d.comments)] {
                    if let Some(val) = v.as_ref().filter(|s| !s.trim().is_empty()) {
                        rows.push((k, val.clone()));
                    }
                }
                if rows.is_empty() {
                    rows.push(("备注", "未填写备注".to_owned()));
                }
                self.kv_rows(rows)
            }
            _ => {
                let mut rows: Vec<(&'static str, String)> = Vec::new();
                rows.push(("状态", Self::mod_kind_label(d.kind).to_owned()));
                rows.push((
                    "优先级",
                    if d.priority > 0 { d.priority.to_string() } else { "—".to_owned() },
                ));
                if let Some(p) = &d.path {
                    rows.push((
                        "目录",
                        if d.dir_exists {
                            p.clone()
                        } else {
                            format!("{p}（目录不存在）")
                        },
                    ));
                } else if matches!(
                    d.kind,
                    ModKind::Unmanaged | ModKind::SeparatorExpanded | ModKind::SeparatorCollapsed
                ) {
                    rows.push(("目录", "无独立目录".to_owned()));
                }
                rows.push((
                    "文件",
                    format!("{} 个文件 · {}", d.file_count, human_size(d.total_size)),
                ));
                if !d.plugin_names.is_empty() {
                    rows.push(("插件", d.plugin_names.join("、")));
                } else if matches!(d.kind, ModKind::Enabled | ModKind::Disabled | ModKind::Overwrite) {
                    rows.push(("插件", "无".to_owned()));
                }
                if let Some(p) = &d.meta_path {
                    rows.push(("INI", p.clone()));
                }
                self.kv_rows(rows)
            }
        }
    }
}

impl Render for ModInfoPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .pb(px(8.))
            .border_b_1()
            .border_color(glass(BORDER_SOFT(), 0x99))
            .w_full();
        for (i, label) in Self::TABS.iter().enumerate() {
            let active = self.tab == i;
            tabs = tabs.child(
                div()
                    .id(ElementId::Name(format!("mod-info-tab-{i}").into()))
                    .test_support()
                    .role(Role::Tab)
                    .aria_selected(active)
                    .aria_label(tr_static(label))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(m3::SHAPE_M))
                    .cursor_pointer()
                    .text_size(px(m3::TYPE_BODY_S))
                    .font_medium()
                    .when(active, |d| {
                        d.bg(glass(SELECT_BG(), 0xD8)).text_color(rgb(ON_SELECT()))
                    })
                    .when(!active, |d| {
                        d.text_color(rgb(MUTED()))
                            .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                    })
                    .child(tr_static(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = i;
                        let v = this.view.clone();
                        v.update(cx, |win, cx| {
                            win.mod_info_tab = i;
                            cx.notify();
                        });
                        cx.notify();
                    })),
            );
        }
        let view_prev = self.view.clone();
        let view_next = self.view.clone();
        let body = self.render_tab_body(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(
                div()
                    .text_size(px(16.))
                    .font_semibold()
                    .text_color(rgb(TEXT()))
                    .child(self.data.name.clone()),
            )
            .child(tabs)
            .child(div().w_full().min_h(px(300.)).max_h(px(420.)).flex().flex_col().child(body))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .pt(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("mod-info-prev")
                                    .outline()
                                    .compact()
                                    .rounded(px(m3::SHAPE_FULL))
                                    .label(tr_static("上一个模组"))
                                    .on_click(cx.listener(move |_this, _, window, cx| {
                                        let v = view_prev.clone();
                                        v.update(cx, |win, cx| {
                                            win.open_adjacent_mod_info(-1, window, cx)
                                        });
                                    })),
                            )
                            .child(
                                Button::new("mod-info-next")
                                    .outline()
                                    .compact()
                                    .rounded(px(m3::SHAPE_FULL))
                                    .label(tr_static("下一个模组"))
                                    .on_click(cx.listener(move |_this, _, window, cx| {
                                        let v = view_next.clone();
                                        v.update(cx, |win, cx| {
                                            win.open_adjacent_mod_info(1, window, cx)
                                        });
                                    })),
                            ),
                    ),
            )
    }
}
