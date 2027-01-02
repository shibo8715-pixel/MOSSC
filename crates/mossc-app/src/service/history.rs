//! 操作记录（撤回 / 重做）：以“显式操作条目”记录用户对模组、插件、档案配置与模组元信息的操作，
//! 最多保留 20 条（生效与已撤回合计），支持顶栏快捷撤回/前进与在历史列表中任选某一步操作。
//!
//! 数据模型：
//! - 每条记录有单调递增且不复用的 `id`，独立保存 `HistoryOp` 列表：
//!   `FileEdit`（文件改动前后内容）、`RenamePath`（目录/路径改名）、`CreatedDir`（新建目录，
//!   撤回时暂存到 `<数据根>/cache/undo-hold/action-<id>`，重做时放回）；
//! - 记录状态为 `Applied`（已生效，可撤回）、`Undone`（已撤回，可前进）、`Blocked`（不可撤回，
//!   例如目录已移入系统回收站，仅展示原因）；
//! - 撤回/前进任意条目时检查后续仍生效的条目是否触碰同一路径（含父子目录关系），有冲突
//!   则拒绝并提示先处理后续步骤；文件内容与改动后快照不一致（被外部修改）同样拒绝；
//! - 多文件修改整批原子生效，任一步失败回滚本步已应用的操作；
//! - 记录新操作时清除所有“已撤回”条目及暂存目录，并按时间淘汰最旧条目。

use super::*;
use crate::model::{ChangeSet, HistoryEntryState, HistoryEntryView};
use std::collections::BTreeSet;

/// 操作记录最多保留的条数（生效与已撤回合计）。
pub(super) const HISTORY_LIMIT: usize = 20;

