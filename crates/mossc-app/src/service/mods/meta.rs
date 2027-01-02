//! 模组 meta.ini 缓存与读写、只读模组信息面板、可选 ESP/插件切换。

use super::super::*;
use crate::model::ChangeSet;

impl AppService {
    pub(crate) fn read_meta_cache_entry(mod_dir: &Path) -> MetaCacheEntry {
        let path = mod_dir.join("meta.ini");
        match fs::read(&path) {
            Ok(bytes) => match MetaIni::parse(&bytes) {
                Ok(ini) => MetaCacheEntry {
                    meta: Some(ini.meta()),
                    error: None,
                    exists: true,
                },
                Err(e) => MetaCacheEntry {
                    meta: None,
                    error: Some(e.to_string()),
                    exists: true,
                },
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => MetaCacheEntry::default(),
            Err(e) => MetaCacheEntry {
                meta: None,
                error: Some(e.to_string()),
                exists: true,
            },
        }
    }

    /// 并行预读缺失的 `meta.ini` 到缓存；模组很多时显著降低首次构建模组行的磁盘延迟。
    pub(crate) fn prefetch_meta_cache(&mut self, dirs: &[PathBuf]) {
        let mut missing: Vec<PathBuf> = Vec::new();
        for dir in dirs {
            if !self.caches.meta_cache.contains_key(dir) && !missing.contains(dir) {
                missing.push(dir.clone());
            }
        }
        if missing.is_empty() {
            return;
        }
        let parsed = parallel_map(&missing, |dir| {
            (dir.clone(), Self::read_meta_cache_entry(dir))
        });
        for (dir, entry) in parsed {
            self.caches.meta_cache.entry(dir).or_insert(entry);
        }
    }

    pub(crate) fn meta_cache_entry(&mut self, mod_dir: &Path) -> MetaCacheEntry {
        if let Some(entry) = self.caches.meta_cache.get(mod_dir) {
            return entry.clone();
        }
        let entry = Self::read_meta_cache_entry(mod_dir);
        self.caches.meta_cache.insert(mod_dir.to_path_buf(), entry.clone());
        entry
    }

    pub(crate) fn cmd_load_meta(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”不支持编辑元数据", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        if !mod_dir.is_dir() {
            return Err(AppError(format!("模组目录不存在：{}", mod_dir.display())));
        }
        let mc = self.meta_cache_entry(&mod_dir);
        let (version, notes) = match mc.meta {
            Some(meta) => (
                meta.version.unwrap_or_default(),
                meta.notes.unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        Ok(vec![AppEvent::MetaEditor {
            id,
            name: entry.name,
            version,
            notes,
        }])
    }

    pub(crate) fn cmd_save_meta(
        &mut self,
        id: i64,
        version: String,
        notes: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”不支持编辑元数据", entry.name)));
        }
        let mod_dir = self.mods_dir.join(&entry.name);
        if !mod_dir.is_dir() {
            return Err(AppError(format!("模组目录不存在：{}", mod_dir.display())));
        }
        let meta_path = mod_dir.join("meta.ini");
        let mut meta = match fs::read(&meta_path) {
            Ok(bytes) => MetaIni::parse(&bytes)
                .map_err(|e| AppError(format!("解析 meta.ini 失败：{e}")))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => MetaIni::empty(),
            Err(e) => return Err(AppError(format!("读取 meta.ini 失败：{e}"))),
        };
        let edit = MetaEdit {
            version: Some(version),
            notes: Some(notes),
        };
        let changed = meta
            .apply_edit(&edit)
            .map_err(|e| AppError(format!("保存 meta.ini 失败：{e}")))?;
        if !changed {
            return Ok(vec![AppEvent::Status("元数据未修改".into())]);
        }
        AtomicStore::save(&meta_path, &meta.to_bytes())
            .map_err(|e| AppError(format!("写入 meta.ini 失败：{e}")))?;
        self.caches.invalidate_meta(&mod_dir);
        self.refresh_state(ChangeSet::meta_dir(mod_dir));
        Ok(self.ok_state(format!("已保存“{}”的元数据", entry.name)))
    }

    /// 收集批量元数据编辑目标：去重、只接受普通模组且目录存在。
    fn resolve_batch_meta_targets(&self, ids: &[i64]) -> Result<Vec<(i64, String, PathBuf)>, AppError> {
        if ids.is_empty() {
            return Err(AppError("未选择要编辑的模组".into()));
        }
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for id in ids {
            if !seen.insert(*id) {
                continue;
            }
            let (_, entry) = self.resolve_entry(*id)?;
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                return Err(AppError(format!("“{}”不支持编辑元数据", entry.name)));
            }
            let mod_dir = self.mods_dir.join(&entry.name);
            if !mod_dir.is_dir() {
                return Err(AppError(format!("模组目录不存在：{}", mod_dir.display())));
            }
            out.push((*id, entry.name.clone(), mod_dir));
        }
        if out.is_empty() {
            return Err(AppError("未选择可编辑的模组".into()));
        }
        Ok(out)
    }

