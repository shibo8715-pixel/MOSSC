//! 数据页签渲染：Data 树、搜索命中与虚拟数据树节点展开。

use super::*;

impl MosscWindow {
    pub(crate) fn render_data_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        // clone Arc（O(1)），避免渲染期间长期借用 state 与 cx.listener 冲突。
        let tree = state.data_tree.clone();
        let expanded = self.data_expanded.clone();
        let conflicts_only = self.data_conflicts_only;
        let query_raw = self.data_filter.trim().to_string();
        let query = query_raw.to_lowercase();
        let en = crate::i18n::is_en();

        let title_count = if query.is_empty() {
            let root_dirs = tree.roots.iter().filter(|n| n.is_dir).count();
            let root_files = tree.roots.len() - root_dirs;
            format!(
                "{}（{} 目录 · {} 文件 · 共 {} 文件{}）",
                if en { "Data" } else { "数据" },
                root_dirs,
                root_files,
                tree.total_files,
                if tree.total_conflicts > 0 {
                    format!("，冲突 {}", tree.total_conflicts)
                } else {
                    String::new()
                }
            )
        } else {
            format!(
                "{}（{}）",
                if en { "Data · search" } else { "数据 · 搜索结果" },
                query_raw
            )
        };

        let mut col = div()
            .id("data-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .px(px(16.))
            .py(px(12.))
            .gap(px(8.))
            .child(section_header(
                IconName::Database,
                title_count,
                Some(tr_static(
                    "虚拟 Data 目录树：游戏本体 → 已启用模组（低→高）→ Overwrite；默认只展开根级条目，点击文件夹查看下一层。已隐藏插件（ESM/ESP/ESL）与封装包（BSA/BA2），它们分别显示在“插件”和“封装包”页。",
                ).to_owned()),
                Some(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            Button::new("btn-data-conflicts-only")
                                .outline()
                                .compact()
                                .rounded(px(m3::SHAPE_FULL))
                                .icon(if conflicts_only {
                                    IconName::Check
                                } else {
                                    IconName::TriangleAlert
                                })
                                .label(tr_static("仅冲突"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.data_conflicts_only = !this.data_conflicts_only;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ),
            ))
            .child(
                div()
                    .h(px(34.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .rounded(px(m3::SHAPE_FULL))
                    .bg(glass(PANEL(), 0xC8))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0xCC))
                    .shadow_sm()
                    .child(
                        Icon::new(IconName::Search)
                            .w(px(15.))
                            .h(px(15.))
                            .text_color(rgb(MUTED())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                let focused = this
                                    .inputs
                                    .data_filter
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window);
                                if focused {
                                    window.blur(cx);
                                    cx.notify();
                                }
                            }))
                            .child(Input::new(&self.inputs.data_filter).aria_label("筛选数据文件")),
                    ),
            );

