//! 资源管理器浏览与外部程序打开等桌面平台辅助。

use super::super::*;

/// 规范化传给资源管理器的目录参数：优先取真实绝对路径，统一为反斜杠并去掉 `\\?\` 前缀。
/// 配置里的路径常带正斜杠，直接交给 explorer.exe 在部分系统上会导致窗口一闪即退。
pub fn normalize_explorer_dir_arg(dir: &Path) -> String {
    let resolved = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut text = resolved.to_string_lossy().replace('/', "\\");
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        text = format!(r"\\{rest}");
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_owned();
    }
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    text
}

/// 在系统资源管理器中打开指定文件夹（来源文件）。
pub fn open_in_explorer(dir: &Path) -> Result<(), AppError> {
    if !dir.is_dir() {
        return Err(AppError(format!("文件夹不存在，无法打开：{}", dir.display())));
    }
    #[cfg(windows)]
    {
        use std::process::Command;
        let arg = normalize_explorer_dir_arg(dir);
        Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .map_err(|e| AppError(format!("无法打开资源管理器：{e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(AppError("当前平台不支持打开资源管理器".into()))
    }
}

/// 在系统资源管理器中打开并选中指定文件（“来源文件”定位到具体条目）。
pub fn open_in_explorer_select(file: &Path) -> Result<(), AppError> {
    if !file.is_file() {
        return Err(AppError(format!("文件不存在，无法定位：{}", file.display())));
    }
    #[cfg(windows)]
    {
        use std::process::Command;
        let arg = normalize_explorer_dir_arg(file);
        Command::new("explorer.exe")
            .arg(format!("/select,\"{arg}\""))
            .spawn()
            .map_err(|e| AppError(format!("无法打开资源管理器：{e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        Err(AppError("当前平台不支持打开资源管理器".into()))
    }
}

/// 内置“资源管理器视角”选择弹窗的默认起始目录：用户主目录 → 下载目录 → 数据根。
pub fn default_install_browse_dir(data_root: &Path) -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let home = PathBuf::from(profile);
        if home.is_dir() {
            return home;
        }
    }
    let downloads = data_root.join("downloads");
    if downloads.is_dir() {
        return downloads;
    }
    data_root.to_path_buf()
}

pub fn explorer_places(data_root: &Path) -> Vec<ExplorerPlace> {
    let mut places = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let home = PathBuf::from(profile);
        for (label, sub) in [
            ("桌面", "Desktop"),
            ("下载", "Downloads"),
            ("文档", "Documents"),
        ] {
            let p = home.join(sub);
            if p.is_dir() {
                places.push(ExplorerPlace {
                    name: label.to_owned(),
                    path: p.to_string_lossy().to_string(),
                });
            }
        }
        if home.is_dir() {
            places.push(ExplorerPlace {
                name: "用户目录".to_owned(),
                path: home.to_string_lossy().to_string(),
            });
        }
    }
    let dl = data_root.join("downloads");
    if dl.is_dir() {
        places.push(ExplorerPlace {
            name: "MOSSC 下载".to_owned(),
            path: dl.to_string_lossy().to_string(),
        });
    }
    for letter in b'C'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        if Path::new(&root).is_dir() {
            places.push(ExplorerPlace {
                name: format!("磁盘 ({}:)", letter as char),
                path: root,
            });
        }
    }
    places
}

/// 列出一个目录（文件夹 + 文件），生成应用内资源管理器视角弹窗数据。
pub fn explore_directory(dir: &Path, purpose: PickerPurpose) -> Result<ExplorerPickerData, AppError> {
    if !dir.is_dir() {
        return Err(AppError(format!(
            "无法打开文件夹（不存在或不可访问）：{}",
            dir.display()
        )));
    }
    let rd = fs::read_dir(dir)
        .map_err(|e| AppError(format!("读取文件夹失败（{}）：{e}", dir.display())))?;
    let mut entries: Vec<ExplorerEntry> = Vec::new();
    for entry in rd.flatten() {
        if entries.len() >= 1500 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if purpose.hides_hidden_entries() {
            if name.starts_with('.') {
                continue;
            }
            if entry_is_windows_hidden(&entry) {
                continue;
            }
        }
        let Ok(ft) = entry.file_type() else { continue };
        let is_dir = ft.is_dir();
        if !is_dir && !ft.is_file() {
            continue;
        }
        let size = if is_dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        entries.push(ExplorerEntry {
            name,
            path: entry.path().to_string_lossy().to_string(),
            is_dir,
            size,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().to_string());
    Ok(ExplorerPickerData {
        purpose,
        current: dir.to_string_lossy().to_string(),
        parent,
        entries,
        places: Vec::new(),
    })
}

/// 读取 Windows 隐藏属性（仅 Windows 有效；非 Windows 恒为 false）。
fn entry_is_windows_hidden(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        return entry
            .metadata()
            .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0)
            .unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        let _ = entry;
        false
    }
}

/// 同 [`explore_directory`]，但附带桌面/下载/磁盘快捷位置（供界面弹窗使用）。
pub fn explore_directory_with_places(
    dir: &Path,
    purpose: PickerPurpose,
    data_root: &Path,
) -> Result<ExplorerPickerData, AppError> {
    let mut picker = explore_directory(dir, purpose)?;
    picker.places = explorer_places(data_root);
    Ok(picker)
}

pub fn open_in_browser(url: &str) -> Result<(), AppError> {
    crate::platform::open_with_default_handler(std::ffi::OsStr::new(url))
        .map(|_| ())
        .map_err(|e| AppError(format!("无法打开系统浏览器：{e}")))
}
