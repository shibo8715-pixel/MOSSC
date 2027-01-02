//! 原生 Parallel USVFS 会话与映射准备：VFS 工作线程懒创建、基础映射会话复用、
//! 非阻塞启动映射任务（自定义输出增量追加/退出恢复）。
//!
//! 对齐 Parallel USVFS 的原生批量语义：不再在后台预热阶段反复清空/重建 USVFS 会话，
//! 而是把映射计划缓存在 Rust 侧；启动程序时一次性提交增量目录映射，由
//! `usvfsCreateProcessHooked` 内部并行扫描/合并（或自定义输出增量目录触发原生 flush）。
//! 映射未变化时同一会话直接复用已有 VFS 树，后续启动无需重建。
//!
//! 所有 USVFS 调用仍由 `VfsWorker` 独占线程串行执行；本模块只负责在界面线程上
//! 以非阻塞状态机管理请求代次与结果回收，任何等待都不会阻塞界面。

use super::*;
use crate::launch::{
    base_vfs_mappings_for_plan, compute_incremental_custom_overwrite, vfs_mappings_for_plan,
    IncrementalCustomOverwrite, IncrementalPlanComputation, OutputTreeSnapshot,
};

/// 增量输出映射结果缓存容量上限（按“基础映射指纹 + 程序 + 输出模组来源”区分条目）。
const INCREMENTAL_CACHE_CAPACITY: usize = 8;

/// 增量输出映射结果缓存条目；输出模组快照在同一身份下用于命中判定。
#[derive(Debug, Clone)]
struct IncrementalCacheEntry {
    base_key: u64,
    program_key: String,
    custom_source_key: String,
    snapshot: OutputTreeSnapshot,
    result: Option<IncrementalCustomOverwrite>,
}

/// 增量输出映射缓存身份：基础映射指纹 + 程序名（标题与可执行文件，统一小写） + 输出模组来源。
fn incremental_cache_identity(plan: &LaunchPlan) -> (u64, String, String) {
    let base_key = base_mapping_plan_key(plan);
    let program_key = format!(
        "{}\u{1f}{}",
        plan.executable_title.to_ascii_lowercase(),
        plan.executable_binary.replace('/', "\\").to_ascii_lowercase()
    );
    let custom_source_key = plan
        .dir_mappings
        .iter()
        .find(|m| m.origin == mossc_core::launch::MappingOrigin::CustomOverwrite)
        .map(|m| m.source.replace('/', "\\").to_ascii_lowercase())
        .unwrap_or_default();
    (base_key, program_key, custom_source_key)
}

/// 基础映射计划指纹：与 `base_vfs_mappings_for_plan` 的输入一致（不含自定义输出映射），
/// 用于跨程序/重复启动复用同一份 Rust 侧基础映射快照。
fn base_mapping_plan_key(plan: &LaunchPlan) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    for m in &plan.dir_mappings {
        if m.origin == mossc_core::launch::MappingOrigin::CustomOverwrite {
            continue;
        }
        0u8.hash(&mut hasher);
        m.source.hash(&mut hasher);
        m.destination.hash(&mut hasher);
        m.flags.hash(&mut hasher);
        (m.origin as u8).hash(&mut hasher);
    }
    for m in &plan.file_mappings {
        1u8.hash(&mut hasher);
        m.source.hash(&mut hasher);
        m.destination.hash(&mut hasher);
        m.flags.hash(&mut hasher);
        (m.origin as u8).hash(&mut hasher);
    }
    hasher.finish()
}

/// 增量输出映射缓存文件格式：魔数 + 版本 + 条目数 + 条目序列（全部小端）。
const INCREMENTAL_CACHE_MAGIC: &[u8; 8] = b"MOSSCL1\0";
const INCREMENTAL_CACHE_VERSION: u32 = 1;
const MAX_CACHE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CACHE_STRING_BYTES: usize = 64 * 1024;
const MAX_CACHE_MAPPINGS: usize = 2_000_000;

/// 增量映射磁盘缓存路径：统一收拢到数据根 `cache/launch/` 下。
fn incremental_cache_path(root: &Path) -> PathBuf {
    root.join("cache").join("launch").join("incremental_mapping.bin")
}

fn insert_incremental_cache(
    cache: &mut Vec<IncrementalCacheEntry>,
    entry: IncrementalCacheEntry,
) {
    cache.retain(|e| {
        !(e.base_key == entry.base_key
            && e.program_key == entry.program_key
            && e.custom_source_key == entry.custom_source_key)
    });
    cache.push(entry);
    if cache.len() > INCREMENTAL_CACHE_CAPACITY {
        let remove = cache.len() - INCREMENTAL_CACHE_CAPACITY;
        cache.drain(0..remove);
    }
}

fn push_u32(buf: &mut Vec<u8>, value: u32) {
    buf.extend_from_slice(&value.to_le_bytes());
}

fn push_u64(buf: &mut Vec<u8>, value: u64) {
    buf.extend_from_slice(&value.to_le_bytes());
}

fn push_cache_string(buf: &mut Vec<u8>, value: &str) -> Result<(), String> {
    if value.len() > MAX_CACHE_STRING_BYTES {
        return Err("缓存字符串过长".into());
    }
    push_u32(buf, value.len() as u32);
    buf.extend_from_slice(value.as_bytes());
    Ok(())
}

