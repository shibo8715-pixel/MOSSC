//! 通用文件系统操作（复制、移动、目录清理、名称校验）。

use super::super::*;

/// 移动文件或目录并合并到目标：目标不存在直接重命名；同名目录递归合并、同名文件覆盖。
/// 跨卷或重命名失败时退化为复制后删除源。
pub fn move_path_merge(src: &Path, dst: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(src)?;
    if md.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("不支持移动符号链接：{}", src.display()),
        ));
    }
    if fs::symlink_metadata(dst).is_err() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        return match fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(_) => copy_then_remove(src, dst, md.is_dir()),
        };
    }
    if md.is_dir() && dst.is_dir() {
        for entry in mossc_vfs::list_dir_fast(src)? {
            if entry.is_reparse {
                continue;
            }
            move_path_merge(&src.join(&entry.name), &dst.join(&entry.name))?;
        }
        // 合并完成后移除已空的源目录（若仍有未移动内容则保留）。
        let _ = fs::remove_dir(src);
        Ok(())
    } else {
        let dst_md = fs::symlink_metadata(dst)?;
        if dst_md.is_dir() {
            mossc_vfs::remove_tree_fast(dst)?;
        } else {
            fs::remove_file(dst)?;
        }
        match fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(_) => copy_then_remove(src, dst, md.is_dir()),
        }
    }
}

pub fn copy_then_remove(src: &Path, dst: &Path, is_dir: bool) -> io::Result<()> {
    if is_dir {
        copy_tree(src, dst)?;
        mossc_vfs::remove_tree_fast(src)?;
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        fs::remove_file(src)?;
    }
    Ok(())
}

pub fn safe_relative_join(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in trimmed.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

pub fn list_top_level_entries(dir: &Path) -> Vec<FileRow> {
    let mut rows = Vec::new();
    let Ok(entries) = mossc_vfs::list_dir_fast(dir) else {
        return rows;
    };
    for entry in entries {
        if entry.is_reparse {
            continue;
        }
        let name = entry.name;
        // 安装解压隐藏工作目录（统一置于 downloads/）不出现在列表里。
        if name.starts_with(".mossc-") {
            continue;
        }
        if entry.is_dir {
            rows.push(FileRow {
                name,
                detail: "文件夹".into(),
                is_dir: true,
                size: 0,
            });
        } else {
            rows.push(FileRow {
                name,
                detail: format!("文件 · {}", format_size(entry.size)),
                is_dir: false,
                size: entry.size,
            });
        }
    }
    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.name.cmp(&b.name)));
    rows
}

pub fn count_files_recursive(dir: &Path) -> usize {
    mossc_vfs::walk_tree(dir).file_count
}

/// 两个路径在正斜杠归一化后是否指向同一位置（Windows 下大小写不敏感）。
pub fn same_normalized_path(a: &Path, b: &Path) -> bool {
    normalize_windows_path_str(&a.to_string_lossy())
        .eq_ignore_ascii_case(&normalize_windows_path_str(&b.to_string_lossy()))
}

/// 递归复制目录树（目标目录可已存在，文件同名覆盖；拒绝符号链接）。
pub fn copy_tree(src: &Path, dst: &Path) -> io::Result<usize> {
    mossc_vfs::copy_tree_fast(src, dst)
}

pub fn clear_directory_children(dir: &Path) -> io::Result<()> {
    for entry in mossc_vfs::list_dir_fast(dir)? {
        let path = dir.join(&entry.name);
        if entry.is_dir {
            mossc_vfs::remove_tree_fast(&path)?;
        } else if path.exists() {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

pub fn is_valid_windows_executable(path: &Path) -> bool {
    let read_sig = || -> Option<bool> {
        let mut f = fs::File::open(path).ok()?;
        let mut dos = [0u8; 64];
        f.read_exact(&mut dos).ok()?;
        if &dos[0..2] != b"MZ" {
            return Some(false);
        }
        let pe_off = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
        if pe_off < 64 || pe_off > 512 * 1024 * 1024 {
            return Some(false);
        }
        f.seek(SeekFrom::Start(pe_off)).ok()?;
        let mut sig = [0u8; 4];
        f.read_exact(&mut sig).ok()?;
        Some(&sig == b"PE\0\0")
    };
    read_sig().unwrap_or(false)
}

pub fn validate_top_level_name(name: &str) -> Result<(), AppError> {
    let t = name.trim();
    if t.is_empty() || t != name {
        return Err(AppError("名称不能为空或首尾空白".into()));
    }
    if t == "." || t == ".." || t.contains('/') || t.contains('\\') || t.contains('\0') {
        return Err(AppError(format!("名称不合法（禁止路径分隔符/路径穿越）：{name}")));
    }
    if t.contains(':') {
        return Err(AppError(format!("名称不合法（不允许盘符或冒号）：{name}")));
    }
    Ok(())
}

pub fn unique_destination(parent: &Path, name: &str, is_dir: bool) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    for n in 2u32.. {
        let candidate = if is_dir {
            format!("{name}-{n}")
        } else if let Some(dot) = name.rfind('.') {
            if dot > 0 {
                format!("{}-{}{}", &name[..dot], n, &name[dot..])
            } else {
                format!("{name}-{n}")
            }
        } else {
            format!("{name}-{n}")
        };
        let p = parent.join(candidate);
        if !p.exists() {
            return p;
        }
    }
    parent.join(format!("{name}-overflow"))
}

pub fn read_optional_file(path: &Path, warnings: &mut Vec<String>) -> Result<Option<Vec<u8>>, AppError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            warnings.push(format!("未找到 {}，按空内容处理", path.display()));
            Ok(None)
        }
        Err(e) => Err(AppError(format!("读取 {} 失败：{e}", path.display()))),
    }
}

// ───────────────────────── 上下文解析（与 CLI inspect 对齐） ─────────────────────────
