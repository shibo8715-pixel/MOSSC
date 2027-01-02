//! 悬浮层模块：已激活统计明细（summary）、更多菜单项与下拉选择浮层（dropdown）。
//!
//! # UI 层级与锚定约定
//! - 所有浮层都通过 `anchor_capture` 在预绘制阶段记录触发控件包围盒，再由本模块统一的
//!   [`place_floating`] 根据 [`FloatingSpec`]（锚点、宽度、弹出方向、水平对齐）计算位置；
//! - 浮层位置只依赖真实包围盒与窗口尺寸，**不写死任何坐标**；尚未捕获到包围盒时该帧不渲染浮层；
//! - 新增下拉菜单时只需在 [`dropdown_spec`] 中登记一条规格，无需改动定位代码。

use super::*;

mod dropdown;
mod history;
mod summary;
mod warnings;

/// 浮层与窗口边缘的最小间距。
pub(super) const FLOAT_EDGE: f32 = 8.;
/// 浮层与触发控件之间的间距。
pub(super) const FLOAT_GAP: f32 = 6.;

/// 浮层相对触发控件的弹出方向。
#[derive(Clone, Copy)]
pub(super) enum Placement {
    /// 贴在触发控件下方（左/右对齐由 `align` 决定）。
    Below,
    /// 贴在触发控件上方。
    Above,
    /// 贴在触发控件右侧，`est_h` 为浮层预估高度，用于收进窗口底部。
    RightOf { est_h: f32 },
}

/// 浮层相对触发控件的水平对齐方式。
#[derive(Clone, Copy)]
pub(super) enum Align {
    Start,
    End,
}

/// 一个锚定浮层的完整布局规格（定位与动画的唯一事实来源）。
#[derive(Clone, Copy)]
pub(super) struct FloatingSpec {
    pub panel_id: &'static str,
    pub anchor_id: &'static str,
    pub base_w: f32,
    /// 触发控件比基准宽度更宽时，浮层宽度跟随触发控件。
    pub grow_to_anchor: bool,
    pub placement: Placement,
    pub align: Align,
    /// 入场动画从下方滑入（否则从上方滑入）。
    pub bottom_anchored_anim: bool,
}

/// 根据真实包围盒计算浮层位置。
/// 返回 `(面板宽度, 水平 left, 垂直 top 或 bottom 距离, 是否使用 bottom 定位)`。
pub(super) fn place_floating(
    spec: &FloatingSpec,
    bounds: Bounds<Pixels>,
    win_w: f32,
    win_h: f32,
) -> (f32, f32, f32, bool) {
    let edge = FLOAT_EDGE;
    let gap = FLOAT_GAP;
    let panel_w = if spec.grow_to_anchor {
        spec.base_w.max(px_f32(bounds.size.width))
    } else {
        spec.base_w
    };
    let ax = px_f32(bounds.origin.x);
    let ay = px_f32(bounds.origin.y);
    let aw = px_f32(bounds.size.width);
    let ah = px_f32(bounds.size.height);
    let clamp_x = |x: f32| -> f32 {
        let max_x = (win_w - panel_w - edge).max(edge);
        x.clamp(edge, max_x)
    };
    match spec.placement {
        Placement::Below => {
            let x = match spec.align {
                Align::Start => clamp_x(ax),
                Align::End => {
                    let right_x = ax + aw - panel_w;
                    if right_x >= edge {
                        clamp_x(right_x)
                    } else {
                        // 触发控件靠近窗口左侧、右对齐会越界时改为左对齐贴在控件下方。
                        clamp_x(ax)
                    }
                }
            };
            let y = (ay + ah + gap).clamp(edge, (win_h - 96.).max(edge));
            (panel_w, x, y, false)
        }
        Placement::Above => {
            let x = match spec.align {
                Align::Start => clamp_x(ax),
                Align::End => clamp_x(ax + aw - panel_w),
            };
            let bottom = (win_h - ay + gap).max(edge);
            (panel_w, x, bottom, true)
        }
        Placement::RightOf { est_h } => {
            let x = clamp_x(ax + aw + gap);
            let max_y = (win_h - est_h - edge).max(edge);
            let y = (ay - 4.).clamp(edge, max_y);
            (panel_w, x, y, false)
        }
    }
}

