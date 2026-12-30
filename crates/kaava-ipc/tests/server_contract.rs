//! Server → client contract, shared with the frontend (`apps/desktop/src/protocol.test.ts`): the
//! frontend parses exactly these messages and decodes exactly these output frames.
use kaava_ipc::{Program, Progress, RestoreMode, Restored, SavedScreen, ServerMsg, SessionInfo, TabRecord, WindowPlacement, decode_output, encode_output};
use serde_json::Value;
use std::collections::BTreeSet;

fn entries(raw: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(raw).unwrap().as_array().unwrap().clone()
}

fn info(session_id: u32, title: &str, program: Program, alive: bool, exit_code: Option<u32>) -> SessionInfo {
    SessionInfo { session_id, title: title.into(), program, alive, exit_code, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
}

const KEY_1: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
const KEY_2: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

fn with_key(s: SessionInfo, key: &str) -> SessionInfo {
    SessionInfo { key: Some(key.into()), ..s }
}

fn expected(name: &str) -> ServerMsg {
    let claude = || info(1, "S01 · Claude Code", Program::Claude, true, None);
    let in_dir = |s: SessionInfo, dir: &str| SessionInfo { cwd: Some(dir.into()), ..s };
    match name {
        "welcome" => ServerMsg::Welcome { supervisor_version: "0.0.1".into(), features: vec!["focus".into(), "kitty".into(), "pause".into(), "snapshot".into()] },
        "welcome_no_features" => ServerMsg::Welcome { supervisor_version: "0.0.1".into(), features: vec![] },
        "spawned" => ServerMsg::Spawned { session: claude() },
        "spawned_cwd" => ServerMsg::Spawned { session: in_dir(claude(), r"C:\Users\me\work\App") },
        "spawned_key" => ServerMsg::Spawned { session: with_key(in_dir(claude(), r"C:\Users\me\work\App"), KEY_1) },
        "sessions_key" => ServerMsg::Sessions {
            sessions: vec![with_key(claude(), KEY_1), with_key(info(2, "S02 · Shell", Program::Shell, false, Some(0)), KEY_2)],
        },
        "sessions_empty" => ServerMsg::Sessions { sessions: vec![] },
        "sessions" => ServerMsg::Sessions {
            sessions: vec![claude(), info(u32::MAX, "S02 · Shell", Program::Shell, false, Some(0xC000_013A))],
        },
        "sessions_cwd" => ServerMsg::Sessions {
            sessions: vec![
                in_dir(claude(), r"C:\Users\me\work\App"),
                in_dir(info(2, "S02 · Shell", Program::Shell, false, Some(1)), r"\\server\share\x"),
            ],
        },
        "attached" => ServerMsg::Attached { session: info(2, "S02 · Shell", Program::Shell, false, Some(0)), kitty_flags: 0, catch_up: false, cols: None, rows: None },
        "attached_kitty" => ServerMsg::Attached { session: claude(), kitty_flags: 5, catch_up: false, cols: None, rows: None },
        "attached_catch_up" => ServerMsg::Attached { session: claude(), kitty_flags: 5, catch_up: true, cols: None, rows: None },
        "attached_snapshot" => ServerMsg::Attached { session: claude(), kitty_flags: 5, catch_up: false, cols: Some(120), rows: Some(30) },
        "attached_snapshot_max" => ServerMsg::Attached { session: claude(), kitty_flags: 0, catch_up: false, cols: Some(u16::MAX), rows: Some(u16::MAX) },
        "attached_no_size" => ServerMsg::Attached { session: claude(), kitty_flags: 0, catch_up: false, cols: None, rows: None },
        "activity" => ServerMsg::Activity { session_id: u32::MAX },
        "welcome_signals" => ServerMsg::Welcome {
            supervisor_version: "0.0.1".into(),
            features: vec!["focus".into(), "kitty".into(), "pause".into(), "snapshot".into(), kaava_ipc::FEATURE_SIGNALS.into()],
        },
        "signals_working" => ServerMsg::Signals { session_id: 1, title: Some("◐ Basic arithmetic question".into()), cursor_hidden: false, progress: None, agent: None, bell: false },
        "signals_waiting" => ServerMsg::Signals { session_id: 1, title: Some("✳ Claude Code".into()), cursor_hidden: true, progress: None, agent: None, bell: false },
        "signals_no_title" => {
            ServerMsg::Signals { session_id: u32::MAX, title: None, cursor_hidden: false, progress: Some(Progress { state: 1, value: 50 }), agent: None, bell: true }
        }
        "kitty" => ServerMsg::Kitty { session_id: 1, flags: 31 },
        "kitty_off" => ServerMsg::Kitty { session_id: u32::MAX, flags: 0 },
        "exited" => ServerMsg::Exited { session_id: 2, exit_code: Some(0), killed: false },
        "exited_no_code" => ServerMsg::Exited { session_id: 3, exit_code: None, killed: false },
        "exited_killed" => ServerMsg::Exited { session_id: 4, exit_code: Some(1), killed: true },
        "welcome_persist" => ServerMsg::Welcome {
            supervisor_version: "0.0.1".into(),
            features: vec!["focus".into(), "kitty".into(), "pause".into(), "snapshot".into(), "signals".into(), kaava_ipc::FEATURE_PERSIST.into()],
        },
        "sessions_restored" => ServerMsg::Sessions {
            sessions: vec![
                SessionInfo {
                    alive: false,
                    restored: Some(Restored { saved_at: None, screen: SavedScreen::None, lost: true }),
                    ..with_key(in_dir(claude(), r"C:\Users\me\work\App"), KEY_1)
                },
                SessionInfo {
                    restored: Some(Restored { saved_at: Some(1_764_072_000_000), screen: SavedScreen::Saved, lost: false }),
                    ..with_key(info(2, "S02 · Shell", Program::Shell, false, Some(0)), KEY_2)
                },
            ],
        },
        "state" => ServerMsg::State {
            restore_mode: RestoreMode::TabsAndScreens,
            retention_days: 7,
            window: Some(WindowPlacement { monitor: Some(r"\\.\DISPLAY2".into()), x: -1928, y: -8, width: 1600, height: 900, dpi: 144, maximized: true }),
            tabs: vec![
                TabRecord { position: 0, session_key: KEY_1.into(), project: Some(r"C:\work\App".into()) },
                TabRecord { position: 1, session_key: KEY_2.into(), project: None },
            ],
            layout: Some(serde_json::json!({"preset": "focus", "split": {"mode": "side", "ratio": 0.5}})),
            settings: [("ambient", "on"), ("theme", "dark")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        },
        "flushed" => ServerMsg::Flushed,
        "cleared" => ServerMsg::Cleared { session_id: Some(3) },
        "cleared_all" => ServerMsg::Cleared { session_id: None },
        "spawned_save_off" => ServerMsg::Spawned { session: SessionInfo { save_screen: Some(false), ..with_key(claude(), KEY_1) } },
        "state_empty" => ServerMsg::State { restore_mode: RestoreMode::Nothing, retention_days: 30, window: None, tabs: vec![], layout: None, settings: Default::default() },
        "link" => ServerMsg::Link {
            session_id: 4,
            link: kaava_ipc::AgentLink { state: kaava_ipc::LinkState::Linked, conversation_id: Some("475f712f-ca6b-429a-b5e9-acf779222fa9".into()), cwd: Some(r"C:\work\App".into()) },
        },
        "link_pending" => ServerMsg::Link { session_id: 5, link: kaava_ipc::AgentLink { state: kaava_ipc::LinkState::Pending, conversation_id: None, cwd: None } },
        "link_not_linked" => ServerMsg::Link { session_id: 6, link: kaava_ipc::AgentLink { state: kaava_ipc::LinkState::NotLinked, conversation_id: None, cwd: None } },
        "resume_ready" => ServerMsg::ResumeReady { session_id: 4, folder: r"C:\work\App".into(), start_folder: true },
        "resume_refused" => ServerMsg::ResumeRefused { session_id: 4, reason: kaava_ipc::ResumeRefusal::LiveHere, live_session: Some(7), folder: None },
        "resume_refused_folder" => ServerMsg::ResumeRefused { session_id: 4, reason: kaava_ipc::ResumeRefusal::FolderMissing, live_session: None, folder: Some(r"C:\gone".into()) },
        "resumed" => ServerMsg::Resumed { from: 4, session: SessionInfo { session_id: 9, title: "S09 · Claude Code".into(), ..with_key(claude(), KEY_1) } },
        "brief" => ServerMsg::Brief {
            session_id: 4,
            brief: Box::new(kaava_ipc::Brief {
                conversation_id: Some("475f712f-ca6b-429a-b5e9-acf779222fa9".into()),
                saved: true,
                last_prompt: Some("Run the tests".into()),
                in_flight: Some("PowerShell: ping -n 30 127.0.0.1 (interrupted: outcome unknown)".into()),
                files: vec![r"C:\w\notes.txt".into()],
                compacted: Some("compacted at 2026-11-25T04:07:21.085Z (manual)".into()),
                unreadable: 1,
                git: Some(kaava_ipc::GitBrief {
                    branch_then: Some("main".into()),
                    branch_now: Some("main".into()),
                    log: vec!["abc1234 Fix it".into()],
                    diff_stat: vec![" a.txt | 1 +".into()],
                    status: vec!["1 .M N... 100644 100644 100644 aaa bbb a.txt".into()],
                }),
                ..Default::default()
            }),
        },
        "brief_unsaved" => ServerMsg::Brief { session_id: 5, brief: Box::default() },
        "error_unauthorized" => ServerMsg::Error { message: "unauthorized".into() },
        "error" => ServerMsg::Error { message: "already attached to session 3".into() },
        "spawned_isolated" => ServerMsg::Spawned {
            session: SessionInfo {
                worktree: Some(kaava_ipc::Worktree { name: "kaava-s02-fix-the-lint".into(), branch: "worktree-kaava-s02-fix-the-lint".into() }),
                ..with_key(in_dir(info(2, "S02 · Claude Code", Program::Claude, true, None), r"C:\work\App"), KEY_1)
            },
        },
        "worktree_ignore" => ServerMsg::WorktreeIgnore { path: r"C:\work\App".into() },
        // The Spy (the Spy plan, Task 4).
        "spy" | "spy_sent" | "spy_empty" | "spy_detail" | "spies" => spy_expected(name),
        // The hook feed (M8).
        "hook" => {
            use kaava_ipc::hooks::{Ask, AskKind, HookState, Turn};
            ServerMsg::Hook {
                session_id: 3,
                hook: HookState {
                    seq: 12,
                    conversation: Some("0a1b".into()),
                    turn: Turn::NeedsYou,
                    turn_at: 1765700000000,
                    asks: vec![Ask { id: 4, kind: AskKind::Permission, agent_id: Some("a1".into()), agent_type: Some("Explore".into()), tool: "Bash".into(), label: Some("npm test".into()), more: 1, at: 1765700000000, detail: true }],
                    ..Default::default()
                },
            }
        }
        "agent_report" => ServerMsg::AgentReport(kaava_ipc::hooks::AgentReport { session_id: 3, agent: Some("a1".into()), result: Some("Found 4 tables.".into()), result_bytes: 15, files: vec!["src/a.rs".into()], ..Default::default() }),
        "ask_detail" => ServerMsg::AskDetail { session_id: 3, ask: 4, text: Some("cd app && npm test".into()), cut: false },
        "hooks_status" => ServerMsg::HooksStatus(kaava_ipc::hooks::HooksStatus {
            on: true,
            listening: true,
            plugin: Some(kaava_ipc::hooks::PluginSeen { version: "0.1.0".into(), protocol: 1, at: 1765700000000 }),
            shipped: "0.1.0".into(),
            events: 9,
            tabs_without: 1,
            ..Default::default()
        }),
        "hooks_test" => ServerMsg::HooksTest(kaava_ipc::hooks::HooksTest { ran: true, exit: Some(0), ms: 7, arrived: true, error: None }),
        // Missions (kaava-native Step 2).
        "mission" => ServerMsg::Mission(kaava_ipc::missions::MissionInfo { id: 3, title: "Resume after restart".into(), title_from: kaava_ipc::missions::TitleFrom::Model, leads: vec![4], started_at: 1765700000000, last_at: 1765700000000, turns: 2, agents: 5, naming: false }),
        "mission_gone" => ServerMsg::MissionGone { id: 2 },
        "saving" => ServerMsg::Saving { trouble: None },
        "saving_disk_full" => ServerMsg::Saving { trouble: Some(kaava_ipc::SaveTrouble::DiskFull) },
        // A spawn's answer, with its request's id (found 2026-12-15).
        "answer" => ServerMsg::Answer { req: 7, msg: Box::new(ServerMsg::Error { message: r"folder C:\no\such does not exist".into() }) },
        // Kaava Remote's typing, answered by its id.
        "remote_input_ok" => ServerMsg::RemoteInputOk { id: "r1".into() },
        "remote_input_refused" => ServerMsg::RemoteInputRefused { id: "r2".into(), reason: kaava_ipc::RemoteRefusal::Changed },
        "view" => {
            use kaava_ipc::{PeekColour as C, PeekRun, PeekStyle, RemoteRow};
            ServerMsg::View(Box::new(kaava_ipc::RemoteView {
                session_id: 3,
                seq: 2,
                full: false,
                cols: 120,
                rows: 30,
                top: 512,
                phone: false,
                alt: false,
                mouse: true,
                cursor: Some([2, 29]),
                fast: false,
                styles: vec![PeekStyle(C::Default, C::Default, 0), PeekStyle(C::Index(2), C::Rgb(0x1b, 0x24, 0x38), 1)],
                changed: vec![RemoteRow { at: 541, runs: vec![PeekRun(0, 2, 0, "> ".into()), PeekRun(2, 4, 1, "test".into())], wrapped: false }, RemoteRow { at: 540, runs: vec![], wrapped: true }],
            }))
        }
        "sized" => ServerMsg::Sized { session_id: 3, cols: 49, rows: 36, phone: true },
        "sized_back" => ServerMsg::Sized { session_id: 3, cols: 148, rows: 42, phone: false },
        "size_refused" => ServerMsg::SizeRefused { session_id: 3, reason: kaava_ipc::RemoteRefusal::Asking },
        "workspace" => {
            use kaava_ipc::{RemoteProject, RemoteTab, RemoteWorkspace};
            ServerMsg::Workspace(RemoteWorkspace {
                projects: vec![
                    RemoteProject { id: "p1".into(), name: "shop".into(), folder: None, color: Some("teal".into()), tabs: vec![RemoteTab { session_id: 3, name: "Checkout form".into(), gives: vec![], critic: None }] },
                    RemoteProject { id: "other".into(), name: "Other".into(), folder: None, color: None, tabs: vec![] },
                ],
                ..RemoteWorkspace::default()
            })
        }
        "workspace_tasks" => {
            use kaava_ipc::{RemoteProject, RemoteSame, RemoteStage, RemoteTab, RemoteTask, RemoteWorkspace};
            let ready = RemoteTask {
                id: 12,
                session_id: Some(5),
                lead: Some(3),
                title: "Add tests for the cart".into(),
                agent: Some("codex".into()),
                stage: RemoteStage::Ready,
                why: None,
                files: 2,
                added: 40,
                removed: 3,
                same: vec![RemoteSame { title: "Rename the total".into(), files: vec!["src/cart.rs".into()] }],
                mark: Some("5f0c21aa9d3e7b64".into()),
                tree: None,
                copy: None,
            };
            let failed = RemoteTask { id: 13, session_id: None, lead: None, title: "Rename the total".into(), agent: None, stage: RemoteStage::Failed, why: Some("not a git repository".into()), files: 0, added: 0, removed: 0, same: vec![], mark: None, tree: None, copy: None };
            let tabs = vec![RemoteTab { session_id: 3, name: "Checkout form".into(), gives: vec!["codex".into(), "claude".into()], critic: None }];
            ServerMsg::Workspace(RemoteWorkspace { projects: vec![RemoteProject { id: "p1".into(), name: "shop".into(), folder: None, color: None, tabs }], tasks: vec![ready, failed], open: true, ..Default::default() })
        }
        "task_seen" => {
            let file = kaava_ipc::TaskFile { path: "src/cart.rs".into(), old_path: None, added: Some(1), removed: Some(0), kind: kaava_ipc::TaskFileKind::Changed };
            ServerMsg::TaskSeen { task: 12, changes: Some(Box::new(kaava_ipc::TaskChanges { files: vec![file], added: 1, diff: Some("+a\n".into()), ..Default::default() })), why: None, gone: false }
        }
        "task_seen_gone" => ServerMsg::TaskSeen { task: 13, changes: None, why: Some("its folder is gone".into()), gone: true },
        "task_given" => ServerMsg::TaskGiven { id: "t1".into(), task: Some(12), refused: None },
        "task_given_refused" => ServerMsg::TaskGiven { id: "t2".into(), task: None, refused: Some(kaava_ipc::RemoteRefusal::NoWindow) },
        "task_asked" => ServerMsg::TaskAsked { ask: 1, session_id: 3, agent: "codex".into(), text: "Add tests for the cart".into() },
        "workspace_duos" => {
            use kaava_ipc::{RemoteDuo, RemoteProject, RemoteTab, RemoteWorkspace};
            let tabs = vec![RemoteTab { session_id: 3, name: "Checkout form".into(), gives: vec![], critic: Some("codex".into()) }];
            let on = RemoteDuo { run: 1_798_420_000_001, tabs: vec![3, 4], on: true, words: "Claude builds, then Codex looks for problems".into(), more: None, at: None };
            let over = RemoteDuo { run: 1_798_420_000_000, tabs: vec![5, 6], on: false, words: "2 problems found, 1 fixed, 1 still disputed".into(), more: Some("Claude says above why it left one as it is.".into()), at: Some(1_798_420_060_000) };
            ServerMsg::Workspace(RemoteWorkspace { projects: vec![RemoteProject { id: "p1".into(), name: "shop".into(), folder: None, color: None, tabs }], duo: true, duos: vec![on, over], open: true, ..Default::default() })
        }
        "duo_started" => ServerMsg::DuoStarted { id: "d1".into(), refused: None, why: None },
        "duo_refused" => ServerMsg::DuoStarted { id: "d2".into(), refused: Some(kaava_ipc::RemoteRefusal::Failed), why: Some("Codex is still working. Start this once it is done.".into()) },
        "duo_asked" => ServerMsg::DuoAsked { ask: 1, session_id: 3, with: Some(4), kind: kaava_ipc::DuoKind::Discuss, text: "Is a queue better?".into() },
        "duo_stop_asked" => ServerMsg::DuoStopAsked { run: 1_798_420_000_001 },
        "tab_state" => ServerMsg::TabState { session_id: 3, agent: Some("claude".into()), state: Some(kaava_ipc::RemoteState::NeedsYou), since: 1_797_812_131_000, helpers: 0 },
        "tab_state_helpers" => ServerMsg::TabState { session_id: 3, agent: Some("claude".into()), state: Some(kaava_ipc::RemoteState::Done), since: 1_797_812_131_000, helpers: 2 },
        "tab_state_shell" => ServerMsg::TabState { session_id: 4, agent: None, state: None, since: 1_797_812_131_000, helpers: 0 },
        "last_answer" => ServerMsg::LastAnswer { session_id: 3, answer: Some(Box::new(kaava_ipc::RemoteAnswer { text: "**Two** tests are flaky.".into(), prompt: Some("Which tests are flaky?".into()), at: Some(1_797_812_131_000), cut: false })) },
        "talk" => ServerMsg::Talk {
            session_id: 3,
            talk: Some(Box::new(kaava_ipc::RemoteTalk {
                conv: "c1".into(),
                from: 0,
                to: 900,
                items: vec![
                    kaava_ipc::TalkItem::You { text: "Fix it".into(), at: Some(1_797_812_131_000), mid: false },
                    kaava_ipc::TalkItem::Did { id: "t1".into(), tool: "Bash".into(), what: Some("npm test".into()), about: Some("Run the tests".into()), at: None },
                    kaava_ipc::TalkItem::Ended { id: "t1".into(), state: kaava_ipc::TalkState::Failed },
                    kaava_ipc::TalkItem::Said { text: "One fails.".into(), at: None },
                    kaava_ipc::TalkItem::Noted { text: "Next, the fix.".into(), at: None },
                ],
                more: true,
            })),
        },
        "talk_step" => ServerMsg::TalkStep {
            session_id: 3,
            conv: "c1".into(),
            step: "t1".into(),
            detail: Some(Box::new(kaava_ipc::RemoteStep { output: "1 failed".into(), cut: true, changes: vec![kaava_ipc::RemoteChange { path: "src/app.ts".into(), diff: "-let a\n+let b".into(), cut: false }] })),
        },
        "sent_talk" => ServerMsg::SentTalk {
            session_id: 4,
            run: "task-1".into(),
            talk: Some(Box::new(kaava_ipc::RemoteTalk { conv: "task-1".into(), from: 0, to: 90, items: vec![kaava_ipc::TalkItem::Said { text: "One fails.".into(), at: None }], more: false })),
        },
        "photo_kept" => ServerMsg::PhotoKept { id: "p1".into(), photo: Some("20261229-160000-0a1b2c3d.jpg".into()), refused: None },
        "photo_refused" => ServerMsg::PhotoKept { id: "p2".into(), photo: None, refused: Some(kaava_ipc::RemoteRefusal::NoPhoto) },
        "sent_talk_none" => ServerMsg::SentTalk { session_id: 4, run: "task-9".into(), talk: None },
        "talk_step_none" => ServerMsg::TalkStep { session_id: 3, conv: "c1".into(), step: "t9".into(), detail: None },
        "shell_commands" => ServerMsg::ShellCommands {
            session_id: 3,
            shell: Some(Box::new(kaava_ipc::RemoteShell {
                run: "k1".into(),
                rev: 14,
                first: 2,
                commands: vec![
                    kaava_ipc::RemoteCommand {
                        n: 2,
                        line: Some("npm test".into()),
                        folder: Some("C:\\w".into()),
                        at: 1797812131000,
                        ended: Some(1797812134000),
                        code: Some(1),
                        screen: false,
                        cut: true,
                        cols: 120,
                        styles: vec![kaava_ipc::PeekStyle(kaava_ipc::PeekColour::Index(1), kaava_ipc::PeekColour::Default, 0)],
                        rows: vec![kaava_ipc::RemoteRow { at: 0, runs: vec![kaava_ipc::PeekRun(0, 8, 0, "1 failed".into())], wrapped: false }],
                    },
                    kaava_ipc::RemoteCommand { n: 3, line: None, folder: None, at: 1797812135000, ended: None, code: None, screen: true, cut: false, cols: 120, styles: vec![], rows: vec![] },
                ],
            })),
        },
        "shell_commands_none" => ServerMsg::ShellCommands { session_id: 4, shell: None },
        "talk_none" => ServerMsg::Talk { session_id: 4, talk: None },
        "last_answer_none" => ServerMsg::LastAnswer { session_id: 4, answer: None },
        "remote_started" => ServerMsg::RemoteStarted { id: "s1".into(), project: "p1".into(), session: Box::new(info(3, "S03 · Shell", Program::Shell, true, None)) },
        "remote_start_refused" => ServerMsg::RemoteStartRefused { id: "s2".into(), reason: kaava_ipc::RemoteRefusal::NoProject },
        "remote_unlocked" => ServerMsg::RemoteUnlocked { pin: true },
        "remote_locked" => ServerMsg::RemoteLocked { tries: 5 },
        "remote_pin_refused" => ServerMsg::RemotePinRefused { reason: kaava_ipc::PinRefusal::Wrong, tries: 4 },
        "links_told" => ServerMsg::LinksTold,
        "remote_off" => ServerMsg::RemoteOff,
        "card_turn" => ServerMsg::Card(Box::new(kaava_ipc::cards::ResultCard { session_id: 3, started_at: 5, finished_at: 9, ..Default::default() })),
        "card" => ServerMsg::Card(Box::new(kaava_ipc::cards::ResultCard {
            session_id: 3,
            agent: "a1".into(),
            name: "Fix the login".into(),
            started_at: 5,
            finished_at: 9,
            badge: kaava_ipc::cards::Badge::Unverified,
            why: kaava_ipc::cards::Why::EditsAfter { files: 2 },
            report: Some("Done.".into()),
            files: vec![kaava_ipc::cards::CardFile { path: "src/a.rs".into(), added: 4, removed: 1 }],
            files_n: 1,
            added: 4,
            removed: 1,
            checks: vec![kaava_ipc::cards::CardCheck { command: "cargo test".into(), tests: true, state: kaava_ipc::CheckState::Passed, passed: Some(12), failed: None }],
            tests_n: 1,
            ..Default::default()
        })),
        "remote_log" => ServerMsg::RemoteLog { entries: vec![kaava_ipc::RemoteDid { id: 1, at: 5, last: 6, count: 2, act: kaava_ipc::RemoteAct::Typed, phone: "iPhone".into(), tab: "server".into(), session_id: None }] },
        "remote_did" => ServerMsg::RemoteDid(kaava_ipc::RemoteDid { id: 2, at: 7, last: 7, count: 1, act: kaava_ipc::RemoteAct::Closed, phone: "iPhone".into(), tab: "server".into(), session_id: Some(3) }),
        "remote_phones" => ServerMsg::RemotePhones { names: vec!["iPhone".into()], pin: true },
        "remote_closed" => ServerMsg::RemoteClosed { session_id: 3 },
        "pc_use" => ServerMsg::PcUse { idle_ms: 300_000 },
        "view_refused" => ServerMsg::ViewRefused { session_id: 9, reason: kaava_ipc::RemoteRefusal::NoSession },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

/// Every `ServerMsg` tag, as serde's own derive knows them. Deserializing an unknown tag fails
/// with "unknown variant `x`, expected one of `welcome`, `spawned`, …", and that list is generated
/// from the enum. So a new variant joins the required set by itself: no count or list here to
/// keep up to date.
fn all_server_tags() -> BTreeSet<String> {
    let err = serde_json::from_value::<ServerMsg>(serde_json::json!({ "type": "-no such tag-" })).unwrap_err().to_string();
    let (_, expected) = err.split_once("expected").unwrap_or_else(|| panic!("unexpected serde error text: {err}"));
    // Backtick-quoted names sit at the odd positions after splitting on '`'.
    expected.split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

#[test]
fn serde_reports_every_server_tag() {
    // Guards the parsing above against a change in serde's error text.
    let tags = all_server_tags();
    for t in ["welcome", "spawned", "sessions", "attached", "kitty", "exited", "error"] {
        assert!(tags.contains(t), "{t} missing from {tags:?}");
    }
}

#[test]
fn server_messages_match_shared_fixture_in_both_directions() {
    let mut covered = BTreeSet::new();
    for e in entries(include_str!("../fixtures/server_msgs.json")) {
        let name = e["name"].as_str().unwrap();
        let want = expected(name);
        assert_eq!(serde_json::to_value(&want).unwrap(), e["json"], "{name}: serialize");
        assert_eq!(serde_json::from_value::<ServerMsg>(e["json"].clone()).unwrap(), want, "{name}: deserialize");
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // The repo messages have a fixture file of their own (tests/repo_contract.rs checks them).
    let repo: Value = serde_json::from_str(include_str!("../fixtures/repo_msgs.json")).unwrap();
    for e in repo["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the review messages (tests/review_contract.rs).
    let review: Value = serde_json::from_str(include_str!("../fixtures/review_msgs.json")).unwrap();
    for e in review["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So do the collision radar's (tests/radar_contract.rs).
    let radar: Value = serde_json::from_str(include_str!("../fixtures/radar_msgs.json")).unwrap();
    for e in radar["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have Peek's (tests/peek_contract.rs).
    let peek: Value = serde_json::from_str(include_str!("../fixtures/peek_msgs.json")).unwrap();
    for e in peek["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the composer's (tests/compose_contract.rs checks them).
    let compose: Value = serde_json::from_str(include_str!("../fixtures/compose_msgs.json")).unwrap();
    for e in compose["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the timeline's (tests/timeline_contract.rs checks them).
    let timeline: Value = serde_json::from_str(include_str!("../fixtures/timeline_msgs.json")).unwrap();
    for e in timeline["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the quota forecaster's (tests/usage_contract.rs checks them).
    let usage: Value = serde_json::from_str(include_str!("../fixtures/usage_msgs.json")).unwrap();
    for e in usage["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the Build Map's (tests/plan_contract.rs checks them).
    let plan: Value = serde_json::from_str(include_str!("../fixtures/plan_msgs.json")).unwrap();
    for e in plan["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the Build Map's timeline and evidence (tests/plan_m2_contract.rs).
    let plan_m2: Value = serde_json::from_str(include_str!("../fixtures/plan_m2_msgs.json")).unwrap();
    for e in plan_m2["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So has the planning files survey (tests/plan_survey_contract.rs).
    let survey: Value = serde_json::from_str(include_str!("../fixtures/plan_survey_msgs.json")).unwrap();
    for e in survey["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the radar's actions (tests/radar_actions_contract.rs).
    let actions: Value = serde_json::from_str(include_str!("../fixtures/radar_actions_msgs.json")).unwrap();
    for e in actions["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the timelines' switches (tests/timeline_keeps_contract.rs).
    let keeps: Value = serde_json::from_str(include_str!("../fixtures/timeline_keeps_msgs.json")).unwrap();
    for e in keeps["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the project binders' (tests/binders_contract.rs).
    let binders: Value = serde_json::from_str(include_str!("../fixtures/binders_msgs.json")).unwrap();
    for e in binders["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have launch profiles' and the key store's (tests/profiles_contract.rs).
    let profiles: Value = serde_json::from_str(include_str!("../fixtures/profiles_msgs.json")).unwrap();
    for e in profiles["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have push channels' and the trigger feed's (tests/push_contract.rs).
    let push: Value = serde_json::from_str(include_str!("../fixtures/push_msgs.json")).unwrap();
    for e in push["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have a project's model and effort's (tests/project_model_contract.rs).
    let project_model: Value = serde_json::from_str(include_str!("../fixtures/project_model_msgs.json")).unwrap();
    for e in project_model["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the phone companion's supervisor side's (tests/bridge_contract.rs).
    let bridge: Value = serde_json::from_str(include_str!("../fixtures/bridge_msgs.json")).unwrap();
    for e in bridge["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the agents' (tests/agents_contract.rs).
    let agents: Value = serde_json::from_str(include_str!("../fixtures/agents_msgs.json")).unwrap();
    for e in agents["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have start from phone's (tests/phone_start_contract.rs).
    // Playbooks and their runs (the controller plan, M2.2): their own file and contract test.
    let playbooks: Value = serde_json::from_str(include_str!("../fixtures/playbooks_msgs.json")).unwrap();
    for e in playbooks["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // Team Builder's (tests/team_contract.rs).
    let team: Value = serde_json::from_str(include_str!("../fixtures/team_msgs.json")).unwrap();
    for e in team["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    let starts: Value = serde_json::from_str(include_str!("../fixtures/phone_start_msgs.json")).unwrap();
    for e in starts["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have pairing's (tests/phone_pair_contract.rs).
    let pairing: Value = serde_json::from_str(include_str!("../fixtures/pair_msgs.json")).unwrap();
    for e in pairing["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So has the Tailscale check's (tests/phone_serve_contract.rs).
    let serve: Value = serde_json::from_str(include_str!("../fixtures/serve_msgs.json")).unwrap();
    for e in serve["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have Web Push's (tests/phone_push_contract.rs).
    let phone_push: Value = serde_json::from_str(include_str!("../fixtures/phone_push_msgs.json")).unwrap();
    for e in phone_push["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the conversation picker's (tests/conversations_contract.rs).
    let conversations: Value = serde_json::from_str(include_str!("../fixtures/conversations_msgs.json")).unwrap();
    for e in conversations["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the agent files' (tests/agent_files_contract.rs).
    let agent_files: Value = serde_json::from_str(include_str!("../fixtures/agent_files_msgs.json")).unwrap();
    for e in agent_files["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the Windows notification's (tests/os_notify_contract.rs).
    let os_notify: Value = serde_json::from_str(include_str!("../fixtures/os_notify_msgs.json")).unwrap();
    for e in os_notify["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the Chief of Staff's (tests/cos_contract.rs).
    let cos: Value = serde_json::from_str(include_str!("../fixtures/cos_msgs.json")).unwrap();
    for e in cos["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have Smart mode's (tests/smart_contract.rs).
    let smart: Value = serde_json::from_str(include_str!("../fixtures/smart_msgs.json")).unwrap();
    for e in smart["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have the change requests' and mockups' (tests/cos_change_contract.rs).
    let changes: Value = serde_json::from_str(include_str!("../fixtures/cos_change_msgs.json")).unwrap();
    for e in changes["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have New project's (tests/new_project_contract.rs).
    let created: Value = serde_json::from_str(include_str!("../fixtures/new_project_msgs.json")).unwrap();
    for e in created["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So has Run plan…'s (tests/plan_find_contract.rs).
    let found: Value = serde_json::from_str(include_str!("../fixtures/plan_find_msgs.json")).unwrap();
    for e in found["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have shell profiles' (tests/shell_contract.rs).
    let shell: Value = serde_json::from_str(include_str!("../fixtures/shell_msgs.json")).unwrap();
    for e in shell["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have ACP agents' (tests/acp_contract.rs).
    let acp: Value = serde_json::from_str(include_str!("../fixtures/acp_msgs.json")).unwrap();
    for e in acp["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // So have a task's in its own copy (tests/task_contract.rs).
    let task: Value = serde_json::from_str(include_str!("../fixtures/task_msgs.json")).unwrap();
    for e in task["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    // And agent teams' (tests/agent_teams_contract.rs).
    let teams: Value = serde_json::from_str(include_str!("../fixtures/agent_teams_msgs.json")).unwrap();
    for e in teams["server"].as_array().unwrap() {
        covered.insert(e["json"]["type"].as_str().unwrap().to_owned());
    }
    assert_eq!(covered, all_server_tags(), "every ServerMsg variant needs an entry in fixtures/server_msgs.json");
}

fn fixture_json(name: &str) -> Value {
    let all = entries(include_str!("../fixtures/server_msgs.json"));
    all.into_iter().find(|e| e["name"] == name).unwrap_or_else(|| panic!("no fixture entry {name}"))["json"].clone()
}

/// `SessionInfo` as protocol-v1 has it (kaava-native's copy): no `cwd`.
#[derive(Debug, PartialEq, serde::Deserialize)]
struct V1SessionInfo {
    session_id: u32,
    title: String,
    program: Program,
    alive: bool,
    exit_code: Option<u32>,
}

#[test]
fn a_protocol_v1_client_reads_a_session_that_has_a_cwd() {
    // SessionInfo has no `deny_unknown_fields`, so an added optional field breaks no older client.
    let session: V1SessionInfo = serde_json::from_value(fixture_json("spawned_cwd")["session"].clone()).unwrap();
    assert_eq!(session, V1SessionInfo { session_id: 1, title: "S01 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None });
    let ServerMsg::Sessions { sessions } = serde_json::from_value(fixture_json("sessions_cwd")).unwrap() else { panic!("not sessions") };
    assert_eq!(sessions[1].cwd.as_deref(), Some(r"\\server\share\x"));
}

#[test]
fn a_protocol_v1_client_reads_a_session_that_has_a_key() {
    let session: V1SessionInfo = serde_json::from_value(fixture_json("spawned_key")["session"].clone()).unwrap();
    assert_eq!(session, V1SessionInfo { session_id: 1, title: "S01 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None });
    let ServerMsg::Sessions { sessions } = serde_json::from_value(fixture_json("sessions_key")).unwrap() else { panic!("not sessions") };
    assert_eq!(sessions.iter().map(|s| s.key.as_deref()).collect::<Vec<_>>(), [Some(KEY_1), Some(KEY_2)]);
    assert!(serde_json::from_value::<Vec<V1SessionInfo>>(fixture_json("sessions_key")["sessions"].clone()).is_ok());
}

/// An older supervisor's session has no key: it reads as `None`, and a session without one is
/// sent without the field (not as null), so every message without a key reads exactly as before.
#[test]
fn a_session_from_an_older_supervisor_has_no_key_and_is_sent_without_one() {
    let ServerMsg::Spawned { session } = serde_json::from_value(fixture_json("spawned_cwd")).unwrap() else { panic!("not spawned") };
    assert_eq!(session.key, None);
    let back = serde_json::to_value(&session).unwrap();
    assert!(back.get("key").is_none(), "an absent key is left out, not sent as null: {back}");
    let mut wrong = fixture_json("spawned_key");
    wrong["session"]["key"] = serde_json::json!(5);
    assert!(serde_json::from_value::<ServerMsg>(wrong).is_err(), "a key that is not a string");
}

/// A restored session reads in a protocol-v1 client too (which never asks for one, but may be sent
/// a list by a newer supervisor's mistake): the field is additive.
#[test]
fn a_protocol_v1_client_reads_a_restored_session() {
    assert!(serde_json::from_value::<Vec<V1SessionInfo>>(fixture_json("sessions_restored")["sessions"].clone()).is_ok());
    let ServerMsg::Sessions { sessions } = serde_json::from_value(fixture_json("sessions")).unwrap() else { panic!("not sessions") };
    assert!(sessions.iter().all(|s| s.restored.is_none()), "a session from an older supervisor is not restored");
    let back = serde_json::to_value(&sessions[0]).unwrap();
    assert!(back.get("restored").is_none(), "an absent restored is left out, not sent as null: {back}");
}

/// Every restored screen state has its name, and an unknown one does not parse.
#[test]
fn restored_screens_have_the_names_the_frontend_switches_on() {
    for (screen, name) in [
        (SavedScreen::Saved, "saved"),
        (SavedScreen::None, "none"),
        (SavedScreen::Off, "off"),
        (SavedScreen::Expired, "expired"),
        (SavedScreen::Unreadable, "unreadable"),
        (SavedScreen::Damaged, "damaged"),
    ] {
        assert_eq!(serde_json::to_value(screen).unwrap(), serde_json::json!(name));
    }
    // A word this build doesn't know reads as `unknown` (the forward compatibility, crate docs: this was `is_err`).
    assert_eq!(serde_json::from_value::<SavedScreen>(serde_json::json!("lost")).unwrap(), SavedScreen::Unknown);
    for (mode, name) in [(RestoreMode::Nothing, "nothing"), (RestoreMode::Tabs, "tabs"), (RestoreMode::TabsAndScreens, "tabs_and_screens")] {
        assert_eq!(serde_json::to_value(mode).unwrap(), serde_json::json!(name));
    }
    // A restored session with no `lost` is not lost.
    let r: Restored = serde_json::from_value(serde_json::json!({"screen": "none"})).unwrap();
    assert_eq!(r, Restored { saved_at: None, screen: SavedScreen::None, lost: false });
}

#[test]
fn a_session_from_an_older_supervisor_has_no_cwd_and_is_sent_without_one() {
    let ServerMsg::Spawned { session } = serde_json::from_value(fixture_json("spawned")).unwrap() else { panic!("not spawned") };
    assert_eq!(session.cwd, None);
    let back = serde_json::to_value(&session).unwrap();
    assert!(back.get("cwd").is_none(), "an absent cwd is left out, not sent as null: {back}");
}

#[test]
fn output_frames_match_shared_fixture() {
    let fx = entries(include_str!("../fixtures/output_frames.json"));
    assert_eq!(fx.len(), 3);
    for e in fx {
        let name = e["name"].as_str().unwrap();
        let bytes = |k: &str| -> Vec<u8> { e[k].as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect() };
        let id = u32::try_from(e["session_id"].as_u64().unwrap()).unwrap();
        let (payload, frame) = (bytes("payload"), bytes("frame"));
        assert_eq!(encode_output(id, &payload), frame, "{name}: encode");
        assert_eq!(decode_output(&frame), Some((id, &payload[..])), "{name}: decode");
    }
}

#[test]
fn signals_leave_out_what_is_unknown_and_a_bell_that_did_not_ring() {
    // A session that set no title and rang no bell: only what is known is sent.
    let quiet = ServerMsg::Signals { session_id: 2, title: None, cursor_hidden: true, progress: None, agent: None, bell: false };
    assert_eq!(serde_json::to_value(&quiet).unwrap(), serde_json::json!({"type":"signals","session_id":2,"cursor_hidden":true}));
    // A client may be sent the bare minimum; whatever is absent is unknown (no title, no progress) or false.
    assert_eq!(
        serde_json::from_value::<ServerMsg>(serde_json::json!({"type":"signals","session_id":2})).unwrap(),
        ServerMsg::Signals { session_id: 2, title: None, cursor_hidden: false, progress: None, agent: None, bell: false }
    );
    assert_eq!(kaava_ipc::FEATURE_SIGNALS, "signals");
}

/// The Spy's fixture entries (the Spy plan, Task 4).
fn spy_expected(name: &str) -> ServerMsg {
    use kaava_ipc::{Child, ChildKind, ChildState, Folded, Lead, PlanCount, SpyState, ToolNow};
    let tool = |name: &str, target: &str, since: u64| ToolNow { name: name.into(), target: Some(target.into()), since, waiting: None };
    match name {
        "spy" => ServerMsg::Spy {
            session_id: 4,
            spy: Box::new(SpyState {
                lead: Lead { tool: Some(ToolNow { waiting: Some("permission prompt".into()), ..tool("PowerShell", "pnpm test", 1_795_579_544_076) }), tools: 14, ..Lead::default() },
                children: vec![
                    Child {
                        id: "a8f8f27e2f359095d".into(),
                        kind: ChildKind::Subagent,
                        name: "Answer 2+2 in one word".into(),
                        agent_type: Some("general-purpose".into()),
                        model: Some("claude-opus-5-5".into()),
                        effort: Some("high".into()),
                        goal: Some("Answer 2+2 in one word, nothing else.".into()),
                        state: ChildState::Working,
                        started_at: 1_795_579_541_470,
                        finished_at: None,
                        tools: 3,
                        last_tool: Some(tool("Edit", "src/reader/progress.ts", 1_795_579_550_000)),
                        depth: 1,
                        parent: None,
                        branch: None,
                        has_result: false,
                        tokens: None,
                        files_n: None,
                    },
                    Child {
                        id: "b1".into(),
                        kind: ChildKind::Subagent,
                        name: "Look at the tests".into(),
                        agent_type: None,
                        model: None,
                        effort: None,
                        goal: None,
                        state: ChildState::Done,
                        started_at: 1_795_579_542_000,
                        finished_at: Some(1_795_579_560_000),
                        tools: 2,
                        last_tool: None,
                        depth: 2,
                        parent: Some("a8f8f27e2f359095d".into()),
                        branch: Some("worktree-agent-b1".into()),
                        has_result: false,
                        tokens: None,
                        files_n: None,
                    },
                ],
                folded: Folded { done: 3, failed: 0, lost: 2 },
                plan: Some(PlanCount { done: 3, total: 7 }),
                sent: Vec::new(),
                jobs: vec![kaava_ipc::Job { id: "b5k2q9x1z".into(), tool: "Bash".into(), label: "Build the installer".into(), started_at: 1_795_579_546_000 }],
            }),
        },
        "spy_sent" => {
            let run = |id: &str, label: &str, state, started_at| kaava_ipc::SentRun { id: id.into(), agent: "codex".into(), label: label.into(), review: false, state, phase: None, started_at, finished_at: None, folder: None, conversation: None };
            let done = kaava_ipc::SentRun { phase: Some("done".into()), finished_at: Some(1_795_579_551_470), folder: Some(r"C:\work".into()), conversation: Some("c9".into()), ..run("task-1", "Fix the price", ChildState::Done, 1_795_579_541_470) };
            let review = kaava_ipc::SentRun { review: true, ..run("review-1", "Review working tree", ChildState::Working, 1_795_579_561_470) };
            ServerMsg::Spy { session_id: 4, spy: Box::new(SpyState { sent: vec![done, review], ..SpyState::default() }) }
        }
        "spy_empty" => ServerMsg::Spy { session_id: 5, spy: Box::default() },
        "spy_detail" => ServerMsg::SpyDetail { session_id: 4, child: "a8f8f27e2f359095d".into(), tools: vec![tool("Read", r"C:\work\src\main.ts", 1_795_579_545_000), tool("Edit", "src/reader/progress.ts", 1_795_579_550_000)] },
        "spies" => ServerMsg::Spies { spies: vec![kaava_ipc::SpyOf { session_id: 4, spy: SpyState { lead: Lead { tools: 2, ..Lead::default() }, ..SpyState::default() } }, kaava_ipc::SpyOf { session_id: 5, spy: SpyState::default() }] },
        other => panic!("no Spy entry {other}"),
    }
}

/// A client of the protocol before the Spy (kaava-native's copy, say) never asks for `spy` and
/// is never sent one; a child or tool it doesn't know reads as unknown, never a crash: each state
/// and kind has its name, and one this build doesn't know reads as `unknown` (the forward compatibility, crate docs:
/// it did not parse).
#[test]
fn the_spys_states_and_kinds_have_their_names() {
    use kaava_ipc::{ChildKind, ChildState};
    for (s, j) in [(ChildState::Working, "working"), (ChildState::Done, "done"), (ChildState::Failed, "failed"), (ChildState::Lost, "lost"), (ChildState::Unknown, "unknown")] {
        assert_eq!(serde_json::to_value(s).unwrap(), j);
    }
    for (k, j) in [(ChildKind::Subagent, "subagent"), (ChildKind::Teammate, "teammate")] {
        assert_eq!(serde_json::to_value(k).unwrap(), j);
    }
    assert_eq!(serde_json::from_value::<ChildState>(serde_json::json!("percent")).unwrap(), ChildState::Unknown);
    assert_eq!(serde_json::from_value::<ChildKind>(serde_json::json!("swarm")).unwrap(), ChildKind::Unknown);
    assert_eq!(kaava_ipc::FEATURE_SPY, "spy");
}