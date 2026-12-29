//! ACP agents: one adapter for any Agent Client Protocol agent the user has installed (the ACP plan,
//! `docs/plans/2026-11-29-acp-adapter.md`; the research, `docs/research/2026-11-29-acp.md`). Its
//! tabs are Kaava-drawn conversations, not terminals: its status, its review's checks and the radar's
//! edits come from the protocol's structured events, never from a screen.
//!
//! - [`rpc`]: newline JSON-RPC 2.0 over the agent's pipes (the line cap, ids never reused,
//!   `-32601` for anything Kaava doesn't advertise);
//! - [`client`]: what Kaava sends (v1 only; **no file system, no terminal**; no MCP servers);
//! - [`known`]: the built-in agent table (pinned at release), resolve on PATH (npm shims seen
//!   through to `node`), the custom command's checks;
//! - [`launch`]: **the only builder of ACP arguments**;
//! - [`process`]: three pipes, `CREATE_NO_WINDOW`, a job object;
//! - [`session`]: one session's state machine, its event ring, its held prompts;
//! - [`events`]: `session/update` into Kaava's events and the neutral facts;
//! - [`answer`]: **the only sender of a permission request's outcome**;
//! - [`hub`]: every ACP session, its watchers, `state.db`'s rows, the surfaces it feeds.
//!
//! **Claude and Codex are never offered over ACP.** The ACP adapter is not in
//! [`crate::agents::ADAPTERS`] (the terminal tabs' registry): `spawn_agent` never starts one, and
//! no ACP code runs, no thread exists, until the user starts an ACP agent (AX12).

pub mod answer;
pub mod client;
pub mod events;
pub mod hub;
pub mod known;
pub mod launch;
pub mod process;
pub mod rpc;
pub mod session;

use std::path::{Path, PathBuf};

use kaava_ipc::Program;

use crate::{
    agents::{Adapter, Caps, Launch, LeadWords, Phase, ResumeChecked, ResumeCtx, ResumeMode, ResumeRefused, UsageKind, WatchSet, link, tail::RecordParser},
    environment::EnvVars,
    signals::Facts,
};

/// A folder as Windows compares it (as Codex's `fold_dir`).
pub fn fold(p: &str) -> String {
    crate::agents::codex::fold_dir(p)
}

/// One known ACP agent as the seam's [`Adapter`] (the ACP plan, §2.2). Its phase is the session's
/// (AX5), never a screen's: [`Adapter::phase`] says nothing.
pub struct Acp(pub &'static known::Known);

/// Every known ACP agent's adapter, in the table's order.
pub static ACP_ADAPTERS: [Acp; 7] = [Acp(&known::KNOWN[0]), Acp(&known::KNOWN[1]), Acp(&known::KNOWN[2]), Acp(&known::KNOWN[3]), Acp(&known::KNOWN[4]), Acp(&known::KNOWN[5]), Acp(&known::KNOWN[6])];

/// The ACP adapter of wire id `id`.
pub fn adapter(id: &str) -> Option<&'static Acp> {
    ACP_ADAPTERS.iter().find(|a| a.0.id == id)
}

/// What every ACP agent can do in Kaava (§2.2's table).
pub const CAPS: Caps = Caps {
    link: true,
    transcript: true,
    children: false,
    edits: true,
    shell_calls: true,
    resume: true,
    fork: false,
    isolate: false,
    composer: true,
    usage: UsageKind::None,
    lead: LeadWords::InOrder,
};

