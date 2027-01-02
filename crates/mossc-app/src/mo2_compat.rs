//! Faster Archives / MO2 兼容占位：主程序以 `compat-shim` 模式驻留为 `ModOrganizer.exe`，
//! 并在 `<数据根>/cache/mo2-compat/` 维护便携式 `ModOrganizer.ini` 与 `portable.txt`。
//!
//! 兼容占位是正式启动链路的组成部分：仅真实 GUI 启动受管程序时由服务层调用
//! [`Mo2CompatShim::ensure_async`] 在后台线程准备配置文件并创建占位进程，管理器退出或崩溃
//! （标准输入管道关闭）时占位进程自动退出；启动后还可调用 [`Mo2CompatShim::start_staging`]
//! 在后台预置主程序副本（只复制文件，不提前启动常驻进程）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

/// 兼容占位进程的启动参数：主程序入口在初始化 GPUI 前识别该参数并进入驻留循环。
pub const SHIM_ARG: &str = "compat-shim";

/// 判断单个命令行参数是否为兼容占位模式。
pub fn is_shim_arg(arg: &str) -> bool {
    arg == SHIM_ARG
}

/// 读取标准输入直到父进程关闭管道（EOF）或读取出错，用于兼容占位进程驻留。
fn shim_stdin_loop() {
    let mut buf = [0u8; 64];
    let mut stdin = std::io::stdin();
    loop {
        match std::io::Read::read(&mut stdin, &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

/// 若当前进程以 `compat-shim` 参数启动，则进入驻留循环并返回 `true`；否则立即返回 `false`。
///
/// 主程序入口应在初始化 GPUI 之前调用：占位模式不创建窗口、不写界面配置。
pub fn run_shim_if_invoked() -> bool {
    if !std::env::args().nth(1).as_deref().is_some_and(is_shim_arg) {
        return false;
    }
    shim_stdin_loop();
    true
}

fn windows_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

/// 生成供 `ModOrganizer.exe` 兼容占位进程读取的纯文本 `ModOrganizer.ini`。
/// Faster Archives 只解析普通文本值（不解析 MO2 的 `@ByteArray(...)`），因此这里直接写绝对路径。
pub fn ini_content(
    root: &Path,
    mods_dir: &Path,
    overwrite_dir: &Path,
    game_dir: &Path,
    profile_name: &str,
) -> String {
    let profiles_dir = root.join("profiles");
    format!(
        "[Settings]\r\nbase_directory={}\r\nmod_directory={}\r\noverwrite_directory={}\r\nprofiles_directory={}\r\n\r\n[General]\r\ngamePath={}\r\nselected_profile={}\r\n",
        windows_path(root),
        windows_path(mods_dir),
        windows_path(overwrite_dir),
        windows_path(&profiles_dir),
        windows_path(game_dir),
        profile_name.trim(),
    )
}

enum CompatOutcome {
    ConfigOnly,
    Spawned(Child),
}

/// 按主程序签名准备 `ModOrganizer.exe` 副本；签名未变化且副本存在时直接复用。
fn ensure_staged_exe(current: &Path, compat_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(compat_dir).map_err(|e| format!("无法创建兼容目录：{e}"))?;
    let compat_exe = compat_dir.join("ModOrganizer.exe");
    let source_meta = fs::metadata(current).map_err(|e| format!("无法读取主程序信息：{e}"))?;
    let modified_ns = source_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let signature = format!("{}\n{}\n{}", current.display(), source_meta.len(), modified_ns);
    let marker = compat_dir.join("shim-source.txt");
    let already_current = compat_exe.is_file()
        && fs::read_to_string(&marker)
            .map(|s| s == signature)
            .unwrap_or(false);
    if !already_current {
        match fs::copy(current, &compat_exe) {
            Ok(_) => {
                let _ = fs::write(&marker, signature.as_bytes());
            }
            Err(e) => {
                // 若旧占位程序正被上一管理器实例占用，保留旧文件继续使用；没有任何可用文件才报错。
                if !compat_exe.is_file() {
                    return Err(format!("复制兼容占位程序失败：{e}"));
                }
            }
        }
    }
    Ok(compat_exe)
}

fn write_compat_config(
    compat_dir: &Path,
    root: &Path,
    mods_dir: &Path,
    overwrite_dir: &Path,
    game_dir: &Path,
    profile_name: &str,
) -> Result<(), String> {
    fs::write(compat_dir.join("portable.txt"), b"\r\n")
        .map_err(|e| format!("写入 portable.txt 失败：{e}"))?;
    let ini = ini_content(root, mods_dir, overwrite_dir, game_dir, profile_name);
    fs::write(compat_dir.join("ModOrganizer.ini"), ini.as_bytes())
        .map_err(|e| format!("写入 ModOrganizer.ini 失败：{e}"))?;
    Ok(())
}

fn spawn_compat_child(compat_dir: &Path, compat_exe: &Path) -> Result<Child, String> {
    let mut cmd = Command::new(compat_exe);
    cmd.arg(SHIM_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(compat_dir);
    crate::platform::hide_console(&mut cmd);
    cmd.spawn()
        .map_err(|e| format!("无法启动兼容占位进程：{e}"))
}

/// 名为 `ModOrganizer.exe` 的隐藏兼容占位进程控制器。
///
/// 占位程序复制自当前主程序 exe（GUI 子系统），`compat-shim` 分支不初始化界面，
/// 因此不会像控制台子系统程序那样在 Windows 桌面上闪出 cmd 黑框。
/// 文件准备与进程创建都在独立线程完成，界面线程只轮询结果，不阻塞启动流程。
#[derive(Default)]
pub struct Mo2CompatShim {
    child: Option<Child>,
    pending: Option<Receiver<Result<CompatOutcome, String>>>,
    staging: Option<Receiver<Result<(), String>>>,
    cancel: Arc<AtomicBool>,
}

impl Mo2CompatShim {
    pub fn new() -> Self {
        Self::default()
    }

    /// 后台预置兼容占位程序副本（只复制文件，不启动进程）。
    /// 启动管理器后调用一次，使首次点击“运行”不必在启动链路中现拷约 30MB。
    pub fn start_staging(&mut self, root: &Path) {
        if self.child.is_some() || self.pending.is_some() || self.staging.is_some() {
            return;
        }
        let Ok(current) = std::env::current_exe() else {
            return;
        };
        let compat_dir = root.join("cache").join("mo2-compat");
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("mossc-mo2-stage".into())
            .spawn(move || {
                let _ = tx.send(ensure_staged_exe(&current, &compat_dir).map(|_| ()));
            });
        if spawned.is_ok() {
            self.staging = Some(rx);
        }
    }

    /// 在后台线程准备最新便携配置，并在占位进程尚未运行时创建它。
    ///
    /// 每次启动/切换实例后都可安全重复调用：源文件签名未变化时跳过约 30MB 的主程序复制，
    /// 旧占位文件被上一管理器实例占用时保留旧文件继续使用。调用方通过 [`Self::has_pending`]
    /// 与 [`Self::poll`] 获知完成结果。
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_async(
        &mut self,
        root: &Path,
        mods_dir: &Path,
        overwrite_dir: &Path,
        game_dir: &Path,
        profile_name: &str,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            return Ok(());
        }
        let child_alive = self
            .child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        if !child_alive {
            self.child = None;
        }
        let current = std::env::current_exe().map_err(|e| format!("无法定位主程序路径：{e}"))?;
        let compat_dir = root.join("cache").join("mo2-compat");
        let staging = self.staging.take();
        let config = (
            root.to_path_buf(),
            mods_dir.to_path_buf(),
            overwrite_dir.to_path_buf(),
            game_dir.to_path_buf(),
            profile_name.to_owned(),
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        self.cancel = cancel;
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("mossc-mo2-compat".into())
            .spawn(move || {
                let result = (|| -> Result<CompatOutcome, String> {
                    if let Some(staging_rx) = staging {
                        // 等待启动预置结束再写文件/启动进程，避免两个线程同时写同一副本。
                        let _ = staging_rx.recv();
                        if thread_cancel.load(Ordering::SeqCst) {
                            return Err("兼容占位准备已取消".into());
                        }
                    }
                    let compat_exe = if child_alive {
                        compat_dir.join("ModOrganizer.exe")
                    } else {
                        ensure_staged_exe(&current, &compat_dir)?
                    };
                    if thread_cancel.load(Ordering::SeqCst) {
                        return Err("兼容占位准备已取消".into());
                    }
                    write_compat_config(
                        &compat_dir,
                        &config.0,
                        &config.1,
                        &config.2,
                        &config.3,
                        &config.4,
                    )?;
                    if child_alive {
                        return Ok(CompatOutcome::ConfigOnly);
                    }
                    let child = spawn_compat_child(&compat_dir, &compat_exe)?;
                    if thread_cancel.load(Ordering::SeqCst) {
                        let mut child = child;
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("兼容占位准备已取消".into());
                    }
                    Ok(CompatOutcome::Spawned(child))
                })();
                let _ = tx.send(result);
            });
        if let Err(e) = spawned {
            self.cancel = Arc::new(AtomicBool::new(false));
            return Err(format!("无法启动兼容占位准备线程：{e}"));
        }
        self.pending = Some(rx);
        Ok(())
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// 轮询后台准备/进程启动结果；未完成返回 `None`。
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        if let Some(rx) = self.staging.as_ref() {
            match rx.try_recv() {
                Ok(_) | Err(TryRecvError::Disconnected) => self.staging = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let rx = self.pending.as_ref()?;
        match rx.try_recv() {
            Ok(Ok(CompatOutcome::Spawned(child))) => {
                self.pending = None;
                self.child = Some(child);
                Some(Ok(()))
            }
            Ok(Ok(CompatOutcome::ConfigOnly)) => {
                self.pending = None;
                Some(Ok(()))
            }
            Ok(Err(e)) => {
                self.pending = None;
                Some(Err(e))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                Some(Err("兼容占位准备线程异常退出".into()))
            }
        }
    }

    /// 主动结束占位进程并取消尚未完成的准备工作（管理器正常退出、刷新重载或对象销毁时调用）。
    pub fn stop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel = Arc::new(AtomicBool::new(false));
        if let Some(rx) = self.pending.take() {
            if let Ok(Ok(CompatOutcome::Spawned(mut child))) = rx.try_recv() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.staging = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Mo2CompatShim {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shim_arg_detection_matches_exact_argument() {
        assert!(is_shim_arg("compat-shim"));
        assert!(!is_shim_arg("compat-shim2"));
        assert!(!is_shim_arg("--compat-shim"));
        assert!(!is_shim_arg(""));
    }

    #[test]
    fn ini_is_plain_text_with_absolute_windows_paths() {
        let ini = ini_content(
            Path::new("D:/Games/MOSSC Mod"),
            Path::new("D:/Games/MOSSC Mod/mods"),
            Path::new("D:/Games/MOSSC Mod/overwrite"),
            Path::new("D:/Games/Skyrim Special Edition"),
            "UK",
        );
        assert!(ini.contains("[Settings]\r\n"));
        assert!(ini.contains("base_directory=D:\\Games\\MOSSC Mod\r\n"));
        assert!(ini.contains("mod_directory=D:\\Games\\MOSSC Mod\\mods\r\n"));
        assert!(ini.contains("overwrite_directory=D:\\Games\\MOSSC Mod\\overwrite\r\n"));
        assert!(ini.contains("profiles_directory=D:\\Games\\MOSSC Mod\\profiles\r\n"));
        assert!(ini.contains("gamePath=D:\\Games\\Skyrim Special Edition\r\n"));
        assert!(ini.contains("selected_profile=UK\r\n"));
        assert!(!ini.contains("@ByteArray") && !ini.contains('/'));
    }

    #[test]
    fn staged_exe_reuses_copy_until_source_signature_changes() {
        let root = std::env::temp_dir().join(format!(
            "mossc-mo2-stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src = root.join("mossc-ui.exe");
        let compat_dir = root.join("cache").join("mo2-compat");
        fs::create_dir_all(&root).unwrap();
        fs::write(&src, b"fake-main-v1").unwrap();

        let exe = ensure_staged_exe(&src, &compat_dir).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"fake-main-v1");
        assert!(compat_dir.join("shim-source.txt").is_file());
        let exe2 = ensure_staged_exe(&src, &compat_dir).unwrap();
        assert_eq!(exe, exe2);
        assert_eq!(fs::read(&exe2).unwrap(), b"fake-main-v1");

        fs::write(&src, b"fake-main-v2-longer").unwrap();
        let exe3 = ensure_staged_exe(&src, &compat_dir).unwrap();
        assert_eq!(fs::read(&exe3).unwrap(), b"fake-main-v2-longer");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}