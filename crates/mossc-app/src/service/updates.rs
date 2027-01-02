//! 模组更新检查（仅用户手动触发）：基于 N 网模组 ID 查询最新版本并写回 `newestVersion`。
//!
//! 优先走 N 网 GraphQL API v2 批量查询（每批最多 50 个模组、一次 HTTP 请求、不占用
//! REST v1 配额），缺失或 GraphQL 不可用时按模组回退 REST v1 并保留 429 退避重试。
//! 不下载、不替换安装，不占用后台安装任务与下载列表状态。

use std::collections::BTreeMap;

use mossc_core::meta::ModMeta;

use super::*;
use crate::download::{fetch_mod_info, fetch_mod_versions_batch, ModInfo};
use crate::model::ModUpdateCheckSummary;
use crate::tasks::CancelToken;

const GAME: &str = "skyrimspecialedition";

#[derive(Debug, Clone)]
struct UpdateTarget {
    name: String,
    nexus_id: String,
    local_version: Option<String>,
    dir: PathBuf,
}

struct BatchFetchOutcome {
    results: Vec<Result<ModInfo, String>>,
    fallback_note: Option<String>,
}

fn is_rate_limit_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("429")
        || lower.contains("too many")
        || lower.contains("rate limit")
        || lower.contains("限流")
}

