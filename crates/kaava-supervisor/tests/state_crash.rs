//! Gate E5, first half: `state.db` survives being killed in the middle of its writes. 40 runs of
//! `kaava-test-state-writer` on one state folder, each ended by `TerminateProcess` (on this test's
//! own child handle) at a random 150-550 ms after it says it is ready to write. After each:
//! `integrity_check` is ok, and the two rows of every transaction agree (a torn transaction would
//! leave a slot whose rows disagree).
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;

const WRITER: &str = env!("CARGO_BIN_EXE_kaava-test-state-writer");
const RUNS: usize = 40;

fn hash(data: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h as i64
}

/// The highest sequence number committed, after checking the file and every slot's two rows.
fn check(dir: &Path, run: usize) -> i64 {
    let c = Connection::open(dir.join("state.db")).unwrap();
    let integrity: Vec<String> = c.prepare("PRAGMA integrity_check").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(integrity, ["ok"], "run {run}: the file is damaged");
    let tables: u32 = c.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('crash_meta', 'crash_data')", [], |r| r.get(0)).unwrap();
    if tables < 2 {
        return 0; // killed before its first transaction
    }
    let mut torn = Vec::new();
    let mut stmt = c
        .prepare("SELECT m.slot, m.seq, m.len, m.hash, d.seq, d.data FROM crash_meta m FULL OUTER JOIN crash_data d ON d.slot = m.slot")
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<Vec<u8>>>(5)?)))
        .unwrap();
    let mut max = 0;
    for row in rows {
        let (slot, seq, len, h, data_seq, data) = row.unwrap();
        let agrees = match (seq, len, h, data_seq, &data) {
            (Some(seq), Some(len), Some(h), Some(data_seq), Some(data)) => seq == data_seq && len == data.len() as i64 && h == hash(data),
            _ => false,
        };
        if !agrees {
            torn.push(format!("slot {slot:?}: meta seq {seq:?} len {len:?}, data seq {data_seq:?} len {:?}", data.as_ref().map(Vec::len)));
        }
        max = max.max(seq.unwrap_or(0));
    }
    assert!(torn.is_empty(), "run {run}: a transaction's rows disagree: {torn:?}");
    max
}

#[test]
fn killed_mid_write_forty_times_the_file_is_never_damaged_or_torn() {
    let dir = tempfile::tempdir().unwrap();
    let mut x = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    let (mut committed, mut runs_that_wrote, mut last) = (0, 0, 0);
    for run in 0..RUNS {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let after = Duration::from_millis(150 + x % 401);
        let mut child = Command::new(WRITER).arg(dir.path()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // The kill's moment is counted from the writer's `ready` (its store open, about to write),
        // not from the spawn: on a loaded machine starting the process and opening the file can
        // take most of 550 ms, and a kill then lands before the first transaction.
        let ready = {
            let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut line = String::new();
                let _ = tx.send(std::io::BufRead::read_line(&mut out, &mut line).map(|_| line));
                // Kept open (and drained) until the writer is gone, so it never fails on a closed pipe.
                let _ = std::io::copy(&mut out, &mut std::io::sink());
            });
            rx.recv_timeout(Duration::from_secs(60))
        };
        if !matches!(&ready, Ok(Ok(line)) if line.trim() == "ready") {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("run {run}: the writer never said ready ({ready:?}): {}", String::from_utf8_lossy(&out.stderr));
        }
        let started = Instant::now();
        while started.elapsed() < after {
            if let Some(status) = child.try_wait().unwrap() {
                let out = child.wait_with_output().unwrap();
                panic!("run {run}: the writer stopped by itself ({status:?}): {}", String::from_utf8_lossy(&out.stderr));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        child.kill().unwrap(); // TerminateProcess, on this test's own handle
        child.wait().unwrap();
        let max = check(dir.path(), run);
        assert!(max >= last, "run {run}: committed transactions went missing ({max} < {last})");
        if max > last {
            runs_that_wrote += 1;
        }
        committed += max - last;
        last = max;
    }
    // The kills must have landed while it wrote, not before it began.
    assert!(runs_that_wrote >= RUNS * 3 / 4, "only {runs_that_wrote} of {RUNS} runs committed anything");
    eprintln!("{RUNS} kills, {committed} transactions committed");
}