fn push_cache_mapping(buf: &mut Vec<u8>, mapping: &VfsMapping) -> Result<(), String> {
    match mapping {
        VfsMapping::Directory {
            source,
            destination,
            flags,
        } => {
            buf.push(0);
            push_cache_string(buf, &source.to_string_lossy())?;
            push_cache_string(buf, &destination.to_string_lossy())?;
            push_u32(buf, *flags);
        }
        VfsMapping::File {
            source,
            destination,
            flags,
        } => {
            buf.push(1);
            push_cache_string(buf, &source.to_string_lossy())?;
            push_cache_string(buf, &destination.to_string_lossy())?;
            push_u32(buf, *flags);
        }
    }
    Ok(())
}

fn push_cache_mappings(buf: &mut Vec<u8>, mappings: &[VfsMapping]) -> Result<(), String> {
    if mappings.len() > MAX_CACHE_MAPPINGS {
        return Err("缓存映射数量过多".into());
    }
    push_u32(buf, mappings.len() as u32);
    for mapping in mappings {
        push_cache_mapping(buf, mapping)?;
    }
    Ok(())
}

fn encode_incremental_cache(entries: &[IncrementalCacheEntry]) -> Result<Vec<u8>, String> {
    if entries.len() > INCREMENTAL_CACHE_CAPACITY {
        return Err("缓存条目数量超过上限".into());
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(INCREMENTAL_CACHE_MAGIC);
    push_u32(&mut buf, INCREMENTAL_CACHE_VERSION);
    push_u32(&mut buf, entries.len() as u32);
    for entry in entries {
        push_u64(&mut buf, entry.base_key);
        push_cache_string(&mut buf, &entry.program_key)?;
        push_cache_string(&mut buf, &entry.custom_source_key)?;
        push_u64(&mut buf, entry.snapshot.file_count as u64);
        push_u64(&mut buf, entry.snapshot.dir_count as u64);
        push_u64(&mut buf, entry.snapshot.digest);
        match &entry.result {
            None => buf.push(0),
            Some(inc) => {
                buf.push(1);
                push_cache_mappings(&mut buf, &inc.apply)?;
                push_cache_mappings(&mut buf, &inc.restore)?;
            }
        }
    }
    Ok(buf)
}

struct CacheReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> CacheReader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "缓存文件损坏（长度溢出）".to_owned())?;
        if end > self.data.len() {
            return Err("缓存文件损坏（数据不完整）".into());
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "缓存文件损坏（u32）".to_owned())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let bytes: [u8; 8] = self
            .take(8)?
            .try_into()
            .map_err(|_| "缓存文件损坏（u64）".to_owned())?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn string(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > MAX_CACHE_STRING_BYTES {
            return Err("缓存文件损坏（字符串过长）".into());
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| "缓存文件损坏（非 UTF-8）".into())
    }

    fn mapping(&mut self) -> Result<VfsMapping, String> {
        let tag = self.u8()?;
        let source = PathBuf::from(self.string()?);
        let destination = PathBuf::from(self.string()?);
        let flags = self.u32()?;
        match tag {
            0 => Ok(VfsMapping::Directory {
                source,
                destination,
                flags,
            }),
            1 => Ok(VfsMapping::File {
                source,
                destination,
                flags,
            }),
            _ => Err("缓存文件损坏（未知映射类型）".into()),
        }
    }

    fn mappings(&mut self) -> Result<Vec<VfsMapping>, String> {
        let count = self.u32()? as usize;
        if count > MAX_CACHE_MAPPINGS {
            return Err("缓存文件损坏（映射数量过多）".into());
        }
        let mut out = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            out.push(self.mapping()?);
        }
        Ok(out)
    }
}

fn decode_incremental_cache(data: &[u8]) -> Result<Vec<IncrementalCacheEntry>, String> {
    let mut reader = CacheReader { data, pos: 0 };
    if reader.take(8)? != INCREMENTAL_CACHE_MAGIC {
        return Err("缓存文件头不匹配".into());
    }
    if reader.u32()? != INCREMENTAL_CACHE_VERSION {
        return Err("缓存文件版本不匹配".into());
    }
    let count = reader.u32()? as usize;
    if count > INCREMENTAL_CACHE_CAPACITY {
        return Err("缓存文件条目数超过上限".into());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let base_key = reader.u64()?;
        let program_key = reader.string()?;
        let custom_source_key = reader.string()?;
        let file_count = usize::try_from(reader.u64()?)
            .map_err(|_| "缓存文件损坏（快照计数）".to_owned())?;
        let dir_count = usize::try_from(reader.u64()?)
            .map_err(|_| "缓存文件损坏（快照计数）".to_owned())?;
        let digest = reader.u64()?;
        let result = match reader.u8()? {
            0 => None,
            1 => {
                let apply = reader.mappings()?;
                let restore = reader.mappings()?;
                Some(IncrementalCustomOverwrite { apply, restore })
            }
            _ => return Err("缓存文件损坏（结果标记）".into()),
        };
        entries.push(IncrementalCacheEntry {
            base_key,
            program_key,
            custom_source_key,
            snapshot: OutputTreeSnapshot {
                file_count,
                dir_count,
                digest,
            },
            result,
        });
    }
    if reader.pos != data.len() {
        return Err("缓存文件损坏（存在多余数据）".into());
    }
    Ok(entries)
}

fn load_incremental_cache_file(path: &Path) -> Result<Vec<IncrementalCacheEntry>, String> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取增量映射缓存元数据失败：{e}")),
    };
    if meta.len() > MAX_CACHE_FILE_BYTES {
        return Err("增量映射缓存文件过大".into());
    }
    let data = fs::read(path).map_err(|e| format!("读取增量映射缓存失败：{e}"))?;
    decode_incremental_cache(&data)
}