/// 下拉选择浮层的锚定规格表（新增/调整下拉菜单只改这里）。
pub(super) fn dropdown_spec(kind: DropdownKind) -> FloatingSpec {
    use Align::{End, Start};
    use Placement::{Above, Below, RightOf};
    match kind {
        DropdownKind::Profile => FloatingSpec {
            panel_id: "dropdown-panel-profile",
            anchor_id: "profile-dropdown",
            base_w: 310.,
            grow_to_anchor: true,
            placement: Below,
            align: Start,
            bottom_anchored_anim: false,
        },
        DropdownKind::Executable => FloatingSpec {
            panel_id: "dropdown-panel-exe",
            anchor_id: "exe-dropdown",
            base_w: 380.,
            grow_to_anchor: true,
            placement: Below,
            align: Start,
            bottom_anchored_anim: false,
        },
        DropdownKind::Instance => FloatingSpec {
            panel_id: "dropdown-panel-instance",
            anchor_id: "instance-dropdown",
            base_w: 310.,
            grow_to_anchor: true,
            placement: Below,
            align: Start,
            bottom_anchored_anim: false,
        },
        DropdownKind::UnmanagedGroup => FloatingSpec {
            panel_id: "dropdown-panel-unmanaged",
            anchor_id: "btn-unmanaged-group",
            base_w: 280.,
            grow_to_anchor: false,
            placement: Above,
            align: Start,
            bottom_anchored_anim: true,
        },
        DropdownKind::Warnings => FloatingSpec {
            panel_id: "dropdown-panel-warnings",
            anchor_id: "tb-bell",
            base_w: 420.,
            grow_to_anchor: false,
            placement: RightOf { est_h: 360. },
            align: Start,
            bottom_anchored_anim: true,
        },
        DropdownKind::History => FloatingSpec {
            panel_id: "dropdown-panel-history",
            anchor_id: "topbar-history-capsule",
            base_w: 380.,
            grow_to_anchor: false,
            placement: Below,
            align: End,
            bottom_anchored_anim: false,
        },
        DropdownKind::ModMore => FloatingSpec {
            panel_id: "dropdown-panel-mod-more",
            anchor_id: "btn-mod-more",
            base_w: 312.,
            grow_to_anchor: false,
            placement: Below,
            align: End,
            bottom_anchored_anim: false,
        },
        DropdownKind::PluginGroup => FloatingSpec {
            panel_id: "dropdown-panel-plugin-group",
            anchor_id: "plugin-group-dropdown",
            base_w: 272.,
            grow_to_anchor: false,
            placement: Above,
            align: End,
            bottom_anchored_anim: false,
        },
        DropdownKind::ManageFiles => FloatingSpec {
            panel_id: "dropdown-panel-manage-files",
            anchor_id: "sb-manage-files",
            base_w: 252.,
            grow_to_anchor: false,
            placement: RightOf { est_h: 400. },
            align: Start,
            bottom_anchored_anim: false,
        },
        DropdownKind::RunPlugin => FloatingSpec {
            panel_id: "dropdown-panel-run-plugin",
            anchor_id: "tb-plugin-run",
            base_w: 320.,
            grow_to_anchor: false,
            placement: RightOf { est_h: 340. },
            align: Start,
            bottom_anchored_anim: false,
        },
        DropdownKind::Theme => FloatingSpec {
            panel_id: "dropdown-panel-theme",
            anchor_id: "tb-theme",
            base_w: 220.,
            grow_to_anchor: true,
            placement: Below,
            align: End,
            bottom_anchored_anim: false,
        },
        DropdownKind::Language => FloatingSpec {
            panel_id: "dropdown-panel-language",
            anchor_id: "tb-language",
            base_w: 220.,
            grow_to_anchor: true,
            placement: Below,
            align: Start,
            bottom_anchored_anim: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Align, Bounds, DropdownKind, FLOAT_EDGE, FLOAT_GAP, FloatingSpec, Pixels, Placement,
        dropdown_spec, place_floating,
    };
    use gpui_kit::{point, px, size};

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    fn spec(base_w: f32, grow_to_anchor: bool, placement: Placement, align: Align) -> FloatingSpec {
        FloatingSpec {
            panel_id: "test-panel",
            anchor_id: "test-anchor",
            base_w,
            grow_to_anchor,
            placement,
            align,
            bottom_anchored_anim: false,
        }
    }

    #[test]
    fn below_start_attaches_to_anchor() {
        let s = spec(300., false, Placement::Below, Align::Start);
        let (w, x, y, from_bottom) = place_floating(&s, bounds(120., 80., 160., 32.), 1280., 800.);
        assert_eq!(w, 300.);
        assert_eq!(x, 120.);
        assert_eq!(y, 80. + 32. + FLOAT_GAP);
        assert!(!from_bottom);
    }

    #[test]
    fn below_end_aligns_right_edge_and_clamps_inside_window() {
        let s = spec(300., false, Placement::Below, Align::End);
        let (w, x, _y, _) = place_floating(&s, bounds(1200., 80., 150., 32.), 1280., 800.);
        assert_eq!(w, 300.);
        assert_eq!(x, 1280. - 300. - FLOAT_EDGE);
        assert!(x + w <= 1280. - FLOAT_EDGE);
    }

    #[test]
    fn below_end_falls_back_to_left_align_near_left_edge() {
        let s = spec(300., false, Placement::Below, Align::End);
        let (_w, x, _y, _) = place_floating(&s, bounds(40., 50., 100., 30.), 1280., 800.);
        assert_eq!(x, 40.);
    }

    #[test]
    fn grow_to_anchor_uses_wider_anchor_width() {
        let s = spec(220., true, Placement::Below, Align::Start);
        let (w, _x, _y, _) = place_floating(&s, bounds(100., 50., 420., 30.), 1280., 800.);
        assert_eq!(w, 420.);
        let (w2, _x, _y, _) = place_floating(&s, bounds(100., 50., 140., 30.), 1280., 800.);
        assert_eq!(w2, 220.);
    }

    #[test]
    fn above_uses_bottom_offset_and_right_alignment() {
        let s = spec(360., false, Placement::Above, Align::End);
        let (w, x, bottom, from_bottom) =
            place_floating(&s, bounds(900., 700., 200., 36.), 1280., 800.);
        assert_eq!(w, 360.);
        assert_eq!(x, 900. + 200. - 360.);
        assert_eq!(bottom, 800. - 700. + FLOAT_GAP);
        assert!(from_bottom);
    }

    #[test]
    fn right_of_clamps_x_and_y_inside_window() {
        let s = spec(320., false, Placement::RightOf { est_h: 340. }, Align::Start);
        let (w, x, y, from_bottom) =
            place_floating(&s, bounds(100., 200., 80., 30.), 1280., 800.);
        assert_eq!(w, 320.);
        assert_eq!(x, 100. + 80. + FLOAT_GAP);
        assert_eq!(y, 196.);
        assert!(!from_bottom);

        let (w2, x2, y2, _) =
            place_floating(&s, bounds(1200., 760., 100., 30.), 1280., 800.);
        assert_eq!(w2, 320.);
        assert_eq!(x2, 1280. - 320. - FLOAT_EDGE);
        assert_eq!(y2, 800. - 340. - FLOAT_EDGE);
        assert!(x2 + w2 <= 1280. - FLOAT_EDGE);
    }

    #[test]
    fn dropdown_specs_have_unique_panel_and_anchor_ids() {
        let kinds = [
            DropdownKind::Profile,
            DropdownKind::Executable,
            DropdownKind::Instance,
            DropdownKind::UnmanagedGroup,
            DropdownKind::Warnings,
            DropdownKind::ModMore,
            DropdownKind::PluginGroup,
            DropdownKind::ManageFiles,
            DropdownKind::RunPlugin,
            DropdownKind::Theme,
            DropdownKind::Language,
        ];
        let mut panels = std::collections::HashSet::new();
        let mut anchors = std::collections::HashSet::new();
        for kind in kinds {
            let s = dropdown_spec(kind);
            assert!(s.panel_id.starts_with("dropdown-panel-"));
            assert!(!s.anchor_id.is_empty());
            assert!(s.base_w > 0.);
            assert!(panels.insert(s.panel_id), "重复的面板 id：{}", s.panel_id);
            assert!(anchors.insert(s.anchor_id), "重复的锚点 id：{}", s.anchor_id);
        }
        assert_eq!(panels.len(), 11);
        assert_eq!(anchors.len(), 11);
    }
}