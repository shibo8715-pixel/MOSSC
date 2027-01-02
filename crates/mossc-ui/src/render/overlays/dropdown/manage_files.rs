//! ManageFiles 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel.w(px(252.));
                let items: [(&'static str, &'static str, ExplorerTarget, bool); 11] = [
                    ("manage-files-game", "打开游戏文件夹", ExplorerTarget::GameFolder, false),
                    ("manage-files-mygames", "打开 My Games 文件夹", ExplorerTarget::MyGamesFolder, false),
                    ("manage-files-ini", "打开 INI 配置文件夹", ExplorerTarget::IniFolder, true),
                    ("manage-files-instance", "打开实例文件夹", ExplorerTarget::InstanceFolder, false),
                    ("manage-files-mods", "打开模组文件夹", ExplorerTarget::ModsFolder, false),
                    ("manage-files-profiles", "打开配置档案文件夹", ExplorerTarget::ProfilesFolder, false),
                    ("manage-files-downloads", "打开下载文件夹", ExplorerTarget::DownloadsFolder, true),
                    ("manage-files-themes", "打开主题文件夹", ExplorerTarget::ThemesFolder, false),
                    ("manage-files-languages", "打开语言文件夹", ExplorerTarget::LanguagesFolder, false),
                    ("manage-files-plugins", "打开插件文件夹", ExplorerTarget::PluginsFolder, false),
                    ("manage-files-logs", "打开日志文件夹", ExplorerTarget::LogsFolder, false),
                ];
                for (id, label, target, divider_after) in items {
                    panel = panel.child(
                        div()
                            .id(id)
                            .test_support()
                            .occlude()
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(m3::SHAPE_S))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                            .active(|s| s.bg(glass(SELECT_BG(), 0xA6)))
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_BODY_M))
                                    .text_color(rgb(TEXT()))
                                    .child(tr_static(label)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_dropdown = None;
                                this.dispatch(AppCommand::OpenExplorer(target.clone()), window, cx);
                            })),
                    );
                    if divider_after {
                        panel = panel.child(
                            div()
                                .h(px(1.))
                                .mx(px(8.))
                                .my(px(3.))
                                .bg(glass(BORDER_SOFT(), 0xB0)),
                        );
                    }
                }
        panel
    }
}