fn save_incremental_cache_file(
    path: &Path,
    entries: &[IncrementalCacheEntry],
) -> Result<(), String> {
    let data = encode_incremental_cache(entries)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建增量映射缓存目录失败：{e}"))?;
    }
    let tmp = path.with_file_name("incremental_mapping.bin.tmp");
    fs::write(&tmp, &data).map_err(|e| format!("写入增量映射缓存临时文件失败：{e}"))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("替换增量映射缓存文件失败：{e}"));
    }
    Ok(())
}

/// 启动前基础映射准备任务的轮询结果。
pub(super) enum MappingTaskPoll {
    Waiting,
    Ready { elapsed_ms: f64, mapping_reused: bool },
    Failed { message: String, elapsed_ms: f64 },
}

/// 非阻塞启动映射任务：解析自定义输出增量（后台）→ 等待恢复 → 等待基础映射 → 增量追加 → 就绪。
pub(super) struct LaunchMappingTask {
    base: Vec<VfsMapping>,
    /// 自定义输出无法增量时的全量映射回退（仅在等待后台增量计算期间使用）。
    full: Vec<VfsMapping>,
    incremental: Option<IncrementalCustomOverwrite>,
    stage: LaunchMappingStage,
    started: Instant,
    /// 本次启动直接复用了已有基础映射会话（true）还是重新提交了基础映射（false）。
    pub(super) mapping_reused: bool,
    /// 后台增量计算完成后写回缓存所需身份：(基础映射指纹, 程序键, 输出模组来源键)。
    cache_identity: Option<(u64, String, String)>,
}

impl LaunchMappingTask {
    /// 当前映射阶段对应的进度说明与百分比（供启动进度弹窗展示）。
    pub(super) fn progress_info(&self) -> (&'static str, f32) {
        match &self.stage {
            LaunchMappingStage::WaitCustomPlan { .. } => ("正在计算自定义输出增量映射", 35.0),
            LaunchMappingStage::WaitRestore { .. } => ("正在恢复旧虚拟映射", 48.0),
            LaunchMappingStage::WaitBase { .. } => ("正在建立虚拟文件系统映射", 65.0),
            LaunchMappingStage::WaitIncremental { .. } => ("正在追加增量映射", 82.0),
            LaunchMappingStage::Ready => ("虚拟文件系统映射已就绪", 86.0),
        }
    }
}

enum LaunchMappingStage {
    WaitCustomPlan {
        rx: mpsc::Receiver<Result<IncrementalPlanComputation, String>>,
    },
    WaitRestore {
        rx: mpsc::Receiver<Result<(), VfsError>>,
    },
    WaitBase {
        rx: mpsc::Receiver<Result<MappingUpdateOutcome, VfsError>>,
        rx_started: Instant,
    },
    WaitIncremental {
        rx: mpsc::Receiver<Result<(), VfsError>>,
        restore: Vec<VfsMapping>,
    },
    Ready,
}

enum BaseUpdateStart {
    AlreadyApplied,
    Wait {
        rx: mpsc::Receiver<Result<MappingUpdateOutcome, VfsError>>,
        started: Instant,
    },
}

/// `profile/saves` 目录内容指纹：文件名、大小与修改时间。USVFS 静态目录映射会在会话树中
/// 缓存文件条目与统计，存档被删除/新建后必须重建基础映射会话，避免旧存档继续可见或新存档缺失。
fn saves_tree_signature(dir: &Path) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    fn walk(dir: &Path, rel: &str, hasher: &mut DefaultHasher) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by(|a, b| {
            a.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .cmp(&b.file_name().to_string_lossy().to_ascii_lowercase())
        });
        for entry in entries {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if ft.is_dir() {
                1u8.hash(hasher);
                child_rel.hash(hasher);
                walk(&entry.path(), &child_rel, hasher);
            } else if ft.is_file() {
                2u8.hash(hasher);
                child_rel.hash(hasher);
                if let Ok(md) = entry.metadata() {
                    md.len().hash(hasher);
                    if let Ok(modified) = md.modified() {
                        if let Ok(d) = modified.duration_since(std::time::UNIX_EPOCH) {
                            d.as_nanos().hash(hasher);
                        }
                    }
                }
            }
        }
    }
    let mut hasher = DefaultHasher::new();
    walk(dir, "", &mut hasher);
    hasher.finish()
}

/// AppService 持有的 VFS 运行态：工作线程、当前会话基础映射与增量恢复列表。
/// Parallel USVFS 的目录树只在真正启动程序时原生构建一次，映射不变时跨程序复用。
pub(super) struct VfsRuntime {
    pub(super) worker: Option<VfsWorker>,
    /// 当前 VFS 会话里已经提交的基础映射；映射未变化时再次启动可跳过清空+重新提交。
    pub(super) applied_mappings: Option<Vec<VfsMapping>>,
    /// 当前基础映射生效时 `profile/saves` 的内容指纹；变化时需要重建会话树。
    applied_saves_signature: Option<u64>,
    /// 正在提交的基础映射对应的 `profile/saves` 内容指纹。
    pending_saves_signature: Option<u64>,
    /// 最近一次构建的基础映射快照（键为映射计划指纹），切换程序/重复启动时复用，
    /// 避免每次启动重新拼接全部目录/文件映射；仅 Rust 侧纯数据缓存，不触发任何 VFS 操作。
    base_snapshot: Option<(u64, Vec<VfsMapping>)>,
    /// 最近一次映射准备耗时（毫秒：包含等待恢复、基础映射提交与自定义输出增量追加）。
    pub(super) mapping_ms: Option<f64>,
    /// 最近一次映射准备/恢复失败原因（诊断面板展示）。
    pub(super) mapping_error: Option<String>,
    /// 自定义输出模组增量映射切换后，退出程序时需要追加回写以恢复基映射的列表。
    pub(super) incremental_restore: Option<Vec<VfsMapping>>,
    /// 正在后台追加恢复映射的完成通知通道与开始时间。
    pub(super) restore_rx: Option<(mpsc::Receiver<Result<(), VfsError>>, Instant)>,
    /// 自定义输出增量映射结果缓存（按基础映射指纹、程序与输出快照复用）。
    incremental_cache: Vec<IncrementalCacheEntry>,
    /// 是否已尝试从数据根 `cache/launch/` 载入磁盘缓存。
    incremental_cache_loaded: bool,
}

