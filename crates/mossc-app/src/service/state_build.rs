//! 状态投影与索引构建纯函数：虚拟 Data 树、归档列表、后台扫描结果构建与 FNV 哈希。

use super::*;
use super::helpers::*;

/// 合并游戏 Data、启用模组与 Overwrite 的扫描结果，生成虚拟 Data 树和 BSA/BA2 归档列表。
/// 纯函数，不访问 `AppService`，可在后台线程中与冲突扫描一起执行。
pub(super) fn build_virtual_data_result(
    game_data_dir: &Path,
    game_files: &[String],
    mods_dir: &Path,
    overwrite_dir: &Path,
    enabled: &[String],
    dir_scans: &HashMap<PathBuf, Arc<Vec<String>>>,
) -> (Arc<VirtualDataTree>, Vec<ArchiveRow>) {
    // key = 小写相对路径；value = (当前显示路径, 来源层下标, 提供层数)。
    // 显示路径直接借用各层扫描缓存中的字符串，避免为 20 万文件逐个分配多份 String。
    let mut sources: Vec<(&str, &[String])> = Vec::with_capacity(enabled.len() + 2);
    sources.push(("游戏本体", game_files));
    for name in enabled {
        let dir = mods_dir.join(name);
        if let Some(files) = dir_scans.get(&dir) {
            sources.push((name.as_str(), files.as_slice()));
        }
    }
    if let Some(files) = dir_scans.get(overwrite_dir) {
        sources.push(("Overwrite", files.as_slice()));
    }
    let total_hint: usize = sources.iter().map(|(_, files)| files.len()).sum();
    let mut merged: FastHashMap<String, (&str, u32, u32)> =
        HashMap::with_capacity_and_hasher(total_hint, BuildHasherDefault::default());
    for (source_idx, (_, files)) in sources.iter().enumerate() {
        let source_idx = source_idx as u32;
        for rel in *files {
            let key = rel.to_ascii_lowercase();
            match merged.get_mut(&key) {
                Some(slot) => {
                    slot.0 = rel.as_str();
                    slot.1 = source_idx;
                    slot.2 += 1;
                }
                None => {
                    merged.insert(key, (rel.as_str(), source_idx, 1));
                }
            }
        }
    }
    // 先按顶层目录分组，再并行构建各子树，避免单线程对 20 万文件逐个做目录树查找。
    type GroupEntry<'a> = (&'a str, &'a str, u32, u32);
    type TopInfo<'a> = Option<(&'a str, &'a str)>;
    let mut groups: Vec<(TopInfo<'_>, Vec<GroupEntry<'_>>)> = Vec::new();
    let mut group_index: FastHashMap<&str, usize> =
        HashMap::with_hasher(BuildHasherDefault::default());
    let mut archives = Vec::new();
    for (lower_path, (path, source_idx, providers)) in &merged {
        let source = sources[*source_idx as usize].0;
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        // 插件（ESM/ESP/ESL）与封装包（BSA/BA2）分别由“插件”“封装包”栏位展示，
        // 数据栏不再重复显示；归档列表仍在此处收集。
        let is_plugin = matches!(ext.as_str(), "esm" | "esp" | "esl");
        let is_archive = ext == "bsa" || ext == "ba2";
        if is_plugin || is_archive {
            if is_archive {
                let actual = if source == "游戏本体" {
                    game_data_dir.join(path.replace('/', std::path::MAIN_SEPARATOR_STR))
                } else if source == "Overwrite" {
                    overwrite_dir.join(path.replace('/', std::path::MAIN_SEPARATOR_STR))
                } else {
                    mods_dir
                        .join(source)
                        .join(path.replace('/', std::path::MAIN_SEPARATOR_STR))
                };
                let size = fs::metadata(&actual).map(|m| m.len()).unwrap_or(0);
                archives.push(ArchiveRow {
                    format: ext.to_ascii_uppercase(),
                    path: (*path).to_owned(),
                    source: source.to_owned(),
                    size,
                    full_path: actual.to_string_lossy().to_string(),
                });
            }
            continue;
        }
        let (top, rest_path, rest_lower) = match path.split_once('/') {
            Some((top, rest)) => {
                let lower_top = lower_path
                    .split_once('/')
                    .map(|(t, _)| t)
                    .unwrap_or(lower_path.as_str());
                let rest_lower = lower_path
                    .split_once('/')
                    .map(|(_, r)| r)
                    .unwrap_or("");
                (Some((top, lower_top)), rest, rest_lower)
            }
            None => (None, *path, lower_path.as_str()),
        };
        let group_key = top.map(|(_, lower)| lower).unwrap_or("");
        let idx = match group_index.get(group_key) {
            Some(&idx) => idx,
            None => {
                let idx = groups.len();
                groups.push((top, Vec::new()));
                group_index.insert(group_key, idx);
                idx
            }
        };
        groups[idx]
            .1
            .push((rest_path, rest_lower, *source_idx, *providers));
    }
    let built: Vec<(Option<String>, Vec<VirtualDataNode>, usize, usize)> =
        parallel_map(&groups, |(top, entries)| {
            let mut builder = DataTreeBuilder::default();
            for (rest_path, rest_lower, source_idx, providers) in entries {
                builder.insert_file(
                    rest_path,
                    rest_lower,
                    sources[*source_idx as usize].0,
                    *providers as usize,
                );
            }
            match top {
                None => {
                    let (nodes, files, conflicts) = builder.finalize("");
                    (None, nodes, files, conflicts)
                }
                Some((display, lower)) => {
                    let (children, file_count, conflict_count) = builder.finalize(display);
                    let node = VirtualDataNode {
                        name: (*display).to_owned(),
                        path: (*display).to_owned(),
                        is_dir: true,
                        source: String::new(),
                        conflict: conflict_count > 0,
                        providers: 0,
                        file_count,
                        conflict_count,
                        children,
                    };
                    (Some((*lower).to_owned()), vec![node], file_count, conflict_count)
                }
            }
        });
    let mut total_files = 0usize;
    let mut total_conflicts = 0usize;
    let mut root_dirs: Vec<(String, VirtualDataNode)> = Vec::new();
    let mut root_files: Vec<VirtualDataNode> = Vec::new();
    for (key, nodes, files, conflicts) in built {
        total_files += files;
        total_conflicts += conflicts;
        match key {
            Some(key) => {
                if let Some(node) = nodes.into_iter().next() {
                    root_dirs.push((key, node));
                }
            }
            None => root_files.extend(nodes),
        }
    }
    root_dirs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut roots: Vec<VirtualDataNode> =
        Vec::with_capacity(root_dirs.len() + root_files.len());
    roots.extend(root_dirs.into_iter().map(|(_, node)| node));
    roots.extend(root_files);
    let tree = Arc::new(VirtualDataTree {
        roots,
        total_files,
        total_conflicts,
    });
    archives.sort_by(|a, b| {
        a.path
            .to_lowercase()
            .cmp(&b.path.to_lowercase())
            .then(a.path.cmp(&b.path))
    });
    (tree, archives)
}

