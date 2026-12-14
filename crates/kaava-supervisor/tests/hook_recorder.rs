//! The H14 recorder (crates/kaava-hook-record), run as Claude Code runs a command hook: by the fake
//! Claude (no real Claude), its `<exe>.hook` sidecar naming the recorder. Each event's JSON lands in
//! the folder named by KAAVA_HOOK_RECORD_DIR, once, a large one cut to the forwarder's cap; nothing
//! is written without the folder, or anywhere else.
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const RECORD: &str = env!("CARGO_BIN_EXE_kaava-test-hook-record");

fn run_fake(fake: &Path, work: &Path, record_dir: Option<&Path>, lines: &[&str]) {
    let mut c = Command::new(fake);
    c.current_dir(work).env_remove("KAAVA_HOOK_RECORD_DIR").env_remove("KAAVA_HOOK_PORT").env_remove("KAAVA_HOOK_TOKEN").env_remove("KAAVA_SESSION_ID");
    if let Some(d) = record_dir {
        c.env("KAAVA_HOOK_RECORD_DIR", d);
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut stdin = child.stdin.take().unwrap();
    let mut line = String::new();
    while !line.contains("fake-claude ready") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0);
    }
    for l in lines {
        writeln!(stdin, "{l}").unwrap();
        loop {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0);
            if line.contains("fake-claude hook ") {
                break;
            }
        }
    }
    writeln!(stdin, "exit").unwrap();
    let _ = child.wait();
}

#[test]
fn each_event_is_recorded_once_into_the_chosen_folder_only() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work, rec) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"), dir.path().join("rec"));
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work, &rec] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.hook", fake.display()), RECORD.as_bytes()).unwrap();

    // Without the folder named: nothing is written anywhere.
    run_fake(&fake, &work, None, &["hook Stop"]);
    assert_eq!(std::fs::read_dir(&rec).unwrap().count(), 0);

    run_fake(&fake, &work, Some(&rec), &["hook SubagentStart a1 Explore", "hook PermissionRequest Bash", "hook SessionStart clear", "hook-big PostToolUse 400000"]);
    let mut names: Vec<String> = std::fs::read_dir(&rec).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let has = |suffix: &str| names.iter().filter(|n| n.ends_with(suffix)).count();
    assert_eq!(has("-SubagentStart.json"), 1, "{names:?}");
    assert_eq!(has("-PermissionRequest.json"), 1);
    assert_eq!(has("-SessionStart.json"), 1);
    assert_eq!(has("-PostToolUse.cut.json"), 1, "a large one is cut and says so");
    assert!(names.contains(&"where.txt".to_owned()));
    assert_eq!(names.len(), 5, "nothing else: {names:?}");
    // The body as Claude Code sent it (the fake's documented shape), whole up to the cap.
    let perm = names.iter().find(|n| n.ends_with("-PermissionRequest.json")).unwrap();
    let body = std::fs::read_to_string(rec.join(perm)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["hook_event_name"], "PermissionRequest");
    assert_eq!(v["tool_name"], "Bash");
    let big = names.iter().find(|n| n.ends_with(".cut.json")).unwrap();
    assert_eq!(std::fs::metadata(rec.join(big)).unwrap().len(), 256 * 1024);
    // Nothing beside the folder: the work folder and the Claude folder hold no event file.
    assert!(std::fs::read_dir(&work).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".json")));
}
