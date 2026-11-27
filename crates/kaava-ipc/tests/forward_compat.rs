//! Forward compatibility (the crate docs' section of that name): a value an enum doesn't name, in
//! a message a client reads, no longer fails the whole message. Each case takes a real message
//! from the fixtures (unchanged) and puts a word no build defines where one enum's value is:
//! - a forward-compatible enum reads it as `Unknown`, and the message, sent again, is the fixture
//!   with only that value now `"unknown"` (everything else kept);
//! - a strict one (a refusal, what a client sends, what decides an action, what a number is, the
//!   phone channel's) still fails the message.

use std::path::Path;

use kaava_ipc::{ClientMsg, PhoneServerMsg, Program, ServerMsg};
use serde_json::{Value, json};

/// A word no build of Kaava defines.
const NEW: &str = "added_in_a_later_build";

/// Fixture `name` in `file`'s `section` (`""` for a file that is a plain list).
fn fixture(file: &str, section: &str, name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(file);
    let all: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let list = if section.is_empty() { &all } else { &all[section] };
    list.as_array().unwrap_or_else(|| panic!("{file}: no section {section:?}")).iter().find(|e| e["name"] == name).unwrap_or_else(|| panic!("{file}: no {name}"))["json"].clone()
}

fn with(mut v: Value, ptr: &str, new: Value) -> Value {
    let shown = v.to_string();
    *v.pointer_mut(ptr).unwrap_or_else(|| panic!("no {ptr} in {shown}")) = new;
    v
}

#[derive(Clone, Copy)]
enum As {
    Server,
    Client,
    Phone,
}

/// Parsed as `kind`, and sent again.
fn round(kind: As, v: Value) -> Result<Value, serde_json::Error> {
    match kind {
        As::Server => serde_json::from_value::<ServerMsg>(v).map(|m| serde_json::to_value(m).unwrap()),
        As::Client => serde_json::from_value::<ClientMsg>(v).map(|m| serde_json::to_value(m).unwrap()),
        As::Phone => serde_json::from_value::<PhoneServerMsg>(v).map(|m| serde_json::to_value(m).unwrap()),
    }
}

