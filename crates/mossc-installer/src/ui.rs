//! 七页安装向导界面（复用主程序 GPUI Kit 冰蓝亚克力主题）。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mossc_app::{AgentChoice, AgentKind};
use mossc_ui::m3;
use mossc_ui::theme::{glass, palette::*};

use crate::i18n::t;
use crate::trfmt;

use crate::install::{
    default_data_dir, default_install_dir, detect_existing_data_root_near, detect_game_candidates,
    expand_user_path, hidden_command, is_existing_data_root, resolve_data_dir, resolve_install_dir,
    validate_data_dir, validate_game_path, validate_install_dir, GameCandidate, InstallRequest,
    InstallSummary, NEXUS_API_PAGE, PRODUCT_NAME, PRODUCT_VERSION,
};
use crate::payload;

fn step_titles() -> [&'static str; 7] {
    [
        t("协议"),
        t("特色"),
        t("游戏"),
        t("位置"),
        t("Agent"),
        t("N 网"),
        t("完成"),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickTarget {
    Game,
    Install,
    Data,
}

struct FolderPicker {
    target: PickTarget,
    cwd: PathBuf,
    entries: Vec<PathBuf>,
    places: Vec<(String, PathBuf)>,
    error: Option<String>,
}

struct InstallProgress {
    fraction: f32,
    message: String,
    result: Option<Result<InstallSummary, String>>,
}

enum Phase {
    Editing,
    Installing(Arc<Mutex<InstallProgress>>),
    Done(Result<InstallSummary, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NexusTest {
    Idle,
    Testing,
    Ok,
    Failed,
}

pub struct SetupApp {
    step: usize,
    phase: Phase,
    accepted_license: bool,
    game_input: Entity<InputState>,
    game_candidates: Vec<GameCandidate>,
    game_scanning: bool,
    game_root: Option<PathBuf>,
    game_error: Option<String>,
    install_input: Entity<InputState>,
    install_error: Option<String>,
    data_input: Entity<InputState>,
    data_error: Option<String>,
    /// 安装位置变化时自动跟随的默认数据目录（`<安装根>\data`）；
    /// 用户手动修改数据目录后不再覆盖其选择。
    auto_data_path: String,
    existing_data: bool,
    agent_candidates: Vec<AgentChoice>,
    agent_scanning: bool,
    selected_agent: Option<String>,
    nexus_user_input: Entity<InputState>,
    nexus_key_input: Entity<InputState>,
    nexus_test: NexusTest,
    nexus_hint: Option<String>,
    create_shortcuts: bool,
    launch_after: bool,
    picker: Option<FolderPicker>,
    done_error: Option<String>,
}

impl SetupApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder_game =
            t("例如 D:\\SteamLibrary\\steamapps\\common\\Skyrim Special Edition\\SkyrimSE.exe");
        let game_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(placeholder_game)
        });
        let candidates: Vec<GameCandidate> = Vec::new();
        let game_root = None;

        let default_install =
            resolve_install_dir(&default_install_dir().to_string_lossy().to_string());
        let install_value = default_install.to_string_lossy().to_string();
        let install_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择软件安装文件夹"))
                .default_value(install_value)
        });

        // 安装版默认数据落在 <软件安装根>/data，可自由改选其他独立数据文件夹。
        let default_data = default_install.join("data");
        let auto_data_path = default_data.to_string_lossy().to_string();
        let data_value = auto_data_path.clone();
        let data_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择集中保存模组、档案与下载的数据文件夹"))
                .default_value(data_value)
        });
        let existing_data = is_existing_data_root(&default_data);

        let nexus_user_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("Nexus Mods 用户名（可跳过）"))
        });
        let nexus_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("Personal API Key（默认隐藏，可跳过）"))
                .masked(true)
        });

        let agent_candidates = Vec::new();

        let mut this = Self {
            step: 0,
            phase: Phase::Editing,
            accepted_license: false,
            game_input,
            game_candidates: candidates,
            game_scanning: true,
            game_root,
            game_error: None,
            install_input,
            install_error: None,
            data_input,
            data_error: None,
            auto_data_path,
            existing_data,
            agent_candidates,
            agent_scanning: true,
            selected_agent: None,
            nexus_user_input,
            nexus_key_input,
            nexus_test: NexusTest::Idle,
            nexus_hint: None,
            create_shortcuts: true,
            launch_after: true,
            picker: None,
            done_error: None,
        };
        // 游戏与 Agent 扫描放到后台线程，主界面立即显示且不弹出控制台窗口。
        this.start_game_scan(window, cx);
        this.start_agent_scan(window, cx);
        this
    }

    fn start_game_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.game_scanning = true;
        let slot: Arc<Mutex<Option<Vec<GameCandidate>>>> = Arc::new(Mutex::new(None));
        let slot_thread = slot.clone();
        let spawned = std::thread::Builder::new()
            .name("mossc-game-scan".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(detect_game_candidates).unwrap_or_default();
                if let Ok(mut g) = slot_thread.lock() {
                    *g = Some(result);
                }
            });
        if spawned.is_err() {
            self.game_scanning = false;
            return;
        }
        let default_data_raw = self.auto_data_path.clone();
        let weak = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let done = slot.lock().ok().and_then(|g| g.clone());
                let Some(candidates) = done else {
                    continue;
                };
                let update = weak.update_in(cx, |this, window, cx| {
                    this.game_scanning = false;
                    this.game_candidates = candidates;
                    if this.game_root.is_none()
                        && this.game_input.read(cx).value().trim().is_empty()
                    {
                        if let Some(first) = this.game_candidates.first().cloned() {
                            let value = first.exe.to_string_lossy().to_string();
                            this.game_root = Some(first.root.clone());
                            this.game_error = None;
                            this.game_input
                                .update(cx, |s, cx| s.set_value(value, window, cx));
                            if !this.existing_data
                                && this.data_input.read(cx).value().trim() == default_data_raw.trim()
                            {
                                if let Some(data_root) = detect_existing_data_root_near(&first.root)
                                {
                                    let value = data_root.to_string_lossy().to_string();
                                    this.data_input
                                        .update(cx, |s, cx| s.set_value(value, window, cx));
                                    this.existing_data = true;
                                    this.data_error = None;
                                }
                            }
                        }
                    }
                    cx.notify();
                });
                if update.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_agent_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_scanning = true;
        let root = default_data_dir();
        let slot: Arc<Mutex<Option<Vec<AgentChoice>>>> = Arc::new(Mutex::new(None));
        let slot_thread = slot.clone();
        let spawned = std::thread::Builder::new()
            .name("mossc-agent-scan".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    mossc_app::agent_discovery::discover_agent_choices(&root)
                })
                .unwrap_or_default();
                if let Ok(mut g) = slot_thread.lock() {
                    *g = Some(result);
                }
            });
        if spawned.is_err() {
            self.agent_scanning = false;
            return;
        }
        let weak = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let done = slot.lock().ok().and_then(|g| g.clone());
                let Some(candidates) = done else {
                    continue;
                };
                let update = weak.update_in(cx, |this, _, cx| {
                    this.agent_scanning = false;
                    this.agent_candidates = candidates;
                    cx.notify();
                });
                if update.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn is_editing(&self) -> bool {
        matches!(self.phase, Phase::Editing)
    }

    fn action_button<F>(
        &self,
        id: ElementId,
        label: impl Into<String>,
        primary: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        action: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        self.action_button_with(id, label, primary, disabled, cx, move |this, _window, cx| {
            action(this, cx);
        })
    }

    fn action_button_window<F>(
        &self,
        id: ElementId,
        label: impl Into<String>,
        primary: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        action: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        self.action_button_with(id, label, primary, disabled, cx, action)
    }

    fn action_button_with<F>(
        &self,
        id: ElementId,
        label: impl Into<String>,
        primary: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        action: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let listener = cx.listener(move |this, _, window, cx| {
            action(this, window, cx);
            cx.notify();
        });
        let mut d = div()
            .id(id)
            .h(px(34.))
            .px(px(16.))
            .rounded(px(10.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .text_size(px(13.))
            .font_medium();
        if primary {
            d = d
                .bg(rgb(ACCENT_COLOR()))
                .border_color(rgb(ACCENT_COLOR()))
                .text_color(rgb(ON_PRIMARY()))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(ACCENT_HOVER())))
                        .active(|s| s.bg(rgb(ACCENT_ACTIVE())))
                        .on_click(listener)
                });
        } else {
            d = d
                .bg(glass(PANEL(), 0xDD))
                .border_color(rgb(BORDER()))
                .text_color(rgb(TEXT()))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER())))
                        .active(|s| s.bg(rgb(SELECT_BG())))
                        .on_click(listener)
                });
        }
        if disabled {
            d = d.opacity(0.45);
        }
        d.child(label.into()).into_any_element()
    }

    fn check_row<F>(
        &self,
        id: ElementId,
        label: impl Into<String>,
        checked: bool,
        cx: &mut Context<Self>,
        toggle: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self) + 'static,
    {
        let listener = cx.listener(move |this, _, _window, cx| {
            toggle(this);
            cx.notify();
        });
        div()
            .id(id)
            .px(px(8.))
            .py(px(5.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(9.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER())))
            .on_click(listener)
            .child(Self::check_mark(checked))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(TEXT()))
                    .child(label.into()),
            )
            .into_any_element()
    }

    fn check_mark(checked: bool) -> AnyElement {
        div()
            .size(px(17.))
            .flex_none()
            .rounded(px(5.))
            .border_1()
            .when(checked, |d| {
                d.bg(rgb(ACCENT_COLOR())).border_color(rgb(ACCENT_COLOR()))
            })
            .when(!checked, |d| {
                d.bg(glass(PANEL(), 0xE0)).border_color(rgb(OUTLINE()))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(ON_PRIMARY()))
                    .child(if checked { "✓" } else { "" }),
            )
            .into_any_element()
    }

    fn badge(text: impl Into<String>, accent: bool) -> AnyElement {
        div()
            .px(px(8.))
            .h(px(20.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .when(accent, |d| {
                d.bg(rgb(CYAN_BG())).text_color(rgb(ACCENT_COLOR()))
            })
            .when(!accent, |d| {
                d.bg(glass(SURFACE_LOW(), 0xE0))
                    .text_color(rgb(MUTED()))
            })
            .text_size(px(10.5))
            .font_medium()
            .child(text.into())
            .into_any_element()
    }

    fn page_header(icon: IconName, title: &str, subtitle: &str) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(px(12.))
                    .bg(rgb(ACCENT_COLOR()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(icon)
                            .w(px(21.))
                            .h(px(21.))
                            .text_color(rgb(ON_PRIMARY())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(subtitle.to_owned()),
                    ),
            )
            .into_any_element()
    }

    fn info_box(text: &str, accent: bool) -> AnyElement {
        div()
            .w_full()
            .px(px(12.))
            .py(px(9.))
            .rounded(px(10.))
            .border_1()
            .when(accent, |d| {
                d.bg(glass(CYAN_BG(), 0xCC))
                    .border_color(glass(ACCENT_COLOR(), 0x55))
            })
            .when(!accent, |d| {
                d.bg(glass(SURFACE_LOW(), 0xCC))
                    .border_color(rgb(BORDER_SOFT()))
            })
            .text_size(px(12.))
            .line_height(px(19.))
            .text_color(rgb(if accent { ON_TINT() } else { MUTED() }))
            .whitespace_normal()
            .child(text.to_owned())
            .into_any_element()
    }

    fn labeled_input(label: &'static str, input: &Entity<InputState>, hint: Option<&str>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w_full()
            .child(
                div()
                    .text_size(px(12.))
                    .font_medium()
                    .text_color(rgb(TEXT()))
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .child(Input::new(input).aria_label(label)),
            )
            .when(hint.is_some(), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED()))
                        .child(hint.unwrap_or("").to_owned()),
                )
            })
            .into_any_element()
    }

    fn go_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_editing() {
            return;
        }
        match self.step {
            0 => {
                if self.accepted_license {
                    self.step = 1;
                }
            }
            1 => self.step = 2,
            2 => {
                let raw = self.game_input.read(cx).value().to_string();
                match validate_game_path(&raw) {
                    Ok((exe, root)) => {
                        self.game_error = None;
                        self.game_root = Some(root);
                        let value = exe.to_string_lossy().to_string();
                        self.game_input
                            .update(cx, |s, cx| s.set_value(value, window, cx));
                        self.step = 3;
                        let data_raw = self.data_input.read(cx).value().to_string();
                        let data_path = expand_user_path(&data_raw);
                        self.existing_data = is_existing_data_root(&data_path);
                    }
                    Err(e) => self.game_error = Some(e),
                }
            }
            3 => {
                let Some(game_root) = self.game_root.clone() else {
                    self.step = 2;
                    self.game_error = Some(t("请先选择有效的游戏路径。").to_owned());
                    return;
                };
                let install_raw = self.install_input.read(cx).value().to_string();
                let install_dir = match validate_install_dir(&install_raw, &game_root) {
                    Ok(v) => v,
                    Err(e) => {
                        self.install_error = Some(e);
                        return;
                    }
                };
                let data_raw = self.data_input.read(cx).value().to_string();
                let new_auto_data = install_dir.join("data");
                let new_auto_raw = new_auto_data.to_string_lossy().to_string();
                let data_candidate = if data_raw.trim().is_empty()
                    || data_raw.trim().eq_ignore_ascii_case(self.auto_data_path.trim())
                {
                    new_auto_raw.clone()
                } else {
                    data_raw
                };
                match validate_data_dir(&data_candidate, &install_dir, &game_root) {
                    Ok(path) => {
                        self.install_error = None;
                        self.data_error = None;
                        self.existing_data = is_existing_data_root(&path);
                        let install_value = install_dir.to_string_lossy().to_string();
                        self.install_input
                            .update(cx, |s, cx| s.set_value(install_value, window, cx));
                        let value = path.to_string_lossy().to_string();
                        self.data_input
                            .update(cx, |s, cx| s.set_value(value, window, cx));
                        self.auto_data_path = new_auto_raw;
                        self.step = 4;
                    }
                    Err(e) => self.data_error = Some(e),
                }
            }
            4 => self.step = 5,
            5 => self.step = 6,
            6 => self.start_install(window, cx),
            _ => {}
        }
    }

    fn go_back(&mut self) {
        if self.is_editing() && self.step > 0 {
            self.step -= 1;
        }
    }

    fn start_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let game_raw = self.game_input.read(cx).value().to_string();
        let (_, game_root) = match validate_game_path(&game_raw) {
            Ok(v) => v,
            Err(e) => {
                self.game_error = Some(e);
                self.step = 2;
                return;
            }
        };
        let install_raw = self.install_input.read(cx).value().to_string();
        let install_dir = match validate_install_dir(&install_raw, &game_root) {
            Ok(v) => v,
            Err(e) => {
                self.install_error = Some(e);
                self.step = 3;
                return;
            }
        };
        let data_raw = self.data_input.read(cx).value().to_string();
        let data_dir = match validate_data_dir(&data_raw, &install_dir, &game_root) {
            Ok(v) => v,
            Err(e) => {
                self.data_error = Some(e);
                self.step = 3;
                return;
            }
        };
        self.install_error = None;
        self.data_error = None;
        self.game_root = Some(game_root.clone());
        self.existing_data = is_existing_data_root(&data_dir);
        let request = InstallRequest {
            install_dir,
            data_dir,
            game_dir: game_root,
            preferred_agent: self.selected_agent.clone().unwrap_or_default(),
            nexus_username: self.nexus_user_input.read(cx).value().trim().to_owned(),
            nexus_api_key: self.nexus_key_input.read(cx).value().trim().to_owned(),
            create_shortcuts: self.create_shortcuts,
        };
        let progress = Arc::new(Mutex::new(InstallProgress {
            fraction: 0.0,
            message: t("正在准备安装…").to_owned(),
            result: None,
        }));
        self.phase = Phase::Installing(progress.clone());
        self.step = 6;
        let weak = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let p_thread = progress.clone();
            std::thread::Builder::new()
                .name("mossc-install-worker".into())
                .spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let exe_path = env::current_exe()
                            .map_err(|e| trfmt!("无法定位安装程序自身：{}", e))?;
                        set_progress(&p_thread, 0.02, t("正在读取内嵌安装包…"));
                        let entries = payload::read_payload_from_file(&exe_path)?;
                        crate::install::install_all(
                            &request,
                            &entries,
                            &mut |fraction, message| {
                                set_progress(&p_thread, fraction, message);
                            },
                        )
                    }));
                    let result = outcome
                        .unwrap_or_else(|_| Err(t("安装过程发生意外错误，请重试。").to_owned()));
                    if let Ok(mut g) = p_thread.lock() {
                        g.fraction = 1.0;
                        g.message = if result.is_ok() {
                            t("安装完成").to_owned()
                        } else {
                            t("安装失败").to_owned()
                        };
                        g.result = Some(result);
                    }
                })
                .ok();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let snapshot = {
                    let Ok(g) = progress.lock() else {
                        break;
                    };
                    (g.fraction, g.message.clone(), g.result.clone())
                };
                let finished = snapshot.2.is_some();
                let update = weak.update_in(cx, |this, _, cx| {
                    if let Some(result) = snapshot.2.clone() {
                        this.phase = Phase::Done(result);
                    } else if let Phase::Installing(p) = &this.phase {
                        if let Ok(mut g) = p.lock() {
                            g.fraction = snapshot.0;
                            g.message = snapshot.1.clone();
                        }
                    }
                    cx.notify();
                });
                if update.is_err() || finished {
                    break;
                }
            }
        })
        .detach();
    }

    fn complete_done(&mut self, cx: &mut Context<Self>) {
        let Phase::Done(Ok(summary)) = &self.phase else {
            return;
        };
        if self.launch_after {
            let exe = summary.install_dir.join("mossc-ui.exe");
            match Command::new(&exe).current_dir(&summary.install_dir).spawn() {
                Ok(_) => cx.quit(),
                Err(e) => {
                    self.done_error = Some(trfmt!("启动 MOSSC 失败：{}。可手动运行安装目录中的 mossc-ui.exe。", e));
                }
            }
        } else {
            cx.quit();
        }
    }

    fn start_nexus_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nexus_test == NexusTest::Testing {
            return;
        }
        let key = self.nexus_key_input.read(cx).value().trim().to_owned();
        if key.is_empty() {
            self.nexus_test = NexusTest::Failed;
            self.nexus_hint = Some(t("请先填写 API Key，再测试连接。").into());
            return;
        }
        self.nexus_test = NexusTest::Testing;
        self.nexus_hint = Some(t("正在连接 N 网验证 API Key…").into());
        let slot = Arc::new(Mutex::new(None::<bool>));
        let weak = cx.entity().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let slot_thread = slot.clone();
            std::thread::spawn(move || {
                let ok = mossc_app::download::check_nexus_api_connection(&key).is_ok();
                if let Ok(mut g) = slot_thread.lock() {
                    *g = Some(ok);
                }
            });
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let done = slot.lock().ok().and_then(|g| *g);
                if let Some(ok) = done {
                    let _ = weak.update_in(cx, |this, _, cx| {
                        this.nexus_test = if ok {
                            NexusTest::Ok
                        } else {
                            NexusTest::Failed
                        };
                        this.nexus_hint = Some(
                            if ok {
                                t("验证通过：API Key 有效。")
                            } else {
                                t("验证失败：请检查 API Key 或网络连接。")
                            }
                            .into(),
                        );
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn open_picker(&mut self, target: PickTarget, cx: &mut Context<Self>) {
        let raw = match target {
            PickTarget::Game => self.game_input.read(cx).value().to_string(),
            PickTarget::Install => self.install_input.read(cx).value().to_string(),
            PickTarget::Data => self.data_input.read(cx).value().to_string(),
        };
        let fallback = match target {
            PickTarget::Game => default_data_dir(),
            PickTarget::Install => default_install_dir(),
            PickTarget::Data => default_data_dir(),
        };
        let mut cwd = expand_user_path(&raw);
        if matches!(target, PickTarget::Install | PickTarget::Data) {
            // 输入框保存的是独立根目录，浏览时从它的上级位置开始，方便像资源管理器一样挑选位置。
            let resolved = match target {
                PickTarget::Install => resolve_install_dir(&raw),
                PickTarget::Data => resolve_data_dir(&raw),
                PickTarget::Game => cwd.clone(),
            };
            if let Some(parent) = resolved.parent() {
                if parent.is_dir() {
                    cwd = parent.to_path_buf();
                }
            }
        } else if cwd.is_file() {
            if let Some(parent) = cwd.parent() {
                cwd = parent.to_path_buf();
            }
        }
        while !cwd.is_dir() {
            if !cwd.pop() {
                cwd = fallback.clone();
                break;
            }
        }
        if !cwd.is_dir() {
            cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"));
        }
        self.picker = Some(FolderPicker {
            target,
            cwd,
            entries: Vec::new(),
            places: quick_places(),
            error: None,
        });
        self.refresh_picker();
    }

    fn refresh_picker(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        picker.error = None;
        match fs::read_dir(&picker.cwd) {
            Ok(rd) => {
                let mut dirs: Vec<PathBuf> = rd
                    .flatten()
                    .filter_map(|e| {
                        e.file_type()
                            .ok()
                            .filter(|t| t.is_dir())
                            .map(|_| e.path())
                    })
                    .collect();
                dirs.sort_by(|a, b| {
                    a.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .cmp(
                            &b.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_lowercase(),
                        )
                });
                dirs.truncate(300);
                picker.entries = dirs;
            }
            Err(e) => {
                picker.entries.clear();
                picker.error = Some(trfmt!("无法读取该文件夹：{}", e));
            }
        }
    }

    fn choose_picker_dir(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.picker.as_ref().map(|p| p.target) else {
            return;
        };
        let value = path.to_string_lossy().to_string();
        match target {
            PickTarget::Game => {
                self.game_root = None;
                self.game_error = None;
                self.game_input
                    .update(cx, |s, cx| s.set_value(value, window, cx));
            }
            PickTarget::Install => {
                let resolved = resolve_install_dir(&value);
                self.install_error = None;
                self.install_input.update(cx, |s, cx| {
                    s.set_value(resolved.to_string_lossy().to_string(), window, cx)
                });
            }
            PickTarget::Data => {
                let resolved = resolve_data_dir(&value);
                self.data_error = None;
                self.existing_data = is_existing_data_root(&resolved);
                self.data_input.update(cx, |s, cx| {
                    s.set_value(resolved.to_string_lossy().to_string(), window, cx)
                });
            }
        }
        self.picker = None;
    }

    fn render_step_rail(&self) -> AnyElement {
        let mut rail = div()
            .flex_none()
            .w_full()
            .px(px(24.))
            .py(px(10.))
            .flex()
            .items_center()
            .gap(px(4.))
            .border_b_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(SURFACE(), 0x80));
        for (i, title) in step_titles().iter().enumerate() {
            let active = i == self.step;
            let done = i < self.step;
            if i > 0 {
                rail = rail.child(
                    div()
                        .flex_1()
                        .h(px(1.))
                        .min_w(px(6.))
                        .bg(if done {
                            glass(ACCENT_COLOR(), 0x88)
                        } else {
                            glass(BORDER(), 0x88)
                        }),
                );
            }
            let circle_bg = if active {
                rgb(ACCENT_COLOR())
            } else if done {
                rgb(SELECT_STRONG())
            } else {
                rgb(SURFACE_LOW())
            };
            let circle_fg = if active {
                rgb(ON_PRIMARY())
            } else if done {
                rgb(ACCENT_COLOR())
            } else {
                rgb(MUTED())
            };
            rail = rail.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(22.))
                            .rounded(px(11.))
                            .bg(circle_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(circle_fg)
                            .child(if done { "✓".to_owned() } else { (i + 1).to_string() }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_medium()
                            .text_color(if active {
                                rgb(TEXT())
                            } else {
                                rgb(MUTED())
                            })
                            .child(*title),
                    ),
            );
        }
        rail.into_any_element()
    }

    fn render_license_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = crate::i18n::license_page_text();
        let card = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(BORDER()))
            .bg(glass(PANEL(), 0xE8))
            .p(px(18.))
            .overflow_y_scrollbar()
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(22.))
                    .text_color(rgb(TEXT()))
                    .whitespace_normal()
                    .child(text),
            );
        let check = self.check_row(
            ElementId::Name("setup-accept-license".into()),
            t("我已阅读并同意 GPL-3.0-or-later 开源许可、本人声明与上述安全声明"),
            self.accepted_license,
            cx,
            |this| this.accepted_license = !this.accepted_license,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .flex_1()
            .min_h_0()
            .child(Self::page_header(
                IconName::ShieldCheck,
                t("开源协议与安全声明"),
                t("以下条款与软件内“声明”同步；请先阅读并勾选同意后才能继续安装。"),
            ))
            .child(card)
            .child(check)
            .into_any_element()
    }

    fn render_features_page(&self) -> AnyElement {
        let features: [(&str, &str, &str, &str, IconName); 8] = [
            (
                t("Rust 全栈内核"),
                t("核心数据层、应用服务、原生 ZIP / 7z 解压、虚拟文件系统桥接与 CLI 全部使用 Rust 编写：无 GC、低内存占用、原子写盘并支持完全离线构建，模组扫描、冲突索引与插件解析稳定高效。"),
                t("无 GC · 原生 ZIP / 7z · 离线构建"),
                t("全 Rust 架构"),
                IconName::Cpu,
            ),
            (
                t("GPUI 原生界面"),
                t("基于 GPU 加速的 GPUI Kit 1.1 自绘界面，冰蓝亚克力视觉、统一主题与语言包，自定义下拉、弹窗与列表控件保持一致的交互体验；原生 GPU 绘制，滚动与窗口重绘顺滑流畅。"),
                t("高 DPI · 自绘控件 · 统一主题"),
                t("原生 GPU 绘制"),
                IconName::Palette,
            ),
            (
                t("集中式数据与多实例"),
                t("mods、profiles、overwrite、downloads、cache 全部集中在一个数据根；支持多实例与配置档案、MO2 数据导入、存档备份与回收站卸载；管理器日志位于软件安装根目录，备份迁移只搬一个文件夹。"),
                t("集中数据根 · MO2 导入 · 多档案"),
                t("集中式数据管理"),
                IconName::Boxes,
            ),
            (
                t("Parallel USVFS 核心"),
                t("虚拟文件系统核心采用 Parallel USVFS 1.1.0 Portable：上游预构建原件保持不变，兼容补丁在运行期独立加载；启动时一次性并行合并基础映射并增量追加自定义输出，退出后游戏目录依旧干净。"),
                t("Parallel USVFS · 原件不改 · 增量映射"),
                t("核心 VFS"),
                IconName::ShieldCheck,
            ),
            (
                t("外部 Agent 高速接入"),
                t("通道默认关闭；只有你在界面手动连接外部 Agent 后，才会开启仅监听 127.0.0.1 的全量接管通道：提供状态与全量快照、诊断日志、完整业务命令、批量执行与受控文件操作，可用于高速排序、批量启停、故障排查以及创建模组/插件文件。"),
                t("手动开启 · 全量接管 · 批量命令"),
                t("外部 Agent 通道"),
                IconName::Sparkles,
            ),
            (
                t("模组与安装工具链"),
                t("支持 BSA / ZIP / 7z（系统 RAR）封装包、FOMOD 向导、延迟解压预览、智能内容根识别、冲突检测与同名替换；模组/插件联动排序、分组符、存档备份、N 网下载与 GraphQL 批量更新检查全部集成。"),
                t("ZIP / 7z / RAR · FOMOD · 联动排序"),
                t("完整工具链"),
                IconName::Puzzle,
            ),
            (
                t("外部扩展与工具"),
                t("安装根保留 themes（主题）、languages（语言包）、plugins（工具插件）三个外部目录，可与软件本体独立放置与切换；另提供可视化前缀管理器、诊断 CLI 与只读状态检查，满足进阶自定义与自动化需求。"),
                t("主题 · 语言包 · 插件 · CLI"),
                t("开放扩展"),
                IconName::Settings,
            ),
            (
                t("安全与数据保护"),
                t("不改动游戏目录与 Parallel USVFS 上游原件；N 网用户名与 API Key 只保存在本机 settings.toml，不写入日志；卸载模组移入 Windows 回收站，已有数据只沿用不覆盖，卸载程序保留你的模组、档案与存档。"),
                t("本机凭据 · 回收站卸载 · 卸载保留"),
                t("数据优先"),
                IconName::KeyRound,
            ),
        ];
        let mut grid = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(8.));
        for chunk in features.chunks(2) {
            let mut row = div()
                .flex()
                .flex_1()
                .min_h(px(104.))
                .gap(px(8.))
                .w_full();
            for (title, body, highlights, badge, icon) in chunk {
                row = row.child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(rgb(BORDER()))
                        .bg(glass(PANEL(), 0xE8))
                        .px(px(11.))
                        .py(px(9.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .size(px(24.))
                                        .flex_none()
                                        .rounded(px(7.))
                                        .bg(rgb(CYAN_BG()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(*icon)
                                                .w(px(14.))
                                                .h(px(14.))
                                                .text_color(rgb(ACCENT_COLOR())),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_size(px(12.5))
                                        .font_semibold()
                                        .text_color(rgb(TEXT()))
                                        .truncate()
                                        .child(*title),
                                )
                                .child(Self::badge(*badge, true)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.2))
                                .line_height(px(16.))
                                .text_color(rgb(MUTED()))
                                .whitespace_normal()
                                .child(*body),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .size(px(5.))
                                        .rounded(px(2.5))
                                        .bg(rgb(ACCENT_COLOR())),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_medium()
                                        .text_color(rgb(ACCENT_COLOR()))
                                        .whitespace_normal()
                                        .child(*highlights),
                                ),
                        ),
                );
            }
            grid = grid.child(row);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_h_0()
            .child(Self::page_header(
                IconName::Sparkles,
                t("软件特色"),
                t("基于 Rust + GPUI 与 Parallel USVFS 打造，把游戏数据完整收进一个文件夹——从界面体验、数据管理、原生解压到 AI 接入与扩展能力，都专门面向《上古卷轴 5：特别版》设计。"),
            ))
            .child(grid)
            .child(Self::info_box(
                t("开源免费 · GPL-3.0-or-later · 本软件由兴趣使然的普通人制作"),
                true,
            ))
            .into_any_element()
    }

    fn render_game_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let current_root = self.game_root.as_ref().map(|p| p.to_string_lossy().to_lowercase());
        let mut list = div()
            .id("setup-game-candidates")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(7.));
        if self.game_scanning {
            list = list.child(Self::info_box(
                t("正在搜索 Steam、GOG、Epic、注册表与本机常见游戏目录，请稍候…"),
                true,
            ));
        } else if self.game_candidates.is_empty() {
            list = list.child(Self::info_box(
                t("未自动找到游戏。你可以点击“浏览…”选择游戏根目录，或直接在上方输入 SkyrimSE.exe 的完整路径。"),
                false,
            ));
        } else {
            for (idx, c) in self.game_candidates.iter().enumerate() {
                let selected = current_root
                    .as_deref()
                    .is_some_and(|cur| cur == c.root.to_string_lossy().to_lowercase());
                let candidate = c.clone();
                let input = self.game_input.clone();
                let listener = cx.listener(move |this, _, window, cx| {
                    this.game_root = Some(candidate.root.clone());
                    this.game_error = None;
                    let value = candidate.exe.to_string_lossy().to_string();
                    input.update(cx, |s, cx| s.set_value(value, window, cx));
                    cx.notify();
                });
                let row = div()
                    .id(ElementId::Name(format!("setup-game-cand-{idx}").into()))
                    .w_full()
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected {
                        rgb(ACCENT_COLOR())
                    } else {
                        rgb(BORDER())
                    })
                    .bg(if selected {
                        glass(SELECT_BG(), 0xCC)
                    } else {
                        glass(PANEL(), 0xDD)
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(glass(HOVER(), 0xDD)))
                    .on_click(listener)
                    .child(
                        Icon::new(if selected {
                            IconName::CircleCheck
                        } else {
                            IconName::Folder
                        })
                        .w(px(17.))
                        .h(px(17.))
                        .flex_none()
                        .text_color(rgb(if selected {
                            ACCENT_COLOR()
                        } else {
                            MUTED()
                        })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(c.exe.to_string_lossy().to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .child(trfmt!("来源：{} · 游戏根目录：{}", c.source, c.root.display())),
                            ),
                    )
                    .child(Self::badge(if selected { t("已选择") } else { t("使用") }, selected));
                list = list.child(row);
            }
        }

        let browse_btn = self.action_button(
            ElementId::Name("setup-game-browse".into()),
            t("浏览…"),
            false,
            false,
            cx,
            |this, cx| this.open_picker(PickTarget::Game, cx),
        );
        let rescan_btn = self.action_button_window(
            ElementId::Name("setup-game-rescan".into()),
            if self.game_scanning { t("搜索中…") } else { t("重新搜索") },
            false,
            self.game_scanning,
            cx,
            |this, window, cx| this.start_game_scan(window, cx),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_1()
            .min_h_0()
            .child(Self::page_header(
                IconName::FolderOpen,
                t("选择游戏程序路径"),
                t("请选择《上古卷轴 5：特别版》的 SkyrimSE.exe，或包含它的游戏根目录。安装程序已自动搜索 Steam、GOG、Epic 与常见安装位置。"),
            ))
            .child(Self::labeled_input(
                t("游戏路径（SkyrimSE.exe 或游戏根目录）"),
                &self.game_input,
                Some(t("支持粘贴路径；安装时只会读取游戏目录，不会修改游戏本体文件。")),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(browse_btn)
                    .child(rescan_btn)
                    .child(Self::badge(
                        if self.game_scanning {
                            t("正在搜索游戏…").to_owned()
                        } else {
                            trfmt!("自动发现 {} 个候选", self.game_candidates.len())
                        },
                        false,
                    )),
            )
            .when(self.game_error.is_some(), |d| {
                d.child(Self::info_box(
                    &self.game_error.clone().unwrap_or_default(),
                    false,
                ))
            })
            .child(
                div()
                    .text_size(px(12.))
                    .font_medium()
                    .text_color(rgb(TEXT()))
                    .child(t("自动搜索到的游戏")),
            )
            .child(list)
            .into_any_element()
    }

    fn render_data_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let install_raw = self.install_input.read(cx).value().to_string();
        let install_expanded = expand_user_path(&install_raw);
        let install_preview = resolve_install_dir(&install_raw);
        let raw = self.data_input.read(cx).value().to_string();
        let data_expanded = expand_user_path(&raw);
        let data_preview = resolve_data_dir(&raw);
        let existing = is_existing_data_root(&data_preview);
        let show_install_preview = !install_raw.trim().is_empty()
            && install_preview != install_expanded
            && !install_preview.as_os_str().is_empty();
        let show_data_preview = !raw.trim().is_empty()
            && data_preview != data_expanded
            && !data_preview.as_os_str().is_empty();
        let install_browse_btn = self.action_button(
            ElementId::Name("setup-install-browse".into()),
            t("浏览…"),
            false,
            false,
            cx,
            |this, cx| this.open_picker(PickTarget::Install, cx),
        );
        let browse_btn = self.action_button(
            ElementId::Name("setup-data-browse".into()),
            t("浏览…"),
            false,
            false,
            cx,
            |this, cx| this.open_picker(PickTarget::Data, cx),
        );
        let folder_chips = ["mods", "profiles", "overwrite", "downloads", "cache"];
        let mut dirs_row = div().flex().flex_wrap().gap(px(6.));
        for name in folder_chips {
            dirs_row = dirs_row.child(Self::badge(name, false));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(Self::page_header(
                IconName::HardDrive,
                t("选择安装位置与数据存储位置"),
                t("软件本体与游戏数据分开存放：安装位置选择上级位置时会自动创建独立的 MOSSC 程序根目录；数据位置直接使用你选择的文件夹，便于备份、迁移与多实例管理。"),
            ))
            .child(Self::labeled_input(
                t("软件安装位置（选择上级位置会自动创建 MOSSC 根目录）"),
                &self.install_input,
                Some(t("默认安装到当前用户目录，无需管理员权限；已是 MOSSC 根目录或旧安装目录时直接使用，只会写入该独立根目录。")),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(install_browse_btn)
                    .child(Self::badge(t("主程序 · 工具 · USVFS · themes/languages/plugins"), false)),
            )
            .when(show_install_preview, |d| {
                d.child(Self::info_box(
                    &trfmt!(
                        "将自动创建独立安装根目录：{}",
                        install_preview.display()
                    ),
                    true,
                ))
            })
            .when(self.install_error.is_some(), |d| {
                d.child(Self::info_box(
                    &self.install_error.clone().unwrap_or_default(),
                    false,
                ))
            })
            .child(div().w_full().h(px(1.)).bg(rgb(BORDER_SOFT())))
            .child(Self::page_header(
                IconName::FolderOpen,
                t("游戏数据存储位置"),
                t("MOSSC 把模组、配置档案、覆盖文件与下载集中保存在同一个独立数据根文件夹中，不分散到游戏目录。"),
            ))
            .child(Self::info_box(
                t("为什么要单独设置数据文件夹？\n• 集中整理，干净好管：模组、配置档案、覆盖文件、下载与缓存全部集中保存在这个独立文件夹中，不写入游戏目录；软件设置与管理器日志保存在软件安装根目录；游戏安装目录始终保持原样干净，数据也不会散落到系统盘各处。\n• 备份、迁移、清理都只需处理这一个文件夹；卸载 MOSSC 不会删除它，模组、配置档案与存档都会完整保留。\n• 多实例自由切换：每个实例可以绑定自己的数据文件夹与游戏目录，在软件顶部的实例下拉中就能在不同整合包、不同配置之间自由切换，互不干扰。"),
                true,
            ))
            .child(Self::labeled_input(
                t("数据存储位置（默认在软件根目录下的 data 文件夹，可自行选择其他文件夹，卸载时保留）"),
                &self.data_input,
                Some(t("所选文件夹会直接作为独立数据根目录；模组、配置档案、下载与缓存统一保存在这里，软件设置与日志保存在软件根目录 settings.toml 所在目录；已有数据只沿用不覆盖，新建时自动初始化默认档案与空模组目录。")),
            ))
            .child(div().flex().items_center().gap(px(8.)).child(browse_btn))
            .when(show_data_preview, |d| {
                d.child(Self::info_box(
                    &trfmt!(
                        "将使用以下数据根目录：{}",
                        data_preview.display()
                    ),
                    true,
                ))
            })
            .when(self.data_error.is_some(), |d| {
                d.child(Self::info_box(
                    &self.data_error.clone().unwrap_or_default(),
                    false,
                ))
            })
            .when(existing, |d| {
                d.child(Self::info_box(
                    t("检测到已有 MOSSC 数据：将沿用现有模组、配置档案、存档与设置，不会覆盖任何已有文件。"),
                    true,
                ))
            })
            .when(!existing, |d| {
                d.child(Self::info_box(
                    t("这是一个新的数据文件夹：安装程序会创建默认配置档案 Default，并准备好空的模组、下载与覆盖目录。软件设置保存在软件根目录 settings.toml。"),
                    true,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child(t("将在此文件夹中准备")),
                    )
                    .child(dirs_row)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(18.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(trfmt!(
                            "外部扩展目录：themes {} · languages {} · plugins {}；安装位置与数据文件夹不能互相嵌套。",
                            install_preview.join("themes").display(),
                            install_preview.join("languages").display(),
                            install_preview.join("plugins").display()
                        )),
                    ),
            )
            .into_any_element()
    }

    fn render_agent_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .id("setup-agent-list")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(7.));
        if self.agent_scanning {
            list = list.child(Self::info_box(
                t("正在只读扫描本机已安装的 Agent 应用与命令行工具，请稍候…"),
                true,
            ));
        } else if self.agent_candidates.is_empty() {
            list = list.child(Self::info_box(
                t("未在本机发现常见的外部 Agent 应用或 CLI。你可以跳过此页，安装完成后在软件左侧点击“人工智能”随时重新扫描。"),
                false,
            ));
        } else {
            for (idx, agent) in self.agent_candidates.iter().enumerate() {
                let selected = self.selected_agent.as_deref() == Some(agent.id.as_str());
                let id = agent.id.clone();
                let name = agent.name.clone();
                let kind = if agent.kind == AgentKind::Application {
                    t("桌面应用")
                } else {
                    t("命令行")
                };
                let listener = cx.listener(move |this, _, _window, cx| {
                    this.selected_agent = if this.selected_agent.as_deref() == Some(id.as_str()) {
                        None
                    } else {
                        Some(id.clone())
                    };
                    cx.notify();
                });
                let row = div()
                    .id(ElementId::Name(format!("setup-agent-{idx}").into()))
                    .w_full()
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected {
                        rgb(ACCENT_COLOR())
                    } else {
                        rgb(BORDER())
                    })
                    .bg(if selected {
                        glass(SELECT_BG(), 0xCC)
                    } else {
                        glass(PANEL(), 0xDD)
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(glass(HOVER(), 0xDD)))
                    .on_click(listener)
                    .child(Self::check_mark(selected))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .truncate()
                                    .child(format!("{kind} · {}", agent.origin)),
                            ),
                    )
                    .child(Self::badge(kind, selected));
                list = list.child(row);
            }
        }
        let selected_name = self
            .selected_agent
            .as_deref()
            .and_then(|id| {
                self.agent_candidates
                    .iter()
                    .find(|a| a.id == id)
                    .map(|a| a.name.clone())
            });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_1()
            .min_h_0()
            .child(Self::page_header(
                IconName::Bot,
                t("配置 AI Agent（可选）"),
                t("MOSSC 内置本地回环 Agent 桥：只监听 127.0.0.1，不向外部服务器上传数据。安装完成后，在主界面点击“人工智能”即可选择 Agent 并一键接入。"),
            ))
            .child(Self::info_box(
                t("你可以在这里先记录偏好的 Agent；安装阶段不会启动任何外部程序，真正的连接会在你打开 MOSSC 后进行。"),
                true,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child(t("本机检测到的 Agent")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED()))
                            .child(if self.agent_scanning {
                                t("正在扫描本机 Agent…").to_owned()
                            } else {
                                match &selected_name {
                                    Some(name) => trfmt!("已选择：{}", name),
                                    None => t("当前选择：跳过 / 稍后配置").to_owned(),
                                }
                            }),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.action_button(
                        ElementId::Name("setup-agent-skip".into()),
                        t("暂不配置，稍后在软件内选择"),
                        false,
                        self.selected_agent.is_none(),
                        cx,
                        |this, _| this.selected_agent = None,
                    ))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED()))
                            .child(t("点击任意 Agent 可选中，再次点击可取消。")),
                    ),
            )
            .into_any_element()
    }

    fn render_nexus_page(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let open_btn = self.action_button(
            ElementId::Name("setup-nexus-open".into()),
            t("打开 N 网 API 页面"),
            true,
            false,
            cx,
            |this, _| {
                let _ = hidden_command("rundll32")
                    .args(["url.dll,FileProtocolHandler", NEXUS_API_PAGE])
                    .spawn();
                this.nexus_hint = Some(
                    t("已打开 N 网页面：请先登录并复制账户名称，再在右侧栏下滑到最底部找到“开发个人程序”栏位，同意条款后复制 API Key。")
                        .into(),
                );
            },
        );
        let user_input = self.nexus_user_input.clone();
        let paste_user = self.action_button_window(
            ElementId::Name("setup-nexus-paste-user".into()),
            t("粘贴账户名称"),
            false,
            false,
            cx,
            move |this, window, cx| {
                match read_clipboard_text() {
                    Ok(text) if !text.trim().is_empty() => {
                        let value = text.trim().to_string();
                        user_input.update(cx, |s, cx| s.set_value(value, window, cx));
                        this.nexus_test = NexusTest::Idle;
                        this.nexus_hint = Some(t("已从剪贴板粘贴账户名称。").into());
                    }
                    _ => {
                        this.nexus_hint = Some(t("剪贴板中没有可用的账户名称文本。").into());
                    }
                }
            },
        );
        let key_input = self.nexus_key_input.clone();
        let paste_key = self.action_button_window(
            ElementId::Name("setup-nexus-paste-key".into()),
            t("粘贴 API Key"),
            false,
            false,
            cx,
            move |this, window, cx| {
                match read_clipboard_text() {
                    Ok(text) if !text.trim().is_empty() => {
                        let value = text.trim().to_string();
                        key_input.update(cx, |s, cx| s.set_value(value, window, cx));
                        this.nexus_test = NexusTest::Idle;
                        this.nexus_hint = Some(t("已从剪贴板粘贴 API Key（默认隐藏显示）。").into());
                    }
                    _ => {
                        this.nexus_hint = Some(t("剪贴板中没有可用的 API Key 文本。").into());
                    }
                }
            },
        );
        let test_disabled = self.nexus_test == NexusTest::Testing;
        let key_input2 = self.nexus_key_input.clone();
        let test_listener = cx.listener(move |this, _, window, cx| {
            if key_input2.read(cx).value().trim().is_empty() {
                this.nexus_test = NexusTest::Failed;
                this.nexus_hint = Some(t("请先填写 API Key，再测试连接。").into());
                cx.notify();
                return;
            }
            this.start_nexus_test(window, cx);
            cx.notify();
        });
        let test_button_el = {
            let mut d = div()
                .id("setup-nexus-test-real")
                .h(px(34.))
                .px(px(16.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(BORDER()))
                .bg(glass(PANEL(), 0xDD))
                .text_color(rgb(TEXT()))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .font_medium();
            if test_disabled {
                d = d.opacity(0.45);
            } else {
                d = d
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER())))
                    .active(|s| s.bg(rgb(SELECT_BG())))
                    .on_click(test_listener);
            }
            d.child(if self.nexus_test == NexusTest::Testing {
                t("正在测试…")
            } else {
                t("测试连接")
            })
            .into_any_element()
        };

        let status_color = match self.nexus_test {
            NexusTest::Ok => Some(ACCENT_COLOR()),
            NexusTest::Failed => Some(DANGER()),
            _ => None,
        };

        let nexus_steps: [(&str, &str, &str); 5] = [
            (
                "1",
                t("打开页面并登录"),
                t("点击“打开 N 网 API 页面”，在默认浏览器中登录你的 Nexus Mods 账号。"),
            ),
            (
                "2",
                t("复制账户名称"),
                t("复制页面中显示的账户名称（用户名 / Username，不是邮箱），返回安装程序粘贴到下方“N 网账户名称”。"),
            ),
            (
                "3",
                t("右侧栏向下滑到最底部"),
                t("在 N 网个人账户页面右侧栏位向下滑动到最底部，找到“开发个人程序”（Personal API / Developer）栏位。"),
            ),
            (
                "4",
                t("同意开发者条款后复制 API Key"),
                t("在该栏位选择同意相关条款或勾选确认；N 网只会在你同意后显示 Personal API Key。复制它并粘贴到下方“N 网 Personal API Key”。"),
            ),
            (
                "5",
                t("测试连接或直接跳过"),
                t("可点击“测试连接”验证 API Key 是否有效；也可以留空跳过，已有配置不会因留空而被清除。"),
            ),
        ];
        let mut steps_card = div()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(glass(ACCENT_COLOR(), 0x55))
            .bg(glass(CYAN_BG(), 0x99))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(7.));
        for (num, title, desc) in nexus_steps {
            steps_card = steps_card.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(9.))
                    .child(
                        div()
                            .size(px(22.))
                            .flex_none()
                            .rounded(px(11.))
                            .bg(rgb(ACCENT_COLOR()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(rgb(ON_PRIMARY()))
                            .child(num),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(rgb(ON_TINT()))
                                    .whitespace_normal()
                                    .child(desc),
                            ),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(Self::page_header(
                IconName::KeyRound,
                t("配置 N 网账号与 API Key（可选）"),
                t("配置后可在软件内直接检测账号状态、验证 API 与打开 N 网下载。请按下面步骤复制账户名称并获取 Personal API Key，也可以留空跳过。"),
            ))
            .child(steps_card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(open_btn)
                    .when(self.existing_data, |d| {
                        d.child(Self::badge(t("检测到已有配置：留空将保持不变"), true))
                    }),
            )
            .child(Self::labeled_input(
                t("N 网账户名称（用户名）"),
                &self.nexus_user_input,
                Some(t("填写 N 网账户名称，不是邮箱或昵称；仅保存在本机数据目录的 settings.toml 中。")),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(paste_user),
            )
            .child(Self::labeled_input(
                t("N 网 Personal API Key"),
                &self.nexus_key_input,
                Some(t("需在 N 网右侧栏最底部“开发个人程序”栏位同意条款后才会显示；默认隐藏，可点击输入框右侧眼睛查看。")),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(paste_key)
                    .child(test_button_el),
            )
            .when(self.nexus_hint.is_some(), |d| {
                let hint = self.nexus_hint.clone().unwrap_or_default();
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(status_color.unwrap_or(MUTED())))
                        .child(hint),
                )
            })
            .child(Self::info_box(
                t("留空即跳过 N 网配置；已有配置不会因留空而被清除。账号与 API Key 不会写入日志、不会发送给除 N 网官方接口以外的任何服务。"),
                false,
            ))
            .into_any_element()
    }

    fn render_summary_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let install_raw = self.install_input.read(cx).value().to_string();
        let install_dir = resolve_install_dir(&install_raw);
        let data_raw = self.data_input.read(cx).value().to_string();
        let data_dir = resolve_data_dir(&data_raw);
        let game_dir = self
            .game_root
            .clone()
            .or_else(|| validate_game_path(&self.game_input.read(cx).value()).ok().map(|(_, r)| r));
        let agent_label = match &self.selected_agent {
            Some(id) => self
                .agent_candidates
                .iter()
                .find(|a| &a.id == id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| t("已记录偏好").to_owned()),
            None => t("跳过 / 稍后在软件内选择").to_owned(),
        };
        let nexus_label = if self.existing_data {
            if self.nexus_user_input.read(cx).value().trim().is_empty()
                && self.nexus_key_input.read(cx).value().trim().is_empty()
            {
                t("保留已有配置").to_owned()
            } else {
                t("将更新本机配置").to_owned()
            }
        } else if self.nexus_user_input.read(cx).value().trim().is_empty()
            && self.nexus_key_input.read(cx).value().trim().is_empty()
        {
            t("跳过").to_owned()
        } else {
            t("已填写，将保存到本机 settings.toml").to_owned()
        };
        let rows: Vec<(&str, String)> = vec![
            (t("程序安装位置"), install_dir.to_string_lossy().to_string()),
            (t("数据存储位置"), data_dir.to_string_lossy().to_string()),
            (
                t("游戏目录"),
                game_dir
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| t("未设置").to_owned()),
            ),
            (
                t("数据模式"),
                if self.existing_data {
                    t("沿用已有数据，不覆盖现有模组与档案").to_owned()
                } else {
                    t("新建数据文件夹并准备默认配置档案").to_owned()
                },
            ),
            ("AI Agent", agent_label),
            (t("N 网账号"), nexus_label),
            (
                t("扩展配置目录"),
                trfmt!(
                    "themes：{}\nlanguages：{}\nplugins：{}",
                    install_dir.join("themes").display(),
                    install_dir.join("languages").display(),
                    install_dir.join("plugins").display()
                ),
            ),
        ];
        let mut kvs = div().flex().flex_col().gap(px(7.));
        for (k, v) in rows {
            kvs = kvs.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .text_size(px(11.5))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child(k),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(TEXT()))
                            .whitespace_normal()
                            .child(v),
                    ),
            );
        }
        let option_row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(self.check_row(
                ElementId::Name("setup-create-shortcuts".into()),
                t("创建桌面与开始菜单快捷方式"),
                self.create_shortcuts,
                cx,
                |this| this.create_shortcuts = !this.create_shortcuts,
            ))
            .child(self.check_row(
                ElementId::Name("setup-launch-after".into()),
                t("安装完成后立即启动 MOSSC"),
                self.launch_after,
                cx,
                |this| this.launch_after = !this.launch_after,
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(Self::page_header(
                IconName::Rocket,
                t("确认安装信息"),
                t("请确认以下安装摘要，点击“开始安装”完成部署。"),
            ))
            .child(
                div()
                    .w_full()
                    .rounded(px(13.))
                    .border_1()
                    .border_color(rgb(BORDER()))
                    .bg(glass(PANEL(), 0xE8))
                    .p(px(16.))
                    .child(kvs),
            )
            .child(option_row)
            .child(Self::info_box(
                t("MOSSC 是开源免费软件，由兴趣使然的普通人制作。安装只新增程序与数据文件夹，不修改游戏本体；所有游戏数据集中放在你选择的数据文件夹中。"),
                true,
            ))
            .when(self.done_error.is_some(), |d| {
                d.child(Self::info_box(
                    &self.done_error.clone().unwrap_or_default(),
                    false,
                ))
            })
            .into_any_element()
    }

    fn render_installing(&self) -> AnyElement {
        let (fraction, message) = match &self.phase {
            Phase::Installing(p) => p
                .lock()
                .map(|g| (g.fraction.clamp(0.0, 1.0), g.message.clone()))
                .unwrap_or((0.0, t("正在安装…").to_owned())),
            _ => (0.0, t("正在安装…").to_owned()),
        };
        let pct = (fraction * 100.0).round() as u32;
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(54.))
                    .rounded(px(27.))
                    .bg(rgb(CYAN_BG()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::LoaderCircle)
                            .w(px(28.))
                            .h(px(28.))
                            .text_color(rgb(ACCENT_COLOR())),
                    ),
            )
            .child(
                div()
                    .text_size(px(19.))
                    .font_semibold()
                    .text_color(rgb(TEXT()))
                    .child(trfmt!("正在安装 {}…", PRODUCT_NAME)),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(460.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .rounded(px(4.))
                            .bg(glass(BORDER_SOFT(), 0xDD))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction.clamp(0.02, 1.0)))
                                    .rounded(px(4.))
                                    .bg(rgb(ACCENT_COLOR())),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(MUTED()))
                                    .child(message),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(ACCENT_COLOR()))
                                    .child(format!("{pct}%")),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(MUTED()))
                    .child(t("请勿关闭窗口；安装完成后会自动进入完成页。")),
            )
            .into_any_element()
    }

    fn render_done_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Phase::Done(result) = &self.phase else {
            return div().into_any_element();
        };
        match result {
            Ok(summary) => {
                let en = !crate::i18n::is_chinese();
                let notes: Vec<String> = vec![
                    trfmt!(
                        "程序安装位置：{}（已安装 {} 个文件）",
                        summary.install_dir.display(),
                        summary.file_count
                    ),
                    trfmt!(
                        "数据存储位置：{}（{}）",
                        summary.data_dir.display(),
                        if summary.existing_data {
                            t("沿用已有数据")
                        } else {
                            t("已初始化默认档案")
                        }
                    ),
                    if summary.shortcuts_created {
                        t("已创建桌面与开始菜单快捷方式").to_owned()
                    } else {
                        t("快捷方式未创建或已跳过，可直接运行安装目录中的 mossc-ui.exe").to_owned()
                    },
                    trfmt!(
                        "扩展目录：themes {} · languages {} · plugins {}；用户数据不会被卸载程序删除",
                        summary.install_dir.join("themes").display(),
                        summary.install_dir.join("languages").display(),
                        summary.install_dir.join("plugins").display(),
                    )
                ];
                let mut notes_el = div().flex().flex_col().gap(px(6.));
                for note in notes {
                    notes_el = notes_el.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(7.))
                            .child(
                                Icon::new(IconName::Check)
                                    .w(px(15.))
                                    .h(px(15.))
                                    .flex_none()
                                    .mt(px(2.))
                                    .text_color(rgb(GREEN_BAR())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(rgb(TEXT()))
                                    .whitespace_normal()
                                    .child(note),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(13.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .items_center()
                    .child(
                        div()
                            .size(px(62.))
                            .rounded(px(31.))
                            .bg(rgb(GREEN_BG()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::CircleCheck)
                                    .w(px(34.))
                                    .h(px(34.))
                                    .text_color(rgb(GREEN_BAR())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(t("安装完成")),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_w(px(640.))
                            .rounded(px(13.))
                            .border_1()
                            .border_color(glass(ACCENT_COLOR(), 0x55))
                            .bg(glass(CYAN_BG(), 0xAA))
                            .px(px(22.))
                            .py(px(18.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .line_height(px(30.))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .text_center()
                                    .whitespace_normal()
                                    .child(t("愿你热爱自己，热爱家人，热爱朋友，\n拥有直面生活的勇气。"))
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(MUTED()))
                                    .child(t("作者：兴趣使然的普通人")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_w(px(680.))
                            .rounded(px(13.))
                            .border_1()
                            .border_color(rgb(BORDER()))
                            .bg(glass(PANEL(), 0xE8))
                            .px(px(18.))
                            .py(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .child(t("软件声明")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(19.))
                                    .text_color(rgb(TEXT()))
                                    .whitespace_normal()
                                    .child(mossc_app::statement::developer_statement(en)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(18.))
                                    .text_color(rgb(MUTED()))
                                    .whitespace_normal()
                                    .child(mossc_app::statement::software_intro(en)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_w(px(680.))
                            .rounded(px(13.))
                            .border_1()
                            .border_color(rgb(BORDER()))
                            .bg(glass(PANEL(), 0xE8))
                            .p(px(16.))
                            .child(notes_el),
                    )
                    .child(self.check_row(
                        ElementId::Name("setup-done-launch".into()),
                        t("立即启动 MOSSC"),
                        self.launch_after,
                        cx,
                        |this| this.launch_after = !this.launch_after,
                    ))
                    .when(self.done_error.is_some(), |d| {
                        d.child(Self::info_box(
                            &self.done_error.clone().unwrap_or_default(),
                            false,
                        ))
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED()))
                            .child(t("首次启动后，可在主界面左侧点击“人工智能”接入你选择的 Agent；完整声明与开源协议可在顶栏“声明”中查看。")),
                    )
                    .into_any_element()
            }
            Err(err) => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .w(px(42.))
                        .h(px(42.))
                        .text_color(rgb(DANGER())),
                )
                .child(
                    div()
                        .text_size(px(18.))
                        .font_semibold()
                        .text_color(rgb(TEXT()))
                        .child(t("安装未完成")),
                )
                .child(
                    div()
                        .max_w(px(600.))
                        .px(px(10.))
                        .text_center()
                        .text_size(px(12.5))
                        .line_height(px(20.))
                        .text_color(rgb(MUTED()))
                        .whitespace_normal()
                        .child(err.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(MUTED()))
                        .child(t("请确认已关闭正在运行的 MOSSC 与前缀管理器，并检查数据文件夹写入权限后重试。")),
                )
                .into_any_element(),
        }
    }

    fn render_picker(&self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let title = match picker.target {
            PickTarget::Game => t("选择游戏文件夹"),
            PickTarget::Install => t("选择软件安装文件夹"),
            PickTarget::Data => t("选择游戏数据存储文件夹"),
        };
        let cwd = picker.cwd.clone();
        let cwd_text = cwd.to_string_lossy().to_string();
        let parent = cwd.parent().map(|p| p.to_path_buf());
        let confirm_cwd = cwd.clone();

        let mut drive_row = div().flex().flex_wrap().items_center().gap(px(6.));
        for letter in 'C'..='Z' {
            let root = PathBuf::from(format!("{letter}:\\"));
            if !root.is_dir() {
                continue;
            }
            let target_path = root.clone();
            let active = cwd.parent().is_none()
                && cwd.to_string_lossy().to_lowercase().starts_with(&format!("{}:", letter));
            let listener = cx.listener(move |this, _, _window, cx| {
                if let Some(p) = &mut this.picker {
                    p.cwd = target_path.clone();
                }
                this.refresh_picker();
                cx.notify();
            });
            drive_row = drive_row.child(
                div()
                    .id(ElementId::Name(format!("setup-drive-{letter}").into()))
                    .px(px(10.))
                    .h(px(26.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if active {
                        rgb(ACCENT_COLOR())
                    } else {
                        rgb(BORDER())
                    })
                    .bg(if active {
                        glass(SELECT_BG(), 0xCC)
                    } else {
                        glass(PANEL(), 0xDD)
                    })
                    .flex()
                    .items_center()
                    .text_size(px(11.5))
                    .text_color(rgb(TEXT()))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER())))
                    .on_click(listener)
                    .child(format!("{letter}:")),
            );
        }

        let mut entries_el = div()
            .id("setup-picker-entries")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(SURFACE_LOW(), 0x99));
        if let Some(err) = &picker.error {
            entries_el = entries_el.child(Self::info_box(err, false));
        } else if picker.entries.is_empty() {
            entries_el = entries_el.child(Self::info_box(t("此文件夹没有子文件夹。"), false));
        } else {
            for (idx, entry) in picker.entries.iter().enumerate() {
                let path = entry.clone();
                let name = entry
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let listener = cx.listener(move |this, _, _window, cx| {
                    if let Some(p) = &mut this.picker {
                        p.cwd = path.clone();
                    }
                    this.refresh_picker();
                    cx.notify();
                });
                entries_el = entries_el.child(
                    div()
                        .id(ElementId::Name(format!("setup-picker-entry-{idx}").into()))
                        .w_full()
                        .px(px(9.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER())))
                        .on_click(listener)
                        .child(
                            Icon::new(IconName::Folder)
                                .w(px(15.))
                                .h(px(15.))
                                .flex_none()
                                .text_color(rgb(ACCENT_COLOR())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(TEXT()))
                                .child(name),
                        ),
                );
            }
        }

        let can_up = parent.is_some();
        let parent_for_up = parent.clone();
        let up_btn = self.action_button(
            ElementId::Name("setup-picker-up".into()),
            t("上一级"),
            false,
            !can_up,
            cx,
            move |this, _| {
                if let Some(parent) = &parent_for_up {
                    if let Some(p) = &mut this.picker {
                        p.cwd = parent.clone();
                    }
                    this.refresh_picker();
                }
            },
        );
        let confirm_btn = self.action_button_window(
            ElementId::Name("setup-picker-confirm".into()),
            t("选择当前文件夹"),
            true,
            false,
            cx,
            move |this, window, cx| {
                this.choose_picker_dir(confirm_cwd.clone(), window, cx);
            },
        );
        let cancel_btn = self.action_button(
            ElementId::Name("setup-picker-cancel".into()),
            t("取消"),
            false,
            false,
            cx,
            |this, _| this.picker = None,
        );

        let cwd_key = cwd.to_string_lossy().to_lowercase();
        let places = picker.places.clone();
        let mut sidebar = div()
            .w(px(172.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(SURFACE_LOW(), 0x99))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(5.))
                    .text_size(px(10.5))
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .child(t("常用位置")),
            );
        for (idx, (label, place_path)) in places.iter().enumerate() {
            let target_path = place_path.clone();
            let active = target_path.to_string_lossy().to_lowercase() == cwd_key;
            let listener = cx.listener(move |this, _, _window, cx| {
                if let Some(p) = &mut this.picker {
                    p.cwd = target_path.clone();
                }
                this.refresh_picker();
                cx.notify();
            });
            sidebar = sidebar.child(
                div()
                    .id(ElementId::Name(format!("setup-picker-place-{idx}").into()))
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if active {
                        glass(ACCENT_COLOR(), 0x55)
                    } else {
                        glass(0xFFFFFF, 0x00)
                    })
                    .bg(if active {
                        glass(SELECT_BG(), 0xCC)
                    } else {
                        glass(0xFFFFFF, 0x00)
                    })
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER())))
                    .on_click(listener)
                    .child(
                        Icon::new(IconName::Folder)
                            .w(px(15.))
                            .h(px(15.))
                            .flex_none()
                            .text_color(if active {
                                rgb(ACCENT_COLOR())
                            } else {
                                rgb(MUTED())
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(if active {
                                rgb(ACCENT_COLOR())
                            } else {
                                rgb(TEXT())
                            })
                            .child(label.clone()),
                    ),
            );
        }
        sidebar = sidebar.child(
            div()
                .mt_auto()
                .px(px(8.))
                .pt(px(6.))
                .text_size(px(10.5))
                .line_height(px(16.))
                .text_color(rgb(MUTED()))
                .whitespace_normal()
                .child(t("单击文件夹进入，再点“选择当前文件夹”确认；也可直接选择“桌面”“文档”等常用位置。")),
        );

        let panel = div()
            .w(px(760.))
            .max_w(relative(0.92))
            .h(px(540.))
            .max_h(relative(0.88))
            .rounded(px(m3::SHAPE_L))
            .border_1()
            .border_color(rgb(BORDER()))
            .bg(rgb(PANEL()))
            .shadow_md()
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .w(px(18.))
                            .h(px(18.))
                            .text_color(rgb(ACCENT_COLOR())),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(title),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(10.))
                    .child(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w_full()
                                    .px(px(10.))
                                    .py(px(7.))
                                    .rounded(px(8.))
                                    .bg(glass(SURFACE_LOW(), 0xCC))
                                    .border_1()
                                    .border_color(rgb(BORDER_SOFT()))
                                    .text_size(px(11.5))
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(cwd_text),
                            )
                            .child(drive_row)
                            .child(entries_el),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(up_btn)
                    .child(div().flex_1())
                    .child(cancel_btn)
                    .child(confirm_btn),
            );

        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(glass(SCRIM(), 0xA0))
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }

    fn render_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.phase {
            Phase::Installing(_) => self.render_installing(),
            Phase::Done(_) => self.render_done_body(cx),
            Phase::Editing => match self.step {
                0 => self.render_license_page(cx),
                1 => self.render_features_page(),
                2 => self.render_game_page(cx),
                3 => self.render_data_page(cx),
                4 => self.render_agent_page(cx),
                5 => self.render_nexus_page(window, cx),
                _ => self.render_summary_body(cx),
            },
        }
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut footer = div()
            .flex_none()
            .h(px(62.))
            .px(px(24.))
            .border_t_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(SURFACE(), 0xB8))
            .flex()
            .items_center()
            .gap(px(8.));
        let left_text = match &self.phase {
            Phase::Editing => trfmt!(
                "第 {} / 7 页 · {}版本 {} · GPL-3.0-or-later",
                self.step + 1,
                PRODUCT_NAME,
                PRODUCT_VERSION
            ),
            Phase::Installing(_) => t("正在安装，请稍候…").to_owned(),
            Phase::Done(Ok(_)) => t("安装完成 · 愿你热爱生活").to_owned(),
            Phase::Done(Err(_)) => t("安装未完成").to_owned(),
        };
        footer = footer.child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(11.5))
                .text_color(rgb(MUTED()))
                .child(left_text),
        );
        match &self.phase {
            Phase::Installing(_) => {}
            Phase::Done(Ok(_)) => {
                footer = footer.child(self.action_button(
                    ElementId::Name("setup-finish".into()),
                    if self.launch_after {
                        t("完成并启动 MOSSC")
                    } else {
                        t("完成")
                    },
                    true,
                    false,
                    cx,
                    |this, cx| this.complete_done(cx),
                ));
            }
            Phase::Done(Err(_)) => {
                footer = footer
                    .child(self.action_button_window(
                        ElementId::Name("setup-retry".into()),
                        t("重试安装"),
                        true,
                        false,
                        cx,
                        |this, window, cx| {
                            this.done_error = None;
                            this.start_install(window, cx);
                        },
                    ))
                    .child(self.action_button(
                        ElementId::Name("setup-close-err".into()),
                        t("关闭"),
                        false,
                        false,
                        cx,
                        |_this, cx| cx.quit(),
                    ));
            }
            Phase::Editing => {
                let can_next = !(self.step == 0 && !self.accepted_license);
                footer = footer.child(self.action_button(
                    ElementId::Name("setup-cancel".into()),
                    t("取消"),
                    false,
                    false,
                    cx,
                    |_this, cx| cx.quit(),
                ));
                if self.step > 0 {
                    footer = footer.child(self.action_button(
                        ElementId::Name("setup-back".into()),
                        t("上一步"),
                        false,
                        false,
                        cx,
                        |this, _| this.go_back(),
                    ));
                }
                let label = if self.step == 6 {
                    t("开始安装")
                } else {
                    t("下一步")
                };
                footer = footer.child(self.action_button_window(
                    ElementId::Name("setup-next".into()),
                    label,
                    true,
                    !can_next,
                    cx,
                    |this, window, cx| {
                        this.go_next(window, cx);
                    },
                ));
            }
        }
        footer.into_any_element()
    }
}

