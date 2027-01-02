//! 启动链路（S3 应用服务层部分）：启动预览、安全拒绝、退出码中文解码与独立监视线程。
//!
//! 真正的 USVFS 会话由 [`VfsWorker`] 在 `LaunchConfirmed` 之后懒启动；
//! `Run` 只生成预览并等待用户确认，不加载 DLL、不启动进程。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::index::scan_layer_fast;
use mossc_core::launch::{check_sources_on_disk, validate, LaunchPlan, MappingOrigin};
use mossc_vfs::{ProcessTreeTracker, SpawnedProcess, VfsMapping, WaitOutcome};

use crate::model::AppError;

/// 启动确认预览（由 `AppCommand::Run` → `AppEvent::LaunchConfirm` 展示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPreview {
    pub title: String,
    pub binary: String,
    pub arguments: String,
    pub working_directory: String,
    pub dir_mapping_count: usize,
    pub file_mapping_count: usize,
    /// 注意项（源路径缺失等，不阻止确认但需提醒）。
    pub warnings: Vec<String>,
    /// 已校验的完整启动计划（确认后据此建立映射）。
    pub plan: LaunchPlan,
}

impl LaunchPreview {
    pub fn file_count(&self) -> usize {
        self.file_mapping_count
    }
}

/// 禁止由 USVFS 启动的管理器自身与 USVFS 代理程序（文件名小写）。
const FORBIDDEN_BINARIES: [&str; 3] = [
    "modorganizer.exe",
    "usvfs_proxy_x64.exe",
    "usvfs_proxy_x86.exe",
];

fn base_name_lower(path: &str) -> String {
    let norm = path.replace('\\', "/");
    norm.rsplit('/').next().unwrap_or("").to_ascii_lowercase()
}

/// 启动前必做的安全/结构校验（不访问磁盘）：校验计划结构并拒绝管理器自身与 USVFS 代理进程。
/// 点击“运行”的热路径只调用本函数；逐条检查映射源文件是否存在的诊断留在 `preview_from_plan`。
pub fn validate_launch_plan(plan: &LaunchPlan) -> Result<(), AppError> {
    let issues = validate(plan);
    if !issues.is_empty() {
        let detail: Vec<String> = issues.iter().map(|i| format!("• {i}")).collect();
        return Err(AppError(format!(
            "启动计划未通过校验：\n{}",
            detail.join("\n")
        )));
    }
    let base = base_name_lower(&plan.executable_binary);
    if FORBIDDEN_BINARIES.contains(&base.as_str()) {
        return Err(AppError(format!(
            "出于安全考虑，拒绝通过虚拟文件系统启动管理器自身或 USVFS 代理进程：{}",
            plan.executable_binary
        )));
    }
    Ok(())
}

/// 校验启动计划并构建预览（含逐条源路径磁盘检查）；供预览/测试使用。
pub fn preview_from_plan(plan: LaunchPlan) -> Result<LaunchPreview, AppError> {
    validate_launch_plan(&plan)?;
    let warnings = check_sources_on_disk(&plan);
    Ok(LaunchPreview {
        title: plan.executable_title.clone(),
        binary: plan.executable_binary.clone(),
        arguments: plan.arguments.clone(),
        working_directory: plan.working_directory.clone(),
        dir_mapping_count: plan.dir_mappings.len(),
        file_mapping_count: plan.file_mappings.len(),
        warnings,
        plan,
    })
}

/// 把启动计划转换为 `mossc-vfs` 的映射列表（顺序与计划一致）。
pub fn vfs_mappings_for_plan(plan: &LaunchPlan) -> Vec<VfsMapping> {
    let mut out = Vec::with_capacity(plan.dir_mappings.len() + plan.file_mappings.len());
    for m in &plan.dir_mappings {
        out.push(VfsMapping::directory(&m.source, &m.destination, m.flags));
    }
    for m in &plan.file_mappings {
        out.push(VfsMapping::file(&m.source, &m.destination, m.flags));
    }
    out
}

