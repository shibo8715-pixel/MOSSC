//! MOSSC 主窗口入口（`mossc-ui`）。
//!
//! 支持从 N 网“模组管理器下载（Mod Manager Download）”通过 `nxm://` 协议启动：
//! - 启动时把当前 exe 注册为 `nxm` 协议处理程序（仅写 HKCU，无需管理员）；
//! - 若已有 MOSSC 实例在运行，则把 nxm 链接转发给已运行实例并直接退出，不重复开窗；
//! - 否则在本进程内启动监听并排队处理该链接，界面自动切到“下载”页展示进度。

#![windows_subsystem = "windows"]
#![recursion_limit = "256"]

use gpui_kit::*;

fn main() {
    // 作为 MOSSC 的“ModOrganizer.exe”兼容占位进程运行（由主程序复制自身到
    // cache/mo2-compat/ModOrganizer.exe 后带此参数启动）：主程序本身是 GUI 子系统，
    // 此分支不初始化 GPUI、不创建任何窗口，仅阻塞读取父进程管道直到关闭（EOF）后退出。
    if mossc_app::mo2_compat::run_shim_if_invoked() {
        return;
    }

    let root = mossc_app::default_data_root();
    let nxm_arg = mossc_app::nxm::find_nxm_arg(std::env::args().skip(1));

    if let Some(url) = nxm_arg.as_deref() {
        if mossc_ui::nxm_ipc::forward_to_running(url, &root) {
            return;
        }
    }

    // 每次启动都重新关联到当前 exe（用户移动程序目录后仍有效）。
    // 放到后台线程执行：直接走 Advapi32 注册表写入，不创建任何子进程/控制台窗口。
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::thread::Builder::new()
            .name("mossc-nxm-register".into())
            .spawn(move || {
                let _ = mossc_app::nxm::register_nxm_protocol(&exe);
            });
    }
    let _ = mossc_ui::nxm_ipc::start_listener(&root);
    if let Some(url) = nxm_arg {
        mossc_ui::nxm_ipc::push_pending(url);
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            mossc_ui::init(cx);
            let options = mossc_ui::window_options(cx);
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| mossc_ui::MosscWindow::new_default(window, cx))
            })
            .detach_and_log_err(cx);
        });
}