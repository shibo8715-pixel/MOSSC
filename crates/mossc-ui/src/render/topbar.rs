//! 顶栏：品牌标题、居中底层配置胶囊（设置/主题/语言/N网）与阶段状态；
//! 右上角窗口按钮由 GPUI Kit `TitleBar` 原生绘制（外观正常、系统命中可点）。

use super::*;

impl MosscWindow {
    /// 顶部应用栏：自绘透明标题栏（TitleBar 负责拖拽）+ 左侧菜单、
/// 居中底层配置胶囊（设置/主题/语言/N网）、右侧阶段与醒目的最小化/最大化/关闭按钮。
    pub(crate) fn render_topbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        // 顶栏左侧实例显示框：优先取实例管理器里的当前实例名，否则回退到状态里的实例目录名。
        let instance_name = self
            .instance_manager
            .as_ref()
            .and_then(|mgr| {
                mgr.instances
                    .iter()
                    .find(|i| i.is_current || i.ini_path.eq_ignore_ascii_case(&mgr.current_ini))
                    .map(|i| i.name.clone())
            })
            .or_else(|| {
                state
                    .instance_path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| tr_static("当前实例").to_owned());
        let instance_dropdown_open = matches!(self.open_dropdown, Some(DropdownKind::Instance));
        let profile_dropdown_open = matches!(self.open_dropdown, Some(DropdownKind::Profile));
        let profile_name = state.profile_name.clone();
        let capsule_divider = || {
            div()
                .w(px(1.))
                .h(px(18.))
                .mx(px(3.))
                .rounded_full()
                .flex_shrink_0()
                .bg(glass(BORDER_SOFT(), 0xCC))
        };
        let capsule = div()
            .id("topbar-config-capsule")
            .test_support()
            // 位于 TitleBar 的拖拽命中区内：必须显式挡住窗口拖拽命中测试，
            // 否则 Windows 会把胶囊区域当成 HTCAPTION，吞掉按钮的左键点击。
            .occlude()
            .h(px(42.))
            .px(px(5.))
            .rounded(px(m3::SHAPE_FULL))
            .bg(glass(PANEL(), 0xDC))
            .border_1()
            .border_color(glass_line(0xCC))
            .shadow_sm()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                Button::new("tb-settings")
                    .ghost()
                    .with_size(Size::Size(px(34.)))
                    .h(px(34.))
                    .min_w(px(34.))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::Settings)
                    .label(tr_static("设置"))
                    .tooltip(tr("查看软件设置"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dispatch(AppCommand::LoadSettings, window, cx);
                    })),
            )
            .child(
                div()
                    .relative()
                    .child(
                        Button::new("tb-theme")
                            .ghost()
                            .with_size(Size::Size(px(34.)))
                            .h(px(34.))
                            .min_w(px(34.))
                            .rounded(px(m3::SHAPE_FULL))
                            .icon(IconName::Palette)
                            .label(tr_static("主题"))
                            .tooltip(tr("选择界面主题"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hover_summary = SummaryHover::None;
                                this.open_dropdown =
                                    if this.open_dropdown == Some(DropdownKind::Theme) {
                                        None
                                    } else {
                                        Some(DropdownKind::Theme)
                                    };
                                cx.notify();
                            })),
                    )
                    .child(self.anchor_capture("tb-theme")),
            )
            .child(
                div()
                    .relative()
                    .child(
                        Button::new("tb-language")
                            .ghost()
                            .with_size(Size::Size(px(34.)))
                            .h(px(34.))
                            .min_w(px(34.))
                            .rounded(px(m3::SHAPE_FULL))
                            .icon(IconName::Languages)
                            .label(tr_static("语言"))
                            .tooltip(tr("选择界面语言"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hover_summary = SummaryHover::None;
                                this.open_dropdown =
                                    if this.open_dropdown == Some(DropdownKind::Language) {
                                        None
                                    } else {
                                        Some(DropdownKind::Language)
                                    };
                                cx.notify();
                            })),
                    )
                    .child(self.anchor_capture("tb-language")),
            )
            .child(capsule_divider())
            .child(
                Button::new("tb-nexus")
                    .ghost()
                    .with_size(Size::Size(px(34.)))
                    .h(px(34.))
                    .min_w(px(34.))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::Globe)
                    .label("Nexus")
                    .tooltip("打开 Nexus Mods《上古卷轴 5：特别版》模组主页")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dispatch(AppCommand::OpenNexusPage, window, cx);
                    })),
            )
            .child(
                Button::new("tb-statement")
                    .ghost()
                    .with_size(Size::Size(px(34.)))
                    .h(px(34.))
                    .min_w(px(34.))
                    .rounded(px(m3::SHAPE_FULL))
                    .icon(IconName::Info)
                    .label(tr_static("声明"))
                    .tooltip(tr_static("开源协议、感谢声明与说明文档"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_statement_dialog(window, cx);
                    })),
            );

        let win_w = self.last_window_width;
        let instance_trigger = self.topbar_select(
            "instance-dropdown",
            &format!("{}: {}", tr_static("当前实例"), instance_name),
            instance_name,
            IconName::FolderTree,
            instance_dropdown_open,
            topbar_instance_width(win_w),
            cx,
            |this, window, cx| {
                if matches!(this.open_dropdown, Some(DropdownKind::Instance)) {
                    this.open_dropdown = None;
                } else {
                    this.pending_instance_dropdown = true;
                    this.pending_instance_dialog = false;
                    this.open_dropdown = None;
                    this.dispatch(AppCommand::LoadInstanceManager, window, cx);
                }
                this.hover_summary = SummaryHover::None;
                cx.notify();
            },
        );
        let profile_display = if profile_name.trim().is_empty() {
            tr_static("配置档案").to_owned()
        } else {
            profile_name
        };
        let profile_trigger = self.topbar_select(
            "profile-dropdown",
            &format!("配置档案：{profile_display}"),
            profile_display,
            IconName::FolderOpen,
            profile_dropdown_open,
            topbar_profile_width(win_w),
            cx,
            |this, _window, cx| {
                this.open_dropdown = if this.open_dropdown == Some(DropdownKind::Profile) {
                    None
                } else {
                    Some(DropdownKind::Profile)
                };
                this.hover_summary = SummaryHover::None;
                cx.notify();
            },
        );

        let content = div()
            .w_full()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_none()
                    .pl(px(TOPBAR_SELECT_PAD_L))
                    .flex()
                    .items_center()
                    .gap(px(TOPBAR_SELECT_GAP))
                    .child(instance_trigger)
                    .child(profile_trigger),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(capsule),
            )
            // 顶栏右侧：操作记录（仅保留历史列表按钮，撤回/前进在历史列表内选择）。
            .child(render_history_actions(
                self.open_dropdown == Some(DropdownKind::History),
                self.anchor_capture("topbar-history-capsule"),
                win_w,
                cx,
            ));

        div()
            .id("mossc-topbar")
            .test_support()
            .w_full()
            .h(px(MENUBAR_H))
            .flex_none()
            .child(
                // 使用组件库自带窗口按钮：外观正常（透明底 + 深色图标 + 悬停高亮），
                // 并由系统原生命中测试处理最小化/最大化/关闭，避免自定义按钮点不动。
                TitleBar::new()
                    .window_controls(true)
                    .h(px(MENUBAR_H))
                    .w_full()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(glass(SURFACE(), 0xA6), 0.),
                        linear_color_stop(glass(PANE(), 0x66), 1.),
                    ))
                    .border_color(glass_line(0x8C))
                    .text_color(rgb(TEXT()))
                    .child(content),
            )
            .into_any_element()
    }

    /// 顶栏紧凑选择器（实例 / 配置档案）：图标徽章 + 当前值 + 箭头，固定宽度、短高度。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn topbar_select(
        &self,
        id: &'static str,
        aria: &str,
        label: String,
        icon: IconName,
        open: bool,
        width: f32,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let listener = cx.listener(move |this, _, window, cx| action(this, window, cx));
        div()
            .id(id)
            .test_support()
            .occlude()
            .relative()
            .role(Role::Button)
            .aria_label(aria.to_owned())
            .w(px(width))
            .h(px(TOPBAR_SELECT_H))
            .flex_shrink_0()
            .px(px(4.))
            .pr(px(5.))
            .rounded(px(m3::SHAPE_FULL))
            .bg(linear_gradient(
                90.,
                linear_color_stop(glass(CYAN_BG(), 0xE6), 0.),
                linear_color_stop(glass(PANEL(), 0xFF), 1.),
            ))
            .border_1()
            .border_color(if open {
                glass(ACCENT_COLOR(), 0xAA)
            } else {
                glass(ACCENT_COLOR(), 0x52)
            })
            .shadow_sm()
            .flex()
            .items_center()
            .gap(px(5.))
            .cursor_pointer()
            .hover(|s| {
                s.bg(linear_gradient(
                    90.,
                    linear_color_stop(glass(SELECT_BG(), 0xE0), 0.),
                    linear_color_stop(glass(PANEL(), 0xFF), 0.66),
                ))
                .border_color(glass(ACCENT_COLOR(), 0xA6))
                .shadow_md()
            })
            .active(|s| s.opacity(0.9))
            .on_click(listener)
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(20.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(glass(ACCENT_COLOR(), 0x3A), 0.),
                        linear_color_stop(glass(CYAN_BG(), 0xF2), 1.),
                    ))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x55))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(icon)
                            .w(px(11.))
                            .h(px(11.))
                            .text_color(rgb(ACCENT_COLOR())),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .font_semibold()
                    .line_height(px(14.))
                    .text_color(rgb(TEXT()))
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(18.))
                    .rounded_full()
                    .bg(glass(CYAN_BG(), 0xCC))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x30))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .w(px(11.))
                            .h(px(11.))
                            .text_color(rgb(ACCENT_COLOR())),
                    ),
            )
            .child(self.anchor_capture(id))
            .into_any_element()
    }

    /// 自定义下拉触发器：图标/文字/箭头作为一组整体水平垂直居中，
    /// 避免 GPUI Button 在 `dropdown_caret` 下的 `justify_between` 把文字和箭头拉散。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn menu_trigger(
        &self,
        id: &'static str,
        aria: &str,
        label: Option<String>,
        icon: Option<IconName>,
        caret: bool,
        height: f32,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let has_label = label.is_some();
        let listener = cx.listener(move |this, _, _, cx| action(this, cx));
        let mut trigger = div()
            .id(id)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(aria.to_owned())
            .h(px(height))
            .px(px(if has_label { 10. } else { 8. }))
            .rounded(px(m3::SHAPE_FULL))
            .bg(glass(CYAN_BG(), 0xCC))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(glass(SELECT_BG(), 0xCC)).shadow_sm())
            .active(|s| s.opacity(0.86))
            .on_click(listener);
        if let Some(icon) = icon {
            trigger = trigger.child(
                Icon::new(icon)
                    .w(px(16.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .text_color(rgb(ON_TINT())),
            );
        }
        if let Some(label) = label {
            trigger = trigger.child(
                div()
                    .text_size(px(m3::TYPE_LABEL_M))
                    .font_medium()
                    .line_height(px(16.))
                    .text_color(rgb(ON_TINT()))
                    .truncate()
                    .child(label),
            );
        }
        if caret {
            trigger = trigger.child(
                Icon::new(IconName::ChevronDown)
                    .w(px(14.))
                    .h(px(14.))
                    .flex_shrink_0()
                    .text_color(rgb(ON_TINT())),
            );
        }
        trigger = trigger.child(self.anchor_capture(id));
        trigger.into_any_element()
    }
}