fn fetch_mod_info_throttled(
    api_key: &str,
    mod_id: u64,
    cancel: &CancelToken,
) -> Result<ModInfo, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        if cancel.is_canceled() {
            return Err("已取消".into());
        }
        match fetch_mod_info(api_key, GAME, mod_id) {
            Ok(info) => return Ok(info),
            Err(e) => {
                last_err = e;
                if !is_rate_limit_error(&last_err) {
                    break;
                }
                let wait = 1_500 + 1_500 * attempt as u64;
                for _ in 0..(wait / 100) {
                    if cancel.is_canceled() {
                        return Err("已取消".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    }
    Err(last_err)
}

/// 批量获取各目标的模组信息：GraphQL v2 一次查询全部 ID，缺失项或整体失败时回退 REST v1。
fn fetch_targets_mod_info(
    api_key: &str,
    targets: &[UpdateTarget],
    cancel: &CancelToken,
) -> BatchFetchOutcome {
    let mut parsed: Vec<Option<u64>> = vec![None; targets.len()];
    let mut ids: Vec<u64> = Vec::new();
    for (i, target) in targets.iter().enumerate() {
        if let Ok(id) = target.nexus_id.trim().parse::<u64>() {
            parsed[i] = Some(id);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let mut gql_map: BTreeMap<u64, ModInfo> = BTreeMap::new();
    let mut fallback_note: Option<String> = None;
    if !ids.is_empty() && !cancel.is_canceled() {
        match fetch_mod_versions_batch(api_key, GAME, &ids) {
            Ok(map) => gql_map = map,
            Err(err) => {
                fallback_note = Some(format!("GraphQL 批量查询不可用，已回退 REST v1：{err}"));
            }
        }
    }
    let mut results = Vec::with_capacity(targets.len());
    for (i, target) in targets.iter().enumerate() {
        if cancel.is_canceled() {
            results.push(Err("已取消".into()));
            continue;
        }
        let Some(id) = parsed[i] else {
            results.push(Err(format!("模组 ID 无效：{}", target.nexus_id)));
            continue;
        };
        if let Some(info) = gql_map.get(&id) {
            results.push(Ok(info.clone()));
            continue;
        }
        results.push(fetch_mod_info_throttled(api_key, id, cancel));
    }
    BatchFetchOutcome {
        results,
        fallback_note,
    }
}

fn write_newest_version(mod_dir: &Path, latest: &str) -> Result<(), String> {
    let meta_path = mod_dir.join("meta.ini");
    let mut meta = match fs::read(&meta_path) {
        Ok(bytes) => MetaIni::parse(&bytes).map_err(|e| format!("解析 meta.ini 失败：{e}"))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => MetaIni::empty(),
        Err(e) => return Err(format!("读取 meta.ini 失败：{e}")),
    };
    if !meta.set_newest_version(Some(latest)) {
        return Ok(());
    }
    AtomicStore::save(&meta_path, &meta.to_bytes())
        .map(|_| ())
        .map_err(|e| format!("写入 meta.ini 失败：{e}"))
}

/// 由已读取的模组元数据构建更新目标；模组 ID 无效或缺失时返回 None。
fn build_update_target(name: &str, dir: PathBuf, meta: Option<&ModMeta>) -> Option<UpdateTarget> {
    let meta = meta?;
    let nexus_id = crate::model::mod_id_from_raw(meta.modid.as_deref(), meta.url.as_deref())?;
    Some(UpdateTarget {
        name: name.to_owned(),
        nexus_id,
        local_version: meta.version.clone().filter(|v| !v.trim().is_empty()),
        dir,
    })
}

/// 单项更新检查结果处理：提取版本号并写回 `newestVersion`。
fn single_update_result(
    target: &UpdateTarget,
    result: Result<ModInfo, String>,
) -> Result<(String, String), String> {
    let info = result?;
    let latest = info
        .version
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "N 网未返回该模组的版本号".to_owned())?;
    write_newest_version(&target.dir, &latest)?;
    Ok((target.name.clone(), latest))
}

/// 统一批量更新检查流程（全部/所选共用）：批量取回版本后逐项写回 `newestVersion` 并汇总。
fn run_batch_update_check(
    api_key: &str,
    targets: Vec<UpdateTarget>,
    skipped: usize,
    tx: mpsc::Sender<BackgroundOutcome>,
    cancel: CancelToken,
) {
    let mut summary = ModUpdateCheckSummary {
        skipped,
        ..Default::default()
    };
    let total = targets.len();
    let _ = tx.send(BackgroundOutcome::ModUpdateProgress(format!(
        "正在通过 N 网 GraphQL v2 批量查询 {total} 个模组的版本信息…"
    )));
    let outcome = fetch_targets_mod_info(api_key, &targets, &cancel);
    if let Some(note) = outcome.fallback_note {
        summary.notes.push(note);
    }
    for (idx, (target, result)) in targets.iter().zip(outcome.results.into_iter()).enumerate() {
        if cancel.is_canceled() {
            summary.notes.push("任务已取消".into());
            break;
        }
        let _ = tx.send(BackgroundOutcome::ModUpdateProgress(format!(
            "正在检查更新（{}/{}）：{}",
            idx + 1,
            total,
            target.name
        )));
        match result {
            Ok(info) => {
                summary.checked += 1;
                let Some(latest) = info
                    .version
                    .map(|v| v.trim().to_owned())
                    .filter(|v| !v.is_empty())
                else {
                    summary.failed += 1;
                    summary.notes.push(format!("{}：无版本号", target.name));
                    continue;
                };
                if let Err(e) = write_newest_version(&target.dir, &latest) {
                    summary.failed += 1;
                    summary.notes.push(format!("{}：{e}", target.name));
                    continue;
                }
                let _ = tx.send(BackgroundOutcome::ModUpdateItem {
                    name: target.name.clone(),
                    latest: latest.clone(),
                });
                let needs_update = target
                    .local_version
                    .as_deref()
                    .map(|local| mod_version_is_outdated(local, &latest))
                    .unwrap_or(true);
                if needs_update {
                    summary.outdated += 1;
                }
            }
            Err(e) => {
                if e == "已取消" {
                    summary.notes.push("任务已取消".into());
                    break;
                }
                summary.checked += 1;
                summary.failed += 1;
                summary.notes.push(format!("{}：{e}", target.name));
            }
        }
    }
    let _ = tx.send(BackgroundOutcome::ModUpdatesChecked {
        result: Ok(summary),
    });
}

impl AppService {
    fn update_targets(&self) -> (Vec<UpdateTarget>, usize) {
        let mut targets = Vec::new();
        let mut skipped = 0usize;
        for entry in self.modlist.entries() {
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                continue;
            }
            let dir = self.mods_dir.join(&entry.name);
            if !dir.is_dir() {
                skipped += 1;
                continue;
            }
            let meta = Self::read_meta_cache_entry(&dir).meta;
            let Some(target) = build_update_target(&entry.name, dir, meta.as_ref()) else {
                skipped += 1;
                continue;
            };
            targets.push(target);
        }
        (targets, skipped)
    }

    fn ensure_update_ready(&self) -> Result<String, AppError> {
        let api_key = self.settings.nexus_api_key.trim().to_owned();
        if api_key.is_empty() {
            return Err(AppError(
                "未配置 N 网 API Key，请先在设置 → Nexus Mods 中填写".into(),
            ));
        }
        if self.mod_update_running {
            return Err(AppError("已有更新检查/更新任务进行中，请稍候".into()));
        }
        Ok(api_key)
    }

    fn start_update_worker<F>(
        &mut self,
        status: String,
        thread_name: &'static str,
        worker: F,
    ) -> Result<Vec<AppEvent>, AppError>
    where
        F: FnOnce(mpsc::Sender<BackgroundOutcome>, CancelToken) + Send + 'static,
    {
        self.mod_update_running = true;
        let (tx, rx) = mpsc::channel::<BackgroundOutcome>();
        let task = self.task_queue.enqueue(TaskKind::ModUpdate);
        let spawned = std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || worker(tx, CancelToken::new()))
            .is_ok();
        if !spawned {
            self.mod_update_running = false;
            self.task_queue.finish(&task);
            return Err(AppError("无法启动更新检查线程".into()));
        }
        self.background.push(BackgroundJob {
            kind: TaskKind::ModUpdate,
            task,
            rx,
        });
        Ok(vec![
            AppEvent::Status(status),
            AppEvent::ModUpdateRunning(true),
        ])
    }

    fn start_update_job(
        &mut self,
        api_key: String,
        targets: Vec<UpdateTarget>,
        skipped: usize,
        status: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        self.start_update_worker(
            status,
            "mossc-mod-update-check",
            move |tx, cancel| run_batch_update_check(&api_key, targets, skipped, tx, cancel),
        )
    }

    pub(super) fn cmd_check_mod_updates(&mut self, id: i64) -> Result<Vec<AppEvent>, AppError> {
        let api_key = self.ensure_update_ready()?;
        let (_, entry) = self.resolve_entry(id)?;
        if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
            return Err(AppError("只有普通托管模组支持检查更新".into()));
        }
        let dir = self.mods_dir.join(&entry.name);
        if !dir.is_dir() {
            return Err(AppError(format!("模组目录不存在：{}", dir.display())));
        }
        let meta = Self::read_meta_cache_entry(&dir)
            .meta
            .ok_or_else(|| AppError(format!("“{}”没有可用的 meta.ini", entry.name)))?;
        let Some(target) = build_update_target(&entry.name, dir, Some(&meta)) else {
            return Err(AppError(format!(
                "“{}”未记录 N 网模组 ID（meta.ini 缺少 modid/url）",
                entry.name
            )));
        };
        let status = format!("正在检查“{}”的更新…", entry.name);
        let worker_name = target.name.clone();
        // 单项检查直接走统一队列：GraphQL 批量接口（单 ID）→ 失败回退 REST v1。
        self.start_update_worker(
            status,
            "mossc-mod-update-check-one",
            move |tx, cancel| {
                let _ = tx.send(BackgroundOutcome::ModUpdateProgress(format!(
                    "正在检查“{worker_name}”的更新…"
                )));
                let outcome =
                    fetch_targets_mod_info(&api_key, std::slice::from_ref(&target), &cancel);
                let res = match outcome.results.into_iter().next() {
                    Some(result) => single_update_result(&target, result),
                    None => Err("未返回更新检查结果".to_owned()),
                };
                let _ = tx.send(BackgroundOutcome::ModUpdateChecked(res));
            },
        )
    }

    pub(super) fn cmd_check_all_mod_updates(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let api_key = self.ensure_update_ready()?;
        let (targets, skipped) = self.update_targets();
        if targets.is_empty() {
            return Err(AppError(
                "没有可检查更新的模组（需要已安装目录且 meta.ini 记录 N 网 modid 或 url）"
                    .into(),
            ));
        }
        let total = targets.len();
        self.start_update_job(
            api_key,
            targets,
            skipped,
            format!("正在通过 N 网 GraphQL v2 批量检查 {total} 个模组的更新…"),
        )
    }

    /// 批量检查指定模组的更新（只检查多选中的普通托管模组）。
    pub(super) fn cmd_check_mods_updates(&mut self, ids: &[i64]) -> Result<Vec<AppEvent>, AppError> {
        let api_key = self.ensure_update_ready()?;
        if ids.is_empty() {
            return Err(AppError("未选择任何模组".into()));
        }
        let mut targets: Vec<UpdateTarget> = Vec::new();
        let mut skipped = 0usize;
        for &id in ids {
            let Ok((_, entry)) = self.resolve_entry(id) else {
                skipped += 1;
                continue;
            };
            if entry.kind != EntryKind::Mod || entry.state == ModState::Unmanaged {
                skipped += 1;
                continue;
            }
            if targets.iter().any(|t| t.name == entry.name) {
                continue;
            }
            let dir = self.mods_dir.join(&entry.name);
            let meta = Self::read_meta_cache_entry(&dir).meta;
            let Some(target) = build_update_target(&entry.name, dir, meta.as_ref()) else {
                skipped += 1;
                continue;
            };
            targets.push(target);
        }
        if targets.is_empty() {
            return Err(AppError(
                "所选模组中没有可检查更新的项目（需要已安装目录且 meta.ini 记录 N 网 modid 或 url）"
                    .into(),
            ));
        }
        let total = targets.len();
        self.start_update_job(
            api_key,
            targets,
            skipped,
            format!("正在通过 N 网 GraphQL v2 批量检查所选 {total} 个模组的更新…"),
        )
    }
}
