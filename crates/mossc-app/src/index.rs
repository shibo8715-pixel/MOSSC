//! 会话缓存与增量索引：层目录扫描缓存、冲突目录、冲突报告、元数据、插件头与插件视图。
//!
//! 失效规则见主文档 7.2：
//! - 写盘/启用切换：只重扫新增层，移除层直接复用其余缓存重建目录；
//! - 拖拽排序：不重扫目录、不重建冲突目录，只重算报告顺序；
//! - 清理 Overwrite：只作废 Overwrite 扫描、目录、报告和插件视图；
//! - 保存 meta：只作废该模组目录的 meta 缓存；
//! - refresh：清空全部会话缓存并重新读盘。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::SystemTime;

use mossc_core::conflict::{ConflictCatalog, ConflictLayer};
use mossc_core::meta::ModMeta;
use mossc_core::plugin_header::{HeaderError, PluginHeader};
use mossc_core::plugin_list::PluginListStats;

use crate::model::{
    ArchiveRow, LanguagePackageInfo, PluginRow, ThemePackageInfo, ToolPluginInfo, VirtualDataTree,
};

/// 冷启动/刷新时并行扫描层的最大线程数。
pub const MAX_SCAN_THREADS: usize = 8;

/// FNV-1a 64 位哈希（仅用于会话内缓存键，不作安全用途）。
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// `meta.ini` 缓存项。
#[derive(Debug, Clone, Default)]
pub struct MetaCacheEntry {
    /// 解析成功的元数据（文件不存在或解析失败为 None）。
    pub meta: Option<ModMeta>,
    /// 解析错误（供诊断；文件不存在不算错误）。
    pub error: Option<String>,
    /// 文件是否存在。
    pub exists: bool,
}

/// 插件视图缓存键：启用模组顺序 + 三份 profile 文本哈希。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginViewKey {
    pub enabled_low_to_high: Vec<String>,
    pub plugins_hash: u64,
    pub loadorder_hash: u64,
    pub ccc_hash: u64,
}

/// 缓存的插件清单视图（直接生成 UI 行，避免每次状态刷新重读插件头）。
#[derive(Debug, Clone)]
pub struct CachedPluginView {
    pub key: PluginViewKey,
    pub rows: Vec<PluginRow>,
    pub stats: PluginListStats,
}

/// 缓存的虚拟 Data 目录树 + 归档列表（按已启用模组低→高顺序缓存）。
#[derive(Debug, Clone)]
pub struct CachedVirtualData {
    pub key: Vec<String>,
    pub tree: std::sync::Arc<VirtualDataTree>,
    pub archives: Vec<ArchiveRow>,
}

/// 外部扩展包（主题 / 语言 / 工具插件）会话缓存：只读一次磁盘并解析，
/// 状态刷新与 AppState 克隆共享同一份 Arc，避免每次操作重复解析与深拷贝语言词表。
#[derive(Debug, Clone, Default)]
pub struct ExtensionCaches {
    pub themes: Arc<Vec<ThemePackageInfo>>,
    pub languages: Arc<Vec<LanguagePackageInfo>>,
    pub tool_plugins: Arc<Vec<ToolPluginInfo>>,
}