impl Render for SetupApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titlebar = div()
            .w_full()
            .h(px(46.))
            .flex_none()
            .child(
                TitleBar::new()
                    .window_controls(true)
                    .h(px(46.))
                    .w_full()
                    .bg(glass(0xF3F8FD, 0x59))
                    .border_color(glass(0xFFFFFF, 0x80))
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
                                        Icon::new(IconName::Package)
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
                                    .child(trfmt!("{} 安装程序", PRODUCT_NAME)),
                            )
                            .child(Self::badge(
                                if self.is_editing() {
                                    trfmt!("v{} · 七步安装向导", PRODUCT_VERSION)
                                } else {
                                    format!("v{PRODUCT_VERSION}")
                                },
                                true,
                            )),
                    ),
            );

        let step_rail = if self.is_editing() {
            Some(self.render_step_rail())
        } else {
            None
        };

        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(28.))
            .py(px(20.))
            .flex()
            .flex_col()
            .child(self.render_body(window, cx));

        let footer = self.render_footer(cx);
        let picker = self.render_picker(window, cx);

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PANE()))
            .text_color(rgb(TEXT()))
            .child(titlebar)
            .when(step_rail.is_some(), |d| {
                d.child(step_rail.unwrap_or_else(|| div().into_any_element()))
            })
            .child(body)
            .child(footer)
            .when(picker.is_some(), |d| {
                d.child(picker.unwrap_or_else(|| div().into_any_element()))
            })
    }
}

