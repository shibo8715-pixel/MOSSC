//! 窗口/面板布局常量与纯几何函数（无 UI 状态、无 GPUI 组件依赖）。
//!
//! 所有尺寸均以逻辑像素为单位；滚动命中、拖拽落点与渲染共用同一套常量，
//! 避免“改了渲染忘了命中测试”的隐性错位。

use gpui_kit::*;

/// 窗口标题。
pub const WINDOW_TITLE: &str = "MOSSC";
/// 默认窗口宽度（逻辑像素）。
pub const WINDOW_WIDTH: f32 = 1560.;
/// 默认窗口高度（逻辑像素）。
pub const WINDOW_HEIGHT: f32 = 980.;
/// 左侧面板默认占比。
pub const DEFAULT_LEFT_RATIO: f32 = 0.55;
/// 左侧模组表默认列宽：名称 / 备注 / 版本 / 冲突。
pub const DEFAULT_MOD_COLS: [f32; 4] = [230., 170., 104., 92.];
/// 右侧插件表默认列宽：名称 / 标志 / 优先级 / Mod 索引（四列占满整个表宽）。
pub const DEFAULT_PLUGIN_COLS: [f32; 4] = [250., 150., 56., 72.];
/// 拖拽列宽时的软边界（与 `clamp_mod_col` 一致）。
pub const MOD_COL_MIN: [f32; 4] = [120., 80., 60., 64.];
pub const MOD_COL_MAX: [f32; 4] = [420., 320., 180., 160.];
/// 插件表列宽软边界。
pub const PLUGIN_COL_MIN: [f32; 4] = [150., 72., 40., 52.];
pub const PLUGIN_COL_MAX: [f32; 4] = [420., 300., 120., 120.];
/// 模组表固定宽度：启用列 30 + 优先级列 44 + 左右内边距 24。
const MOD_FIXED_W: f32 = 30.0 + 44.0 + 24.0;
/// 插件表固定宽度：启用列 30 + 左右内边距 24（来源模组列已移除）。
const PLUGIN_FIXED_W: f32 = 30.0 + 24.0;

// ── 垂直结构：顶栏 56 → 主区域（工具栏 + 列头 + 虚拟列表 + 页脚）→ 状态栏 32 ──
/// 按显示器可用区域计算初始窗口尺寸（小分辨率/高 DPI 缩放时不超出屏幕）。
pub fn initial_window_size(avail_w: f32, avail_h: f32) -> (f32, f32) {
    if avail_w <= 0. || avail_h <= 0. {
        return (WINDOW_WIDTH, WINDOW_HEIGHT);
    }
    let w = WINDOW_WIDTH.min((avail_w * 0.94).max(960.)).min(avail_w);
    let h = WINDOW_HEIGHT.min((avail_h * 0.92).max(600.)).min(avail_h);
    (w.max(640.), h.max(480.))
}

/// 侧边栏自适应宽度：窄窗口收窄，给双栏工作区让出更多空间。
pub fn sidebar_width(window_w: f32) -> f32 {
    if window_w < 1120. {
        166.
    } else if window_w < 1360. {
        186.
    } else {
        SIDEBAR_W
    }
}

/// 顶栏实例/档案选择框宽度（窄窗口下收窄，避免挤占中央配置胶囊）。
pub fn topbar_instance_width(window_w: f32) -> f32 {
    if window_w < 1180. {
        132.
    } else if window_w < 1360. {
        148.
    } else {
        TOPBAR_INSTANCE_W
    }
}

pub fn topbar_profile_width(window_w: f32) -> f32 {
    if window_w < 1180. {
        88.
    } else if window_w < 1360. {
        96.
    } else {
        TOPBAR_PROFILE_W
    }
}

/// 顶栏右侧“操作记录”区域宽度：与左侧选择框大致等宽以保持中央胶囊居中，
/// 胶囊内只放“操作历史”单按钮。
pub fn topbar_history_width(_window_w: f32) -> f32 {
    // 紧凑胶囊内只放操作历史列表按钮，不再为撤回/前进按钮预留宽度。
    114.
}