/// 应用会话缓存。
#[derive(Debug, Default)]
pub struct AppCaches {
    /// 层目录 → 递归文件相对路径（扫描缓存的唯一磁盘扫描来源；用 `Arc` 便于后台线程零拷贝共享快照）。
    pub dir_scans: HashMap<PathBuf, Arc<Vec<String>>>,
    /// 层目录 → 顶层文件名（轻量启动时供插件清单先构建，不递归子目录）。
    pub top_level_scans: HashMap<PathBuf, Vec<String>>,
    /// 当前冲突目录（按层集合构建，与顺序无关）。
    pub conflict_catalog: Option<ConflictCatalog>,
    /// 冲突目录包含的层集合（用于判断是否需要重建；不含顺序）。
    pub catalog_members: Vec<(String, PathBuf)>,
    /// 冲突目录对应的警告（来自层目录缺失等）。
    pub catalog_warnings: Vec<String>,
    /// 最近一次冲突报告（供状态构建与诊断复用）。
    pub conflict_report: Option<mossc_core::conflict::ConflictReport>,
    /// 最近一次冲突报告对应的层顺序键（顺序不变时直接复用报告，不重算）。
    pub conflict_report_key: Option<Vec<String>>,
    /// 存档备份目录 → （目录修改时间，文件数）缓存，避免每次状态刷新递归统计整棵备份树。
    pub save_backup_counts: HashMap<PathBuf, (Option<SystemTime>, usize)>,
    /// 冲突关系映射缓存（键 = 冲突报告顺序键；随 AppState 用 `Arc` 共享，避免每次刷新重建与深拷贝）。
    pub conflict_relations: Option<(Vec<String>, Arc<BTreeMap<String, BTreeMap<String, u8>>>)>,
    /// 外部扩展包会话缓存（安装/卸载扩展或刷新时作废）。
    pub extensions: Option<ExtensionCaches>,
    /// 模组目录 → `meta.ini` 缓存。
    pub meta_cache: HashMap<PathBuf, MetaCacheEntry>,
    /// 模组名 → 目录是否存在（避免每次状态刷新对数百个模组逐一做磁盘 stat）。
    pub mod_dir_exists: HashMap<String, bool>,
    /// 插件路径 → 插件头缓存（refresh 清空）。
    pub plugin_meta_cache: HashMap<PathBuf, Result<PluginHeader, HeaderError>>,
    /// 游戏 `Data` 顶层插件文件（低优先级起点）。
    pub game_plugins: BTreeMap<String, PathBuf>,
    /// 游戏 `Data` 递归文件列表缓存（虚拟 Data 视图最底层）；`None` 表示尚未扫描。
    pub game_data_files: Option<Arc<Vec<String>>>,
    /// 虚拟 Data 树与归档列表缓存（启用层顺序不变时复用，避免每次状态刷新重算）。
    pub virtual_data: Option<CachedVirtualData>,
    /// 插件清单视图缓存。
    pub plugin_view: Option<CachedPluginView>,
    /// Overwrite 文件数与字节数缓存（顶层数据页首行/清理后更新）。
    pub overwrite_usage: (usize, u64),
    /// 可执行程序路径 → 图标缓存 `.ico` 路径（None 表示无图标/解析失败，避免重复读 PE）。
    pub exe_icons: HashMap<String, Option<String>>,
}

impl AppCaches {
    
    /// 清理 Overwrite 相关缓存（保留模组层扫描与插件头缓存中模组部分）。
    pub fn invalidate_overwrite(&mut self, overwrite_dir: &Path) {
        self.dir_scans.remove(overwrite_dir);
        self.top_level_scans.remove(overwrite_dir);
        self.conflict_catalog = None;
        self.catalog_members.clear();
        self.catalog_warnings.clear();
        self.conflict_report = None;
        self.conflict_report_key = None;
        self.conflict_relations = None;
        self.plugin_view = None;
        self.virtual_data = None;
        self.overwrite_usage = (0, 0);
        self.plugin_meta_cache.retain(|path, _| !path.starts_with(overwrite_dir));
    }

    /// 只作废某模组的 meta 缓存。
    pub fn invalidate_meta(&mut self, mod_dir: &Path) {
        self.meta_cache.remove(mod_dir);
    }
}

/// 快速并行目录扫描：返回相对根目录的文件路径（`/` 分隔），跳过重解析点；
/// 与核心扫描语义一致，忽略模组根目录的 `meta.ini` 与 `.mohidden` 标记文件。
pub fn scan_layer_fast(dir: &Path) -> Vec<String> {
    scan_layer_fast_limited(dir, mossc_vfs::io_threads())
}

/// 指定层内最大遍历线程数的层扫描：多层并行扫描时由调用方分配总并发预算，
/// 避免每层各自再开满线程造成过度订阅。
fn scan_layer_fast_limited(dir: &Path, max_workers: usize) -> Vec<String> {
    let mut files = mossc_vfs::walk_tree_limited(dir, max_workers).files;
    files.retain(|p| {
        !(p.eq_ignore_ascii_case("meta.ini") || p.eq_ignore_ascii_case(".mohidden"))
    });
    files
}

