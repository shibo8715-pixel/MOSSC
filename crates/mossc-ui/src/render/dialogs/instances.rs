//! 实例管理器面板：实例列表、游戏/根目录/本体程序/数据目录配置与新建/重命名/浏览/删除/切换。

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InstancePrompt {
    Create,
    Rename,
    EditGamePath,
}

/// 实例管理器（左侧实例列表 + 右侧游戏/根目录/本体程序/数据目录等配置 + 创建/重命名/浏览/打开配置/删除/切换）。
pub(crate) struct InstanceManagerPanel {
    pub(super) view: Entity<MosscWindow>,
    pub(super) data: InstanceManagerData,
    pub(super) selected: String,
    pub(super) prompt: Option<InstancePrompt>,
    pub(super) input: Entity<InputState>,
    pub(super) data_dir_input: Entity<InputState>,
    pub(super) game_path_input: Entity<InputState>,
    pub(super) confirm_delete: bool,
}

impl InstanceManagerPanel {
    pub(crate) fn sync_from_view(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.view.read(cx).instance_manager.clone();
        if let Some(data) = snapshot {
            self.data = data;
        }
        if !self.data.instances.iter().any(|i| i.ini_path == self.selected) {
            self.selected = self
                .data
                .instances
                .iter()
                .find(|i| i.is_current)
                .map(|i| i.ini_path.clone())
                .or_else(|| self.data.instances.first().map(|i| i.ini_path.clone()))
                .unwrap_or_default();
            self.confirm_delete = false;
        }
        cx.notify();
    }

    fn begin_prompt(
        &mut self,
        kind: InstancePrompt,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == InstancePrompt::Create {
            let (data_dir, game_path) = self
                .data
                .instances
                .iter()
                .find(|i| i.ini_path == self.selected)
                .map(|i| (i.base_directory.clone(), i.game_path.clone()))
                .unwrap_or_else(|| (self.data.data_root.clone(), String::new()));
            self.data_dir_input
                .update(cx, |s, cx| s.set_value(data_dir.as_str(), window, cx));
            self.game_path_input
                .update(cx, |s, cx| s.set_value(game_path.as_str(), window, cx));
        }
        self.input
            .update(cx, |s, cx| s.set_value(initial.as_str(), window, cx));
        self.prompt = Some(kind);
        self.confirm_delete = false;
        self.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// 打开内置文件夹选择器（选择数据目录 / 游戏根目录），确认后自动回到创建表单。
    fn browse_folder(
        &mut self,
        kind: mossc_app::InstanceFolderKind,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let v = self.view.clone();
        v.update(cx, |w, cx| {
            w.dispatch(
                AppCommand::BrowseInstanceFolder {
                    kind,
                    path: if current.trim().is_empty() { None } else { Some(current) },
                },
                window,
                cx,
            )
        });
    }
}

impl Render for InstanceManagerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected: Option<InstanceEntryData> = self
            .data
            .instances
            .iter()
            .find(|i| i.ini_path == self.selected)
            .cloned()
            .or_else(|| self.data.instances.first().cloned());
        let has_selected = selected.is_some();
        let is_current = selected.as_ref().is_some_and(|i| i.is_current);

        let top_btn = |id: &'static str,
                       label: &'static str,
                       primary: bool,
                       disabled: bool,
                       listener: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>|
         -> AnyElement {
            action_button(
                id,
                label,
                if primary { ActionStyle::Primary } else { ActionStyle::Default },
                false,
                disabled,
                listener,
            )
        };

