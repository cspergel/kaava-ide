//! The parity guard (Phase 1 plan, Task 11, E14), over the supervisor's own source: `--resume`
//! and `--fork-session` are built in `agents/claude/resume.rs` only (Grok has flags of the same names: in its
//! folder they are held by `parity_agents.rs`, which names the one module that builds each), `--worktree` (an isolated
//! session's) in `agents/claude/worktree.rs` only, and `--continue` and
//! `--session-id` are in no code at all (comments may name them). A Claude tab otherwise runs
//! with no argument and the user's own environment (`claude_link_e2e.rs` checks the argv and the
//! environment's hash live). And git is run from `git.rs` only (Task 12).
use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The code of a source file: its lines without comments, and without its `#[cfg(test)] mod`.
/// A `#[cfg(test)]` on anything else is code all the same: a test-only helper fn or field higher
/// up (session.rs has some) must not hide the rest of the file.
fn code(text: &str) -> Vec<String> {
    let body = text.split("#[cfg(test)]\nmod ").next().unwrap_or(text);
    body.lines().map(|l| l.split("//").next().unwrap_or("").to_owned()).collect()
}

#[test]
fn resume_flags_are_built_in_one_place_and_continue_nowhere() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 20, "the walk found {} files", files.len());
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let groks = rel.starts_with("agents/grok/");
        for (n, line) in code(&std::fs::read_to_string(f).unwrap()).iter().enumerate() {
            for flag in ["--resume", "--fork-session"] {
                if line.contains(flag) && !groks && rel != "agents/claude/resume.rs" {
                    found.push(format!("{rel}:{}: {flag}", n + 1));
                }
            }
            // The one flag an isolated session adds (the user's own "New isolated session").
            if line.contains("--worktree") && rel != "agents/claude/worktree.rs" {
                found.push(format!("{rel}:{}: --worktree", n + 1));
            }
            for flag in ["--continue", "--session-id"] {
                if line.contains(flag) && !groks {
                    found.push(format!("{rel}:{}: {flag}", n + 1));
                }
            }
            // Task 12: git runs only from git.rs, read-only.
            if rel != "git.rs" && (line.contains("Command::new(\"git") || line.contains("git.exe")) {
                found.push(format!("{rel}:{}: a git process outside git.rs", n + 1));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    let resume = std::fs::read_to_string(src.join("agents/claude/resume.rs")).unwrap();
    assert!(code(&resume).iter().any(|l| l.contains("--fork-session")), "the guard looks at nothing");
    let worktree = std::fs::read_to_string(src.join("agents/claude/worktree.rs")).unwrap();
    assert!(code(&worktree).iter().any(|l| l.contains("\"--worktree\"")), "the guard looks at nothing");
    let git = std::fs::read_to_string(src.join("git.rs")).unwrap();
    assert!(code(&git).iter().any(|l| l.contains("Command::new(\"git")), "the guard looks at nothing");
}

/// The function `name`'s code in `text` (from its `fn` line to the next item at the left margin).
fn body_of(text: &str, name: &str) -> String {
    let lines = code(text);
    let start = lines.iter().position(|l| l.contains(&format!("fn {name}("))).unwrap_or_else(|| panic!("no fn {name}"));
    let end = lines[start + 1..].iter().position(|l| l.starts_with('}')).map_or(lines.len(), |e| start + 2 + e);
    lines[start..end].join("\n")
}

/// A launch profile changes the environment only (the adapters plan, AP5, P2): the profiled spec
/// resolves its program from the user's own environment before the profile is applied, and no
/// profile code builds an argument. `profiles_e2e.rs` checks a profiled tab's argv live (`[claude]`).
#[test]
fn a_profile_changes_the_environment_only() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let programs = std::fs::read_to_string(src.join("programs.rs")).unwrap();
    for f in ["spawn_spec_profiled", "resume_spec_profiled"] {
        let body = body_of(&programs, f);
        assert!(body.contains("environment::") || body.contains("spawn_spec_profiled("), "{f} looks at nothing: {body}");
        if f == "spawn_spec_profiled" {
            let (user, apply) = (body.find("user_spawn_spec(").expect("the user's own spec"), body.find("environment::apply(").expect("the merge"));
            assert!(user < apply, "the program must be resolved before the profile is applied");
            assert!(!body.contains("args"), "a profile built an argument:\n{body}");
        }
    }
    for file in ["environment.rs", "profiles.rs", "profiles_templates.rs", "state/profiles.rs", "state/secrets.rs", "project_model.rs", "state/project_models.rs"] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        for (n, line) in code(&text).iter().enumerate() {
            assert!(!line.contains(".args") && !line.contains("\"--"), "{file}:{}: profile code touches arguments: {line}", n + 1);
        }
    }
    // The test above reads the real code (a mutant there must show up).
    assert!(body_of("pub fn spawn_spec_profiled(\n    a,\n) {\n    spec.args.push(x);\n}\n", "spawn_spec_profiled").contains("args"));
}

