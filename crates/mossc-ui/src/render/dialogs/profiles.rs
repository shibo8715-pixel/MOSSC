//! 配置档案管理器面板：档案列表、创建/复制/重命名/移除与下拉选择。

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ProfilePrompt {
    Create,
    Copy,
    Rename,
}

/// 配置档案管理器（左侧档案列表、右侧创建/复制/移除/重命名、下方三个开关与选择按钮）。
pub(crate) struct ProfileManagerPanel {
    pub(super) view: Entity<MosscWindow>,
    pub(super) data: ProfileManagerData,
    pub(super) selected: String,
    pub(super) prompt: Option<ProfilePrompt>,
    pub(super) input: Entity<InputState>,
}

impl ProfileManagerPanel {
    pub(crate) fn sync_from_view(&mut self, cx: &mut Context<Self>) {
        let (snapshot, active_name) = {
            let w = self.view.read(cx);
            (
                w.profile_manager.clone(),
                w.state.as_ref().map(|s| s.profile_name.clone()),
            )
        };
        if let Some(mut data) = snapshot {
            if let Some(active) = active_name {
                data.current = active;
                for p in &mut data.profiles {
                    p.is_current = p.name == data.current;
                }
            }
            self.data = data;
        }
        if !self.data.profiles.iter().any(|p| p.name == self.selected) {
            self.selected = self
                .data
                .profiles
                .iter()
                .find(|p| p.is_current)
                .map(|p| p.name.clone())
                .or_else(|| self.data.profiles.first().map(|p| p.name.clone()))
                .unwrap_or_default();
        }
        cx.notify();
    }

    fn begin_prompt(
        &mut self,
        kind: ProfilePrompt,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |s, cx| s.set_value(initial.as_str(), window, cx));
        self.prompt = Some(kind);
        cx.notify();
    }
}

