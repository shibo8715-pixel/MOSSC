//! 自绘滚动条：模组/插件列表滚动条与右侧辅助滚动条共用自动隐藏、悬停滑出、主题色滑块与拖动逻辑。

use super::*;

impl MosscWindow {
    // ───────────────────────── 自绘滚动条 ─────────────────────────

    pub(crate) fn render_scrollbar(&self, is_mods: bool, cx: &mut Context<Self>) -> AnyElement {
        let (handle, track_top, marker_rows, selected_ix, related): (
            &VirtualListScrollHandle,
            f32,
            usize,
            Option<usize>,
            Vec<(usize, u32)>,
        ) = if is_mods {
            let len = self.mod_view.len();
            let sel = self.selected_mod.as_ref().and_then(|name| {
                self.mod_view.iter().position(|v| {
                    self.state
                        .as_ref()
                        .and_then(|s| s.mods.get(v.row_idx))
                        .is_some_and(|m| m.name.eq_ignore_ascii_case(name))
                })
            });
            let mut rel = Vec::new();
            if let (Some(sel_name), Some(state)) = (self.selected_mod.as_ref(), self.state.as_ref()) {
                for (vi, item) in self.mod_view.iter().enumerate() {
                    let Some(row) = state.mods.get(item.row_idx) else { continue };
                    if row.name.eq_ignore_ascii_case(sel_name) {
                        continue;
                    }
                    let r = state.conflict_relation(sel_name, &row.name);
                    if r & 2 != 0 {
                        rel.push((vi, ORANGE_BAR()));
                    } else if r & 1 != 0 {
                        rel.push((vi, GREEN_BAR()));
                    }
                }
            }
            (&self.mod_scroll, MOD_TRACK_TOP, len, sel, rel)
        } else {
            let len = self.plugin_view.len();
            let sel = self.selected_plugin.as_ref().and_then(|name| {
                self.plugin_view.iter().position(|&pi| {
                    self.state
                        .as_ref()
                        .and_then(|s| s.plugins.get(pi))
                        .is_some_and(|p| p.name == *name)
                })
            });
            let mut rel = Vec::new();
            if let (Some(src), Some(state)) = (self.selected_mod.as_ref(), self.state.as_ref()) {
                for (vi, &pi) in self.plugin_view.iter().enumerate() {
                    if let Some(p) = state.plugins.get(pi) {
                        if p.source_mod
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(src))
                        {
                            rel.push((vi, CYAN_BAR()));
                        }
                    }
                }
            }
            (&self.plugin_scroll, PLUGIN_TRACK_TOP, len, sel, rel)
        };

        let track_h = (self.last_window_height - STATUS_H - FOOTER_H - MAIN_PAD_BOTTOM - track_top).max(0.);
        let content = px_f32(handle.base_handle().content_size().height);
        let viewport = px_f32(handle.bounds().size.height);
        let offset_y = px_f32(handle.offset().y);
        let (thumb_top, thumb_h) = scrollbar_thumb(track_h, content, viewport, offset_y);

        let track_id = if is_mods { "mods-scroll-track" } else { "plugins-scroll-track" };
        let thumb_id = if is_mods { "mods-scroll-thumb" } else { "plugins-scroll-thumb" };
        // 自动隐藏 + 动效：平时完全收拢（宽度 0、透明）；鼠标移到右缘热区或拖动时，
        // 以 ease-out 动画从右侧滑出展开；移开后反向收拢回右侧边缘。
        let expanded = self.scrollbar_expanded(is_mods);
        let anim = self.scrollbar_anim_state(is_mods);
        let initial_collapsed = anim.seq == 0 && !expanded;

