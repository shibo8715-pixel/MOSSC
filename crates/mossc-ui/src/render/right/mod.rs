//! 右侧工作区：标签页、插件列表与工具条、整合包/数据/存档/下载/启动诊断页。

use std::collections::HashSet;

use super::*;
use mossc_app::DownloadPhase;


mod data;
mod diagnostics;
mod downloads;
mod packages;
mod plugins;
mod saves;

impl MosscWindow {
    pub(crate) fn render_right_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_tab;
        let seq = self.tab_switch_seq;
        // Material 3 Primary Tabs（紧凑文字标签）；插件操作与左侧模组操作对称，
        // 直接内联在同一行右侧，不再额外占一行。
        let mut tabs = div()
            .h(px(TAB_H))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(8.))
            .bg(glass(PANE(), 0xC8))
            .border_b_1()
            .border_color(glass(ROW_LINE(), 0xD0));
        for tab in MainTab::ALL {
            let is_active = tab == active;
            let fg = if is_active { ACCENT_COLOR() } else { MUTED() };
            tabs = tabs.child(
                div()
                    .id(tab.id())
                    .test_support()
                    .role(Role::Tab)
                    .aria_selected(is_active)
                    .relative()
                    .h_full()
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_medium()
                    .line_height(px(18.))
                    .text_color(rgb(fg))
                    .when(is_active, |d| {
                        d.bg(glass(PANEL(), 0xB8)).rounded_t(px(m3::SHAPE_M))
                    })
                    .when(!is_active, |d| {
                        d.hover(|s| s.bg(glass(HOVER(), 0xB8)).rounded_t(px(m3::SHAPE_M)))
                            .active(|s| s.bg(glass(SELECT_BG(), 0xB0)).rounded_t(px(m3::SHAPE_M)))
                    })
                    .when(is_active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(8.))
                                .right(px(8.))
                                .bottom(px(0.))
                                .h(px(3.))
                                .rounded_full()
                                .bg(rgb(ACCENT_COLOR()))
                                .with_animation(
                                    ElementId::Name(
                                        format!("tab-indicator-{}-{seq}", tab.id()).into(),
                                    ),
                                    motion(m3::DUR_CONTENT),
                                    |el, t| el.opacity(t).h(px(3.0 * t)),
                                ),
                        )
                    })
                    .child(
                        Icon::new(tab_icon(tab))
                            .w(px(14.))
                            .h(px(14.))
                            .flex_shrink_0()
                            .text_color(rgb(fg)),
                    )
                    .child(tab.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_tab(tab, window, cx);
                    })),
            );
        }
        if active == MainTab::Plugins {
            tabs = tabs
                .child(div().flex_1())
                .child(div().flex_shrink_0().child(self.render_plugin_tab_tools(cx)));
        }
        let body = match active {
            MainTab::Plugins => self.render_plugins_tab(cx),
            MainTab::Packages => self.render_packages_tab(cx),
            MainTab::Data => self.render_data_tab(cx),
            MainTab::Saves => self.render_saves_tab(cx),
            MainTab::Downloads => self.render_downloads_tab(cx),
            MainTab::LaunchDiag => self.render_launch_diag_tab(cx),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(body)
                    .with_animation(
                        ElementId::Name(format!("tab-body-{}-{seq}", active.id()).into()),
                        motion(m3::DUR_CONTENT),
                        |el, t| el.opacity(t).top(px(6.0 * (1.0 - t))),
                    ),
            )
            .into_any_element()
    }
}

/// 标签页统一图标：让六个入口在视觉上一眼可辨，并保持同一套线性图标风格。
fn tab_icon(tab: MainTab) -> IconName {
    match tab {
        MainTab::Plugins => IconName::Puzzle,
        MainTab::Packages => IconName::Archive,
        MainTab::Data => IconName::Database,
        MainTab::Saves => IconName::Save,
        MainTab::Downloads => IconName::Download,
        MainTab::LaunchDiag => IconName::Activity,
    }
}

/// 归档大小的人类可读格式。
fn format_archive_size(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * 1024.;
    const GB: f64 = 1024. * 1024. * 1024.;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
