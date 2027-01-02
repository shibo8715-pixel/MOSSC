//! 左侧模组列表面板：工具条、列头、虚拟列表行、冲突徽章与滚动条。

use super::*;

mod row;
mod scrollbar;

impl MosscWindow {
    /// 左侧模组列表顶部工具行：三点模组工具、排序备份/还原、已激活统计。
    pub(crate) fn render_mod_panel_toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let active_mods = self.state.as_ref().map(|s| s.mod_active_count).unwrap_or(0);
        let more = self.menu_trigger(
            "btn-mod-more",
            "模组工具",
            None,
            Some(IconName::Ellipsis),
            false,
            32.,
            cx,
            |this, cx| {
                this.open_dropdown = if this.open_dropdown == Some(DropdownKind::ModMore) {
                    None
                } else {
                    Some(DropdownKind::ModMore)
                };
                this.hover_summary = SummaryHover::None;
                cx.notify();
            },
        );
        let backup = div()
            .flex_shrink_0()
            .child(
                Button::new("btn-mod-backup")
                    .ghost()
                    .with_size(Size::Size(px(32.)))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::Archive)
                    .tooltip(tr("备份模组排序（UTC 时间戳，保留最近 10 份）"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hover_summary = SummaryHover::None;
                        this.dispatch(AppCommand::BackupModOrder, window, cx);
                    })),
            );
        let restore = div()
            .flex_shrink_0()
            .child(
                Button::new("btn-mod-restore")
                    .ghost()
                    .with_size(Size::Size(px(32.)))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::RotateCcw)
                    .tooltip(tr("从备份列表选择要还原的模组排序"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hover_summary = SummaryHover::None;
                        this.dispatch(
                            AppCommand::LoadOrderBackups(mossc_app::OrderBackupKind::Mods),
                            window,
                            cx,
                        );
                    })),
            );
        let check_updates = div().flex_shrink_0().child(
            Button::new("btn-mod-check-updates")
                .ghost()
                .with_size(Size::Size(px(32.)))
                .rounded(px(m3::SHAPE_FULL))
                .icon(IconName::RefreshCw)
                .tooltip(tr("全部检查更新"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.hover_summary = SummaryHover::None;
                    this.dispatch(AppCommand::CheckAllModUpdates, window, cx);
                })),
        );
        let summary = div()
            .id("mod-active-summary")
            .test_support()
            .child(self.anchor_capture("mod-active-summary"))
            .h(px(30.))
            .px(px(10.))
            .rounded_full()
            .bg(glass(CYAN_BG(), 0xCC))
            .border_1()
            .border_color(glass(ACCENT_COLOR(), 0x26))
            .flex()
            .items_center()
            .gap(px(5.))
            .flex_shrink_0()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                let want = if *hovered && this.open_dropdown.is_none() {
                    SummaryHover::Mods
                } else {
                    SummaryHover::None
                };
                if this.hover_summary != want {
                    this.hover_summary = want;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .text_size(px(m3::TYPE_LABEL_M))
                    .font_medium()
                    .line_height(px(16.))
                    .text_color(rgb(ON_TINT()))
                    .child(tr_static("已激活：")),
            )
            .child(
                div()
                    .id("active-mod-count")
                    .test_support()
                    .aria_label(active_mods.to_string())
                    .text_size(px(18.))
                    .font_semibold()
                    .line_height(px(22.))
                    .text_color(rgb(ACCENT_COLOR()))
                    .child(active_mods.to_string()),
            );

        div()
            .h(px(PANEL_TOOLBAR_H))
            .w_full()
            .flex()
            .items_center()
            .gap(px(3.))
            .px(px(10.))
            .bg(glass(PANE(), 0xB8))
            .border_b_1()
            .border_color(glass(ROW_LINE(), 0xD0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .mr(px(4.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .w(px(3.))
                            .h(px(16.))
                            .rounded_full()
                            .bg(rgb(ACCENT_COLOR())),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_TITLE_S))
                            .font_semibold()
                            .line_height(px(18.))
                            .text_color(rgb(TEXT()))
                            .child(tr_static("模组")),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(18.))
                    .mx(px(2.))
                    .rounded_full()
                    .bg(glass(BORDER_SOFT(), 0xCC))
                    .flex_shrink_0(),
            )
            .child(more)
            .child(backup)
            .child(restore)
            .child(check_updates)
            .child(div().flex_1())
            .child(summary)
            .into_any_element()
    }

}

