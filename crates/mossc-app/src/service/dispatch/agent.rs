//! agent 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::LoadAgentChoices => Ok(vec![AppEvent::AgentChoices(
                crate::agent_discovery::discover_agent_choices(&self.manager_root),
            )]),
            AppCommand::ConnectAgent { id } => self.cmd_connect_agent(id),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}