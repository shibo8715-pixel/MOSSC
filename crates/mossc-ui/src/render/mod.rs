//! `MosscWindow` 的 GPUI 渲染实现（冰蓝亚克力皮肤 + Material 3 语义令牌）。
//!
//! 入口只负责窗口根布局、错误/运行锁定页、主区域骨架与状态栏；子模块按界面区域拆分：
//! - `sidebar`：左侧导航栏（版本说明、可执行程序下拉 + 启动、工具入口、信息面板）
//! - `topbar`：顶栏（实例/档案切换、品牌标题、底层配置胶囊、右侧窗口控制）
//! - `mods/`：左侧模组列表面板（`mod.rs` 工具条与骨架、`row.rs` 行与冲突徽章、`scrollbar.rs` 自绘滚动条）
//! - `right/`：右侧面板（`plugins.rs` 插件、`packages.rs` 封装包、`data.rs` 数据树、`saves.rs` 存档、
//!   `downloads.rs` 下载、`diagnostics.rs` 警告与诊断）
//! - `overlays/`：统一锚定浮层（`mod.rs` 的 `FloatingSpec`/`place_floating`/`dropdown_spec` 规格与定位、
//!   `dropdown.rs` 下拉与菜单、`summary.rs` 统计悬浮明细）
//! - `dialogs/`：模态对话框（`common.rs` 公共小部件、`settings.rs`、`profiles.rs`、`instances.rs`、
//!   `mod_info.rs`、`overlay.rs` 通用遮罩确认框、`modals.rs` 其他弹窗、`install_dialogs.rs` 安装/资源管理器）
//!
//! UI 层级约定：窗口根 → 顶栏/左侧栏/主区域（模组列表面板 + 右侧面板）/状态栏；浮层与模态框
//! 统一挂在窗口根之下，浮层位置一律由 `overlays::place_floating` 依据 `anchor_capture` 的真实包围盒计算，
//! 不写死坐标。
#![allow(clippy::too_many_arguments)]

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{
    ScrollbarHandle as _, StyledExt as _, VirtualListScrollHandle, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size, TitleBar};
use gpui_kit::*;
use mossc_app::{
    AgentLinkStatus, AppCommand, ExplorerTarget, ExtensionKind, ModKind, NexusLinkStatus, Phase,
    DEFAULT_AGENT_NAME,
};

use crate::i18n::{tr, tr_static};
use crate::layout::*;
use crate::m3;
use crate::theme::{glass, palette::*};
use crate::ui_model::*;
use crate::view::{AuxScroll, MosscWindow};

mod widgets;
pub(crate) use widgets::{action_button, row_action_button, ActionStyle};

pub(crate) fn row_id(prefix: &str, name: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{name}").into())
}

/// 统一动效曲线：短时长 + ease-out-quint，起手快、收尾柔，接近 ARKE 的丝滑阻尼感。
pub(crate) fn motion(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(ease_out_quint())
}

/// 毛玻璃描边色：浅色保持纯白高光，深色自动收敛为冷蓝灰，确保两套主题层级一致。
pub(crate) fn glass_line(alpha: u32) -> Rgba {
    glass(GLASS_HI(), alpha)
}

/// 统一的页面级标题区：主题色图标徽章 + 标题 + 可选说明 + 右侧操作区。
/// 右侧各标签页（封装包 / 数据 / 存档 / 下载）共用，避免每页各自自造标题样式。
pub(crate) fn section_header(
    icon: IconName,
    title: impl Into<String>,
    subtitle: Option<String>,
    actions: Option<AnyElement>,
) -> AnyElement {
    let title_text: String = title.into();
    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(
            div()
                .flex_shrink_0()
                .size(px(28.))
                .rounded(px(m3::SHAPE_S))
                .bg(glass(ACCENT_COLOR(), 0x16))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x2E))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(icon)
                        .w(px(15.))
                        .h(px(15.))
                        .text_color(rgb(ACCENT_COLOR())),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(m3::TYPE_TITLE_M))
                .font_semibold()
                .line_height(px(22.))
                .text_color(rgb(TEXT()))
                .child(title_text),
        );
    if let Some(actions) = actions {
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(actions),
        );
    }
    let mut out = div().w_full().flex().flex_col().gap(px(4.)).child(row);
    if let Some(subtitle) = subtitle {
        out = out.child(
            div()
                .pl(px(37.))
                .text_size(px(m3::TYPE_BODY_S))
                .line_height(px(17.))
                .text_color(rgb(MUTED()))
                .whitespace_normal()
                .child(subtitle),
        );
    }
    out.into_any_element()
}