/// 后台索引线程主函数：并行递归扫描各层、构建冲突目录/报告与虚拟 Data 树。
/// 下载目录封装包摘要不在本线程处理（避免 bsdtar 列表解析拖慢索引耗时/首屏索引完成），
/// 由扫描完成后的独立预热线程异步补齐。
pub(super) fn build_prepared_scan(
    layers: Vec<ConflictLayer>,
    enabled: Vec<String>,
    game_data_dir: PathBuf,
    mods_dir: PathBuf,
    overwrite_dir: PathBuf,
) -> Result<PreparedScan, String> {
    let mut local = AppCaches::default();
    let catalog = catalog_from_cached_layers(&layers, &mut local);
    let report_key: Vec<String> = layers.iter().map(|l| l.name.clone()).collect();
    let report = catalog.report(&report_key);
    let game_data_files = Arc::new(scan_layer_fast(&game_data_dir));
    let mut game_plugins = BTreeMap::new();
    for rel in game_data_files.iter() {
        if !rel.contains('/') && PluginExt::from_name(rel).is_some() {
            game_plugins.insert(rel.to_ascii_lowercase(), game_data_dir.join(rel));
        }
    }
    let overwrite_usage = directory_usage(&overwrite_dir);
    let (tree, archives) = build_virtual_data_result(
        &game_data_dir,
        &game_data_files,
        &mods_dir,
        &overwrite_dir,
        &enabled,
        &local.dir_scans,
    );
    let virtual_data = CachedVirtualData {
        key: enabled,
        tree,
        archives,
    };
    Ok(PreparedScan {
        dir_scans: local.dir_scans,
        catalog: local.conflict_catalog.unwrap_or(catalog),
        members: local.catalog_members,
        warnings: local.catalog_warnings,
        report,
        report_key,
        game_plugins,
        game_data_files,
        overwrite_usage,
        virtual_data,
        dirty_plugins: crate::loot::load_dirty_flags(),
        elapsed_ms: 0.0,
    })
}