    /// 读取批量编辑初始值：所有所选模组对应字段一致时返回该值，否则留空。
    pub(crate) fn cmd_load_batch_meta(&mut self, ids: Vec<i64>) -> Result<Vec<AppEvent>, AppError> {
        let targets = self.resolve_batch_meta_targets(&ids)?;
        let mut versions: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        for (_, _, dir) in &targets {
            let mc = self.meta_cache_entry(dir);
            match mc.meta {
                Some(meta) => {
                    versions.push(meta.version.unwrap_or_default());
                    notes.push(meta.notes.unwrap_or_default());
                }
                None => {
                    versions.push(String::new());
                    notes.push(String::new());
                }
            }
        }
        let common = |values: &[String]| -> String {
            match values.first() {
                Some(first) if values.iter().all(|v| v == first) => first.clone(),
                _ => String::new(),
            }
        };
        let version = common(&versions);
        let notes = common(&notes);
        Ok(vec![AppEvent::BatchMetaEditor {
            ids: targets.iter().map(|(id, _, _)| *id).collect(),
            version,
            notes,
        }])
    }

    /// 批量统一设置版本与备注（留空即清空）：先全部在内存生成新内容，再整批原子写盘；
    /// 中途失败时恢复本批已写入的原始内容，成功后一次性刷新缓存与状态。
    pub(crate) fn cmd_save_meta_batch(
        &mut self,
        ids: Vec<i64>,
        version: String,
        notes: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let targets = self.resolve_batch_meta_targets(&ids)?;
        let edit = MetaEdit {
            version: Some(version),
            notes: Some(notes),
        };
        struct Pending {
            dir: PathBuf,
            path: PathBuf,
            original: Option<Vec<u8>>,
            updated: Vec<u8>,
        }
        let mut pending: Vec<Pending> = Vec::new();
        for (_, name, dir) in &targets {
            let meta_path = dir.join("meta.ini");
            let original = match fs::read(&meta_path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(AppError(format!("读取“{name}”meta.ini 失败：{e}"))),
            };
            let mut meta = match &original {
                Some(bytes) => MetaIni::parse(bytes)
                    .map_err(|e| AppError(format!("解析“{name}”meta.ini 失败：{e}")))?,
                None => MetaIni::empty(),
            };
            let changed = meta
                .apply_edit(&edit)
                .map_err(|e| AppError(format!("生成“{name}”meta.ini 失败：{e}")))?;
            if changed {
                pending.push(Pending {
                    dir: dir.clone(),
                    path: meta_path,
                    original,
                    updated: meta.to_bytes(),
                });
            }
        }
        if pending.is_empty() {
            return Ok(vec![AppEvent::Status("元数据未修改".into())]);
        }
        let edits: Vec<super::super::file_tx::FileEdit> = pending
            .iter()
            .map(|item| super::super::file_tx::FileEdit {
                path: item.path.clone(),
                before: item.original.clone(),
                after: Some(item.updated.clone()),
            })
            .collect();
        super::super::file_tx::apply_batch(&edits).map_err(AppError)?;
        let changed_dirs: Vec<PathBuf> = pending.iter().map(|item| item.dir.clone()).collect();
        for item in &pending {
            self.caches.invalidate_meta(&item.dir);
        }
        self.refresh_state(ChangeSet::meta_dirs(changed_dirs));
        Ok(self.ok_state(format!("已批量更新 {} 个模组的元数据", pending.len())))
    }