/// 轻量小节标题：主题色短竖条 + 标题，用于同页内的二级分区。
pub(crate) fn sub_heading(label: impl Into<String>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(
            div()
                .w(px(3.))
                .h(px(13.))
                .rounded_full()
                .bg(glass(ACCENT_COLOR(), 0xD0)),
        )
        .child(
            div()
                .text_size(px(m3::TYPE_TITLE_M))
                .font_semibold()
                .line_height(px(20.))
                .text_color(rgb(TEXT()))
                .child(label.into()),
        )
        .into_any_element()
}

/// 页签内容为空时的居中提示，供数据/封装包等列表页共用。
pub(crate) fn empty_state(message: impl Into<String>) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .py(px(28.))
        .text_size(px(m3::TYPE_BODY_M))
        .text_color(rgb(MUTED()))
        .child(message.into())
        .into_any_element()
}

impl Render for MosscWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        self.last_window_width = px_f32(vp.width).max(1.);
        self.last_window_height = px_f32(vp.height).max(1.);

        if let Some(err) = self.init_error.clone() {
            return render_error_screen(err, cx);
        }
        if self.state.is_none() {
            return render_error_screen("应用服务未初始化".into(), cx);
        }
        if self.is_ui_paused() {
            // 游戏运行阶段：释放虚拟列表视图缓存（行项/高度缓存），只渲染最小锁定页。
            // 退出运行后由 `StateUpdated` 触发 `rebuild_views` 增量恢复。
            self.release_ui_caches();
            return render_running_lock(self, cx);
        }

        let mut root = div()
            .id("mossc-root")
            .test_support()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            // 冰蓝 → 雾白 → 暖杏的三段半透明渐变，叠加 Windows 11 亚克力背景形成柔和的空间纵深感。
            .bg(linear_gradient(
                120.,
                linear_color_stop(glass(ACRYLIC_LEFT(), 0xAA), 0.),
                linear_color_stop(glass(ACRYLIC_RIGHT(), 0x98), 1.),
            ))
            .text_color(rgb(TEXT()))
            .text_size(px(m3::TYPE_BODY_M))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.on_mouse_down(ev, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.on_mouse_down(ev, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.on_mouse_move(ev, window, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                this.on_mouse_up(ev, window, cx);
            }))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(self.render_topbar(cx))
                            .child(self.render_main_area(window, cx))
                            .child(self.render_status_bar(cx)),
                    )
                    // 固定元素 id 的入场动画由 GPUI 按元素状态只播放一次：状态刷新重绘沿用
                    // 同一动画进度，不会在后台扫描完成时重新淡入；也不改变元素树路径以免丢失列表状态。
                    .with_animation("app-entrance", motion(m3::DUR_ENTRANCE), |el, t| {
                        el.opacity(t)
                    }),
            );

        if let Some(kind) = self.open_dropdown {
            root = root.child(
                div()
                    .id("dropdown-backdrop")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.prevent_default();
                            this.close_dropdown(cx);
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(glass(SCRIM(), 0x0A))
                            .with_animation("dropdown-scrim-in", motion(m3::DUR_OVERLAY), |el, t| {
                                el.opacity(t)
                            }),
                    ),
            );
            root = root.child(self.render_dropdown(kind, cx));
        } else if self.hover_summary != SummaryHover::None {
            // 悬浮统计浮层位于最上层，不拦截事件（父级悬浮区域保持激活）。
            root = root.child(self.render_summary_popup(self.hover_summary));
        }
        // 自定义可拖拽居中模态窗口（设置、信息、安装预览、编辑与确认框统一走此层）。
        if let Some(dialog_overlay) = self.render_dialog_overlay(window, cx) {
            root = root.child(dialog_overlay);
        }
        root.into_any_element()
    }
}

fn render_error_screen(message: String, _cx: &mut Context<MosscWindow>) -> AnyElement {
    div()
        .id("mossc-error-screen")
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            135.,
            linear_color_stop(glass(ACRYLIC_LEFT(), 0xF0), 0.),
            linear_color_stop(glass(ACRYLIC_RIGHT(), 0xF0), 1.),
        ))
        .text_color(rgb(TEXT()))
        .child(
            div()
                .max_w(px(560.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .px(px(32.))
                .py(px(28.))
                .rounded(px(m3::SHAPE_L))
                .bg(glass(PANEL(), 0xF2))
                .border_1()
                .border_color(glass(DANGER(), 0x3A))
                .shadow_md()
                .child(
                    div()
                        .size(px(56.))
                        .rounded_full()
                        .bg(glass(DANGER_CONTAINER(), 0xE6))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .w(px(28.))
                                .h(px(28.))
                                .text_color(rgb(DANGER())),
                        ),
                )
                .child(
                    div()
                        .text_size(px(m3::TYPE_TITLE_L))
                        .font_semibold()
                        .text_color(rgb(TEXT()))
                        .child("MOSSC 无法打开应用服务"),
                )
                .child(
                    div()
                        .id("mossc-error-message")
                        .test_support()
                        .role(Role::Status)
                        .max_w(px(460.))
                        .text_center()
                        .text_size(px(m3::TYPE_BODY_M))
                        .line_height(px(21.))
                        .text_color(rgb(MUTED()))
                        .child(message),
                )
                .with_animation("error-card-entrance", motion(m3::DUR_ENTRANCE), |el, t| {
                    el.opacity(t)
                }),
        )
        .into_any_element()
}