/// 确保给定目录都已进入 `dir_scans` 缓存（缺失目录扫描为空列表）。
///
/// 缺失层超过 1 个时使用最多 [`MAX_SCAN_THREADS`] 个 `std::thread::scope` 线程并行扫描。
pub fn ensure_layer_scans(
    dir_scans: &mut HashMap<PathBuf, Arc<Vec<String>>>,
    dirs: &[PathBuf],
) {
    let mut missing: Vec<PathBuf> = Vec::new();
    for d in dirs {
        if !dir_scans.contains_key(d) && !missing.contains(d) {
            missing.push(d.clone());
        }
    }
    if missing.is_empty() {
        return;
    }
    if missing.len() == 1 {
        let files = scan_layer_fast(&missing[0]);
        dir_scans.insert(missing.remove(0), Arc::new(files));
        return;
    }
    let next = AtomicUsize::new(0);
    let workers = missing.len().min(MAX_SCAN_THREADS);
    // 总并发预算按层数均分给各层的目录遍历线程，所有层合计不超过 I/O 线程预算。
    let per_layer_workers = (mossc_vfs::io_threads() / workers).max(1);
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<(usize, Vec<String>)>();
        for _ in 0..workers {
            let tx = tx.clone();
            let next = &next;
            let missing = &missing;
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= missing.len() {
                    break;
                }
                let files = scan_layer_fast_limited(&missing[i], per_layer_workers);
                if tx.send((i, files)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        rx.iter().collect()
    });
    for (i, files) in results {
        let dir = missing[i].clone();
        dir_scans.insert(dir, Arc::new(files));
    }
}

/// 并行检查一批模组目录是否存在并写入缓存（缺失条目才发起磁盘 stat）。
pub fn ensure_mod_dir_exists(
    mod_dir_exists: &mut HashMap<String, bool>,
    mods_dir: &Path,
    names: &[String],
) {
    let mut missing: Vec<String> = Vec::new();
    for name in names {
        if !mod_dir_exists.contains_key(name) && !missing.contains(name) {
            missing.push(name.clone());
        }
    }
    if missing.is_empty() {
        return;
    }
    if missing.len() == 1 {
        let exists = mods_dir.join(&missing[0]).is_dir();
        mod_dir_exists.insert(missing.remove(0), exists);
        return;
    }
    let next = AtomicUsize::new(0);
    let results: Vec<(usize, bool)> = std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<(usize, bool)>();
        let workers = missing.len().min(MAX_SCAN_THREADS);
        for _ in 0..workers {
            let tx = tx.clone();
            let next = &next;
            let missing = &missing;
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= missing.len() {
                    break;
                }
                let exists = mods_dir.join(&missing[i]).is_dir();
                if tx.send((i, exists)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        rx.iter().collect()
    });
    for (i, exists) in results {
        mod_dir_exists.insert(missing[i].clone(), exists);
    }
}

/// 扫描单个目录顶层文件名（不递归、不跟随符号链接；跳过根 `meta.ini` / `.mohidden`）。
pub fn scan_top_level_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("meta.ini") || name.eq_ignore_ascii_case(".mohidden") {
            continue;
        }
        out.push(name);
    }
    out.sort();
    out
}

/// 并行补齐顶层文件扫描缓存（用于轻量启动阶段快速构建插件列表）。
pub fn ensure_top_level_scans(
    top_level_scans: &mut HashMap<PathBuf, Vec<String>>,
    dirs: &[PathBuf],
) {
    let mut missing: Vec<PathBuf> = Vec::new();
    for d in dirs {
        if !top_level_scans.contains_key(d) && !missing.contains(d) {
            missing.push(d.clone());
        }
    }
    if missing.is_empty() {
        return;
    }
    if missing.len() == 1 {
        let files = scan_top_level_files(&missing[0]);
        top_level_scans.insert(missing.remove(0), files);
        return;
    }
    let next = AtomicUsize::new(0);
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<(usize, Vec<String>)>();
        let workers = missing.len().min(MAX_SCAN_THREADS);
        for _ in 0..workers {
            let tx = tx.clone();
            let next = &next;
            let missing = &missing;
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= missing.len() {
                    break;
                }
                let files = scan_top_level_files(&missing[i]);
                if tx.send((i, files)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        rx.iter().collect()
    });
    for (i, files) in results {
        let dir = missing[i].clone();
        top_level_scans.insert(dir, files);
    }
}

/// 由当前层列表与扫描缓存构建冲突目录（只补扫缺失目录，不重复扫描已有缓存）。
pub fn catalog_from_cached_layers(
    layers: &[ConflictLayer],
    caches: &mut AppCaches,
) -> ConflictCatalog {
    let warnings = layer_warnings(layers);
    catalog_from_cached_layers_with_warnings(layers, caches, warnings)
}