/// 轻量 FNV-1a 哈希器：用于数十万条短字符串路径的临时映射，避免默认 SipHash 开销。
#[derive(Default)]
pub(super) struct FastHasher(u64);

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for byte in bytes {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }
}

pub(super) type FastHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

/// 虚拟 Data 目录树构建器（插入完整相对路径，最后一次性整理为排序好的树）。
#[derive(Default)]
pub(super) struct DataTreeBuilder {
    /// 小写目录名 → (展示名, 子构建器)。
    dirs: FastHashMap<String, (String, DataTreeBuilder)>,
    /// 小写文件名 → (展示名, 来源层, 是否冲突, 提供层数)。
    files: FastHashMap<String, (String, String, bool, usize)>,
}

impl DataTreeBuilder {
    fn insert_file(&mut self, path: &str, lower_path: &str, source: &str, providers: usize) {
        let (dir_part, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (dir, name),
            None => ("", path),
        };
        if name.is_empty() {
            return;
        }
        let (lower_dir_part, lower_name) = match lower_path.rsplit_once('/') {
            Some((dir, name)) => (dir, name),
            None => ("", lower_path),
        };
        let mut cur = self;
        if !dir_part.is_empty() {
            let mut lower_iter = lower_dir_part.split('/').filter(|s| !s.is_empty());
            for seg in dir_part.split('/').filter(|s| !s.is_empty()) {
                let lower = lower_iter.next().unwrap_or(seg);
                if !cur.dirs.contains_key(lower) {
                    cur.dirs.insert(
                        lower.to_owned(),
                        (seg.to_owned(), DataTreeBuilder::default()),
                    );
                }
                if let Some(slot) = cur.dirs.get_mut(lower) {
                    if slot.0 != seg {
                        slot.0.clear();
                        slot.0.push_str(seg);
                    }
                    cur = &mut slot.1;
                } else {
                    return;
                }
            }
        }
        if !cur.files.contains_key(lower_name) {
            cur.files.insert(
                lower_name.to_owned(),
                (
                    name.to_owned(),
                    source.to_owned(),
                    providers > 1,
                    providers,
                ),
            );
        }
        if let Some(slot) = cur.files.get_mut(lower_name) {
            if slot.0 != name {
                slot.0.clear();
                slot.0.push_str(name);
            }
            if slot.1 != source {
                slot.1.clear();
                slot.1.push_str(source);
            }
            slot.2 = providers > 1;
            slot.3 = providers;
        }
    }

