//! 插件页签：工具条（排序/筛选/分组等操作）与插件行渲染。

use super::*;

impl MosscWindow {
    /// 右侧主标签行内的紧凑插件工具组：排序备份/还原、已激活统计。
    pub(crate) fn render_plugin_tab_tools(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let active = state.plugin_active_count;
        div()
            .flex()
            .items_center()
            .gap(px(3.))
            .child(
                Button::new("btn-plugin-backup")
                    .ghost()
                    .with_size(Size::Size(px(30.)))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::Archive)
                    .tooltip(tr("备份插件排序（UTC 时间戳，保留最近 10 份）"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hover_summary = SummaryHover::None;
                        this.dispatch(AppCommand::BackupPluginOrder, window, cx);
                    })),
            )
            .child(
                Button::new("btn-plugin-restore")
                    .ghost()
                    .with_size(Size::Size(px(30.)))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::RotateCcw)
                    .tooltip(tr("从备份列表选择要还原的插件排序"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hover_summary = SummaryHover::None;
                        this.dispatch(
                            AppCommand::LoadOrderBackups(mossc_app::OrderBackupKind::Plugins),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                div()
                    .id("plugin-active-summary")
                    .test_support()
                    .child(self.anchor_capture("plugin-active-summary"))
                    .flex_shrink_0()
                    .h(px(30.))
                    .px(px(10.))
                    .rounded_full()
                    .bg(glass(CYAN_BG(), 0xCC))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x26))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        let want = if *hovered && this.open_dropdown.is_none() {
                            SummaryHover::Plugins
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
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .line_height(px(16.))
                            .text_color(rgb(ON_TINT()))
                            .child(tr_static("已激活：")),
                    )
                    .child(
                        div()
                            .id("plugin-active-count")
                            .test_support()
                            .aria_label(active.to_string())
                            .text_size(px(16.))
                            .font_semibold()
                            .line_height(px(20.))
                            .text_color(rgb(ACCENT_COLOR()))
                            .child(active.to_string()),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_plugins_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let cols = fit_plugin_cols(self.plugin_cols, self.last_right_width);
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
            .child(self.col_header(true, "plugin-col-resize", tr_static("名称"), 0, cols[0], cx))
            .child(self.col_header(true, "plugin-col-resize", tr_static("标志"), 1, cols[1], cx))
            .child(self.col_header(true, "plugin-col-resize", tr_static("优先级"), 2, cols[2], cx))
            .child(self.col_header(true, "plugin-col-resize", tr_static("Mod 索引"), 3, cols[3], cx));

        let entity = cx.entity();
        let sizes = self.plugin_row_sizes.clone();
        let scroll = self.plugin_scroll.clone();
        let list = v_virtual_list(
            entity,
            "plugins-virtual",
            sizes,
            move |this, range, _window, cx| {
                range
                    .filter_map(|ix| this.render_plugin_row(ix, cx))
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
            .child(self.render_scrollbar(false, cx));
        if self.plugin_view.is_empty() {
            let filtered = !self.plugin_filter.trim().is_empty() || self.plugin_group != PluginGroup::All;
            let hint = tr_static(if filtered {
                "当前分组或搜索条件下没有插件"
            } else {
                "没有插件"
            });
            let desc = tr_static(if filtered {
                "尝试切换底部分组，或调整搜索条件。"
            } else {
                "在左侧启用包含插件（ESM / ESP / ESL）的模组后，插件会按优先级显示在这里。"
            });
            list_area = list_area.child(
                div()
                    .id("plugins-empty-hint")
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
                                Icon::new(if filtered {
                                    IconName::Search
                                } else {
                                    IconName::Puzzle
                                })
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
                            .max_w(px(360.))
                            .text_center()
                            .text_size(px(m3::TYPE_BODY_S))
                            .line_height(px(18.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(desc),
                    ),
            );
        }

        let group = self.plugin_group;
        let group_label = group.trigger_label();
        let group_active = group != PluginGroup::All;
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
                    .id("plugin-group-dropdown")
                    .test_support()
                    .relative()
                    .role(Role::Button)
                    .aria_label(format!("插件分组：{group_label}"))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(m3::SHAPE_FULL))
                    .when(group_active, |d| d.bg(glass(CYAN_BG(), 0xCC)))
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
                            .text_color(rgb(if group_active { ON_TINT() } else { MUTED() }))
                            .child(group_label),
                    )
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(if group_active { ON_TINT() } else { MUTED() })),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_dropdown = if this.open_dropdown
                            == Some(DropdownKind::PluginGroup)
                        {
                            None
                        } else {
                            Some(DropdownKind::PluginGroup)
                        };
                        this.hover_summary = SummaryHover::None;
                        cx.notify();
                    }))
                    .child(self.anchor_capture("plugin-group-dropdown")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        let focused = this
                            .inputs
                            .plugin_filter
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        if focused {
                            window.blur(cx);
                            cx.notify();
                        }
                    }))
                    .child(Input::new(&self.inputs.plugin_filter).aria_label("搜索插件")),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .child(header)
            .child(list_area)
            .child(footer)
            .into_any_element()
    }

    pub(crate) fn render_plugin_row(&mut self, view_ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let &plugin_idx = self.plugin_view.get(view_ix)?;
        let state = self.state.as_ref()?;
        let plugin = state.plugins.get(plugin_idx)?;
        let cols = fit_plugin_cols(self.plugin_cols, self.last_right_width);
        let is_primary = self.selected_plugin.as_deref() == Some(plugin.name.as_str());
        let batch_highlight = self.selected_plugins.len() > 1
            && self.selected_plugins.iter().any(|n| n == &plugin.name);
        let selected = is_primary || batch_highlight;
        let batch_menu = plugin_is_selectable(plugin)
            && self.selected_plugins.len() > 1
            && self.selected_plugins.iter().any(|n| n == &plugin.name);
        let batch_names: Vec<String> = if batch_menu {
            self.selected_batch_plugin_names()
        } else {
            Vec::new()
        };
        let from_selected_mod =
            self.selected_mod.as_deref().is_some_and(|sel| {
                plugin
                    .source_mod
                    .as_deref()
                    .is_some_and(|src| src.eq_ignore_ascii_case(sel))
            });
        let bg = if selected {
            glass(SELECT_BG(), 0xCC)
        } else if from_selected_mod {
            glass(CYAN_BG(), 0xCC)
        } else {
            glass(PANEL(), 0x8C)
        };
        let drop_target = self.drag_plugin_hover == Some(view_ix);
        let hover_bg = if selected {
            glass(SELECT_BG(), 0xDC)
        } else if from_selected_mod {
            glass(CYAN_BG(), 0xE0)
        } else {
            glass(HOVER(), 0xA8)
        };
        let press_bg = if selected {
            glass(SELECT_BG(), 0xE8)
        } else if from_selected_mod {
            glass(CYAN_BG(), 0xEE)
        } else {
            glass(SELECT_BG(), 0xA6)
        };
        let entity = cx.entity();
        let plugin_for_menu = plugin.clone();
        let source_mod_id = plugin.source_mod.as_deref().and_then(|m| {
            self.state
                .as_ref()?
                .mods
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(m))
                .map(|r| r.id)
        });

        let first = div()
            .w(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id(row_id("plugin-toggle", &plugin.name))
                    .test_support()
                    .role(Role::CheckBox)
                    .aria_label(if plugin.active { "已启用" } else { "未启用" })
                    .size(px(20.))
                    .rounded_full()
                    .border_2()
                    .border_color(if plugin.active { rgb(ACCENT_COLOR()) } else { rgb(OUTLINE()) })
                    .bg(if plugin.active { rgb(ACCENT_COLOR()) } else { glass(PANEL(), 0x8C) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(ACCENT_COLOR())))
                    .on_click(cx.listener({
                        let pname = plugin.name.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.toggle_plugin(&pname, window, cx);
                        }
                    }))
                    .child(if plugin.active {
                        Icon::new(IconName::Check)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(ON_PRIMARY()))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            );

        let name_color = if plugin.missing {
            rgb(DANGER())
        } else if plugin.forced {
            rgb(WARN())
        } else if !plugin.active {
            rgb(OUTLINE())
        } else {
            rgb(TEXT())
        };
        let relation_bar = if selected {
            Some(SELECT_BAR())
        } else if from_selected_mod {
            Some(ACCENT_COLOR())
        } else {
            None
        };

        let row = div()
            .id(row_id("plugin-row", &plugin.name))
            .test_support()
            .role(Role::ListItem)
            .aria_selected(selected)
            .h(px(ROW_H))
            .w_full()
            .flex()
            .items_center()
            .px(px(12.))
            .bg(bg)
            .cursor_pointer()
            .hover(|s| s.bg(hover_bg))
            .active(|s| s.bg(press_bg))
            .border_b_1()
            .border_color(rgb(ROW_LINE()))
            .when(drop_target, |d| d.border_t_2().border_color(rgb(ACCENT_COLOR())))
            .when_some(relation_bar, |d, color| {
                d.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(4.))
                        .rounded_r(px(4.))
                        .bg(rgb(color)),
                )
            })
            .on_click(cx.listener({
                let pname = plugin.name.clone();
                move |this, ev: &ClickEvent, _, cx| {
                    let m = ev.modifiers();
                    this.select_plugin_with_modifiers(&pname, m.control, m.shift, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let pname = plugin.name.clone();
                    move |this, ev: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        this.begin_plugin_drag(&pname, px_f32(ev.position.y), cx);
                    }
                }),
            )
            .context_menu(move |menu, _, _| {
                if batch_menu && batch_names.len() > 1 {
                    let names_enable = batch_names.clone();
                    let names_disable = batch_names.clone();
                    let v_enable = entity.clone();
                    let v_disable = entity.clone();
                    return menu
                        .item(
                            PopupMenuItem::new(format!("已选 {} 个插件", batch_names.len()))
                                .disabled(true),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量启用所选")).on_click(
                                move |_, window, cx| {
                                    let v = v_enable.clone();
                                    let names = names_enable.clone();
                                    v.update(cx, |this, cx| {
                                        this.toggle_plugins_batch(names, true, window, cx)
                                    });
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量停用所选")).on_click(
                                move |_, window, cx| {
                                    let v = v_disable.clone();
                                    let names = names_disable.clone();
                                    v.update(cx, |this, cx| {
                                        this.toggle_plugins_batch(names, false, window, cx)
                                    });
                                },
                            ),
                        );
                }
                let v1 = entity.clone();
                let v2 = entity.clone();
                let v3 = entity.clone();
                let pname = plugin_for_menu.name.clone();
                let source_label = plugin_for_menu
                    .source_mod
                    .clone()
                    .unwrap_or_else(|| "游戏本体".to_owned());
                let source_missing = matches!(source_label.as_str(), "缺失");
                menu.item(
                    PopupMenuItem::new(if plugin_for_menu.active { "禁用插件" } else { "启用插件" })
                        .disabled(plugin_for_menu.forced)
                        .on_click(move |_, window, cx| {
                            let v = v1.clone();
                            let n = pname.clone();
                            v.update(cx, |this, cx| this.toggle_plugin(&n, window, cx));
                        }),
                )
                .item(
                    PopupMenuItem::new("模组信息")
                        .disabled(source_mod_id.is_none())
                        .on_click(move |_, window, cx| {
                            let Some(id) = source_mod_id else { return };
                            let v = v3.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(AppCommand::LoadModInfo(id), window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("来源文件")
                        .disabled(source_missing)
                        .on_click(move |_, window, cx| {
                            let v = v2.clone();
                            let src = source_label.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(
                                    AppCommand::OpenExplorer(ExplorerTarget::PluginSource(src)),
                                    window,
                                    cx,
                                );
                            });
                        }),
                )
            });

        let show_dirty_flags = self
            .state
            .as_ref()
            .is_some_and(|s| s.show_dirty_plugin_flags);
        let initial_scan_pending = self
            .state
            .as_ref()
            .is_some_and(|s| s.initial_scan_pending);
        let flags = div()
            .w(px(cols[1]))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_hidden()
            .when(show_dirty_flags && initial_scan_pending, |d| {
                // 首次后台扫描尚未完成：用固定尺寸中性占位，扫描结束后一次性替换为真实徽章。
                d.child(
                    div()
                        .id(row_id("plugin-dirty-placeholder", &plugin.name))
                        .test_support()
                        .flex_shrink_0()
                        .w(px(58.))
                        .h(px(18.))
                        .rounded(px(m3::SHAPE_S))
                        .bg(glass(HOVER(), 0x66)),
                )
            })
            .when(show_dirty_flags && !initial_scan_pending, |d| {
                d.when_some(plugin.dirty.as_deref(), |d, dirty| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .max_w_full()
                        .overflow_hidden()
                        .text_size(px(m3::TYPE_LABEL_S))
                        .font_medium()
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(m3::SHAPE_S))
                        .bg(rgb(WARN_CONTAINER()))
                        .text_color(rgb(WARN()))
                        .truncate()
                        .child(format!("{} · {}", tr_static("脏插件"), dirty)),
                )
            })
            })
            .children(
                plugin
                    .badges
                    .iter()
                    .filter(|b| b.as_str() != "脏插件")
                    .take(4)
                    .map(|b| {
                        let (color, bg) = if b.contains("缺失") || b.contains("错误") || b.contains("缺") {
                            (DANGER(), DANGER_CONTAINER())
                        } else if b.contains("强制") || b.contains("脏") {
                            (WARN(), WARN_CONTAINER())
                        } else {
                            (ON_TINT(), CYAN_BG())
                        };
                        div()
                            .flex_shrink_0()
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(m3::SHAPE_S))
                            .bg(rgb(bg))
                            .text_color(rgb(color))
                            .child(b.clone())
                            .into_any_element()
                    }),
            );

        let mod_index = plugin.mod_index.clone().unwrap_or_else(|| "—".into());

        let row_el = div()
            .relative()
            .w_full()
            .child(
                row.child(first)
                    .child(
                        div()
                            .w(px(cols[0]))
                            .flex_shrink_0()
                            .min_w_0()
                            .pr(px(6.))
                            .truncate()
                            .font_medium()
                            .text_color(name_color)
                            .when(plugin.forced, |d| d.font_semibold())
                            .child(plugin.name.clone()),
                    )
                    .child(flags)
                    .child(
                        div()
                            .w(px(cols[2]))
                            .flex_shrink_0()
                            .text_size(px(m3::TYPE_LABEL_M))
                            .text_color(rgb(MUTED()))
                            .child(plugin.order.to_string()),
                    )
                    .child(
                        div()
                            .w(px(cols[3]))
                            .flex_shrink_0()
                            .text_size(px(m3::TYPE_LABEL_M))
                            .font_family(m3::MONO_FONT_FAMILY)
                            .text_color(rgb(MUTED()))
                            .truncate()
                            .child(mod_index),
                    ),
            )
            .into_any_element();
        let _ = plugin_for_menu;
        Some(row_el)
    }
}