        let mut list = div()
            .id("instance-list")
            .w(px(240.))
            .h(px(330.))
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .border_color(glass(BORDER_SOFT(), 0xCC))
            .bg(glass(PANEL(), 0xBB))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scrollbar();
        if self.data.instances.is_empty() {
            list = list.child(
                div()
                    .p(px(8.))
                    .text_xs()
                    .text_color(rgb(MUTED()))
                    .child("暂无实例"),
            );
        }
        for inst in &self.data.instances {
            let ini = inst.ini_path.clone();
            let active = ini == self.selected;
            let current = inst.is_current;
            list = list.child(
                div()
                    .id(ElementId::Name(format!("instance-row-{}", inst.name).into()))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(format!(
                        "实例 {}（{}）",
                        inst.name,
                        if current { "当前" } else { "未激活" }
                    ))
                    .min_h(px(34.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                    .when(!active, |d| d.hover(|s| s.bg(glass(HOVER(), 0xB8))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_medium()
                                    .text_color(rgb(if active { ON_SELECT() } else { TEXT() }))
                                    .child(inst.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(rgb(MUTED()))
                                    .child(inst.base_directory.clone()),
                            ),
                    )
                    .when(current, |d| {
                        d.child(
                            div()
                                .px(px(5.))
                                .rounded(px(4.))
                                .bg(rgb(CYAN_BG()))
                                .text_size(px(10.))
                                .text_color(rgb(ACCENT_COLOR()))
                                .child("当前"),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = ini.clone();
                        this.prompt = None;
                        this.confirm_delete = false;
                        cx.notify();
                    })),
            );
        }

        let browse_btn = |id: &'static str,
                          label: &'static str,
                          listener: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>|
         -> AnyElement {
            div()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(label.to_owned())
                .h(px(30.))
                .px(px(10.))
                .flex_none()
                .rounded(px(6.))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x66))
                .bg(glass(PANEL(), 0xCC))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .font_medium()
                .text_color(rgb(ACCENT_COLOR()))
                .cursor_pointer()
                .hover(|s| s.bg(glass(CYAN_BG(), 0xCC)))
                .child(label)
                .on_click(listener)
                .into_any_element()
        };

        let prompt = self.prompt;
        let prompt_row: AnyElement = if let Some(kind) = prompt {
            let (title, confirm_label) = match kind {
                InstancePrompt::Create => ("创建新实例", "确认创建"),
                InstancePrompt::Rename => ("实例新名称", "确认重命名"),
                InstancePrompt::EditGamePath => ("游戏根目录（SkyrimSE.exe 所在目录）", "保存游戏根目录"),
            };
            let mut form = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x66))
                .bg(glass(CYAN_BG(), 0x88))
                .p(px(10.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_semibold()
                        .text_color(rgb(ACCENT_COLOR()))
                        .child(title),
                );
            if kind == InstancePrompt::Create {
                form = form
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .child("实例名称"),
                            )
                            .child(
                                div()
                                    .id("manager-prompt-input")
                                    .w_full()
                                    .test_support()
                                    .child(Input::new(&self.input).aria_label("实例名称")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .child("数据目录（mods / profiles / overwrite / downloads 等均存放在此）"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .id("manager-data-dir-input")
                                            .test_support()
                                            .child(Input::new(&self.data_dir_input).aria_label("实例数据目录")),
                                    )
                                    .child(browse_btn(
                                        "instance-btn-browse-data",
                                        "浏览…",
                                        Box::new(cx.listener(|this, _, window, cx| {
                                            let current = this.data_dir_input.read(cx).value().to_string();
                                            this.browse_folder(
                                                mossc_app::InstanceFolderKind::DataDir,
                                                current,
                                                window,
                                                cx,
                                            );
                                        })),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED()))
                                    .child("游戏根目录（包含游戏本体 exe，例如 SkyrimSE.exe）"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .id("manager-game-path-input")
                                            .test_support()
                                            .child(Input::new(&self.game_path_input).aria_label("游戏根目录")),
                                    )
                                    .child(browse_btn(
                                        "instance-btn-browse-game",
                                        "浏览…",
                                        Box::new(cx.listener(|this, _, window, cx| {
                                            let current = this.game_path_input.read(cx).value().to_string();
                                            this.browse_folder(
                                                mossc_app::InstanceFolderKind::GameDir,
                                                current,
                                                window,
                                                cx,
                                            );
                                        })),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child("新数据目录会自动补齐 mods / profiles / overwrite / downloads 等文件夹并创建空档案；也可选择已有整合包的数据目录直接复用。多个实例可共用同一份游戏，也可各自指向不同版本的游戏。"),
                    );
            } else {
                form = form
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED()))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("manager-prompt-input")
                            .test_support()
                            .child(Input::new(&self.input).aria_label("实例设置输入")),
                    );
            }
            let form = form.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("instance-prompt-confirm")
                            .test_support()
                            .role(Role::Button)
                            .aria_label(confirm_label)
                            .h(px(30.))
                            .px(px(14.))
                            .rounded(px(6.))
                            .bg(rgb(ACCENT_COLOR()))
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgb(ON_PRIMARY()))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.88))
                            .child(confirm_label)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let value = this.input.read(cx).value().trim().to_owned();
                                let cmd = match this.prompt {
                                    Some(InstancePrompt::Create) => AppCommand::CreateInstance {
                                        name: value,
                                        data_dir: this.data_dir_input.read(cx).value().trim().to_owned(),
                                        game_path: this.game_path_input.read(cx).value().trim().to_owned(),
                                    },
                                    Some(InstancePrompt::Rename) => AppCommand::RenameInstance {
                                        ini_path: this.selected.clone(),
                                        new_name: value,
                                    },
                                    Some(InstancePrompt::EditGamePath) => {
                                        AppCommand::UpdateInstanceGamePath {
                                            ini_path: this.selected.clone(),
                                            game_path: value,
                                        }
                                    }
                                    None => return,
                                };
                                let v = this.view.clone();
                                v.update(cx, |w, cx| w.dispatch(cmd, window, cx));
                                this.prompt = None;
                                this.sync_from_view(cx);
                            })),
                    )
                    .child(
                        div()
                            .id("instance-prompt-cancel")
                            .test_support()
                            .role(Role::Button)
                            .aria_label(tr_static("取消"))
                            .h(px(30.))
                            .px(px(12.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(glass(BORDER_SOFT(), 0xCC))
                            .text_size(px(12.))
                            .text_color(rgb(TEXT()))
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(HOVER(), 0xCC)))
                            .child(tr_static("取消"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prompt = None;
                                cx.notify();
                            })),
                    ),
            );
            form.into_any_element()
        } else {
            div().into_any_element()
        };

        let field_row = |label: &'static str, value: String| -> AnyElement {
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(76.))
                        .flex_none()
                        .pt(px(4.))
                        .text_size(px(11.5))
                        .text_color(rgb(MUTED()))
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(glass(BORDER_SOFT(), 0xAA))
                        .bg(glass(PANEL(), 0x99))
                        .px(px(8.))
                        .py(px(5.))
                        .text_size(px(12.))
                        .text_color(rgb(TEXT()))
                        .whitespace_normal()
                        .child(value),
                )
                .into_any_element()
        };

        let left_col = div()
            .w(px(240.))
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(top_btn(
                        "instance-btn-create",
                        tr_static("创建新实例"),
                        true,
                        false,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.begin_prompt(InstancePrompt::Create, String::new(), window, cx);
                        })),
                    )),
            )
            .child(list)
            .child(
                div()
                    .id("instance-what-is")
                    .test_support()
                    .w_full()
                    .text_xs()
                    .line_height(px(16.))
                    .text_color(rgb(MUTED()))
                    .whitespace_normal()
                    .child("什么是实例？一个实例 = 独立的数据目录 + 游戏根目录 + 配置档案/可执行程序设置。MOSSC 软件本体不保存任何游戏文件或模组文件，所有数据都放在实例所选的数据目录中；为不同整合包创建不同实例并选择不同数据目录即可分开管理，多个实例可共用同一份游戏，也可各自指向不同版本的游戏。"),
            );

        let right_col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(7.))
            .when_some(selected.as_ref(), |d, inst| {
                let ini = inst.ini_path.clone();
                let name_initial = inst.name.clone();
                let game_initial = inst.game_path.clone();
                d.child(field_row(
                    "管理游戏",
                    inst.game_name.clone(),
                ))
                .child(field_row(
                    "游戏根目录",
                    if inst.game_path.trim().is_empty() {
                        "（未设置）".to_owned()
                    } else {
                        inst.game_path.clone()
                    },
                ))
                .child(field_row(
                    "游戏本体程序",
                    if inst.game_executable.trim().is_empty() {
                        "（未找到游戏本体程序；请确认游戏根目录包含对应版本主程序，如 SkyrimSE.exe）".to_owned()
                    } else {
                        format!(
                            "{}（{}）",
                            inst.game_executable,
                            if std::path::Path::new(&inst.game_executable).is_file() {
                                "存在"
                            } else {
                                "缺失"
                            }
                        )
                    },
                ))
                .child(field_row(
                    "软件数据目录",
                    inst.base_directory.clone(),
                ))
                .child(field_row(
                    "当前配置档案",
                    if inst.selected_profile.trim().is_empty() {
                        "（默认）".to_owned()
                    } else {
                        inst.selected_profile.clone()
                    },
                ))
                .child(field_row(
                    "实例配置",
                    inst.ini_path.clone(),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(top_btn(
                            "instance-btn-rename",
                            tr_static("重命名"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.begin_prompt(InstancePrompt::Rename, name_initial.clone(), window, cx);
                            })),
                        ))
                        .child(top_btn(
                            "instance-btn-edit-game-path",
                            tr_static("浏览游戏位置"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.begin_prompt(InstancePrompt::EditGamePath, game_initial.clone(), window, cx);
                            })),
                        ))
                        .child(top_btn(
                            "instance-btn-open-ini",
                            tr_static("打开配置"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                let path = ini.clone();
                                let v = this.view.clone();
                                v.update(cx, |w, cx| w.dispatch(AppCommand::OpenInstanceIni(path), window, cx));
                            })),
                        ))
                        .child(top_btn(
                            "instance-btn-delete",
                            if self.confirm_delete { "再次点击确认删除" } else { "删除实例..." },
                            false,
                            is_current,
                            Box::new(cx.listener(|this, _, window, cx| {
                                if !this.confirm_delete {
                                    this.confirm_delete = true;
                                    cx.notify();
                                    return;
                                }
                                let path = this.selected.clone();
                                this.confirm_delete = false;
                                let v = this.view.clone();
                                v.update(cx, |w, cx| w.dispatch(AppCommand::DeleteInstance(path), window, cx));
                                this.sync_from_view(cx);
                            })),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED()))
                                .child("实例游戏配置（与 MOSSC.ini 同目录的 game-config/）："),
                        )
                        .child(top_btn(
                            "instance-btn-ini-skyrim",
                            tr_static("编辑 Skyrim.ini"),
                            false,
                            false,
                            Box::new(cx.listener(|this, _, window, cx| {
                                let v = this.view.clone();
                                v.update(cx, |w, cx| {
                                    w.dispatch(
                                        AppCommand::LoadGameIni { file: GameIniFile::Skyrim },
                                        window,
                                        cx,
                                    )
                                });
                            })),
                        ))
                        .child(top_btn(
                            "instance-btn-ini-prefs",
                            tr_static("编辑 SkyrimPrefs.ini"),
                            false,
                            false,
                            Box::new(cx.listener(|this, _, window, cx| {
                                let v = this.view.clone();
                                v.update(cx, |w, cx| {
                                    w.dispatch(
                                        AppCommand::LoadGameIni { file: GameIniFile::SkyrimPrefs },
                                        window,
                                        cx,
                                    )
                                });
                            })),
                        ))
                        .child(top_btn(
                            "instance-btn-ini-custom",
                            tr_static("编辑 SkyrimCustom.ini"),
                            false,
                            false,
                            Box::new(cx.listener(|this, _, window, cx| {
                                let v = this.view.clone();
                                v.update(cx, |w, cx| {
                                    w.dispatch(
                                        AppCommand::LoadGameIni { file: GameIniFile::SkyrimCustom },
                                        window,
                                        cx,
                                    )
                                });
                            })),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child(if is_current {
                                "这是当前正在使用的实例，不能删除。"
                            } else {
                                "删除仅移除管理器登记（instance 下的实例配置），不会删除数据目录中的模组、配置档案与存档。"
                            }),
                    )
                    .child(
                        {
                            let ini = self.selected.clone();
                            top_btn(
                                "instance-btn-switch",
                                tr_static("切换到此实例"),
                                true,
                                !has_selected || is_current,
                                Box::new(cx.listener(move |this, _, window, cx| {
                                    let path = ini.clone();
                                    let v = this.view.clone();
                                    v.update(cx, |w, cx| w.dispatch(AppCommand::SwitchInstance(path), window, cx));
                                    this.sync_from_view(cx);
                                })),
                            )
                        },
                    ),
            );

        div()
            .w_full()
            .max_h(px(580.))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(prompt_row)
            .child(
                div()
                    .id("instance-philosophy-note")
                    .test_support()
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x44))
                    .bg(glass(CYAN_BG(), 0x66))
                    .px(px(10.))
                    .py(px(7.))
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(TEXT()))
                    .whitespace_normal()
                    .child("设计理念：MOSSC 软件本体不保存任何游戏文件和模组文件，所有数据都位于用户为实例选择的数据目录中。每个实例可绑定不同数据目录与游戏根目录，分开管理不同整合包或不同版本的游戏，而管理器程序只需一份。"),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(left_col)
                    .child(right_col),
            )
    }
}