        // 固定展开尺寸的可视层（宽 14），由外层裁剪容器动画控制露出宽度与透明度。
        let mut visual = div()
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .w(px(14.))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .rounded_full()
                    .bg(glass(BORDER_SOFT(), 0x78)),
            )
            .child(
                div()
                    .id(thumb_id)
                    .test_support()
                    .absolute()
                    .left(px(2.))
                    .top(px(thumb_top))
                    .w(px(10.))
                    .h(px(thumb_h.max(24.)))
                    .rounded_full()
                    .bg(rgb(ACCENT_COLOR()))
                    .hover(|s| s.bg(rgb(ACCENT_HOVER())))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            let y = px_f32(ev.position.y);
                            if is_mods {
                                this.begin_mod_scrollbar_drag(y, cx);
                            } else {
                                this.begin_plugin_scrollbar_drag(y, cx);
                            }
                        }),
                    ),
            );

        // 冲突关系/来源模组标记（细线，随可视层一起滑出/收拢）
        for (ix, color) in related.into_iter().take(80) {
            let y = marker_pos(track_h, ix, marker_rows);
            let entity = cx.entity();
            visual = visual.child(
                div()
                    .id(ElementId::Name(format!("{track_id}-rel-{ix}").into()))
                    .test_support()
                    .absolute()
                    .left(px(0.))
                    .top(px(y))
                    .w(px(14.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        let v = entity.clone();
                        v.update(cx, |this, cx| {
                            if is_mods {
                                this.mod_scroll.scroll_to_item(ix, ScrollStrategy::Center);
                            } else {
                                this.plugin_scroll.scroll_to_item(ix, ScrollStrategy::Center);
                            }
                            cx.notify();
                        });
                    }),
            );
        }
        // 选中标记（始终最上层）
        if let Some(ix) = selected_ix {
            let y = marker_pos(track_h, ix, marker_rows);
            visual = visual.child(
                div()
                    .id(ElementId::Name(format!("{track_id}-selected").into()))
                    .test_support()
                    .absolute()
                    .left(px(1.))
                    .top(px(y))
                    .w(px(12.))
                    .h(px(5.))
                    .rounded_full()
                    .bg(rgb(SELECT_BAR()))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_mods {
                            this.mod_scroll.scroll_to_item(ix, ScrollStrategy::Center);
                        } else {
                            this.plugin_scroll.scroll_to_item(ix, ScrollStrategy::Center);
                        }
                        cx.notify();
                    })),
            );
        }

        let clip = div()
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .overflow_hidden()
            .child(visual);
        let visual_clip: AnyElement = if initial_collapsed {
            clip.w(px(0.)).opacity(0.).into_any_element()
        } else {
            let anim_id = ElementId::Name(format!("{track_id}-anim-{}-{}", u8::from(expanded), anim.seq).into());
            let animation = motion(m3::DUR_SCROLLBAR);
            let expanding = expanded;
            clip.with_animation(anim_id, animation, move |el, delta| {
                let t = if expanding { delta } else { 1.0 - delta }.clamp(0.0, 1.0);
                el.w(px(14.0 * t)).opacity(t)
            })
            .into_any_element()
        };

        // 固定 16px 透明热区贴在列表右缘，向里滑出的可视层从右边缘展开/收拢。
        div()
            .id(track_id)
            .test_support()
            .absolute()
            .right(px(2.))
            .top(px(0.))
            .bottom(px(0.))
            .w(px(16.))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_scrollbar_hover(is_mods, *hovered, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    let y = px_f32(ev.position.y);
                    if is_mods {
                        this.begin_mod_scrollbar_drag(y, cx);
                    } else {
                        this.begin_plugin_scrollbar_drag(y, cx);
                    }
                }),
            )
            .child(visual_clip)
            .into_any_element()
    }

    /// 右侧“封装包 / 数据”区域的侧边滚动条：与模组/插件列表共用同一套自动隐藏、
    /// 悬停滑出、主题色滑块和拖动逻辑。
    pub(crate) fn render_aux_scrollbar(
        &self,
        which: AuxScroll,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (handle, track_id, thumb_id) = match which {
            AuxScroll::Packages => (
                &self.packages_scroll,
                "packages-scroll-track",
                "packages-scroll-thumb",
            ),
            AuxScroll::Data => (
                &self.data_scroll,
                "data-scroll-track",
                "data-scroll-thumb",
            ),
        };
        let track_h = px_f32(handle.bounds().size.height);
        let content = px_f32(handle.content_size().height);
        let viewport = px_f32(handle.bounds().size.height);
        let offset_y = px_f32(handle.offset().y);
        let (thumb_top, thumb_h) = scrollbar_thumb(track_h, content, viewport, offset_y);

        let expanded = self.aux_scrollbar_expanded(which);
        let anim = self.aux_scrollbar_anim_state(which);
        let initial_collapsed = anim.seq == 0 && !expanded;

        let visual = div()
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .w(px(14.))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .rounded_full()
                    .bg(glass(BORDER_SOFT(), 0x78)),
            )
            .child(
                div()
                    .id(thumb_id)
                    .test_support()
                    .absolute()
                    .left(px(2.))
                    .top(px(thumb_top))
                    .w(px(10.))
                    .h(px(thumb_h.max(24.)))
                    .rounded_full()
                    .bg(rgb(ACCENT_COLOR()))
                    .hover(|s| s.bg(rgb(ACCENT_HOVER())))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.begin_aux_scrollbar_drag(which, px_f32(ev.position.y), cx);
                        }),
                    ),
            );

        let clip = div()
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .bottom(px(0.))
            .overflow_hidden()
            .child(visual);
        let visual_clip: AnyElement = if initial_collapsed {
            clip.w(px(0.)).opacity(0.).into_any_element()
        } else {
            let anim_id =
                ElementId::Name(format!("{track_id}-anim-{}-{}", u8::from(expanded), anim.seq).into());
            let animation = motion(m3::DUR_SCROLLBAR);
            let expanding = expanded;
            clip.with_animation(anim_id, animation, move |el, delta| {
                let t = if expanding { delta } else { 1.0 - delta }.clamp(0.0, 1.0);
                el.w(px(14.0 * t)).opacity(t)
            })
            .into_any_element()
        };

        div()
            .id(track_id)
            .test_support()
            .absolute()
            .right(px(2.))
            .top(px(0.))
            .bottom(px(0.))
            .w(px(16.))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_aux_scrollbar_hover(which, *hovered, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    this.begin_aux_scrollbar_drag(which, px_f32(ev.position.y), cx);
                }),
            )
            .child(visual_clip)
            .into_any_element()
    }
}