/// 主工作区左右外边距（窄窗口减小，扩大可用内容宽度）。
pub fn main_outer_x(window_w: f32) -> f32 {
    if window_w < 1120. {
        8.
    } else {
        12.
    }
}

/// 弹窗在窄/矮窗口下的最大宽度与高度（始终留出 16px 安全边距，内容可滚动）。
pub fn dialog_panel_width(window_w: f32, preferred: f32, hard_max: f32) -> f32 {
    preferred.min(hard_max).min((window_w - 24.).max(280.))
}

pub fn dialog_max_height(window_h: f32) -> f32 {
    (window_h - 48.).max(240.)
}

/// 窗口最小尺寸（允许 1366×768 及高缩放屏幕缩小到可用布局）。
pub fn min_window_size() -> (f32, f32) {
    (880., 560.)
}

pub(crate) const SIDEBAR_W: f32 = 212.;
pub(crate) const MENUBAR_H: f32 = 56.;
pub(crate) const MAIN_PAD_TOP: f32 = 6.;
pub(crate) const MAIN_PAD_BOTTOM: f32 = 8.;
pub(crate) const PANEL_TOOLBAR_H: f32 = 44.;
pub(crate) const TAB_H: f32 = 42.;
pub(crate) const STATUS_H: f32 = 32.;
/// 顶栏实例/配置档案选择框：紧凑宽度，避免挤占中间配置胶囊与右侧互动按钮。
pub(crate) const TOPBAR_INSTANCE_W: f32 = 164.;
pub(crate) const TOPBAR_PROFILE_W: f32 = 104.;
pub(crate) const TOPBAR_SELECT_H: f32 = 32.;
/// 顶栏左侧选择框组的内边距与间距（下拉浮层定位共用同一套几何）。
pub(crate) const TOPBAR_SELECT_PAD_L: f32 = 10.;
pub(crate) const TOPBAR_SELECT_GAP: f32 = 6.;
pub(crate) const PANEL_HEADER_H: f32 = 34.;
pub(crate) const FOOTER_H: f32 = 46.;
pub(crate) const ROW_H: f32 = 38.;
/// 顶栏高度（自绘标题栏 + 顶部应用栏共用）。
pub(crate) const TOP_H: f32 = MENUBAR_H;
pub(crate) const MOD_TRACK_TOP: f32 = TOP_H + MAIN_PAD_TOP + PANEL_TOOLBAR_H + PANEL_HEADER_H;
pub(crate) const PLUGIN_TRACK_TOP: f32 = TOP_H + MAIN_PAD_TOP + TAB_H + PANEL_HEADER_H;

/// 模组表四个可拖拽列可用的总宽度（扣除启用/优先级固定列与内边距）。
pub fn mod_cols_avail(panel_w: f32) -> f32 {
    (panel_w - MOD_FIXED_W).max(150.0)
}

/// 插件表四个可拖拽列可用的总宽度（扣除启用固定列与内边距）。
pub fn plugin_cols_avail(panel_w: f32) -> f32 {
    (panel_w - PLUGIN_FIXED_W).max(200.0)
}

/// 按可用宽度归一化四列：总和始终等于 `avail`（占满表宽、不溢出）。
/// - 可用宽度大于偏好总和：四列按比例一起放大填满；
/// - 可用宽度小于偏好总和：向最小宽度收敛并按富余比例分配。
fn fit_cols(pref: [f32; 4], avail: f32, mins: [f32; 4]) -> [f32; 4] {
    let sum: f32 = pref.iter().sum();
    if sum <= 0. {
        return pref;
    }
    if avail >= sum {
        let k = avail / sum;
        return [pref[0] * k, pref[1] * k, pref[2] * k, pref[3] * k];
    }
    let mins_sum: f32 = mins.iter().sum();
    if avail <= mins_sum {
        let k = avail / mins_sum;
        return [mins[0] * k, mins[1] * k, mins[2] * k, mins[3] * k];
    }
    let k = ((avail - mins_sum) / (sum - mins_sum).max(1e-3)).clamp(0.0, 1.0);
    [
        mins[0] + (pref[0] - mins[0]).max(0.0) * k,
        mins[1] + (pref[1] - mins[1]).max(0.0) * k,
        mins[2] + (pref[2] - mins[2]).max(0.0) * k,
        mins[3] + (pref[3] - mins[3]).max(0.0) * k,
    ]
}

