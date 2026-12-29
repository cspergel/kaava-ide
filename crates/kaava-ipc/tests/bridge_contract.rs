//! The phone companion's messages' contract (the phone companion plan, §2.9 and §4): the supervisor
//! side's (`fixtures/bridge_msgs.json`) and the phone channel's (`fixtures/phone_msgs.json`), each
//! entry parsing to exactly the value here and serializing to exactly the entry; and the bridge
//! role's allow-list (`fixtures/bridge_allow.json`), held to every `ClientMsg` variant (gate PH8).
use std::collections::BTreeSet;

use kaava_ipc::{
    ActRefusal, BasedKind, BasedOn, ClientMsg, ComposeRefusal, FEATURE_BRIDGE_ROLE, FEATURE_REMOTE_LINK, NOT_ALLOWED_FOR_ROLE, PcState, PhoneMsg, PhoneRefusal, PhoneServerMsg, REFUSED_BY_PC, ReviewRefusal, Role, Rule, ServerMsg, Transport,
    bridge::{bridge_compose, remote_link_matches, rule},
};
use serde_json::Value;

fn fixture(raw: &str, side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(raw).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const BRIDGE: &str = include_str!("../fixtures/bridge_msgs.json");
const PHONE: &str = include_str!("../fixtures/phone_msgs.json");
const ALLOW: &str = include_str!("../fixtures/bridge_allow.json");

fn bridge_client(name: &str) -> ClientMsg {
    match name {
        "hello_bridge" => ClientMsg::Hello { token: "t0k".into(), role: Some(Role::Bridge) },
        "review_approve_seen_to" => ClientMsg::ReviewApprove { session_id: 2, seen_to: Some(1_764_166_800_000) },
        "compose_from_phone" => ClientMsg::Compose { id: "phone-1".into(), to: vec![2], text: "Please run the tests again".into(), hold: true },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn bridge_server(name: &str) -> ServerMsg {
    match name {
        "review_refused_stale" => ServerMsg::ReviewRefused { session_id: 2, reason: ReviewRefusal::Stale },
        "review_refused_unknown" => ServerMsg::ReviewRefused { session_id: 9, reason: ReviewRefusal::Unknown },
        "remote_link" => ServerMsg::RemoteLink { session_id: 3, url: "https://claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv".into() },
        "error_not_allowed" => ServerMsg::Error { message: NOT_ALLOWED_FOR_ROLE.into() },
        "error_refused_by_pc" => ServerMsg::Error { message: REFUSED_BY_PC.into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn phone(name: &str) -> PhoneMsg {
    let act = |id: &str, kind, rev, msg| PhoneMsg::Act { id: id.into(), based_on: BasedOn { kind, rev }, msg };
    match name {
        "hello_phone" => PhoneMsg::HelloPhone { v: 1, app_version: "0.0.1".into() },
        "act_approve" => act("a1", BasedKind::Review, 1_764_166_800_000, ClientMsg::ReviewApprove { session_id: 2, seen_to: None }),
        "act_interrupt" => act("a2", BasedKind::State, 7, ClientMsg::Interrupt { session_id: 3 }),
        "act_hold" => act("a3", BasedKind::State, 7, ClientMsg::SetHold { session_id: 3, on: true }),
        "act_release" => act("a4", BasedKind::State, 8, ClientMsg::SetHold { session_id: 3, on: false }),
        "act_compose" => act("a5", BasedKind::State, 4, ClientMsg::Compose { id: "phone-a5".into(), to: vec![2], text: "Please run the tests again".into(), hold: true }),
        "act_cancel_held" => act("a6", BasedKind::State, 5, ClientMsg::CancelHeld { id: "phone-a5".into(), session_id: 2 }),
        "ping" => PhoneMsg::Ping,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn phone_server(name: &str) -> PhoneServerMsg {
    let refused = |id: &str, reason| PhoneServerMsg::ActRefused { id: id.into(), reason };
    match name {
        "welcome_phone" => PhoneServerMsg::WelcomePhone {
            v: 1,
            pc_name: "Desk".into(),
            features: ["signals", "review", "collisions", "peek", "compose", "interrupt", "triggers", "bridge_role", "remote_link"].map(String::from).to_vec(),
            transport: Transport::Tailscale,
            pc: PcState::Awake,
        },
        "phone_refused_update_pc" => PhoneServerMsg::PhoneRefused { reason: PhoneRefusal::UpdatePc },
        "phone_refused_reload_app" => PhoneServerMsg::PhoneRefused { reason: PhoneRefusal::ReloadApp },
        "act_refused_stale" => refused("a2", ActRefusal::Stale),
        "act_refused_not_allowed" => refused("a9", ActRefusal::NotAllowed),
        "act_refused_not_connected" => refused("a3", ActRefusal::NotConnected),
        "rev" => PhoneServerMsg::Rev { session_id: 3, rev: 8 },
        "pc_asleep" => PhoneServerMsg::Pc { state: PcState::Asleep, at: 1_764_166_920_000 },
        "pc_awake" => PhoneServerMsg::Pc { state: PcState::Awake, at: 1_764_170_000_000 },
        "pong" => PhoneServerMsg::Pong,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug>(entries: Vec<(String, Value)>, want: impl Fn(&str) -> T) {
    assert!(!entries.is_empty());
    for (name, json) in entries {
        let got: T = serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, want(&name), "{name} parses");
        assert_eq!(serde_json::to_value(&got).unwrap(), json, "{name} serializes");
    }
}

#[test]
fn supervisor_side_messages_round_trip_the_fixtures() {
    round_trip(fixture(BRIDGE, "client"), bridge_client);
    round_trip(fixture(BRIDGE, "server"), bridge_server);
}

#[test]
fn phone_channel_messages_round_trip_the_fixtures() {
    round_trip(fixture(PHONE, "phone"), phone);
    round_trip(fixture(PHONE, "bridge"), phone_server);
}

#[test]
fn a_v1_client_is_unchanged_by_the_role_and_seen_to() {
    // Absent fields stay absent: every client today sends the same bytes as before.
    assert_eq!(serde_json::to_string(&ClientMsg::Hello { token: "t".into(), role: None }).unwrap(), r#"{"type":"hello","token":"t"}"#);
    assert_eq!(serde_json::to_string(&ClientMsg::ReviewApprove { session_id: 2, seen_to: None }).unwrap(), r#"{"type":"review_approve","session_id":2}"#);
    // A role this build doesn't know is no hello at all (never read as no role).
    assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"hello","token":"t","role":"admin"}"#).is_err());
}

#[test]
fn the_features_are_named() {
    assert_eq!(FEATURE_BRIDGE_ROLE, "bridge_role");
    assert_eq!(FEATURE_REMOTE_LINK, "remote_link");
}

/// Every `ClientMsg` variant, by its place in the enum: no wildcard, so a new variant doesn't
/// build until it is given a number here (and then the fixture must hold a message of it).
fn variant(m: &ClientMsg) -> usize {
    use ClientMsg as M;
    match m {
        M::Hello { .. } => 0, M::Spawn { .. } => 1, M::List => 2, M::Attach { .. } => 3, M::Detach { .. } => 4, M::Input { .. } => 5, M::Resize { .. } => 6, M::Kill { .. } => 7, M::Shutdown => 8, M::Focus { .. } => 9,
        M::Pause { .. } => 10, M::Resume { .. } => 11, M::WatchSignals => 12, M::LoadState { .. } => 13, M::SaveWindow { .. } => 14, M::SaveLayout { .. } => 15, M::SetSetting { .. } => 16, M::Flush => 17, M::SetSaveScreen { .. } => 18, M::SetProjectSaveScreens { .. } => 19,
        M::ClearSaved { .. } => 20, M::Reopen { .. } => 21, M::WatchLinks => 22, M::ResumeCheck { .. } => 23, M::ResumeAgent { .. } => 24, M::SpawnIsolated { .. } => 25, M::IgnoreWorktrees { .. } => 26, M::Brief { .. } => 27, M::WatchSpy => 28, M::SpyDetail { .. } => 29,
        M::WatchRepo { .. } => 30, M::UnwatchRepo { .. } => 31, M::RepoView { .. } => 32, M::ReviewOpen { .. } => 33, M::ReviewClose { .. } => 34, M::ReviewApprove { .. } => 35, M::WatchReviews => 36, M::WatchCollisions => 37, M::CollisionDismiss { .. } => 38, M::TouchedFiles { .. } => 39,
        M::PeekStart { .. } => 40, M::PeekStop { .. } => 41, M::Compose { .. } => 42, M::CancelHeld { .. } => 43, M::SendHeld { .. } => 44, M::TimelineOpen { .. } => 45, M::TimelineAt { .. } => 46, M::TimelineClose { .. } => 47, M::WatchUsage => 48, M::SetUsageSetting { .. } => 49,
        M::StatuslineSnippet => 50, M::WatchPlan { .. } => 51, M::UnwatchPlan { .. } => 52, M::PlanVersion { .. } => 53, M::Interrupt { .. } => 54, M::SetHold { .. } => 55, M::IsolateCheck { .. } => 56, M::Isolate { .. } => 57, M::TimelineKeeps { .. } => 58, M::SetTimelineKeeps { .. } => 59,
        M::WatchBinders => 60, M::SaveBinder { .. } => 61, M::SetBinderOpen { .. } => 62, M::MoveTab { .. } => 63, M::ForgetBinder { .. } => 64, M::WatchWorktrees { .. } => 65, M::UnwatchWorktrees { .. } => 66, M::Profiles => 67, M::ProfileSave { .. } => 68, M::ProfileDelete { .. } => 69,
        M::ProjectProfile { .. } => 70, M::SecretSet { .. } => 71, M::SecretDelete { .. } => 72, M::ProfileTemplates => 73, M::ProfileFolder { .. } => 74, M::WatchTriggers => 75, M::PushChannels => 76, M::PushSave { .. } => 77, M::PushKey { .. } => 78, M::PushTest { .. } => 79,
        M::Agents => 80, M::SpawnAgent { .. } => 81,
        // The Build Map's timeline, a task's files and its source (the controller plan, M2.6-M2.8).
        M::PlanHistory { .. } => 82, M::PlanTaskFiles { .. } => 83, M::SetPlanSource { .. } => 84,
        M::StartOptions => 85, M::StartSession(_) => 86, M::ResumeSession(_) => 87,
        // Playbooks and their runs (the controller plan, M2.2): every one refused.
        M::Playbooks => 88, M::PlaybookSave { .. } => 89, M::PlaybookDelete { .. } => 90, M::RunCheck { .. } => 91, M::RunStart { .. } => 92, M::RunSpawn { .. } => 93, M::RunSkip { .. } => 94, M::RunRetarget { .. } => 95, M::RunEnd { .. } => 96, M::WatchRuns => 97,
        // A project folder's planning files (planning presets for an existing project): refused.
        M::PlanSurvey { .. } => 98,
        // Kaava's conversation picker (the resume-ux lane): refused.
        M::Conversations { .. } => 99, M::ResumeIn { .. } => 100,
        // Studio's Describe reader (M2.5): refused.
        M::PlaybookReply { .. } => 101,
        // A project's model and effort, and the approved settings write: every one refused.
        M::ProjectModels { .. } => 102, M::ProjectModelSet { .. } => 103, M::ClaudeSettingPreview { .. } => 104, M::ClaudeSettingWrite { .. } => 105,
        // Pairing and the device list (Task 6): the desktop's alone, every one refused.
        M::PhoneDevices => 106, M::PairStart => 107, M::PairConfirm { .. } => 108, M::PairCancel { .. } => 109, M::PhoneRevoke { .. } => 110, M::PhoneUnpairAll => 111,
        // The Tailscale check (Task 7): refused.
        M::PhoneServe => 112,
        // Team Builder's Describe reader ("Decided 2026-11-27"): refused.
        M::TeamReply { .. } => 113,
        // Web Push (Task 10): the phone's own subscription (the bridge's role only), and Send test
        // (the desktop's alone).
        M::PhonePush(_) => 114, M::PhonePushTest { .. } => 115,
        // Per-agent subagent files ("Decided 2026-11-28"): an approval is the user's at the PC,
        // every one refused.
        M::AgentFiles { .. } => 116, M::AgentFilesPreview { .. } => 117, M::AgentFilesWrite { .. } => 118,
        // The Windows notification's switch and Start-menu shortcut (Task 9, "Decided 2026-11-28"):
        // the PC's alone, refused.
        M::OsNotifyStatus { .. } => 119, M::OsNotifyShortcut { .. } => 120,
        // The Chief of Staff (its plan, §5): refused by default, every one.
        M::CosFolder { .. } => 121, M::SetCosFolder { .. } => 122, M::WatchCos { .. } => 123, M::UnwatchCos { .. } => 124, M::QuestionsReply { .. } => 125, M::OfferDismiss { .. } => 126,
        // Smart mode's drill-down (Part S): refused.
        M::SpawnFacts { .. } => 127,
        // Agent teams (the controller plan, M3.1): a read of the PC's Claude folder, refused.
        M::WatchAgentTeams => 128, M::UnwatchAgentTeams => 129,
        // The Spy's batched states (SM1): refused.
        M::WatchSpyBatched => 130,
        // Change requests and mockups (their plan, §5): refused, every one.
        M::InboxStage { .. } => 131, M::InboxRemove { .. } => 132, M::ImageRead { .. } => 133, M::CaptureAllow { .. } => 134, M::Capture { .. } => 135, M::CaptureHand { .. } => 136,
        // A reader's features (CM-A1): refused until the phone reads the change-request plan.
        M::ClientFeatures { .. } => 137,
        // Shell profiles' suggestions (kaava_ipc::shell): refused.
        M::ShellSuggestions => 138,
        // ACP agents (the ACP plan, §4): refused, every one, until Task X8.
        M::AcpSessions => 139, M::AcpStart { .. } => 140, M::AcpWatch { .. } => 141, M::AcpUnwatch { .. } => 142, M::AcpPrompt { .. } => 143, M::AcpCancel { .. } => 144,
        M::AcpClose { .. } => 145, M::AcpSetMode { .. } => 146, M::AcpAuthenticate { .. } => 147, M::AcpAnswer { .. } => 148, M::AcpResume { .. } => 149, M::AcpList { .. } => 150,
        // New project (docs/plans/2026-11-29-new-project.md): a folder and `git init` on the PC: refused.
        M::ProjectCreate { .. } => 151,
        // Run plan… (the walkthrough): a read of a PC folder's plan files: refused.
        M::PlanFind { .. } => 152,
        // The hook feed (M8): labels read; reports, details, status and test refused.
        M::WatchHooks => 153, M::AgentReport { .. } => 154, M::AskDetail { .. } => 155, M::HooksStatus => 156, M::HooksTest => 157,
        // Missions (kaava-native Step 2): titles stay on the PC, every one refused.
        M::WatchMissions => 158, M::RenameMission { .. } => 159, M::MergeMissions { .. } => 160, M::SplitMission { .. } => 161,
        // A spawn wrapped for its answer's id (found 2026-12-15): the PC's own tabs, refused.
        M::Request { .. } => 162,
        // Kaava Remote: checked typing, its own rule.
        M::RemoteInput(_) => 163, M::ViewOpen { .. } => 164, M::ViewAck { .. } => 165, M::ViewClose { .. } => 166, M::SizeTake { .. } => 167, M::SizeRelease { .. } => 168, M::PcUse => 169,
        M::Workspace(_) => 170, M::WatchWorkspace => 171, M::LastAnswer { .. } => 172, M::RemoteStart { .. } => 173, M::RemoteClose { .. } => 174,
        M::RemoteDevice { .. } => 175, M::RemoteUnlock { .. } => 176, M::RemotePin { .. } => 177, M::RemoteLog { .. } => 178,
        M::WatchCards => 179,
        M::Talk { .. } => 180,
        M::ViewScroll { .. } => 181,
        M::TalkStep { .. } => 182,
        M::ShellCommands { .. } => 183,
        // A review by another model: refused.
        M::SpawnReview { .. } => 184,
        // A task in its own copy: refused.
        M::SpawnTask { .. } => 185, M::TaskLook { .. } => 186, M::TaskBring { .. } => 187, M::TaskRemove { .. } => 188,
        // From the phone: what a task changed, and a new one; the desktop's answer is refused.
        M::TaskSee { .. } => 189, M::TaskGive { .. } => 190, M::TaskTaken { .. } => 191,
        // What changed in a project: refused.
        M::Work { .. } => 192,
        // From the phone: a critique or a discussion, and its Stop; the desktop's answer is refused.
        M::DuoStart { .. } => 193, M::DuoTaken { .. } => 194, M::DuoStop { .. } => 195,
        // What a run a lead sent out did: refused.
        M::SentTalk { .. } => 196,
        // From the phone: a picture for a message to come.
        M::PhotoPut { .. } => 197,
    }
}
const VARIANTS: usize = 198;

/// `bridge_allow.json`'s messages and their expected rule.
pub fn allow_list() -> Vec<(ClientMsg, Rule)> {
    let raw: Value = serde_json::from_str(ALLOW).unwrap();
    raw["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (serde_json::from_value(e["json"].clone()).unwrap_or_else(|err| panic!("{}: {err}", e["json"])), serde_json::from_value(e["rule"].clone()).unwrap()))
        .collect()
}

#[test]
fn the_allow_list_holds_every_variant_and_only_the_plans_subset_is_allowed() {
    let list = allow_list();
    let seen: BTreeSet<usize> = list.iter().map(|(m, _)| variant(m)).collect();
    assert_eq!(list.len(), VARIANTS, "one message per variant");
    assert_eq!(seen, (0..VARIANTS).collect(), "every variant, once");
    // And by serde's own list of tags, so the count above can't drift from the enum.
    let err = serde_json::from_value::<ClientMsg>(serde_json::json!({ "type": "-no such tag-" })).unwrap_err().to_string();
    let tags: BTreeSet<String> = err.split_once("expected").unwrap().1.split('`').skip(1).step_by(2).map(str::to_owned).collect();
    let listed: BTreeSet<String> = list.iter().map(|(m, _)| serde_json::to_value(m).unwrap()["type"].as_str().unwrap().to_owned()).collect();
    assert_eq!(tags.len(), VARIANTS);
    assert_eq!(listed, tags);
    for (m, want) in &list {
        assert_eq!(rule(m), *want, "{m:?}");
    }
    let named = |r: Rule| -> BTreeSet<String> {
        list.iter().filter(|(_, got)| *got == r).map(|(m, _)| serde_json::to_value(m).unwrap()["type"].as_str().unwrap().to_owned()).collect()
    };
    // §2.9's table, by name: a change to the list is a change to the plan.
    let reads = ["list", "load_state", "watch_signals", "watch_links", "watch_hooks", "watch_spy", "spy_detail", "watch_reviews", "review_open", "review_close", "watch_collisions", "touched_files", "peek_start", "peek_stop", "watch_usage", "watch_triggers", "start_options", "watch_plan", "unwatch_plan"];
    assert_eq!(named(Rule::Read), reads.map(String::from).into_iter().collect());
    // Start from phone's two (the plan's "Decided 2026-11-27: start from phone"): through the supervisor's own checks.
    assert_eq!(named(Rule::Act), ["review_approve", "interrupt", "set_hold", "compose", "cancel_held", "start_session", "resume_session"].map(String::from).into_iter().collect());
    // Web Push (Task 10): the phone's own subscription, and nothing else is the role's own.
    assert_eq!(named(Rule::Own), ["phone_push", "remote_device"].map(String::from).into_iter().collect());
    // Kaava Remote (docs/design/phone-remote, section 10.6): its own messages, never plain `input`.
    assert_eq!(named(Rule::Drive), ["remote_input", "photo_put", "view_open", "view_ack", "view_scroll", "view_close", "size_take", "size_release", "pc_use", "watch_workspace", "last_answer", "talk", "talk_step", "shell_commands", "remote_start", "remote_close", "task_see", "task_give", "duo_start", "duo_stop", "watch_missions", "remote_unlock", "remote_pin"].map(String::from).into_iter().collect());
    for refused in ["hello", "attach", "input", "resize", "focus", "pause", "resume", "spawn", "spawn_isolated", "resume_agent", "resume_check", "reopen", "isolate", "kill", "shutdown", "send_held", "collision_dismiss", "set_setting", "save_layout", "clear_saved", "isolate", "push_key", "secret_set", "project_model_set", "claude_setting_preview", "claude_setting_write", "conversations", "resume_in", "phone_devices", "pair_start", "pair_confirm", "pair_cancel", "phone_revoke", "phone_unpair_all", "phone_serve", "phone_push_test", "agent_files", "agent_files_preview", "agent_files_write", "os_notify_status", "os_notify_shortcut", "cos_folder", "set_cos_folder", "watch_cos", "unwatch_cos", "questions_reply", "offer_dismiss", "spawn_facts", "watch_agent_teams", "unwatch_agent_teams", "watch_spy_batched", "inbox_stage", "inbox_remove", "image_read", "capture_allow", "capture", "capture_hand", "shell_suggestions", "acp_sessions", "acp_start", "acp_watch", "acp_unwatch", "acp_prompt", "acp_cancel", "acp_close", "acp_set_mode", "acp_authenticate", "acp_answer", "acp_resume", "acp_list", "project_create", "plan_find", "request", "workspace", "rename_mission", "merge_missions", "split_mission", "sent_talk"] {
        assert!(named(Rule::Refused).contains(refused), "{refused}");
    }
}

/// A shell profile's command (kaava_ipc::shell): the phone can't choose a program for the PC to
/// run. A spawn with one is refused for the bridge's role, as a plain spawn is, whatever it names.
#[test]
fn a_spawn_with_a_command_is_refused_for_the_bridge() {
    for command in [kaava_ipc::ShellCommand::new("cmd.exe", &["/c", "echo hi"]), kaava_ipc::ShellCommand::new(r"C:\Windows\System32\wsl.exe", &[])] {
        let m = ClientMsg::Spawn { program: kaava_ipc::Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: Some(Box::new(command)) };
        assert_eq!(rule(&m), Rule::Refused, "{m:?}");
    }
    let m: ClientMsg = serde_json::from_value(serde_json::json!({"type": "spawn", "program": "shell", "cwd": null, "cols": 80, "rows": 24, "command": {"exe": "ssh.exe", "args": ["host"]}})).unwrap();
    assert_eq!(rule(&m), Rule::Refused);
}

/// New project (docs/plans/2026-11-29-new-project.md): the phone can never make a folder on the PC
/// or have it run `git init`, with or without files, with or without git.
#[test]
fn project_create_is_refused_for_the_bridge() {
    for init_git in [true, false] {
        let m: ClientMsg = serde_json::from_value(serde_json::json!({"type": "project_create", "parent": "C:\\Work", "name": "x", "init_git": init_git})).unwrap();
        assert_eq!(rule(&m), Rule::Refused, "{m:?}");
    }
}

#[test]
fn the_compose_rules_and_the_link_shape_follow_their_fixtures() {
    let raw: Value = serde_json::from_str(BRIDGE).unwrap();
    for c in raw["compose_rule_cases"].as_array().unwrap() {
        let to: Vec<u32> = serde_json::from_value(c["to"].clone()).unwrap();
        let want: Option<ComposeRefusal> = serde_json::from_value(c["refused"].clone()).unwrap();
        assert_eq!(bridge_compose(&to, c["text"].as_str().unwrap(), c["hold"].as_bool().unwrap()).err(), want, "{c}");
    }
    for c in raw["remote_link_cases"].as_array().unwrap() {
        assert_eq!(remote_link_matches(c["url"].as_str().unwrap()), c["ok"].as_bool().unwrap(), "{c}");
    }
}
