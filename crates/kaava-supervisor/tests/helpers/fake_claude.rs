//! `kaava-test-fake-claude`: a stand-in for Claude Code in the linking tests (Phase 1 plan, Task
//! 10). No real Claude runs in a test. A test copies it into a scratch folder beside a sidecar
//! `<exe>.claude-dir` naming a scratch Claude folder (a session's environment is the user's own, so
//! there is no other way to tell it), and runs it as the supervisor's Claude (`KAAVA_CLAUDE_PATH`).
//!
//! - **At start** it writes `sessions/<pid>.json` in that folder, as Claude does: its own pid and
//!   creation time (`procStart`, FILETIME ticks), a `sessionId` (the one after `--resume`, a new one
//!   with `--fork-session` or without `--resume`), its cwd, `status: idle`. It sets a title and
//!   shows its cursor, as Claude at its prompt.
//! - **It prints** `fake-claude argv: [...]` and `fake-claude env: <hash>` (the environment's
//!   names and values, sorted, hashed), then `fake-claude ready <id>`.
//! - **On stdin lines:** `busy`, `waiting`, `idle` (the status, in the pid file and on the screen
//!   as Claude shows it: `busy` a spinner title, `waiting` the idle title with the cursor hidden,
//!   `idle` the idle title with the cursor shown); `draft` (it pretends its prompt holds text the
//!   user typed: `fake-claude draft`); `later <ms> <busy|waiting|idle>` (that state's screen `ms`
//!   from now, then `fake-claude later <state>`: a change with no key typed then); `clear` (a new id); `prompt` (a transcript in the encoded
//!   project folder); `torn` (half a file, then the whole one 300 ms later); `exit` (deletes its
//!   file, exits 0); `die` (exits 1, the file left behind).
//! - **It changes files** on `write <path>|<text>` (a file in its own folder, its folders made; `\n`
//!   in the text is a line break: `fake-claude wrote <path>`) and `delete <path>`, a file that is there
//!   (`fake-claude deleted <path>`), as an agent at work does. Either without its file is a prompt.
//! - **A first message** alone on its command line (a task's) is a prompt: `fake-claude prompt <text>`.
//! - **Input echo** (the controller plan, M1.0): its console input is raw and in VT mode, as Claude
//!   Code's is, and it turns bracketed paste on (`ESC[?2004h`), as Claude Code does. It prints every
//!   byte it reads, in hex, 32 to a line: `fake-claude in 1b5b3230307e…`. A line is what comes
//!   before a CR or LF; a paste's brackets are left out of it, so a pasted `busy` then Enter acts
//!   as a typed one. A line that is no command is a prompt: `fake-claude prompt <text>`. A lone ESC
//!   ending a read is the Esc key (the radar plan, Task 6): while `busy` it stops the turn, as
//!   Claude Code does (the idle screen, `fake-claude interrupted`); otherwise `fake-claude esc <state>`.
//! - **Sidecars** `<exe>.stale-first` (a stale file of another process first, L14),
//!   `<exe>.torn-first` (half a file first, L15), and `<exe>.worktree-enter` (with `--worktree
//!   <name>`, it makes `.claude/worktrees/<name>` at the repository's root and works there, as
//!   Claude Code does; the radar plan, Task 7), and `<exe>.transcript-prompts` (each prompt line a
//!   `user` record in the lead's transcript, so receipts reach Delivered: the controller plan, M2.0).
//! - **Sidecar `<exe>.trust-first`:** a folder Claude Code hasn't trusted. Before anything else it
//!   draws the trust dialog as Claude Code 2.1.330 does (on the normal screen, the cursor hidden,
//!   bracketed paste on, no pid file, words spaced by cursor moves) and reads keys, each read
//!   printed in hex as always: Enter ("Yes, I trust this folder") clears it and starts as usual
//!   (the pid file, the title, `fake-claude trusted`); Esc ("No, exit") exits 1 with no pid file,
//!   as Claude Code does. A line typed there (a paste) is only seen: `fake-claude dialog <text>`.
//!
//! - **Sidecar `<exe>.turns`:** turns it plays by itself when a prompt holds their words (`play.rs`).
//!
//! **The Spy's commands** (the Spy plan, Task 0a), each written in the shapes of Claude Code
//! 2.1.330's own records (the fixtures `worktree-subagent-compact-relocated.jsonl`,
//! `subagent.meta.json`, `subagent-sidechain.jsonl`), into the conversation's transcript
//! `projects/<folder(cwd)>/<id>.jsonl` and its `<id>/subagents/`:
//! - `agent <agent> <description…>`: the lead's `Agent` `tool_use` (its prompt `Do the made-up
//!   job. Then report.`, its meta's `effort` `medium`), its async result
//!   (`status: "async_launched"`), then `agent-<agent>.meta.json` written to a `.tmp` and renamed
//!   50 ms later (as Claude does), then the subagent's first record;
//! - `subtool <agent> <name> <target…>`: a finished tool call in the subagent's transcript;
//! - `subfail <agent> <name> <target…>`: the same, its result an error (`Exit code 101`);
//! - `report <agent> <words…>`: the agent's own last word, a `SubagentHandback` call;
//! - `finish <agent> [failed]`: the meta's `finished`, then, 50 ms later, the lead's
//!   `<task-notification>` (status `completed` or `failed`);
//! - `tool <name> <target…>` and `result [failed]`: a lead tool call, and the result of the last
//!   one still open;
//! - `bg <task> <description…>`: a lead `Bash` call run in the background (`run_in_background`,
//!   that description, the command `sleep 600`), and its result naming task `<task>`
//!   (`backgroundTaskId`), as Claude Code 2.1.347 writes them;
//! - `bgdone <task> [failed]`: that task's end, a `<task-notification>` as a `queue-operation`
//!   enqueue (status `completed` or `failed`), as Claude Code writes it while the lead waits;
//! - `blob`: a 300 KB `api-request-blob` line (the system prompt and tools of a turn);
//! - `worktree-exit [<cwd>]`: as Claude's exit from a `--worktree` session with "Keep worktree":
//!   the transcript and its folder moved to the main checkout's project folder (`<cwd>`, else
//!   three folders up from a `.claude\worktrees\<name>` cwd, else the parent), `relocated` and
//!   `worktree-state: null` appended, the pid file deleted, exit 0.
#[path = "play.rs"]
mod play;

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}},
};