/// 左侧模组表自适应：四列始终填满面板可用宽度，窄面板时向最小宽度收敛。
pub fn fit_mod_cols(pref: [f32; 4], panel_w: f32) -> [f32; 4] {
    fit_cols(pref, mod_cols_avail(panel_w), MOD_COL_MIN)
}

/// 右侧插件表自适应：名称/标志/优先级/Mod 索引四列始终填满面板可用宽度。
pub fn fit_plugin_cols(pref: [f32; 4], panel_w: f32) -> [f32; 4] {
    fit_cols(pref, plugin_cols_avail(panel_w), PLUGIN_COL_MIN)
}

/// 把 `target` 按原宽度比例分给各列，同时夹紧到 [`mins`, `maxs`]（触边列固定后剩余列再分配）。
fn scale_suffix(values: &[f32], target: f32, mins: &[f32], maxs: &[f32]) -> Vec<f32> {
    let n = values.len();
    let mut out = values.to_vec();
    let mut fixed = vec![false; n];
    let mut budget = target;
    for _ in 0..(n + 2) {
        let free: Vec<usize> = (0..n).filter(|&i| !fixed[i]).collect();
        if free.is_empty() {
            break;
        }
        let weight_sum: f32 = free.iter().map(|&i| values[i].max(1e-3)).sum();
        let mut clamped_any = false;
        for &i in &free {
            let share = if weight_sum > 0. {
                budget * values[i].max(1e-3) / weight_sum
            } else {
                budget / free.len() as f32
            };
            if share <= mins[i] + 1e-4 {
                out[i] = mins[i];
                fixed[i] = true;
                budget -= mins[i];
                clamped_any = true;
            } else if share >= maxs[i] - 1e-4 {
                out[i] = maxs[i];
                fixed[i] = true;
                budget -= maxs[i];
                clamped_any = true;
            }
        }
        if !clamped_any {
            for &i in &free {
                out[i] = if weight_sum > 0. {
                    budget * values[i].max(1e-3) / weight_sum
                } else {
                    budget / free.len() as f32
                };
            }
            break;
        }
    }
    out
}

/// 拖拽列宽（ARKE 式联动）：拖动第 `idx` 列右边界 `delta` 像素。
///
/// - 第 `idx` 列自身增减 `delta`；
/// - 其后的**所有**列（`idx+1..4`）按当前宽度比例一起反向补偿：
///   拖 1|2 时 2、3、4 同时变化；拖 2|3 时 3、4 同时变化；拖 3|4 时仅第 4 列补偿；
/// - 四列总和保持不变（等于表宽），并受各自最小/最大宽度约束，不会超出窗口。
/// - 最右侧外边界（`idx == 3`）不参与拖拽（表宽由面板决定）。
pub fn resize_cols(
    start: [f32; 4],
    idx: usize,
    delta: f32,
    mins: [f32; 4],
    maxs: [f32; 4],
) -> [f32; 4] {
    let mut cols = start;
    if idx >= 3 {
        return cols;
    }
    let total: f32 = start.iter().sum();
    if total <= 0. {
        return cols;
    }
    let min_real: Vec<f32> = (0..4).map(|j| mins[j].min(start[j])).collect();
    let max_real: Vec<f32> = (0..4).map(|j| maxs[j].max(start[j])).collect();
    let suffix_vals = &start[idx + 1..];
    let suffix_mins = &min_real[idx + 1..];
    let suffix_maxs = &max_real[idx + 1..];
    let suffix_min_sum: f32 = suffix_mins.iter().sum();
    let suffix_max_sum: f32 = suffix_maxs.iter().sum();
    // 第 idx 列与其后各列共享的总空间（前面已拖好的列保持不动）。
    let prefix_sum: f32 = start[..idx].iter().sum();
    let group_avail = total - prefix_sum;
    let lower = min_real[idx].max(group_avail - suffix_max_sum);
    let upper = max_real[idx].min(group_avail - suffix_min_sum);
    if lower > upper {
        return cols;
    }
    let new_i = (start[idx] + delta).clamp(lower, upper);
    let target_suffix = group_avail - new_i;
    let scaled = scale_suffix(suffix_vals, target_suffix, suffix_mins, suffix_maxs);
    cols[idx] = new_i;
    for (k, w) in scaled.into_iter().enumerate() {
        cols[idx + 1 + k] = w;
    }
    cols
}

