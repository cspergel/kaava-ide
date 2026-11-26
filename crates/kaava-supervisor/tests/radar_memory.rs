//! Gate X5 of the radar plan: the touch index at its worst case, 20 sessions x 2 000 touched files
//! each (every file its own, so none is shared), holds at most 4 MiB. Measured by a counting
//! allocator (every byte the index asked the heap for, not an estimate), next to the index's own
//! estimate (`heap_bytes`), which must not under-count it by much.
use kaava_supervisor::radar::{
    index::{FILES_PER_SESSION, TouchIndex},
    path_key::PathKey,
};

// Only the counting allocator: `common/mod.rs` is the other test binaries' shared code.
mod common {
    pub mod alloc;
}

const MIB: usize = 1 << 20;

/// `sessions` sessions, each editing `files` files of its own (`C:\Repo\src\moduleSS\fileNNNNN.rs`,
/// 33 characters whole), every call answered.
fn filled(sessions: u32, files: usize) -> TouchIndex {
    let mut ix = TouchIndex::new();
    ix.add_root(r"C:\Repo", r"C:\Repo\.git");
    for s in 0..sessions {
        for i in 0..files {
            let p = format!(r"C:\Repo\src\module{s:02}\file{i:05}.rs");
            ix.edit_called(s, None, Some("t"), &PathKey::new(&p, None).unwrap(), 1_000);
            ix.edit_done(s, None, "t", 1_001, false);
        }
    }
    ix
}

/// X5 at its worst case: at most 4 MiB, and the estimate within 10 % of the real figure.
#[test]
fn twenty_sessions_of_2000_files_hold_at_most_4_mib() {
    let mut estimate = 0;
    let held = common::alloc::measure(|| {
        let ix = filled(20, FILES_PER_SESSION);
        assert_eq!(ix.len(), 40_000);
        estimate = ix.heap_bytes();
        ix
    });
    println!("X5: 20 x {FILES_PER_SESSION} files: {held} bytes held ({:.2} MiB), {estimate} estimated", held as f64 / MIB as f64);
    assert!(held <= 4 * MIB, "X5: the index holds {held} bytes ({:.2} MiB)", held as f64 / MIB as f64);
    assert!(estimate * 10 >= held * 9, "the estimate {estimate} under-counts the {held} bytes held");
}

/// The bound is per file: twice the files (40 sessions) is about twice the bytes, so a file costs
/// at most 4 MiB / 40 000 at any size, not only at the one measured.
#[test]
fn the_cost_per_file_holds_at_every_size() {
    for sessions in [1u32, 5, 13, 40] {
        let held = common::alloc::measure(|| filled(sessions, FILES_PER_SESSION));
        let files = sessions as usize * FILES_PER_SESSION;
        assert!(held * 40_000 <= 4 * MIB * files, "{sessions} sessions: {held} bytes for {files} files ({} a file)", held / files);
    }
}
