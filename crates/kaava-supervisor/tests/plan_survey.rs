//! The planning files survey against real folders (planning presets for an existing project): git
//! history is asked through git.rs only (`rev-parse --verify -q HEAD`), leaves `.git` exactly as it
//! was, and is not asked at all for a folder that is not there. Scratch repositories only.
mod scratch_git;

use kaava_ipc::ServerMsg;
use kaava_supervisor::{git, plan_survey};
use scratch_git::{Repo, changes, root, snapshot};

#[test]
fn history_is_a_commit_read_through_git_rs_and_nothing_is_written() {
    let r = Repo::new(&[("src/a.rs", b"fn a() {}\n"), ("TODO.md", b"- [ ] b\n")]);
    r.touch(&["src/a.rs"]);
    let before = snapshot(&r.git_dir());
    let todo = std::fs::read(r.path.join("TODO.md")).unwrap();

    let ServerMsg::PlanSurvey { existing, history, files, .. } = plan_survey::reply(&r.path.to_string_lossy()) else { panic!("not a survey") };
    assert!(history && existing);
    assert_eq!(files.iter().map(|f| (f.path.as_str(), f.bytes)).collect::<Vec<_>>(), [("TODO.md", todo.len() as u64)]);
    // A folder under the repository's root has its history too.
    assert!(plan_survey::history(&r.path.join("src")));

    assert_eq!(changes(&before, &snapshot(&r.git_dir())), Vec::<String>::new(), ".git changed");
    assert_eq!(std::fs::read(r.path.join("TODO.md")).unwrap(), todo, "a planning file changed");

    // (One test: git's spawn counter is the process's, so nothing else here runs git meanwhile.)
    // A folder outside any repository has no history, and one that is not there asks git nothing.
    let d = tempfile::Builder::new().prefix("survey-").tempdir_in(root()).unwrap();
    std::fs::write(d.path().join("README.md"), "# New\n").unwrap();
    assert!(!plan_survey::history(d.path()));
    let ServerMsg::PlanSurvey { existing, history, files, .. } = plan_survey::reply(&d.path().to_string_lossy()) else { panic!("not a survey") };
    assert_eq!((existing, history, files.len()), (false, false, 0), "a skeleton outside git is a new project");

    let spawns = git::spawns();
    let gone = d.path().join("gone");
    let ServerMsg::PlanSurvey { existing, history, .. } = plan_survey::reply(&gone.to_string_lossy()) else { panic!("not a survey") };
    assert_eq!((existing, history), (false, false));
    assert_eq!(git::spawns(), spawns, "git asked about a folder that is not there");
}