/// The one Claude settings write ("Decided 2026-11-27 (the user): per-project model and effort;
/// Kaava may change a project's `.claude/settings.local.json` only with approval of the exact diff;
/// never global settings"), over the source:
/// - `write_approved` is called from one place, `project_model::write`, which takes the plan the
///   preview held under the token the client sent, and only then writes; `project_model::write` is
///   reached only from the `claude_setting_write` arm, and from `agent_files::write` with the token
///   its own approved preview held for the lead's effort ("Decided 2026-11-28");
/// - the file it writes is the constant `settings.local.json`, under the project's `.claude`; no code
///   names `settings.json` to write, and no other code names `settings.local.json`;
/// - Kaava types no `/model` or `/effort`, and no model or effort flag is built anywhere, but two: the
///   model the user picked for a new tab (`spawn_agent`'s `model`), in the adapters of Claude and Grok; and
///   the missions' own title call (`mission_title.rs`, "Decided 2026-12-15": named by Claude
///   Haiku), a separate `claude -p` of Kaava's, never the user's session, which names `--model`
///   with its constant `MODEL` (`haiku`) and nothing else.
///
/// `project_model_e2e.rs` checks it live: no write without the token, a committed and a global file
/// refused, unchanged.
#[test]
fn the_only_claude_settings_write_is_the_approved_one() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut calls = Vec::new();
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        for (n, line) in code(&text).iter().enumerate() {
            if line.contains("write_approved(") && !line.contains("fn write_approved(") {
                calls.push(format!("{rel}:{}", n + 1));
            }
            if line.contains("project_model::write(") {
                calls.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
            if line.contains("settings.local.json") && rel != "agents/claude/local_settings.rs" {
                found.push(format!("{rel}:{}: names settings.local.json", n + 1));
            }
            for typed in ["\"/model", "\"/effort", "\"--model", "\"--effort"] {
                // The title call's own model, its constant only (its args and their test).
                let title_call = rel == "mission_title.rs" && typed == "\"--model" && (line.contains("\"--model\", MODEL,") || line.contains("at(\"--model\"), Some(\"haiku\")"));
                let picked = ["agents/claude/adapter.rs", "agents/grok/adapter.rs"].contains(&rel.as_str()) && line.trim() == "Some(vec![\"--model\".into(), model.into()])";
                if line.contains(typed) && !title_call && !picked {
                    found.push(format!("{rel}:{}: {typed}", n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    assert_eq!(calls.len(), 3, "{calls:#?}");
    assert!(calls.iter().any(|c| c.starts_with("project_model.rs:")), "{calls:#?}");
    assert!(calls.iter().any(|c| c.starts_with("server.rs:") && c.contains("ClientMsg::ClaudeSettingWrite { token }")), "{calls:#?}");
    assert!(calls.iter().any(|c| c.starts_with("agent_files.rs:")), "{calls:#?}");
    // There: only after the agent files' own token was taken, the texts checked and the files written.
    let af = std::fs::read_to_string(src.join("agent_files.rs")).unwrap();
    let body = body_of(&af, "write");
    let at = |needle: &str| body.find(needle).unwrap_or_else(|| panic!("{needle}:\n{body}"));
    assert!(at("p.token == token") < at("matches(&p.plan, sent)") && at("matches(&p.plan, sent)") < at("write_files_approved(&p.plan") && at("write_files_approved(&p.plan") < at("project_model::write(store, t)"), "{body}");
    // In `write`: the token's plan is taken (and so spent) before the write, and the write is of it.
    let pm = std::fs::read_to_string(src.join("project_model.rs")).unwrap();
    let body = body_of(&pm, "write");
    let (take, write) = (body.find("p.token == token").expect("the token's plan"), body.find("write_approved(&p.plan").expect("the plan's write"));
    assert!(take < write, "the write must come after the token is checked:\n{body}");
    assert!(body.find("expires_at").is_some_and(|e| e < write), "an expired token must not write:\n{body}");
    // The file: a constant, in the project's `.claude`; `settings.json` named nowhere in the code.
    let ls = std::fs::read_to_string(src.join("agents/claude/local_settings.rs")).unwrap();
    let ls_code = code(&ls).join("\n");
    assert!(ls_code.contains("pub const FILE: &str = \"settings.local.json\";"));
    assert!(!ls_code.contains("\"settings.json\""), "the write module names settings.json");
    assert!(body_of(&ls, "locate").contains("project.join(\".claude\")"), "the file is under the project's .claude");
    // The guard reads the real code: a mutant there shows up.
    let mutant = body_of("pub fn write(\n    a,\n) {\n    write_approved(&p.plan);\n    p.token == token;\n}\npub fn other() {}\n", "write");
    assert!(mutant.find("p.token == token") > mutant.find("write_approved(&p.plan"), "the ordering check reads the body as written");
    assert!(!mutant.contains("fn other"), "and only that function's body");
}

#[test]
fn the_scan_sees_code_and_skips_comments_and_tests() {
    let lines = code("let a = \"--continue\"; // --session-id\n/// --resume\n#[cfg(test)]\nfn helper() { \"--continue\" }\n#[cfg(test)]\nmod t { \"--fork-session\" }");
    assert_eq!(lines.iter().filter(|l| l.contains("--continue")).count(), 2, "a test-only function before the tests module is still read");
    assert!(!lines.iter().any(|l| l.contains("--session-id") || l.contains("--resume") || l.contains("--fork-session")));
    // A test-only helper above the code does not end the scan.
    let lines = code("#[cfg(test)]\nfn helper() {}\nlet b = \"--worktree\";\n#[cfg(test)]\nmod tests {}");
    assert!(lines.iter().any(|l| l.contains("--worktree")), "{lines:?}");
}

/// The team's subagent files ("Decided 2026-11-28 (the user): Kaava may write subagent definition
/// files into the project's `.claude/agents/kaava/` folder only after the user approves the exact
/// file contents"), over the source:
/// - `write_files_approved` is called from one place, `agent_files::write`, after the token's plan
///   is taken and the texts the client sent back are checked to be exactly the plan's; that is
///   reached only from the `agent_files_write` arm;
/// - the folder is the project's `.claude\agents\kaava` (a constant), and nothing builds an
///   `--agents` flag: `claude` still starts exactly as typed.
#[test]
fn the_only_agent_files_write_is_the_approved_one() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut calls = Vec::new();
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        for (n, line) in code(&text).iter().enumerate() {
            if line.contains("write_files_approved(") && !line.contains("fn write_files_approved(") {
                calls.push(format!("{rel}:{}", n + 1));
            }
            if line.contains("agent_files::write(") {
                calls.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
            // Claude's `--agents` flag, exactly (the echo bench's own `--agents` option, in `bin/`, is not Claude's).
            if line.contains("\"--agents\"") && !rel.starts_with("bin/") {
                found.push(format!("{rel}:{}: --agents", n + 1));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    // Two calls in `agent_files::write`: the project's files, and (the E2E fixes, 2026-11-28) the
    // same files in the team's lead's own worktree, inside the first's all-or-nothing write.
    assert_eq!(calls.len(), 3, "{calls:#?}");
    assert_eq!(calls.iter().filter(|c| c.starts_with("agent_files.rs:")).count(), 2, "{calls:#?}");
    assert!(calls.iter().any(|c| c.starts_with("server.rs:") && c.contains("ClientMsg::AgentFilesWrite { token, files")), "{calls:#?}");
    let af = std::fs::read_to_string(src.join("agent_files.rs")).unwrap();
    let body = body_of(&af, "write");
    let (take, check, write) = (body.find("p.token == token").expect("the token's plan"), body.find("matches(&p.plan, sent)").expect("the texts checked"), body.find("write_files_approved(&p.plan").expect("the plan's write"));
    assert!(take < check && check < write, "the write must come after the token and the texts are checked:\n{body}");
    let (mirror_check, mirror_write) = (body.find("matches(m, mirror_sent)").expect("the mirror's texts checked"), body.find("write_files_approved(m,").expect("the mirror's write"));
    assert!(take < mirror_check && mirror_check < write && write < mirror_write, "the mirror is written only inside the checked, approved write:\n{body}");
    assert!(body.find("expires_at").is_some_and(|e| e < write), "an expired token must not write:\n{body}");
    let pure = std::fs::read_to_string(src.join("agents/claude/agent_files.rs")).unwrap();
    let locate = body_of(&pure, "locate");
    assert!(locate.contains("project.join(\".claude\")") && locate.contains("join(\"agents\")") && locate.contains("join(AGENT_FILES_DIR)"), "{locate}");
    // The write re-checks the folder and each file's name before a byte goes in.
    let w = body_of(&pure, "write_files_approved");
    assert!(w.find("locate(&plan.project").unwrap() < w.find("fs::write").unwrap() && w.contains("name_ok_file(&c.file)"), "{w}");
}
