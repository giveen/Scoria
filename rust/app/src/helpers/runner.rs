//! Real provider-agent helper runner. The app binds one Runner to a chat's
//! helper conversation at send time, with the provider and workspace of that
//! chat. Helper turns never receive helper tools, questions or plans.
use super::runtime::{Report, RunFuture, Runner, Session};
use crate::{
    agent::{self, AgentContext, AgentEvent},
    mcp::McpClient,
    permissions::{ModeHandle, store::Grants},
    providers::{CompletionOptions, ProviderConfig},
    skills::Skills,
};
use anyhow::{Result, bail};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

/// App-owned setup copied from the parent turn. A helper runs on the same
/// provider, model options, workspace and permission grants as its chat.
#[derive(Clone)]
pub struct Setup {
    pub chat: String,
    pub config: ProviderConfig,
    pub system: String,
    pub cwd: PathBuf,
    pub private_root: PathBuf,
    pub project: bool,
    pub permission_mode: ModeHandle,
    pub permission_grants: Option<Grants>,
    pub mcp: BTreeMap<String, Arc<McpClient>>,
    pub skills: Option<Arc<Skills>>,
    pub completion: CompletionOptions,
}

/// Runner used before the app binds a provider to a chat conversation.
pub fn unconfigured() -> Runner {
    Arc::new(|_session| {
        Box::pin(async {
            Err(anyhow::anyhow!(
                "No provider is bound to this chat's helpers yet."
            ))
        }) as RunFuture
    })
}

/// Build a helper runner for one chat binding.
pub fn runner(setup: Setup) -> Runner {
    Arc::new(move |session| {
        let setup = setup.clone();
        Box::pin(async move { run(setup, session).await })
    })
}

/// Run one helper turn through the same agent loop as the main chat.
///
/// Approval requests from a helper are refused: helpers work in the
/// background, so they cannot own the main window's permission prompt.
pub async fn run(setup: Setup, session: Session) -> Result<Report> {
    if setup.config.id == "antigravity" {
        bail!("Helpers are not available with Antigravity.");
    }
    tokio::task::spawn_blocking(move || -> Result<Report> {
        let initial = session.messages()?;
        let scope = AgentContext {
            plans: None,
            questions: None,
            quiet: true,
            rules: None,
            compaction: None,
            project: setup.project,
            cwd: setup.cwd.clone(),
            private_root: setup.private_root.clone(),
            permission_mode: setup.permission_mode.clone(),
            permission_grants: setup.permission_grants.clone(),
            mcp: setup.mcp.clone(),
            skills: setup.skills.clone(),
            routines: None,
            helpers: None,
        };
        let mut completion = setup.completion.clone();
        completion.session = format!("{}-helper-{}", setup.chat, session.id());
        completion.served_stale = None;
        completion.copilot_session = None;
        completion.antigravity_context = None;
        completion.antigravity_progress = None;
        let cancel: Arc<AtomicBool> = session.cancel.clone();
        let value = agent::run_with_options(
            &setup.config,
            &initial,
            &setup.system,
            &scope,
            &completion,
            |event| match event {
                AgentEvent::Checkpoint(messages) => {
                    let _ = session.checkpoint(messages);
                }
                AgentEvent::Approval { reply, .. } => {
                    let _ = reply.send(false);
                }
                AgentEvent::RulePrompt { .. } | AgentEvent::Rule { .. } | AgentEvent::Delta(_) => {}
            },
            &cancel,
        )?;
        Ok(Report {
            final_text: value["content"]
                .as_str()
                .map(str::to_owned)
                .filter(|text| !text.trim().is_empty()),
        })
    })
    .await
    .map_err(|error| anyhow::anyhow!("Helper worker failed: {error}"))?
}