    /// 返回（排序后的子节点：目录在上文件在下，子树文件数，子树冲突文件数）。
    fn finalize(self, prefix: &str) -> (Vec<VirtualDataNode>, usize, usize) {
        let mut out: Vec<VirtualDataNode> = Vec::with_capacity(self.dirs.len() + self.files.len());
        let mut total_files = 0usize;
        let mut total_conflicts = 0usize;
        let mut dir_items: Vec<(String, VirtualDataNode)> = Vec::with_capacity(self.dirs.len());
        let mut dirs_sorted: Vec<(String, String, DataTreeBuilder)> = self
            .dirs
            .into_iter()
            .map(|(key, (name, builder))| (key, name, builder))
            .collect();
        dirs_sorted.sort_by(|a, b| a.0.cmp(&b.0));
        for (key, name, builder) in dirs_sorted {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let (children, file_count, conflict_count) = builder.finalize(&path);
            total_files += file_count;
            total_conflicts += conflict_count;
            dir_items.push((
                key,
                VirtualDataNode {
                    name,
                    path,
                    is_dir: true,
                    source: String::new(),
                    conflict: conflict_count > 0,
                    providers: 0,
                    file_count,
                    conflict_count,
                    children,
                },
            ));
        }
        out.extend(dir_items.into_iter().map(|(_, node)| node));
        let mut file_items: Vec<(String, VirtualDataNode)> = self
            .files
            .into_iter()
            .map(|(key, (name, source, conflict, providers))| {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                total_files += 1;
                if conflict {
                    total_conflicts += 1;
                }
                (
                    key,
                    VirtualDataNode {
                        name,
                        path,
                        is_dir: false,
                        source,
                        conflict,
                        providers,
                        file_count: 1,
                        conflict_count: usize::from(conflict),
                        children: Vec::new(),
                    },
                )
            })
            .collect();
        file_items.sort_by(|a, b| a.0.cmp(&b.0));
        out.extend(file_items.into_iter().map(|(_, node)| node));
        (out, total_files, total_conflicts)
    }
}

/// 模组 `meta.ini` 在列表行中的投影结果。
pub(super) struct MetaRowProjection {
    pub detail: String,
    pub version: Option<String>,
    pub newest_version: Option<String>,
    pub version_status: ModVersionStatus,
    pub notes: Option<String>,
    pub badge: Option<String>,
}

/// 由目录存在性、是否普通模组与 `meta.ini` 缓存项投影模组行字段（纯函数）。
pub(super) fn project_meta_row(
    dir_exists: bool,
    ordinary: bool,
    meta_entry: Option<&MetaCacheEntry>,
) -> MetaRowProjection {
    let mut detail_parts: Vec<String> = Vec::new();
    let mut version_ui: Option<String> = None;
    let mut newest_version_ui: Option<String> = None;
    let mut version_status = ModVersionStatus::Unknown;
    let mut notes_ui: Option<String> = None;
    if !ordinary {
        detail_parts.push("非托管（游戏本体/DLC）".into());
    } else if dir_exists {
        if let Some(mc) = meta_entry {
            if let Some(err) = &mc.error {
                detail_parts.push(format!("meta.ini 解析失败：{err}"));
            } else if let Some(meta) = &mc.meta {
                if let Some(v) = meta.version.as_ref().filter(|s| !s.trim().is_empty()) {
                    let v = v.trim().to_owned();
                    detail_parts.push(format!("版本 {v}"));
                    version_ui = Some(v);
                }
                if let Some(latest) = meta
                    .newest_version
                    .as_ref()
                    .filter(|s| !s.trim().is_empty())
                {
                    let latest = latest.trim().to_owned();
                    if let Some(local) = version_ui.as_deref() {
                        version_status = if mod_version_is_outdated(local, &latest) {
                            ModVersionStatus::Outdated
                        } else {
                            ModVersionStatus::UpToDate
                        };
                    }
                    newest_version_ui = Some(latest);
                }
                let note_source = meta
                    .notes
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| meta.comments.as_deref().filter(|s| !s.trim().is_empty()));
                if let Some(n) = note_source {
                    let n = n.trim().to_owned();
                    let first = n.lines().next().unwrap_or("").trim();
                    let short: String = first.chars().take(36).collect();
                    detail_parts.push(format!(
                        "备注：{}{}",
                        short,
                        if first.chars().count() > 36 { "…" } else { "" }
                    ));
                    notes_ui = Some(n);
                }
            }
        }
    } else {
        detail_parts.push("目录缺失".into());
    }
    let badge = if ordinary && !dir_exists {
        Some("目录缺失".to_owned())
    } else {
        None
    };
    MetaRowProjection {
        detail: detail_parts.join(" · "),
        version: version_ui,
        newest_version: newest_version_ui,
        version_status,
        notes: notes_ui,
        badge,
    }
}