/// 档案内受操作记录跟踪的配置文件。
const TRACKED_PROFILE_FILES: [&str; 4] = [
    "modlist.txt",
    "plugins.txt",
    "loadorder.txt",
    "settings.ini",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryState {
    Applied,
    Undone,
    Blocked,
}

enum HistoryOp {
    /// 文件内容修改：`before`/`after` 为 `None` 表示文件原本不存在/被删除。
    FileEdit {
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
    },
    /// 目录（或路径）同卷改名/移动。
    RenamePath { from: PathBuf, to: PathBuf },
    /// 新建目录。
    CreatedDir {
        path: PathBuf,
        parked: Option<PathBuf>,
        files: usize,
        bytes: u64,
    },
}

struct HistoryEntry {
    id: u64,
    label: String,
    ops: Vec<HistoryOp>,
    state: EntryState,
    blocked_reason: Option<String>,
    hold_dir: PathBuf,
    /// 最近一次被撤回的顺序号（决定快捷“前进”先恢复哪一步）。
    undone_seq: u64,
}

impl HistoryEntry {
    fn cleanup(&mut self) {
        if !self.hold_dir.as_os_str().is_empty() && self.hold_dir.exists() {
            let _ = mossc_vfs::remove_tree_fast(&self.hold_dir);
        }
    }

    /// 应用（`undo=false`）或撤回（`undo=true`）本条目；失败时回滚本步已应用的操作。
    fn apply(&mut self, undo: bool, label: &str) -> Result<(), String> {
        let count = self.ops.len();
        let mut applied: Vec<usize> = Vec::new();
        let order: Vec<usize> = if undo {
            (0..count).rev().collect()
        } else {
            (0..count).collect()
        };
        for idx in order {
            match apply_op(&mut self.ops[idx], undo, &self.hold_dir, idx) {
                Ok(()) => applied.push(idx),
                Err(e) => {
                    for back in applied.into_iter().rev() {
                        let _ = apply_op(&mut self.ops[back], !undo, &self.hold_dir, back);
                    }
                    return Err(format!("{}「{}」失败：{}", if undo { "撤回" } else { "重做" }, label, e));
                }
            }
        }
        Ok(())
    }
}

impl HistoryOp {
    /// 路径冲突判断用的规范化文本（小写、统一反斜杠、去掉尾部分隔符）。
    fn key(path: &Path) -> String {
        let mut s = path.to_string_lossy().replace('/', "\\").to_lowercase();
        while s.len() > 3 && s.ends_with('\\') {
            s.pop();
        }
        s
    }

    fn touches(&self, other: &str) -> bool {
        let mine: Vec<String> = match self {
            HistoryOp::FileEdit { path, .. } => vec![Self::key(path)],
            HistoryOp::RenamePath { from, to } => vec![Self::key(from), Self::key(to)],
            HistoryOp::CreatedDir { path, .. } => vec![Self::key(path)],
        };
        mine.iter().any(|a| paths_overlap(a, other))
    }
}

fn paths_overlap(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    long.starts_with(short)
        && long.as_bytes().get(short.len()).is_some_and(|&c| c == b'\\')
}

fn apply_op(op: &mut HistoryOp, undo: bool, hold_dir: &Path, idx: usize) -> Result<(), String> {
    match op {
        HistoryOp::FileEdit { path, before, after } => {
            let expected = if undo { after.as_deref() } else { before.as_deref() };
            let target = if undo { before.as_deref() } else { after.as_deref() };
            super::file_tx::apply_checked(path, expected, target)
        }
        HistoryOp::RenamePath { from, to } => {
            let (src, dst) = if undo { (&*to, &*from) } else { (&*from, &*to) };
            if !src.exists() {
                return Err(format!("目录不存在：{}", src.display()));
            }
            let same_path_case_only = HistoryOp::key(src) == HistoryOp::key(dst);
            if dst.exists() && !same_path_case_only {
                return Err(format!("目标目录已存在：{}", dst.display()));
            }
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            std::fs::rename(src, dst).map_err(|e| format!("移动目录失败：{e}"))
        }
        HistoryOp::CreatedDir {
            path,
            parked,
            files,
            bytes,
        } => {
            if undo {
                if !path.exists() {
                    return Err(format!("目录不存在：{}", path.display()));
                }
                let (now_files, now_bytes) = mossc_vfs::directory_usage_fast(path);
                if now_files != *files || now_bytes != *bytes {
                    return Err(format!(
                        "目录“{}”在操作后已被修改，无法自动撤回",
                        path.display()
                    ));
                }
                let park = hold_dir.join(format!("created-{idx}"));
                if park.exists() {
                    let _ = mossc_vfs::remove_tree_fast(&park);
                }
                std::fs::create_dir_all(hold_dir).map_err(|e| format!("创建暂存目录失败：{e}"))?;
                std::fs::rename(&*path, &park).map_err(|e| format!("暂存目录失败：{e}"))?;
                *parked = Some(park);
                Ok(())
            } else {
                let Some(park) = parked.take() else {
                    return Err(format!("缺少暂存目录：{}", path.display()));
                };
                if !park.exists() {
                    *parked = Some(park.clone());
                    return Err(format!("暂存目录不存在：{}", park.display()));
                }
                if path.exists() {
                    *parked = Some(park.clone());
                    return Err(format!("目标目录已存在：{}", path.display()));
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
                }
                if let Err(e) = std::fs::rename(&park, &*path) {
                    *parked = Some(park);
                    return Err(format!("恢复目录失败：{e}"));
                }
                Ok(())
            }
        }
    }
}

#[derive(Default)]
pub(super) struct OperationHistory {
    entries: Vec<HistoryEntry>,
    next_id: u64,
    undo_clock: u64,
}

impl OperationHistory {

    pub(super) fn views(&self) -> Vec<HistoryEntryView> {
        self.entries
            .iter()
            .map(|e| HistoryEntryView {
                id: e.id,
                label: e.label.clone(),
                state: match e.state {
                    EntryState::Applied => HistoryEntryState::Applied,
                    EntryState::Undone => HistoryEntryState::Undone,
                    EntryState::Blocked => HistoryEntryState::Blocked,
                },
                blocked_reason: e.blocked_reason.clone(),
            })
            .collect()
    }

    fn allocate_id(&mut self) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }

    /// 新操作记录前清除所有已撤回条目与暂存目录（与编辑器重做栈一致）。
    fn clear_undone(&mut self) {
        let mut kept = Vec::with_capacity(self.entries.len());
        for mut entry in self.entries.drain(..) {
            if entry.state == EntryState::Undone {
                entry.cleanup();
            } else {
                kept.push(entry);
            }
        }
        self.entries = kept;
    }

    fn trim(&mut self) {
        while self.entries.len() > HISTORY_LIMIT {
            let mut oldest = self.entries.remove(0);
            oldest.cleanup();
        }
    }

    /// 清空全部历史并清理暂存目录（退出或外部刷新时调用）。
    pub(super) fn clear(&mut self) {
        for mut entry in self.entries.drain(..) {
            entry.cleanup();
        }
    }

    /// 推入一条不可撤回的阻塞记录（例如模组已移入回收站）；它会阻止快捷撤回跳过去撤更早步骤，
    /// 直到下一次可记录操作清空已撤回条目时按上限自然淘汰。
    pub(super) fn push_blocked(&mut self, label: impl Into<String>) {
        self.clear_undone();
        let id = self.allocate_id();
        self.entries.push(HistoryEntry {
            id,
            label: label.into(),
            ops: Vec::new(),
            state: EntryState::Blocked,
            blocked_reason: Some(
                "该操作涉及的项目已移入系统回收站，无法在列表内自动撤回".into(),
            ),
            hold_dir: PathBuf::new(),
            undone_seq: 0,
        });
        self.trim();
    }

    fn push_entry(
        &mut self,
        root: &Path,
        label: String,
        ops: Vec<HistoryOp>,
        blocked_reason: Option<String>,
    ) {
        self.clear_undone();
        let id = self.allocate_id();
        let hold_dir = root
            .join("cache")
            .join("undo-hold")
            .join(format!("action-{id}"));
        let state = if blocked_reason.is_some() {
            EntryState::Blocked
        } else {
            EntryState::Applied
        };
        self.entries.push(HistoryEntry {
            id,
            label,
            ops,
            state,
            blocked_reason,
            hold_dir,
            undone_seq: 0,
        });
        self.trim();
    }

    /// 后续仍生效的条目是否触碰目标条目的路径（有冲突时不能跳过它撤回/重做）。
    fn later_conflict(&self, pos: usize) -> Option<String> {
        let target = &self.entries[pos];
        let target_ops: Vec<String> = target
            .ops
            .iter()
            .flat_map(|op| match op {
                HistoryOp::FileEdit { path, .. } => vec![HistoryOp::key(path)],
                HistoryOp::RenamePath { from, to } => {
                    vec![HistoryOp::key(from), HistoryOp::key(to)]
                }
                HistoryOp::CreatedDir { path, .. } => vec![HistoryOp::key(path)],
            })
            .collect();
        for other in self.entries.iter().skip(pos + 1) {
            if other.state != EntryState::Applied {
                continue;
            }
            let clashes = other
                .ops
                .iter()
                .any(|op| target_ops.iter().any(|key| op.touches(key)));
            if clashes {
                return Some(format!(
                    "后续步骤「{}」也修改了相关项目，请先处理该步骤",
                    other.label
                ));
            }
        }
        None
    }

    fn touched_of(entry: &HistoryEntry) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        for op in &entry.ops {
            match op {
                HistoryOp::FileEdit { path, .. } => files.push(path.clone()),
                HistoryOp::RenamePath { from, to } => {
                    dirs.push(from.clone());
                    dirs.push(to.clone());
                }
                HistoryOp::CreatedDir { path, .. } => dirs.push(path.clone()),
            }
        }
        (files, dirs)
    }
}