    /// 读取模组只读信息面板数据（占用内存缓存中的 meta 解析结果，不写盘）。
    pub(crate) fn cmd_load_mod_info(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let row = self
            .state
            .mods
            .iter()
            .find(|m| m.id == id)
            .cloned()
            .ok_or_else(|| AppError(format!("模组行号无效：{id}")))?;
        let mut path: Option<String> = None;
        let mut meta_ini_present = false;
        let mut meta_error: Option<String> = None;
        let mut meta: Option<mossc_core::meta::ModMeta> = None;
        match row.kind {
            ModKind::Enabled | ModKind::Disabled => {
                let dir = self.mods_dir.join(&row.name);
                path = Some(normalize_windows_path_str(&dir.to_string_lossy()));
                if dir.is_dir() {
                    let mc = self.meta_cache_entry(&dir);
                    meta_ini_present = mc.exists;
                    meta_error = mc.error;
                    meta = mc.meta;
                }
            }
            ModKind::Overwrite => {
                path = Some(normalize_windows_path_str(
                    &self.overwrite_dir.to_string_lossy(),
                ));
            }
            _ => {}
        }
        let source_key = match row.kind {
            ModKind::Overwrite => "Overwrite".to_owned(),
            _ => row.name.clone(),
        };
        let plugin_names: Vec<String> = self
            .state
            .plugins
            .iter()
            .filter(|p| {
                p.source_mod
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&source_key))
            })
            .map(|p| p.name.clone())
            .collect();
        let m = meta.unwrap_or_default();
        let all_plugins = path
            .as_deref()
            .map(|p| top_level_plugins(Path::new(p)))
            .unwrap_or_default();
        let optional_esps: Vec<String> = m
            .optional_esps
            .iter()
            .filter(|o| all_plugins.iter().any(|p| p.eq_ignore_ascii_case(o)))
            .cloned()
            .collect();
        let available_esps: Vec<String> = all_plugins
            .iter()
            .filter(|p| !optional_esps.iter().any(|o| o.eq_ignore_ascii_case(p)))
            .cloned()
            .collect();
        let meta_path_buf = path.as_deref().map(|p| Path::new(p).join("meta.ini"));
        let meta_path = meta_path_buf
            .as_ref()
            .map(|p| normalize_windows_path_str(&p.to_string_lossy()));
        let meta_raw = meta_path_buf
            .as_ref()
            .filter(|p| p.is_file())
            .and_then(|p| fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        let (readme_name, readme_text, preview_image, file_count, total_size) =
            match path.as_deref() {
                Some(p) if !row.kind.is_separator() => {
                    let dir = Path::new(p);
                    let (readme_name, readme_text) = read_mod_readme(dir);
                    let preview_image = find_preview_image(dir)
                        .map(|x| normalize_windows_path_str(&x.to_string_lossy()));
                    let (file_count, total_size) = directory_usage(dir);
                    (readme_name, readme_text, preview_image, file_count, total_size)
                }
                _ => (None, None, None, 0, 0),
            };
        Ok(vec![AppEvent::ModInfo(ModInfoData {
            id: row.id,
            name: row.name,
            kind: row.kind,
            active: row.active,
            priority: row.priority,
            hidden: row.hidden,
            dir_exists: row.dir_exists,
            path,
            conflict_wins: row.conflict_wins,
            conflict_loses: row.conflict_loses,
            plugin_names,
            meta_ini_present,
            meta_error,
            version: m.version,
            notes: m.notes,
            modid: m.modid,
            comments: m.comments,
            url: m.url,
            installation_file: m.installation_file,
            repository: m.repository,
            game_name: m.game_name,
            category: m.category,
            nexus_category: m.nexus_category,
            tracked: m.tracked,
            endorsed: m.endorsed,
            available_esps,
            optional_esps,
            meta_path,
            meta_raw,
            readme_name,
            readme_text,
            preview_image,
            file_count,
            total_size,
        })])
    }

    /// 把模组的某个顶层插件移入/移出“可选 ESP”列表（不改模组启停）。
    pub(crate) fn cmd_set_plugin_optional(
        &mut self,
        mod_id: i64,
        plugin: String,
        optional: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        let row = self
            .state
            .mod_by_id(mod_id)
            .cloned()
            .ok_or_else(|| AppError(format!("找不到模组行：{mod_id}")))?;
        if !matches!(row.kind, ModKind::Enabled | ModKind::Disabled) {
            return Err(AppError("只有普通模组支持可选 ESP 设置".into()));
        }
        let dir = self.mods_dir.join(&row.name);
        if !dir.is_dir() {
            return Err(AppError(format!("模组目录不存在：{}", dir.display())));
        }
        let candidates = top_level_plugins(&dir);
        let Some(canonical) = candidates
            .iter()
            .find(|p| p.eq_ignore_ascii_case(&plugin))
            .cloned()
        else {
            return Err(AppError(format!(
                "模组“{}”根目录没有插件“{plugin}”",
                row.name
            )));
        };
        let meta_path = dir.join("meta.ini");
        let mut meta = if meta_path.is_file() {
            let bytes = fs::read(&meta_path)
                .map_err(|e| AppError(format!("读取 meta.ini 失败：{e}")))?;
            MetaIni::parse(&bytes).map_err(|e| AppError(format!("解析 meta.ini 失败：{e}")))?
        } else {
            MetaIni::empty()
        };
        let mut list = meta.meta().optional_esps;
        let exists = list.iter().any(|p| p.eq_ignore_ascii_case(&canonical));
        let mut changed = false;
        if optional && !exists {
            list.push(canonical.clone());
            changed = true;
        } else if !optional && exists {
            list.retain(|p| !p.eq_ignore_ascii_case(&canonical));
            changed = true;
        }
        if changed {
            if meta.set_optional_esps(&list) {
                AtomicStore::save(&meta_path, &meta.to_bytes())
                    .map_err(|e| AppError(format!("写入 meta.ini 失败：{e}")))?;
                self.caches.meta_cache.remove(&dir);
            }
            if row.kind == ModKind::Enabled {
                let mut ptx = self.plugins_txt.clone();
                let ptx_changed = self.apply_plugin_state(
                    &mut ptx,
                    &canonical,
                    !optional,
                    optional,
                );
                if ptx_changed {
                    self.save_plugins_txt(ptx)?;
                }
            }
        }
        if changed {
            self.caches.plugin_view = None;
            self.pending_launch = None;
            self.refresh_full();
        }
        let msg = if !changed {
            format!(
                "插件“{canonical}”已在{}列表中",
                if optional { "可选" } else { "可用" }
            )
        } else if optional {
            format!("已将“{canonical}”移入可选 ESP（不影响模组启用状态）")
        } else {
            format!("已将“{canonical}”移回可用 ESP")
        };
        let mut events = self.ok_state(msg);
        if let Ok(mut extra) = self.cmd_load_mod_info(mod_id) {
            events.append(&mut extra);
        }
        Ok(events)
    }

    /// 应用元数据的关键字段提取来源网页（url 优先，其次 modid）。
    pub(crate) fn mod_meta_source_url(meta: &mossc_core::meta::ModMeta) -> Option<String> {
        let dm = DownloadMeta {
            url: meta.url.clone(),
            mod_id: meta.modid.clone(),
            mod_name: None,
            author: None,
            version: None,
        };
        dm.source_url()
    }

    /// 轻量元数据读取（不写缓存，仅用于右键菜单可用性判断）。
    pub(crate) fn peek_mod_meta(&mut self, mod_dir: &Path) -> Option<mossc_core::meta::ModMeta> {
        // 直接复用 meta_cache_entry（会按需读盘并缓存）。
        self.meta_cache_entry(mod_dir).meta
    }
}