/// 基础 VFS 映射：剔除程序专属的自定义输出模组映射，供后台预热统一构建。
/// 切换 SKSE / Pandora / LandscapeFixer 等程序时基础映射保持不变，无需清空重建。
pub fn base_vfs_mappings_for_plan(plan: &LaunchPlan) -> Vec<VfsMapping> {
    let mut out = Vec::with_capacity(plan.dir_mappings.len() + plan.file_mappings.len());
    for m in &plan.dir_mappings {
        if m.origin != MappingOrigin::CustomOverwrite {
            out.push(VfsMapping::directory(&m.source, &m.destination, m.flags));
        }
    }
    for m in &plan.file_mappings {
        out.push(VfsMapping::file(&m.source, &m.destination, m.flags));
    }
    out
}

/// 自定义输出模组的增量映射方案：在已预热的基础映射之上追加 `apply`，
/// 程序退出后再追加 `restore` 即恢复基础映射，避免 10 秒级全量重建。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalCustomOverwrite {
    pub apply: Vec<VfsMapping>,
    pub restore: Vec<VfsMapping>,
}

fn path_key(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

fn rel_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_ascii_lowercase()
}

/// 递归收集目录下的相对文件/子目录（跳过符号链接/联接点与 USVFS 忽略项），带数量上限。
fn collect_tree(
    root: &Path,
    max_files: usize,
    max_dirs: usize,
) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    fn walk(
        dir: &Path,
        rel: &Path,
        files: &mut Vec<PathBuf>,
        dirs: &mut Vec<PathBuf>,
        max_files: usize,
        max_dirs: usize,
    ) -> bool {
        let Ok(rd) = fs::read_dir(dir) else {
            return false;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let child_rel = if rel.as_os_str().is_empty() {
                PathBuf::from(&name)
            } else {
                rel.join(&name)
            };
            if ft.is_dir() {
                if dirs.len() >= max_dirs {
                    return false;
                }
                dirs.push(child_rel.clone());
                if !walk(&entry.path(), &child_rel, files, dirs, max_files, max_dirs) {
                    return false;
                }
            } else if ft.is_file() {
                if files.len() >= max_files {
                    return false;
                }
                files.push(child_rel);
            }
        }
        true
    }
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    if !walk(root, Path::new(""), &mut files, &mut dirs, max_files, max_dirs) {
        return None;
    }
    Some((files, dirs))
}

/// 输出模组文件树快照：用于增量映射结果缓存命中判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputTreeSnapshot {
    pub(crate) file_count: usize,
    pub(crate) dir_count: usize,
    pub(crate) digest: u64,
}

/// 后台计算增量输出映射的结果：映射方案、输出快照，以及为缺失缓存补扫的层列表。
#[derive(Debug, Clone)]
pub struct IncrementalPlanComputation {
    pub result: Option<IncrementalCustomOverwrite>,
    pub snapshot: Option<OutputTreeSnapshot>,
    pub refreshed_scans: Vec<(PathBuf, Arc<Vec<String>>)>,
    /// true 表示本次直接命中输出快照缓存，调用方无需重复写回/持久化缓存。
    pub from_cache: bool,
}

fn snapshot_of(files: &[PathBuf], dirs: &[PathBuf]) -> OutputTreeSnapshot {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    files.len().hash(&mut hasher);
    dirs.len().hash(&mut hasher);
    for path in files {
        rel_key(path).hash(&mut hasher);
    }
    for path in dirs {
        rel_key(path).hash(&mut hasher);
    }
    OutputTreeSnapshot {
        file_count: files.len(),
        dir_count: dirs.len(),
        digest: hasher.finish(),
    }
}

/// 为带 `custom_overwrites` 的程序生成增量映射方案（兼容入口：不提供会话扫描缓存与结果缓存）。
pub fn incremental_custom_overwrite_for_plan(
    plan: &LaunchPlan,
) -> Option<IncrementalCustomOverwrite> {
    compute_incremental_custom_overwrite(plan, &HashMap::new(), None).result
}