impl VfsRuntime {
    pub(super) fn new() -> Self {
        Self {
            worker: None,
            applied_mappings: None,
            applied_saves_signature: None,
            pending_saves_signature: None,
            base_snapshot: None,
            mapping_ms: None,
            mapping_error: None,
            incremental_restore: None,
            restore_rx: None,
            incremental_cache: Vec::new(),
            incremental_cache_loaded: false,
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.restore_rx = None;
        self.applied_mappings = None;
        self.applied_saves_signature = None;
        self.pending_saves_signature = None;
        self.base_snapshot = None;
        self.mapping_error = None;
        self.incremental_cache.clear();
        self.incremental_cache_loaded = false;
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
        }
    }
}

impl AppService {
    fn current_saves_signature(&self) -> u64 {
        saves_tree_signature(&self.profile_dir.join("saves"))
    }

    /// 确保 VFS 工作线程已创建，并保证 profile\documents 目录存在。
    pub(super) fn ensure_vfs_worker(&mut self) -> Result<(), AppError> {
        if self.vfs.worker.is_none() {
            let log_path = self.logs_dir().join("usvfs-session.log");
            let _ = fs::create_dir_all(self.logs_dir());
            let config = VfsConfig::new(Some(log_path));
            let worker = VfsWorker::new(config)
                .map_err(|e| AppError(format!("启动 VFS 工作线程失败：{e}")))?;
            self.vfs.worker = Some(worker);
        }
        let _ = fs::create_dir_all(self.profile_dir.join("documents"));
        Ok(())
    }