impl Adapter for Acp {
    fn id(&self) -> &'static str {
        self.0.id
    }

    fn label(&self) -> &'static str {
        self.0.label
    }

    fn program(&self) -> Program {
        Program::Shell
    }

    fn caps(&self) -> Caps {
        CAPS
    }

    /// The agent's program and `[…its lead, …its ACP arguments]`, built by [`launch`] alone.
    fn resolve(&self, env: &EnvVars) -> Result<Launch, String> {
        let r = known::resolve(self.0, env)?;
        let acp = launch::acp_args(self.0.key).ok_or_else(|| format!("no ACP arguments for {}", self.0.label))?;
        Ok(Launch { exe: r.exe, args: launch::argv(r.lead, acp), warning: None })
    }

    fn home(&self, _env: Option<&EnvVars>) -> Option<PathBuf> {
        None
    }

    fn phase(&self, _facts: &Facts) -> Option<Phase> {
        None
    }

    fn transcript(&self, _home: &Path, _conv: &str, _cwd: Option<&str>) -> Option<PathBuf> {
        None
    }

    fn records(&self, _conv: &str) -> Option<Box<dyn RecordParser>> {
        None
    }

    fn linker(&self, _report: link::Report, _at_prompt: link::AtPrompt) -> Option<Box<dyn link::Linker>> {
        None
    }

    fn watch_set(&self, _home: &Path, _conv: &str, _transcript: &Path) -> WatchSet {
        WatchSet { folder: None, children: None }
    }

    /// None: resume is a protocol call by id (`session/load` or `session/resume`), never argv.
    fn resume_args(&self, _mode: ResumeMode, _conv: &str) -> Option<Vec<String>> {
        None
    }

    fn resume_check(&self, _home: &Path, _conv: Option<&str>, _ctx: &ResumeCtx<'_>) -> Result<ResumeChecked, ResumeRefused> {
        Err(ResumeRefused::NotLinked)
    }

    /// None (AP12): Kaava makes no worktree for an ACP agent.
    fn isolate_args(&self, _name: &str) -> Option<Vec<String>> {
        None
    }
}

/// The wire's `agents` rows for the ACP agents (only to a client that reads them): the adapter's
/// caps, and whether its program is found now (file checks only).
pub fn wire_rows(env: Option<&EnvVars>) -> Vec<kaava_ipc::AgentInfo> {
    ACP_ADAPTERS
        .iter()
        .map(|a| {
            let found = env.and_then(|e| known::resolve(a.0, e).ok()).map_or(kaava_ipc::acp::AcpFound::None, |r| r.found);
            kaava_ipc::AgentInfo {
                id: a.0.id.into(),
                label: a.0.label.into(),
                caps: kaava_ipc::AgentCaps { link: CAPS.link, transcript: CAPS.transcript, children: CAPS.children, composer: CAPS.composer, isolate: CAPS.isolate, resume: CAPS.resume, fork: CAPS.fork, review: false, task: false },
                installed: found != kaava_ipc::acp::AcpFound::None,
                kind: Some(kaava_ipc::acp::AgentKind::Acp),
                found: Some(found),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_acp_adapters_are_not_terminal_adapters_and_build_no_resume_or_isolation() {
        for a in &ACP_ADAPTERS {
            assert!(crate::agents::adapter(a.id()).is_none(), "{} is not spawned as a terminal tab", a.id());
            assert_eq!(a.resume_args(ResumeMode::Resume, "x"), None);
            assert_eq!(a.isolate_args("x"), None);
            assert_eq!(a.phase(&Facts { title: Some("\u{280b} x".into()), cursor_hidden: true, progress: None, agent: None }), None, "never a screen's phase");
        }
        assert_eq!(ACP_ADAPTERS.len(), known::KNOWN.len());
    }

    #[test]
    fn resolve_is_the_program_then_its_acp_arguments() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("opencode.exe"), b"").unwrap();
        let env: EnvVars = vec![("PATH".into(), dir.path().as_os_str().to_owned())];
        let l = adapter("acp:opencode").unwrap().resolve(&env).unwrap();
        assert_eq!((l.exe, l.args), (dir.path().join("opencode.exe"), vec!["acp".to_owned()]));
        assert!(adapter("acp:gemini").unwrap().resolve(&env).is_err());
        let rows = wire_rows(Some(&env));
        let oc = rows.iter().find(|r| r.id == "acp:opencode").unwrap();
        assert!(oc.installed && oc.found == Some(kaava_ipc::acp::AcpFound::Path));
        assert_eq!(rows.iter().find(|r| r.id == "acp:gemini").unwrap().found, Some(kaava_ipc::acp::AcpFound::None));
    }
}
