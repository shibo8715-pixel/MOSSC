//! 下拉选择浮层：统一由触发控件锚定（anchor_capture / anchor_bounds）并自动收进窗口边界。

use super::*;

mod executable;
mod instance;
mod language;
mod manage_files;
mod mod_more;
mod plugin_group;
mod profile;
mod run_plugin;
mod theme;
mod unmanaged_group;

pub(super) type PanelEl = gpui_kit::base::ObservedElement<Stateful<Div>>;


impl MosscWindow {
    pub(crate) fn render_dropdown(&mut self, kind: DropdownKind, cx: &mut Context<Self>) -> AnyElement {
        let spec = dropdown_spec(kind);
        let Some(bounds) = self.anchor_bounds(spec.anchor_id) else {
            // 尚未捕获到触发控件包围盒：本帧不渲染浮层（不写死兜底坐标）。
            return div().into_any_element();
        };
        let panel_id = spec.panel_id;
        let mut panel = div()
            .id(panel_id)
            .test_support()
            .occlude()
            .absolute()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(8.))
            .rounded(px(m3::SHAPE_L))
            // 下拉面板不透明，避免与模组列表等下层文字重叠显示。
            .bg(rgb(PANEL()))
            .border_1()
            .border_color(rgb(BORDER()))
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());

        match kind {
            DropdownKind::Profile => panel = profile::Panel::fill(self, panel, cx),
            DropdownKind::Executable => panel = executable::Panel::fill(self, panel, cx),
            DropdownKind::Instance => panel = instance::Panel::fill(self, panel, cx),
            DropdownKind::UnmanagedGroup => panel = unmanaged_group::Panel::fill(self, panel, cx),
            DropdownKind::PluginGroup => panel = plugin_group::Panel::fill(self, panel, cx),
            DropdownKind::ModMore => panel = mod_more::Panel::fill(self, panel, cx),
            DropdownKind::RunPlugin => panel = run_plugin::Panel::fill(self, panel, cx),
            DropdownKind::Theme => panel = theme::Panel::fill(self, panel, cx),
            DropdownKind::Language => panel = language::Panel::fill(self, panel, cx),
            DropdownKind::ManageFiles => panel = manage_files::Panel::fill(self, panel, cx),
            DropdownKind::Warnings => {
                panel = panel.w(px(480.)).max_h(px(500.)).overflow_y_scroll();
                for child in super::warnings::warnings_dropdown_children(self.state.as_deref(), cx) {
                    panel = panel.child(child);
                }
            }
            DropdownKind::History => {
                panel = panel.w(px(380.)).max_h(px(520.)).overflow_y_scroll();
                let entries = self
                    .state
                    .as_ref()
                    .map(|s| s.history_entries.clone())
                    .unwrap_or_default();
                for child in super::history::history_dropdown_children(entries, cx) {
                    panel = panel.child(child);
                }
            }
        }
        // 统一按触发控件的真实包围盒定位（anchor_capture 预绘制记录），
        // 紧贴触发控件弹出并自动收进窗口边界；不写死任何坐标。
        let win_w = self.last_window_width.max(1.);
        let win_h = self.last_window_height.max(1.);
        let (panel_w, x, y, from_bottom) = place_floating(&spec, bounds, win_w, win_h);
        panel = if from_bottom {
            panel.left(px(x)).bottom(px(y))
        } else {
            panel.left(px(x)).top(px(y))
        };
        let panel = panel.w(px(panel_w));
        let bottom_anchored = spec.bottom_anchored_anim;
        panel
            .with_animation(
                ElementId::Name(format!("overlay-{panel_id}").into()),
                motion(m3::DUR_OVERLAY),
                move |el, t| {
                    let el = el.opacity(t);
                    if bottom_anchored {
                        el.mb(px(-5.0 * (1.0 - t)))
                    } else {
                        el.mt(px(-5.0 * (1.0 - t)))
                    }
                },
            )
            .into_any_element()
    }
}