pub(super) struct HistoryPlan {
    label: String,
    meta_mod_ids: Vec<i64>,
    /// 是否比较模组顶层目录以产生显式目录操作（新建/重命名/移除分组等命令）。
    track_dirs: bool,
}

struct FileSnapshot {
    path: PathBuf,
    before: Option<Vec<u8>>,
}

pub(super) struct HistoryCapture {
    files: Vec<FileSnapshot>,
    dirs_before: Option<BTreeSet<PathBuf>>,
}

fn read_optional(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

fn list_top_dirs(dir: &Path) -> BTreeSet<PathBuf> {
    let mut set = BTreeSet::new();
    if let Ok(entries) = mossc_vfs::list_dir_fast(dir) {
        for entry in entries {
            if entry.is_dir && !entry.is_reparse {
                set.insert(dir.join(entry.name));
            }
        }
    }
    set
}

impl AppService {
    /// 如果命令属于可记录的操作，返回其操作名称、需要捕获的 meta 模组与目录跟踪范围。
    pub(super) fn history_plan(&self, cmd: &AppCommand) -> Option<HistoryPlan> {
        let meta = crate::model::history_command(cmd)?;
        Some(HistoryPlan {
            label: meta.label.to_owned(),
            meta_mod_ids: meta.meta_mod_ids,
            track_dirs: meta.track_dirs,
        })
    }

    pub(super) fn capture_history(&self, plan: &HistoryPlan) -> HistoryCapture {
        let mut files = Vec::new();
        for name in TRACKED_PROFILE_FILES {
            let path = self.profile_dir.join(name);
            files.push(FileSnapshot {
                before: read_optional(&path),
                path,
            });
        }
        for name in mossc_core::launch::SYRIM_INI_FILES {
            let path = self.game_config_dir.join(name);
            files.push(FileSnapshot {
                before: read_optional(&path),
                path,
            });
        }
        for id in &plan.meta_mod_ids {
            if let Ok((_, entry)) = self.resolve_entry(*id) {
                let path = self.mods_dir.join(&entry.name).join("meta.ini");
                files.push(FileSnapshot {
                    before: read_optional(&path),
                    path,
                });
            }
        }
        let dirs_before = plan.track_dirs.then(|| list_top_dirs(&self.mods_dir));
        HistoryCapture {
            files,
            dirs_before,
        }
    }

    /// 根据命令前后快照生成显式操作条目；无实际变化时不记录并返回 false。
    pub(super) fn record_history(&mut self, plan: HistoryPlan, capture: HistoryCapture) -> bool {
        let mut ops: Vec<HistoryOp> = Vec::new();
        for file in capture.files {
            let after = read_optional(&file.path);
            if file.before != after {
                ops.push(HistoryOp::FileEdit {
                    path: file.path,
                    before: file.before,
                    after,
                });
            }
        }
        let mut blocked_reason: Option<String> = None;
        if let (Some(before), Some(after)) = (
            capture.dirs_before.as_ref(),
            plan.track_dirs.then(|| list_top_dirs(&self.mods_dir)),
        ) {
            let before = before.clone();
            let removed: Vec<PathBuf> = before.difference(&after).cloned().collect();
            let added: Vec<PathBuf> = after.difference(&before).cloned().collect();
            if !removed.is_empty() {
                let rename_cmd = plan.label == "重命名模组" || plan.label == "重命名分隔符";
                if rename_cmd && removed.len() == 1 && added.len() == 1 {
                    ops.push(HistoryOp::RenamePath {
                        from: removed[0].clone(),
                        to: added[0].clone(),
                    });
                } else {
                    blocked_reason = Some(
                        "该操作包含已删除/移入系统回收站的目录，无法在列表内自动撤回"
                            .to_owned(),
                    );
                }
            }
            if blocked_reason.is_none() {
                for path in added {
                    let (files, bytes) = mossc_vfs::directory_usage_fast(&path);
                    ops.push(HistoryOp::CreatedDir {
                        path,
                        parked: None,
                        files,
                        bytes,
                    });
                }
            }
        }
        if ops.is_empty() && blocked_reason.is_none() {
            return false;
        }
        let root = self.root.clone();
        self.history
            .push_entry(&root, plan.label, ops, blocked_reason);
        self.sync_history_labels();
        true
    }

    /// 快捷撤回/前进：回调最近一条可生效（或阻塞）记录 / 最近一条已撤回记录。
    pub(super) fn apply_history_step(&mut self, undo: bool) -> Vec<AppEvent> {
        let chosen = if undo {
            self.history
                .entries
                .iter()
                .rev()
                .find(|e| e.state != EntryState::Undone)
                .map(|e| e.id)
        } else {
            self.history
                .entries
                .iter()
                .filter(|e| e.state == EntryState::Undone)
                .max_by_key(|e| e.undone_seq)
                .map(|e| e.id)
        };
        match chosen {
            Some(id) => self.apply_history_step_by_id(id, undo),
            None => vec![AppEvent::Error(if undo {
                format!("没有可撤回的操作（最多保留最近 {HISTORY_LIMIT} 步）")
            } else {
                "没有可重做的操作".to_owned()
            })],
        }
    }

    /// 撤回或前进指定 ID 的操作条目；失败时保持原状态并返回中文原因。
    pub(super) fn apply_history_step_by_id(&mut self, id: u64, undo: bool) -> Vec<AppEvent> {
        let Some(pos) = self.history.entries.iter().position(|e| e.id == id) else {
            return vec![AppEvent::Error("操作记录不存在或已被淘汰".into())];
        };
        let (label, state, reason) = {
            let entry = &self.history.entries[pos];
            (entry.label.clone(), entry.state, entry.blocked_reason.clone())
        };
        if state == EntryState::Blocked {
            return vec![AppEvent::Error(format!(
                "无法{}「{}」：{}",
                if undo { "撤回" } else { "重做" },
                label,
                reason.unwrap_or_else(|| "该操作不可撤回".into())
            ))];
        }
        if undo && state == EntryState::Undone {
            return vec![AppEvent::Error(format!("「{label}」已经撤回，可直接前进"))];
        }
        if !undo && state == EntryState::Applied {
            return vec![AppEvent::Error(format!("「{label}」尚未撤回，无需前进"))];
        }
        if let Some(conflict) = self.history.later_conflict(pos) {
            return vec![AppEvent::Error(format!(
                "无法{}「{}」：{}",
                if undo { "撤回" } else { "重做" },
                label,
                conflict
            ))];
        }
        let (touched_files, touched_dirs) = OperationHistory::touched_of(&self.history.entries[pos]);
        if let Err(err) = self.history.entries[pos].apply(undo, &label) {
            return vec![AppEvent::Error(err)];
        }
        let prev_state = state;
        self.history.entries[pos].state = if undo {
            self.history.undo_clock = self.history.undo_clock.saturating_add(1);
            self.history.entries[pos].undone_seq = self.history.undo_clock;
            EntryState::Undone
        } else {
            self.history.entries[pos].undone_seq = 0;
            EntryState::Applied
        };
        let change = match self.reload_after_history_touched(&touched_files, &touched_dirs) {
            Err(err) => {
                // 重载失败时尝试把磁盘与条目状态恢复到操作前。
                let _ = self.history.entries[pos].apply(!undo, &label);
                self.history.entries[pos].state = prev_state;
                if undo {
                    self.history.entries[pos].undone_seq = 0;
                }
                self.sync_history_labels();
                return vec![AppEvent::Error(format!(
                    "已{}「{}」，但重新载入失败：{}",
                    if undo { "撤回" } else { "重做" },
                    label,
                    err
                ))];
            }
            Ok(change) => change,
        };
        self.refresh_state(change);
        self.sync_history_labels();
        vec![
            AppEvent::Status(format!(
                "已{}：{}",
                if undo { "撤回" } else { "重做" },
                label
            )),
            AppEvent::StateUpdated(self.state.clone()),
        ]
    }

    /// 历史步骤只改动少量档案文件 / 元数据 / 模组目录时，就地同步内存状态并复用
    /// 会话缓存，避免为了撤回一次排序改动而整库重新扫描与重载。
    fn reload_after_history_touched(
        &mut self,
        files: &[PathBuf],
        dirs: &[PathBuf],
    ) -> Result<ChangeSet, AppError> {
        let mut change = ChangeSet::none();
        if !dirs.is_empty() {
            change = change.merge(ChangeSet::full());
            self.caches
                .dir_scans
                .retain(|k, _| !dirs.iter().any(|d| k.starts_with(d)));
            self.caches
                .top_level_scans
                .retain(|k, _| !dirs.iter().any(|d| k.starts_with(d)));
            self.caches
                .meta_cache
                .retain(|k, _| !dirs.iter().any(|d| k.starts_with(d)));
            self.caches
                .plugin_meta_cache
                .retain(|k, _| !dirs.iter().any(|d| k.starts_with(d)));
            self.caches.mod_dir_exists.clear();
            self.caches.conflict_catalog = None;
            self.caches.catalog_members.clear();
            self.caches.catalog_warnings.clear();
            self.caches.conflict_report = None;
            self.caches.conflict_report_key = None;
            self.caches.conflict_relations = None;
            self.caches.plugin_view = None;
            self.caches.virtual_data = None;
        }

        let modlist_path = self.profile_dir.join("modlist.txt");
        let plugins_path = self.profile_dir.join("plugins.txt");
        let loadorder_path = self.profile_dir.join("loadorder.txt");
        let profile_settings_path = self.profile_dir.join("settings.ini");
        let mut meta_dirs: Vec<PathBuf> = Vec::new();
        for path in files {
            if *path == modlist_path {
                self.modlist = match read_optional(path) {
                    Some(bytes) => ModList::parse(&bytes)
                        .map_err(|e| AppError(format!("解析 modlist.txt 失败：{e}")))?,
                    None => ModList::empty(),
                };
                change = change.merge(ChangeSet::full());
            } else if *path == plugins_path {
                self.plugins_txt = match read_optional(path) {
                    Some(bytes) => PluginsTxt::parse(&bytes)
                        .map_err(|e| AppError(format!("解析 plugins.txt 失败：{e}")))?,
                    None => PluginsTxt::empty(),
                };
                self.caches.plugin_view = None;
                change = change.merge(ChangeSet::full());
            } else if *path == loadorder_path {
                self.loadorder = match read_optional(path) {
                    Some(bytes) => LoadOrder::parse(&bytes)
                        .map_err(|e| AppError(format!("解析 loadorder.txt 失败：{e}")))?,
                    None => LoadOrder::empty(),
                };
                self.caches.plugin_view = None;
                change = change.merge(ChangeSet::full());
            } else if *path == profile_settings_path {
                self.profile_file = match read_optional(path) {
                    Some(bytes) => ProfileSettingsFile::parse(&bytes)
                        .map_err(|e| AppError(format!("解析档案 settings.ini 失败：{e}")))?,
                    None => ProfileSettingsFile::empty(),
                };
                self.profile_settings = self.profile_file.settings();
                change = change.merge(ChangeSet::full());
            } else if path.file_name().is_some_and(|n| n == "meta.ini") {
                if let Some(dir) = path.parent() {
                    self.caches.meta_cache.remove(dir);
                    if !meta_dirs.iter().any(|d| d == dir) {
                        meta_dirs.push(dir.to_path_buf());
                    }
                }
            }
        }
        if !meta_dirs.is_empty() {
            change = change.merge(ChangeSet::meta_dirs(meta_dirs));
        }
        Ok(change)
    }

    /// 把完整操作历史列表同步到界面状态。
    pub(super) fn sync_history_labels(&mut self) {
        let entries = self.history.views();
        self.state_mut().history_entries = entries;
    }
}