/// 与 [`catalog_from_cached_layers`] 相同，但由调用方提供已缓存/并行探测好的目录警告。
pub fn catalog_from_cached_layers_with_warnings(
    layers: &[ConflictLayer],
    caches: &mut AppCaches,
    warnings: Vec<String>,
) -> ConflictCatalog {
    let dirs: Vec<PathBuf> = layers.iter().map(|l| l.dir.clone()).collect();
    ensure_layer_scans(&mut caches.dir_scans, &dirs);
    let empty: Vec<String> = Vec::new();
    let refs: Vec<&[String]> = layers
        .iter()
        .map(|l| {
            caches
                .dir_scans
                .get(&l.dir)
                .map(|v| v.as_slice())
                .unwrap_or(empty.as_slice())
        })
        .collect();
    let catalog = ConflictCatalog::from_scanned_layers(layers, &refs, warnings);
    caches.conflict_catalog = Some(catalog.clone());
    caches.conflict_report_key = None;
    caches.conflict_relations = None;
    caches.catalog_members = layers
        .iter()
        .map(|l| (l.name.clone(), l.dir.clone()))
        .collect();
    caches.catalog_warnings = catalog.warnings().to_vec();
    catalog
}

/// 层目录缺失警告（格式与 core `ConflictCatalog::build` 一致）。
pub fn layer_warnings(layers: &[ConflictLayer]) -> Vec<String> {
    let mut out = Vec::new();
    for layer in layers {
        if !layer.dir.is_dir() {
            out.push(format!(
                "[{}] 目录不存在或不是目录：{}",
                layer.name,
                layer.dir.display()
            ));
        }
    }
    out
}

/// 缓存目录集合是否仍覆盖当前层集合（忽略顺序，只看名字+目录）。
pub fn catalog_covers(caches: &AppCaches, layers: &[ConflictLayer]) -> bool {
    if caches.conflict_catalog.is_none() {
        return false;
    }
    if caches.catalog_members.len() != layers.len() {
        return false;
    }
    layers.iter().all(|l| {
        caches
            .catalog_members
            .iter()
            .any(|(n, d)| n == &l.name && d == &l.dir)
    })
}

/// 递归统计目录内文件数与字节数和（忽略读取错误）。
pub fn directory_usage(dir: &Path) -> (usize, u64) {
    mossc_vfs::directory_usage_fast(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "mossc-index-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn scan_cache_and_catalog_reuse() {
        let root = temp_dir("cache");
        let low = root.join("Low");
        let high = root.join("High");
        fs::create_dir_all(low.join("textures")).unwrap();
        fs::create_dir_all(&high).unwrap();
        fs::create_dir_all(high.join("Textures")).unwrap();
        fs::write(low.join("textures/a.dds"), b"low").unwrap();
        fs::write(high.join("Textures/A.dds"), b"high").unwrap();
        fs::write(high.join("plugin.esp"), b"x").unwrap();
        let layers = vec![
            ConflictLayer { name: "Low".into(), dir: low.clone() },
            ConflictLayer { name: "High".into(), dir: high.clone() },
        ];
        let mut caches = AppCaches::default();
        let catalog = catalog_from_cached_layers(&layers, &mut caches);
        assert_eq!(catalog.total_files(), 2);
        assert!(caches.dir_scans.contains_key(&low));
        assert!(caches.dir_scans.contains_key(&high));
        let report = catalog.report(&catalog.layer_names().to_vec());
        assert_eq!(report.unique_files, 1);
        assert_eq!(report.conflicting_files, 1);
        assert!(catalog_covers(&caches, &layers));
        // 删掉盘上文件但缓存仍覆盖：复用缓存时不会重扫
        fs::remove_file(low.join("textures/a.dds")).unwrap();
        assert!(catalog_covers(&caches, &layers));
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn parallel_scan_fetches_all_missing_layers() {
        let root = temp_dir("parallel");
        let mut dirs = Vec::new();
        for i in 0..12 {
            let d = root.join(format!("m{i}"));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("f.txt"), format!("{i}")).unwrap();
            dirs.push(d);
        }
        let mut cache = HashMap::new();
        ensure_layer_scans(&mut cache, &dirs);
        assert_eq!(cache.len(), 12);
        for d in &dirs {
            assert_eq!(cache[d].as_slice(), &["f.txt".to_string()]);
        }
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}