/// 资源管理器式的常用位置：桌面、文档、下载、图片、音乐、视频与用户主目录。
/// 兼容 OneDrive 重定向与中文目录名，仅返回本机实际存在的文件夹。
fn quick_places() -> Vec<(String, PathBuf)> {
    let Some(home) = env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = vec![home.clone()];
    if let Some(one_drive) = env::var_os("OneDrive")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        if one_drive.is_dir() && !roots.contains(&one_drive) {
            roots.push(one_drive);
        }
    }
    let local_one_drive = home.join("OneDrive");
    if local_one_drive.is_dir() && !roots.contains(&local_one_drive) {
        roots.push(local_one_drive);
    }

    let mut out: Vec<(String, PathBuf)> = Vec::new();
    out.push((t("主文件夹").to_owned(), home));
    let folders: [(&str, &[&str]); 6] = [
        (t("桌面"), &["Desktop", "桌面"]),
        (t("文档"), &["Documents", "文档"]),
        (t("下载"), &["Downloads", "下载"]),
        (t("图片"), &["Pictures", "图片"]),
        (t("音乐"), &["Music", "音乐"]),
        (t("视频"), &["Videos", "视频"]),
    ];
    for (label, names) in folders {
        let mut found = None;
        'find: for root in &roots {
            for name in names {
                let p = root.join(name);
                if p.is_dir() {
                    found = Some(p);
                    break 'find;
                }
            }
        }
        if let Some(p) = found {
            if !out.iter().any(|(_, existing)| existing == &p) {
                out.push((label.to_owned(), p));
            }
        }
    }
    out
}

fn set_progress(p: &Arc<Mutex<InstallProgress>>, fraction: f32, message: &str) {
    if let Ok(mut g) = p.lock() {
        g.fraction = fraction.clamp(0.0, 1.0);
        g.message = message.to_owned();
    }
}

fn read_clipboard_text() -> Result<String, String> {
    let out = hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; Get-Clipboard -Raw",
        ])
        .output()
        .map_err(|e| trfmt!("无法访问剪贴板：{}", e))?;
    if !out.status.success() {
        return Err(t("无法访问剪贴板").to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}