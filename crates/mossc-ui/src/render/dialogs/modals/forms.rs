//! 输入类弹窗：新建/重命名、Meta 信息、档案 INI 编辑与可执行程序配置。

use super::super::*;

impl MosscWindow {
    pub(crate) fn open_new_mod_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs.mod_name
            .update(cx, |s, cx| s.set_value("", window, cx));
        let input = self.inputs.mod_name.clone();
        self.set_dialog_and_open(
            ActiveDialog::NewMod,
            tr_static("新建模组"),
            tr_static("创建"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_medium().child("模组名称"))
                    .child(
                        div()
                            .id("mod-name-input")
                            .test_support()
                            .child(Input::new(&input).aria_label("模组名称")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("将在模组目录创建同名空文件夹，并把新模组追加启用写入 modlist.txt；不会复制任何文件。"),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn open_new_separator_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs.sep_name
            .update(cx, |s, cx| s.set_value("", window, cx));
        let input = self.inputs.sep_name.clone();
        self.set_dialog_and_open(
            ActiveDialog::NewSeparator,
            tr_static("新建分组符"),
            tr_static("创建"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_medium().child("分组符名称"))
                    .child(
                        div()
                            .id("sep-name-input")
                            .test_support()
                            .child(Input::new(&input).aria_label("分组符名称")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("名称末尾会自动补 `_separator`，同时写入 modlist.txt 并在 mods 下创建同名占位目录（含 meta.ini）。"),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn open_rename_separator_dialog(
        &mut self,
        id: i64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let base = name.strip_suffix("_separator").unwrap_or(name);
        self.inputs.sep_name
            .update(cx, |s, cx| s.set_value(base, window, cx));
        let input = self.inputs.sep_name.clone();
        self.set_dialog_and_open(
            ActiveDialog::RenameSeparator { id },
            tr_static("重命名分组符"),
            tr_static("保存"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_medium().child("分组符名称"))
                    .child(Input::new(&input).aria_label("分组符名称"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("名称末尾会自动补 `_separator`。"),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    /// 重命名普通模组（复用分组符输入框 sep_name，打开时预填当前名称）。
    pub(crate) fn open_rename_mod_dialog(
        &mut self,
        id: i64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs
            .sep_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        let input = self.inputs.sep_name.clone();
        self.set_dialog_and_open(
            ActiveDialog::RenameMod { id },
            tr_static("重新命名"),
            tr_static("保存"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_medium().child("模组名称"))
                    .child(
                        div()
                            .id("mod-rename-input")
                            .test_support()
                            .child(Input::new(&input).aria_label("模组名称")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("将同时重命名模组文件夹与 modlist.txt 中的条目；不会改动文件内容。"),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn open_meta_dialog(
        &mut self,
        id: i64,
        name: String,
        version: String,
        notes: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs.meta_version
            .update(cx, |s, cx| s.set_value(version.as_str(), window, cx));
        self.inputs.meta_notes
            .update(cx, |s, cx| s.set_value(notes.as_str(), window, cx));
        let version_input = self.inputs.meta_version.clone();
        let notes_input = self.inputs.meta_notes.clone();
        self.set_dialog_and_open(
            ActiveDialog::Meta { id, name: name.clone() },
            tr_static("编辑版本与备注"),
            tr_static("保存"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .child(div().text_sm().font_medium().child(format!("模组：{name}")))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().font_medium().child(tr_static("版本")))
                            .child(Input::new(&version_input).aria_label("版本")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().font_medium().child(tr_static("备注")))
                            .child(
                                Textarea::new(&notes_input)
                                    .h(px(140.))
                                    .aria_label("备注"),
                            ),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    /// 打开批量元数据编辑弹窗：对所选模组统一设置版本与备注（留空即清空）。
    pub(crate) fn open_batch_meta_dialog(
        &mut self,
        ids: Vec<i64>,
        version: String,
        notes: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs.meta_version
            .update(cx, |s, cx| s.set_value(version.as_str(), window, cx));
        self.inputs.meta_notes
            .update(cx, |s, cx| s.set_value(notes.as_str(), window, cx));
        let version_input = self.inputs.meta_version.clone();
        let notes_input = self.inputs.meta_notes.clone();
        let count = ids.len();
        self.set_dialog_and_open(
            ActiveDialog::BatchMeta { ids },
            tr_static("批量编辑版本与备注"),
            tr_static("保存"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(format!("将所选 {count} 个模组的版本与备注统一设为以下内容（留空即清空）：")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().font_medium().child(tr_static("版本")))
                            .child(Input::new(&version_input).aria_label("版本")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().font_medium().child(tr_static("备注")))
                            .child(
                                Textarea::new(&notes_input)
                                    .h(px(140.))
                                    .aria_label("备注"),
                            ),
                    )
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    /// 打开档案 INI（Skyrim.ini / SkyrimPrefs.ini）受控编辑弹窗：显示原文多行编辑框，
    /// 确认时由 SaveGameIni 原子写回，未识别节/键与注释原样保留。
    pub(crate) fn open_game_ini_dialog(
        &mut self,
        data: GameIniEditorData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(tr_static("在此输入 INI 内容…"));
            s.set_value(data.content.as_str(), window, cx);
            s
        });
        self.game_ini_editor = Some(editor.clone());
        let title: &'static str = match data.file {
            GameIniFile::Skyrim => tr_static("编辑 Skyrim.ini"),
            GameIniFile::SkyrimPrefs => tr_static("编辑 SkyrimPrefs.ini"),
            GameIniFile::SkyrimCustom => tr_static("编辑 SkyrimCustom.ini"),
        };
        let heading = format!(
            "{}：{} · {}{}",
            tr_static("实例"),
            data.instance,
            data.file.file_name(),
            if data.exists {
                ""
            } else {
                tr_static("（文件尚不存在，保存后创建）")
            }
        );
        let path_note = format!("{}：{}", tr_static("文件"), data.path);
        let help = tr_static("仅编辑当前实例 game-config 下的该文件；未识别的节、键与注释保持原样，保存时保留原编码与行尾。");
        let file = data.file;
        self.set_dialog_and_open(
            ActiveDialog::GameIni { file },
            title,
            tr_static("保存"),
            false,
            move |_w, _cx| {
                let editor = editor.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_medium().child(heading.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child(path_note.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(help),
                    )
                    .child(
                        div()
                            .id("profile-ini-editor")
                            .test_support()
                            .child(
                                Textarea::new(&editor)
                                    .h(px(360.))
                                    .aria_label(title),
                            ),
                    )
                    .into_any_element()
            },
            Some(720.),
            window,
            cx,
        );
    }

    pub(crate) fn open_exec_dialog(
        &mut self,
        data: ExecutableEditorData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs.exe_title
            .update(cx, |s, cx| s.set_value(data.title.as_str(), window, cx));
        self.inputs.exe_binary
            .update(cx, |s, cx| s.set_value(data.binary.as_str(), window, cx));
        self.inputs.exe_args
            .update(cx, |s, cx| s.set_value(data.arguments.as_str(), window, cx));
        self.inputs.exe_workdir.update(cx, |s, cx| {
            s.set_value(data.working_directory.as_str(), window, cx)
        });
        self.inputs.exe_output.update(cx, |s, cx| {
            s.set_value(data.output_mod.as_deref().unwrap_or(""), window, cx)
        });
        let title = self.inputs.exe_title.clone();
        let binary = self.inputs.exe_binary.clone();
        let args = self.inputs.exe_args.clone();
        let workdir = self.inputs.exe_workdir.clone();
        let output = self.inputs.exe_output.clone();
        let is_new = data.index.is_none();
        let index_opt = data.index;
        let initial_title = data.title.clone();
        let keep_offset = matches!(self.dialog, Some(ActiveDialog::Executable { .. }))
            .then_some(self.dialog_offset);
        // 左侧展示实例中的全部可执行程序（而不仅是当前选中的那一项）。
        let exe_items: Vec<(usize, String, String)> = self
            .state
            .as_ref()
            .map(|s| {
                s.executables
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (i, e.title.clone(), e.binary.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let selected_exe = self
            .state
            .as_ref()
            .and_then(|s| s.selected_executable)
            .or(index_opt)
            .unwrap_or(0);
        let list_view = cx.entity();
        let suggest_view = cx.entity();
        let suggest_open_flag = self.exe_output_suggest_open.clone();
        suggest_open_flag.set(false);
        // 供“输出到模组”输入联想：当前所有普通模组名（渲染对话框时不能回读视图状态，故提前快照）。
        let mod_names: Vec<String> = self
            .state
            .as_ref()
            .map(|s| {
                s.mods
                    .iter()
                    .filter(|m| matches!(m.kind, ModKind::Enabled | ModKind::Disabled))
                    .map(|m| m.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        self.set_dialog_and_open(
            ActiveDialog::Executable { index: index_opt, title: data.title.clone() },
            if is_new {
                tr_static("添加可执行程序")
            } else {
                tr_static("编辑可执行程序")
            },
            if is_new { tr_static("添加") } else { tr_static("保存") },
            false,
            move |_w, _cx| {
                let suggest_open = suggest_open_flag.get();
                let query = output.read(_cx).value().trim().to_string();
                let q = query.to_lowercase();
                let matches: Vec<String> = if suggest_open && !q.is_empty() {
                    mod_names
                        .iter()
                        .filter(|name| name.to_lowercase().contains(&q))
                        .take(8)
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                let mut output_area = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().font_medium().child("输出到模组（可输入筛选，或点选匹配模组）"))
                    .child(
                        div()
                            .id("exe-output-input")
                            .test_support()
                            .child(Input::new(&output).aria_label("输出到模组")),
                    );
                if !matches.is_empty() {
                    let rows = matches.into_iter().enumerate().map(|(i, name)| {
                        let v = suggest_view.clone();
                        let click_name = name.clone();
                        let open_flag = suggest_open_flag.clone();
                        div()
                            .id(ElementId::Name(format!("exe-output-suggestion-{i}").into()))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                            .child(name)
                            .on_click(move |_, window, cx| {
                                let n = click_name.clone();
                                open_flag.set(false);
                                v.update(cx, |this, cx| {
                                    this.inputs.exe_output.update(cx, |state, cx| {
                                        state.set_value(n.as_str(), window, cx)
                                    });
                                    cx.notify();
                                });
                            })
                    });
                    output_area = output_area.child(
                        div()
                            .id("exe-output-suggestions")
                            .test_support()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .p(px(4.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(OUTLINE()))
                            .bg(rgb(PANEL()))
                            .max_h(px(230.))
                            .overflow_hidden()
                            .children(rows),
                    );
                } else if suggest_open && !q.is_empty() {
                    output_area = output_area.child(
                        div()
                            .id("exe-output-no-match")
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("没有匹配的模组"),
                    );
                }
                let mut list = div()
                    .id("exe-program-list")
                    .test_support()
                    .w(px(220.))
                    .flex_shrink_0()
                    .max_h(px(430.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(4.))
                    .rounded(px(m3::SHAPE_M))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0xCC))
                    .bg(glass(PANEL(), 0x99))
                    .child(
                        div()
                            .id("exe-program-list-header")
                            .test_support()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .px(px(6.))
                            .py(px(4.))
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .text_color(rgb(MUTED()))
                                    .child(format!("全部程序（{}）", exe_items.len())),
                            )
                            .child({
                                let add_view = list_view.clone();
                                Button::new("exe-add-program")
                                    .outline()
                                    .compact()
                                    .rounded(px(m3::SHAPE_FULL))
                                    .icon(IconName::Plus)
                                    .label(tr_static("添加程序"))
                                    .on_click(move |_, window, cx| {
                                        let v = add_view.clone();
                                        v.update(cx, |this, cx| {
                                            this.dispatch(
                                                AppCommand::BrowseExecutableBinary(None),
                                                window,
                                                cx,
                                            );
                                        });
                                    })
                            }),
                    );
                for (i, title, binary) in exe_items.clone() {
                    let is_active = Some(i) == index_opt;
                    let v = list_view.clone();
                    list = list.child(
                        div()
                            .id(ElementId::Name(format!("exe-list-item-{i}").into()))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(title.clone())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .cursor_pointer()
                            .when(is_active, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                            .when(!is_active, |d| d.hover(|s| s.bg(glass(HOVER(), 0xA6))))
                            .when(i == selected_exe && !is_active, |d| {
                                d.border_1().border_color(glass(BORDER_SOFT(), 0xCC))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(m3::TYPE_BODY_S))
                                            .font_medium()
                                            .text_color(if is_active {
                                                rgb(ACCENT_COLOR())
                                            } else {
                                                rgb(TEXT())
                                            })
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(m3::TYPE_LABEL_S))
                                            .text_color(rgb(MUTED()))
                                            .child(binary),
                                    ),
                            )
                            .on_click(move |_, window, cx| {
                                let v = v.clone();
                                v.update(cx, |this, cx| {
                                    this.dispatch(
                                        AppCommand::LoadExecutableEditor(i),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                let note_text = if is_new {
                    "填写标题与程序路径后点击“添加”；也可点击左侧“添加程序”从磁盘选择 .exe，或从左侧选择已有程序修改。输出到模组会写入当前 profile 的 custom_overwrites。"
                } else {
                    "从左侧选择程序后在此修改；保存仅应用当前选中的程序。输出到模组会写入当前 profile 的 custom_overwrites。"
                };
                let mut header_row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(note_text),
                    );
                if let Some(remove_idx) = index_opt {
                    let remove_view = list_view.clone();
                    let remove_title = initial_title.clone();
                    header_row = header_row.child(
                        Button::new("exe-remove-program")
                            .outline()
                            .compact()
                            .rounded(px(m3::SHAPE_FULL))
                            .icon(IconName::Trash)
                            .label(tr_static("卸载程序"))
                            .on_click(move |_, window, cx| {
                                let v = remove_view.clone();
                                let t = remove_title.clone();
                                v.update(cx, |this, cx| {
                                    this.open_confirm(
                                        PendingAction::RemoveExecutable {
                                            index: remove_idx,
                                            title: t,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                let right = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(header_row)
                    .child(Self::labeled_input("标题", &title))
                    .child(Self::labeled_input("程序路径", &binary))
                    .child(Self::labeled_input("启动参数", &args))
                    .child(Self::labeled_input("工作目录", &workdir))
                    .child(output_area)
                    .into_any_element();
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .w_full()
                    .child(list)
                    .child(right)
                    .into_any_element()
            },
            Some(860.),
            window,
            cx,
        );
        if let Some((dx, dy)) = keep_offset {
            self.dialog_offset = (dx, dy);
        }
    }
}
