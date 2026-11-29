//! Launch profile templates (the adapters plan, Task B5; AP8: templates, not magic). Each is filled
//! with the documented variable names (AC §3) and a link to the doc; the user edits the values, and
//! nothing is probed or downloaded. **DeepSeek comes first** (the user's Q13).
//!
//! A template for an agent Kaava has no adapter for yet (Codex, Qwen Code, OpenCode) is listed with
//! `waits` naming it: it can be read, and its config text copied, but a tab can't be started with
//! it until that adapter lands. A template whose agent keeps its provider in a config file (Codex)
//! sets that agent's folder variable to [`Val::Folder`]: a folder **Kaava makes for this profile**,
//! on the user's click, after showing the exact text it will write there (the user's Q15,
//! [`make_folder`]). The agent's existing folder (`~/.codex`, `~/.claude`) is never written.

use std::path::{Path, PathBuf};

use kaava_ipc::profiles::{ProfileTemplate, TemplateConfig, TemplateVar};

/// A template variable's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Val {
    /// As documented, for the user to keep.
    Plain(&'static str),
    /// An example the user is expected to change (a region, a project, a model).
    Edit(&'static str),
    /// The user's key, from the key store.
    Secret,
    /// The folder Kaava makes for this profile ([`make_folder`]).
    Folder,
}

/// One template.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    /// `claude`, `codex`, `qwen`, `opencode`.
    pub agent: &'static str,
    pub doc: &'static str,
    pub set: &'static [(&'static str, Val)],
    pub unset: &'static [&'static str],
    pub notes: &'static str,
    /// The config file a [`Val::Folder`] holds: its name and exact text.
    pub config: Option<(&'static str, &'static str)>,
    /// The adapter it waits for (`None`: usable now).
    pub waits: Option<&'static str>,
    /// The sections of AC (`docs/research/2026-11-27-agent-clis-and-providers.md`) whose text names
    /// every variable it sets and removes (checked by a test).
    pub sections: &'static [&'static str],
}

use Val::{Edit, Folder, Plain, Secret};

const DEEPSEEK_CLAUDE: &str = "https://api-docs.deepseek.com/quick_start/agent_integrations/claude_code";

/// The DeepSeek Codex folder's `config.toml`: the provider as DeepSeek documents it, with the key
/// named by `env_key` (it comes from the profile) instead of written into the file.
const CODEX_DEEPSEEK_TOML: &str = r#"model = "deepseek-flash"
model_provider = "deepseek"

[model_providers.deepseek]
name = "DeepSeek"
base_url = "https://api.deepseek.com/"
wire_api = "responses"
env_key = "DEEPSEEK_API_KEY"
"#;

const CODEX_OPENROUTER_TOML: &str = r#"model = "openai/gpt-5.1-codex"
model_provider = "openrouter"

[model_providers.openrouter]
name = "OpenRouter"
base_url = "https://openrouter.ai/api/v1"
env_key = "OPENROUTER_API_KEY"
"#;

const CODEX_BEDROCK_TOML: &str = r#"model_provider = "amazon-bedrock"
"#;

const CODEX_OLLAMA_TOML: &str = r#"model = "gpt-oss:20b"
model_provider = "ollama"
"#;

const CODEX_LMSTUDIO_TOML: &str = r#"model_provider = "lmstudio"
"#;

