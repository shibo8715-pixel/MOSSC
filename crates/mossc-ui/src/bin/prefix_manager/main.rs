//! Prefix Manager（Rust 原生工具插件）
//!
//! 参考开源前缀管理插件的功能设计，以 Rust 重写：按类别给模组加/改前缀与序号，
//! 支持类别整块移动、定点插入、批量前缀、检查与一键规范化、预览确认与撤销。
//! 纯 Rust 实现：直接读写 MOSSC 档案目录的 `modlist.txt` 与模组目录，保持启用状态与分组符。
//!
//! 运行环境（由 MOSSC“执行插件”注入）：
//! - `MOSSC_MODS_DIR`：模组目录；`MOSSC_PROFILE_DIR`：当前档案目录（含 modlist.txt）
//! - `MOSSC_THEME` / `MOSSC_DARK`：沿用主程序当前主题配色（内置白底蓝/紫/红/绿、深色与外部主题包）
//! - `MOSSC_APP_ROOT` / `MOSSC_THEMES_DIR`：读取软件根 `themes/` 下的外部主题包
#![windows_subsystem = "windows"]
#![recursion_limit = "256"]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;


use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mossc_ui::m3;
use mossc_ui::theme::{glass, palette::*};

const DIGITS: usize = 2;
const STEP: u32 = 1;

use mossc_app::prefix_core::*;

// ═══════════════════════════ 界面状态 ═══════════════════════════

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sel {
    Block(usize),
    Item(usize, usize),
}

#[derive(Clone, Debug)]
struct PendingPlan {
    title: String,
    pairs: Vec<(String, String)>,
    order: Vec<String>,
    undo: bool,
}

struct PrefixApp {
    model: ProfileModel,
    blocks: Vec<Block>,
    tab: usize,
    selected: Option<Sel>,
    reletter: bool,
    renumber: bool,
    insert_anchor: Option<(usize, usize)>,
    insert_selected: HashSet<String>,
    prefix_selected: HashSet<String>,
    prefix_letter: char,
    prefix_start: u32,
    pending: Option<PendingPlan>,
    status: String,
    error: Option<String>,
    undo_file: PathBuf,
}

const NO_ANCHOR: usize = usize::MAX;