impl MosscWindow {
    pub(crate) fn render_left_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let cols = fit_mod_cols(self.mod_cols, self.last_left_width);
        let header = div()
            .h(px(PANEL_HEADER_H))
            .w_full()
            .flex()
            .items_center()
            .px(px(12.))
            .bg(glass(SURFACE(), 0xA6))
            .border_b_1()
            .border_color(glass(ROW_LINE(), 0xD0))
            .text_size(px(m3::TYPE_LABEL_M))
            .font_medium()
            .text_color(rgb(MUTED()))
            .child(
                div().w(px(30.)).flex_shrink_0().flex().items_center().child(
                    Icon::new(IconName::Check)
                        .w(px(14.))
                        .h(px(14.))
                        .text_color(rgb(MUTED())),
                ),
            )
            .child(self.col_header(false, "col-resize", tr_static("名称"), 0, cols[0], cx))
            .child(self.col_header(false, "col-resize", tr_static("备注"), 1, cols[1], cx))
            .child(self.col_header(false, "col-resize", tr_static("版本"), 2, cols[2], cx))
            .child(self.col_header(false, "col-resize", tr_static("冲突"), 3, cols[3], cx))
            .child(
                div()
                    .w(px(44.))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(tr_static("优先级")),
            );

        let entity = cx.entity();
        let sizes = self.mod_row_sizes.clone();
        let scroll = self.mod_scroll.clone();
        let list = v_virtual_list(
            entity,
            "mods-virtual",
            sizes,
            move |this, range, _window, cx| {
                range
                    .filter_map(|ix| this.render_mod_row(ix, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&scroll);

        let mut list_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(list.flex_1().min_h_0().w_full())
            .child(self.render_scrollbar(true, cx));
        if self.mod_view.is_empty() {
            let hint = if !self.mod_filter.trim().is_empty() || self.mod_group.is_some() {
                tr_static("当前分组或搜索条件下没有模组")
            } else {
                tr_static("没有模组")
            };
            list_area = list_area.child(
                div()
                    .id("mods-empty-hint")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(46.))
                            .rounded_full()
                            .bg(glass(ACCENT_COLOR(), 0x14))
                            .border_1()
                            .border_color(glass(ACCENT_COLOR(), 0x26))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Inbox)
                                    .w(px(21.))
                                    .h(px(21.))
                                    .text_color(rgb(ACCENT_COLOR())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child(hint),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("点击左侧“安装模组”添加模组，或调整底部分组与搜索条件。")),
                    ),
            );
        }

