//! 排序备份文件管理及旧版备份目录迁移。

use super::super::*;

/// 排序显式备份最多保留份数。
pub const ORDER_BACKUP_KEEP: usize = 10;

pub fn order_backup_files(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let head = format!("{prefix}-");
    let mut files: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(&head) && n.ends_with(".txt"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    files
}

/// 列出排序备份（修改时间倒序；时间为 UTC ISO 字符串）。
pub fn order_backup_items(dir: &Path, prefix: &str) -> Vec<crate::model::OrderBackupItem> {
    let mut items: Vec<(std::time::SystemTime, crate::model::OrderBackupItem)> =
        order_backup_files(dir, prefix)
            .into_iter()
            .filter_map(|p| {
                let meta = fs::metadata(&p).ok()?;
                let mtime = meta.modified().ok()?;
                let secs = mtime
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let modified = UtcDateTime::from_unix_seconds(secs).format_iso();
                let entry_count = fs::read(&p)
                    .map(|b| {
                        String::from_utf8_lossy(&b)
                            .lines()
                            .filter(|l| {
                                let t = l.trim();
                                !t.is_empty() && !t.starts_with('#')
                            })
                            .count()
                    })
                    .unwrap_or(0);
                let file_name = p.file_name()?.to_str()?.to_owned();
                Some((
                    mtime,
                    crate::model::OrderBackupItem {
                        file_name,
                        modified,
                        entry_count,
                        size_bytes: meta.len(),
                    },
                ))
            })
            .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.file_name.cmp(&a.1.file_name)));
    items.into_iter().map(|(_, i)| i).collect()
}

pub fn order_backup_by_name(
    dir: &Path,
    prefix: &str,
    file_name: &str,
) -> Result<PathBuf, AppError> {
    validate_top_level_name(file_name)?;
    let matched = order_backup_files(dir, prefix)
        .into_iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(file_name));
    matched.ok_or_else(|| AppError(format!("排序备份不存在：{file_name}")))
}

pub fn write_order_backup(
    dir: &Path,
    prefix: &str,
    bytes: &[u8],
) -> Result<PathBuf, AppError> {
    fs::create_dir_all(&dir)
        .map_err(|e| AppError(format!("创建排序备份目录失败（{}）：{e}", dir.display())))?;
    let name = format!("{prefix}-{}.txt", now_utc_compact());
    let dest = unique_destination(&dir, &name, false);
    AtomicStore::save(&dest, bytes)
        .map_err(|e| AppError(format!("写入排序备份失败（{}）：{e}", dest.display())))?;
    let files = order_backup_files(&dir, prefix);
    if files.len() > ORDER_BACKUP_KEEP {
        for old in &files[..files.len() - ORDER_BACKUP_KEEP] {
            let _ = fs::remove_file(old);
            let _ = fs::remove_file(AtomicStore::autosave_path(old));
        }
    }
    Ok(dest)
}

/// 旧版把排序备份放在 `<数据根>/order_backups/<mods|plugins>/<档案名>/`；
/// 现统一迁移到 `<档案目录>/order_backups/<mods|plugins>/`，旧文件原样搬移且不覆盖新位置同名文件。
pub fn migrate_legacy_order_backups(manager_root: &Path, profile_dir: &Path, profile_name: &str) {
    let mut any_left = false;
    for kind in ["mods", "plugins"] {
        let legacy = manager_root.join("order_backups").join(kind).join(profile_name);
        let dest = profile_dir.join("order_backups").join(kind);
        if legacy.is_dir() {
            if fs::create_dir_all(&dest).is_ok() {
                if let Ok(rd) = fs::read_dir(&legacy) {
                    for entry in rd.flatten() {
                        let src = entry.path();
                        if !src.is_file() {
                            continue;
                        }
                        let Some(name) = src.file_name() else { continue };
                        let target = dest.join(name);
                        if target.exists() {
                            continue;
                        }
                        if fs::rename(&src, &target).is_err() {
                            if let Ok(bytes) = fs::read(&src) {
                                let _ = AtomicStore::save(&target, &bytes);
                                let _ = fs::remove_file(&src);
                            }
                        }
                    }
                }
                let is_empty = fs::read_dir(&legacy)
                    .map(|mut it| it.next().is_none())
                    .unwrap_or(false);
                if is_empty {
                    let _ = fs::remove_dir(&legacy);
                } else {
                    any_left = true;
                }
            } else {
                any_left = true;
            }
        }
        let kind_dir = manager_root.join("order_backups").join(kind);
        let _ = fs::remove_dir(&kind_dir);
    }
    if !any_left {
        let _ = fs::remove_dir(manager_root.join("order_backups"));
    }
}
