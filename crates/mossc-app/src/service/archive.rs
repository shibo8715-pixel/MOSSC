//! 归档与 Overwrite：BSA 解包/打包、Overwrite 数据迁移与清理。

use super::*;
use super::helpers::*;

impl AppService {
    pub(super) fn cmd_browse_bsa_pack_folder(&mut self, path: Option<String>) -> Result<Vec<AppEvent>, AppError> {
        let dir = match path {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => {
                if self.mods_dir.is_dir() {
                    self.mods_dir.clone()
                } else {
                    default_install_browse_dir(&self.root)
                }
            }
        };
        let picker = explore_directory_with_places(&dir, PickerPurpose::PackBsa, &self.root)?;
        Ok(vec![AppEvent::ExplorerPicker(picker)])
    }

    /// 解压指定 BSA 到 Overwrite 下与 BSA 同名的独立子文件夹（保留归档内相对路径，避免覆盖其他文件）。
    pub(super) fn cmd_extract_bsa(&mut self, path: String) -> Result<Vec<AppEvent>, AppError> {
        let src = PathBuf::from(path.trim());
        if !src.is_file() {
            return Err(AppError(format!("BSA 文件不存在：{}", src.display())));
        }
        if !src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bsa"))
        {
            return Err(AppError("只支持解压 .bsa 文件".into()));
        }
        let allowed = [
            fs::canonicalize(&self.root).ok(),
            fs::canonicalize(&self.game_dir).ok(),
        ];
        let canonical_src = fs::canonicalize(&src).unwrap_or_else(|_| src.clone());
        let inside = allowed
            .iter()
            .flatten()
            .any(|base| canonical_src.starts_with(base));
        if !inside {
            return Err(AppError("只能解压数据根或游戏目录内的 BSA".into()));
        }
        let mut archive = BsaArchive::open(&src).map_err(AppError)?;
        let total = archive.entries().len();
        fs::create_dir_all(&self.overwrite_dir)
            .map_err(|e| AppError(format!("创建 Overwrite 目录失败：{e}")))?;
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive.bsa");
        let raw_stem = src
            .file_stem()
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("archive");
        let safe_stem: String = raw_stem
            .chars()
            .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
            .collect();
        let dest = self.overwrite_dir.join(&safe_stem);
        let extracted = archive
            .extract_all(&dest, |_, _| {})
            .map_err(AppError)?;
        self.caches.invalidate_overwrite(&self.overwrite_dir);
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已解压 {file_name} 到 Overwrite/{safe_stem} 文件夹：{extracted}/{total} 个文件"
        )))
    }

    /// 把选定文件夹压缩为 BSA 写入 Overwrite 根目录（输出文件名为 `<文件夹名>.bsa`）。
    pub(super) fn cmd_pack_bsa(&mut self, source: String) -> Result<Vec<AppEvent>, AppError> {
        let src = PathBuf::from(source.trim());
        if !src.is_dir() {
            return Err(AppError(format!("要压缩的文件夹不存在：{}", src.display())));
        }
        if let (Ok(a), Ok(b)) = (fs::canonicalize(&src), fs::canonicalize(&self.overwrite_dir)) {
            if a == b {
                return Err(AppError("不能把 Overwrite 自身压缩进 Overwrite".into()));
            }
        }
        let base_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("packed");
        let safe_stem: String = base_name
            .chars()
            .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
            .collect();
        fs::create_dir_all(&self.overwrite_dir)
            .map_err(|e| AppError(format!("创建 Overwrite 目录失败：{e}")))?;
        let out = self.overwrite_dir.join(format!("{safe_stem}.bsa"));
        let summary = pack_directory(&src, &out).map_err(AppError)?;
        self.caches.invalidate_overwrite(&self.overwrite_dir);
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已压缩为 BSA：{}（{} 个文件 / {} 个目录，{}）",
            out.file_name().and_then(|n| n.to_str()).unwrap_or("archive.bsa"),
            summary.file_count,
            summary.folder_count,
            format_size(summary.bytes_written)
        )))
    }

    /// 将 Overwrite 中选定的顶层条目移动到指定普通模组（同名目录递归合并、同名文件覆盖）。
    pub(super) fn cmd_move_overwrite_data(
        &mut self,
        entries: Vec<String>,
        target_mod: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let target = target_mod.trim().to_owned();
        if target.is_empty() {
            return Err(AppError("请选择要移动到的目标模组".into()));
        }
        if entries.is_empty() {
            return Err(AppError("请至少选择一项要移动的数据".into()));
        }
        let target_entry = self
            .modlist
            .entries()
            .iter()
            .find(|e| e.kind == EntryKind::Mod && e.name.eq_ignore_ascii_case(&target))
            .cloned()
            .ok_or_else(|| AppError(format!("目标模组不存在：{target}")))?;
        if target_entry.state == ModState::Unmanaged {
            return Err(AppError(format!("目标“{target}”不是普通模组")));
        }
        let dest_root = self.mods_dir.join(&target_entry.name);
        fs::create_dir_all(&dest_root)
            .map_err(|e| AppError(format!("无法访问目标模组目录：{e}")))?;
        let mut moved = 0usize;
        let mut seen: HashSet<String> = HashSet::new();
        for name in &entries {
            validate_top_level_name(name)?;
            if !seen.insert(name.to_ascii_lowercase()) {
                continue;
            }
            let src = self.overwrite_dir.join(name);
            if fs::symlink_metadata(&src).is_err() {
                return Err(AppError(format!("Overwrite 中不存在：{name}")));
            }
            let dst = dest_root.join(name);
            move_path_merge(&src, &dst).map_err(|e| {
                AppError(format!(
                    "移动“{name}”到模组“{}”失败（已成功 {moved} 项）：{e}",
                    target_entry.name
                ))
            })?;
            moved += 1;
        }
        self.caches.invalidate_overwrite(&self.overwrite_dir);
        self.caches.dir_scans.remove(&dest_root);
        self.caches.top_level_scans.remove(&dest_root);
        self.caches.meta_cache.remove(&dest_root);
        self.caches.plugin_meta_cache.retain(|p, _| !p.starts_with(&dest_root));
        self.caches.conflict_catalog = None;
        self.caches.catalog_members.clear();
        self.caches.catalog_warnings.clear();
        self.caches.conflict_report = None;
        self.caches.plugin_view = None;
        self.caches.virtual_data = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已将 Overwrite 中的 {moved} 项数据移动到模组“{}”",
            target_entry.name
        )))
    }

    pub(super) fn cmd_clean_overwrite(&mut self) -> Result<Vec<AppEvent>, AppError> {
        if !self.overwrite_dir.exists() {
            self.caches.invalidate_overwrite(&self.overwrite_dir);
            self.refresh_full();
            return Ok(self.ok_state("Overwrite 目录不存在，无需清理"));
        }
        if !self.overwrite_dir.is_dir() {
            return Err(AppError(format!(
                "Overwrite 路径不是目录：{}",
                self.overwrite_dir.display()
            )));
        }
        clear_directory_children(&self.overwrite_dir)
            .map_err(|e| AppError(format!("清理 Overwrite 失败：{e}")))?;
        self.caches.invalidate_overwrite(&self.overwrite_dir);
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state("已清理 Overwrite（仅清空 MOSSC 自有输出目录内容）"))
    }
}
