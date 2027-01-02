//! 模组行与冲突徽章渲染。

use super::*;

impl MosscWindow {
    pub(crate) fn render_mod_row(&mut self, view_ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item: ModViewItem = *self.mod_view.get(view_ix)?;
        let state = self.state.as_ref()?;
        let row_base = state.mods.get(item.row_idx)?;
        let mut row_override;
        let row = match self
            .live_mod_versions
            .get(&row_base.name.to_ascii_lowercase())
        {
            Some(latest) => {
                row_override = row_base.clone();
                row_override.version_status = match row_override.version.as_deref() {
                    Some(local) if mossc_app::versions_match(local, latest) => {
                        mossc_app::ModVersionStatus::UpToDate
                    }
                    Some(_) => mossc_app::ModVersionStatus::Outdated,
                    None => mossc_app::ModVersionStatus::Unknown,
                };
                row_override.newest_version = Some(latest.clone());
                &row_override
            }
            None => row_base,
        };
        let row_name = row.name.clone();
        let selected = self.selected_mod.as_deref();
        let mut visual = row_visual(selected, state, row);
        if self.selected_mods.len() > 1 && self.selected_mods.iter().any(|n| n == &row.name) {
            visual.selected = true;
        }
        // 右键落在多选集合内的行：显示批量操作菜单而不是单行操作。
        let batch_menu = row.kind.is_ordinary()
            && row.id >= 0
            && self.selected_mods.len() > 1
            && self.selected_mods.iter().any(|n| n == &row.name);
        let batch_ids = if batch_menu {
            self.selected_batch_mod_ids()
        } else {
            Vec::new()
        };
        // 单选与批量右键菜单共用同一份分组符列表（“移入分组”子菜单）。
        let mod_groups: Vec<(i64, String)> = if row.kind.is_ordinary() && row.id >= 0 {
            state
                .mods
                .iter()
                .filter(|m| m.kind.is_separator() && m.id >= 0)
                .map(|m| (m.id, separator_display_name(&m.name).to_owned()))
                .collect()
        } else {
            Vec::new()
        };
        let cols = fit_mod_cols(self.mod_cols, self.last_left_width);
        let view = cx.entity();
        let drop_target = self.drag_mod_hover == Some(view_ix);

        if row.kind.is_separator() {
            // 分组符 = 分组的“母级”：居中胶囊标题 + 两侧渐隐点阵装饰，展示名去掉存储用的
            // `_separator` 英文后缀并附带成员数量；平时中性样式，只有“选中模组 + 折叠 +
            // 折叠区内存在覆盖关系模组”时才整行/胶囊着色提示（展开后由内部模组行直接高亮）。
            let sep_vis = separator_visual(selected, state, item.row_idx, row.collapsed);
            let highlighted = sep_vis.relation != 0;
            let (rel_bg, rel_bar) = match sep_vis.relation {
                3 => (TERTIARY_BG(), TERTIARY_BAR()),
                2 => (ORANGE_BG(), ORANGE_BAR()),
                1 => (GREEN_BG(), GREEN_BAR()),
                _ => (SURFACE(), OUTLINE()),
            };
            let display_name = separator_display_name(&row.name);
            let child_count = separator_child_count(state, item.row_idx);
            let count_label = if child_count == 0 {
                tr("空组")
            } else {
                format!("{child_count} {}", tr_static("项"))
            };
            let band_bg = if highlighted { glass(rel_bg, 0x66) } else { glass(SURFACE(), 0x44) };
            let pill_bg = if highlighted { glass(rel_bg, 0xF2) } else { glass(PANEL(), 0xF5) };
            let pill_border = if highlighted {
                rgb(rel_bar)
            } else {
                glass(BORDER_SOFT(), 0xE6)
            };
            let name_color = if highlighted { rgb(rel_bar) } else { rgb(TEXT()) };
            let icon_color = if highlighted { rgb(rel_bar) } else { rgb(MUTED()) };
            let count_color = if highlighted { rgb(rel_bar) } else { rgb(MUTED()) };
            let count_bg = if highlighted { glass(PANEL(), 0xB8) } else { glass(SURFACE(), 0xD8) };
            let leader_ink = if highlighted { rel_bar } else { OUTLINE() };

            let id = row.id;
            let name = row.name.clone();
            let sep_collapsed = row.collapsed;
            let arrow = if row.collapsed { IconName::ChevronRight } else { IconName::ChevronDown };
            let sep_row = div()
                .id(row_id("mod-row", &row.name))
                .test_support()
                .role(Role::ListItem)
                .aria_label(format!("{}：{}", tr_static("分组"), display_name))
                .relative()
                .h(px(ROW_H))
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .bg(band_bg)
                .overflow_hidden()
                .hover(|s| s.opacity(0.94))
                .cursor_pointer()
                .child(Self::separator_leader(leader_ink, false))
                .child(
                    div()
                        .flex_shrink_0()
                        .h(px(26.))
                        .px(px(6.))
                        .rounded_full()
                        .bg(pill_bg)
                        .border_1()
                        .border_color(pill_border)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .id(row_id("sep-fold", &row.name))
                                .test_support()
                                .size(px(22.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(glass(PANE(), 0xA6)))
                                .cursor_pointer()
                                .child(
                                    Icon::new(arrow)
                                        .w(px(15.))
                                        .h(px(15.))
                                        .text_color(icon_color),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_separator(id, window, cx);
                                })),
                        )
                        .child(
                            div()
                                .max_w(px(180.))
                                .text_size(px(m3::TYPE_LABEL_L))
                                .font_semibold()
                                .line_height(px(18.))
                                .text_color(name_color)
                                .truncate()
                                .child(display_name.to_owned()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(count_bg)
                                .text_size(px(m3::TYPE_LABEL_S))
                                .font_medium()
                                .line_height(px(14.))
                                .text_color(count_color)
                                .child(count_label),
                        ),
                )
                .child(Self::separator_leader(leader_ink, true))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        this.begin_mod_drag(id, px_f32(ev.position.y), cx);
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_separator(id, window, cx);
                }))
                .context_menu(move |menu, _, _| {
                    let v1 = view.clone();
                    let v3 = view.clone();
                    let v_enable = view.clone();
                    let v_disable = view.clone();
                    let v_collapse = view.clone();
                    let v_expand = view.clone();
                    let rename_name = name.clone();
                    let collapsed_now = sep_collapsed;
                    menu.item(
                        PopupMenuItem::new(tr_static("全部启用")).on_click(move |_, window, cx| {
                            let v = v_enable.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(
                                    AppCommand::SetSeparatorModsEnabled { id, enabled: true },
                                    window,
                                    cx,
                                )
                            });
                        }),
                    )
                    .item(
                        PopupMenuItem::new(tr_static("全部关闭")).on_click(move |_, window, cx| {
                            let v = v_disable.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(
                                    AppCommand::SetSeparatorModsEnabled { id, enabled: false },
                                    window,
                                    cx,
                                )
                            });
                        }),
                    )
                    .item(
                        PopupMenuItem::new(tr_static("折叠分组"))
                            .disabled(collapsed_now)
                            .on_click(move |_, window, cx| {
                                let v = v_collapse.clone();
                                v.update(cx, |this, cx| {
                                    this.set_separator_collapsed(id, true, window, cx)
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr_static("展开分组"))
                            .disabled(!collapsed_now)
                            .on_click(move |_, window, cx| {
                                let v = v_expand.clone();
                                v.update(cx, |this, cx| {
                                    this.set_separator_collapsed(id, false, window, cx)
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr_static("重新命名")).on_click(move |_, window, cx| {
                            let v = v1.clone();
                            let n = rename_name.clone();
                            v.update(cx, |this, cx| {
                                this.open_rename_separator_dialog(id, &n, window, cx);
                            });
                        }),
                    )
                    .item(
                        PopupMenuItem::new(tr_static("移除分组")).on_click(move |_, window, cx| {
                            let v = v3.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(AppCommand::RemoveSeparator(id), window, cx)
                            });
                        }),
                    )
                });
            return Some(
                div()
                    .w_full()
                    .border_b_1()
                    .border_color(rgb(ROW_LINE()))
                    .when(drop_target, |d| d.border_t_2().border_color(rgb(ACCENT_COLOR())))
                    .child(sep_row)
                    .into_any_element(),
            );
        }

        if row.kind == ModKind::Overwrite {
            // Overwrite = 最底部的虚拟输出层（不是分组）：同样居中展示，但采用暖金/琥珀“熔金库”
            // 胶囊 + 金属光泽渐变 + 宝石徽章 + 两侧渐隐短横条，与冷色点阵分组符明确区分。
            let relation_color = if visual.selected {
                Some(SELECT_BAR())
            } else if visual.relation == 3 {
                Some(TERTIARY_BAR())
            } else if visual.relation & 2 != 0 {
                Some(ORANGE_BAR())
            } else if visual.relation & 1 != 0 {
                Some(GREEN_BAR())
            } else {
                None
            };
            let pill_border = relation_color
                .map(rgb)
                .unwrap_or_else(|| rgb(OVERWRITE_BORDER()));
            let title_color = rgb(OVERWRITE_DEEP());
            let create_mod_view = view.clone();
            let move_view = view.clone();
            let clean_view = view.clone();
            let explorer_view = view.clone();
            let overwrite_dir = self
                .state
                .as_ref()
                .map(|s| s.overwrite_dir.clone())
                .unwrap_or_default();
            let overwrite_dir_exists = overwrite_dir.is_dir();
            let capsule = div()
                .flex_shrink_0()
                .h(px(30.))
                .px(px(8.))
                .rounded_full()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(glass(OVERWRITE_SHINE(), 0xFF), 0.),
                    linear_color_stop(glass(OVERWRITE_MID(), 0xFF), 1.),
                ))
                .border_1()
                .border_color(pill_border)
                .shadow_sm()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(22.))
                        .rounded_full()
                        .bg(rgb(OVERWRITE_GLOW()))
                        .border_2()
                        .border_color(rgb(OVERWRITE_SHINE()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Gem)
                                .w(px(13.))
                                .h(px(13.))
                                .text_color(rgb(OVERWRITE_SHINE())),
                        ),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .font_semibold()
                        .line_height(px(18.))
                        .text_color(title_color)
                        .child("Overwrite"),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(glass(OVERWRITE_DEEP(), 0x1C))
                        .text_size(px(m3::TYPE_LABEL_S))
                        .font_medium()
                        .line_height(px(14.))
                        .text_color(title_color)
                        .child(tr_static("输出层")),
                );
            let overwrite_row = div()
                .id(row_id("mod-row", &row.name))
                .test_support()
                .role(Role::ListItem)
                .aria_label("Overwrite（输出层）")
                .relative()
                .h(px(ROW_H))
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .bg(glass(OVERWRITE_GLOW(), 0x16))
                .overflow_hidden()
                .cursor_pointer()
                .hover(|s| s.opacity(0.95))
                .active(|s| s.opacity(0.86))
                .child(Self::overwrite_wing(true))
                .child(capsule)
                .child(Self::overwrite_wing(false))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_mod("Overwrite", cx);
                }))
                .context_menu(move |menu, _, _| {
                    let v_create = create_mod_view.clone();
                    let v_move = move_view.clone();
                    let v_clean = clean_view.clone();
                    let v_explorer = explorer_view.clone();
                    menu
                        .item(
                            PopupMenuItem::new(tr_static("移动数据…")).on_click(move |_, window, cx| {
                                let v = v_move.clone();
                                v.update(cx, |this, cx| {
                                    this.dispatch(AppCommand::LoadOverwriteEntries, window, cx);
                                });
                            }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("创建模组…")).on_click(move |_, window, cx| {
                                let v = v_create.clone();
                                v.update(cx, |this, cx| this.open_new_mod_dialog(window, cx));
                            }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("清理数据…")).on_click(move |_, window, cx| {
                                let v = v_clean.clone();
                                v.update(cx, |this, cx| {
                                    this.open_confirm(PendingAction::CleanOverwrite, window, cx)
                                });
                            }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("来源文件"))
                                .disabled(!overwrite_dir_exists)
                                .on_click(move |_, window, cx| {
                                    let v = v_explorer.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::OpenExplorer(ExplorerTarget::Overwrite),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        )
                });
            return Some(
                div()
                    .w_full()
                    .border_b_1()
                    .border_color(rgb(ROW_LINE()))
                    .when(drop_target, |d| d.border_t_2().border_color(rgb(ACCENT_COLOR())))
                    .child(overwrite_row)
                    .into_any_element(),
            );
        }

        // 背景：选中 secondaryContainer > 冲突关系（成功/警告/第三色容器）> 默认白
        let bg = if visual.selected {
            glass(SELECT_BG(), 0xCC)
        } else if visual.relation == 3 {
            glass(TERTIARY_BG(), 0xD0)
        } else if visual.relation & 2 != 0 {
            glass(ORANGE_BG(), 0xD8)
        } else if visual.relation & 1 != 0 {
            glass(GREEN_BG(), 0xD0)
        } else {
            glass(PANEL(), 0x8C)
        };
        let relation_bar = if visual.selected {
            Some(SELECT_BAR())
        } else if visual.relation == 3 {
            Some(TERTIARY_BAR())
        } else if visual.relation & 2 != 0 {
            Some(ORANGE_BAR())
        } else if visual.relation & 1 != 0 {
            Some(GREEN_BAR())
        } else {
            None
        };
        let hover_bg = if visual.selected {
            glass(SELECT_BG(), 0xDC)
        } else if visual.relation == 3 {
            glass(TERTIARY_BG(), 0xE0)
        } else if visual.relation & 2 != 0 {
            glass(ORANGE_BG(), 0xE4)
        } else if visual.relation & 1 != 0 {
            glass(GREEN_BG(), 0xE0)
        } else {
            glass(HOVER(), 0xA8)
        };
        let press_bg = if visual.selected {
            glass(SELECT_BG(), 0xE8)
        } else if visual.relation != 0 {
            hover_bg
        } else {
            glass(SELECT_BG(), 0xA6)
        };
        let is_overwrite = row.kind == ModKind::Overwrite;
        let is_unmanaged = row.kind == ModKind::Unmanaged;
        let is_disabled = row.kind == ModKind::Disabled;
        let can_toggle = row.can_toggle();
        let id = row.id;
        let editable = row.kind.is_ordinary() && id >= 0;
        let editing_name = self
            .inline_edit
            .as_ref()
            .filter(|e| e.mod_id == id && e.field == InlineEditField::Name)
            .map(|e| e.input.clone());
        let editing_notes = self
            .inline_edit
            .as_ref()
            .filter(|e| e.mod_id == id && e.field == InlineEditField::Notes)
            .map(|e| e.input.clone());
        let editing_version = self
            .inline_edit
            .as_ref()
            .filter(|e| e.mod_id == id && e.field == InlineEditField::Version)
            .map(|e| e.input.clone());

        // 首列：启用圆点 / 非托管或 Overwrite 标识
        let first = if can_toggle {
            let active = row.active;
            div()
                .w(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id(row_id("mod-toggle", &row.name))
                        .test_support()
                        .role(Role::CheckBox)
                        .aria_label(if active { "已启用" } else { "已禁用" })
                        .size(px(20.))
                        .rounded_full()
                        .border_2()
                        .border_color(if active { rgb(ACCENT_COLOR()) } else { rgb(OUTLINE()) })
                        .bg(if active { rgb(ACCENT_COLOR()) } else { glass(PANEL(), 0x8C) })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(ACCENT_COLOR())))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.toggle_mod(id, window, cx);
                        }))
                        .child(if active {
                            Icon::new(IconName::Check)
                                .w(px(14.))
                                .h(px(14.))
                                .text_color(rgb(ON_PRIMARY()))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .into_any_element()
        } else {
            let (icon, color) = if is_overwrite {
                (IconName::FolderOpen, ACCENT_COLOR())
            } else {
                (IconName::Ban, MUTED())
            };
            div()
                .w(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).w(px(18.)).h(px(18.)).text_color(rgb(color)))
                .into_any_element()
        };

        // 名称列
        let name_color = if is_unmanaged {
            rgb(MUTED())
        } else if row.kind == ModKind::Disabled {
            rgb(OUTLINE())
        } else {
            rgb(TEXT())
        };
        let name_cell = if let Some(input) = editing_name {
            div()
                .id(row_id("mod-name-edit", &row.name))
                .w(px(cols[0]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .pr(px(6.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(
                    Input::new(&input)
                        .aria_label("模组名称")
                        .h(px(24.))
                        .w_full(),
                )
                .into_any_element()
        } else {
            let edit_id = id;
            let edit_name = row.name.clone();
            let mut cell = div()
                .id(row_id("mod-name", &row.name))
                .test_support()
                .w(px(cols[0]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(px(5.))
                .pr(px(6.))
                .child(
                    div()
                        .text_color(name_color)
                        .font_medium()
                        .when(row.kind == ModKind::Disabled, |d| d.opacity(0.72))
                        .truncate()
                        .child(row.name.clone()),
                )
                .when(is_unmanaged, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(glass(HOVER(), 0xB8))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("非托管")),
                    )
                })
                .when(is_overwrite, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(glass(CYAN_BG(), 0xCC))
                            .text_color(rgb(ON_TINT()))
                            .child(tr_static("输出层")),
                    )
                });
            if editable {
                cell = cell.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() == 2 {
                        cx.stop_propagation();
                        this.start_inline_edit(
                            edit_id,
                            &edit_name,
                            InlineEditField::Name,
                            edit_name.clone(),
                            window,
                            cx,
                        );
                    }
                }));
            }
            cell.into_any_element()
        };

        // 备注列（普通模组来自 meta.ini notes；分组符/Overwrite 等展示状态说明）
        let notes_text = row
            .notes
            .clone()
            .or_else(|| {
                if row.kind.is_ordinary() || row.detail.is_empty() {
                    None
                } else {
                    Some(tr(&row.detail))
                }
            })
            .unwrap_or_else(|| "—".to_owned());
        let notes_cell = if let Some(input) = editing_notes {
            div()
                .id(row_id("mod-notes-edit", &row.name))
                .w(px(cols[1]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .pr(px(8.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(Input::new(&input).aria_label("备注").h(px(24.)).w_full())
                .into_any_element()
        } else {
            let edit_id = id;
            let edit_name = row.name.clone();
            let current_notes = row.notes.clone().unwrap_or_default();
            let mut cell = div()
                .id(row_id("mod-notes", &row.name))
                .test_support()
                .aria_label(notes_text.clone())
                .w(px(cols[1]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .pr(px(8.))
                .text_size(px(m3::TYPE_LABEL_M))
                .text_color(rgb(MUTED()))
                .child(div().min_w_0().truncate().child(notes_text));
            if editable {
                cell = cell.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() == 2 {
                        cx.stop_propagation();
                        this.start_inline_edit(
                            edit_id,
                            &edit_name,
                            InlineEditField::Notes,
                            current_notes.clone(),
                            window,
                            cx,
                        );
                    }
                }));
            }
            cell.into_any_element()
        };

        // 版本列（来自 meta.ini version，并与 newestVersion 比较：落后警告色，已最新主题色）
        let version_text = row
            .version
            .clone()
            .unwrap_or_else(|| "—".to_owned());
        let has_version = row.version.is_some();
        let version_color = match row.version_status {
            mossc_app::ModVersionStatus::UpToDate => ACCENT_COLOR(),
            mossc_app::ModVersionStatus::Outdated => WARN(),
            mossc_app::ModVersionStatus::Unknown => MUTED(),
        };
        let version_aria = match (&row.version, &row.newest_version, row.version_status) {
            (Some(local), Some(latest), mossc_app::ModVersionStatus::Outdated) => {
                format!("{local} → {latest}")
            }
            _ => version_text.clone(),
        };
        let version_cell = if let Some(input) = editing_version {
            div()
                .id(row_id("mod-version-edit", &row.name))
                .w(px(cols[2]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .pr(px(6.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(Input::new(&input).aria_label("版本").h(px(24.)).w_full())
                .into_any_element()
        } else {
            let edit_id = id;
            let edit_name = row.name.clone();
            let current_version = row.version.clone().unwrap_or_default();
            let mut cell = div()
                .id(row_id("mod-version", &row.name))
                .test_support()
                .aria_label(version_aria)
                .w(px(cols[2]))
                .flex_shrink_0()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(px(5.))
                .pr(px(6.))
                .text_size(px(m3::TYPE_LABEL_M))
                .text_color(rgb(version_color))
                .when(has_version, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .size(px(5.))
                            .rounded_full()
                            .bg(rgb(version_color)),
                    )
                })
                .child(div().min_w_0().truncate().child(version_text));
            if editable {
                cell = cell.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() == 2 {
                        cx.stop_propagation();
                        this.start_inline_edit(
                            edit_id,
                            &edit_name,
                            InlineEditField::Version,
                            current_version.clone(),
                            window,
                            cx,
                        );
                    }
                }));
            }
            cell.into_any_element()
        };

        // 冲突列：仅选中时显示计数或短标签
        let conflict_cell = self.render_conflict_cell(visual, cols[3]);

        let priority = div()
            .w(px(44.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .items_center()
            .justify_end()
            .text_size(px(m3::TYPE_LABEL_M))
            .text_color(rgb(MUTED()))
            .child(if row.priority > 0 {
                row.priority.to_string()
            } else {
                "—".into()
            });

        let row_for_menu = row.clone();
        let menu_view = view.clone();
        let drag_view = view.clone();

        let mut row = div()
            .id(row_id("mod-row", &row.name))
            .test_support()
            .role(Role::ListItem)
            .relative()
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
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                let n = row_name.clone();
                let m = ev.modifiers();
                this.select_mod_with_modifiers(&n, m.control, m.shift, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    // 行内编辑输入框自行处理焦点与光标定位，不抢走鼠标事件。
                    if this.inline_edit.as_ref().is_some_and(|e| e.mod_id == id) {
                        return;
                    }
                    window.prevent_default();
                    let _ = &drag_view;
                    this.begin_mod_drag(id, px_f32(ev.position.y), cx);
                }),
            )
            .context_menu(move |menu, window, cx| {
                if batch_menu && batch_ids.len() > 1 {
                    let ids_enable = batch_ids.clone();
                    let ids_disable = batch_ids.clone();
                    let ids_check = batch_ids.clone();
                    let ids_remove = batch_ids.clone();
                    let ids_batch_meta = batch_ids.clone();
                    let v_enable = menu_view.clone();
                    let v_disable = menu_view.clone();
                    let v_check = menu_view.clone();
                    let v_remove_batch = menu_view.clone();
                    let v_batch_meta = menu_view.clone();
                    let mut m = menu.item(
                        PopupMenuItem::new(format!("已选 {} 个模组", batch_ids.len()))
                            .disabled(true),
                    );
                    m = m
                        .item(
                            PopupMenuItem::new(tr_static("批量启用所选"))
                                .on_click(move |_, window, cx| {
                                    let v = v_enable.clone();
                                    let ids = ids_enable.clone();
                                    v.update(cx, |this, cx| {
                                        this.toggle_mods_batch(ids, true, window, cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量停用所选"))
                                .on_click(move |_, window, cx| {
                                    let v = v_disable.clone();
                                    let ids = ids_disable.clone();
                                    v.update(cx, |this, cx| {
                                        this.toggle_mods_batch(ids, false, window, cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量编辑版本与备注…"))
                                .on_click(move |_, window, cx| {
                                    let v = v_batch_meta.clone();
                                    let ids = ids_batch_meta.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::LoadBatchMeta { ids },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量检查更新"))
                                .on_click(move |_, window, cx| {
                                    let v = v_check.clone();
                                    let ids = ids_check.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::CheckModsUpdates(ids),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(tr_static("批量移除所选"))
                                .on_click(move |_, window, cx| {
                                    let v = v_remove_batch.clone();
                                    let ids = ids_remove.clone();
                                    v.update(cx, |this, cx| {
                                        this.open_confirm(
                                            PendingAction::UninstallMods(ids),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .item(PopupMenuItem::separator());
                    m = append_move_to_group_submenu(
                        m,
                        window,
                        cx,
                        menu_view.clone(),
                        batch_ids.clone(),
                        &mod_groups,
                    );
                    return m;
                }
                let mut m = menu;
                let v_info = menu_view.clone();
                let v_rename = menu_view.clone();
                let v_reinstall = menu_view.clone();
                let v_backup = menu_view.clone();
                let v_remove = menu_view.clone();
                let v_nexus = menu_view.clone();
                let v_explorer = menu_view.clone();
                let v_check_update = menu_view.clone();
                let info_id = row_for_menu.id;
                let n = row_for_menu.name.clone();
                let can_uninstall = row_for_menu.can_uninstall();
                let dir_exists = row_for_menu.dir_exists;
                if !row_for_menu.kind.is_separator() {
                    m = m.item(
                        PopupMenuItem::new(tr_static("模组信息")).on_click(move |_, window, cx| {
                            let v = v_info.clone();
                            v.update(cx, |this, cx| {
                                this.dispatch(AppCommand::LoadModInfo(info_id), window, cx)
                            });
                        }),
                    );
                }
                match row_for_menu.kind {
                    ModKind::Overwrite => {
                        m = m.item(
                            PopupMenuItem::new(tr_static("清理数据…")).on_click(move |_, window, cx| {
                                let v = v_remove.clone();
                                v.update(cx, |this, cx| {
                                    this.open_confirm(PendingAction::CleanOverwrite, window, cx)
                                });
                            }),
                        );
                    }
                    ModKind::Unmanaged => {
                        m = m.item(PopupMenuItem::new(tr_static("非托管条目不可操作")).disabled(true));
                    }
                    _ => {
                        m = m
                            .item(
                                PopupMenuItem::new(tr_static("重新命名")).on_click(move |_, window, cx| {
                                    let v = v_rename.clone();
                                    let current = n.clone();
                                    v.update(cx, |this, cx| {
                                        this.open_rename_mod_dialog(info_id, &current, window, cx)
                                    });
                                }),
                            );
                        if row_for_menu.kind.is_ordinary() && row_for_menu.id >= 0 {
                            m = append_move_to_group_submenu(
                                m,
                                window,
                                cx,
                                menu_view.clone(),
                                vec![info_id],
                                &mod_groups,
                            );
                        }
                        m = m
                            .item(
                                PopupMenuItem::new(tr_static("重新安装")).on_click(move |_, window, cx| {
                                    let v = v_reinstall.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(AppCommand::ReinstallMod(info_id), window, cx)
                                    });
                                }),
                            )
                            .item(
                                PopupMenuItem::new(tr_static("检查更新"))
                                    .disabled(!dir_exists)
                                    .on_click(move |_, window, cx| {
                                        let v = v_check_update.clone();
                                        v.update(cx, |this, cx| {
                                            this.dispatch(
                                                AppCommand::CheckModUpdates(info_id),
                                                window,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(tr_static("创建备份")).on_click(move |_, window, cx| {
                                    let v = v_backup.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(AppCommand::BackupMod(info_id), window, cx)
                                    });
                                }),
                            )
                            .item(
                                PopupMenuItem::new(tr_static("移除模组"))
                                    .disabled(!can_uninstall)
                                    .on_click(move |_, window, cx| {
                                        let v = v_remove.clone();
                                        v.update(cx, |this, cx| {
                                            this.open_confirm(
                                                PendingAction::UninstallMod(info_id),
                                                window,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(tr_static("访问网页")).on_click(move |_, window, cx| {
                                    let v = v_nexus.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::OpenModNexusPage(info_id),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                            )
                            .item(
                                PopupMenuItem::new(tr_static("来源文件"))
                                    .disabled(!dir_exists)
                                    .on_click(move |_, window, cx| {
                                        let v = v_explorer.clone();
                                        v.update(cx, |this, cx| {
                                            this.dispatch(
                                                AppCommand::OpenExplorer(ExplorerTarget::Mod(info_id)),
                                                window,
                                                cx,
                                            )
                                        });
                                    }),
                            );
                        }
                }
                m
            });

        if is_disabled {
            row = row.opacity(0.82);
        }
        if let Some(color) = relation_bar {
            row = row.child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(px(4.))
                    .rounded_r(px(4.))
                    .bg(rgb(color)),
            );
        }
        Some(
            row.child(first)
                .child(name_cell)
                .child(notes_cell)
                .child(version_cell)
                .child(conflict_cell)
                .child(priority)
                .into_any_element(),
        )
    }

    pub(crate) fn render_conflict_cell(&self, visual: RowVisual, width: f32) -> AnyElement {
        if self.selected_mod.is_none() {
            return div()
                .w(px(width))
                .flex_shrink_0()
                .text_size(px(m3::TYPE_LABEL_M))
                .text_color(rgb(OUTLINE()))
                .child("—")
                .into_any_element();
        }
        if visual.selected {
            if visual.wins + visual.loses == 0 {
                return div()
                    .w(px(width))
                    .flex_shrink_0()
                    .text_size(px(m3::TYPE_LABEL_M))
                    .text_color(rgb(OUTLINE()))
                    .child("—")
                    .into_any_element();
            }
            return div()
                .w(px(width))
                .flex_shrink_0()
                .flex()
                .gap(px(4.))
                .text_size(px(m3::TYPE_LABEL_M))
                .child(
                    div()
                        .text_color(rgb(GREEN_BAR()))
                        .font_medium()
                        .child(format!("↑{}", visual.wins)),
                )
                .child(
                    div()
                        .text_color(rgb(ORANGE_BAR()))
                        .font_medium()
                        .child(format!("↓{}", visual.loses)),
                )
                .into_any_element();
        }
        let (label, color) = match visual.relation {
            1 => (tr_static("被覆盖"), rgb(GREEN_BAR())),
            2 => (tr_static("覆盖"), rgb(ORANGE_BAR())),
            3 => (tr_static("互有覆盖"), rgb(TERTIARY_BAR())),
            _ => ("—", rgb(OUTLINE())),
        };
        div()
            .w(px(width))
            .flex_shrink_0()
            .text_size(px(m3::TYPE_LABEL_S))
            .font_medium()
            .text_color(color)
            .child(label)
            .into_any_element()
    }
}

/// 在右键菜单末尾追加“移入分组”子菜单（单选与批量菜单共用）。
/// 子菜单内按顺序列出全部普通分组符分组，点击后将 `ids` 对应的模组移入该分组。
fn append_move_to_group_submenu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    view: Entity<MosscWindow>,
    ids: Vec<i64>,
    groups: &[(i64, String)],
) -> PopupMenu {
    if groups.is_empty() {
        return menu.item(
            PopupMenuItem::new(tr_static("移入分组（暂无分组）")).disabled(true),
        );
    }
    let groups = groups.to_vec();
    menu.submenu(tr_static("移入分组"), window, cx, move |sub, _w, _cx| {
        let mut sub = sub;
        for (sep_id, sep_name) in groups.clone() {
            let v = view.clone();
            let ids = ids.clone();
            sub = sub.item(PopupMenuItem::new(sep_name).on_click(move |_, window, cx| {
                let v = v.clone();
                let ids = ids.clone();
                v.update(cx, |this, cx| {
                    this.dispatch(
                        AppCommand::MoveModsToGroup {
                            ids,
                            separator_id: sep_id,
                        },
                        window,
                        cx,
                    );
                });
            }));
        }
        sub
    })
}