/// (enum, fixture file, section, entry, pointer to its value).
type Case = (&'static str, &'static str, &'static str, &'static str, &'static str);

const FORWARD: &[Case] = &[
    ("Program", "server_msgs.json", "", "spawned", "/session/program"),
    ("SavedScreen", "server_msgs.json", "", "sessions_restored", "/sessions/0/restored/screen"),
    ("LinkState", "server_msgs.json", "", "link", "/link/state"),
    ("ChildKind", "server_msgs.json", "", "spy", "/spy/children/0/kind"),
    ("ChildState", "server_msgs.json", "", "spy", "/spy/children/1/state"),
    ("TimelineKind", "timeline_msgs.json", "server", "timeline", "/events/3/kind"),
    ("BaseKind", "review_msgs.json", "server", "review_shared", "/review/window/base_kind"),
    ("RiskKind", "review_msgs.json", "server", "review_shared", "/review/risks/0/kind"),
    ("ReviewState", "review_msgs.json", "server", "review_shared", "/review/state"),
    ("Missing", "review_msgs.json", "server", "review_unknown", "/review/asked/missing"),
    ("Place", "review_msgs.json", "server", "review_unknown", "/review/changes/place"),
    ("ChangesUnknown", "review_msgs.json", "server", "review_unknown", "/review/changes/unknown"),
    ("CollisionLevel", "radar_msgs.json", "server", "collision_both_edited", "/level"),
    ("ClearReason", "radar_msgs.json", "server", "collision_cleared", "/reason"),
    ("RepoOp", "repo_msgs.json", "server", "repo_conflict", "/repo/op"),
    ("CheckState", "repo_msgs.json", "server", "repo_checks", "/repo/checks/tests/state"),
    ("NoForecast", "usage_msgs.json", "server", "usage_estimate_no_ceiling", "/usage/five_hour/no_forecast"),
    ("UsageWarn", "usage_msgs.json", "server", "usage_learned_hit", "/usage/five_hour/warn"),
    ("HitWindow", "usage_msgs.json", "server", "usage_learned_hit", "/usage/five_hour/hit/window"),
    ("CeilingFrom", "usage_msgs.json", "server", "usage_learned_hit", "/usage/five_hour/ceiling/from"),
    ("OtherKind", "usage_msgs.json", "server", "usage_estimate_no_ceiling", "/usage/other/kinds/0"),
    ("BinderVia", "binders_msgs.json", "server", "membership", "/entries/0/via"),
    ("ReceiptState", "compose_msgs.json", "server", "receipt_cancelled", "/state"),
    ("TriggerKind", "push_msgs.json", "server", "trigger_done", "/kind"),
    ("PushState", "push_msgs.json", "server", "push_channels", "/channels/1/last/state"),
    ("TaskState", "plan_msgs.json", "server", "plan_full", "/plan/tasks/0/state"),
];

const STRICT: &[(As, Case)] = &[
    // Refusals: a client acts on them as told.
    (As::Server, ("ResumeRefusal", "server_msgs.json", "", "resume_refused_folder", "/reason")),
    (As::Server, ("BinderRefusal", "binders_msgs.json", "server", "binder_refused_empty", "/reason")),
    (As::Server, ("ProfileRefusal", "profiles_msgs.json", "server", "profile_refused", "/reason")),
    (As::Server, ("IsolateRefusal", "radar_actions_msgs.json", "server", "isolate_refused", "/reason")),
    (As::Server, ("ReviewRefusal", "bridge_msgs.json", "server", "review_refused_stale", "/reason")),
    (As::Server, ("ReceiptReason", "compose_msgs.json", "server", "receipt_skipped", "/reason")),
    (As::Phone, ("PhoneRefusal", "phone_msgs.json", "bridge", "phone_refused_update_pc", "/reason")),
    (As::Phone, ("ActRefusal", "phone_msgs.json", "bridge", "act_refused_not_allowed", "/reason")),
    // Start from phone's refusal (phone_start.rs).
    (As::Server, ("StartRefusal", "phone_start_msgs.json", "server", "start_refused_rate_limited", "/reason")),
    // What decides an action.
    (As::Server, ("RestoreMode", "server_msgs.json", "", "state_empty", "/restore_mode")),
    (As::Server, ("IsolateRung", "radar_actions_msgs.json", "server", "isolate_plan", "/rung")),
    (As::Server, ("IsolatePending", "radar_actions_msgs.json", "server", "isolate_pending", "/reason")),
    // What a number is.
    (As::Server, ("UsageSource", "usage_msgs.json", "server", "usage_exact_soon", "/usage/five_hour/source")),
    (As::Server, ("UsageUnit", "usage_msgs.json", "server", "usage_learned_hit", "/usage/five_hour/unit")),
    // A push channel's kind and level, which a client sends back.
    (As::Server, ("PushKind", "push_msgs.json", "server", "push_channels", "/channels/0/kind")),
    (As::Server, ("PushLevel", "push_msgs.json", "server", "push_channels", "/channels/0/level")),
    // What a client sends and the supervisor acts on.
    (As::Client, ("Role", "bridge_msgs.json", "client", "hello_bridge", "/role")),
    (As::Client, ("ResumeMode", "client_msgs.json", "", "resume_agent_folder", "/mode")),
    (As::Client, ("PushKeySlot", "push_msgs.json", "client", "push_key_token", "/slot")),
    (As::Client, ("PushKind", "push_msgs.json", "client", "push_key_token", "/kind")),
    // The phone channel's own, read by the PWA's parser only.
    (As::Phone, ("Transport", "phone_msgs.json", "bridge", "welcome_phone", "/transport")),
    (As::Phone, ("PcState", "phone_msgs.json", "bridge", "pc_asleep", "/state")),
];

/// A value this build doesn't know, in a forward-compatible enum, reads as `unknown`, and the
/// rest of the message is kept exactly.
#[test]
fn a_message_with_a_new_value_in_a_forward_compatible_enum_still_parses() {
    for &(e, file, section, name, ptr) in FORWARD {
        let good = fixture(file, section, name);
        assert_eq!(round(As::Server, good.clone()).unwrap_or_else(|err| panic!("{e}: the fixture itself: {err}")), good, "{e}: the fixture round-trips");
        assert_ne!(good.pointer(ptr), Some(&json!("unknown")), "{e}: {ptr} must hold a known value");
        let got = round(As::Server, with(good.clone(), ptr, json!(NEW))).unwrap_or_else(|err| panic!("{e} ({name} {ptr}): the message was dropped: {err}"));
        assert_eq!(got, with(good, ptr, json!("unknown")), "{e}: read as unknown, the rest kept");
    }
}

/// A value this build doesn't know, in a strict enum, still fails the message: it is never
/// guessed, nor turned into something a client could act on.
#[test]
fn a_new_value_in_a_strict_enum_still_fails_its_message() {
    for &(kind, (e, file, section, name, ptr)) in STRICT {
        let good = fixture(file, section, name);
        assert_eq!(round(kind, good.clone()).unwrap_or_else(|err| panic!("{e}: the fixture itself: {err}")), good, "{e}: the fixture round-trips");
        assert!(round(kind, with(good, ptr, json!(NEW))).is_err(), "{e} ({name} {ptr}): a new value was taken");
    }
}

/// The report's case (kaava-native M4): a third program type in a `sessions` list used to drop the
/// list, and every tab with it. Now that tab reads as `Unknown` and the others are as they were.
#[test]
fn a_third_program_type_keeps_the_rest_of_the_sessions_list() {
    let list = fixture("server_msgs.json", "", "sessions_restored");
    let n = list["sessions"].as_array().unwrap().len();
    assert!(n >= 2, "the fixture lists more than one session");
    let ServerMsg::Sessions { sessions } = serde_json::from_value(with(list.clone(), "/sessions/0/program", json!("codex"))).unwrap() else { panic!("not a sessions list") };
    assert_eq!(sessions.len(), n);
    assert_eq!(sessions[0].program, Program::Unknown);
    let ServerMsg::Sessions { sessions: before } = serde_json::from_value(list).unwrap() else { unreachable!() };
    assert_eq!(sessions[1..], before[1..], "the other tabs are untouched");
}

/// No `Unknown` is ever a value this build sends where it wasn't one before: each new one is only
/// what an unknown word reads as. (`TaskState`, `ChildState` and `HitWindow` had an `unknown` of
/// their own, sent as before.) A word that is a known value keeps reading as itself.
#[test]
fn known_words_still_read_as_themselves() {
    assert_eq!(serde_json::from_value::<Program>(json!("claude")).unwrap(), Program::Claude);
    assert_eq!(serde_json::from_value::<Program>(json!("shell")).unwrap(), Program::Shell);
    assert_eq!(serde_json::from_value::<kaava_ipc::plan::TaskState>(json!("unknown")).unwrap(), kaava_ipc::plan::TaskState::Unknown);
    assert_eq!(serde_json::from_value::<kaava_ipc::ChildState>(json!("lost")).unwrap(), kaava_ipc::ChildState::Lost);
    // Not a string at all is still no value.
    assert!(serde_json::from_value::<Program>(json!(3)).is_err());
    assert!(serde_json::from_value::<Program>(json!(null)).is_err());
}

/// Start from phone: its options are structs, so a field a later build adds is ignored and the
/// options still read; an act's basis is strict (a kind no build names is no act).
#[test]
fn start_from_phones_options_take_a_new_field_and_its_basis_stays_strict() {
    let good = fixture("phone_start_msgs.json", "server", "start_options_on");
    let mut more = good.clone();
    more["binders"][0]["colour"] = json!(NEW);
    more["later"] = json!(1);
    assert_eq!(round(As::Server, more).expect("a new field dropped the options"), good);
    let act = fixture("phone_start_msgs.json", "phone", "act_start");
    assert!(serde_json::from_value::<kaava_ipc::PhoneMsg>(act.clone()).is_ok());
    assert!(serde_json::from_value::<kaava_ipc::PhoneMsg>(with(act, "/based_on/kind", json!(NEW))).is_err(), "a new basis was taken");
}
