//! 应用级弹窗：Agent 选择、版本声明、设置入口与 Overwrite 迁移对话框。

use super::super::*;

impl MosscWindow {
    pub(crate) fn open_agent_choices_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preferred = self
            .service
            .as_ref()
            .map(|s| s.settings().preferred_agent.clone())
            .unwrap_or_default();
        let mut choices = self.agent_choices.clone();
        if !preferred.trim().is_empty() {
            if let Some(pos) = choices.iter().position(|c| c.id == preferred) {
                if pos > 0 {
                    let item = choices.remove(pos);
                    choices.insert(0, item);
                }
            }
        }
        let view = cx.entity();
        let rescan_view = view.clone();
        self.dialog = Some(ActiveDialog::AgentChoices);
        self.dialog_offset = (0., 0.);
        self.dialog_drag = None;
        self.dialog_view = Some(DialogView {
            title: tr_static("选择 Agent"),
            ok_text: tr_static("关闭"),
            danger: false,
            show_cancel: false,
            show_footer: true,
            padded: true,
            width: Some(620.),
            actions: Vec::new(),
            content: Rc::new(move |_w, _cx| {
                let rescan_entity = rescan_view.clone();
                let mut list = div()
                    .id("agent-choice-list")
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .max_h(px(360.))
                    .overflow_y_scrollbar();
                let app_count = choices
                    .iter()
                    .filter(|c| c.kind == mossc_app::AgentKind::Application)
                    .count();
                let cli_count = choices.len().saturating_sub(app_count);
                // 通用接入行：不绑定任何厂商或软件，只准备连接并复制标准提示词。
                let generic_view = view.clone();
                let generic_row = div()
                    .id("agent-choice-generic")
                    .test_support()
                    .role(Role::Button)
                    .aria_label(tr_static("通用接入（仅复制提示词）"))
                    .w_full()
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(m3::SHAPE_M))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x66))
                    .bg(glass(CYAN_BG(), 0xCC))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(glass(HOVER(), 0xCC)).border_color(glass(ACCENT_COLOR(), 0xAA)))
                    .on_click(move |_, window, cx| {
                        let entity = generic_view.clone();
                        entity.update(cx, |this, cx| {
                            this.dialog = None;
                            this.dialog_view = None;
                            this.dialog_drag = None;
                            this.dispatch(
                                AppCommand::ConnectAgent {
                                    id: mossc_app::GENERIC_AGENT_CHOICE_ID.into(),
                                },
                                window,
                                cx,
                            );
                        });
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(30.))
                            .rounded(px(m3::SHAPE_M))
                            .bg(glass(ACCENT_COLOR(), 0x22))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Bot)
                                    .w(px(16.))
                                    .h(px(16.))
                                    .text_color(rgb(ACCENT_COLOR())),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(tr_static("通用接入（仅复制提示词）")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .truncate()
                                    .child(tr_static("不绑定软件 · 粘贴到任意外部 Agent 的工作模式或新任务")),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(glass(ACCENT_COLOR(), 0x22))
                            .text_size(px(10.))
                            .font_medium()
                            .text_color(rgb(ACCENT_COLOR()))
                            .child(tr_static("通用")),
                    );
                list = list.child(generic_row);
                for choice in &choices {
                    let item_view = view.clone();
                    let id = choice.id.clone();
                    let is_app = choice.kind == mossc_app::AgentKind::Application;
                    let origin = if let Some(rest) = choice.origin.strip_prefix("PATH") {
                        format!("PATH · {}", trim_origin_prefix(rest))
                    } else if let Some(rest) = choice.origin.strip_prefix("安装目录") {
                        format!("{} · {}", tr_static("安装目录"), trim_origin_prefix(rest))
                    } else {
                        choice.origin.clone()
                    };
                    let row = div()
                        .id(format!("agent-choice-{}", choice.id))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(format!("{} · {}", choice.name, origin))
                        .w_full()
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(m3::SHAPE_M))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0x88))
                        .bg(glass(SURFACE_LOW(), 0xD8))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .cursor_pointer()
                        .hover(|s| s.bg(glass(HOVER(), 0xCC)).border_color(glass(ACCENT_COLOR(), 0x66)))
                        .on_click(move |_, window, cx| {
                            let id = id.clone();
                            item_view.update(cx, |this, cx| {
                                this.dialog = None;
                                this.dialog_view = None;
                                this.dialog_drag = None;
                                this.dispatch(AppCommand::ConnectAgent { id }, window, cx);
                            });
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(px(30.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(CYAN_BG(), 0xE6))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Bot)
                                        .w(px(16.))
                                        .h(px(16.))
                                        .text_color(rgb(ACCENT_COLOR())),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_semibold()
                                        .text_color(rgb(TEXT()))
                                        .truncate()
                                        .child(choice.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(MUTED()))
                                        .truncate()
                                        .child(origin.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(glass(if is_app { CYAN_BG() } else { SURFACE_LOW() }, 0xE6))
                                .text_size(px(10.))
                                .font_medium()
                                .text_color(rgb(if is_app {
                                    ACCENT_COLOR()
                                } else {
                                    MUTED()
                                }))
                                .child(if is_app {
                                    tr_static("应用")
                                } else {
                                    "CLI"
                                }),
                        );
                    list = list.child(row);
                }
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(m3::TYPE_LABEL_M))
                            .line_height(px(18.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(tr_static(
                                "选择已检测到的 Agent 会打开该软件并把接入提示词复制到剪贴板；请在其工作模式或新任务中按 Ctrl+V 粘贴发送。也可选择「通用接入」，只复制提示词到任意 Agent。命令行 Agent 会携带提示词直接启动。",
                            )),
                    )
                    .when(choices.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .px(px(10.))
                                .py(px(7.))
                                .rounded(px(m3::SHAPE_S))
                                .bg(glass(WARN_CONTAINER(), 0xB8))
                                .text_size(px(m3::TYPE_LABEL_S))
                                .line_height(px(17.))
                                .text_color(rgb(WARN()))
                                .whitespace_normal()
                                .child(tr_static(
                                    "未检测到本机已安装的 Agent 软件或命令行 Agent；安装后点击“重新扫描”。",
                                )),
                        )
                    })
                    .when(!choices.is_empty() && app_count == 0 && cli_count > 0, |d| {
                        d.child(
                            div()
                                .w_full()
                                .px(px(10.))
                                .py(px(7.))
                                .rounded(px(m3::SHAPE_S))
                                .bg(glass(WARN_CONTAINER(), 0xB8))
                                .text_size(px(m3::TYPE_LABEL_S))
                                .line_height(px(17.))
                                .text_color(rgb(WARN()))
                                .whitespace_normal()
                                .child(tr_static(
                                    "未检测到桌面 Agent 软件，仅列出本机命令行 Agent。",
                                )),
                        )
                    })
                    .child(
                        div().flex().justify_end().child(
                            Button::new("agent-rescan")
                                .outline()
                                .rounded(px(m3::SHAPE_FULL))
                                .label(tr_static("重新扫描"))
                                .on_click(move |_, window, cx| {
                                    let entity = rescan_entity.clone();
                                    entity.update(cx, |this, cx| {
                                        this.dispatch(AppCommand::LoadAgentChoices, window, cx);
                                    });
                                }),
                        ),
                    )
                    .child(list)
                    .into_any_element()
            },)
        });
        let _ = window;
        cx.notify();
    }

    /// 顶栏“声明”：开源协议、感谢声明与说明文档（含 AI 开发安全声明）。
    pub(crate) fn open_statement_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let version = env!("CARGO_PKG_VERSION");
        self.set_info_dialog(
            ActiveDialog::About,
            tr_static("声明"),
            move |_w, _cx| {
                let en = crate::i18n::is_en();
                let heading = |text: &'static str| -> AnyElement {
                    div()
                        .pt(px(4.))
                        .text_size(px(14.))
                        .font_semibold()
                        .text_color(rgb(TEXT()))
                        .child(text)
                        .into_any_element()
                };
                let body = |text: String, color: u32| -> AnyElement {
                    div()
                        .w_full()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(rgb(color))
                        .whitespace_normal()
                        .child(text)
                        .into_any_element()
                };
                let project_row = |name: &'static str, license: &'static str, note: &'static str| -> AnyElement {
                    div()
                        .w_full()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0xAA))
                        .bg(glass(PANEL(), 0x99))
                        .px(px(10.))
                        .py(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_semibold()
                                        .text_color(rgb(TEXT()))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .px(px(6.))
                                        .rounded(px(4.))
                                        .bg(rgb(CYAN_BG()))
                                        .text_size(px(10.5))
                                        .font_medium()
                                        .text_color(rgb(ACCENT_COLOR()))
                                        .child(license),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(17.))
                                .text_color(rgb(MUTED()))
                                .whitespace_normal()
                                .child(note),
                        )
                        .into_any_element()
                };
                let mut statement = div()
                    .id("statement-scroll")
                    .w_full()
                    .max_h(px(540.))
                    .overflow_y_scrollbar()
                    .pr(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .child(tr_static("MOSSC 模组管理器 · 声明")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .child(format!("v{version}")),
                            ),
                    )
                    .child(heading(tr_static("一、说明文档")))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(glass(ACCENT_COLOR(), 0x66))
                            .bg(glass(CYAN_BG(), 0xB8))
                            .px(px(10.))
                            .py(px(8.))
                            .text_size(px(12.))
                            .font_medium()
                            .line_height(px(19.))
                            .text_color(rgb(TEXT()))
                            .whitespace_normal()
                            .child(mossc_app::statement::developer_statement(en)),
                    )
                    .child(body(
                        mossc_app::statement::software_intro(en).to_owned(),
                        TEXT(),
                    ))
                    .child(heading(tr_static("二、开源协议")))
                    .child(body(
                        mossc_app::statement::license_intro(en).to_owned(),
                        MUTED(),
                    ));
                for item in mossc_app::statement::THIRD_PARTY_COMPONENTS {
                    statement = statement
                        .child(project_row(item.name(en), item.label(en), item.detail(en)));
                }
                statement = statement.child(heading(tr_static("三、感谢声明")));
                for item in mossc_app::statement::ACKNOWLEDGEMENTS {
                    statement = statement
                        .child(project_row(item.name(en), item.label(en), item.detail(en)));
                }
                statement = statement.child(heading(tr_static("四、安全声明")));
                for bullet in mossc_app::statement::security_statements(en) {
                    statement = statement.child(body(format!("• {bullet}"), MUTED()));
                }
                statement.into_any_element()
            },
            Some(760.),
            window,
            cx,
        );
    }

    pub(crate) fn open_settings_dialog(
        &mut self,
        data: SettingsData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs.settings_mods.update(cx, |s, cx| {
            s.set_value(data.mods_dir.as_str(), window, cx)
        });
        self.inputs.settings_overwrite.update(cx, |s, cx| {
            s.set_value(data.overwrite_dir.as_str(), window, cx)
        });
        self.inputs.settings_instance.update(cx, |s, cx| {
            s.set_value(data.instance_path.as_str(), window, cx)
        });
        // 主题 / 语言使用真正的下拉框：根据当前界面语言与已安装扩展包重建条目并选中已保存值。
        let theme_items = crate::view::theme_select_items(&data.themes);
        let language_items = crate::view::language_select_items(&data.languages);
        let selected_theme = crate::view::theme_label_for_code(&data.theme, &data.themes);
        let selected_language =
            crate::view::language_label_for_code(&data.language, &data.languages);
        self.inputs.settings_theme_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(theme_items), window, cx);
            s.set_selected_value(&selected_theme, window, cx);
        });
        self.inputs.settings_language_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(language_items), window, cx);
            s.set_selected_value(&selected_language, window, cx);
        });
        self.inputs.settings_nexus_user.update(cx, |s, cx| {
            s.set_value(data.nexus_username.as_str(), window, cx)
        });
        self.inputs.settings_nexus_key.update(cx, |s, cx| {
            s.set_value(data.nexus_api_key.as_str(), window, cx)
        });

        let toggles = SettingsToggles::from_settings(&data);
        self.settings_toggles = toggles;
        let view = cx.entity();
        let section = if self.open_settings_nexus_next {
            self.open_settings_nexus_next = false;
            SettingsSection::Nexus
        } else {
            SettingsSection::General
        };
        let panel = cx.new(|_| SettingsPanel {
            section,
            data: data.clone(),
            toggles,
            mo2_thorough: self.mo2_thorough_import,
            view,
            mods: self.inputs.settings_mods.clone(),
            overwrite: self.inputs.settings_overwrite.clone(),
            instance: self.inputs.settings_instance.clone(),
            nexus_user: self.inputs.settings_nexus_user.clone(),
            nexus_key: self.inputs.settings_nexus_key.clone(),
            theme_select: self.inputs.settings_theme_select.clone(),
            language_select: self.inputs.settings_language_select.clone(),
        });
        self.set_dialog_and_open(
            ActiveDialog::Settings,
            tr_static("软件设置"),
            tr_static("保存并重载"),
            false,
            move |_w, _cx| div().w_full().child(panel.clone()).into_any_element(),
            Some(920.),
            window,
            cx,
        );
        // 设置面板本体已包含左右导航与内边距，内容区不再额外加 padding。
        if let Some(view) = self.dialog_view.as_mut() {
            view.padded = false;
        }
    }
}

