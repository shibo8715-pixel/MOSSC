//! 鼠标交互：分栏/列宽拖拽、模组/插件拖放排序、滚动条拖动、下拉开关与滚动定位。

use super::*;

impl MosscWindow {
    pub(super) fn mod_drop_view_index(&self, y: f32) -> Option<usize> {
        if self.mod_view.is_empty() {
            return None;
        }
        let bottom = self.last_window_height() - STATUS_H - FOOTER_H - MAIN_PAD_BOTTOM;
        if y < MOD_TRACK_TOP || y > bottom {
            return None;
        }
        let offset = -self.mod_scroll_offset_y();
        let rel = y - MOD_TRACK_TOP + offset;
        let idx = (rel / ROW_H).floor() as isize;
        if idx < 0 {
            None
        } else {
            Some((idx as usize).min(self.mod_view.len() - 1))
        }
    }

    pub(super) fn plugin_drop_view_index(&self, y: f32) -> Option<usize> {
        if self.plugin_view.is_empty() {
            return None;
        }
        let bottom = self.last_window_height() - STATUS_H - FOOTER_H - MAIN_PAD_BOTTOM;
        if y < PLUGIN_TRACK_TOP || y > bottom {
            return None;
        }
        let offset = -self.plugin_scroll_offset_y();
        let rel = y - PLUGIN_TRACK_TOP + offset;
        let idx = (rel / ROW_H).floor() as isize;
        if idx < 0 {
            None
        } else {
            Some((idx as usize).min(self.plugin_view.len() - 1))
        }
    }

    pub(super) fn last_window_height(&self) -> f32 {
        self.last_window_height.max(1.)
    }

    pub(crate) fn begin_split_drag(&mut self, cx: &mut Context<Self>) {
        self.drag = Some(DragKind::Split);
        self.open_dropdown = None;
        cx.notify();
    }

    pub(crate) fn begin_col_drag(
        &mut self,
        plugin: bool,
        idx: usize,
        x: f32,
        cx: &mut Context<Self>,
    ) {
        // 先把列宽归一化为当前面板实际显示宽度，拖拽期间其它列固定、边界严格跟随指针。
        let start_cols = if plugin {
            let cols = fit_plugin_cols(self.plugin_cols, self.last_right_width);
            self.plugin_cols = cols;
            cols
        } else {
            let cols = fit_mod_cols(self.mod_cols, self.last_left_width);
            self.mod_cols = cols;
            cols
        };
        self.drag = Some(DragKind::Col { plugin, idx, start_x: x, start_cols });
        cx.notify();
    }

    pub(crate) fn begin_mod_drag(&mut self, from_id: i64, y: f32, cx: &mut Context<Self>) {
        if self.mod_filter.trim().is_empty() {
            self.drag = Some(DragKind::Mod { from_id, start_y: y, active: false });
            self.drag_mod_hover = None;
        } else {
            self.status_text = "搜索筛选时已禁用拖拽排序（可继续点击选择）".into();
            self.status_is_error = false;
        }
        cx.notify();
    }

    pub(crate) fn begin_plugin_drag(&mut self, from_name: &str, y: f32, cx: &mut Context<Self>) {
        if self.plugin_filter.trim().is_empty() && self.plugin_group == PluginGroup::All {
            self.drag = Some(DragKind::Plugin {
                from_name: from_name.to_owned(),
                start_y: y,
                active: false,
            });
            self.drag_plugin_hover = None;
        } else {
            self.status_text = "搜索或分组筛选时已禁用拖拽排序（可继续点击选择）".into();
            self.status_is_error = false;
        }
        cx.notify();
    }

