//! 单个模组管理：重命名、重装、备份与 N 网页面。

use super::super::*;

impl AppService {
    pub(crate) fn cmd_rename_mod(&mut self, id: i64, name: String) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”不支持重命名", entry.name)));
        }
        let mut ml = self.modlist.clone();
        let actual = ml
            .rename_entry(entry_idx, &name)
            .map_err(|e| AppError(e.to_string()))?;
        if actual == entry.name {
            return Ok(vec![AppEvent::Status(format!("模组名称未变化：{}", entry.name))]);
        }
        let old_dir = self.mods_dir.join(&entry.name);
        let new_dir = self.mods_dir.join(&actual);
        let case_only = actual.eq_ignore_ascii_case(&entry.name);
        if new_dir.exists() && !case_only {
            return Err(AppError(format!("模组目录已存在同名文件夹：{actual}")));
        }
        let moved = old_dir.is_dir();
        let old_dir_existed = self
            .caches
            .mod_dir_exists
            .remove(&entry.name)
            .unwrap_or(moved);
        if moved {
            if case_only {
                let tmp = self
                    .mods_dir
                    .join(format!(".mossc-rename-{}-{}", std::process::id(), now_unix_millis()));
                if let Err(e) = fs::rename(&old_dir, &tmp).and_then(|_| fs::rename(&tmp, &new_dir)) {
                    let _ = fs::rename(&tmp, &old_dir);
                    return Err(AppError(format!("重命名模组目录失败（未改动 modlist）：{e}")));
                }
            } else if let Err(e) = fs::rename(&old_dir, &new_dir) {
                return Err(AppError(format!("重命名模组目录失败（未改动 modlist）：{e}")));
            }
        }
        if let Err(e) = AtomicStore::save(&self.modlist_path(), &ml.to_bytes()) {
            if moved {
                let _ = fs::rename(&new_dir, &old_dir);
            }
            return Err(AppError(format!("写入 modlist.txt 失败（已回滚目录）：{e}")));
        }
        self.modlist = ml;
        self.caches
            .mod_dir_exists
            .insert(actual.clone(), moved || old_dir_existed);
        // 缓存键随目录改名迁移。
        if let Some(v) = self.caches.dir_scans.remove(&old_dir) {
            self.caches.dir_scans.insert(new_dir.clone(), v);
        }
        if let Some(v) = self.caches.top_level_scans.remove(&old_dir) {
            self.caches.top_level_scans.insert(new_dir.clone(), v);
        }
        if let Some(v) = self.caches.meta_cache.remove(&old_dir) {
            self.caches.meta_cache.insert(new_dir.clone(), v);
        }
        let moved_keys: Vec<PathBuf> = self
            .caches
            .plugin_meta_cache
            .keys()
            .filter(|p| p.starts_with(&old_dir))
            .cloned()
            .collect();
        for k in moved_keys {
            if let Some(v) = self.caches.plugin_meta_cache.remove(&k) {
                if let Ok(rel) = k.strip_prefix(&old_dir) {
                    self.caches.plugin_meta_cache.insert(new_dir.join(rel), v);
                }
            }
        }
        self.caches.conflict_catalog = None;
        self.caches.catalog_members.clear();
        self.caches.catalog_warnings.clear();
        self.caches.conflict_report = None;
        self.caches.plugin_view = None;
        self.caches.virtual_data = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已将模组“{}”重命名为“{}”", entry.name, actual)))
    }

    pub(crate) fn cmd_reinstall_mod(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”不支持重新安装", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        let installation = self
            .peek_mod_meta(&mod_dir)
            .and_then(|m| m.installation_file)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let Some(file) = installation else {
            return Err(AppError(format!(
                "模组“{}”的 meta.ini 未记录安装来源（installationFile）",
                entry.name
            )));
        };
        let archive = self.root.join("downloads").join(&file);
        if !archive.is_file() {
            return Err(AppError(format!(
                "下载目录中找不到安装来源文件：{file}（无法重新安装“{}”）",
                entry.name
            )));
        }
        if !crate::install::is_supported_archive_name(&file) {
            return Err(AppError(format!(
                "安装来源不是受支持的 .zip / .7z / .rar 压缩包：{file}"
            )));
        }
        let source_for_msg = file.clone();
        self.cmd_preview_install(file).map(|mut ev| {
            ev.insert(
                0,
                AppEvent::Status(format!(
                    "重新安装“{}”：解析来源 {}…",
                    entry.name, source_for_msg
                )),
            );
            ev
        })
    }

    pub(crate) fn cmd_backup_mod(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”不支持创建备份", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        if !mod_dir.is_dir() {
            return Err(AppError(format!("模组目录不存在：{}", entry.name)));
        }
        let backup_root = self.root.join("mod_backups").join(&self.profile_name);
        fs::create_dir_all(&backup_root)
            .map_err(|e| AppError(format!("无法创建模组备份目录：{e}")))?;
        let base = format!("{}-{}", now_utc_compact(), entry.name);
        let dest = unique_destination(&backup_root, &base, true);
        let count = copy_tree(&mod_dir, &dest)
            .map_err(|e| AppError(format!("创建模组备份失败：{e}")))?;
        let name = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or(base);
        Ok(vec![AppEvent::Status(format!(
            "已创建模组备份“{}”（{} 个文件）",
            name, count
        ))])
    }

    pub(crate) fn cmd_open_mod_nexus_page(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”没有 N 网页面", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        let url = self
            .peek_mod_meta(&mod_dir)
            .as_ref()
            .and_then(Self::mod_meta_source_url);
        let Some(url) = url else {
            return Err(AppError(format!(
                "模组“{}”的 meta.ini 未记录 N 网链接或模组 ID",
                entry.name
            )));
        };
        open_in_browser(&url)?;
        Ok(vec![AppEvent::Status(format!(
            "已在浏览器打开模组“{}”的 N 网页面",
            entry.name
        ))])
    }
}