impl Render for ProfileManagerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self
            .data
            .profiles
            .iter()
            .find(|p| p.name == self.selected)
            .cloned()
            .or_else(|| self.data.profiles.first().cloned());
        let selected_name = selected.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let selected_current = selected.as_ref().is_some_and(|p| p.is_current);
        let has_selected = selected.is_some();

        let mut list = div()
            .id("profile-list")
            .w(px(270.))
            .h(px(300.))
            .rounded(px(8.))
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0xCC))
            .bg(glass(PANEL(), 0xBB))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scrollbar();
        if self.data.profiles.is_empty() {
            list = list.child(
                div()
                    .p(px(8.))
                    .text_xs()
                    .text_color(rgb(MUTED()))
                    .child("暂无配置档案"),
            );
        }
        for p in &self.data.profiles {
            let name = p.name.clone();
            let active = name == self.selected;
            let is_current = p.is_current;
            list = list.child(
                div()
                    .id(ElementId::Name(format!("profile-row-{name}").into()))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(format!(
                        "配置档案 {name}{}",
                        if is_current { "（当前）" } else { "" }
                    ))
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                    .when(!active, |d| d.hover(|s| s.bg(glass(HOVER(), 0xB8))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_medium()
                            .text_color(rgb(if active { ON_SELECT() } else { TEXT() }))
                            .child(name.clone()),
                    )
                    .when(is_current, |d| {
                        d.child(
                            div()
                                .px(px(5.))
                                .rounded(px(4.))
                                .bg(rgb(CYAN_BG()))
                                .text_size(px(10.))
                                .text_color(rgb(ACCENT_COLOR()))
                                .child("当前"),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = name.clone();
                        this.prompt = None;
                        cx.notify();
                    })),
            );
        }

        let side_btn = |id: &'static str,
                        label: &'static str,
                        danger: bool,
                        disabled: bool,
                        listener: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>|
         -> AnyElement {
            action_button(
                id,
                label,
                if danger { ActionStyle::Danger } else { ActionStyle::Default },
                true,
                disabled,
                listener,
            )
        };

        let mut buttons = div().w(px(132.)).flex_none().flex().flex_col().gap(px(6.));
        {
            let listener = cx.listener(|this, _, window, cx| {
                this.begin_prompt(ProfilePrompt::Create, String::new(), window, cx);
            });
            buttons = buttons.child(side_btn("profile-btn-create", tr_static("创建"), false, false, Box::new(listener)));
        }
        {
            let initial = format!("{selected_name} 副本");
            let listener = cx.listener(move |this, _, window, cx| {
                this.begin_prompt(ProfilePrompt::Copy, initial.clone(), window, cx);
            });
            buttons = buttons.child(side_btn("profile-btn-copy", tr_static("复制"), false, !has_selected, Box::new(listener)));
        }
        {
            let listener = cx.listener(|this, _, window, cx| {
                let name = this.selected.clone();
                let v = this.view.clone();
                v.update(cx, |w, cx| {
                    w.dispatch(AppCommand::RemoveProfile(name.clone()), window, cx)
                });
                this.sync_from_view(cx);
            });
            buttons = buttons.child(side_btn(
                "profile-btn-remove",
                tr_static("移除"),
                true,
                !has_selected || selected_current,
                Box::new(listener),
            ));
        }
        {
            let initial = selected_name.clone();
            let listener = cx.listener(move |this, _, window, cx| {
                this.begin_prompt(ProfilePrompt::Rename, initial.clone(), window, cx);
            });
            buttons = buttons.child(side_btn("profile-btn-rename", tr_static("重命名"), false, !has_selected, Box::new(listener)));
        }
        let prompt_row: AnyElement = if let Some(kind) = self.prompt {
            let title = match kind {
                ProfilePrompt::Create => "新建配置档案名称",
                ProfilePrompt::Copy => "复制到新配置档案名称",
                ProfilePrompt::Rename => "重命名配置档案为新名称",
            };
            let confirm_label = match kind {
                ProfilePrompt::Create => "确认创建",
                ProfilePrompt::Copy => "确认复制",
                ProfilePrompt::Rename => "确认重命名",
            };
            div()
                .w(px(330.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .rounded(px(8.))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x55))
                .bg(glass(CYAN_BG(), 0x99))
                .p(px(8.))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child(title),
                )
                .child(
                    div()
                        .id("manager-prompt-input")
                        .test_support()
                        .child(Input::new(&self.input).aria_label("配置档案名称")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("profile-prompt-confirm")
                                .test_support()
                                .role(Role::Button)
                                .aria_label(confirm_label)
                                .h(px(28.))
                                .px(px(12.))
                                .rounded(px(6.))
                                .bg(rgb(ACCENT_COLOR()))
                                .text_size(px(12.))
                                .font_medium()
                                .text_color(rgb(ON_PRIMARY()))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.88))
                                .child(confirm_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let value = this.input.read(cx).value().trim().to_owned();
                                    let cmd = match this.prompt {
                                        Some(ProfilePrompt::Create) => AppCommand::CreateProfile { name: value },
                                        Some(ProfilePrompt::Copy) => AppCommand::CopyProfile {
                                            source: this.selected.clone(),
                                            name: value,
                                        },
                                        Some(ProfilePrompt::Rename) => AppCommand::RenameProfile {
                                            old: this.selected.clone(),
                                            new: value,
                                        },
                                        None => return,
                                    };
                                    let v = this.view.clone();
                                    v.update(cx, |w, cx| w.dispatch(cmd, window, cx));
                                    this.prompt = None;
                                    this.sync_from_view(cx);
                                })),
                        )
                        .child(
                            div()
                                .id("profile-prompt-cancel")
                                .test_support()
                                .role(Role::Button)
                                .aria_label(tr_static("取消"))
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(glass(BORDER_SOFT(), 0xCC))
                                .text_size(px(12.))
                                .text_color(rgb(TEXT()))
                                .cursor_pointer()
                                .hover(|s| s.bg(glass(HOVER(), 0xCC)))
                                .child(tr_static("取消"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.prompt = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(rgb(MUTED()))
                .child("点击右侧按钮管理配置档案；创建/复制/重命名会在此处显示名称输入框。")
                .into_any_element()
        };

        let check_row = |id: &'static str,
                         label: &'static str,
                         checked: bool,
                         key: u8,
                         enabled: bool|
         -> AnyElement {
            let _selected_flags = selected
                .as_ref()
                .map(|p| (p.local_saves, p.local_settings, p.automatic_archive_invalidation))
                .unwrap_or((false, false, false));
            div()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(format!(
                    "{label}：{}",
                    if checked { "已勾选" } else { "未勾选" }
                ))
                .flex()
                .items_center()
                .gap(px(7.))
                .h(px(26.))
                .when(enabled, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                        let profile = this.selected.clone();
                        let (ls, lset, auto) = this
                            .data
                            .profiles
                            .iter()
                            .find(|p| p.name == profile)
                            .map(|p| {
                                (
                                    p.local_saves,
                                    p.local_settings,
                                    p.automatic_archive_invalidation,
                                )
                            })
                            .unwrap_or((false, false, false));
                        let (ls2, lset2, auto2) = match key {
                            0 => (!ls, lset, auto),
                            1 => (ls, !lset, auto),
                            _ => (ls, lset, !auto),
                        };
                        let v = this.view.clone();
                        v.update(cx, |w, cx| {
                            w.dispatch(
                                AppCommand::UpdateProfileSettings {
                                    profile,
                                    local_saves: ls2,
                                    local_settings: lset2,
                                    automatic_archive_invalidation: auto2,
                                },
                                window,
                                cx,
                            )
                        });
                        this.sync_from_view(cx);
                    }))
                })
                .when(!enabled, |d| d.opacity(0.45))
                .child(
                    div()
                        .size(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(glass(if checked { ACCENT_COLOR() } else { BORDER_SOFT() }, 0xEE))
                        .when(checked, |d| d.bg(rgb(ACCENT_COLOR())))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(rgb(ON_PRIMARY()))
                        .child(if checked { "✓" } else { "" }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(TEXT()))
                        .child(label),
                )
                .into_any_element()
        };

        let select_listener = cx.listener(|this, _, window, cx| {
            let name = this.selected.clone();
            let v = this.view.clone();
            v.update(cx, |w, cx| w.dispatch(AppCommand::SwitchProfile(name.clone()), window, cx));
            this.sync_from_view(cx);
        });

        div()
            .w_full()
            .max_h(px(460.))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(list)
                    .child(buttons)
                    .child(prompt_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(check_row(
                        "profile-opt-localsaves",
                        "使用配置档案专属游戏存档功能",
                        selected.as_ref().is_some_and(|p| p.local_saves),
                        0,
                        has_selected,
                    ))
                    .child(check_row(
                        "profile-opt-localsettings",
                        "使用配置档案专属游戏 INI 文件功能",
                        selected.as_ref().is_some_and(|p| p.local_settings),
                        1,
                        has_selected,
                    ))
                    .child(check_row(
                        "profile-opt-autoarchive",
                        "自动去封装包核检",
                        selected
                            .as_ref()
                            .is_some_and(|p| p.automatic_archive_invalidation),
                        2,
                        has_selected,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child("“选择”会切换到所选配置档案。"),
                    )
                    .child(
                        div()
                            .id("profile-btn-select")
                            .test_support()
                            .role(Role::Button)
                            .aria_label("选择当前配置档案")
                            .h(px(32.))
                            .px(px(16.))
                            .rounded(px(7.))
                            .bg(if selected_current || !has_selected { glass(PANEL(), 0xAA) } else { rgb(ACCENT_COLOR()) })
                            .border_1()
                            .border_color(glass(BORDER_SOFT(), 0xAA))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.5))
                            .font_medium()
                            .text_color(rgb(if selected_current || !has_selected { MUTED() } else { ON_PRIMARY() }))
                            .when(!selected_current && has_selected, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(select_listener)
                            })
                            .child(tr_static("选择")),
                    ),
            )
    }
}
