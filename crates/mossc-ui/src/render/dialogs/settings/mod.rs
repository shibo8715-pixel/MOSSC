//! 设置面板：通用/外观/模组列表/路径/Nexus/插件/问题规避策略/诊断/高级与扩展包管理。

use super::*;

mod sections;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsSection {
    General,
    Appearance,
    ModList,
    Paths,
    Nexus,
    Plugins,
    Workarounds,
    Diagnostics,
    Advanced,
}


#[derive(Clone, Copy)]
enum SettingToggle {
    ShowDownloadDetails,
    CompactDownloadList,
    CollapseSeparatorsOnStart,
    ShowUnmanagedMods,
    ShowDirtyPluginFlags,
}

/// 设置面板：左侧分类导航 + 右侧可滚动表单。
/// 作为实体嵌入可拖拽居中模态窗口，拥有独立的分类切换与行为开关状态。
pub(super) struct SettingsPanel {
    pub(super) section: SettingsSection,
    pub(super) data: SettingsData,
    pub(super) toggles: SettingsToggles,
    pub(super) mo2_thorough: bool,
    pub(super) view: Entity<MosscWindow>,
    pub(super) mods: Entity<InputState>,
    pub(super) overwrite: Entity<InputState>,
    pub(super) instance: Entity<InputState>,
    pub(super) nexus_user: Entity<InputState>,
    pub(super) nexus_key: Entity<InputState>,
    pub(super) theme_select: Entity<SelectState<SearchableVec<String>>>,
    pub(super) language_select: Entity<SelectState<SearchableVec<String>>>,
}