/// 左侧模组表拖拽列宽（后续所有列联动补偿）。
pub fn resize_mod_cols(start: [f32; 4], idx: usize, delta: f32) -> [f32; 4] {
    resize_cols(start, idx, delta, MOD_COL_MIN, MOD_COL_MAX)
}

/// 右侧插件表拖拽列宽（后续所有列联动补偿）。
pub fn resize_plugin_cols(start: [f32; 4], idx: usize, delta: f32) -> [f32; 4] {
    resize_cols(start, idx, delta, PLUGIN_COL_MIN, PLUGIN_COL_MAX)
}

/// 根据窗口可用宽度与拖动坐标夹紧左侧占比。
pub fn clamp_left_ratio(window_width: f32, desired_px: f32) -> f32 {
    let w = window_width.max(1.);
    let min_left = 420.0_f32.min((w * 0.32).max(240.0));
    let min_right = 360.0_f32.min((w * 0.28).max(220.0));
    let min_ratio = (min_left / w).clamp(0.18, 0.48);
    let max_ratio = (1.0 - min_right / w).clamp(min_ratio, 0.82);
    (desired_px / w).clamp(min_ratio, max_ratio)
}

/// 列宽夹紧（模组列：名称/备注/版本/冲突）。
pub fn clamp_mod_col(idx: usize, width: f32) -> f32 {
    if idx >= 4 {
        return 48.;
    }
    width.clamp(MOD_COL_MIN[idx], MOD_COL_MAX[idx])
}

/// 自绘细胶囊滚动条几何：返回 `(thumb_top, thumb_height)`。
pub fn scrollbar_thumb(track_h: f32, content_h: f32, viewport_h: f32, offset_y: f32) -> (f32, f32) {
    if track_h <= 0. || content_h <= 0. || viewport_h <= 0. {
        return (0., track_h.max(0.));
    }
    let ratio = (viewport_h / content_h).clamp(0., 1.);
    let thumb_h = (track_h * ratio).max(24.).min(track_h);
    let max_scroll = (content_h - viewport_h).max(0.);
    let progress = if max_scroll > 0. {
        ((-offset_y) / max_scroll).clamp(0., 1.)
    } else {
        0.
    };
    ((track_h - thumb_h) * progress, thumb_h)
}

/// 行在滚动条轨道上的标记位置。
pub fn marker_pos(track_h: f32, index: usize, len: usize) -> f32 {
    if len <= 1 {
        return 0.;
    }
    let frac = index as f32 / (len - 1) as f32;
    (track_h - 4.).max(0.) * frac
}

