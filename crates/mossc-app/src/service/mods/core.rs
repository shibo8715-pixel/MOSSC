//! 模组核心操作：列表读写、启停、排序、分组符与模组创建。

use super::super::*;

impl AppService {
    pub(crate) fn modlist_path(&self) -> PathBuf {
        self.profile_dir.join("modlist.txt")
    }

    pub(crate) fn save_modlist(&mut self, new_ml: ModList, what: &str) -> Result<(), AppError> {
        let bytes = new_ml.to_bytes();
        AtomicStore::save(&self.modlist_path(), &bytes)
            .map_err(|e| AppError(format!("写入 modlist.txt 失败（{what}）：{e}")))?;
        self.modlist = new_ml;
        Ok(())
    }

    /// 写盘后从 plugins.txt / loadorder.txt 清理已卸载模组的插件登记；
    /// 仍由游戏本体（含 Skyrim.ccc）或其它启用模组提供的插件保留登记。
    pub(crate) fn cleanup_uninstalled_mod_plugins(
        &mut self,
        removed_mods: &[String],
        removed_plugins: &[String],
    ) -> Result<(), AppError> {
        if removed_plugins.is_empty() {
            return Ok(());
        }
        let game_data = self.game_dir.join("Data");
        let remaining_enabled: Vec<PathBuf> = self
            .modlist
            .enabled_mods_low_to_high()
            .into_iter()
            .filter(|n| !removed_mods.iter().any(|r| r.eq_ignore_ascii_case(n)))
            .map(|n| self.mods_dir.join(n))
            .collect();
        let mut ptx = self.plugins_txt.clone();
        let mut ptx_changed = false;
        let mut lo = self.loadorder.clone();
        let mut lo_changed = false;
        for plugin in removed_plugins {
            if self.ccc.iter().any(|c| c.eq_ignore_ascii_case(plugin))
                || game_data.join(plugin).is_file()
                || remaining_enabled
                    .iter()
                    .any(|dir| dir.join(plugin).is_file())
            {
                continue;
            }
            ptx_changed |= ptx.remove_entry(plugin);
            lo_changed |= lo.remove_plugin(plugin);
        }
        if ptx_changed {
            self.save_plugins_txt(ptx)?;
        }
        if lo_changed {
            let path = self.profile_dir.join("loadorder.txt");
            AtomicStore::save(&path, &lo.to_bytes())
                .map_err(|e| AppError(format!("写入 loadorder.txt 失败：{e}")))?;
            self.loadorder = lo;
        }
        Ok(())
    }

    /// 写入 `plugins.txt` 并同步内存状态，供模组联启停与插件页共用。
    pub(crate) fn save_plugins_txt(&mut self, ptx: PluginsTxt) -> Result<(), AppError> {
        let path = self.profile_dir.join("plugins.txt");
        AtomicStore::save(&path, &ptx.to_bytes())
            .map_err(|e| AppError(format!("写入 plugins.txt 失败：{e}")))?;
        self.plugins_txt = ptx;
        Ok(())
    }

    /// 按模组启停目标调整单个插件在 `plugins.txt` 中的状态；
    /// 可选 ESP 启用时保持停用，禁用模组时统一停用其插件。返回是否有变更。
    pub(crate) fn apply_plugin_state(
        &self,
        ptx: &mut PluginsTxt,
        plugin: &str,
        enabled: bool,
        optional: bool,
    ) -> bool {
        let mut changed = false;
        if enabled {
            if optional {
                if ptx.position(plugin).is_some() {
                    if let Ok(c) = toggle_plugin(ptx, plugin, false, &self.ccc) {
                        changed |= c;
                    }
                }
                return changed;
            }
            if ptx.position(plugin).is_none() {
                changed |= ptx.append_entry(plugin, false);
            }
            if let Ok(c) = toggle_plugin(ptx, plugin, true, &self.ccc) {
                changed |= c;
            }
        } else if ptx.position(plugin).is_some() {
            if let Ok(c) = toggle_plugin(ptx, plugin, false, &self.ccc) {
                changed |= c;
            }
        }
        changed
    }

    // ───────────────────────── 排序备份 / 批量启停 ─────────────────────────

    pub(crate) fn mod_order_backup_dir(&self) -> PathBuf {
        self.profile_dir.join("order_backups").join("mods")
    }

