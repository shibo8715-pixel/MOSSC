//! 插件视图构建、插件启停与排序。

use super::*;
use super::helpers::*;

impl AppService {
    pub(super) fn cmd_toggle_plugin(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let row = self
            .state
            .plugin_by_name(&name)
            .cloned()
            .ok_or_else(|| AppError(format!("找不到插件“{name}”")))?;
        let target = !row.active;
        let mut ptx = self.plugins_txt.clone();
        let changed = toggle_plugin(&mut ptx, &row.name, target, &self.ccc)
            .map_err(|e| AppError(e.to_string()))?;
        if !changed {
            return Ok(vec![AppEvent::Status(format!(
                "插件“{}”状态未变化",
                row.name
            ))]);
        }
        self.save_plugins_txt(ptx)?;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已{}插件“{}”",
            if target { "启用" } else { "禁用" },
            row.name
        )))
    }

    pub(super) fn cmd_move_plugin(&mut self, from: usize, to: usize) -> Result<Vec<AppEvent>, AppError> {
        let rows = self.state.plugins.clone();
        let from_row = rows
            .get(from)
            .ok_or_else(|| AppError(format!("插件位置无效：from={from}")))?;
        if rows.is_empty() {
            return Err(AppError("插件列表为空".into()));
        }
        let to = to.min(rows.len() - 1);
        let target_name = rows[to].name.clone();
        if self.loadorder.position(&from_row.name).is_none() {
            return Err(AppError(format!(
                "插件“{}”不在 loadorder.txt 中，无法拖拽排序",
                from_row.name
            )));
        }
        let target_load_idx = if let Some(idx) = self.loadorder.position(&target_name) {
            idx
        } else if to > from {
            self.loadorder.len().saturating_sub(1)
        } else {
            0
        };
        let mut lo = self.loadorder.clone();
        lo.move_plugin(&from_row.name, target_load_idx)
            .map_err(|e| AppError(e.to_string()))?;
        let new_bytes = lo.to_bytes();
        if new_bytes == self.loadorder.to_bytes() {
            return Ok(vec![AppEvent::Status("加载顺序未变化".into())]);
        }
        let path = self.profile_dir.join("loadorder.txt");
        AtomicStore::save(&path, &new_bytes)
            .map_err(|e| AppError(format!("写入 loadorder.txt 失败：{e}")))?;
        self.loadorder = lo;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已移动插件“{}”到目标位置",
            from_row.name
        )))
    }

    /// 批量启用/禁用多个插件：强制/缺失插件自动跳过，单次原子写回 plugins.txt。
    pub(crate) fn cmd_set_plugins_enabled(
        &mut self,
        names: &[String],
        enabled: bool,
    ) -> Result<Vec<AppEvent>, AppError> {
        if names.is_empty() {
            return Err(AppError("未选择任何插件".into()));
        }
        let rows = self.state.plugins.clone();
        let mut ptx = self.plugins_txt.clone();
        let mut changed = 0usize;
        let mut already = 0usize;
        let mut skipped = 0usize;
        let mut seen: Vec<String> = Vec::new();
        for name in names {
            let key = name.to_ascii_lowercase();
            if seen.iter().any(|s| s == &key) {
                continue;
            }
            seen.push(key);
            let Some(row) = rows.iter().find(|p| p.name.eq_ignore_ascii_case(name)) else {
                skipped += 1;
                continue;
            };
            if row.forced || row.missing {
                skipped += 1;
                continue;
            }
            if row.active == enabled {
                already += 1;
                continue;
            }
            match toggle_plugin(&mut ptx, &row.name, enabled, &self.ccc) {
                Ok(true) => changed += 1,
                Ok(false) => skipped += 1,
                Err(_) => skipped += 1,
            }
        }
        if changed == 0 {
            let msg = if already > 0 {
                format!("所选插件已全部处于{}状态", if enabled { "启用" } else { "禁用" })
            } else {
                format!(
                    "所选 {} 项中没有可{}的插件",
                    names.len(),
                    if enabled { "启用" } else { "禁用" }
                )
            };
            return Ok(vec![AppEvent::Status(msg)]);
        }
        self.save_plugins_txt(ptx)?;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已批量{} {} 个插件{}",
            if enabled { "启用" } else { "禁用" },
            changed,
            if skipped > 0 {
                format!("（跳过 {skipped} 个不可修改项）")
            } else {
                String::new()
            }
        )))
    }

    /// 批量移动多个插件到目标行之前（保持所选插件的相对顺序）。
    pub(crate) fn cmd_move_plugins(
        &mut self,
        names: &[String],
        to: usize,
    ) -> Result<Vec<AppEvent>, AppError> {
        let rows = self.state.plugins.clone();
        if rows.is_empty() {
            return Err(AppError("插件列表为空".into()));
        }
        if names.is_empty() {
            return Err(AppError("未选择任何插件".into()));
        }
        let to = to.min(rows.len() - 1);
        let target = rows[to].clone();
        if target.forced || target.missing {
            return Err(AppError("强制插件或缺失插件不参与拖拽排序".into()));
        }
        let lower_names: HashSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        let mut moving: Vec<String> = Vec::new();
        let mut skipped = 0usize;
        for row in &rows {
            if !lower_names.contains(&row.name.to_ascii_lowercase()) {
                continue;
            }
            if row.forced || row.missing || self.loadorder.position(&row.name).is_none() {
                skipped += 1;
                continue;
            }
            if !moving.iter().any(|n| n.eq_ignore_ascii_case(&row.name)) {
                moving.push(row.name.clone());
            }
        }
        if moving.is_empty() {
            return Err(AppError("所选插件都不在 loadorder.txt 中或不可移动".into()));
        }
        if moving
            .iter()
            .any(|n| n.eq_ignore_ascii_case(&target.name))
        {
            return Err(AppError("目标行已在所选插件中，未移动".into()));
        }
        let mut positioned: Vec<(usize, String)> = moving
            .into_iter()
            .map(|n| {
                let pos = self.loadorder.position(&n).unwrap_or(usize::MAX);
                (pos, n)
            })
            .collect();
        positioned.sort_by_key(|(pos, _)| *pos);
        let moving: Vec<String> = positioned.into_iter().map(|(_, n)| n).collect();
        let moving_lower: HashSet<String> =
            moving.iter().map(|n| n.to_ascii_lowercase()).collect();
        let current: Vec<String> = self
            .loadorder
            .names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let remaining: Vec<String> = current
            .iter()
            .filter(|n| !moving_lower.contains(&n.to_ascii_lowercase()))
            .cloned()
            .collect();
        let insert_at = remaining
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&target.name))
            .unwrap_or_else(|| {
                let from_idx = rows
                    .iter()
                    .position(|r| moving.iter().any(|m| m.eq_ignore_ascii_case(&r.name)))
                    .unwrap_or(0);
                if to > from_idx {
                    remaining.len()
                } else {
                    0
                }
            });
        let locked = current
            .iter()
            .take_while(|n| mossc_core::plugin_list::is_forced_load_master(n))
            .count();
        let insert_at = insert_at.max(locked.min(remaining.len()));
        let mut ordered = Vec::with_capacity(current.len());
        ordered.extend_from_slice(&remaining[..insert_at]);
        ordered.extend(moving.iter().cloned());
        ordered.extend_from_slice(&remaining[insert_at..]);
        let changed = self
            .loadorder
            .reorder(&ordered)
            .map_err(|e| AppError(e.to_string()))?;
        if changed == 0 {
            return Ok(vec![AppEvent::Status("加载顺序未变化".into())]);
        }
        let new_bytes = self.loadorder.to_bytes();
        let path = self.profile_dir.join("loadorder.txt");
        AtomicStore::save(&path, &new_bytes)
            .map_err(|e| AppError(format!("写入 loadorder.txt 失败：{e}")))?;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        let skipped_note = if skipped > 0 {
            format!("（跳过 {skipped} 个不可移动项）")
        } else {
            String::new()
        };
        Ok(self.ok_state(format!(
            "已将 {} 个插件移动到“{}”之前{}",
            moving.len(),
            target.name,
            skipped_note
        )))
    }

    pub(super) fn build_plugin_view(
        &mut self,
        enabled: Vec<String>,
        key: PluginViewKey,
    ) -> Result<CachedPluginView, AppError> {
        // 从已缓存的层扫描结果派生顶层插件文件（低→高：游戏 Data，然后启用模组）。
        // 轻量启动阶段尚无递归层扫描，先并行读取各启用模组顶层目录名（不进入子目录）；
        // 插件只能位于 Data/模组根目录，后续后台扫描完成也不会改变插件清单结果。
        let dirs: Vec<PathBuf> = enabled.iter().map(|name| self.mods_dir.join(name)).collect();
        let needs_top = dirs
            .iter()
            .any(|dir| !self.caches.dir_scans.contains_key(dir));
        if needs_top {
            ensure_top_level_scans(&mut self.caches.top_level_scans, &dirs);
        }
        // 可选 ESP：启用模组在 meta.ini 中标记的可选插件不参与发现；
        // 禁用模组与可选 ESP 对应的 plugins.txt 残留项也不在右侧列表显示。
        let mut optional_by_mod: HashMap<String, HashSet<String>> = HashMap::new();
        for name in &enabled {
            let dir = self.mods_dir.join(name);
            let mc = self.meta_cache_entry(&dir);
            if let Some(meta) = mc.meta {
                if !meta.optional_esps.is_empty() {
                    optional_by_mod.insert(
                        name.clone(),
                        meta.optional_esps
                            .into_iter()
                            .map(|s| s.to_ascii_lowercase())
                            .collect(),
                    );
                }
            }
        }
        let disabled_dirs: Vec<PathBuf> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod && e.state == ModState::Disabled)
            .filter(|e| self.caches.mod_dir_exists.get(&e.name).copied().unwrap_or(false))
            .map(|e| self.mods_dir.join(&e.name))
            .collect();
        ensure_top_level_scans(&mut self.caches.top_level_scans, &disabled_dirs);
        let mut hidden_missing: HashSet<String> = HashSet::new();
        for dir in &disabled_dirs {
            if let Some(files) = self.caches.top_level_scans.get(dir) {
                for p in crate::checks::plugin_names_from_top_level(files) {
                    hidden_missing.insert(p.to_ascii_lowercase());
                }
            }
        }
        let mut discovered = self.caches.game_plugins.clone();
        for name in &enabled {
            let dir = self.mods_dir.join(name);
            let optional = optional_by_mod.get(name);
            let files: Option<&[String]> = self
                .caches
                .dir_scans
                .get(&dir)
                .map(|v| v.as_slice())
                .or_else(|| {
                    if needs_top {
                        self.caches.top_level_scans.get(&dir).map(Vec::as_slice)
                    } else {
                        None
                    }
                });
            if let Some(files) = files {
                for rel in files {
                    if !rel.contains('/') && PluginExt::from_name(rel).is_some() {
                        let lower = rel.to_ascii_lowercase();
                        if optional.is_some_and(|set| set.contains(&lower)) {
                            hidden_missing.insert(lower);
                            continue;
                        }
                        discovered.insert(lower, dir.join(rel));
                    }
                }
            }
        }
        let dir_to_mod: HashMap<PathBuf, String> = enabled
            .iter()
            .map(|name| (self.mods_dir.join(name), name.clone()))
            .collect();

        let missing_paths: Vec<PathBuf> = discovered
            .values()
            .filter(|p| !self.caches.plugin_meta_cache.contains_key(*p))
            .cloned()
            .collect();
        if !missing_paths.is_empty() {
            // 并行读取缺失插件头（只读文件头），避免首次加载 300+ 插件时逐个同步打开文件。
            let parsed = parallel_map(&missing_paths, |path| {
                (path.clone(), PluginHeader::parse_file(path))
            });
            for (path, result) in parsed {
                self.caches.plugin_meta_cache.entry(path).or_insert(result);
            }
        }
        let load_refs: Vec<String> = self.loadorder.names().into_iter().map(str::to_owned).collect();
        let plugins_txt = &self.plugins_txt;
        let ccc = &self.ccc;
        let pmc = &mut self.caches.plugin_meta_cache;
        let mut list = PluginList::build_with(&discovered, plugins_txt, ccc, &load_refs, |path| {
            if let Some(cached) = pmc.get(path) {
                return cached.clone();
            }
            let result = PluginHeader::parse_file(path);
            pmc.insert(path.to_path_buf(), result.clone());
            result
        });
        if !hidden_missing.is_empty() {
            // 隐藏“已禁用模组 / 可选 ESP / 已删除模组”在 plugins.txt 中的残留项；
            // 仍能从游戏本体或其它启用模组找到实际文件的同名插件照常保留。
            let before = list.entries.len();
            list.entries
                .retain(|e| !(e.path.is_none() && hidden_missing.contains(&e.name.to_ascii_lowercase())));
            if list.entries.len() != before {
                // 隐藏项可能曾占用运行时索引或充当缺失 master，重新计算索引/缺 master/统计。
                let effective_keys: HashSet<String> = list
                    .entries
                    .iter()
                    .filter(|e| e.effective_active)
                    .map(|e| e.name.to_ascii_lowercase())
                    .collect();
                let mut regular: u32 = 0;
                let mut light: u32 = 0;
                for e in list.entries.iter_mut() {
                    e.runtime_index = None;
                    if !e.effective_active {
                        continue;
                    }
                    if let Some(h) = &e.header {
                        e.missing_masters = h
                            .masters
                            .iter()
                            .filter(|m| !effective_keys.contains(&m.to_ascii_lowercase()))
                            .cloned()
                            .collect();
                    }
                    if e.is_light {
                        if light <= 0xFFF {
                            e.runtime_index = Some(format!("FE:{light:03X}"));
                        }
                        light = light.saturating_add(1);
                    } else {
                        if regular <= 0xFF {
                            e.runtime_index = Some(format!("{regular:02X}"));
                        }
                        regular = regular.saturating_add(1);
                    }
                }
                list.stats = compute_plugin_stats(&list.entries);
            }
        }
        let stats = list.stats;
        let dirty_map = &self.dirty_plugins;
        let mut rows = Vec::with_capacity(list.entries.len());
        let mut order = 0usize;
        for e in list.entries.iter() {
            order += 1;
            let source_mod = e
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .and_then(|parent| dir_to_mod.get(parent).cloned());
            let mut row = plugin_row_from_entry(e, order, source_mod);
            if let Some(d) = dirty_map.get(&e.name.to_ascii_lowercase()) {
                row.dirty = Some(d.summary());
                if !row.badges.iter().any(|b| b == "脏插件") {
                    row.badges.push("脏插件".into());
                }
            }
            rows.push(row);
        }
        Ok(CachedPluginView {
            key,
            rows,
            stats,
        })
    }
}