/// 为带 `custom_overwrites` 的程序计算增量映射方案（可放到后台线程执行）。
///
/// 前提：输出模组本身已作为普通启用模组进入基础映射（同源、同目标、flags=8），
/// 否则无法跳过递归基础映射，返回 `None` 由调用方回退到全量重建。
///
/// 增量内容：
/// 1. 复用基础映射中输出模组的全部文件节点，仅对会被更高优先级映射覆盖的文件追加精确文件映射；
/// 2. 把 Data 根节点的创建目标指向输出模组（等价于自定义输出映射的根）；
/// 3. 对 Overwrite 也存在的子目录同样重定向创建目标，保证工具写入落在输出模组内。
///
/// 性能约定：
/// - 输出模组始终现场扫描一次并生成 [`OutputTreeSnapshot`]；快照与缓存一致时直接复用缓存结果；
/// - 更高优先级模组的文件列表优先复用会话 `dir_scans` 缓存，仅在缓存缺失时补扫并回传
///   `refreshed_scans` 供调用方写回缓存；冲突判定只在内存中对输出文件集合求交集，
///   不再递归遍历全部高优先级模组目录。
pub fn compute_incremental_custom_overwrite(
    plan: &LaunchPlan,
    layer_scans: &HashMap<PathBuf, Arc<Vec<String>>>,
    cached: Option<(OutputTreeSnapshot, Option<IncrementalCustomOverwrite>)>,
) -> IncrementalPlanComputation {
    const MAX_FILES: usize = 100_000;
    const MAX_DIRS: usize = 20_000;
    let fallback = |refreshed_scans: Vec<(PathBuf, Arc<Vec<String>>)>| {
        IncrementalPlanComputation {
            result: None,
            snapshot: None,
            refreshed_scans,
            from_cache: false,
        }
    };
    let Some(custom) = plan
        .dir_mappings
        .iter()
        .find(|m| m.origin == MappingOrigin::CustomOverwrite)
    else {
        return fallback(Vec::new());
    };
    let data_key = path_key(&custom.destination);
    let base_dirs: Vec<&mossc_core::launch::DirMapping> = plan
        .dir_mappings
        .iter()
        .filter(|m| m.origin != MappingOrigin::CustomOverwrite)
        .collect();
    let Some(out_idx) = base_dirs.iter().position(|m| {
        m.origin == MappingOrigin::Mod
            && m.mod_name == custom.mod_name
            && m.flags == mossc_core::launch::MAPPING_FLAG_RECURSIVE
            && path_key(&m.destination) == data_key
            && path_key(&m.source) == path_key(&custom.source)
    }) else {
        return fallback(Vec::new());
    };
    let Some(overwrite) = base_dirs
        .iter()
        .find(|m| m.origin == MappingOrigin::Overwrite && path_key(&m.destination) == data_key)
    else {
        return fallback(Vec::new());
    };
    let overwrite_root = PathBuf::from(&overwrite.source);
    if !overwrite_root.is_dir() {
        return fallback(Vec::new());
    }
    let out_root = PathBuf::from(&custom.source);
    if !out_root.is_dir() {
        return fallback(Vec::new());
    }
    let data_root = PathBuf::from(&custom.destination);
    let higher: Vec<&mossc_core::launch::DirMapping> = base_dirs[out_idx + 1..]
        .iter()
        .copied()
        .filter(|m| {
            matches!(m.origin, MappingOrigin::Mod | MappingOrigin::Overwrite)
                && path_key(&m.destination) == data_key
        })
        .collect();
    let Some((mut out_files, mut out_dirs)) = collect_tree(&out_root, MAX_FILES, MAX_DIRS)
    else {
        return fallback(Vec::new());
    };
    out_files.sort_by_key(|p| rel_key(p));
    out_dirs.sort_by_key(|p| rel_key(p));
    let snapshot = snapshot_of(&out_files, &out_dirs);

    // 规范化会话层扫描缓存键（路径统一为小写反斜杠，兼容映射里的正斜杠路径）。
    let normalized_scans: HashMap<String, Arc<Vec<String>>> = layer_scans
        .iter()
        .map(|(path, files)| (path_key(&path.to_string_lossy()), files.clone()))
        .collect();
    // 只有全部更高优先级层都有可用缓存时才允许直接命中输出快照缓存；
    // Overwrite 等层被作废（例如上一个工具退出后）时会重新计算，保证冲突结果不过期。
    let higher_cache_covered = higher.iter().all(|m| {
        let source = Path::new(&m.source);
        source.is_dir() && normalized_scans.contains_key(&path_key(&m.source))
    });
    if higher_cache_covered {
        if let Some((cached_snapshot, cached_result)) = cached {
            if cached_snapshot == snapshot {
                return IncrementalPlanComputation {
                    result: cached_result,
                    snapshot: Some(snapshot),
                    refreshed_scans: Vec::new(),
                    from_cache: true,
                };
            }
        }
    }

    // 只对输出模组内实际存在的文件键求交集：高优先级层来自会话缓存，缺失时后台补扫。
    let out_keys: HashSet<String> = out_files.iter().map(|p| rel_key(p)).collect();
    let mut higher_winners: HashMap<String, PathBuf> = HashMap::new();
    let mut refreshed_scans: Vec<(PathBuf, Arc<Vec<String>>)> = Vec::new();
    for m in &higher {
        let source = Path::new(&m.source);
        if !source.is_dir() {
            continue;
        }
        let files = if let Some(cached_files) = normalized_scans.get(&path_key(&m.source)) {
            cached_files.clone()
        } else {
            let scanned = Arc::new(scan_layer_fast(source));
            refreshed_scans.push((source.to_path_buf(), scanned.clone()));
            scanned
        };
        for rel in files.iter() {
            let key = rel_key(Path::new(rel.as_str()));
            if out_keys.contains(&key) {
                // 低优先级在前，后写入的高优先级覆盖前者。
                higher_winners.insert(key, source.join(rel));
            }
        }
    }
    let mut conflict_files: Vec<(PathBuf, PathBuf)> = Vec::new();
    for rel in &out_files {
        if let Some(winner) = higher_winners.get(&rel_key(rel)) {
            conflict_files.push((rel.clone(), winner.clone()));
        }
    }
    if conflict_files.len() > 20_000 {
        return IncrementalPlanComputation {
            result: None,
            snapshot: Some(snapshot),
            refreshed_scans,
            from_cache: false,
        };
    }

    let mut apply = Vec::new();
    let mut restore = Vec::new();
    // 根创建目标：Data → 输出模组根；退出恢复为 Overwrite 根。
    apply.push(VfsMapping::directory(&out_root, &data_root, 4));
    restore.push(VfsMapping::directory(&overwrite_root, &data_root, 4));
    // Overwrite 也存在的输出子目录：重定向创建目标到输出子目录；退出恢复为 Overwrite 子目录。
    out_dirs.sort_by_key(|p| p.components().count());
    for rel in &out_dirs {
        let ov = overwrite_root.join(rel);
        if ov.is_dir() {
            apply.push(VfsMapping::directory(out_root.join(rel), data_root.join(rel), 4));
            restore.push(VfsMapping::directory(ov, data_root.join(rel), 4));
        }
    }
    // 与更高优先级模组/Overwrite 冲突的文件：精确覆盖；退出时恢复为原胜出来源。
    for (rel, winner) in &conflict_files {
        let dest = data_root.join(rel);
        apply.push(VfsMapping::file(out_root.join(rel), &dest, 0));
        restore.push(VfsMapping::file(winner, &dest, 0));
    }
    IncrementalPlanComputation {
        result: Some(IncrementalCustomOverwrite { apply, restore }),
        snapshot: Some(snapshot),
        refreshed_scans,
        from_cache: false,
    }
}