impl PrefixApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = window;
        let mods_dir = env_path("MOSSC_MODS_DIR").unwrap_or_default();
        let profile_dir = env_path("MOSSC_PROFILE_DIR").unwrap_or_default();
        let (model, error) = match ProfileModel::load(mods_dir.clone(), profile_dir.clone()) {
            Ok(m) => (m, None),
            Err(e) => (ProfileModel::empty(mods_dir, profile_dir), Some(e)),
        };
        let blocks = build_blocks(&model.current_order());
        let status = format!(
            "{} 个类别 / {} 个 Mod   |   档案目录：{}",
            blocks.len(),
            blocks.iter().map(|b| b.items.len()).sum::<usize>(),
            if model.profile_dir.as_os_str().is_empty() {
                "（未设置）".to_owned()
            } else {
                model.profile_dir.display().to_string()
            }
        );
        cx.notify();
        Self {
            model,
            blocks,
            tab: 0,
            selected: None,
            reletter: true,
            renumber: true,
            insert_anchor: None,
            insert_selected: HashSet::new(),
            prefix_selected: HashSet::new(),
            prefix_letter: 'C',
            prefix_start: 1,
            pending: None,
            status,
            error,
            undo_file: default_undo_path(),
        }
    }

    fn reload_model(&mut self, keep_blocks: bool) {
        match ProfileModel::load(self.model.mods_dir.clone(), self.model.profile_dir.clone()) {
            Ok(m) => {
                self.model = m;
                if !keep_blocks {
                    self.blocks = build_blocks(&self.model.current_order());
                }
                self.error = None;
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
        let names: HashSet<String> = self.model.current_order().into_iter().collect();
        self.insert_selected.retain(|n| names.contains(n));
        self.prefix_selected.retain(|n| names.contains(n));
        self.status = format!(
            "{} 个类别 / {} 个 Mod   |   档案目录：{}",
            self.blocks.len(),
            self.blocks.iter().map(|b| b.items.len()).sum::<usize>(),
            if self.model.profile_dir.as_os_str().is_empty() {
                "（未设置）".to_owned()
            } else {
                self.model.profile_dir.display().to_string()
            }
        );
    }

    fn move_selected(&mut self, delta: i32, extreme: Option<&str>) {
        let Some(sel) = self.selected else {
            self.error = Some("请先在列表中选中一行。".to_owned());
            return;
        };
        match sel {
            Sel::Block(i) => {
                let n = self.blocks.len();
                if n == 0 || i >= n {
                    return;
                }
                let ni = match extreme {
                    Some("top") => 0,
                    Some("bottom") => n - 1,
                    _ => (i as i32 + delta).clamp(0, n as i32 - 1) as usize,
                };
                if ni != i {
                    let b = self.blocks.remove(i);
                    self.blocks.insert(ni, b);
                    self.selected = Some(Sel::Block(ni));
                }
            }
            Sel::Item(i, j) => {
                let Some(block) = self.blocks.get_mut(i) else {
                    return;
                };
                let n = block.items.len();
                if n == 0 || j >= n {
                    return;
                }
                let nj = match extreme {
                    Some("top") => 0,
                    Some("bottom") => n - 1,
                    _ => (j as i32 + delta).clamp(0, n as i32 - 1) as usize,
                };
                if nj != j {
                    let e = block.items.remove(j);
                    block.items.insert(nj, e);
                    self.selected = Some(Sel::Item(i, nj));
                }
            }
        }
        self.error = None;
    }

    fn set_pending(
        &mut self,
        title: &str,
        pairs: Vec<(String, String)>,
        order: Vec<String>,
        undo: bool,
    ) {
        let before = self.model.current_order();
        if !plan_changes(&pairs, &order, &before) {
            self.error = Some("没有需要修改的内容。".to_owned());
            self.pending = None;
            return;
        }
        self.error = None;
        self.pending = Some(PendingPlan {
            title: title.to_owned(),
            pairs,
            order,
            undo,
        });
    }

    fn prepare_order_plan(&mut self) {
        match compute_plan(&self.blocks, self.reletter, self.renumber) {
            Ok((pairs, order)) => self.set_pending("类别重排预览", pairs, order, true),
            Err(e) => self.error = Some(e),
        }
    }

    fn prepare_insert(&mut self) {
        let Some((bi, j)) = self.insert_anchor else {
            self.error = Some("请先选择插入位置。".to_owned());
            return;
        };
        if self.insert_selected.is_empty() {
            self.error = Some("请先选择要插入的 Mod。".to_owned());
            return;
        }
        let mut blocks = build_blocks(&self.model.current_order());
        if bi >= blocks.len() {
            self.error = Some("插入位置已失效，请重新选择。".to_owned());
            return;
        }
        let anchor = if j != NO_ANCHOR && j < blocks[bi].items.len() {
            Some(blocks[bi].items[j].name.clone())
        } else {
            None
        };
        let sel_set: HashSet<String> = self.insert_selected.clone();
        let picked: Vec<String> = self
            .model
            .current_order()
            .into_iter()
            .filter(|n| sel_set.contains(n) && !is_separator_name(n))
            .collect();
        for b in &mut blocks {
            b.items.retain(|e| !sel_set.contains(&e.name));
        }
        let pos = if let Some(anchor_name) = anchor {
            blocks[bi]
                .items
                .iter()
                .position(|e| e.name == anchor_name)
                .map(|k| k + 1)
                .unwrap_or(0)
        } else {
            0
        };
        let parsed: Vec<Entry> = picked.iter().map(|n| parse_entry(n)).collect();
        for (k, e) in parsed.into_iter().enumerate() {
            blocks[bi].items.insert(pos + k, e);
        }
        match compute_plan(&blocks, false, true) {
            Ok((pairs, order)) => self.set_pending("插入预览", pairs, order, true),
            Err(e) => self.error = Some(e),
        }
    }

    fn prepare_prefix(&mut self) {
        if self.prefix_selected.is_empty() {
            self.error = Some("请先选择要改前缀的 Mod。".to_owned());
            return;
        }
        let order_now = self.model.current_order();
        let picked: Vec<String> = order_now
            .iter()
            .filter(|n| self.prefix_selected.contains(*n) && !is_separator_name(n))
            .cloned()
            .collect();
        if picked.is_empty() {
            self.error = Some("请先选择要改前缀的 Mod。".to_owned());
            return;
        }
        let letter = self.prefix_letter;
        let start = self.prefix_start;
        let mut pairs = Vec::new();
        let mut mapping: HashMap<String, String> = HashMap::new();
        for (k, name) in picked.iter().enumerate() {
            let base = parse_entry(name).base;
            let num = start + (k as u32) * STEP;
            let new_name = format!("{letter}{num:0width$}-{base}", width = DIGITS);
            pairs.push((name.clone(), new_name.clone()));
            mapping.insert(name.clone(), new_name);
        }
        let order_new: Vec<String> = order_now
            .iter()
            .map(|n| mapping.get(n).cloned().unwrap_or_else(|| n.clone()))
            .collect();
        self.set_pending("批量前缀预览", pairs, order_new, true);
    }

    fn prepare_fix(&mut self) {
        match compute_plan(&self.blocks, false, true) {
            Ok((pairs, order)) => self.set_pending("规范化预览", pairs, order, true),
            Err(e) => self.error = Some(e),
        }
    }

    fn confirm_pending(&mut self) {
        let Some(p) = self.pending.take() else {
            return;
        };
        match apply_plan_on_disk(
            &mut self.model,
            p.pairs,
            p.order,
            p.undo,
            &self.undo_file,
        ) {
            Ok(msg) => {
                self.blocks = build_blocks(&self.model.current_order());
                self.error = None;
                self.status = format!("{msg}   |   档案目录：{}", self.model.profile_dir.display());
                self.selected = None;
                self.insert_anchor = None;
            }
            Err(e) => {
                self.reload_model(false);
                self.error = Some(e);
            }
        }
    }

    fn undo_last(&mut self) {
        match undo_last_on_disk(&mut self.model, &self.undo_file) {
            Ok(msg) => {
                self.blocks = build_blocks(&self.model.current_order());
                self.error = None;
                self.status = format!("{msg}   |   档案目录：{}", self.model.profile_dir.display());
                self.selected = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn toggle_set(set: &mut HashSet<String>, name: &str) {
        if !set.remove(name) {
            set.insert(name.to_owned());
        }
    }

}

mod tabs;
mod widgets;

impl Render for PrefixApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titlebar = div()
            .w_full()
            .h(px(46.))
            .flex_none()
            .child(
                TitleBar::new()
                    .window_controls(true)
                    .h(px(46.))
                    .w_full()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(glass(SURFACE(), 0xA6), 0.),
                        linear_color_stop(glass(PANE(), 0x66), 1.),
                    ))
                    .border_color(glass(GLASS_HI(), 0x8C))
                    .text_color(rgb(TEXT()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(14.))
                            .child(
                                div()
                                    .size(px(28.))
                                    .rounded(px(8.))
                                    .bg(rgb(ACCENT_COLOR()))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Puzzle)
                                            .w(px(16.))
                                            .h(px(16.))
                                            .text_color(rgb(ON_PRIMARY())),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .child("Mod 前缀管理器"),
                            )
                            .child(
                                div()
                                    .px(px(8.))
                                    .h(px(20.))
                                    .rounded(px(10.))
                                    .bg(rgb(CYAN_BG()))
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .font_medium()
                                    .text_color(rgb(ACCENT_COLOR()))
                                    .child("Prefix Manager · Rust"),
                            ),
                    ),
            );

        let tabbar = div()
            .flex_none()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(self.tab_button(0, "① 类别顺序", cx))
            .child(self.tab_button(1, "② 插入到指定位置", cx))
            .child(self.tab_button(2, "③ 批量加/改前缀", cx))
            .child(self.tab_button(3, "④ 检查与修复", cx))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(MUTED()))
                    .child("Prefix Manager 2.1 · Rust 改造版"),
            );

        let body = if self.error.as_deref().is_some_and(|_| {
            self.model.entries_display.is_empty() && self.model.profile_dir.as_os_str().is_empty()
        }) {
            let err = self.error.clone().unwrap_or_default();
            div()
                .flex_1()
                .min_h_0()
                .p(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .w(px(42.))
                        .h(px(42.))
                        .text_color(rgb(DANGER())),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .font_semibold()
                        .text_color(rgb(TEXT()))
                        .child("无法读取当前档案"),
                )
                .child(
                    div()
                        .max_w(px(560.))
                        .text_size(px(12.5))
                        .line_height(px(20.))
                        .text_color(rgb(MUTED()))
                        .whitespace_normal()
                        .child(err),
                )
                .into_any_element()
        } else {
            match self.tab {
                0 => self.render_order_tab(cx),
                1 => self.render_insert_tab(cx),
                2 => self.render_prefix_tab(cx),
                _ => self.render_check_tab(cx),
            }
        };

        let banner = self.error.as_ref().map(|e| {
            div()
                .mx(px(14.))
                .mb(px(4.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(glass(DANGER(), 0x66))
                .bg(rgb(DANGER_CONTAINER()))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Icon::new(IconName::CircleAlert)
                        .w(px(15.))
                        .h(px(15.))
                        .text_color(rgb(DANGER())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(rgb(DANGER()))
                        .whitespace_normal()
                        .child(e.clone()),
                )
              .into_any_element()
        });

        let footer = div()
            .flex_none()
            .h(px(52.))
            .px(px(14.))
            .border_t_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(SURFACE(), 0xB8))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(rgb(MUTED()))
                    .child(self.status.clone()),
            )
            .child(self.action_button(
                "pm-undo",
                "↩ 撤销上次操作",
                false,
                false,
                false,
                cx,
                |this, _| this.undo_last(),
            ))
            .child(self.action_button(
                "pm-close",
                "关闭",
                false,
                true,
                false,
                cx,
                |_this, cx| cx.quit(),
            ));

        let overlay = self.render_pending_overlay(cx);

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PANE()))
            .text_color(rgb(TEXT()))
            .child(titlebar)
            .child(tabbar)
            .when(banner.is_some(), |d| d.child(banner.unwrap_or_else(|| div().into_any_element())))
            .child(body)
            .child(footer)
            .when(overlay.is_some(), |d| d.child(overlay.unwrap_or_else(|| div().into_any_element())))
    }
}

fn main() {
    let theme_name = std::env::var("MOSSC_THEME").unwrap_or_else(|_| "blue".to_owned());
    let theme_root = env_path("MOSSC_APP_ROOT").or_else(|| {
        env_path("MOSSC_THEMES_DIR").and_then(|dir| dir.parent().map(std::path::Path::to_path_buf))
    });
    let theme_packages = theme_root
        .as_deref()
        .map(mossc_app::extensions::load_themes)
        .unwrap_or_default();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            mossc_ui::init(cx);
            let dark = mossc_ui::theme::apply_theme_selection(&theme_name, &theme_packages);
            mossc_ui::theme::sync_gpui_theme(cx, dark);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1000.), px(780.)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("Mod 前缀管理器 (Prefix Manager)".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                app_owns_titlebar_drag: true,
                window_min_size: Some(size(px(880.), px(640.))),
                window_background: WindowBackgroundAppearance::Blurred,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| PrefixApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