/// Every template, DeepSeek first.
pub const TEMPLATES: &[Template] = &[
    Template {
        id: "claude-deepseek",
        name: "DeepSeek",
        agent: "claude",
        doc: DEEPSEEK_CLAUDE,
        set: &[
            ("ANTHROPIC_BASE_URL", Plain("https://api.deepseek.com/anthropic")),
            ("ANTHROPIC_AUTH_TOKEN", Secret),
            ("ANTHROPIC_MODEL", Edit("deepseek-v4-pro")),
            ("ANTHROPIC_DEFAULT_OPUS_MODEL", Edit("deepseek-v4-pro")),
            ("ANTHROPIC_DEFAULT_SONNET_MODEL", Edit("deepseek-flash")),
            ("ANTHROPIC_DEFAULT_HAIKU_MODEL", Edit("deepseek-flash")),
            ("CLAUDE_CODE_SUBAGENT_MODEL", Edit("deepseek-flash")),
        ],
        unset: &["ANTHROPIC_API_KEY"],
        notes: "Claude Code on DeepSeek's Anthropic-compatible endpoint, with your DeepSeek API key. deepseek-v4-pro leads (billed at DeepSeek's V4 Pro price); deepseek-flash runs the fast and background work. DeepSeek's own example uses deepseek-flash[1m] throughout. ANTHROPIC_API_KEY is removed so the DeepSeek key is the one sent.",
        config: None,
        waits: None,
        sections: &["3.8"],
    },
    Template {
        id: "claude-anthropic-api",
        name: "Anthropic API key",
        agent: "claude",
        doc: "https://code.claude.com/docs/en/authentication",
        set: &[("ANTHROPIC_API_KEY", Secret)],
        unset: &[],
        notes: "Moves Claude from your subscription to API billing: Claude asks once to approve the key.",
        config: None,
        waits: None,
        sections: &["3.1"],
    },
    Template {
        id: "claude-bedrock",
        name: "Amazon Bedrock",
        agent: "claude",
        doc: "https://code.claude.com/docs/en/amazon-bedrock",
        set: &[("CLAUDE_CODE_USE_BEDROCK", Plain("1")), ("AWS_REGION", Edit("us-east-1")), ("AWS_PROFILE", Edit("default"))],
        unset: &[],
        notes: "Credentials come from your AWS profile (or set AWS_BEARER_TOKEN_BEDROCK as a key instead). Pin models with inference-profile ids.",
        config: None,
        waits: None,
        sections: &["3.2"],
    },
    Template {
        id: "claude-vertex",
        name: "Google Vertex AI",
        agent: "claude",
        doc: "https://code.claude.com/docs/en/google-vertex-ai",
        set: &[("CLAUDE_CODE_USE_VERTEX", Plain("1")), ("CLOUD_ML_REGION", Edit("us-east5")), ("ANTHROPIC_VERTEX_PROJECT_ID", Edit("your-project-id"))],
        unset: &[],
        notes: "Credentials come from Application Default Credentials (gcloud auth application-default login).",
        config: None,
        waits: None,
        sections: &["3.3"],
    },
    Template {
        id: "claude-foundry",
        name: "Microsoft Foundry",
        agent: "claude",
        doc: "https://code.claude.com/docs/en/microsoft-foundry",
        set: &[("CLAUDE_CODE_USE_FOUNDRY", Plain("1")), ("ANTHROPIC_FOUNDRY_RESOURCE", Edit("your-resource")), ("ANTHROPIC_FOUNDRY_API_KEY", Secret)],
        unset: &[],
        notes: "The resource is its name, never a URL. Model variables must be deployment names.",
        config: None,
        waits: None,
        sections: &["3.4"],
    },
    Template {
        id: "claude-openrouter",
        name: "OpenRouter",
        agent: "claude",
        doc: "https://openrouter.ai/docs/guides/guides/claude-code-integration",
        set: &[("ANTHROPIC_BASE_URL", Plain("https://openrouter.ai/api")), ("ANTHROPIC_AUTH_TOKEN", Secret)],
        unset: &["ANTHROPIC_API_KEY"],
        notes: "No /v1 on the URL. OpenRouter's doc sets ANTHROPIC_API_KEY empty; this profile removes it instead (the token wins either way). Only Anthropic upstreams are guaranteed.",
        config: None,
        waits: None,
        sections: &["3.5"],
    },
    Template {
        id: "claude-ollama",
        name: "Local · Ollama",
        agent: "claude",
        doc: "https://docs.ollama.com/integrations/claude-code",
        set: &[("ANTHROPIC_BASE_URL", Plain("http://localhost:11434")), ("ANTHROPIC_AUTH_TOKEN", Plain("ollama")), ("ANTHROPIC_MODEL", Edit("qwen3-coder"))],
        unset: &["ANTHROPIC_API_KEY"],
        notes: "A tool-capable model with 64k+ context. No key: Ollama takes any token.",
        config: None,
        waits: None,
        sections: &["3.6"],
    },
    Template {
        id: "claude-lmstudio",
        name: "Local · LM Studio",
        agent: "claude",
        doc: "https://lmstudio.ai/docs/integrations/claude-code",
        set: &[("ANTHROPIC_BASE_URL", Plain("http://localhost:1234")), ("ANTHROPIC_AUTH_TOKEN", Plain("lmstudio")), ("CLAUDE_CODE_ATTRIBUTION_HEADER", Plain("0"))],
        unset: &["ANTHROPIC_API_KEY"],
        notes: "LM Studio 0.4.1 or later. With Require Authentication on, set the token as a key instead.",
        config: None,
        waits: None,
        sections: &["3.6"],
    },
    Template {
        id: "codex-deepseek",
        name: "Codex · DeepSeek",
        agent: "codex",
        doc: "https://api-docs.deepseek.com/quick_start/agent_integrations/codex",
        set: &[("CODEX_HOME", Folder), ("DEEPSEEK_API_KEY", Secret)],
        unset: &[],
        notes: "Codex reads its provider from config only, so this profile has a Codex folder of its own, with the config.toml shown (Copy, or Make the folder). Its own sign-in and history. The key is named there by env_key, never written into it.",
        config: Some(("config.toml", CODEX_DEEPSEEK_TOML)),
        waits: Some("Codex CLI"),
        sections: &["3.8", "2.1"],
    },
    Template {
        id: "codex-openrouter",
        name: "Codex · OpenRouter",
        agent: "codex",
        doc: "https://openrouter.ai/docs/cookbook/coding-agents/codex-cli.md",
        set: &[("CODEX_HOME", Folder), ("OPENROUTER_API_KEY", Secret)],
        unset: &[],
        notes: "A Codex folder of its own with the provider in config.toml; the key from this profile.",
        config: Some(("config.toml", CODEX_OPENROUTER_TOML)),
        waits: Some("Codex CLI"),
        sections: &["3.5", "2.1"],
    },
    Template {
        id: "codex-bedrock",
        name: "Codex · Amazon Bedrock",
        agent: "codex",
        doc: "https://developers.openai.com/codex/config-reference",
        set: &[("CODEX_HOME", Folder), ("AWS_PROFILE", Edit("default")), ("AWS_REGION", Edit("us-east-1"))],
        unset: &[],
        notes: "Credentials from your AWS profile.",
        config: Some(("config.toml", CODEX_BEDROCK_TOML)),
        waits: Some("Codex CLI"),
        sections: &["3.2", "2.1"],
    },
    Template {
        id: "codex-ollama",
        name: "Codex · Local · Ollama",
        agent: "codex",
        doc: "https://docs.ollama.com/integrations/codex",
        set: &[("CODEX_HOME", Folder)],
        unset: &[],
        notes: "Ollama on its default port. Kaava never runs `ollama launch codex --config`, which writes your own Codex folder.",
        config: Some(("config.toml", CODEX_OLLAMA_TOML)),
        waits: Some("Codex CLI"),
        sections: &["2.1"],
    },
    Template {
        id: "codex-lmstudio",
        name: "Codex · Local · LM Studio",
        agent: "codex",
        doc: "https://lmstudio.ai/docs/integrations/codex",
        set: &[("CODEX_HOME", Folder)],
        unset: &[],
        notes: "LM Studio's server on its default port.",
        config: Some(("config.toml", CODEX_LMSTUDIO_TOML)),
        waits: Some("Codex CLI"),
        sections: &["2.1"],
    },
    Template {
        id: "qwen-deepseek",
        name: "Qwen Code · DeepSeek",
        agent: "qwen",
        doc: "https://qwenlm.github.io/qwen-code-docs/en/users/configuration/model-providers/",
        set: &[("OPENAI_BASE_URL", Plain("https://api.deepseek.com")), ("OPENAI_API_KEY", Secret), ("OPENAI_MODEL", Edit("deepseek-flash"))],
        unset: &[],
        notes: "DeepSeek's OpenAI-compatible endpoint (https://api-docs.deepseek.com/).",
        config: None,
        waits: Some("Qwen Code"),
        sections: &["2.3", "3.8"],
    },
    Template {
        id: "opencode-deepseek",
        name: "OpenCode · DeepSeek",
        agent: "opencode",
        doc: "https://api-docs.deepseek.com/quick_start/agent_integrations/opencode",
        set: &[
            ("OPENCODE_CONFIG_CONTENT", Plain(r#"{"model":"deepseek/deepseek-flash","provider":{"deepseek":{"options":{"apiKey":"{env:DEEPSEEK_API_KEY}"}}}}"#)),
            ("DEEPSEEK_API_KEY", Secret),
        ],
        unset: &[],
        notes: "OpenCode's built-in DeepSeek provider, configured from the environment only (OPENCODE_CONFIG_CONTENT), its key from this profile. DeepSeek's page uses /connect instead.",
        config: None,
        waits: Some("OpenCode"),
        sections: &["2.6", "3.8"],
    },
];

/// The templates as the wire sends them.
pub fn wire() -> Vec<ProfileTemplate> {
    TEMPLATES
        .iter()
        .map(|t| ProfileTemplate {
            id: t.id.into(),
            name: t.name.into(),
            agent: t.agent.into(),
            doc: t.doc.into(),
            set: t
                .set
                .iter()
                .map(|(name, v)| {
                    let (value, edit, secret, folder) = match *v {
                        Plain(s) => (Some(s.to_owned()), false, false, false),
                        Edit(s) => (Some(s.to_owned()), true, false, false),
                        Secret => (None, false, true, false),
                        Folder => (None, false, false, true),
                    };
                    TemplateVar { name: (*name).into(), value, edit, secret, folder }
                })
                .collect(),
            unset: t.unset.iter().map(|s| (*s).into()).collect(),
            notes: t.notes.into(),
            config: t.config.map(|(file, text)| TemplateConfig { file: file.into(), text: text.into() }),
            waits: t.waits.map(Into::into),
        })
        .collect()
}

/// The template `id`.
pub fn find(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// The folder Kaava keeps for profile `profile_id` (the user's Q15): `<state>\profiles\<id>`.
pub fn folder_of(state_dir: &Path, profile_id: &str) -> Option<PathBuf> {
    // A profile id is a UUID this supervisor made: nothing else names a folder.
    let ok = profile_id.len() == 36 && profile_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    ok.then(|| state_dir.join("profiles").join(profile_id))
}

/// Makes profile `profile_id`'s own folder under the state folder and writes template `t`'s config
/// there, exactly the text the user was shown (the user's Q15: on their click, after they saw it).
/// Nothing else is written, and nowhere else: never the agent's existing folder. A folder that
/// already holds that file with other text is left as it is (the user may have edited it), and
/// refused. Its path.
pub fn make_folder(state_dir: &Path, profile_id: &str, t: &Template) -> Result<PathBuf, String> {
    let (file, text) = t.config.ok_or_else(|| format!("{} has no config to write", t.name))?;
    let dir = folder_of(state_dir, profile_id).ok_or_else(|| "not a profile of this Kaava".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let path = dir.join(file);
    match std::fs::read(&path) {
        Ok(old) if old == text.as_bytes() => return Ok(dir),
        Ok(_) => return Err(format!("{} already holds a {file} of its own: it is left as it is", dir.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    }
    let tmp = dir.join(format!("{file}.kaava-tmp"));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AC: &str = include_str!("../../../docs/research/2026-11-27-agent-clis-and-providers.md");

    /// AC's section `n` (`### n …` to the next heading of its level or above).
    fn section(n: &str) -> &'static str {
        let head = format!("\n### {n} ");
        let start = AC.find(&head).unwrap_or_else(|| panic!("AC has no section {n}"));
        let rest = &AC[start + head.len()..];
        let end = [rest.find("\n### "), rest.find("\n## ")].into_iter().flatten().min().unwrap_or(rest.len());
        &rest[..end]
    }

    #[test]
    fn every_templates_names_are_in_its_ac_sections() {
        let mut missing = Vec::new();
        for t in TEMPLATES {
            let text: String = t.sections.iter().map(|s| section(s)).collect();
            for name in t.set.iter().map(|(n, _)| *n).chain(t.unset.iter().copied()) {
                if !text.contains(&format!("`{name}")) {
                    missing.push(format!("{}: {name} not in AC §{:?}", t.id, t.sections));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn deepseek_is_first_and_exactly_as_documented() {
        let t = &TEMPLATES[0];
        assert_eq!((t.id, t.agent, t.waits), ("claude-deepseek", "claude", None));
        assert_eq!(t.set[0], ("ANTHROPIC_BASE_URL", Plain("https://api.deepseek.com/anthropic")));
        assert!(!t.set.iter().any(|(_, v)| matches!(v, Plain(u) if u.ends_with("/v1"))), "no /v1 on the Anthropic endpoint");
        assert_eq!(t.set[1], ("ANTHROPIC_AUTH_TOKEN", Secret));
        assert_eq!(t.set[2], ("ANTHROPIC_MODEL", Edit("deepseek-v4-pro")));
        assert!(section("3.8").contains("`deepseek-v4-pro`") && section("3.8").contains("`deepseek-flash`"), "the model ids as AC recorded them");
        assert!(t.doc.starts_with("https://api-docs.deepseek.com/") && section("3.8").contains(t.doc));
        // The DeepSeek presets for the other CLIs come right after their own CLI's first slot.
        let ids: Vec<_> = TEMPLATES.iter().map(|t| t.id).collect();
        for (agent, first) in [("codex", "codex-deepseek"), ("qwen", "qwen-deepseek"), ("opencode", "opencode-deepseek")] {
            assert_eq!(TEMPLATES.iter().find(|t| t.agent == agent).map(|t| t.id), Some(first), "{ids:?}");
        }
    }

    #[test]
    fn every_template_is_a_profile_validation_accepts() {
        for t in TEMPLATES {
            let set = t
                .set
                .iter()
                .map(|(n, v)| match v {
                    Secret => kaava_ipc::ProfileVar::secret(n, 1),
                    Folder => kaava_ipc::ProfileVar::plain(n, r"C:\Kaava\profiles\x"),
                    Plain(s) | Edit(s) => kaava_ipc::ProfileVar::plain(n, s),
                })
                .collect();
            let p = kaava_ipc::Profile { id: String::new(), name: t.name.into(), agent: t.agent.into(), set, unset: t.unset.iter().map(|s| s.to_string()).collect(), used_by: 0, overridden: vec![], shell: None };
            assert_eq!(crate::environment::validate(&p, &|_| true), Ok(()), "{}", t.id);
            assert_eq!(t.config.is_some(), t.set.iter().any(|(_, v)| *v == Folder), "{}: a folder needs its config, and only one", t.id);
            assert_eq!(t.waits.is_none(), t.agent == "claude", "{}: only Claude Code has an adapter today", t.id);
        }
        let mut ids: Vec<_> = TEMPLATES.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), TEMPLATES.len(), "an id twice");
    }

    #[test]
    fn the_wire_says_which_value_is_a_key_an_example_or_a_folder() {
        let w = wire();
        assert_eq!(w.len(), TEMPLATES.len());
        let ds = &w[0];
        let var = |t: &ProfileTemplate, n: &str| t.set.iter().find(|v| v.name == n).cloned().unwrap();
        assert_eq!(var(ds, "ANTHROPIC_AUTH_TOKEN"), TemplateVar { name: "ANTHROPIC_AUTH_TOKEN".into(), value: None, edit: false, secret: true, folder: false });
        assert_eq!(var(ds, "ANTHROPIC_MODEL"), TemplateVar { name: "ANTHROPIC_MODEL".into(), value: Some("deepseek-v4-pro".into()), edit: true, secret: false, folder: false });
        assert!(!var(ds, "ANTHROPIC_BASE_URL").edit, "the documented URL is not an example");
        let codex = w.iter().find(|t| t.id == "codex-deepseek").unwrap();
        assert_eq!(var(codex, "CODEX_HOME"), TemplateVar { name: "CODEX_HOME".into(), value: None, edit: false, secret: false, folder: true });
        assert_eq!(codex.config.as_ref().map(|c| (c.file.as_str(), c.text.as_str())), Some(("config.toml", CODEX_DEEPSEEK_TOML)));
        assert_eq!((codex.waits.as_deref(), ds.waits.as_deref()), (Some("Codex CLI"), None));
    }

    #[test]
    fn no_template_writes_a_key_into_a_file() {
        for t in TEMPLATES {
            if let Some((_, text)) = t.config {
                assert!(!text.contains("bearer_token") && !text.contains("api_key ="), "{}", t.id);
            }
        }
        assert!(CODEX_DEEPSEEK_TOML.contains(r#"env_key = "DEEPSEEK_API_KEY""#));
    }

    #[test]
    fn the_profile_folder_is_kaavas_own_and_written_exactly_once() {
        let state = tempfile::tempdir().unwrap();
        let id = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
        let t = find("codex-deepseek").unwrap();
        let dir = make_folder(state.path(), id, t).unwrap();
        assert_eq!(dir, state.path().join("profiles").join(id));
        assert_eq!(std::fs::read_to_string(dir.join("config.toml")).unwrap(), CODEX_DEEPSEEK_TOML, "exactly the text shown");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing else is written");
        assert_eq!(make_folder(state.path(), id, t), Ok(dir.clone()), "again: the same text, nothing changed");
        std::fs::write(dir.join("config.toml"), "the user's own edit").unwrap();
        assert!(make_folder(state.path(), id, t).is_err(), "an edited file is never overwritten");
        assert_eq!(std::fs::read_to_string(dir.join("config.toml")).unwrap(), "the user's own edit");
        for bad in [r"..\..\x", "", r"C:\Users\someone\.codex", "0b6f2c1e-8d1a-4c3e-9f00-1234567890a/"] {
            assert!(make_folder(state.path(), bad, t).is_err(), "{bad:?} named a folder");
        }
        assert!(make_folder(state.path(), id, find("claude-deepseek").unwrap()).is_err(), "no config: nothing to write");
    }
}