/// Windows 进程退出码 → 中文说明。
pub fn decode_exit_code(code: u32) -> String {
    let text = match code {
        0 => "正常退出（退出码 0）".to_owned(),
        1 => "一般错误（退出码 1）".to_owned(),
        2 => "文件未找到或系统找不到指定文件（退出码 2）".to_owned(),
        3 => "系统找不到指定路径（退出码 3）".to_owned(),
        5 => "拒绝访问（退出码 5）".to_owned(),
        0xC000_0005 => "访问冲突，程序崩溃（0xC0000005）".to_owned(),
        0xC000_001D => "非法指令（0xC000001D）".to_owned(),
        0xC000_00FD => "栈溢出（0xC00000FD）".to_owned(),
        0xC000_0135 => "缺少 DLL，动态链接库未找到（0xC0000135）".to_owned(),
        0xC000_0142 => "DLL 初始化失败（0xC0000142）".to_owned(),
        0xC000_0409 => "栈缓冲区溢出 / 快速失败（0xC0000409）".to_owned(),
        0xC000_013A => "进程被终止（0xC000013A，常见于关闭窗口）".to_owned(),
        0xFFFF_FFFF => "程序已退出（退出码 -1 / 0xFFFFFFFF）".to_owned(),
        other => format!("异常退出（退出码 0x{other:08X} / {other}）"),
    };
    text
}