/// Running 阶段锁定页：只保留最小提示，不渲染列表/表格/输入框（释放界面树并停止重绘）。
fn render_running_lock(this: &MosscWindow, _cx: &mut Context<MosscWindow>) -> AnyElement {
    let (pid, title) = match this.state.as_ref() {
        Some(s) => (s.running_pid, s.running_title.clone()),
        None => (None, None),
    };
    div()
        .id("running-lock")
        .test_support()
        .role(Role::Status)
        .aria_label("游戏运行中，管理器已锁定，界面已暂停")
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            135.,
            linear_color_stop(glass(LOCK_SURFACE(), 0xFF), 0.),
            linear_color_stop(glass(LOCK_ACCENT(), 0x1C), 1.),
        ))
        .text_color(rgb(LOCK_TEXT()))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .px(px(36.))
                .py(px(30.))
                .rounded(px(m3::SHAPE_L))
                .bg(glass(LOCK_SURFACE(), 0xE6))
                .border_1()
                .border_color(glass(LOCK_ACCENT(), 0x33))
                .shadow_md()
                .child(
                    div()
                        .size(px(64.))
                        .rounded_full()
                        .bg(glass(LOCK_ACCENT(), 0x1F))
                        .border_1()
                        .border_color(glass(LOCK_ACCENT(), 0x55))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::CirclePlay)
                                .w(px(32.))
                                .h(px(32.))
                                .text_color(rgb(LOCK_ACCENT())),
                        ),
                )
                .child(
                    div()
                        .text_size(px(m3::TYPE_HEADLINE_S))
                        .font_semibold()
                        .text_color(rgb(LOCK_TEXT()))
                        .child("游戏运行中，管理器已锁定"),
                )
                .child(
                    div()
                        .max_w(px(460.))
                        .text_center()
                        .text_size(px(m3::TYPE_BODY_M))
                        .line_height(px(21.))
                        .text_color(glass(LOCK_TEXT(), 0xCC))
                        .child("界面渲染已暂停并释放非必要缓存；现在退出游戏后会自动返回编辑态。"),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .px(px(12.))
                        .h(px(28.))
                        .rounded_full()
                        .bg(glass(LOCK_ACCENT(), 0x1C))
                        .border_1()
                        .border_color(glass(LOCK_ACCENT(), 0x3D))
                        .flex()
                        .items_center()
                        .text_size(px(m3::TYPE_BODY_S))
                        .font_medium()
                        .text_color(rgb(LOCK_ACCENT()))
                        .child(match (pid, title) {
                            (Some(pid), Some(title)) => format!("正在监视进程 {title}（PID {pid}）"),
                            (Some(pid), None) => format!("正在监视进程（PID {pid}）"),
                            _ => "正在监视进程".to_owned(),
                        }),
                ),
        )
        .with_animation("running-lock-entrance", motion(m3::DUR_ENTRANCE), |el, t| {
            el.opacity(t)
        })
        .into_any_element()
}