        let footer = div()
            .h(px(FOOTER_H))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .bg(glass(PANE(), 0xB8))
            .border_t_1()
            .border_color(glass(ROW_LINE(), 0xD0))
            .child(
                div()
                    .id("btn-unmanaged-group")
                    .test_support()
                    .relative()
                    .role(Role::Button)
                    .aria_label(if let Some(g) = self.mod_group.as_deref() {
                        format!("{}：{g}", tr_static("分组"))
                    } else {
                        tr_static("分组").to_owned()
                    })
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(m3::SHAPE_FULL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                    .active(|s| s.bg(glass(SELECT_BG(), 0xA6)))
                    .child(
                        div()
                            .text_size(px(m3::TYPE_LABEL_M))
                            .font_medium()
                            .line_height(px(16.))
                            .text_color(rgb(if self.mod_group.is_some() {
                                ACCENT_COLOR()
                            } else {
                                MUTED()
                            }))
                            .child(if let Some(g) = self.mod_group.as_deref() {
                                format!("{}：{g}", tr_static("分组"))
                            } else {
                                tr_static("分组").to_owned()
                            }),
                    )
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(MUTED())),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_dropdown = if this.open_dropdown == Some(DropdownKind::UnmanagedGroup) {
                            None
                        } else {
                            Some(DropdownKind::UnmanagedGroup)
                        };
                        cx.notify();
                    }))
                    .child(self.anchor_capture("btn-unmanaged-group")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        let focused = this
                            .inputs
                            .mod_filter
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        if focused {
                            window.blur(cx);
                            cx.notify();
                        }
                    }))
                    .child(Input::new(&self.inputs.mod_filter).aria_label("搜索模组")),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .child(self.render_mod_panel_toolbar(cx))
            .child(header)
            .child(list_area)
            .child(footer)
            .into_any_element()
    }

    pub(crate) fn col_header(
        &self,
        plugin: bool,
        id_prefix: &'static str,
        label: &'static str,
        idx: usize,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hot = div()
            .id(ElementId::Name(format!("{id_prefix}-{idx}").into()))
            .test_support()
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .w(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m3::SHAPE_S))
            .hover(|s| s.bg(glass(HOVER(), 0xB8)))
            .active(|s| s.bg(glass(SELECT_BG(), 0xB8)))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.begin_col_drag(plugin, idx, px_f32(ev.position.x), cx);
                }),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(12.))
                    .rounded(px(1.))
                    .bg(rgb(COL_GUIDE())),
            );
        // 最右侧外边界（第 4 列右缘）不可拖拽：表宽始终满铺，由面板宽度决定。
        let mut cell = div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(label);
        if idx < 3 {
            cell = cell.child(hot);
        }
        cell.into_any_element()
    }

    /// Overwrite 专属“熔金”侧翼：靠近中央胶囊的短横条更亮更长，向外渐短渐隐，
    /// 与分组符的圆点阵 Leader 明显区分。
    pub(crate) fn overwrite_wing(near_right: bool) -> AnyElement {
        const SEGS: [(f32, f32, u32); 6] = [
            (22., 5., 168),
            (15., 4., 132),
            (10., 3., 96),
            (7., 2., 66),
            (4., 2., 42),
            (3., 1., 26),
        ];
        let mut row = div()
            .flex_1()
            .min_w_0()
            .h(px(14.))
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_hidden();
        row = if near_right {
            row.justify_end()
        } else {
            row.justify_start()
        };
        let push = |row: Div, (w, h, alpha): (f32, f32, u32)| {
            row.child(
                div()
                    .flex_shrink_0()
                    .w(px(w))
                    .h(px(h))
                    .rounded_full()
                    .bg(glass(OVERWRITE_GLOW(), alpha)),
            )
        };
        if near_right {
            for seg in SEGS.iter().rev() {
                row = push(row, *seg);
            }
        } else {
            for seg in SEGS.iter() {
                row = push(row, *seg);
            }
        }
        row.into_any_element()
    }

    /// 分组符两侧的点阵装饰：靠近中央胶囊的圆点更大更清晰，向两侧渐小渐隐。
    pub(crate) fn separator_leader(dot_hex: u32, mirrored: bool) -> AnyElement {
        const DOTS: usize = 16;
        let mut row = div()
            .flex_1()
            .min_w_0()
            .h(px(18.))
            .flex()
            .items_center()
            .gap(px(5.))
            .overflow_hidden()
            .when(mirrored, |d| d.flex_row_reverse());
        for i in 0..DOTS {
            let t = 1.0 - i as f32 / (DOTS as f32 - 1.0);
            let size = if i == 0 {
                5.0
            } else if i <= 2 {
                3.5
            } else {
                2.5
            };
            let alpha = (0.20 + 0.55 * t).clamp(0.0, 1.0);
            row = row.child(
                div()
                    .flex_shrink_0()
                    .size(px(size))
                    .rounded_full()
                    .bg(glass(dot_hex, (alpha * 255.0) as u32)),
            );
        }
        row.into_any_element()
    }
}