/// Overwrite 右键“移动数据…”：勾选 Overwrite 顶层条目 + 选择目标普通模组 + 确认移动。
pub(crate) fn open_move_overwrite_dialog_impl(
    this: &mut MosscWindow,
    window: &mut Window,
    cx: &mut Context<MosscWindow>,
) {
    let entries = this.move_overwrite_entries.clone();
    let checked = this.move_overwrite_checked.clone();
    let target = this.move_overwrite_target.clone();
    let targets: Vec<String> = this
        .state
        .as_ref()
        .map(|s| {
            s.mods
                .iter()
                .filter(|m| m.kind.is_ordinary())
                .map(|m| m.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let view = cx.entity();
    this.set_dialog_and_open(
        ActiveDialog::MoveOverwrite,
        tr_static("移动数据"),
        tr_static("移动"),
        false,
        move |_w, _cx| {
            let mut col = div().flex().flex_col().gap_3().w_full().max_h(px(520.));
            let mut entry_rows = div().flex().flex_col().gap_1().w_full();
            if entries.is_empty() {
                entry_rows = entry_rows.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED()))
                        .child("Overwrite 文件夹为空，没有可移动的数据。"),
                );
            }
            for (i, name) in entries.iter().enumerate() {
                let is_checked = checked.contains(name);
                let v = view.clone();
                let n = name.clone();
                entry_rows = entry_rows.child(
                    div()
                        .id(ElementId::Name(format!("move-overwrite-entry-{i}").into()))
                        .test_support()
                        .role(Role::CheckBox)
                        .aria_label(name.clone())
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                        .when(is_checked, |d| d.bg(rgb(CYAN_BG())))
                        .child(
                            div()
                                .w(px(18.))
                                .text_size(px(12.))
                                .text_color(rgb(if is_checked { ACCENT_COLOR() } else { MUTED() }))
                                .child(if is_checked { "☑" } else { "☐" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .whitespace_nowrap()
                                .child(name.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let v = v.clone();
                            let n = n.clone();
                            v.update(cx, |this, cx| {
                                this.toggle_move_overwrite_entry(&n, window, cx)
                            });
                        }),
                );
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(format!("1. 选择要移动的数据（{} 项）", entries.len())),
                    )
                    .child(
                        div()
                            .max_h(px(180.))
                            .overflow_y_scrollbar()
                            .child(entry_rows),
                    ),
            );
            let mut target_rows = div().flex().flex_col().gap_1().w_full();
            if targets.is_empty() {
                target_rows = target_rows.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED()))
                        .child("当前没有可接收数据的普通模组，请先创建模组。"),
                );
            }
            for (i, name) in targets.iter().enumerate() {
                let selected = target.as_deref() == Some(name.as_str());
                let v = view.clone();
                let n = name.clone();
                target_rows = target_rows.child(
                    div()
                        .id(ElementId::Name(format!("move-overwrite-target-{i}").into()))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(name.clone())
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                        .when(selected, |d| d.bg(rgb(CYAN_BG())))
                        .child(
                            div()
                                .w(px(18.))
                                .text_size(px(12.))
                                .text_color(rgb(if selected { ACCENT_COLOR() } else { MUTED() }))
                                .child(if selected { "●" } else { "○" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .whitespace_nowrap()
                                .child(name.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let v = v.clone();
                            let n = n.clone();
                            v.update(cx, |this, cx| {
                                this.set_move_overwrite_target(&n, window, cx)
                            });
                        }),
                );
            }
            col = col
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child("2. 选择目标模组（同名目录合并、同名文件覆盖）"),
                        )
                        .child(
                            div()
                                .max_h(px(200.))
                                .overflow_y_scrollbar()
                                .child(target_rows),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED()))
                        .whitespace_normal()
                        .child("移动后 Overwrite 中选中的条目会被移入目标模组目录，可直接被该模组启用/禁用管理。"),
                );
            col.into_any_element()
        },
        Some(640.),
        window,
        cx,
    );
}
