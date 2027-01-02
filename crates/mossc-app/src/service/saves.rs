//! 存档：存档信息、备份与还原。

use super::*;
use super::helpers::*;

impl AppService {
    /// 读取存档头信息与缩略图（只读；不修改存档）。
    pub(super) fn cmd_load_save_info(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let Some(rel) = safe_relative_join(&name) else {
            return Err(AppError(format!("存档名称无效：{name}")));
        };
        let saves_dir = self.profile_dir.join("saves");
        let path = saves_dir.join(&rel);
        let md = fs::metadata(&path)
            .map_err(|e| AppError(format!("读取存档失败（{name}）：{e}")))?;
        if !md.is_file() {
            return Err(AppError(format!("存档不存在或不是文件：{name}")));
        }
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| {
                format!(
                    "{} UTC",
                    UtcDateTime::from_unix_seconds(d.as_secs() as i64).format_iso()
                )
            });
        let mut info = SaveInfoData {
            name: name.clone(),
            path: normalize_windows_path_str(&path.to_string_lossy()),
            file_size: md.len(),
            modified,
            player_name: None,
            level: None,
            location: None,
            game_date: None,
            race: None,
            sex: None,
            shot_width: 0,
            shot_height: 0,
            thumbnail_bmp: None,
            error: None,
        };
        match parse_ess_file(&path) {
            Ok(h) => {
                info.player_name = Some(h.player_name);
                info.level = Some(h.level);
                info.location = Some(h.location);
                info.game_date = Some(h.game_date);
                info.race = Some(h.race);
                info.sex = Some(h.sex);
                info.shot_width = h.shot_width;
                info.shot_height = h.shot_height;
                if !h.thumbnail_rgba.is_empty() {
                    info.thumbnail_bmp = rgba_to_bmp(&h.thumbnail_rgba, h.shot_width, h.shot_height);
                }
            }
            Err(e) => info.error = Some(e),
        }
        Ok(vec![AppEvent::SaveInfo(info)])
    }

    pub(super) fn cmd_backup_saves(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let saves_dir = self.profile_dir.join("saves");
        if !saves_dir.is_dir() {
            return Err(AppError(format!(
                "当前 profile 没有 saves 目录，无法备份：{}",
                saves_dir.display()
            )));
        }
        let backup_root = self.root.join("save_backups");
        fs::create_dir_all(&backup_root)
            .map_err(|e| AppError(format!("无法创建存档备份目录 {}：{e}", backup_root.display())))?;
        let stamp = now_utc_compact();
        let base = format!("{}-{}", self.profile_name, stamp);
        let dest = unique_destination(&backup_root, &base, true);
        if let Err(e) = fs::create_dir_all(&dest) {
            return Err(AppError(format!("创建存档备份目录失败：{e}")));
        }
        let count = match copy_tree(&saves_dir, &dest) {
            Ok(n) => n,
            Err(e) => {
                let _ = mossc_vfs::remove_tree_fast(&dest);
                return Err(AppError(format!("备份存档失败：{e}")));
            }
        };
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已备份 {count} 个存档到 {}",
            dest.file_name().and_then(|n| n.to_str()).unwrap_or("")
        )))
    }

    pub(super) fn cmd_restore_save_backup(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&name)?;
        let prefix = format!("{}-", self.profile_name);
        if !name.starts_with(&prefix) {
            return Err(AppError(format!(
                "只能还原当前 profile“{}”的存档备份：{name}",
                self.profile_name
            )));
        }
        let backup_root = self.root.join("save_backups");
        let src = backup_root.join(&name);
        let md = fs::symlink_metadata(&src)
            .map_err(|e| AppError(format!("存档备份“{name}”不存在或无法访问：{e}")))?;
        if md.file_type().is_symlink() || !md.is_dir() {
            return Err(AppError(format!("存档备份“{name}”不是有效目录")));
        }
        let saves_dir = self.profile_dir.join("saves");
        let stamp = now_utc_compact();
        let pid = std::process::id();
        let seq = now_nanos();
        let staging = self
            .profile_dir
            .join(format!(".saves-restore-{pid}-{seq}"));
        // 临时目录：先复制当前存档（若存在）作为基底，再合并备份内容（同名覆盖、保留当前其它存档）。
        if saves_dir.is_dir() {
            if let Err(e) = copy_tree(&saves_dir, &staging) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(AppError(format!("复制当前存档到临时目录失败：{e}")));
            }
        } else if let Err(e) = fs::create_dir_all(&staging) {
            return Err(AppError(format!("创建临时目录失败：{e}")));
        }
        if let Err(e) = copy_tree(&src, &staging) {
            let _ = mossc_vfs::remove_tree_fast(&staging);
            return Err(AppError(format!("复制备份到临时目录失败：{e}")));
        }
        // 预恢复安全副本（当前 saves 存在时）
        if saves_dir.is_dir() {
            if let Err(e) = fs::create_dir_all(&backup_root) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(AppError(format!("无法创建存档备份目录：{e}")));
            }
            let safety_base = format!("{}-{}-还原前", self.profile_name, stamp);
            let safety = unique_destination(&backup_root, &safety_base, true);
            if let Err(e) = fs::create_dir_all(&safety).and_then(|_| copy_tree(&saves_dir, &safety)) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                let _ = mossc_vfs::remove_tree_fast(&safety);
                return Err(AppError(format!("创建还原前安全副本失败：{e}")));
            }
            let old_dir = self.profile_dir.join(format!(".saves-old-{pid}-{seq}"));
            if let Err(e) = fs::rename(&saves_dir, &old_dir) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(AppError(format!("暂存当前存档目录失败：{e}")));
            }
            if let Err(e) = fs::rename(&staging, &saves_dir) {
                let _ = fs::rename(&old_dir, &saves_dir);
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(AppError(format!("替换存档目录失败（已回滚）：{e}")));
            }
            let _ = mossc_vfs::remove_tree_fast(&old_dir);
        } else if let Err(e) = fs::rename(&staging, &saves_dir) {
            let _ = mossc_vfs::remove_tree_fast(&staging);
            return Err(AppError(format!("写入存档目录失败：{e}")));
        }
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已从备份“{name}”还原存档（同名覆盖，当前其它存档已保留）"
        )))
    }

    /// 删除指定存档及其同名 `.skse` 伴生文件；严格限制在当前 profile 的 saves 目录内。
    pub(super) fn cmd_delete_save(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let Some(rel) = safe_relative_join(&name) else {
            return Err(AppError(format!("存档名称无效：{name}")));
        };
        if !Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ess"))
        {
            return Err(AppError("只能删除 .ess 存档文件".into()));
        }
        let saves_dir = self.profile_dir.join("saves");
        let path = saves_dir.join(&rel);
        let md = fs::symlink_metadata(&path)
            .map_err(|e| AppError(format!("存档不存在或无法访问（{name}）：{e}")))?;
        if md.file_type().is_symlink() || !md.is_file() {
            return Err(AppError(format!("存档“{name}”不是可删除的普通文件")));
        }
        let saves_canon = fs::canonicalize(&saves_dir).unwrap_or_else(|_| saves_dir.clone());
        let path_canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !path_canon.starts_with(&saves_canon) {
            return Err(AppError("存档路径超出当前 profile 的 saves 目录".into()));
        }
        fs::remove_file(&path)
            .map_err(|e| AppError(format!("删除存档“{name}”失败：{e}")))?;
        let skse = path.with_extension("skse");
        if skse.is_file() && !fs::symlink_metadata(&skse).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            let _ = fs::remove_file(&skse);
        }
        self.refresh_full();
        Ok(self.ok_state(format!("已删除存档“{name}”")))
    }

    /// 递归收集存档目录中的 `.ess` 文件（存档可位于 `saves/<角色>/` 子目录，
    /// 名称用 `/` 分隔的相对路径；`.skse` 等非存档文件不列入）。
    pub(super) fn collect_saves(&self) -> Vec<FileRow> {
        fn walk(dir: &Path, rel: &str, rows: &mut Vec<FileRow>) {
            let Ok(rd) = fs::read_dir(dir) else {
                return;
            };
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                let Some(name) = entry.file_name().to_str().map(|s| s.to_owned()) else {
                    continue;
                };
                let rel_path = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                if ft.is_dir() {
                    walk(&entry.path(), &rel_path, rows);
                } else if ft.is_file()
                    && Path::new(&name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("ess"))
                {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    rows.push(FileRow {
                        detail: format!("存档 · {}", format_size(size)),
                        name: rel_path,
                        is_dir: false,
                        size,
                    });
                }
            }
        }
        let dir = self.profile_dir.join("saves");
        let mut rows = Vec::new();
        walk(&dir, "", &mut rows);
        rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.name.cmp(&b.name)));
        rows
    }

    pub(super) fn collect_save_backups(&mut self) -> Vec<FileRow> {
        let root = self.root.join("save_backups");
        let prefix = format!("{}-", self.profile_name);
        let mut rows = Vec::new();
        let Ok(rd) = fs::read_dir(&root) else {
            return rows;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if !ft.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(|s| s.to_owned()) else {
                continue;
            };
            if !name.starts_with(&prefix) {
                continue;
            }
            let path = entry.path();
            let modified = entry.metadata().ok().and_then(|m| m.modified().ok());
            let cached = self
                .caches
                .save_backup_counts
                .get(&path)
                .filter(|(seen, _)| *seen == modified)
                .map(|(_, count)| *count);
            let count = match cached {
                Some(count) => count,
                None => {
                    let count = count_files_recursive(&path);
                    self.caches
                        .save_backup_counts
                        .insert(path, (modified, count));
                    count
                }
            };
            rows.push(FileRow {
                name,
                detail: format!("{count} 个存档"),
                is_dir: true,
                size: 0,
            });
        }
        rows.sort_by(|a, b| b.name.cmp(&a.name));
        rows
    }
}