    /// 轮询自定义输出增量映射的后台恢复；返回是否有状态变化（仅用于驱动上层继续处理）。
    pub(super) fn poll_vfs_restore(&mut self) -> bool {
        let outcome = match self.vfs.restore_rx.as_ref() {
            None => return false,
            Some((rx, _)) => match rx.try_recv() {
                Ok(res) => Some(res),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(VfsError("恢复基础映射线程已退出".into())))
                }
            },
        };
        let (_, started) = self.vfs.restore_rx.take().expect("checked above");
        match outcome {
            Some(Ok(())) => {
                self.vfs.mapping_error = None;
                self.vfs.mapping_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            }
            Some(Err(e)) => {
                self.vfs.applied_mappings = None;
                self.vfs.mapping_error = Some(format!("恢复基础映射失败：{e}"));
            }
            None => {}
        }
        true
    }

    /// 为启动创建非阻塞映射准备任务：自定义输出增量计划放到后台线程计算（带快照缓存），
    /// 完成后再按需等待恢复、复用/提交基础映射并追加增量映射。整个准备过程不阻塞界面线程。
    pub(super) fn start_launch_mapping_task(
        &mut self,
        plan: &LaunchPlan,
    ) -> Result<LaunchMappingTask, AppError> {
        self.ensure_vfs_worker()?;
        let base_key = base_mapping_plan_key(plan);
        let base_mappings = match &self.vfs.base_snapshot {
            Some((key, cached)) if *key == base_key => cached.clone(),
            _ => {
                let built = base_vfs_mappings_for_plan(plan);
                self.vfs.base_snapshot = Some((base_key, built.clone()));
                built
            }
        };
        let has_custom_overwrite = plan
            .dir_mappings
            .iter()
            .any(|m| m.origin == mossc_core::launch::MappingOrigin::CustomOverwrite);
        let started = Instant::now();
        let mut task = LaunchMappingTask {
            base: base_mappings.clone(),
            full: if has_custom_overwrite {
                vfs_mappings_for_plan(plan)
            } else {
                Vec::new()
            },
            incremental: None,
            stage: LaunchMappingStage::Ready,
            started,
            mapping_reused: false,
            cache_identity: None,
        };
        if !has_custom_overwrite {
            // 无自定义输出时直接复用同一份基础映射，不再重复构建完整映射用于比较。
            self.begin_mapping_target(&mut task, base_mappings, None)?;
            return Ok(task);
        }

        // 有自定义输出时优先走“基础映射 + 增量 apply/restore”，只有无法增量时才全量回退。
        // 输出模组现场扫描 + 高优先级层内存交集都放到后台线程，避免点击启动时卡住界面。
        self.ensure_incremental_cache_loaded();
        let identity = incremental_cache_identity(plan);
        let cached = self
            .vfs
            .incremental_cache
            .iter()
            .rev()
            .find(|e| {
                e.base_key == identity.0
                    && e.program_key == identity.1
                    && e.custom_source_key == identity.2
            })
            .map(|e| (e.snapshot, e.result.clone()));
        let scans = self.caches.dir_scans.clone();
        let plan_for_thread = plan.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("mossc-launch-incremental".into())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compute_incremental_custom_overwrite(&plan_for_thread, &scans, cached)
                }))
                .map_err(|_| "增量输出映射计算线程异常终止".to_owned());
                let _ = tx.send(outcome);
            })
            .map_err(|e| {
                self.vfs.mapping_error = Some(format!("启动增量映射线程失败：{e}"));
                AppError(format!("建立 USVFS 映射失败：启动增量映射线程失败：{e}"))
            })?;
        task.cache_identity = Some(identity);
        task.stage = LaunchMappingStage::WaitCustomPlan { rx };
        Ok(task)
    }

    /// 在选定最终目标映射后启动“恢复 → 基础映射 → 增量追加”阶段链。
    fn begin_mapping_target(
        &mut self,
        task: &mut LaunchMappingTask,
        target: Vec<VfsMapping>,
        incremental: Option<IncrementalCustomOverwrite>,
    ) -> Result<(), AppError> {
        task.mapping_reused = self.vfs.applied_saves_signature
            == Some(self.current_saves_signature())
            && self.vfs.applied_mappings.as_deref() == Some(target.as_slice());
        let restore_rx = if let Some((rx, _)) = self.vfs.restore_rx.take() {
            Some(rx)
        } else if let Some(restore) = self.vfs.incremental_restore.take() {
            let worker = self
                .vfs
                .worker
                .as_ref()
                .ok_or_else(|| AppError("建立 USVFS 映射失败：VFS 工作线程不存在".into()))?;
            Some(
                worker
                    .link_mappings_async(&restore)
                    .map_err(|e| AppError(format!("建立 USVFS 映射失败：{e}")))?,
            )
        } else {
            None
        };
        task.base = target;
        task.incremental = incremental;
        let stage = if let Some(rx) = restore_rx {
            Some(LaunchMappingStage::WaitRestore { rx })
        } else {
            self.begin_base_stage_for_task(&task.base)?
        };
        task.stage = LaunchMappingStage::Ready;
        if let Some(stage) = stage {
            task.stage = stage;
            Ok(())
        } else {
            self.finish_base_mapping_stage(task)
        }
    }

    /// 首次需要增量映射缓存时从数据根 `cache/launch/incremental_mapping.bin` 载入；
    /// 文件缺失或损坏只忽略缓存，不影响启动。
    fn ensure_incremental_cache_loaded(&mut self) {
        if self.vfs.incremental_cache_loaded {
            return;
        }
        self.vfs.incremental_cache_loaded = true;
        let path = incremental_cache_path(&self.root);
        self.vfs.incremental_cache = load_incremental_cache_file(&path).unwrap_or_default();
    }

    fn store_incremental_cache(&mut self, entry: IncrementalCacheEntry) {
        insert_incremental_cache(&mut self.vfs.incremental_cache, entry);
        let path = incremental_cache_path(&self.root);
        // 磁盘缓存仅用于跨重启加速；写入失败不影响本次映射准备。
        let _ = save_incremental_cache_file(&path, &self.vfs.incremental_cache);
    }

    /// 开始/复用基础映射更新；已生效返回 `None`，否则返回等待阶段。
    fn begin_base_stage_for_task(
        &mut self,
        base: &[VfsMapping],
    ) -> Result<Option<LaunchMappingStage>, AppError> {
        match self.begin_base_mapping_update(base)? {
            BaseUpdateStart::AlreadyApplied => Ok(None),
            BaseUpdateStart::Wait { rx, started } => Ok(Some(LaunchMappingStage::WaitBase {
                rx,
                rx_started: started,
            })),
        }
    }

    fn begin_base_mapping_update(
        &mut self,
        base: &[VfsMapping],
    ) -> Result<BaseUpdateStart, AppError> {
        let saves_signature = self.current_saves_signature();
        if self.vfs.applied_mappings.as_deref() == Some(base)
            && self.vfs.applied_saves_signature == Some(saves_signature)
        {
            return Ok(BaseUpdateStart::AlreadyApplied);
        }
        let worker = self
            .vfs
            .worker
            .as_ref()
            .ok_or_else(|| AppError("建立 USVFS 映射失败：VFS 工作线程不存在".into()))?;
        let rx = worker
            .update_mappings_async(base)
            .map_err(|e| {
                self.vfs.applied_mappings = None;
                self.vfs.applied_saves_signature = None;
                self.vfs.pending_saves_signature = None;
                self.vfs.mapping_error = Some(e.to_string());
                AppError(format!("建立 USVFS 映射失败：{e}"))
            })?;
        self.vfs.pending_saves_signature = Some(saves_signature);
        Ok(BaseUpdateStart::Wait {
            rx,
            started: Instant::now(),
        })
    }

    /// 基础映射完成后：需要增量追加则发起增量请求，否则任务就绪。
    fn finish_base_mapping_stage(&mut self, task: &mut LaunchMappingTask) -> Result<(), AppError> {
        let Some(inc) = task.incremental.take() else {
            task.stage = LaunchMappingStage::Ready;
            return Ok(());
        };
        let worker = self
            .vfs
            .worker
            .as_ref()
            .ok_or_else(|| AppError("建立 USVFS 映射失败：VFS 工作线程不存在".into()))?;
        match worker.link_mappings_async(&inc.apply) {
            Ok(rx) => {
                task.stage = LaunchMappingStage::WaitIncremental {
                    rx,
                    restore: inc.restore,
                };
                Ok(())
            }
            Err(e) => {
                self.vfs.applied_mappings = None;
                self.vfs.mapping_error = Some(e.to_string());
                Err(AppError(format!("建立 USVFS 映射失败：{e}")))
            }
        }
    }

    /// 非阻塞推进启动映射准备任务；所有阶段均由调用方轮询，不阻塞界面线程。
    pub(super) fn poll_launch_mapping_task(
        &mut self,
        task: &mut LaunchMappingTask,
    ) -> MappingTaskPoll {
        let stage = std::mem::replace(&mut task.stage, LaunchMappingStage::Ready);
        match stage {
            LaunchMappingStage::WaitCustomPlan { rx } => match rx.try_recv() {
                Ok(Ok(outcome)) => {
                    for (dir, files) in outcome.refreshed_scans {
                        self.caches.dir_scans.insert(dir, files);
                    }
                    if !outcome.from_cache {
                        if let Some(snapshot) = outcome.snapshot {
                            if let Some(identity) = task.cache_identity.take() {
                                self.store_incremental_cache(IncrementalCacheEntry {
                                    base_key: identity.0,
                                    program_key: identity.1,
                                    custom_source_key: identity.2,
                                    snapshot,
                                    result: outcome.result.clone(),
                                });
                            }
                        }
                    } else {
                        task.cache_identity = None;
                    }
                    let (target, incremental) = if outcome.result.is_some() {
                        (task.base.clone(), outcome.result)
                    } else {
                        (task.full.clone(), None)
                    };
                    if let Err(e) = self.begin_mapping_target(task, target, incremental) {
                        return MappingTaskPoll::Failed {
                            message: e.0,
                            elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                        };
                    }
                    self.poll_ready_mapping_task(task)
                }
                Ok(Err(reason)) => {
                    self.vfs.mapping_error = Some(format!("增量输出映射计算失败：{reason}"));
                    MappingTaskPoll::Failed {
                        message: format!("建立 USVFS 映射失败：增量输出映射计算失败：{reason}"),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
                Err(TryRecvError::Empty) => {
                    task.stage = LaunchMappingStage::WaitCustomPlan { rx };
                    MappingTaskPoll::Waiting
                }
                Err(TryRecvError::Disconnected) => {
                    self.vfs.mapping_error = Some("增量输出映射计算线程已退出".into());
                    MappingTaskPoll::Failed {
                        message: "建立 USVFS 映射失败：增量输出映射计算线程已退出".into(),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
            },
            LaunchMappingStage::WaitRestore { rx } => match rx.try_recv() {
                Ok(Ok(())) => {
                    self.vfs.incremental_restore = None;
                    self.resume_base_after_restore(task)
                }
                Ok(Err(e)) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some(format!("恢复基础映射失败：{e}"));
                    self.resume_base_after_restore(task)
                }
                Err(TryRecvError::Empty) => {
                    task.stage = LaunchMappingStage::WaitRestore { rx };
                    MappingTaskPoll::Waiting
                }
                Err(TryRecvError::Disconnected) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some("恢复基础映射线程已退出".into());
                    self.resume_base_after_restore(task)
                }
            },
            LaunchMappingStage::WaitBase { rx, rx_started } => match rx.try_recv() {
                Ok(Ok(MappingUpdateOutcome::Applied)) => {
                    self.vfs.mapping_ms = Some(rx_started.elapsed().as_secs_f64() * 1000.0);
                    self.vfs.applied_mappings = Some(task.base.clone());
                    self.vfs.applied_saves_signature =
                        self.vfs.pending_saves_signature.take();
                    task.mapping_reused = false;
                    self.vfs.mapping_error = None;
                    if let Err(e) = self.finish_base_mapping_stage(task) {
                        return MappingTaskPoll::Failed {
                            message: e.0,
                            elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                        };
                    }
                    self.poll_ready_mapping_task(task)
                }
                Ok(Ok(MappingUpdateOutcome::Superseded)) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some("映射构建被更新的配置更改取消".into());
                    MappingTaskPoll::Failed {
                        message: "建立 USVFS 映射失败：映射构建被更新的配置更改取消".into(),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
                Ok(Err(e)) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some(e.to_string());
                    MappingTaskPoll::Failed {
                        message: format!("建立 USVFS 映射失败：{e}"),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
                Err(TryRecvError::Empty) => {
                    task.stage = LaunchMappingStage::WaitBase { rx, rx_started };
                    MappingTaskPoll::Waiting
                }
                Err(TryRecvError::Disconnected) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some("VFS 工作线程已退出".into());
                    MappingTaskPoll::Failed {
                        message: "建立 USVFS 映射失败：VFS 工作线程已退出".into(),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
            },
            LaunchMappingStage::WaitIncremental { rx, restore } => match rx.try_recv() {
                Ok(Ok(())) => {
                    self.vfs.incremental_restore = Some(restore);
                    self.vfs.mapping_error = None;
                    self.vfs.mapping_ms = Some(task.started.elapsed().as_secs_f64() * 1000.0);
                    task.stage = LaunchMappingStage::Ready;
                    MappingTaskPoll::Ready {
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                        mapping_reused: task.mapping_reused,
                    }
                }
                Ok(Err(e)) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some(e.to_string());
                    MappingTaskPoll::Failed {
                        message: format!("建立 USVFS 映射失败：{e}"),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
                Err(TryRecvError::Empty) => {
                    task.stage = LaunchMappingStage::WaitIncremental { rx, restore };
                    MappingTaskPoll::Waiting
                }
                Err(TryRecvError::Disconnected) => {
                    self.vfs.applied_mappings = None;
                    self.vfs.mapping_error = Some("VFS 工作线程已退出".into());
                    MappingTaskPoll::Failed {
                        message: "建立 USVFS 映射失败：VFS 工作线程已退出".into(),
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    }
                }
            },
            LaunchMappingStage::Ready => self.poll_ready_mapping_task(task),
        }
    }

    fn resume_base_after_restore(&mut self, task: &mut LaunchMappingTask) -> MappingTaskPoll {
        match self.begin_base_mapping_update(&task.base) {
            Ok(BaseUpdateStart::AlreadyApplied) => {
                if let Err(e) = self.finish_base_mapping_stage(task) {
                    return MappingTaskPoll::Failed {
                        message: e.0,
                        elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
                    };
                }
                self.poll_ready_mapping_task(task)
            }
            Ok(BaseUpdateStart::Wait { rx, started }) => {
                task.mapping_reused = false;
                task.stage = LaunchMappingStage::WaitBase {
                    rx,
                    rx_started: started,
                };
                MappingTaskPoll::Waiting
            }
            Err(e) => MappingTaskPoll::Failed {
                message: e.0,
                elapsed_ms: task.started.elapsed().as_secs_f64() * 1000.0,
            },
        }
    }

    fn poll_ready_mapping_task(&mut self, task: &mut LaunchMappingTask) -> MappingTaskPoll {
        match task.stage {
            LaunchMappingStage::Ready => {
                let elapsed_ms = task.started.elapsed().as_secs_f64() * 1000.0;
                self.vfs.mapping_ms = Some(elapsed_ms);
                MappingTaskPoll::Ready {
                    elapsed_ms,
                    mapping_reused: task.mapping_reused,
                }
            }
            _ => MappingTaskPoll::Waiting,
        }
    }

    /// 异步追加回写以恢复基础映射（自定义输出模组程序退出或启动失败时调用）。
    /// 成功时基础映射继续有效；失败则作废会话映射状态，下次启动时重新提交。
    pub(super) fn restore_incremental_mappings(&mut self) {
        let Some(restore) = self.vfs.incremental_restore.take() else {
            return;
        };
        let Some(worker) = self.vfs.worker.as_ref() else {
            return;
        };
        let started = Instant::now();
        match worker.link_mappings_async(&restore) {
            Ok(rx) => {
                self.vfs.restore_rx = Some((rx, started));
            }
            Err(e) => {
                self.vfs.applied_mappings = None;
                self.vfs.mapping_error = Some(format!("恢复基础映射失败：{e}"));
            }
        }
    }

    /// 向启动诊断追加“启动优化”段：最近映射准备耗时、会话复用状态与最近一次启动分段耗时。
    pub(super) fn append_launch_optimization_diagnostics(&self, s: &mut String) {
        let _ = writeln!(s);
        let _ = writeln!(s, "── 启动优化 ──");
        match self.vfs.mapping_ms {
            Some(ms) => {
                let _ = writeln!(
                    s,
                    "最近一次 USVFS 映射准备耗时：{:.0} ms（映射未变化时复用已有会话，不重新建树）",
                    ms
                );
            }
            None => {
                let _ = writeln!(s, "USVFS 映射准备耗时：尚无记录");
            }
        }
        match &self.vfs.mapping_error {
            Some(err) => {
                let _ = writeln!(s, "映射会话状态：上次准备失败（{err}），下次启动将重新建立");
            }
            None if self.vfs.restore_rx.is_some() || self.vfs.incremental_restore.is_some() => {
                let _ = writeln!(s, "映射会话状态：正在恢复基础映射…");
            }
            None if self.vfs.applied_mappings.is_some() => {
                let _ = writeln!(s, "映射会话状态：基础映射已提交，切换程序可复用（Parallel 在首次创建进程时并行建树）");
            }
            None => {
                let _ = writeln!(s, "映射会话状态：尚未建立（启动程序时按需创建）");
            }
        }
        if let Some(timing) = self.last_launch_timing {
            let _ = writeln!(
                s,
                "最近一次启动：总耗时 {:.0} ms（计划校验 {:.0} ms，映射准备 {:.0} ms，兼容占位等待 {:.0} ms，进程创建 {:.0} ms）",
                timing.total_ms,
                timing.plan_ms,
                timing.mapping_ms,
                timing.compat_ms,
                timing.spawn_ms
            );
            let _ = writeln!(
                s,
                "最近一次启动映射：{}",
                if timing.mapping_reused {
                    "复用已有基础映射会话"
                } else {
                    "本次重新提交基础映射"
                }
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mossc_core::launch::{DirMapping, LaunchPlan, MappingOrigin};

    fn plan_with(mod_source: &str, custom_source: &str) -> LaunchPlan {
        let dir = |source: &str, destination: &str, origin| DirMapping {
            source: source.to_owned(),
            destination: destination.to_owned(),
            flags: 8,
            origin,
            mod_name: None,
        };
        LaunchPlan {
            executable_title: "Game".into(),
            executable_binary: "C:/game/game.exe".into(),
            working_directory: "C:/game".into(),
            arguments: String::new(),
            game_root: "C:/game".into(),
            dir_mappings: vec![
                dir(mod_source, "C:/game/Data", MappingOrigin::Mod),
                dir("C:/root/overwrite", "C:/game/Data", MappingOrigin::Overwrite),
                dir(custom_source, "C:/game/Data", MappingOrigin::CustomOverwrite),
            ],
            file_mappings: Vec::new(),
        }
    }

    #[test]
    fn base_mapping_snapshot_key_reuses_plan_and_ignores_custom_overwrite() {
        let base = plan_with("C:/mods/HighMod", "C:/mods/OutputA");
        let same_base = plan_with("C:/mods/HighMod", "C:/mods/OutputB");
        let changed_mod = plan_with("C:/mods/OtherMod", "C:/mods/OutputA");
        assert_eq!(base_mapping_plan_key(&base), base_mapping_plan_key(&same_base));
        assert_ne!(base_mapping_plan_key(&base), base_mapping_plan_key(&changed_mod));
    }

    #[test]
    fn incremental_cache_identity_tracks_program_output_and_base() {
        let base = plan_with("C:/mods/HighMod", "C:/mods/OutputA");
        let same = plan_with("C:/mods/HighMod", "C:/mods/OutputA");
        let other_output = plan_with("C:/mods/HighMod", "C:/mods/OutputB");
        let changed_base = plan_with("C:/mods/OtherMod", "C:/mods/OutputA");
        let mut other_program = base.clone();
        other_program.executable_title = "Other".into();
        assert_eq!(incremental_cache_identity(&base), incremental_cache_identity(&same));
        assert_ne!(incremental_cache_identity(&base), incremental_cache_identity(&other_output));
        assert_ne!(incremental_cache_identity(&base), incremental_cache_identity(&changed_base));
        assert_ne!(incremental_cache_identity(&base), incremental_cache_identity(&other_program));
    }

    fn sample_cache_entry(base_key: u64, digest: u64) -> IncrementalCacheEntry {
        IncrementalCacheEntry {
            base_key,
            program_key: "pandora\u{1f}c:\\tools\\pandora.exe".into(),
            custom_source_key: "c:\\mods\\out".into(),
            snapshot: OutputTreeSnapshot {
                file_count: 2,
                dir_count: 1,
                digest,
            },
            result: Some(IncrementalCustomOverwrite {
                apply: vec![
                    VfsMapping::directory("C:/mods/Out", "C:/game/Data", 4),
                    VfsMapping::file("C:/mods/Out/a.txt", "C:/game/Data/a.txt", 0),
                ],
                restore: vec![VfsMapping::directory("C:/overwrite", "C:/game/Data", 4)],
            }),
        }
    }

    #[test]
    fn incremental_cache_persists_under_data_root_cache_and_roundtrips() {
        let root = std::env::temp_dir().join(format!(
            "mossc-launch-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = incremental_cache_path(&root);
        assert_eq!(
            path,
            root.join("cache").join("launch").join("incremental_mapping.bin")
        );
        assert!(load_incremental_cache_file(&path).unwrap().is_empty(), "缺失文件视为空缓存");

        let entry = sample_cache_entry(7, 0xDEAD_BEEF);
        let mut cache = Vec::new();
        insert_incremental_cache(&mut cache, entry.clone());
        save_incremental_cache_file(&path, &cache).unwrap();
        assert!(path.is_file());
        // 再次写入应原子替换已有缓存文件。
        save_incremental_cache_file(&path, &cache).unwrap();
        assert!(!path.with_file_name("incremental_mapping.bin.tmp").exists());

        let loaded = load_incremental_cache_file(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].base_key, entry.base_key);
        assert_eq!(loaded[0].program_key, entry.program_key);
        assert_eq!(loaded[0].custom_source_key, entry.custom_source_key);
        assert_eq!(loaded[0].snapshot, entry.snapshot);
        assert_eq!(loaded[0].result, entry.result);

        // 损坏文件返回错误，由调用方忽略并回退到重新计算。
        fs::write(&path, b"not-a-cache").unwrap();
        assert!(load_incremental_cache_file(&path).is_err());
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn saves_tree_signature_changes_on_save_add_and_delete() {
        let root = std::env::temp_dir().join(format!(
            "mossc-saves-sig-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let saves = root.join("profiles/UK/saves");
        fs::create_dir_all(&saves).unwrap();
        let empty = saves_tree_signature(&saves);
        fs::write(saves.join("New.ess"), b"save").unwrap();
        let added = saves_tree_signature(&saves);
        assert_ne!(empty, added, "新增存档必须改变目录指纹");
        fs::write(saves.join("New.ess"), b"save-updated").unwrap();
        let updated = saves_tree_signature(&saves);
        assert_ne!(added, updated, "修改存档大小必须改变目录指纹");
        fs::remove_file(saves.join("New.ess")).unwrap();
        assert_eq!(empty, saves_tree_signature(&saves), "删除存档后指纹回到空目录状态");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn incremental_cache_insert_replaces_identity_and_bounds_capacity() {
        let mut cache = Vec::new();
        for key in 0..10u64 {
            insert_incremental_cache(&mut cache, sample_cache_entry(key, key));
        }
        assert_eq!(cache.len(), INCREMENTAL_CACHE_CAPACITY);
        assert_eq!(cache.first().unwrap().base_key, 2);
        assert_eq!(cache.last().unwrap().base_key, 9);

        let replacement = sample_cache_entry(9, 0x1234);
        insert_incremental_cache(&mut cache, replacement);
        assert_eq!(cache.len(), INCREMENTAL_CACHE_CAPACITY);
        assert_eq!(cache.last().unwrap().snapshot.digest, 0x1234);
        assert_eq!(cache.iter().filter(|e| e.base_key == 9).count(), 1);
    }
}
