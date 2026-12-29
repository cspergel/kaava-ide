//! A Grok tab's last turn, from its transcript, for its result card (`agents::cards` has the rules).
//!
//! Its records say **no call's outcome** (`super::records`). So a test it ran is listed as one that ended,
//! never as passed or failed, and its card is never Verified or Contradicted; an edit is one it made, for
//! none is known to have failed. They do not tell an interruption either: such a turn has no closing words
//! here, and is not said to have failed. Its prompt's time is to the minute.
use crate::{
    agents::{
        cards::{Check, Edit, Found, counted, may_write},
        grok::records::{Said, Walk, change, edited},
        record::cap_line,
        transcript::Window,
    },
    checks::{CheckState, Outcome, Run, classify},
};

/// The last turn in `w`; `None`: its message is not in it, or may be one written again in its middle.
pub fn last_turn(w: &Window) -> Option<Found> {
    let mut walk = Walk::default();
    let mut out: Option<Found> = None;
    // Whether a turn's start is known for one: at the file's start, or after another turn.
    let mut known = !w.cut;
    for (at, line) in w.records().enumerate() {
        let said = walk.line(line);
        if said.iter().any(|s| matches!(s, Said::Told { answer: true, .. }))
            && let Some(f) = &mut out
        {
            f.seen.text = None;
        }
        for s in said {
            match s {
                Said::Asked { at: time, .. } => {
                    out = known.then(|| Found { started: time, ..Found::default() });
                    known = true;
                }
                Said::Told { text, answer } => {
                    known |= answer;
                    let Some(f) = &mut out else { continue };
                    f.ended = answer;
                    f.seen.text = Some(match f.seen.text.take() {
                        Some(before) if answer => format!("{before}\n\n{text}"),
                        _ => text,
                    });
                }
                Said::Call { id, name, input } => {
                    let Some(f) = &mut out else { continue };
                    f.ended = false;
                    if let Some(path) = edited(&name, &input) {
                        let (added, removed) = change(&input).map_or((0, 0), |d| counted(d.lines()));
                        f.seen.edits.push(Edit { call: id, at, path: path.to_owned(), added, removed, done: false });
                    } else if let Some(command) = input["command"].as_str() {
                        let found = classify(command);
                        if found.is_empty() && may_write(command) {
                            f.seen.writes.push(at);
                        }
                        for k in found {
                            let run = Run { call: id.clone(), kind: k.kind, runner: k.runner, command: cap_line(command), cwd: None, started: None, ended: None, outcome: Outcome { state: CheckState::Running, passed: None, failed: None, total: None } };
                            f.seen.checks.push(Check { call: id.clone(), at, run });
                        }
                    }
                }
                Said::Over(id) => {
                    let Some(f) = &mut out else { continue };
                    f.seen.edits.iter_mut().filter(|e| e.call == id).for_each(|e| e.done = true);
                    for c in f.seen.checks.iter_mut().filter(|c| c.call == id) {
                        c.run.outcome.state = CheckState::Finished;
                    }
                }
            }
        }
    }
    out
}