/// 顶栏右侧“操作记录”按钮：只展开历史列表，由列表逐条选择撤回或前进。
fn render_history_actions(
    history_open: bool,
    anchor: AnyElement,
    win_w: f32,
    cx: &mut Context<MosscWindow>,
) -> AnyElement {
    let history_btn = Button::new("tb-history-list")
        .ghost()
        .with_size(Size::Size(px(28.)))
        .h(px(28.))
        .min_w(px(28.))
        .rounded(px(m3::SHAPE_FULL))
        .icon(IconName::ChevronDown)
        .label(tr_static("操作历史"))
        .tooltip(if history_open {
            "收起操作历史列表"
        } else {
            "展开操作历史列表（可任选一步撤回或前进）"
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.hover_summary = SummaryHover::None;
            this.open_dropdown = if this.open_dropdown == Some(DropdownKind::History) {
                None
            } else {
                Some(DropdownKind::History)
            };
            cx.notify();
        }));
    let capsule = div()
        .id("topbar-history-capsule")
        .test_support()
        .occlude()
        .h(px(34.))
        .px(px(4.))
        .rounded(px(m3::SHAPE_FULL))
        .bg(glass(PANEL(), 0xDC))
        .border_1()
        .border_color(glass_line(0xCC))
        .shadow_sm()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(history_btn)
        .child(anchor);
    div()
        .id("topbar-history")
        .test_support()
        .occlude()
        .flex_none()
        .w(px(topbar_history_width(win_w)))
        .h_full()
        .flex()
        .items_center()
        .justify_end()
        .pr(px(6.))
        .child(capsule)
        .into_any_element()
}