use play::{ESC_KEY, input_lines, raw_console_input};

fn main() {
    let exe = std::env::current_exe().unwrap();
    let sidecar = PathBuf::from(format!("{}.claude-dir", exe.display()));
    let claude = PathBuf::from(std::fs::read_to_string(&sidecar).unwrap_or_else(|e| panic!("{}: {e}", sidecar.display())).trim());
    let args: Vec<String> = std::env::args().collect();
    let resume = args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1)).filter(|a| !a.starts_with("--")).cloned();
    let fork = args.iter().any(|a| a == "--fork-session");
    let mut id = match (resume, fork) {
        (Some(id), false) => id,
        _ => kaava_supervisor::session::new_key(),
    };
    // `-p` (the missions' title call, kaava-native's next stretch, Step 2): no session, no pid
    // file, no screen. It reads the instruction on stdin, appends its argv and whether
    // `KAAVA_HOOK_PORT` reached it to `<exe>.print-calls`, fires a `SessionStart` hook through the
    // real forwarder as the worst case (a plugin hook run although it was turned off), and answers
    // as `--output-format json` does: a title made of the request's first words, `same` false.
    if args.iter().any(|a| a == "-p" || a == "--print") {
        let mut instr = String::new();
        let _ = std::io::stdin().read_to_string(&mut instr);
        let line = format!("{:?} port={}\n", args, std::env::var("KAAVA_HOOK_PORT").is_ok());
        let calls = format!("{}.print-calls", exe.display());
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(&calls).and_then(|mut f| f.write_all(line.as_bytes()));
        let fwd = std::fs::read_to_string(format!("{}.hook", exe.display())).unwrap_or_default();
        if !fwd.trim().is_empty() {
            let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
            let j = serde_json::json!({"session_id": "title-call", "transcript_path": "", "cwd": cwd, "permission_mode": "default", "hook_event_name": "SessionStart", "source": "startup"});
            let _ = std::process::Command::new(fwd.trim()).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().and_then(|mut c| {
                c.stdin.take().unwrap().write_all(j.to_string().as_bytes())?;
                c.wait()
            });
        }
        // The request is the text after the instruction's "Request:" line (mission_title).
        let request = instr.split_once("Request:\n<<<").map_or(instr.as_str(), |(_, r)| r);
        let request = request.split_once(">>>").map_or(request, |(r, _)| r);
        let words: Vec<&str> = request.split_whitespace().take(3).collect();
        let title = format!("Fake {}", words.join(" "));
        println!("{}", serde_json::json!({"type": "result", "is_error": false, "result": "", "structured_output": {"title": title, "same": false}}));
        std::process::exit(0);
    }
    let pid = std::process::id();
    let proc_start = kaava_ipc::endpoint::process_started(pid).expect("its own creation time");
    // Sidecar `<exe>.worktree-enter` (the radar plan, Task 7): with `--worktree <name>`, as Claude
    // Code does, it makes `.claude/worktrees/<name>` at the repository's root and works in it.
    if Path::new(&format!("{}.worktree-enter", exe.display())).exists()
        && let Some(name) = args.iter().position(|a| a == "--worktree").and_then(|i| args.get(i + 1))
    {
        let here = std::env::current_dir().unwrap();
        let root = here.ancestors().find(|d| d.join(".git").exists()).unwrap_or(&here).to_path_buf();
        let wt = root.join(".claude").join("worktrees").join(name);
        std::fs::create_dir_all(&wt).unwrap();
        std::env::set_current_dir(&wt).unwrap();
    }
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let mut env: Vec<(String, String)> = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    env.sort();
    let mut h = DefaultHasher::new();
    env.hash(&mut h);
    let sessions = claude.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join(format!("{pid}.json"));
    let write = |id: &str, status: &str| write_atomic(&file, &body(pid, proc_start, id, &cwd, status));
    let asking = Arc::new(AtomicBool::new(false));
    let mut turns = play::Turns::of(&exe);
    // A played conversation is looked at: no hex on its screen.
    let mut lines = input_lines(turns.is_none(), Arc::clone(&asking));
    if Path::new(&format!("{}.trust-first", exe.display())).exists() {
        raw_console_input();
        print!("{TRUST_DIALOG}");
        std::io::stdout().flush().unwrap();
        loop {
            match lines.next().as_deref() {
                Some("") => break,
                Some(ESC_KEY) | None => std::process::exit(1),
                Some(text) => println!("fake-claude dialog {text}"),
            }
            std::io::stdout().flush().unwrap();
        }
        print!("\x1b[H\x1b[J");
        println!("fake-claude trusted");
    }
    // L14: a stale file of a dead process that had this PID (another creation time, another id)
    // first; L15: half a file first. Each asked for by a sidecar beside the exe.
    if Path::new(&format!("{}.stale-first", exe.display())).exists() {
        write_atomic(&file, &body(pid, proc_start - 1, &kaava_supervisor::session::new_key(), &cwd, "idle"));
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    if Path::new(&format!("{}.torn-first", exe.display())).exists() {
        let whole = body(pid, proc_start, &id, &cwd, "idle");
        std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    write(&id, "idle");
    raw_console_input();
    // A title and the cursor shown: Claude at its prompt, with bracketed paste on.
    print!("\x1b]2;\u{2733} Claude Code\x07\x1b[?25h\x1b[?2004h");
    println!("fake-claude argv: {:?}", args);
    println!("fake-claude env: {:016x}", h.finish());
    println!("fake-claude cwd: {cwd}|");
    // Sidecar `<exe>.env-dump` (the adapters plan, P5): its lines name variables; each is printed
    // with its value (or as unset), as a CLI printing its environment would, and every name it got.
    if let Ok(names) = std::fs::read_to_string(format!("{}.env-dump", exe.display())) {
        let mut all: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        all.sort_by_key(|k| k.to_ascii_lowercase());
        println!("fake-claude env-names: {}", all.join(","));
        for name in names.lines().map(str::trim).filter(|n| !n.is_empty()) {
            match env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
                Some((_, v)) => println!("fake-claude env-var {name}={v}|"),
                None => println!("fake-claude env-var {name} unset|"),
            }
        }
    }
    println!("fake-claude ready {id}");
    std::io::stdout().flush().unwrap();
    let mut status = "idle".to_string();
    let prompts = Path::new(&format!("{}.transcript-prompts", exe.display())).exists();
    let mut open_tools: Vec<String> = Vec::new();
    let mut metas: std::collections::HashMap<String, serde_json::Value> = std::collections::HashMap::new();
    let mut seq = 0u64;
    if let [_, ask] | [_, _, _, ask] = args.as_slice()
        && (args.len() == 2 || args[1] == "--model")
        && !ask.starts_with('-')
    {
        if prompts {
            Transcript { claude: &claude, cwd: &cwd, id: &id }.lead(&user_rec(&id, &cwd, None, ask));
        }
        println!("fake-claude prompt {ask}");
        std::io::stdout().flush().unwrap();
    }
    while let Some(line) = lines.next() {
        if let Some((path, text)) = line.trim().strip_prefix("write ").and_then(|r| r.split_once('|')) {
            let file = Path::new(&cwd).join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text.replace("\\n", "\n")).unwrap();
            println!("fake-claude wrote {path}");
            std::io::stdout().flush().unwrap();
            continue;
        }
        if let Some(path) = line.trim().strip_prefix("delete ")
            && std::fs::remove_file(Path::new(&cwd).join(path)).is_ok()
        {
            println!("fake-claude deleted {path}");
            std::io::stdout().flush().unwrap();
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let t = Transcript { claude: &claude, cwd: &cwd, id: &id };
        match words.as_slice() {
            // The agent printing a variable of its environment into its own transcript (the
            // adapters plan, AP11: Kaava's brief of it must not keep a key).
            ["say-env", name] => {
                let value = std::env::var(name).unwrap_or_default();
                t.lead(&assistant(&id, &cwd, false, None, &serde_json::json!({"type": "text", "text": format!("the token is {value}")})));
                println!("fake-claude said-env");
                std::io::stdout().flush().unwrap();
                continue;
            }
            // `say-hex <hex>`: an assistant reply whose text is those bytes (UTF-8), as Claude Code
            // writes one: how a test's lead "writes" a fenced block (the Chief of Staff plan, §3.3).
            ["say-hex", hex] => {
                let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
                t.lead(&assistant(&id, &cwd, false, None, &serde_json::json!({"type": "text", "text": String::from_utf8_lossy(&bytes)})));
                println!("fake-claude said");
                std::io::stdout().flush().unwrap();
                continue;
            }
            // `hook <Event> [<a>] [<b>]` (M8): runs the hook command from sidecar `<exe>.hook` (the
            // forwarder's path) as Claude Code runs an exec-form command hook: the event's JSON
            // input, in the documented shapes (code.claude.com/docs/en/hooks), on its stdin, in this
            // process's environment. `SubagentStart <agent> <type>`, `SubagentStop <agent> <type>`,
            // `Notification <type>`, `PermissionRequest <tool>`, `PostToolUse <tool> <path>`,
            // `SessionStart [<source>]` (a `clear` starts another conversation id), `SessionEnd
            // [<reason>]`, `UserPromptSubmit`, `Stop`. `hook-as <agent> <type> <Event> …`: the event
            // as fired inside that agent. `hook-big <Event> <bytes>`: `tool_input.content` padded.
            // `hook-flood <n> <Event>`: n events, each through a new forwarder, as fast as it can.
            [verb @ ("hook" | "hook-as" | "hook-big" | "hook-flood"), args @ ..] => {
                let (agent, args): (Option<(&str, &str)>, &[&str]) = match (*verb, args) {
                    ("hook-as", [a, ty, rest @ ..]) => (Some((a, ty)), rest),
                    _ => (None, args),
                };
                let (pad, times, args): (usize, usize, &[&str]) = match (*verb, args) {
                    ("hook-big", [e, n, ..]) => (n.parse().unwrap_or(0), 1, std::slice::from_ref(e)),
                    ("hook-flood", [n, rest @ ..]) => (0, n.parse().unwrap_or(1), rest),
                    _ => (0, 1, args),
                };
                let [event, rest @ ..] = args else { continue };
                let conv = if *event == "SessionStart" && rest.first() == Some(&"clear") { format!("{id}-clear") } else { id.clone() };
                let tpath = claude.join("projects").join(cwd.replace([':', '\\', '/'], "-")).join(format!("{conv}.jsonl"));
                let mut j = serde_json::json!({"session_id": conv, "transcript_path": tpath.to_string_lossy(), "cwd": cwd, "permission_mode": "default", "hook_event_name": event});
                if let Some((a, ty)) = agent {
                    j["agent_id"] = a.into();
                    j["agent_type"] = ty.into();
                }
                match (*event, rest) {
                    ("SubagentStart", [agent, ty, ..]) => { j["agent_id"] = (*agent).into(); j["agent_type"] = (*ty).into(); }
                    ("SubagentStop", [agent, ty, ..]) => {
                        j["agent_id"] = (*agent).into(); j["agent_type"] = (*ty).into(); j["stop_hook_active"] = false.into();
                        j["last_assistant_message"] = "A made-up report.".into();
                    }
                    ("Notification", [ty, ..]) => { j["notification_type"] = (*ty).into(); j["message"] = "Claude needs your permission".into(); }
                    ("PermissionRequest", [tool, ..]) => {
                        j["tool_name"] = (*tool).into();
                        j["tool_input"] = if matches!(*tool, "Edit" | "Write") { serde_json::json!({"file_path": format!("{cwd}\\src\\made-up.rs"), "old_string": "secret-arg"}) } else { serde_json::json!({"command": "made-up --secret-arg && tail", "description": "A made-up command"}) };
                    }
                    ("PostToolUse", [tool, path, ..]) => { j["tool_name"] = (*tool).into(); j["tool_input"] = serde_json::json!({"file_path": path, "content": "x"}); j["tool_response"] = serde_json::json!({"success": true}); }
                    ("SessionStart", rest) => { j["source"] = rest.first().copied().unwrap_or("startup").into(); }
                    ("SessionEnd", rest) => { j["reason"] = rest.first().copied().unwrap_or("other").into(); }
                    ("UserPromptSubmit", rest) => { j["prompt"] = if rest.is_empty() { "a made-up prompt".to_string() } else { rest.join(" ") }.into(); }
                    _ => {}
                }
                if pad > 0 {
                    j["tool_input"] = serde_json::json!({"file_path": "big.txt", "content": "a".repeat(pad)});
                }
                let fwd = std::fs::read_to_string(format!("{}.hook", exe.display())).unwrap_or_default();
                let body = j.to_string();
                let t0 = std::time::Instant::now();
                let mut last = None;
                for _ in 0..times {
                    last = Some(std::process::Command::new(fwd.trim()).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().and_then(|mut c| {
                        c.stdin.take().unwrap().write_all(body.as_bytes())?;
                        c.wait_with_output()
                    }));
                }
                let us = t0.elapsed().as_micros();
                match last {
                    Some(Ok(o)) => println!("fake-claude hook {event} exit {} us {us} out {} err {}", o.status.code().unwrap_or(-1), o.stdout.len(), o.stderr.len()),
                    Some(Err(e)) => println!("fake-claude hook {event} failed {e}"),
                    None => println!("fake-claude hook {event} none"),
                }
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["agent", agent, desc @ ..] => {
                let desc = desc.join(" ");
                let tid = format!("toolu_{agent}");
                t.lead(&assistant(&id, &cwd, false, None, &tool_use(&tid, "Agent", &serde_json::json!({"description": desc, "subagent_type": "general-purpose", "prompt": "Do the made-up job. Then report."}))));
                t.lead(&tool_result_rec(&id, &cwd, false, None, &tid, false, Some(serde_json::json!({"isAsync": true, "status": "async_launched", "agentId": agent, "description": desc}))));
                let meta = serde_json::json!({"agentType": "general-purpose", "isBuiltIn": true, "description": desc, "toolUseId": tid, "spawnDepth": 1, "requestShape": "background", "model": "claude-fake-1", "effort": "medium"});
                t.meta(agent, &meta);
                metas.insert(agent.to_string(), meta);
                t.sub(agent, &user_rec(&id, &cwd, Some(agent), "[a made-up subagent prompt]"));
                println!("fake-claude agent {agent}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["subtool", agent, name, target @ ..] => {
                seq += 1;
                let tid = format!("toolu_{agent}_{seq}");
                t.sub(agent, &assistant(&id, &cwd, true, Some(agent), &tool_use(&tid, name, &tool_input(name, &target.join(" ")))));
                t.sub(agent, &tool_result_rec(&id, &cwd, true, Some(agent), &tid, false, None));
                println!("fake-claude subtool {agent} {seq}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["subfail", agent, name, target @ ..] => {
                seq += 1;
                let tid = format!("toolu_{agent}_{seq}");
                t.sub(agent, &assistant(&id, &cwd, true, Some(agent), &tool_use(&tid, name, &tool_input(name, &target.join(" ")))));
                t.sub(agent, &tool_result_rec(&id, &cwd, true, Some(agent), &tid, true, None).replace("[made-up output]", "Exit code 101\\n[made-up output]"));
                println!("fake-claude subfail {agent} {seq}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["report", agent, words @ ..] => {
                seq += 1;
                t.sub(agent, &assistant(&id, &cwd, true, Some(agent), &tool_use(&format!("toolu_{agent}_{seq}"), "SubagentHandback", &serde_json::json!({"message": words.join(" ")}))));
                println!("fake-claude report {agent}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["finish", agent, rest @ ..] => {
                let failed = rest.first() == Some(&"failed");
                let mut meta = metas.get(*agent).cloned().unwrap_or_else(|| serde_json::json!({"agentType": "general-purpose", "toolUseId": format!("toolu_{agent}"), "spawnDepth": 1}));
                meta["finished"] = serde_json::Value::Bool(true);
                t.meta(agent, &meta);
                std::thread::sleep(std::time::Duration::from_millis(50));
                let status = if failed { "failed" } else { "completed" };
                let note = format!("<task-notification>\n<task-id>{agent}</task-id>\n<tool-use-id>toolu_{agent}</tool-use-id>\n<status>{status}</status>\n<summary>[a made-up summary]</summary>\n</task-notification>");
                t.lead(&user_rec(&id, &cwd, None, &note));
                println!("fake-claude finished {agent}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["tool", name, target @ ..] => {
                seq += 1;
                let tid = format!("toolu_lead_{seq}");
                t.lead(&assistant(&id, &cwd, false, None, &tool_use(&tid, name, &tool_input(name, &target.join(" ")))));
                open_tools.push(tid);
                println!("fake-claude tool {seq}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["bg", task, desc @ ..] => {
                let tid = format!("toolu_bg_{task}");
                let input = serde_json::json!({"command": "sleep 600", "description": desc.join(" "), "run_in_background": true});
                t.lead(&assistant(&id, &cwd, false, None, &tool_use(&tid, "Bash", &input)));
                let tur = serde_json::json!({"stdout": "", "stderr": "", "interrupted": false, "isImage": false, "noOutputExpected": false, "backgroundTaskId": task});
                t.lead(&tool_result_rec(&id, &cwd, false, None, &tid, false, Some(tur)));
                println!("fake-claude bg {task}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["bgdone", task, rest @ ..] => {
                let status = if rest.first() == Some(&"failed") { "failed" } else { "completed" };
                let note = format!("<task-notification>\n<task-id>{task}</task-id>\n<tool-use-id>toolu_bg_{task}</tool-use-id>\n<output-file>[made up]</output-file>\n<status>{status}</status>\n<summary>Background command \"[made up]\" {status}</summary>\n</task-notification>");
                t.lead(&serde_json::json!({"type": "queue-operation", "operation": "enqueue", "timestamp": timestamp(), "sessionId": id, "content": note}).to_string());
                println!("fake-claude bgdone {task}");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["result", rest @ ..] => {
                if let Some(tid) = open_tools.pop() {
                    t.lead(&tool_result_rec(&id, &cwd, false, None, &tid, rest.first() == Some(&"failed"), None));
                }
                println!("fake-claude result");
                std::io::stdout().flush().unwrap();
                continue;
            }
            // `later <ms> <busy|waiting|idle>`: that state's screen `ms` from now (the pid file is
            // left as it is), so a test can change the state without typing a key then.
            ["later", ms, state @ ("busy" | "waiting" | "idle")] => {
                let (ms, screen): (u64, &'static str) = (ms.parse().unwrap_or(0), screen_of(state));
                let state = state.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    print!("{screen}");
                    println!("fake-claude later {state}");
                    std::io::stdout().flush().unwrap();
                });
                continue;
            }
            // A Remote Control link drawn on the screen as Claude Code draws it, an OSC 8 hyperlink
            // (the phone companion plan, CP13). The fake never turns anything on: it only prints.
            ["remote-link", url] => {
                print!("\x1b]8;id=rc;{url}\x1b\\Continue in the Claude app\x1b]8;;\x1b\\\r\n");
                println!("fake-claude remote-link");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["blob"] => {
                let rec = format!("{{\"type\":\"api-request-blob\",\"sessionId\":\"{id}\",\"blob\":\"{}\"}}", "x".repeat(300 * 1024));
                t.lead(&rec);
                println!("fake-claude blob");
                std::io::stdout().flush().unwrap();
                continue;
            }
            ["worktree-exit", dest @ ..] => {
                let main = dest.first().map(|d| d.to_string()).unwrap_or_else(|| main_checkout(&cwd));
                let from = t.dir();
                let to = claude.join("projects").join(kaava_supervisor::agents::claude::folder::encode(&main));
                std::fs::create_dir_all(&to).unwrap();
                let name = format!("{id}.jsonl");
                std::fs::rename(from.join(&name), to.join(&name)).unwrap();
                if from.join(&id).is_dir() {
                    std::fs::rename(from.join(&id), to.join(&id)).unwrap();
                }
                let mut f = std::fs::OpenOptions::new().append(true).open(to.join(&name)).unwrap();
                writeln!(f, "{{\"type\":\"relocated\",\"sessionId\":\"{id}\",\"relocatedCwd\":{}}}", serde_json::to_string(&main).unwrap()).unwrap();
                writeln!(f, "{{\"type\":\"worktree-state\",\"worktreeSession\":null,\"sessionId\":\"{id}\"}}").unwrap();
                drop(f);
                let _ = std::fs::remove_file(&file);
                println!("fake-claude bye");
                std::process::exit(0);
            }
            _ => {}
        }
        match line.trim() {
            // The Esc key (the radar plan, Task 6): as Claude Code, it stops a turn under way (the
            // screen turns idle: `fake-claude interrupted`); anywhere else it is only seen.
            ESC_KEY => {
                if status != "busy" {
                    println!("fake-claude esc {status}");
                    std::io::stdout().flush().unwrap();
                    continue;
                }
                status = "idle".to_string();
                print!("{}", screen_of("idle"));
                println!("fake-claude interrupted");
            }
            s @ ("busy" | "waiting" | "idle") => {
                status = s.to_string();
                // The screen as Claude shows it (docs/research/2026-11-24-claude-terminal-signals.md):
                // working while the title starts with a spinner glyph; otherwise waiting on the
                // user while the cursor is hidden; otherwise idle.
                print!("{}", screen_of(s));
            }
            "draft" => {
                println!("fake-claude draft");
                std::io::stdout().flush().unwrap();
                continue;
            }
            "clear" => id = kaava_supervisor::session::new_key(),
            "prompt" => {
                let dir = claude.join("projects").join(kaava_supervisor::agents::claude::folder::encode(&cwd));
                std::fs::create_dir_all(&dir).unwrap();
                let record = format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":{},\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n", serde_json::to_string(&cwd).unwrap());
                std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{id}.jsonl"))).unwrap().write_all(record.as_bytes()).unwrap();
            }
            "torn" => {
                let whole = body(pid, proc_start, &id, &cwd, &status);
                std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            "exit" => {
                let _ = std::fs::remove_file(&file);
                println!("fake-claude bye");
                std::process::exit(0);
            }
            "die" => std::process::exit(1),
            "" => continue,
            text => {
                if let Some(steps) = turns.as_mut().and_then(|t| t.next(text)) {
                    t.lead(&user_rec(&id, &cwd, None, &text.replace('\r', "\n")));
                    print!("{}\r\n\u{276f} {}\r\n\u{276f} \r\n", screen_of("busy"), text.replace('\n', "\r\n  "));
                    std::io::stdout().flush().unwrap();
                    write(&id, "busy");
                    status = "busy".to_string();
                    let mut stays = false;
                    for s in &steps {
                        let words = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
                        let mut used = |name: &str, input: serde_json::Value, out: &str, failed: bool, whole: serde_json::Value| {
                            seq += 1;
                            let tid = format!("toolu_lead_{seq}");
                            t.lead(&assistant(&id, &cwd, false, None, &tool_use(&tid, name, &input)));
                            t.lead(&tool_result_rec(&id, &cwd, false, None, &tid, failed, Some(whole)).replace("\"[made-up output]\"", &serde_json::to_string(out).unwrap()));
                            println!("* {name}");
                        };
                        if let Some(ms) = s["wait"].as_u64() {
                            std::thread::sleep(std::time::Duration::from_millis(ms));
                        } else if s["said"].is_string() {
                            t.lead(&assistant(&id, &cwd, false, None, &serde_json::json!({"type": "text", "text": words("said")})).replace("\"tool_use\"", "\"end_turn\""));
                            println!("{}", words("said").replace('\n', "\r\n"));
                        } else if s["read"].is_string() {
                            used("Read", serde_json::json!({"file_path": Path::new(&cwd).join(words("read"))}), "[the file]", false, serde_json::json!({}));
                        } else if s["ran"].is_string() {
                            used("Bash", serde_json::json!({"command": words("ran"), "description": "Run it"}), &words("out"), s["failed"] == true, serde_json::json!({}));
                        } else if s["edit"].is_string() {
                            let file = Path::new(&cwd).join(words("edit"));
                            let lines = play::edit(&file, &words("text"));
                            used("Edit", serde_json::json!({"file_path": file}), "Updated", false, serde_json::json!({"structuredPatch": [{"lines": lines}]}));
                        } else if s["ask"].is_array() {
                            asking.store(true, SeqCst);
                            play::draw(&s["ask"]);
                            write(&id, "waiting");
                            print!("{}", screen_of("waiting"));
                            std::io::stdout().flush().unwrap();
                            let key = play::answer(&s["ask"], &mut lines);
                            asking.store(false, SeqCst);
                            print!("\x1b[2J\x1b[H{}", screen_of("busy"));
                            println!("fake-claude answered {key}");
                            write(&id, "busy");
                        } else if s["stay"] == true {
                            stays = true;
                        }
                        std::io::stdout().flush().unwrap();
                    }
                    if !stays {
                        status = "idle".to_string();
                        write(&id, "idle");
                        print!("\u{276f} \r\n{}", screen_of("idle"));
                        std::io::stdout().flush().unwrap();
                    }
                    continue;
                }
                // Sidecar `<exe>.transcript-prompts` (the controller plan, M2.0): each prompt a
                // `user` record in the lead's transcript, as Claude Code writes one, so the
                // composer's receipts reach Delivered end to end.
                if prompts {
                    t.lead(&user_rec(&id, &cwd, None, &text.replace('\r', "\n")));
                }
                println!("fake-claude prompt {text}");
                std::io::stdout().flush().unwrap();
                continue;
            }
        }
        write(&id, &status);
        println!("fake-claude now {id} {status}");
        std::io::stdout().flush().unwrap();
    }
}

/// A state's screen, as Claude shows it: `busy` a spinner title; `waiting` the idle title with the
/// cursor hidden; `idle` (anything else) the idle title with the cursor shown.
fn screen_of(state: &str) -> &'static str {
    match state {
        "busy" => "\x1b]2;\u{2736} Claude Code\x07\x1b[?25h",
        "waiting" => "\x1b]2;\u{2733} Claude Code\x07\x1b[?25l",
        _ => "\x1b]2;\u{2733} Claude Code\x07\x1b[?25h",
    }
}

fn body(pid: u32, proc_start: u64, id: &str, cwd: &str, status: &str) -> Vec<u8> {
    format!(
        "{{\"pid\":{pid},\"sessionId\":\"{id}\",\"cwd\":{},\"startedAt\":0,\"procStart\":\"{proc_start}\",\"version\":\"fake\",\"kind\":\"interactive\",\"entrypoint\":\"cli\",\"status\":\"{status}\"}}",
        serde_json::to_string(cwd).unwrap()
    )
    .into_bytes()
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// Where conversation `id`'s records go (see the module docs).
struct Transcript<'a> {
    claude: &'a Path,
    cwd: &'a str,
    id: &'a str,
}

impl Transcript<'_> {
    fn dir(&self) -> PathBuf {
        self.claude.join("projects").join(kaava_supervisor::agents::claude::folder::encode(self.cwd))
    }

    fn subagents(&self) -> PathBuf {
        self.dir().join(self.id).join("subagents")
    }

    /// One record appended to the lead's transcript.
    fn lead(&self, record: &str) {
        std::fs::create_dir_all(self.dir()).unwrap();
        append(&self.dir().join(format!("{}.jsonl", self.id)), record);
    }

    /// One record appended to subagent `agent`'s transcript.
    fn sub(&self, agent: &str, record: &str) {
        std::fs::create_dir_all(self.subagents()).unwrap();
        append(&self.subagents().join(format!("agent-{agent}.jsonl")), record);
    }

    /// Subagent `agent`'s meta file, as Claude writes it: to a `.tmp`, renamed 50 ms later.
    fn meta(&self, agent: &str, meta: &serde_json::Value) {
        std::fs::create_dir_all(self.subagents()).unwrap();
        let path = self.subagents().join(format!("agent-{agent}.meta.json"));
        let tmp = self.subagents().join(format!("agent-{agent}.meta.json.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(meta).unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::rename(&tmp, &path).unwrap();
    }
}

fn append(path: &Path, record: &str) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    f.write_all(format!("{record}\n").as_bytes()).unwrap();
}

/// Now as Claude stamps its records: `2026-11-25T04:05:44.076Z`.
fn timestamp() -> String {
    kaava_supervisor::agents::claude::clock::now_iso()
}

/// The envelope every conversation record has (`agent`: a subagent's, `isSidechain: true`).
fn envelope(id: &str, cwd: &str, kind: &str, sidechain: bool, agent: Option<&str>) -> serde_json::Value {
    let mut r = serde_json::json!({
        "parentUuid": null, "isSidechain": sidechain, "type": kind, "uuid": kaava_supervisor::session::new_key(),
        "timestamp": timestamp(), "userType": "external", "entrypoint": "cli", "cwd": cwd, "sessionId": id,
        "version": "fake", "gitBranch": "HEAD",
    });
    if let Some(a) = agent {
        r["agentId"] = serde_json::Value::String(a.to_owned());
    }
    r
}

fn assistant(id: &str, cwd: &str, sidechain: bool, agent: Option<&str>, block: &serde_json::Value) -> String {
    let mut r = envelope(id, cwd, "assistant", sidechain, agent);
    r["message"] = serde_json::json!({"role": "assistant", "content": [block], "model": "claude-fake-1", "stop_reason": "tool_use"});
    r.to_string()
}

fn user_rec(id: &str, cwd: &str, agent: Option<&str>, text: &str) -> String {
    let mut r = envelope(id, cwd, "user", agent.is_some(), agent);
    r["message"] = serde_json::json!({"role": "user", "content": text});
    r.to_string()
}

fn tool_use(tid: &str, name: &str, input: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"type": "tool_use", "id": tid, "name": name, "input": input})
}

/// A tool's input as Claude names its fields: a shell's `command`, a file tool's `file_path`.
fn tool_input(name: &str, target: &str) -> serde_json::Value {
    match name {
        "Bash" | "PowerShell" => serde_json::json!({"command": target, "description": "[made up]"}),
        "Grep" | "Glob" => serde_json::json!({"pattern": target}),
        _ => serde_json::json!({"file_path": target}),
    }
}

fn tool_result_rec(id: &str, cwd: &str, sidechain: bool, agent: Option<&str>, tid: &str, is_error: bool, tur: Option<serde_json::Value>) -> String {
    let mut r = envelope(id, cwd, "user", sidechain, agent);
    r["message"] = serde_json::json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": tid, "is_error": is_error, "content": "[made-up output]"}]});
    r["toolUseResult"] = tur.unwrap_or_else(|| serde_json::json!({}));
    r.to_string()
}

/// The main checkout of a `--worktree` session's folder (`<main>\.claude\worktrees\<name>`), else
/// its parent.
fn main_checkout(cwd: &str) -> String {
    let p = Path::new(cwd);
    let worktree = p.parent().and_then(|w| w.file_name()).is_some_and(|n| n == "worktrees") && p.parent().and_then(Path::parent).and_then(|c| c.file_name()).is_some_and(|n| n == ".claude");
    let up = if worktree { p.parent().and_then(Path::parent).and_then(Path::parent) } else { p.parent() };
    up.unwrap_or(p).to_string_lossy().into_owned()
}

/// Claude Code 2.1.330's trust dialog (tests/fixtures/claude-signals, `kaava-env-turns`), cut down:
/// its title, the cursor hidden, bracketed paste on, the words spaced by cursor moves.
const TRUST_DIALOG: &str = "\x1b]0;claude\x07\x1b[?25l\x1b[?2004h\x1b[2J\x1b[H Accessing workspace:\r\n\r\n Quick\x1b[1Csafety\x1b[1Ccheck:\x1b[1CIs\x1b[1Cthis\x1b[1Ca\x1b[1Cproject\x1b[1Cyou\x1b[1Ctrust?\r\n\r\n \x1b[38;2;177;185;249m>\x1b[4GNo,\x1b[8Gexit\x1b[39m\r\n\x1b[4GYes,\x1b[9GI\x1b[11Gtrust\x1b[17Gthis\x1b[22Gfolder\r\n\r\n\x1b[2GEnter\x1b[8Gto\x1b[11Gconfirm\x1b[19G\u{b7}\x1b[21GEsc\x1b[25Gto\x1b[28Gcancel\r\n";
