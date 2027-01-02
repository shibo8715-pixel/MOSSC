//! 启动诊断页签渲染。

use super::*;

impl MosscWindow {
    pub(crate) fn render_launch_diag_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let text = self.launch_diag_text.clone();
        let running_info = self.state.as_ref().and_then(|s| {
            s.running_pid
                .map(|pid| format!("运行态：PID {pid} ｜ {}", s.running_title.as_deref().unwrap_or("（未知标题）")))
        });
        let mut col = div()
            .id("launch-diag-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(16.))
            .py(px(12.))
            .gap(px(8.))
            .child(section_header(
                IconName::Activity,
                "启动链路与 VFS 会话诊断",
                Some("只读诊断：不创建 USVFS 会话、不启动任何进程；切到此页与点击刷新时自动刷新。".to_owned()),
                Some(
                    Button::new("btn-refresh-diagnostics")
                        .outline()
                        .compact()
                        .rounded(px(m3::SHAPE_FULL))
                        .icon(IconName::RefreshCw)
                        .label("刷新诊断")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch(AppCommand::RequestLaunchDiagnostics, window, cx);
                        }))
                        .into_any_element(),
                ),
            ));
        if let Some(info) = running_info {
            col = col.child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(m3::SHAPE_M))
                    .bg(glass(ORANGE_BG(), 0xD8))
                    .text_size(px(m3::TYPE_BODY_S))
                    .font_medium()
                    .text_color(rgb(WARN()))
                    .child(info),
            );
        }
        let body = if text.trim().is_empty() {
            div()
                .text_size(px(m3::TYPE_BODY_M))
                .text_color(rgb(MUTED()))
                .child("尚未获取诊断；请点击「刷新诊断」。")
        } else {
            let lines: Vec<AnyElement> = text
                .lines()
                .map(|line| {
                    div()
                        .min_h(px(18.))
                        .text_size(px(m3::TYPE_BODY_S))
                        .font_family(m3::MONO_FONT_FAMILY)
                        .text_color(rgb(MUTED()))
                        .child(line.to_owned())
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .items_start()
                .children(lines)
        };
        col = col.child(
            div()
                .id("launch-diag-text")
                .test_support()
                .role(Role::Status)
                .aria_label(self.launch_diag_text.clone())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(16.))
                .rounded(px(m3::SHAPE_M))
                .bg(glass(PANEL(), 0xA6))
                .border_1()
                .border_color(glass(BORDER_SOFT(), 0xCC))
                .shadow_sm()
                .child(body),
        );
        col.into_any_element()
    }
}