/// GPUI `Pixels` → 逻辑 `f32`，统一处理点/像素换算。
pub fn px_f32(p: Pixels) -> f32 {
    p / px(1.)
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_left_ratio, clamp_mod_col, fit_mod_cols, fit_plugin_cols, marker_pos,
        mod_cols_avail, plugin_cols_avail, resize_mod_cols, resize_plugin_cols,
        scrollbar_thumb, DEFAULT_MOD_COLS, DEFAULT_PLUGIN_COLS,
    };

    #[test]
    fn clamp_ratio_and_columns_stay_in_soft_bounds() {
        let r = clamp_left_ratio(1560., 858.);
        assert!((r - 0.55).abs() < 0.001);
        assert!(clamp_left_ratio(960., 10.) >= 0.32);
        assert!(clamp_left_ratio(960., 950.) <= 0.72);
        assert_eq!(clamp_mod_col(0, 10.), 120.);
        assert_eq!(clamp_mod_col(0, 9999.), 420.);
        assert_eq!(clamp_mod_col(1, 100.), 100.);
    }

    #[test]
    fn scrollbar_geometry_and_markers() {
        let (top, h) = scrollbar_thumb(400., 800., 200., 0.);
        assert_eq!(top, 0.);
        assert_eq!(h, 100.);
        let (top, h) = scrollbar_thumb(400., 800., 200., -600.);
        assert_eq!(h, 100.);
        assert!((top - 300.).abs() < 0.01);
        assert_eq!(marker_pos(400., 0, 1), 0.);
        assert!(marker_pos(400., 9, 10) > 300.);
    }

    #[test]
    fn mod_columns_fill_panel_width_and_shrink_when_narrow() {
        let pref = DEFAULT_MOD_COLS;
        let wide = fit_mod_cols(pref, 842.);
        let sum: f32 = wide.iter().sum();
        assert!((sum - mod_cols_avail(842.)).abs() < 0.01, "宽面板四列应占满表宽：{wide:?}");
        assert!(wide.iter().zip(pref.iter()).all(|(w, p)| *w > *p), "富余宽度按比例分给每列：{wide:?}");
        let narrow = fit_mod_cols(pref, 420.);
        let sum: f32 = narrow.iter().sum();
        assert!((sum - mod_cols_avail(420.)).abs() < 0.01, "窄面板四列仍恰好占满可用宽度：{narrow:?}");
        assert!(narrow.iter().all(|w| *w >= 59.0), "每列保留可读最小宽度：{narrow:?}");
        let tiny = fit_mod_cols(pref, 300.);
        let sum: f32 = tiny.iter().sum();
        assert!((sum - mod_cols_avail(300.)).abs() < 0.01);
        assert!(tiny.iter().all(|w| *w >= 32.5), "极窄面板按比例继续收敛：{tiny:?}");
    }

    #[test]
    fn plugin_columns_fill_panel_width_after_source_removed() {
        let wide = fit_plugin_cols(DEFAULT_PLUGIN_COLS, 700.);
        let sum: f32 = wide.iter().sum();
        assert!((sum - plugin_cols_avail(700.)).abs() < 0.01, "插件四列应占满表宽：{wide:?}");
        assert!(wide.iter().all(|w| *w > 0.));
        let narrow = fit_plugin_cols(DEFAULT_PLUGIN_COLS, 420.);
        let sum: f32 = narrow.iter().sum();
        assert!((sum - plugin_cols_avail(420.)).abs() < 0.01);
        assert!(narrow.iter().all(|w| *w >= 38.0), "每列保留可读最小宽度：{narrow:?}");
    }

    #[test]
    fn column_drag_scales_all_following_columns_and_keeps_total_width() {
        let start = fit_mod_cols(DEFAULT_MOD_COLS, 842.);
        let total: f32 = start.iter().sum();
        // 拖 1|2：第 1 列 +40，第 2、3、4 列都按比例减小，总宽不变。
        let right = resize_mod_cols(start, 0, 40.);
        assert!((right[0] - (start[0] + 40.)).abs() < 0.01, "边界跟随指针：{right:?}");
        for i in 1..4 {
            assert!(right[i] < start[i], "第 {} 列应一起补偿：{start:?} → {right:?}", i + 1);
        }
        assert!((right.iter().sum::<f32>() - total).abs() < 0.05, "总宽不变");
        // 向左拖：第 1 列减小，后面三列都增大。
        let left = resize_mod_cols(start, 0, -40.);
        assert!(left[0] < start[0]);
        for i in 1..4 {
            assert!(left[i] > start[i], "第 {} 列应一起补偿：{left:?}", i + 1);
        }
        assert!((left.iter().sum::<f32>() - total).abs() < 0.05);
        // 拖 2|3：第 1 列不动，第 2 列 +30，第 3、4 列都减小。
        let mid = resize_mod_cols(start, 1, 30.);
        assert!((mid[0] - start[0]).abs() < 0.001);
        assert!((mid[1] - (start[1] + 30.)).abs() < 0.01);
        assert!(mid[2] < start[2] && mid[3] < start[3], "第 3、4 列都应变化：{mid:?}");
        assert!((mid.iter().sum::<f32>() - total).abs() < 0.05);
        // 拖 3|4：只有第 3、4 列互换空间。
        let b3 = resize_mod_cols(start, 2, 20.);
        assert!((b3[0] - start[0]).abs() < 0.001 && (b3[1] - start[1]).abs() < 0.001);
        assert!((b3[2] - (start[2] + 20.)).abs() < 0.01);
        assert!((b3[3] - (start[3] - 20.)).abs() < 0.01);
        assert!((b3.iter().sum::<f32>() - total).abs() < 0.05);
        // 最右侧外边界不参与拖拽。
        assert_eq!(resize_mod_cols(start, 3, 50.), start);
        // 大幅向右拖：被后续列的最小宽度夹紧，总宽不变、不溢出。
        let clamped = resize_mod_cols(start, 0, 10_000.);
        assert!((clamped[0] - 420.).abs() < 0.01, "名称列不超过上限：{clamped:?}");
        assert!(clamped[1] >= 80. - 0.05 && clamped[2] >= 60. - 0.05 && clamped[3] >= 64. - 0.05);
        assert!((clamped.iter().sum::<f32>() - total).abs() < 0.05);
        // 大幅向左拖：被第 1 列最小宽度夹紧，后面三列变大但不超过各自上限。
        let wide_left = resize_mod_cols(start, 0, -10_000.);
        assert!((wide_left[0] - 120.).abs() < 0.01);
        assert!(wide_left[1] <= 320. + 0.01 && wide_left[2] <= 180. + 0.01 && wide_left[3] <= 160. + 0.01);
        assert!((wide_left.iter().sum::<f32>() - total).abs() < 0.05);
    }

    #[test]
    fn plugin_column_drag_uses_same_cascade_rules() {
        let start = fit_plugin_cols(DEFAULT_PLUGIN_COLS, 700.);
        let total: f32 = start.iter().sum();
        let widened = resize_plugin_cols(start, 0, 30.);
        assert!((widened[0] - (start[0] + 30.)).abs() < 0.01);
        for i in 1..4 {
            assert!(widened[i] < start[i], "插件后续列应一起补偿：{start:?} → {widened:?}");
        }
        assert!((widened.iter().sum::<f32>() - total).abs() < 0.05);
        let mid = resize_plugin_cols(start, 1, 20.);
        assert!((mid[0] - start[0]).abs() < 0.001);
        assert!((mid[1] - (start[1] + 20.)).abs() < 0.01);
        assert!(mid[2] < start[2] && mid[3] < start[3]);
        assert!((mid.iter().sum::<f32>() - total).abs() < 0.05);
        let left = resize_plugin_cols(start, 0, -30.);
        assert!(left[0] < start[0]);
        for i in 1..4 {
            assert!(left[i] > start[i]);
        }
        assert!((left.iter().sum::<f32>() - total).abs() < 0.05);
        assert_eq!(resize_plugin_cols(start, 3, 40.), start);
        let _ = mod_cols_avail(720.);
    }
}