impl SettingsPanel {
    fn nav_item(
        &self,
        section: SettingsSection,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.section == section;
        div()
            .id(id)
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .h(px(40.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .rounded(px(m3::SHAPE_M))
            .when(active, |d| d.bg(glass(SELECT_BG(), 0xD8)))
            .when(!active, |d| d.hover(|s| s.bg(glass(HOVER(), 0xA6))))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.section = section;
                cx.notify();
            }))
            .child(
                Icon::new(icon)
                    .w(px(17.))
                    .h(px(17.))
                    .text_color(rgb(if active { ACCENT_COLOR() } else { MUTED() })),
            )
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_M))
                    .font_medium()
                    .when(active, |d| d.text_color(rgb(ON_SELECT())))
                    .when(!active, |d| d.text_color(rgb(TEXT())))
                    .child(label),
            )
            .into_any_element()
    }

    fn section_desc(&self) -> (&'static str, &'static str) {
        match self.section {
            SettingsSection::General => (
                tr_static("常规"),
                tr_static("界面语言与下载列表显示方式；支持安装外部语言包，保存后立即生效。"),
            ),
            SettingsSection::Appearance => (
                tr_static("主题"),
                tr_static("选择内置浅色/深色或已安装的外部主题包，并查看当前语义配色。"),
            ),
            SettingsSection::ModList => (
                tr_static("列表"),
                tr_static("分组符折叠、非托管条目显示等列表行为。"),
            ),
            SettingsSection::Paths => (
                tr_static("路径"),
                tr_static("配置实例与数据目录；保存时会校验路径并重新加载当前实例。"),
            ),
            SettingsSection::Nexus => (
                tr_static("Nexus"),
                tr_static("配置 N 网账号信息，用于后续下载与账号相关功能。"),
            ),
            SettingsSection::Plugins => (
                tr_static("插件"),
                tr_static("LOOT 脏插件标志与插件诊断环境。"),
            ),
            SettingsSection::Workarounds => (
                tr_static("策略"),
                tr_static("窗口结构重置与当前版本固定启用的问题规避策略。"),
            ),
            SettingsSection::Diagnostics => (
                tr_static("诊断"),
                tr_static("一键导出诊断包，以及日志、USVFS 与 LOOT 数据目录等只读诊断信息。"),
            ),
            SettingsSection::Advanced => (
                tr_static("实例"),
                tr_static("当前实例与运行环境只读信息，以及从 MO2 迁移导入。"),
            ),
        }
    }

    fn toggle_row(
        &self,
        id: &'static str,
        checked: bool,
        title: &'static str,
        hint: Option<&'static str>,
        toggle: SettingToggle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .test_support()
            .role(Role::CheckBox)
            .aria_label(title)
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .py(px(7.))
            .rounded(px(m3::SHAPE_S))
            .cursor_pointer()
            .hover(|s| s.bg(glass(HOVER(), 0xA6)))
            .child(
                div()
                    .size(px(20.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if checked {
                        rgb(ACCENT_COLOR())
                    } else {
                        rgb(OUTLINE())
                    })
                    .bg(if checked {
                        rgb(ACCENT_COLOR())
                    } else {
                        glass(PANEL(), 0xCC)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if checked {
                        Icon::new(IconName::Check)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(ON_PRIMARY()))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(TEXT()))
                            .child(title),
                    )
                    .when_some(hint, |d, h| {
                        d.child(
                            div()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(MUTED()))
                                .whitespace_normal()
                                .child(h),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let mut t = this.toggles;
                match toggle {
                    SettingToggle::ShowDownloadDetails => {
                        t.show_download_details = !t.show_download_details
                    }
                    SettingToggle::CompactDownloadList => {
                        t.compact_download_list = !t.compact_download_list
                    }
                    SettingToggle::CollapseSeparatorsOnStart => {
                        t.collapse_separators_on_start = !t.collapse_separators_on_start
                    }
                    SettingToggle::ShowUnmanagedMods => {
                        t.show_unmanaged_mods = !t.show_unmanaged_mods
                    }
                    SettingToggle::ShowDirtyPluginFlags => {
                        t.show_dirty_plugin_flags = !t.show_dirty_plugin_flags
                    }
                }
                this.toggles = t;
                let view = this.view.clone();
                view.update(cx, |win, cx| {
                    win.settings_toggles = t;
                    cx.notify();
                });
                cx.notify();
            }))
            .into_any_element()
    }

    fn fixed_check_row(title: &'static str) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .py(px(6.))
            .child(
                div()
                    .size(px(20.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .bg(rgb(ACCENT_COLOR()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Check)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(ON_PRIMARY())),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(m3::TYPE_BODY_M))
                    .text_color(rgb(TEXT()))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static("固定启用")),
            )
            .into_any_element()
    }

    fn color_row(name: &'static str, color: u32) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(4.))
            .child(
                div()
                    .size(px(18.))
                    .flex_shrink_0()
                    .rounded(px(5.))
                    .bg(rgb(color))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0xCC)),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(TEXT()))
                    .child(name),
            )
            .into_any_element()
    }

    fn path_kv(label: &'static str, value: &str) -> AnyElement {
        MosscWindow::kv(label, if value.is_empty() { "（未检测到）" } else { value })
    }

    fn card(title: &'static str, child: AnyElement) -> AnyElement {
        panel_card(title, child)
    }

    fn field_note(text: &'static str) -> AnyElement {
        field_note(text)
    }

    fn dropdown_row(
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        aria: &'static str,
        select: &Entity<SelectState<SearchableVec<String>>>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(hint),
                    ),
            )
            .child(
                div()
                    .w(px(260.))
                    .flex_shrink_0()
                    .child(
                        Select::new(select)
                            .id(id)
                            .w_full()
                            .accessibility_label(aria),
                    ),
            )
            .into_any_element()
    }

    fn download_option_row<F>(
        &self,
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        build: F,
        cx: &mut Context<Self>,
    ) -> AnyElement
    where
        F: Fn(&SettingsData) -> (String, AppCommand) + Clone + 'static,
    {
        let view = self.view.clone();
        let (value_text, _) = build(&self.data);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .py(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(TEXT()))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(hint),
                    ),
            )
            .child(
                Button::new(id)
                    .outline()
                    .compact()
                    .rounded(px(m3::SHAPE_FULL))
                    .label(value_text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (_, cmd) = build(&this.data);
                        if let AppCommand::SetDownloadOptions {
                            speed_limit_kbps,
                            retry_count,
                            max_concurrent,
                        } = &cmd
                        {
                            this.data.download_speed_limit_kbps = *speed_limit_kbps;
                            this.data.download_retry_count = *retry_count;
                            this.data.download_max_concurrent = *max_concurrent;
                        }
                        let v = view.clone();
                        let cmd = cmd.clone();
                        v.update(cx, |win, cx| {
                            win.dispatch(cmd, window, cx);
                        });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut nav = div()
            .w(px(190.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .bg(glass(SURFACE_LOW(), 0xB8))
            .border_r_1()
            .border_color(glass(BORDER_SOFT(), 0x99))
            .child(
                div()
                    .px(px(10.))
                    .pb(px(6.))
                    .pt(px(2.))
                    .text_size(px(m3::TYPE_LABEL_S))
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .child(tr_static("设置分类")),
            );
        let nav_items = [
            (
                SettingsSection::General,
                "settings-nav-general",
                IconName::SlidersHorizontal,
                tr_static("常规"),
            ),
            (
                SettingsSection::Appearance,
                "settings-nav-appearance",
                IconName::Palette,
                tr_static("主题"),
            ),
            (
                SettingsSection::ModList,
                "settings-nav-modlist",
                IconName::List,
                tr_static("列表"),
            ),
            (
                SettingsSection::Paths,
                "settings-nav-paths",
                IconName::FolderOpen,
                tr_static("路径"),
            ),
            (
                SettingsSection::Nexus,
                "settings-nav-nexus",
                IconName::Globe,
                tr_static("Nexus"),
            ),
            (
                SettingsSection::Plugins,
                "settings-nav-plugins",
                IconName::Puzzle,
                tr_static("插件"),
            ),
            (
                SettingsSection::Workarounds,
                "settings-nav-workarounds",
                IconName::Wrench,
                tr_static("策略"),
            ),
            (
                SettingsSection::Diagnostics,
                "settings-nav-diagnostics",
                IconName::Activity,
                tr_static("诊断"),
            ),
            (
                SettingsSection::Advanced,
                "settings-nav-advanced",
                IconName::Info,
                tr_static("实例"),
            ),
        ];
        for (section, id, icon, label) in nav_items {
            nav = nav.child(self.nav_item(section, id, icon, label, cx));
        }
        nav = nav
            .child(div().flex_1())
            .child(
                div()
                    .px(px(10.))
                    .text_size(px(m3::TYPE_LABEL_S))
                    .text_color(rgb(MUTED()))
                    .child("MOSSC · 模组管理器"),
            );

        let (title, desc) = self.section_desc();
        let body = match self.section {
            SettingsSection::General => self.render_general(cx),
            SettingsSection::Appearance => self.render_appearance(cx),
            SettingsSection::ModList => self.render_mod_list(cx),
            SettingsSection::Paths => self.render_paths(),
            SettingsSection::Nexus => self.render_nexus(cx),
            SettingsSection::Plugins => self.render_plugins(cx),
            SettingsSection::Workarounds => self.render_workarounds(cx),
            SettingsSection::Diagnostics => self.render_diagnostics(cx),
            SettingsSection::Advanced => self.render_advanced(cx),
        };
        let content = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .px(px(18.))
                    .py(px(14.))
                    .child(
                        div()
                            .text_size(px(m3::TYPE_TITLE_M))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(desc),
                    ),
            )
            .child(div().h(px(1.)).w_full().bg(glass(BORDER_SOFT(), 0x88)))
            .child(
                div()
                    .id("settings-section-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p(px(18.))
                    .child(body),
            );

        div()
            .id("settings-panel")
            .test_support()
            .w_full()
            .h(px(540.))
            .flex()
            .rounded(px(m3::SHAPE_M))
            .overflow_hidden()
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0xCC))
            .bg(glass(PANEL(), 0x4D))
            .child(nav)
            .child(content)
    }
}
