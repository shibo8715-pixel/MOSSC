//! 应用命令分发：安全模式/运行态/启动准备门禁、操作历史快照接入与 AppCommand 路由。

use super::*;

mod agent;
mod downloads;
mod install;
mod launch;
mod mods;
mod plugins;
mod profiles;
mod saves;
mod settings;

/// 领域路由器返回值：处理完成返回结果，否则把命令原样交给下一个领域。
pub(super) enum DomainDispatch {
    Handled(Result<Vec<AppEvent>, AppError>),
    Pass(AppCommand),
}

macro_rules! route_command {
    ($svc:expr, $cmd:expr; $first:ident $(, $rest:ident)* $(,)?) => {
        match $first::Handler::route($svc, $cmd) {
            DomainDispatch::Handled(result) => result,
            DomainDispatch::Pass(cmd) => route_command!($svc, cmd; $($rest),*),
        }
    };
    ($svc:expr, $cmd:expr;) => {{
        let _ = ($svc, $cmd);
        unreachable!("命令未被任何领域路由处理")
    }};
}

impl AppService {

    /// 处理一条应用命令并返回事件列表。
    pub fn handle_command(&mut self, cmd: AppCommand) -> Vec<AppEvent> {
        let events = self.handle_command_inner(cmd);
        self.record_recent_events(&events);
        events
    }

    pub(super) fn handle_command_inner(&mut self, cmd: AppCommand) -> Vec<AppEvent> {
        // 安全模式：重大故障后强制挂起所有受管进程并拒绝除恢复/只读诊断外的全部命令。
        if self.safe.enabled && !safe_mode_allows(&cmd) {
            return vec![AppEvent::Error(format!(
                "安全模式已启用（{}）：所有受管进程已暂停，写操作已锁定，请先退出安全模式",
                self.safe.reason
            ))];
        }
        if self.phase.is_running() {
            if let Some(msg) = running_block_message(&cmd) {
                return vec![AppEvent::Error(msg)];
            }
        }
        if self.preparing_launch.is_some() {
            if let Some(msg) = preparing_block_message(&cmd) {
                return vec![AppEvent::Error(msg)];
            }
        }
        if matches!(cmd, AppCommand::UndoHistory) {
            return self.apply_history_step(true);
        }
        if matches!(cmd, AppCommand::RedoHistory) {
            return self.apply_history_step(false);
        }
        if let AppCommand::UndoHistoryEntry(id) = &cmd {
            return self.apply_history_step_by_id(*id, true);
        }
        if let AppCommand::RedoHistoryEntry(id) = &cmd {
            return self.apply_history_step_by_id(*id, false);
        }
        // 可撤回的编辑操作：执行前拍下配置与目录快照，成功后写入操作记录。
        let history_plan = self.history_plan(&cmd);
        let history_capture = history_plan.as_ref().map(|p| self.capture_history(p));
        let result = route_command!(self, cmd; agent, downloads, install, launch, mods, plugins, profiles, saves, settings);
        match result {
            Ok(mut events) => {
                if let (Some(plan), Some(capture)) = (history_plan, history_capture) {
                    if self.record_history(plan, capture) {
                        let mut replaced = false;
                        for event in events.iter_mut() {
                            if let AppEvent::StateUpdated(state) = event {
                                *state = self.state.clone();
                                replaced = true;
                            }
                        }
                        if !replaced {
                            events.push(AppEvent::StateUpdated(self.state.clone()));
                        }
                    }
                }
                events
            }
            Err(e) => vec![AppEvent::Error(e.0)],
        }
    }


}