        let mut rows: Vec<AnyElement> = Vec::new();
        let truncated;
        if query.is_empty() {
            const MAX_VISIBLE_DATA_ROWS: usize = 400;
            let mut visible: Vec<(usize, &mossc_app::VirtualDataNode)> = Vec::new();
            collect_visible_data_nodes(
                &tree.roots,
                0,
                &expanded,
                conflicts_only,
                &mut visible,
                MAX_VISIBLE_DATA_ROWS,
            );
            truncated = visible.len() >= MAX_VISIBLE_DATA_ROWS;
            if visible.is_empty() {
                col = col.child(empty_state(tr_static(if tree.total_files == 0 {
                    "虚拟 Data 为空（游戏本体 Data 与已启用模组均未发现文件）"
                } else {
                    "没有符合条件的条目"
                })));
            }
            for (depth, node) in visible {
                rows.push(self.render_data_tree_row(node, depth, &expanded, cx));
            }
        } else {
            const MAX_SEARCH_HITS: usize = 200;
            let mut hits: Vec<DataSearchHit> = Vec::new();
            collect_data_search_hits(
                &tree.roots,
                &query,
                conflicts_only,
                &mut hits,
                MAX_SEARCH_HITS,
            );
            truncated = hits.len() >= MAX_SEARCH_HITS;
            if hits.is_empty() {
                col = col.child(empty_state(tr_static("没有匹配筛选条件的数据条目")));
            }
            for (ix, hit) in hits.into_iter().enumerate() {
                let is_overwrite = hit.source == "Overwrite";
                let menu_path = hit.path.clone();
                let menu_source = hit.source.clone();
                let menu_is_dir = hit.is_dir;
                let menu_view = cx.entity();
                let file_icon = if hit.is_dir {
                    IconName::Folder
                } else {
                    data_file_icon_name(&hit.path)
                };
                let file_icon_color = if hit.is_dir || is_program_file_name(&hit.path) {
                    ACCENT_COLOR()
                } else {
                    MUTED()
                };
                rows.push(
                    div()
                        .id(ElementId::Name(format!("data-match-{ix}").into()))
                        .test_support()
                        .min_h(px(42.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(12.))
                        .py(px(5.))
                        .rounded(px(m3::SHAPE_S))
                        .when(is_overwrite, |d| d.bg(glass(CYAN_BG(), 0xCC)))
                        .when(!is_overwrite, |d| d.bg(glass(PANEL(), 0x66)))
                        .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                        .child(
                            Icon::new(file_icon)
                                .w(px(16.))
                                .h(px(16.))
                                .flex_shrink_0()
                                .text_color(rgb(file_icon_color)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .font_medium()
                                        .text_color(rgb(TEXT()))
                                        .child(hit.path.clone()),
                                )
                                .when(!hit.is_dir, |d| {
                                    d.child(
                                        div()
                                            .text_size(px(m3::TYPE_BODY_S))
                                            .text_color(rgb(MUTED()))
                                            .child(format!("来源：{}", hit.source)),
                                    )
                                }),
                        )
                        .when(hit.conflict, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(glass(WARN(), 0x33))
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .font_medium()
                                    .text_color(rgb(WARN()))
                                    .child(if hit.is_dir {
                                        format!("冲突 {}", hit.conflict_count)
                                    } else {
                                        format!("覆盖 ×{}", hit.providers)
                                    }),
                            )
                        })
                        .context_menu(move |menu, _, _| {
                            build_data_context_menu(
                                menu,
                                menu_view.clone(),
                                menu_path.clone(),
                                menu_source.clone(),
                                menu_is_dir,
                                false,
                            )
                        })
                        .into_any_element(),
                );
            }
        }

        if truncated {
            col = col.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(m3::SHAPE_S))
                    .bg(glass(WARN(), 0x1F))
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(WARN()))
                    .child(tr_static("条目过多，仅显示前一部分；请展开具体文件夹或输入关键词缩小范围。")),
            );
        }

        let data_list = div()
            .id("data-list")
            .flex()
            .flex_col()
            .w_full()
            .gap(px(2.))
            .pb(px(6.))
            .children(rows);
        col = col.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(
                    div()
                        .id("data-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.data_scroll)
                        .child(data_list),
                )
                .child(self.render_aux_scrollbar(AuxScroll::Data, cx)),
        );
        col.into_any_element()
    }

    fn render_data_tree_row(
        &self,
        node: &mossc_app::VirtualDataNode,
        depth: usize,
        expanded: &HashSet<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lower = node.path.to_ascii_lowercase();
        let indent = px(12. + depth as f32 * 16.);
        let menu_view = cx.entity();
        let menu_path = node.path.clone();
        if node.is_dir {
            let is_open = expanded.contains(&lower);
            let path_toggle = lower.clone();
            let path_clone = path_toggle.clone();
            let ow = node.source == "Overwrite";
            let is_open_for_menu = is_open;
            return div()
                .id(ElementId::Name(format!("data-node-{lower}").into()))
                .test_support()
                .min_h(px(38.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(indent)
                .pr(px(12.))
                .py(px(4.))
                .rounded(px(m3::SHAPE_S))
                .when(ow, |d| d.bg(glass(CYAN_BG(), 0xCC)))
                .when(!ow, |d| d.bg(glass(PANEL(), 0x66)))
                .hover(|s| s.bg(glass(HOVER(), 0xA6)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.data_expanded.remove(&path_clone) {
                        this.data_expanded.insert(path_clone.clone());
                    }
                    cx.notify();
                }))
                .context_menu(move |menu, _, _| {
                    build_data_context_menu(
                        menu,
                        menu_view.clone(),
                        menu_path.clone(),
                        String::new(),
                        true,
                        is_open_for_menu,
                    )
                })
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .w(px(14.))
                    .h(px(14.))
                    .flex_shrink_0()
                    .text_color(rgb(MUTED())),
                )
                .child(
                    Icon::new(if is_open {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    })
                    .w(px(17.))
                    .h(px(17.))
                    .flex_shrink_0()
                    .text_color(rgb(ACCENT_COLOR())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_medium()
                        .text_color(rgb(TEXT()))
                        .child(node.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(m3::TYPE_LABEL_S))
                        .text_color(rgb(MUTED()))
                        .child(format!("{} 文件", node.file_count)),
                )
                .when(node.conflict_count > 0, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(7.))
                            .py(px(1.))
                            .rounded(px(m3::SHAPE_FULL))
                            .bg(glass(WARN(), 0x33))
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .text_color(rgb(WARN()))
                            .child(format!("冲突 {}", node.conflict_count)),
                    )
                })
                .into_any_element();
        }
        let is_overwrite = node.source == "Overwrite";
        let is_game = node.source == "游戏本体";
        let program_icon = is_program_file_name(&node.name);
        let file_icon = data_file_icon_name(&node.name);
        let file_icon_color = if program_icon {
            ACCENT_COLOR()
        } else if is_overwrite {
            ACCENT_COLOR()
        } else {
            MUTED()
        };
        let file_source = node.source.clone();
        div()
            .id(ElementId::Name(format!("data-node-{lower}").into()))
            .test_support()
            .min_h(px(36.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(indent)
            .pr(px(12.))
            .py(px(3.))
            .rounded(px(m3::SHAPE_S))
            .when(is_overwrite, |d| d.bg(glass(CYAN_BG(), 0xCC)))
            .when(!is_overwrite, |d| d.bg(glass(PANEL(), 0x4D)))
            .when(node.conflict, |d| d.border_1().border_color(glass(WARN(), 0x99)))
            .hover(|s| s.bg(glass(HOVER(), 0xA6)))
            .context_menu(move |menu, _, _| {
                build_data_context_menu(
                    menu,
                    menu_view.clone(),
                    menu_path.clone(),
                    file_source.clone(),
                    false,
                    false,
                )
            })
            .child(div().w(px(14.)).flex_shrink_0())
            .child(
                Icon::new(file_icon)
                    .w(px(16.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .text_color(rgb(file_icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(TEXT()))
                    .when(is_overwrite, |d| d.text_color(rgb(ON_TINT())))
                    .child(node.name.clone()),
            )
            .when(node.conflict, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded(px(m3::SHAPE_FULL))
                        .bg(glass(WARN(), 0x33))
                        .text_size(px(m3::TYPE_LABEL_S))
                        .font_medium()
                        .text_color(rgb(WARN()))
                        .child(format!("覆盖 ×{}", node.providers)),
                )
            })
            .child(
                div()
                    .flex_none()
                    .max_w(px(150.))
                    .truncate()
                    .px(px(7.))
                    .py(px(1.))
                    .rounded(px(m3::SHAPE_FULL))
                    .bg(if is_overwrite {
                        glass(SELECT_BG(), 0xCC)
                    } else if is_game {
                        glass(BORDER_SOFT(), 0x66)
                    } else {
                        glass(CYAN_BG(), 0xCC)
                    })
                    .text_size(px(m3::TYPE_LABEL_S))
                    .text_color(rgb(if is_overwrite {
                        ON_SELECT()
                    } else if is_game {
                        MUTED()
                    } else {
                        ON_TINT()
                    }))
                    .child(node.source.clone()),
            )
            .into_any_element()
    }
}

/// 展开可见的虚拟 Data 节点（深度优先；只下钻已展开目录，默认根目录折叠）。
pub(super) fn collect_visible_data_nodes<'a>(
    nodes: &'a [mossc_app::VirtualDataNode],
    depth: usize,
    expanded: &HashSet<String>,
    conflicts_only: bool,
    out: &mut Vec<(usize, &'a mossc_app::VirtualDataNode)>,
    limit: usize,
) {
    for node in nodes {
        if out.len() >= limit {
            break;
        }
        if conflicts_only && !node.conflict {
            continue;
        }
        out.push((depth, node));
        if node.is_dir && expanded.contains(&node.path.to_ascii_lowercase()) {
            collect_visible_data_nodes(
                &node.children,
                depth + 1,
                expanded,
                conflicts_only,
                out,
                limit,
            );
        }
    }
}

pub(super) struct DataSearchHit {
    path: String,
    is_dir: bool,
    source: String,
    conflict: bool,
    providers: usize,
    conflict_count: usize,
}

/// 数据页文件图标：可执行程序（.exe）使用终端图标与主题色，便于和普通文件区分。
fn data_file_icon_name(name: &str) -> IconName {
    if is_program_file_name(name) {
        IconName::SquareTerminal
    } else {
        IconName::FileText
    }
}

/// 数据页条目右键菜单：实时预览、来源文件，程序文件额外提供“添加为可执行程序”。
fn build_data_context_menu(
    mut menu: PopupMenu,
    view: Entity<MosscWindow>,
    path: String,
    source: String,
    is_dir: bool,
    is_open: bool,
) -> PopupMenu {
    if is_dir {
        let v = view.clone();
        let p = path.to_ascii_lowercase();
        let label = if is_open {
            tr_static("折叠文件夹")
        } else {
            tr_static("展开文件夹")
        };
        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
            let v = v.clone();
            let p = p.clone();
            v.update(cx, |this, cx| {
                if !this.data_expanded.remove(&p) {
                    this.data_expanded.insert(p.clone());
                }
                cx.notify();
            });
        }));
        return menu.item(
            PopupMenuItem::new(tr_static("来源文件（虚拟目录无单一来源）")).disabled(true),
        );
    }
    let is_program = is_program_file_name(&path);
    let v = view.clone();
    let p = path.clone();
    let s = source.clone();
    menu = menu.item(
        PopupMenuItem::new(tr_static("实时预览")).on_click(move |_, window, cx| {
            let v = v.clone();
            let p = p.clone();
            let s = s.clone();
            v.update(cx, |this, cx| {
                this.dispatch(
                    AppCommand::LoadDataPreview { path: p, source: s },
                    window,
                    cx,
                );
            });
        }),
    );
    let v = view.clone();
    let p = path.clone();
    let s = source.clone();
    let source_missing = source.trim().is_empty() || source == "缺失";
    menu = menu.item(
        PopupMenuItem::new(tr_static("来源文件"))
            .disabled(source_missing)
            .on_click(move |_, window, cx| {
                let v = v.clone();
                let p = p.clone();
                let s = s.clone();
                v.update(cx, |this, cx| {
                    this.dispatch(
                        AppCommand::OpenExplorer(ExplorerTarget::DataSource {
                            path: p,
                            source: s,
                        }),
                        window,
                        cx,
                    );
                });
            }),
    );
    if is_program {
        let v = view.clone();
        let p = path.clone();
        let s = source.clone();
        menu = menu.item(
            PopupMenuItem::new(tr_static("添加为可执行程序")).on_click(move |_, window, cx| {
                let v = v.clone();
                let p = p.clone();
                let s = s.clone();
                v.update(cx, |this, cx| {
                    this.dispatch(
                        AppCommand::NewExecutableFromData { path: p, source: s },
                        window,
                        cx,
                    );
                });
            }),
        );
    }
    menu
}

/// 在整棵虚拟 Data 树中搜索路径（大小写不敏感），最多收集 `limit` 条。
pub(super) fn collect_data_search_hits(
    nodes: &[mossc_app::VirtualDataNode],
    query: &str,
    conflicts_only: bool,
    out: &mut Vec<DataSearchHit>,
    limit: usize,
) {
    for node in nodes {
        if out.len() >= limit {
            return;
        }
        if conflicts_only && !node.conflict {
            continue;
        }
        if node.path.to_lowercase().contains(query) {
            out.push(DataSearchHit {
                path: node.path.clone(),
                is_dir: node.is_dir,
                source: node.source.clone(),
                conflict: node.conflict,
                providers: node.providers,
                conflict_count: node.conflict_count,
            });
        }
        if node.is_dir {
            collect_data_search_hits(&node.children, query, conflicts_only, out, limit);
        }
    }
}
