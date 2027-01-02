//! 后台任务队列：代次号（generation）+ 取消令牌。
//!
//! 界面层可把耗时任务（刷新、冲突/插件增量重建、存档备份等）登记进队列；
//! 切换 profile / 刷新 / 关闭时递增代次并取消旧令牌，过期结果在提交时被丢弃，
//! 避免旧任务把过期报告写回状态。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 可共享取消令牌。
#[derive(Debug, Clone)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }
    pub fn is_canceled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// 任务种类（用于诊断/日志）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Load,
    Refresh,
    ConflictRescan,
    PluginRescan,
    SaveBackup,
    Install,
    Uninstall,
    LaunchMonitor,
    NexusCheck,
    ModUpdate,
}

impl TaskKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskKind::Load => "加载",
            TaskKind::Refresh => "刷新",
            TaskKind::ConflictRescan => "冲突索引",
            TaskKind::PluginRescan => "插件索引",
            TaskKind::SaveBackup => "存档备份",
            TaskKind::Install => "封装包安装",
            TaskKind::Uninstall => "模组卸载",
            TaskKind::LaunchMonitor => "启动监视",
            TaskKind::NexusCheck => "N 网连接检测",
            TaskKind::ModUpdate => "模组更新检查",
        }
    }
}

/// 已登记的任务句柄。
#[derive(Debug, Clone)]
pub struct QueuedTask {
    pub id: u64,
    pub generation: u64,
    pub kind: TaskKind,
    pub cancel: CancelToken,
}

impl QueuedTask {
    pub fn is_canceled(&self) -> bool {
        self.cancel.is_canceled()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TaskQueueStats {
    pub generation: u64,
    pub enqueued: u64,
    pub finished: u64,
    pub canceled: u64,
    pub stale_dropped: u64,
}

/// 代次队列（不绑定线程；由服务/界面线程驱动）。
#[derive(Debug, Default)]
pub struct TaskQueue {
    generation: u64,
    next_id: u64,
    active: Vec<QueuedTask>,
    enqueued: u64,
    finished: u64,
    canceled: u64,
    stale_dropped: u64,
}

impl TaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 登记一个新任务（属于当前代次）。
    pub fn enqueue(&mut self, kind: TaskKind) -> QueuedTask {
        self.next_id += 1;
        self.enqueued += 1;
        let task = QueuedTask {
            id: self.next_id,
            generation: self.generation,
            kind,
            cancel: CancelToken::new(),
        };
        self.active.push(task.clone());
        task
    }

    /// 开始新代次：递增代次并取消所有旧任务（切换 profile / 刷新时调用）。
    pub fn begin_epoch(&mut self) -> u64 {
        self.generation += 1;
        self.cancel_active();
        self.generation
    }

    /// 取消当前代次所有进行中任务（但仍保留代次，可继续登记同代新任务）。
    pub fn cancel_active(&mut self) {
        for t in &self.active {
            if !t.is_canceled() {
                t.cancel.cancel();
                self.canceled += 1;
            }
        }
        self.active.clear();
    }

    /// 任务是否仍属于当前代次且未被取消。
    pub fn is_current(&self, task: &QueuedTask) -> bool {
        task.generation == self.generation && !task.is_canceled()
    }

    /// 任务完成提交：若已过期/取消则丢弃并返回 `false`。
    pub fn finish(&mut self, task: &QueuedTask) -> bool {
        let was_active = self.active.iter().any(|t| t.id == task.id);
        if was_active {
            self.active.retain(|t| t.id != task.id);
        }
        if task.generation == self.generation && !task.is_canceled() {
            self.finished += 1;
            true
        } else {
            if was_active {
                self.stale_dropped += 1;
            } else if task.generation != self.generation {
                self.stale_dropped += 1;
            }
            false
        }
    }

    
    pub fn stats(&self) -> TaskQueueStats {
        TaskQueueStats {
            generation: self.generation,
            enqueued: self.enqueued,
            finished: self.finished,
            canceled: self.canceled,
            stale_dropped: self.stale_dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_tasks_are_dropped_after_new_generation() {
        let mut q = TaskQueue::new();
        let old = q.enqueue(TaskKind::Refresh);
        assert!(q.is_current(&old));
        let g2 = q.begin_epoch();
        assert_eq!(g2, 1);
        assert!(old.is_canceled());
        assert!(!q.is_current(&old));
        assert!(!q.finish(&old), "旧任务结果必须被丢弃");
        let new = q.enqueue(TaskKind::PluginRescan);
        assert_eq!(new.generation, g2);
        assert!(q.is_current(&new));
        assert!(q.finish(&new));
        let stats = q.stats();
        assert_eq!(stats.enqueued, 2);
        assert_eq!(stats.finished, 1);
        assert_eq!(stats.canceled, 1);
        assert_eq!(stats.stale_dropped, 1);
    }

    #[test]
    fn cancel_active_invalidates_without_bumping_generation() {
        let mut q = TaskQueue::new();
        let a = q.enqueue(TaskKind::Load);
        q.cancel_active();
        assert!(a.is_canceled());
        assert!(!q.finish(&a));
        assert_eq!(q.generation(), 0);
        let b = q.enqueue(TaskKind::Load);
        assert!(q.finish(&b));
    }
}