    pub(crate) fn plugin_order_backup_dir(&self) -> PathBuf {
        self.profile_dir.join("order_backups").join("plugins")
    }

    pub(crate) fn cmd_set_all_mods_enabled(&mut self, enabled: bool) -> Result<Vec<AppEvent>, AppError> {
        let mut ml = self.modlist.clone();
        let len = ml.len();
        let mut changed = 0usize;
        for idx in 0..len {
            let Some(entry) = ml.entries().get(idx) else {
                break;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                continue;
            }
            if (entry.state == ModState::Enabled) == enabled {
                continue;
            }
            if ml
                .set_enabled(idx, enabled)
                .map_err(|e| AppError(e.to_string()))?
            {
                changed += 1;
            }
        }
        if changed == 0 {
            return Ok(vec![AppEvent::Status(format!(
                "所有模组已经是{}状态",
                if enabled { "启用" } else { "禁用" }
            ))]);
        }
        self.save_modlist(ml, if enabled { "启用所有模组" } else { "禁用所有模组" })?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已{}所有模组（{changed} 个）",
            if enabled { "启用" } else { "禁用" }
        )))
    }

    /// 模组列表（普通模组条目）+ 模组目录中已有的文件夹名，用于安装同名冲突检测。
    pub(crate) fn existing_mod_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Mod)
            .map(|e| e.name.clone())
            .collect();
        if let Ok(rd) = fs::read_dir(&self.mods_dir) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    let n = e.file_name().to_string_lossy().to_string();
                    // 分隔符占位空目录不是普通模组，不参与安装同名冲突/来源身份扫描。
                    if crate::prefix_core::is_separator_name(&n) {
                        continue;
                    }
                    if !names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                        names.push(n);
                    }
                }
            }
        }
        names
    }

    /// 安装查重所需的已安装模组身份（名称 + `meta.ini` 中的 N 网模组 ID）。
    pub(crate) fn existing_mods(&mut self) -> Vec<crate::install::ExistingMod> {
        let names = self.existing_mod_names();
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let dir = self.mods_dir.join(&name);
            // 复用会话 meta 缓存，避免每次预览都把所有模组的 meta.ini 重新读一遍。
            let meta = self.meta_cache_entry(&dir).meta;
            let nexus_id = meta
                .as_ref()
                .and_then(|m| crate::model::mod_id_from_raw(m.modid.as_deref(), m.url.as_deref()));
            out.push(crate::install::ExistingMod { name, nexus_id });
        }
        out
    }

    /// 启用/禁用某个分组符组（显示在其下方、下一个分组符之前）的全部普通模组。
    pub(crate) fn cmd_set_separator_mods_enabled(&mut self, id: i64, enabled: bool) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Separator {
            return Err(AppError(format!("“{}”不是分组符", entry.name)));
        }
        let sep_name = entry.name.clone();
        let mut ml = self.modlist.clone();
        let mut changed = 0usize;
        let mut seen = 0usize;
        let mut idx = entry_idx;
        while idx > 0 {
            idx -= 1;
            let Some(e) = ml.entries().get(idx).cloned() else {
                break;
            };
            if e.kind == EntryKind::Separator {
                break;
            }
            if e.kind != EntryKind::Mod || e.state == ModState::Unmanaged {
                continue;
            }
            seen += 1;
            if (e.state == ModState::Enabled) == enabled {
                continue;
            }
            if ml
                .set_enabled(idx, enabled)
                .map_err(|err| AppError(err.to_string()))?
            {
                changed += 1;
            }
        }
        let action = if enabled { "启用" } else { "关闭" };
        if seen == 0 {
            return Ok(vec![AppEvent::Status(format!(
                "分组“{sep_name}”内没有可{action}的模组"
            ))]);
        }
        if changed == 0 {
            return Ok(vec![AppEvent::Status(format!(
                "分组“{sep_name}”内的模组已全部{}",
                if enabled { "启用" } else { "关闭" }
            ))]);
        }
        self.save_modlist(ml, if enabled { "分组全部启用" } else { "分组全部关闭" })?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已{action}分组“{sep_name}”内的 {changed} 个模组"
        )))
    }

    pub(crate) fn resolve_entry(&self, id: i64) -> Result<(usize, ModListEntry), AppError> {
        if id < 0 {
            return Err(AppError("Overwrite 是虚拟输出层，不支持该操作".into()));
        }
        let len = self.modlist.len();
        let idx = id as usize;
        if idx >= len {
            return Err(AppError(format!("模组行号无效：{id}（共 {len} 行）")));
        }
        let entry_idx = len - 1 - idx;
        let entry = self
            .modlist
            .entries()
            .get(entry_idx)
            .cloned()
            .ok_or_else(|| AppError(format!("模组行号无效：{id}")))?;
        Ok((entry_idx, entry))
    }

    pub(crate) fn separator_key(&self, name: &str) -> String {
        format!("{}\0{name}", self.profile_name)
    }

    pub(crate) fn cmd_toggle_mod(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        match entry.kind {
            EntryKind::Separator => return Err(AppError("分组符不支持启停".into())),
            EntryKind::Unmanaged => {
                return Err(AppError(format!(
                    "“{}”是非托管条目（游戏本体/DLC），不可启停",
                    entry.name
                )))
            }
            EntryKind::Mod => {}
        }
        if entry.state == ModState::Unmanaged {
            return Err(AppError(format!("“{}”是非托管条目，不可启停", entry.name)));
        }
        let enable = entry.state != ModState::Enabled;
        let mod_plugins = top_level_plugins(&self.mods_dir.join(&entry.name));
        let optional = self
            .mod_optional_esps(&entry.name)
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let mut ml = self.modlist.clone();
        let changed = ml
            .set_enabled(entry_idx, enable)
            .map_err(|e| AppError(e.to_string()))?;
        if !changed {
            return Ok(vec![AppEvent::Status(format!(
                "“{}”已是{}状态",
                entry.name,
                if enable { "启用" } else { "禁用" }
            ))]);
        }
        self.save_modlist(ml, "启停模组")?;
        // 左侧模组启停与右侧 ESP 联动：启用模组时启用其可用插件（可选 ESP 保持停用），
        // 禁用模组时停用其插件；插件清单视图会隐藏禁用模组/可选 ESP 的条目。
        if !mod_plugins.is_empty() {
            let mut ptx = self.plugins_txt.clone();
            let mut ptx_changed = false;
            for plugin in &mod_plugins {
                let is_optional = optional.contains(&plugin.to_ascii_lowercase());
                ptx_changed |= self.apply_plugin_state(&mut ptx, plugin, enable, is_optional);
            }
            if ptx_changed {
                self.save_plugins_txt(ptx)?;
            }
        }
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已{}模组“{}”{}",
            if enable { "启用" } else { "禁用" },
            entry.name,
            if mod_plugins.is_empty() {
                String::new()
            } else if enable {
                format!("，并联动启用 {} 个插件", mod_plugins.iter().filter(|p| !optional.contains(&p.to_ascii_lowercase())).count())
            } else {
                "，其插件已从右侧插件列表移除".to_owned()
            }
        )))
    }

    pub(crate) fn mod_optional_esps(&mut self, mod_name: &str) -> Vec<String> {
        let dir = self.mods_dir.join(mod_name);
        let mc = self.meta_cache_entry(&dir);
        mc.meta.map(|m| m.optional_esps).unwrap_or_default()
    }

    pub(crate) fn cmd_move_mod(&mut self, from: i64, to: i64) -> Result<Vec<AppEvent>, AppError> {
        let len = self.modlist.len();
        if from < 0 || to < 0 {
            return Err(AppError("Overwrite 固定最底，不能参与拖拽排序".into()));
        }
        if from as usize >= len || to as usize >= len {
            return Err(AppError(format!("拖拽位置无效：from={from}, to={to}（共 {len} 行）")));
        }
        let (from_entry, from_item) = self.resolve_entry(from)?;
        if from_item.kind == EntryKind::Unmanaged {
            return Err(AppError(format!(
                "“{}”是非托管条目，不可移动",
                from_item.name
            )));
        }
        // 折叠状态的分组符拖拽时携带其下方整组条目前后移动；展开状态只移动分组符这一行。
        let is_collapsed_group = from_item.kind == EntryKind::Separator
            && self.collapsed.contains(&self.separator_key(&from_item.name));
        let mut ml = self.modlist.clone();
        if is_collapsed_group {
            let changed = ml
                .move_separator_group(from_entry, to as usize)
                .map_err(|e| AppError(e.to_string()))?;
            if !changed {
                return Ok(vec![AppEvent::Status("位置未变化".into())]);
            }
            self.save_modlist(ml, "移动分组")?;
            self.pending_launch = None;
            self.refresh_full();
            return Ok(self.ok_state(format!(
                "已移动分组“{}”到第 {} 位（显示顺序从 0 起）",
                from_item.name, to
            )));
        }
        // 显示顺序低→高与文件顺序高→低相反：显示 id 映射为文件条目序号。
        let to_entry = len - 1 - to as usize;
        ml.move_entry(from_entry, to_entry)
            .map_err(|e| AppError(e.to_string()))?;
        if ml.to_bytes() == self.modlist.to_bytes() {
            return Ok(vec![AppEvent::Status("位置未变化".into())]);
        }
        self.save_modlist(ml, "移动模组")?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已移动“{}”到第 {} 位（显示顺序从 0 起）",
            from_item.name, to
        )))
    }

    pub(crate) fn cmd_move_mods(&mut self, ids: &[i64], to: i64) -> Result<Vec<AppEvent>, AppError> {
        if ids.is_empty() {
            return Err(AppError("未选择任何模组".into()));
        }
        let (target_idx, target_entry) = self.resolve_entry(to)?;
        if target_entry.kind != EntryKind::Mod || target_entry.state == ModState::Unmanaged {
            return Err(AppError("只能拖拽到普通模组行进行批量排序".into()));
        }
        let mut moving: Vec<usize> = Vec::new();
        for &id in ids {
            let Ok((entry_idx, entry)) = self.resolve_entry(id) else {
                continue;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                continue;
            }
            if !moving.contains(&entry_idx) {
                moving.push(entry_idx);
            }
        }
        if moving.is_empty() {
            return Err(AppError("所选项目中没有可排序的普通模组".into()));
        }
        if moving.contains(&target_idx) {
            return Ok(vec![AppEvent::Status("目标行已在所选模组中，未移动".into())]);
        }
        let mut ml = self.modlist.clone();
        let changed = ml
            .move_entries_before(&moving, target_idx)
            .map_err(|e| AppError(e.to_string()))?;
        if !changed {
            return Ok(vec![AppEvent::Status("位置未变化".into())]);
        }
        self.save_modlist(ml, "批量移动模组")?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已将 {} 个所选模组移动到“{}”之前",
            moving.len(),
            target_entry.name
        )))
    }

    pub(crate) fn cmd_toggle_separator(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Separator {
            return Err(AppError("只有分组符支持折叠/展开".into()));
        }
        let key = self.separator_key(&entry.name);
        let collapsed = if !self.collapsed.remove(&key) {
            self.collapsed.insert(key);
            true
        } else {
            false
        };
        // 折叠/展开只影响显示状态，直接更新内存中的行标记，不重算冲突或虚拟 Data 树。
        if let Some(row) = self.state_mut().mods.iter_mut().find(|m| {
            m.kind.is_separator() && m.name.eq_ignore_ascii_case(&entry.name)
        }) {
            row.collapsed = collapsed;
            row.kind = if collapsed {
                ModKind::SeparatorCollapsed
            } else {
                ModKind::SeparatorExpanded
            };
        }
        Ok(self.ok_state(format!(
            "已{}分组符“{}”",
            if collapsed { "折叠" } else { "展开" },
            entry.name
        )))
    }

    pub(crate) fn cmd_create_mod(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let trimmed = name.trim().to_owned();
        validate_top_level_name(&trimmed)?;
        if trimmed.ends_with('.') || trimmed.ends_with(' ') {
            return Err(AppError(format!("模组名不能以点或空格结尾：{name}")));
        }
        if trimmed.eq_ignore_ascii_case("Overwrite") || trimmed.ends_with("_separator") {
            return Err(AppError(format!("该名称保留给 Overwrite 或分组符，不能用于普通模组：{trimmed}")));
        }
        let mod_dir = self.mods_dir.join(&trimmed);
        if mod_dir.exists() {
            return Err(AppError(format!("模组目录已存在：{}", mod_dir.display())));
        }
        let mut ml = self.modlist.clone();
        ml.append_mod(&trimmed, true)
            .map_err(|e| AppError(e.to_string()))?;
        fs::create_dir_all(&self.mods_dir)
            .map_err(|e| AppError(format!("创建模组根目录失败：{e}")))?;
        fs::create_dir(&mod_dir)
            .map_err(|e| AppError(format!("创建模组目录失败（{}）：{e}", mod_dir.display())))?;
        if let Err(e) = self.save_modlist(ml, "新建模组") {
            let _ = fs::remove_dir(&mod_dir);
            return Err(e);
        }
        self.caches.dir_scans.remove(&mod_dir);
        self.caches.top_level_scans.remove(&mod_dir);
        self.caches.mod_dir_exists.insert(trimmed.clone(), true);
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已新建模组“{trimmed}”并启用")))
    }

    /// 原版 MO2/MOSSC 分隔符占位目录的 `meta.ini` 标准模板（CRLF，与现有数据逐字节一致）。
    const SEPARATOR_META_BYTES: &'static [u8] = b"[General]\r\nmodid=0\r\nversion=\r\nnewestVersion=\r\ncategory=0\r\ninstallationFile=\r\n\r\n[installedFiles]\r\nsize=0\r\n";

    fn ensure_separator_meta_file(dir: &Path) -> Result<(), AppError> {
        let meta = dir.join("meta.ini");
        if meta.is_file() {
            return Ok(());
        }
        fs::write(&meta, Self::SEPARATOR_META_BYTES)
            .map_err(|e| AppError(format!("写入分隔符 meta.ini 失败（{}）：{e}", meta.display())))
    }

    /// 确保分隔符在 `mods/` 下有对应的占位空目录与 `meta.ini`；返回是否新建了目录。
    fn ensure_separator_placeholder_dir(&self, name: &str) -> Result<bool, AppError> {
        let dir = self.mods_dir.join(name);
        if dir.exists() {
            if !dir.is_dir() {
                return Err(AppError(format!(
                    "同名文件已存在，无法创建分隔符占位目录：{}",
                    dir.display()
                )));
            }
            Self::ensure_separator_meta_file(&dir)?;
            return Ok(false);
        }
        fs::create_dir_all(&self.mods_dir)
            .map_err(|e| AppError(format!("创建模组根目录失败：{e}")))?;
        fs::create_dir(&dir)
            .map_err(|e| AppError(format!("创建分隔符占位目录失败（{}）：{e}", dir.display())))?;
        if let Err(e) = Self::ensure_separator_meta_file(&dir) {
            let _ = mossc_vfs::remove_tree_fast(&dir);
            return Err(e);
        }
        Ok(true)
    }

    pub(crate) fn cmd_create_separator(&mut self, name: String) -> Result<Vec<AppEvent>, AppError> {
        let mut ml = self.modlist.clone();
        let actual = ml
            .append_empty_separator_at_ui_end(&name)
            .map_err(|e| AppError(e.to_string()))?;
        let created_dir = self.ensure_separator_placeholder_dir(&actual)?;
        if let Err(e) = self.save_modlist(ml, "新建分组符") {
            if created_dir {
                let _ = mossc_vfs::remove_tree_fast(&self.mods_dir.join(&actual));
            }
            return Err(e);
        }
        self.refresh_full();
        Ok(self.ok_state(format!(
            "已新建分组符“{actual}”（已创建占位目录与 meta.ini）"
        )))
    }

    pub(crate) fn cmd_rename_separator(&mut self, id: i64, name: String) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Separator {
            return Err(AppError("只有分组符支持重命名".into()));
        }
        let old_name = entry.name.clone();
        let mut ml = self.modlist.clone();
        let new_name = ml
            .rename_entry(entry_idx, &name)
            .map_err(|e| AppError(e.to_string()))?;
        let old_dir = self.mods_dir.join(&old_name);
        let new_dir = self.mods_dir.join(&new_name);
        let mut renamed_dirs: Option<(PathBuf, PathBuf)> = None;
        let mut created_dir: Option<PathBuf> = None;
        if old_name != new_name {
            if old_dir.exists() {
                if !old_dir.is_dir() {
                    return Err(AppError(format!(
                        "原分隔符占位路径不是文件夹：{}",
                        old_dir.display()
                    )));
                }
                if new_dir.exists() {
                    return Err(AppError(format!(
                        "目标分隔符占位目录已存在：{}",
                        new_dir.display()
                    )));
                }
                if old_name.eq_ignore_ascii_case(&new_name) {
                    let tmp = self.mods_dir.join(format!(
                        ".mossc-sep-rename-{}-{}",
                        std::process::id(),
                        now_unix_millis()
                    ));
                    if let Err(e) = fs::rename(&old_dir, &tmp)
                        .and_then(|_| fs::rename(&tmp, &new_dir))
                    {
                        let _ = fs::rename(&tmp, &old_dir);
                        return Err(AppError(format!(
                            "重命名分隔符占位目录失败（未改动 modlist）：{e}"
                        )));
                    }
                } else if let Err(e) = fs::rename(&old_dir, &new_dir) {
                    return Err(AppError(format!(
                        "重命名分隔符占位目录失败（未改动 modlist）：{e}"
                    )));
                }
                if let Err(e) = Self::ensure_separator_meta_file(&new_dir) {
                    let _ = fs::rename(&new_dir, &old_dir);
                    return Err(e);
                }
                renamed_dirs = Some((old_dir, new_dir));
            } else if new_dir.exists() {
                if !new_dir.is_dir() {
                    return Err(AppError(format!(
                        "目标分隔符占位路径不是文件夹：{}",
                        new_dir.display()
                    )));
                }
                Self::ensure_separator_meta_file(&new_dir)?;
            } else {
                let created = self.ensure_separator_placeholder_dir(&new_name)?;
                if created {
                    created_dir = Some(new_dir);
                }
            }
        }
        if let Err(e) = self.save_modlist(ml, "重命名分组符") {
            if let Some((from, to)) = renamed_dirs {
                let _ = fs::rename(&to, &from);
            }
            if let Some(dir) = created_dir {
                let _ = mossc_vfs::remove_tree_fast(&dir);
            }
            return Err(e);
        }
        let old_key = self.separator_key(&old_name);
        let new_key = self.separator_key(&new_name);
        if old_name != new_name && self.collapsed.remove(&old_key) {
            self.collapsed.insert(new_key);
        }
        self.refresh_full();
        Ok(self.ok_state(format!("已重命名分组符：“{old_name}” → “{new_name}”")))
    }

    pub(crate) fn cmd_remove_separator(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let (entry_idx, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Separator {
            return Err(AppError("只有分组符支持移除".into()));
        }
        let dir = self.mods_dir.join(&entry.name);
        let dir_exists = dir.exists();
        if dir_exists {
            if !dir.is_dir() {
                return Err(AppError(format!(
                    "分隔符占位路径不是文件夹：{}",
                    dir.display()
                )));
            }
            let mut extra = false;
            if let Ok(rd) = fs::read_dir(&dir) {
                for item in rd.flatten() {
                    let name = item.file_name().to_string_lossy().to_string();
                    let is_file = item.file_type().map(|t| t.is_file()).unwrap_or(false);
                    if !(is_file && name.eq_ignore_ascii_case("meta.ini")) {
                        extra = true;
                        break;
                    }
                }
            }
            if extra {
                return Err(AppError(format!(
                    "分隔符占位目录包含额外文件，已取消移除：{}",
                    dir.display()
                )));
            }
        }
        let old_modlist = self.modlist.clone();
        let mut ml = self.modlist.clone();
        ml.remove_entry(entry_idx)
            .map_err(|e| AppError(e.to_string()))?;
        self.save_modlist(ml, "移除分组符")?;
        if dir_exists {
            if let Err(e) = super::batch::recycle_mod_paths(std::slice::from_ref(&dir)) {
                let _ = AtomicStore::save(&self.modlist_path(), &old_modlist.to_bytes());
                self.modlist = old_modlist;
                return Err(AppError(format!(
                    "移除分隔符占位目录失败（已恢复 modlist.txt）：{e}"
                )));
            }
        }
        self.collapsed.remove(&self.separator_key(&entry.name));
        self.refresh_full();
        Ok(self.ok_state(if dir_exists {
            format!("已移除分组符“{}”（已同步移除占位目录）", entry.name)
        } else {
            format!("已移除分组符“{}”", entry.name)
        }))
    }

    // ───────────────────────── 模组元数据与操作 ─────────────────────────
}