impl MosscWindow {
    /// 捕获触发控件的真实布局包围盒，供下拉/弹出菜单紧贴定位。
    /// 必须作为触发控件的绝对定位覆盖子元素放入（父级需 relative）。
    pub(crate) fn anchor_capture(&self, key: &'static str) -> AnyElement {
        let map = self.dropdown_anchors.clone();
        canvas(
            move |bounds, _window, _cx| {
                map.borrow_mut().insert(key, bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .into_any_element()
    }

    pub(crate) fn anchor_bounds(&self, key: &'static str) -> Option<Bounds<Pixels>> {
        self.dropdown_anchors.borrow().get(key).cloned()
    }

    fn render_main_area(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ratio = self.left_ratio.clamp(0.18, 0.85);
        // 左侧 Navigation Drawer 常驻；中央双栏工作区：12px 外边距、12px 透明拖拽热区，
        // 面板 16px 大圆角 tonal 表面。宽度按扣除侧边栏后的可用空间计算。
        const SPLIT_W: f32 = 12.0;
        let outer_x = main_outer_x(self.last_window_width);
        let sidebar_w = sidebar_width(self.last_window_width);
        let usable = (self.last_window_width - sidebar_w - outer_x * 2.0 - SPLIT_W).max(1.0);
        let left_w = (usable * ratio).clamp(200.0, (usable - 200.0).max(200.0));
        self.last_left_width = left_w;
        self.last_right_width = (usable - left_w).max(1.0);
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(outer_x))
            .pt(px(MAIN_PAD_TOP))
            .pb(px(MAIN_PAD_BOTTOM))
            .gap(px(0.))
            .child(
                div()
                    .id("left-panel-shell")
                    .test_support()
                    .relative()
                    .w(px(left_w))
                    .flex_none()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(m3::SHAPE_L))
                    .bg(glass(PANE(), 0xCF))
                    .border_1()
                    .border_color(glass_line(0xB8))
                    .shadow_sm()
                    .child(
                        // 顶部 1px 玻璃高光，让面板边缘更有层次而不增加布局高度。
                        div()
                            .absolute()
                            .top(px(0.))
                            .left(px(18.))
                            .right(px(18.))
                            .h(px(1.))
                            .rounded_full()
                            .bg(glass_line(0xE6)),
                    )
                    .child(self.render_left_panel(cx)),
            )
            .child(
                div()
                    .id("panel-split")
                    .test_support()
                    .w(px(SPLIT_W))
                    .flex_none()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_col_resize()
                    .rounded(px(m3::SHAPE_S))
                    .hover(|s| {
                        s.bg(glass(ACCENT_COLOR(), 0x14))
                            .shadow_sm()
                    })
                    .child(
                        div()
                            .w(px(3.))
                            .h(px(34.))
                            .rounded_full()
                            .bg(glass(BORDER(), 0xA6)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.begin_split_drag(cx);
                        }),
                    ),
            )
            .child(
                div()
                    .id("right-panel-shell")
                    .test_support()
                    .relative()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(m3::SHAPE_L))
                    .bg(glass(PANE(), 0xCF))
                    .border_1()
                    .border_color(glass_line(0xB8))
                    .shadow_sm()
                    .child(
                        div()
                            .absolute()
                            .top(px(0.))
                            .left(px(18.))
                            .right(px(18.))
                            .h(px(1.))
                            .rounded_full()
                            .bg(glass_line(0xE6)),
                    )
                    .child(self.render_right_panel(cx)),
            )
            .into_any_element()
    }



    fn render_status_bar(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let running = state
            .running_pid
            .map(|p| format!("PID {p} ｜ {}", state.running_title.as_deref().unwrap_or("")))
            .unwrap_or_default();
        let status_color = if self.status_is_error { rgb(DANGER()) } else { rgb(MUTED()) };
        let status_dot = if self.status_is_error { DANGER() } else { ACCENT_COLOR() };
        let status = self.status_text.clone();
        // 底部状态栏只显示操作反馈/运行提示；模组、插件、冲突与备份统计已统一收进左下角信息面板。
        div()
            .h(px(STATUS_H))
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .bg(linear_gradient(
                90.,
                linear_color_stop(glass(SURFACE(), 0xB8), 0.),
                linear_color_stop(glass(PANE(), 0x8C), 1.),
            ))
            .border_t_1()
            .border_color(glass(ROW_LINE(), 0xD8))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(status_dot))
                    .border_1()
                    .border_color(glass(status_dot, 0x55)),
            )
            .child(
                div()
                    .id("mossc-status")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(status.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(m3::TYPE_BODY_S))
                    .line_height(px(17.))
                    .text_color(status_color)
                    .child(status),
            )
            .when(!running.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .h(px(22.))
                        .px(px(9.))
                        .rounded_full()
                        .bg(glass(WARN_CONTAINER(), 0xD8))
                        .border_1()
                        .border_color(glass(WARN(), 0x33))
                        .flex()
                        .items_center()
                        .text_size(px(m3::TYPE_BODY_S))
                        .font_medium()
                        .text_color(rgb(WARN()))
                        .child(running.clone()),
                )
            })
            .child(
                div()
                    .id("app-version")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(tr_static("试验版 V1.0"))
                    .flex_none()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .line_height(px(14.))
                    .text_color(rgb(MUTED()))
                    .child(tr_static("试验版 V1.0")),
            )
            .into_any_element()
    }
}


pub(crate) mod dialogs;
mod mods;
mod overlays;
mod right;
mod sidebar;
mod topbar;