/// 可视为正常结束的退出码：0，以及部分工具正常关闭时返回的 -1（0xFFFFFFFF）。
/// 读取退出码失败不再使用 `0xFFFFFFFF` 作为哨兵，而是通过独立错误结果报告。
pub fn is_benign_exit_code(code: u32) -> bool {
    matches!(code, 0 | 0xFFFF_FFFF)
}

/// 组装 `LaunchFinished.message`：退出码解码 + 可选日志关键行。
pub fn finish_message(code: u32, key_log_lines: &[String]) -> String {
    let mut msg = decode_exit_code(code);
    if !key_log_lines.is_empty() {
        msg.push_str("\n日志关键行：");
        for line in key_log_lines.iter().take(5) {
            msg.push('\n');
            msg.push_str(line);
        }
    }
    msg
}

/// 某程序的实际工作目录：显式配置优先；为空时回退到可执行文件所在目录。
pub fn effective_working_directory(binary: &str, configured: &str) -> String {
    let configured = configured.trim();
    if !configured.is_empty() {
        return configured.to_owned();
    }
    Path::new(binary)
        .parent()
        .map(|dir| dir.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

/// 等待顶层进程及其全部子孙进程结束，返回顶层进程退出码。
///
/// 启动器型程序（如 `skse64_loader.exe`）会在拉起游戏子进程后自行退出；
/// 只等待直接进程句柄会过早结束“运行态”，因此这里通过进程树快照持续跟踪后代。
/// 等待或读取退出码失败时返回明确的错误原因，不再用 `0xFFFFFFFF` 兜底。
fn wait_for_process_tree(process: SpawnedProcess) -> Result<u32, String> {
    let root_pid = process.pid();
    let mut tracker = ProcessTreeTracker::new(root_pid);
    let mut root_code: Option<u32> = None;
    let mut grace_waited = false;
    loop {
        if root_code.is_none() {
            match process.wait(250) {
                Ok(WaitOutcome::TimedOut) => {}
                Ok(WaitOutcome::Exited(code)) => root_code = Some(code),
                Err(wait_err) => match process.exit_code() {
                    Ok(code) => root_code = Some(code),
                    Err(code_err) => {
                        return Err(format!(
                            "等待进程退出失败（{wait_err}），读取退出码也失败（{code_err}）"
                        ));
                    }
                },
            }
        } else if !grace_waited {
            // 根进程刚退出时给子进程一点进入快照的时间。
            thread::sleep(Duration::from_millis(120));
            grace_waited = true;
        } else {
            // 已有后代进程接管运行态（例如 SkyrimSE.exe）：低频检查直到它们全部退出。
            thread::sleep(Duration::from_millis(500));
        }

        match tracker.refresh() {
            Ok(alive) => {
                if let Some(code) = root_code {
                    // 根进程已退出，且快照里不再有存活的子孙进程。
                    if alive.iter().all(|&pid| pid == root_pid) {
                        return Ok(tracker.preferred_exit_code(code));
                    }
                }
            }
            Err(_) => {
                if let Some(code) = root_code {
                    return Ok(tracker.preferred_exit_code(code));
                }
            }
        }
    }
}

/// 独立监视线程：等待进程退出并回传退出码或监视失败原因；不阻塞应用主循环。
pub struct LaunchMonitor {
    pid: u32,
    title: String,
    rx: Receiver<Result<u32, String>>,
    join: Option<JoinHandle<()>>,
}

impl LaunchMonitor {
    /// 启动名为 `mossc-launch-monitor` 的监视线程。
    pub fn start(process: SpawnedProcess) -> Result<Self, AppError> {
        let title = String::new();
        Self::start_with_title(process, title)
    }

    pub fn start_with_title(process: SpawnedProcess, title: String) -> Result<Self, AppError> {
        let pid = process.pid();
        let (tx, rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("mossc-launch-monitor".into())
            .spawn(move || {
                let result = wait_for_process_tree(process);
                let _ = tx.send(result);
            })
            .map_err(|e| AppError(format!("启动监视线程失败：{e}")))?;
        Ok(Self {
            pid,
            title,
            rx,
            join: Some(join),
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// 非阻塞检查进程是否退出；返回真实退出码，或监视线程未能取得退出码的明确原因。
    pub fn try_recv_code(&self) -> Option<Result<u32, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("启动监视线程已退出，未返回退出码".into()))
            }
        }
    }

    /// 等待监视线程结束（测试/关闭时用）。
    pub fn join(&mut self) -> Option<Result<u32, String>> {
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        self.rx.try_recv().ok()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan(binary: &str) -> LaunchPlan {
        LaunchPlan {
            executable_title: "Test".into(),
            executable_binary: binary.into(),
            working_directory: "C:/Game".into(),
            arguments: "-foo".into(),
            game_root: "C:/Game".into(),
            dir_mappings: Vec::new(),
            file_mappings: Vec::new(),
        }
    }

    #[test]
    fn preview_rejects_manager_and_proxies() {
        let err = preview_from_plan(sample_plan("D:/GameRoot/OldManager/ModOrganizer.exe")).unwrap_err();
        assert!(err.0.contains("安全"), "{}", err.0);
        assert!(preview_from_plan(sample_plan("C:/x/ModOrganizer.exe")).unwrap_err().0.contains("安全"));
        assert!(preview_from_plan(sample_plan("C:/x/usvfs_proxy_x64.exe")).unwrap_err().0.contains("安全"));
        assert!(preview_from_plan(sample_plan("C:/x/usvfs_proxy_x86.exe")).unwrap_err().0.contains("安全"));
    }

    #[test]
    fn preview_ok_for_normal_binary() {
        let p = preview_from_plan(sample_plan("C:/Tools/Pandora.exe")).unwrap();
        assert_eq!(p.title, "Test");
        assert_eq!(p.binary, "C:/Tools/Pandora.exe");
        assert_eq!(p.dir_mapping_count, 0);
    }

    #[test]
    fn preview_rejects_invalid_plan() {
        let err = preview_from_plan(sample_plan("")).unwrap_err();
        assert!(err.0.contains("未通过校验"), "{}", err.0);
    }

    #[test]
    fn empty_working_directory_falls_back_to_binary_parent() {
        assert_eq!(
            effective_working_directory("D:/GameRoot/StockGame/Tool/Pandora Behaviour Engine/Pandora Behaviour Engine+.exe", ""),
            "D:/GameRoot/StockGame/Tool/Pandora Behaviour Engine"
        );
        assert_eq!(
            effective_working_directory("D:/GameRoot/StockGame/Tool/PGPatcher/PGPatcher.exe", "F:/Custom"),
            "F:/Custom"
        );
    }

    #[test]
    fn exit_codes_are_chinese() {
        assert!(decode_exit_code(0).contains("正常"));
        assert!(decode_exit_code(0xC000_0005).contains("0xC0000005"));
        assert!(decode_exit_code(0xC000_0005).contains("访问冲突"));
        assert!(decode_exit_code(0xC000_0135).contains("缺少 DLL"));
        assert!(decode_exit_code(123).contains("0x0000007B"));
        assert!(decode_exit_code(0xFFFF_FFFF).contains("0xFFFFFFFF"));
        assert!(is_benign_exit_code(0));
        assert!(is_benign_exit_code(0xFFFF_FFFF));
        assert!(!is_benign_exit_code(1));
        assert!(!is_benign_exit_code(0xC000_0005));
        let msg = finish_message(0xC000_0005, &["hook failed".into()]);
        assert!(msg.contains("日志关键行") && msg.contains("hook failed"));
    }

    fn setup_custom_plan() -> (PathBuf, LaunchPlan) {
        let root = std::env::temp_dir().join(format!(
            "mossc-incremental-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mods = root.join("mods");
        let out = mods.join("Out");
        let high = mods.join("High");
        let low = mods.join("Low");
        let overwrite = root.join("overwrite");
        let data = root.join("game").join("Data");
        for p in [&out, &high, &low, &overwrite, &data] {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(out.join("a.txt"), b"out-a").unwrap();
        fs::create_dir_all(out.join("ovdir")).unwrap();
        fs::write(out.join("ovdir").join("x.nif"), b"out-x").unwrap();
        fs::create_dir_all(out.join("newdir")).unwrap();
        fs::write(out.join("newdir").join("c.txt"), b"out-c").unwrap();
        fs::write(out.join("only_out.txt"), b"out-only").unwrap();
        fs::write(high.join("a.txt"), b"high-a").unwrap();
        fs::create_dir_all(overwrite.join("ovdir")).unwrap();
        fs::write(overwrite.join("ovdir").join("x.nif"), b"ov-x").unwrap();
        fs::write(overwrite.join("only_ov.txt"), b"ov-only").unwrap();
        let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let mk_dir = |source: &Path, origin: MappingOrigin, mod_name: Option<&str>, flags: u32| {
            mossc_core::launch::DirMapping {
                source: fwd(source),
                destination: fwd(&data),
                flags,
                origin,
                mod_name: mod_name.map(str::to_owned),
            }
        };
        let plan = LaunchPlan {
            executable_title: "Pandora".into(),
            executable_binary: "C:/Tools/Pandora.exe".into(),
            working_directory: "C:/Tools".into(),
            arguments: String::new(),
            game_root: fwd(&root.join("game")),
            dir_mappings: vec![
                mk_dir(&low, MappingOrigin::Mod, Some("Low"), 8),
                mk_dir(&out, MappingOrigin::Mod, Some("Out"), 8),
                mk_dir(&high, MappingOrigin::Mod, Some("High"), 8),
                mk_dir(&overwrite, MappingOrigin::Overwrite, Some("Overwrite"), 12),
                mk_dir(&out, MappingOrigin::CustomOverwrite, Some("Out"), 12),
            ],
            file_mappings: Vec::new(),
        };
        (root, plan)
    }

    #[test]
    fn base_mappings_drop_custom_overwrite() {
        let (root, plan) = setup_custom_plan();
        let base = base_vfs_mappings_for_plan(&plan);
        let full = vfs_mappings_for_plan(&plan);
        assert_eq!(base.len(), 4);
        assert_eq!(full.len(), 5);
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn incremental_custom_overwrite_only_redirects_dirs_and_conflicts() {
        let (root, plan) = setup_custom_plan();
        let inc = incremental_custom_overwrite_for_plan(&plan).expect("incremental plan");
        let apply_text: Vec<String> = inc.apply.iter().map(|m| format!("{m:?}")).collect();
        let restore_text: Vec<String> = inc.restore.iter().map(|m| format!("{m:?}")).collect();
        // 根创建目标 + Overwrite 共有子目录 ovdir 创建目标 + 2 个冲突文件（a.txt、ovdir/x.nif）。
        assert_eq!(inc.apply.len(), 4, "{apply_text:?}");
        assert_eq!(inc.restore.len(), 4, "{restore_text:?}");
        assert!(matches!(&inc.apply[0], VfsMapping::Directory { flags: 4, .. }));
        assert!(matches!(&inc.restore[0], VfsMapping::Directory { flags: 4, .. }));
        assert!(apply_text.iter().any(|s| s.contains("ovdir") && s.contains("flags: 4")));
        assert!(!apply_text.iter().any(|s| s.contains("newdir")), "{apply_text:?}");
        assert!(apply_text.iter().any(|s| s.contains("a.txt") && s.contains("flags: 0")));
        assert!(apply_text.iter().any(|s| s.contains("x.nif") && s.contains("flags: 0")));
        assert!(restore_text.iter().any(|s| s.contains("High") && s.contains("a.txt")));
        assert!(restore_text.iter().any(|s| s.contains("overwrite") && s.contains("x.nif")));
        assert!(!apply_text.iter().any(|s| s.contains("only_out.txt")), "{apply_text:?}");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn incremental_requires_enabled_output_mod() {
        let (root, mut plan) = setup_custom_plan();
        plan.dir_mappings.retain(|m| !(m.origin == MappingOrigin::Mod && m.mod_name.as_deref() == Some("Out")));
        assert!(incremental_custom_overwrite_for_plan(&plan).is_none());
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn incremental_large_output_uses_higher_file_set() {
        let (root, mut plan) = setup_custom_plan();
        let out = root.join("mods").join("Out");
        for i in 0..2100 {
            fs::write(out.join(format!("bulk_{i}.txt")), b"x").unwrap();
        }
        fs::write(root.join("mods").join("High").join("bulk_42.txt"), b"high").unwrap();
        let inc = incremental_custom_overwrite_for_plan(&plan).expect("incremental plan");
        let text: Vec<String> = inc.apply.iter().map(|m| format!("{m:?}")).collect();
        assert!(text.iter().any(|s| s.contains("bulk_42.txt")));
        assert!(text.iter().any(|s| s.contains("a.txt")));
        assert!(!text.iter().any(|s| s.contains("bulk_43.txt")));
        // 输出模组被禁用的变体走全量回退。
        plan.dir_mappings.retain(|m| !(m.origin == MappingOrigin::Mod && m.mod_name.as_deref() == Some("Out")));
        assert!(incremental_custom_overwrite_for_plan(&plan).is_none());
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    fn cached_scans_for(plan: &LaunchPlan) -> HashMap<PathBuf, Arc<Vec<String>>> {
        // 只缓存高于输出模组的相关层；路径键故意使用原生反斜杠形式验证正/反斜杠归一化。
        let mut scans = HashMap::new();
        let mut seen_output = false;
        for m in &plan.dir_mappings {
            if m.origin == MappingOrigin::CustomOverwrite {
                break;
            }
            if m.origin == MappingOrigin::Mod && m.mod_name.as_deref() == Some("Out") {
                seen_output = true;
                continue;
            }
            if seen_output && matches!(m.origin, MappingOrigin::Mod | MappingOrigin::Overwrite) {
                let path = PathBuf::from(&m.source);
                if path.is_dir() {
                    scans.insert(path.clone(), Arc::new(scan_layer_fast(&path)));
                }
            }
        }
        scans
    }

    #[test]
    fn incremental_compute_uses_layer_scan_cache_and_reports_missing_scans() {
        let (root, plan) = setup_custom_plan();
        let scans = cached_scans_for(&plan);
        assert!(scans.len() >= 2, "应缓存 High 与 Overwrite 两层");
        let cached_run = compute_incremental_custom_overwrite(&plan, &scans, None);
        assert!(cached_run.refreshed_scans.is_empty(), "缓存齐全时不应补扫");
        let inc = cached_run.result.expect("incremental plan");
        let text: Vec<String> = inc.apply.iter().map(|m| format!("{m:?}")).collect();
        assert!(text.iter().any(|s| s.contains("a.txt")));
        assert!(text.iter().any(|s| s.contains("x.nif")));
        assert!(text.iter().any(|s| s.contains("ovdir") && s.contains("flags: 4")));

        let empty = HashMap::new();
        let cold_run = compute_incremental_custom_overwrite(&plan, &empty, None);
        assert_eq!(cold_run.refreshed_scans.len(), 2, "缓存缺失时应补扫高优先级层");
        assert!(cold_run.result.is_some());
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn incremental_compute_reuses_snapshot_cache_and_invalidates_on_output_change() {
        let (root, plan) = setup_custom_plan();
        let scans = cached_scans_for(&plan);
        let first = compute_incremental_custom_overwrite(&plan, &scans, None);
        assert!(!first.from_cache);
        let snapshot = first.snapshot.expect("snapshot");
        let result = first.result.clone();

        // 缓存命中：即便层缓存内容不完整也直接返回缓存结果，不再遍历高优先级层。
        let mut poisoned = scans.clone();
        let high_key = plan
            .dir_mappings
            .iter()
            .find(|m| m.mod_name.as_deref() == Some("High"))
            .map(|m| PathBuf::from(&m.source))
            .unwrap();
        poisoned.insert(high_key, Arc::new(Vec::new()));
        let hit = compute_incremental_custom_overwrite(
            &plan,
            &poisoned,
            Some((snapshot, result.clone())),
        );
        assert_eq!(hit.snapshot, Some(snapshot));
        assert_eq!(hit.result, result, "快照一致应直接复用缓存结果");
        assert!(hit.from_cache);
        assert!(hit.refreshed_scans.is_empty());

        // 输出模组新增文件后快照变化，缓存应失效并重新计算。
        fs::write(root.join("mods").join("Out").join("fresh.txt"), b"fresh").unwrap();
        let miss = compute_incremental_custom_overwrite(
            &plan,
            &poisoned,
            Some((snapshot, result)),
        );
        assert!(!miss.from_cache);
        assert_ne!(miss.snapshot, Some(snapshot), "输出文件变化应改变快照");
        let miss_text: Vec<String> = miss
            .result
            .expect("recomputed plan")
            .apply
            .iter()
            .map(|m| format!("{m:?}"))
            .collect();
        assert!(!miss_text.iter().any(|s| s.contains("a.txt")), "失效后应使用当前层缓存重新计算");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}