    pub(crate) fn on_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 行内编辑期间点击编辑框之外任意位置：立即提交并关闭编辑（不依赖输入框自身失焦）。
        // 编辑框容器已在 Left/Right 鼠标按下时阻止冒泡，因此这里只会收到外部点击。
        if matches!(ev.button, MouseButton::Left | MouseButton::Right) {
            if let Some(input) = self.inline_edit.as_ref().map(|e| e.input.clone()) {
                self.commit_inline_edit(input, window, cx);
            }
        }
        self.window_drag_armed = false;
        // 自绘标题栏区域由 TitleBar 自身处理拖动；其余任意空白处按下左键后，
        // 只要没有被子控件（按钮/输入框/行拖拽等）消费默认行为，就允许拖动窗口。
        if ev.button != MouseButton::Left
            || px_f32(ev.position.y) <= TOP_H
            || window.default_prevented()
        {
            return;
        }
        // 点击模组/插件列表之外的地方时自然取消批量多选（不再需要单独的“取消多选”菜单项）。
        if !self.selected_mods.is_empty() || !self.selected_plugins.is_empty() {
            self.selected_mods.clear();
            self.selected_plugins.clear();
            cx.notify();
        }
        self.window_drag_armed = true;
        let _ = window;
    }

    pub(crate) fn on_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.window_drag_armed {
            if ev.pressed_button == Some(MouseButton::Left) {
                self.window_drag_armed = false;
                window.start_window_move();
                cx.stop_propagation();
                return;
            }
            if ev.pressed_button.is_none() {
                self.window_drag_armed = false;
            }
        }
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let x = px_f32(ev.position.x);
        let y = px_f32(ev.position.y);
        let w = self.last_window_width.max(1.);
        match drag {
            DragKind::Split => {
                // 侧边栏与左右外边距不计入可拖动工作区宽度。
                let sidebar_w = sidebar_width(w);
                let outer_x = main_outer_x(w);
                let usable = (w - sidebar_w - outer_x * 2.0 - 12.0).max(1.0);
                let desired = (x - sidebar_w - outer_x - 6.0).max(0.0);
                self.left_ratio = clamp_left_ratio(usable, desired);
                cx.notify();
            }
            DragKind::Col { plugin, idx, start_x, start_cols } => {
                let delta = x - start_x;
                if plugin {
                    self.plugin_cols = resize_plugin_cols(start_cols, idx, delta);
                } else {
                    self.mod_cols = resize_mod_cols(start_cols, idx, delta);
                }
                cx.notify();
            }
            DragKind::Mod { from_id, start_y, active } => {
                let active_now = active || (y - start_y).abs() > 6.;
                self.drag_mod_hover = if active_now { self.mod_drop_view_index(y) } else { None };
                self.drag = Some(DragKind::Mod { from_id, start_y, active: active_now });
                if active_now {
                    cx.notify();
                }
            }
            DragKind::Plugin { from_name, start_y, active } => {
                let active_now = active || (y - start_y).abs() > 6.;
                self.drag_plugin_hover =
                    if active_now { self.plugin_drop_view_index(y) } else { None };
                self.drag = Some(DragKind::Plugin { from_name, start_y, active: active_now });
                if active_now {
                    cx.notify();
                }
            }
            DragKind::ModScrollbar => {
                self.scroll_mods_to_y(y);
                cx.notify();
            }
            DragKind::PluginScrollbar => {
                self.scroll_plugins_to_y(y);
                cx.notify();
            }
            DragKind::PackagesScrollbar => {
                self.scroll_packages_to_y(y);
                cx.notify();
            }
            DragKind::DataScrollbar => {
                self.scroll_data_to_y(y);
                cx.notify();
            }
        }
        let _ = window;
    }

    pub(crate) fn on_mouse_up(
        &mut self,
        ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.window_drag_armed = false;
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.sync_scrollbar_anim();
        self.sync_aux_scrollbar_anim();
        let y = px_f32(ev.position.y);
        match drag {
            DragKind::Split
            | DragKind::Col { .. }
            | DragKind::ModScrollbar
            | DragKind::PluginScrollbar
            | DragKind::PackagesScrollbar
            | DragKind::DataScrollbar => {
                cx.notify();
            }
            DragKind::Mod { from_id, start_y, active } => {
                let hover = self.drag_mod_hover.take();
                if active && (y - start_y).abs() > 6. {
                    if let Some(view_ix) = hover {
                        let decision: Option<Result<AppCommand, &'static str>> = self
                            .state
                            .as_ref()
                            .and_then(|state| {
                                let view_item = self.mod_view.get(view_ix)?;
                                let target = state.mods.get(view_item.row_idx)?;
                                let from_row = state.mods.iter().find(|m| m.id == from_id)?;
                                let from_is_separator = from_row.kind.is_separator();
                                if !from_row.kind.is_ordinary() && !from_is_separator {
                                    return None;
                                }
                                if target.kind == ModKind::Unmanaged {
                                    return Some(Err("目标是非托管条目，已取消移动"));
                                }
                                if target.kind == ModKind::Overwrite {
                                    if !from_is_separator {
                                        return Some(Err("目标不是可排序的普通模组，已取消移动"));
                                    }
                                    // 拖到 Overwrite：排到列表最后（Overwrite 之前）。
                                    let last_id = state
                                        .mods
                                        .iter()
                                        .filter(|m| m.id >= 0)
                                        .map(|m| m.id)
                                        .max()?;
                                    if last_id == from_id {
                                        return None;
                                    }
                                    return Some(Ok(AppCommand::MoveMod {
                                        from: from_id,
                                        to: last_id,
                                    }));
                                }
                                if target.id == from_id {
                                    return None;
                                }
                                if from_is_separator {
                                    // 展开分组符 = 单行移动；折叠分组符 = 整组移动（服务层按折叠态区分）。
                                    return Some(Ok(AppCommand::MoveMod {
                                        from: from_id,
                                        to: target.id,
                                    }));
                                }
                                let batch_mode = self.selected_mods.len() > 1
                                    && self.selected_mods.iter().any(|n| n == &from_row.name);
                                if target.kind.is_separator() {
                                    // 拖到分组符上：按“移入分组”处理（单选拖拽同样适用）。
                                    let ids = if batch_mode {
                                        let ids = self.selected_batch_mod_ids();
                                        if ids.len() <= 1 {
                                            vec![from_id]
                                        } else {
                                            ids
                                        }
                                    } else {
                                        vec![from_id]
                                    };
                                    return Some(Ok(AppCommand::MoveModsToGroup {
                                        ids,
                                        separator_id: target.id,
                                    }));
                                }
                                if target.kind.is_ordinary() {
                                    if batch_mode {
                                        let ids = self.selected_batch_mod_ids();
                                        if ids.len() > 1 {
                                            if ids.contains(&target.id) {
                                                return Some(Err("目标行已在所选模组中，未移动"));
                                            }
                                            return Some(Ok(AppCommand::MoveMods {
                                                ids,
                                                to: target.id,
                                            }));
                                        }
                                    }
                                    return Some(Ok(AppCommand::MoveMod {
                                        from: from_id,
                                        to: target.id,
                                    }));
                                }
                                None
                            });
                        match decision {
                            Some(Ok(cmd)) => {
                                self.dispatch(cmd, window, cx);
                            }
                            Some(Err(msg)) => {
                                self.status_text = msg.to_owned();
                                self.status_is_error = false;
                            }
                            None => {}
                        }
                    }
                }
                cx.notify();
            }
            DragKind::Plugin { from_name, start_y, active } => {
                let hover = self.drag_plugin_hover.take();
                if active && (y - start_y).abs() > 6. {
                    if let Some(view_ix) = hover {
                        // 先在不可变借用内收集目标信息，再派发命令（避免借用冲突）。
                        let decision: Option<Result<AppCommand, &'static str>> =
                            self.state.as_ref().and_then(|state| {
                                let &to_idx = self.plugin_view.get(view_ix)?;
                                let target = state.plugins.get(to_idx)?;
                                let from_row = state
                                    .plugins
                                    .iter()
                                    .find(|p| p.name == from_name)?;
                                if from_row.forced
                                    || from_row.missing
                                    || target.forced
                                    || target.missing
                                {
                                    return Some(Err("强制插件或缺失插件不参与拖拽排序"));
                                }
                                let batch_mode = self.selected_plugins.len() > 1
                                    && self
                                        .selected_plugins
                                        .iter()
                                        .any(|n| n.eq_ignore_ascii_case(&from_name));
                                if batch_mode {
                                    let names = self.selected_batch_plugin_names();
                                    if names.len() > 1 {
                                        if names.iter().any(|n| {
                                            n.eq_ignore_ascii_case(&target.name)
                                        }) {
                                            return Some(Err("目标行已在所选插件中，未移动"));
                                        }
                                        return Some(Ok(AppCommand::MovePlugins {
                                            names,
                                            to: to_idx,
                                        }));
                                    }
                                }
                                let from_idx = state
                                    .plugins
                                    .iter()
                                    .position(|p| p.name == from_name)?;
                                if from_idx != to_idx {
                                    Some(Ok(AppCommand::MovePlugin {
                                        from: from_idx,
                                        to: to_idx,
                                    }))
                                } else {
                                    None
                                }
                            });
                        match decision {
                            Some(Ok(cmd)) => {
                                self.dispatch(cmd, window, cx);
                            }
                            Some(Err(msg)) => {
                                self.status_text = msg.to_owned();
                                self.status_is_error = false;
                            }
                            None => {}
                        }
                    }
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn begin_mod_scrollbar_drag(&mut self, y: f32, cx: &mut Context<Self>) {
        self.drag = Some(DragKind::ModScrollbar);
        self.sync_scrollbar_anim();
        self.scroll_mods_to_y(y);
        cx.notify();
    }

    pub(crate) fn begin_plugin_scrollbar_drag(&mut self, y: f32, cx: &mut Context<Self>) {
        self.drag = Some(DragKind::PluginScrollbar);
        self.sync_scrollbar_anim();
        self.scroll_plugins_to_y(y);
        cx.notify();
    }

    pub(crate) fn begin_aux_scrollbar_drag(
        &mut self,
        which: AuxScroll,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.drag = Some(match which {
            AuxScroll::Packages => DragKind::PackagesScrollbar,
            AuxScroll::Data => DragKind::DataScrollbar,
        });
        self.sync_aux_scrollbar_anim();
        match which {
            AuxScroll::Packages => self.scroll_packages_to_y(y),
            AuxScroll::Data => self.scroll_data_to_y(y),
        }
        cx.notify();
    }

    pub(super) fn scroll_packages_to_y(&mut self, y: f32) {
        let b = self.packages_scroll.bounds();
        scroll_handle_to_y(
            &self.packages_scroll,
            px_f32(b.top()),
            px_f32(b.size.height),
            y,
        );
    }

    pub(super) fn scroll_data_to_y(&mut self, y: f32) {
        let b = self.data_scroll.bounds();
        scroll_handle_to_y(&self.data_scroll, px_f32(b.top()), px_f32(b.size.height), y);
    }

    pub(super) fn scroll_mods_to_y(&mut self, y: f32) {
        let track_top = MOD_TRACK_TOP;
        let track_h = (self.last_window_height() - STATUS_H - FOOTER_H - MAIN_PAD_BOTTOM - track_top).max(1.);
        scroll_track_to_y(&self.mod_scroll, track_top, track_h, y);
    }

    pub(super) fn scroll_plugins_to_y(&mut self, y: f32) {
        let track_top = PLUGIN_TRACK_TOP;
        let track_h = (self.last_window_height() - STATUS_H - FOOTER_H - MAIN_PAD_BOTTOM - track_top).max(1.);
        scroll_track_to_y(&self.plugin_scroll, track_top, track_h, y);
    }

    pub(crate) fn open_warnings(&mut self, cx: &mut Context<Self>) {
        self.open_dropdown = if self.open_dropdown == Some(DropdownKind::Warnings) {
            None
        } else {
            Some(DropdownKind::Warnings)
        };
        cx.notify();
    }

    pub(crate) fn close_dropdown(&mut self, cx: &mut Context<Self>) {
        self.open_dropdown = None;
        cx.notify();
    }
}

    pub(super) fn scroll_handle_to_y(handle: &ScrollHandle, track_top: f32, track_h: f32, y: f32) {
        let content = px_f32(handle.content_size().height);
        let viewport = px_f32(handle.bounds().size.height);
        if content <= viewport || viewport <= 0. || track_h <= 0. {
            return;
        }
        let frac = ((y - track_top) / track_h).clamp(0., 1.);
        let max_scroll = content - viewport;
        handle.set_offset(point(px(0.), px(-frac * max_scroll)));
    }

    pub(super) fn scroll_track_to_y(handle: &VirtualListScrollHandle, track_top: f32, track_h: f32, y: f32) {
        let content = px_f32(handle.base_handle().content_size().height);
        let viewport = px_f32(handle.bounds().size.height);
        if content <= viewport || viewport <= 0. {
            return;
        }
        let frac = ((y - track_top) / track_h).clamp(0., 1.);
        let max_scroll = content - viewport;
        handle.set_offset(point(px(0.), px(-frac * max_scroll)));
}
