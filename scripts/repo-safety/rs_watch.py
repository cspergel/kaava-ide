"""The checks and benchmarks that need Kaava watching (the Spy and status bar plan, Task 0b): S1, B2,
B3, B4 and B5 against the supervisor's own repo watcher, run as `kaava-repo-watch` (the same hub,
the same git calls, no window, no sessions; crates/kaava-supervisor/src/bin/kaava-repo-watch.rs).

    harness.py watch [--fixtures small] [--worktrees 5] [--only s1,b2,b3,b4,b5] [--b2-seconds 600]
                     [--b3-seconds 60] [--b4-trials 20] [--b5-seconds 60] [--watcher <exe>] [--keep]

The watcher prints a JSON line per `repo` message it sends ({"t": unix ms, "repo": {...}}) and its
counters on `stats` (status runs, git spawns, file events seen, kept and woken on). Everything runs
under %TEMP%\\kaava-repo-safety\\ as the rest of the harness does.
"""
from __future__ import annotations

import json
import math
import os
import queue
import subprocess
import threading
import time
from pathlib import Path

from rs_bench import edit_storm, lock_loop, process_cpu_s
from rs_checks import lfs_cache, make_stale, snapshot
from rs_common import CREATE_NO_WINDOW, GIT, REPO, Result, diff_snapshots, git, git_env, run
from rs_fixtures import Fixture

EXE = "kaava-repo-watch.exe"


def find_watcher(explicit: str | None) -> Path | None:
    """The watcher binary: --watcher, else the cargo target folders this repo builds into."""
    if explicit:
        p = Path(explicit)
        return p if p.is_file() else None
    roots = [Path(os.environ["CARGO_TARGET_DIR"])] if os.environ.get("CARGO_TARGET_DIR") else []
    roots += [REPO / "target"]
    for r in roots:
        for profile in ("debug", "release"):
            p = r / profile / EXE
            if p.is_file():
                return p
    return None


class Watcher:
    """`kaava-repo-watch` over some folders, the first one shown. Its messages are collected as they
    come; `stats()` asks for its counters."""

    def __init__(self, exe: Path, folders: list[Path]):
        self.folders = [str(f) for f in folders]
        self.p = subprocess.Popen([str(exe), *self.folders], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True, encoding="utf-8", env=git_env(),
                                  creationflags=CREATE_NO_WINDOW)
        self.pid = self.p.pid
        self.msgs: list[dict] = []
        self.stats_q: queue.Queue = queue.Queue()
        self.lock = threading.Lock()
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self) -> None:
        for line in self.p.stdout:
            try:
                v = json.loads(line)
            except ValueError:
                continue
            if "stats" in v:
                self.stats_q.put(v["stats"])
            elif "repo" in v:
                with self.lock:
                    self.msgs.append({"t": v["t"], **v["repo"]})

    def send(self, cmd: str) -> None:
        self.p.stdin.write(cmd + "\n")
        self.p.stdin.flush()

    def stats(self, timeout: float = 30) -> dict:
        self.send("stats")
        return self.stats_q.get(timeout=timeout)

    def seen(self) -> int:
        with self.lock:
            return len(self.msgs)

    def wait_for(self, pred, after: int = 0, timeout: float = 120) -> dict | None:
        """The first message from index `after` on that passes `pred`, or None after `timeout`."""
        end = time.time() + timeout
        while time.time() < end:
            with self.lock:
                for m in self.msgs[after:]:
                    if pred(m):
                        return m
            time.sleep(0.01)
        return None

    def wait_all_known(self, timeout: float = 300) -> list[str]:
        """Waits for a first message about every folder; returns those that got none."""
        end = time.time() + timeout
        while time.time() < end:
            with self.lock:
                got = {m["path"] for m in self.msgs}
            missing = [f for f in self.folders if f not in got]
            if not missing:
                return []
            time.sleep(0.05)
        return missing

    def quit(self) -> None:
        if self.p.poll() is None:
            try:
                self.send("quit")
            except OSError:
                pass
            try:
                self.p.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.p.kill()  # our own child, by handle
                self.p.wait(timeout=30)


class LockSpy:
    """Polls for `index.lock` in each git folder every millisecond while it runs (N2)."""

    def __init__(self, git_dirs: list[Path]):
        self.paths = [d / "index.lock" for d in git_dirs]
        self.seen: list[str] = []
        self.stop = threading.Event()
        self.t = threading.Thread(target=self._run, daemon=True)
        self.t.start()

    def _run(self) -> None:
        while not self.stop.is_set():
            for p in self.paths:
                if p.exists() and str(p) not in self.seen:
                    self.seen.append(str(p))
            time.sleep(0.001)

    def end(self) -> list[str]:
        self.stop.set()
        self.t.join()
        return self.seen


def all_git_dirs(fx: Fixture) -> list[Path]:
    common = fx.path / ".git"
    wts = common / "worktrees"
    return [common, *([p for p in wts.iterdir() if p.is_dir()] if wts.exists() else [])]


def touch(checkout: Path, n: int = 20, ahead: float = 10) -> None:
    """Stale stat info, content unchanged: a build's or an editor's save."""
    t = time.time() + ahead
    for f in sorted((checkout / "src").rglob("*.rs"))[:n]:
        os.utime(f, (t, t))


def checkouts(fx: Fixture) -> list[Path]:
    return [fx.path, *fx.worktrees]


def skip(cid: str, title: str, crit: str, why: str) -> Result:
    return Result(cid, title, "SKIP", crit, needs=why)


# ---------------------------------------------------------------- S1 with Kaava watching

S1W_CRIT = ("The .git tree (path, size, mtime, hash; index mtime included) identical after Kaava's watcher watched "
            "every checkout through stale stat info, a real edit and an untracked file, with its statuses run; "
            "index.lock never seen")


def s1_watched(fx: Fixture, exe: Path) -> Result:
    title = f".git untouched by Kaava's watcher: {fx.name}, {len(fx.worktrees)} worktrees"
    make_stale(fx)
    before = snapshot(fx)
    spy = LockSpy(all_git_dirs(fx))
    w = Watcher(exe, checkouts(fx))
    try:
        missing = w.wait_all_known()
        s0 = w.stats()
        for c in checkouts(fx)[:2]:
            touch(c)
        # Each touched checkout's notice runs a status (debounced 400 ms).
        end = time.time() + 60
        while time.time() < end and w.stats()["statuses"] < s0["statuses"] + 2:
            time.sleep(0.2)
        time.sleep(1.5)
        s1 = w.stats()
    finally:
        w.quit()
    locks = spy.end()
    after = snapshot(fx)
    changes = [c for c in diff_snapshots(before, after) if not lfs_cache(c)]
    run([GIT, "status", "--porcelain=v2"], cwd=fx.path, env=git_env())
    ctl = diff_snapshots(after, snapshot(fx))
    nums = {"checkouts": len(checkouts(fx)), "entries_hashed": len(before), "changes": len(changes),
            "statuses": s1["statuses"], "statuses_after_touch": s1["statuses"] - s0["statuses"],
            "git_spawns": s1["git_spawns"], "events": s1["events"], "kept": s1["kept"],
            "control_plain_status_changes": len(ctl), "index_locks_seen": len(locks)}
    details = [f"{nums['checkouts']} checkouts watched, {s1['statuses']} statuses ({nums['statuses_after_touch']} after "
               f"the second touch), {s1['git_spawns']} git spawns, {s1['events']} file events ({s1['kept']} kept)"]
    details += [f"CHANGED: {c}" for c in changes[:12]] + [f"index.lock seen: {p}" for p in locks[:5]]
    details += [f"no first message for: {m}" for m in missing[:5]]
    details.append(f"control: plain `git status` changed {len(ctl)} entries{'' if ctl else ' -- no teeth here'}")
    ok = not changes and not locks and not missing and nums["statuses_after_touch"] >= 1
    if nums["statuses_after_touch"] < 1:
        details.append("the touch ran no status: the watcher never read the stale checkouts")
    return Result("S1", title, "PASS" if ok else "FAIL", S1W_CRIT, details=details, numbers=nums)


# ---------------------------------------------------------------- B2: idle

B2_CRIT = "<= 0.1 % of a core (the watcher process); <= 1 git spawn per worktree per 5 min, and 0 when no file time changed"


def b2(fx: Fixture, exe: Path, seconds: float) -> Result:
    w = Watcher(exe, checkouts(fx))
    try:
        missing = w.wait_all_known()
        time.sleep(5)  # the first statuses' tails
        c0, s0, t0 = process_cpu_s(w.pid), w.stats(), time.time()
        time.sleep(seconds)
        c1, s1, t1 = process_cpu_s(w.pid), w.stats(), time.time()
    finally:
        w.quit()
    n = len(checkouts(fx))
    pct = 100 * (c1 - c0) / (t1 - t0)
    spawns = s1["git_spawns"] - s0["git_spawns"]
    allowed = n * math.ceil((t1 - t0) / 300)
    nums = {"worktrees": n, "seconds": round(t1 - t0, 1), "cpu_pct_of_core": round(pct, 4), "cpu_s": round(c1 - c0, 3),
            "git_spawns": spawns, "allowed_spawns": allowed, "polls": s1["polls"] - s0["polls"],
            "polls_skipped": s1["polls_skipped"] - s0["polls_skipped"], "wakes": s1["wakes"] - s0["wakes"]}
    ok = pct <= 0.1 and spawns <= allowed and spawns == 0 and not missing
    details = [f"{n} checkouts of {fx.name}, {nums['seconds']} s idle: {pct:.4f} % of a core ({c1 - c0:.3f} s CPU), "
               f"{spawns} git spawns (allowed {allowed}; 0 expected: no file time changed), {nums['polls']} polls "
               f"({nums['polls_skipped']} skipped with no spawn), {nums['wakes']} file wakes"]
    details += [f"no first message for: {m}" for m in missing[:5]]
    return Result("B2", f"Idle cost of Kaava's watching: {fx.name}", "PASS" if ok else "FAIL", B2_CRIT,
                  details=details, numbers=nums)


# ---------------------------------------------------------------- B3: storm

B3_CRIT = ("<= 1 status per worktree per 500 ms; watching <= 1 % of a core (the watcher process); writes under "
           "target\\ and node_modules\\ wake nothing")


def build_writer(root: Path, stop: threading.Event, per_second: int = 400) -> list[int]:
    """A stand-in for `cargo build` and `pnpm install`: files written and rewritten under `target\\`
    and `node_modules\\` as fast as `per_second`. Returns [files written]."""
    n = [0]

    def go():
        dirs = [root / "target" / "debug" / "deps", root / "node_modules" / ".pnpm" / "pkg@1.0.0" / "node_modules" / "pkg"]
        for d in dirs:
            d.mkdir(parents=True, exist_ok=True)
        while not stop.is_set():
            for i in range(per_second // 10):
                (dirs[i % 2] / f"o{i}.bin").write_bytes(os.urandom(256))
                n[0] += 1
            time.sleep(0.1)

    threading.Thread(target=go, daemon=True).start()
    return n


def b3(fx: Fixture, exe: Path, seconds: float) -> Result:
    wts = checkouts(fx)[:5]
    w = Watcher(exe, wts)
    try:
        missing = w.wait_all_known()
        time.sleep(2)
        # The build alone first: it must wake nothing.
        s0, b0, bt0 = w.stats(), process_cpu_s(w.pid), time.time()
        stop = threading.Event()
        built = build_writer(wts[-1], stop)
        time.sleep(10)
        s1, b1, bt1 = w.stats(), process_cpu_s(w.pid), time.time()
        build_only = {"files": built[0], "kept": s1["kept"] - s0["kept"], "wakes": s1["wakes"] - s0["wakes"],
                      "statuses": s1["statuses"] - s0["statuses"], "events": s1["events"] - s0["events"],
                      "cpu_pct_of_core": round(100 * (b1 - b0) / (bt1 - bt0), 3)}
        # Then the storm, with the build still going.
        c0, t0 = process_cpu_s(w.pid), time.time()
        edits = edit_storm(wts, seconds)
        time.sleep(1.5)
        c1, s2, t1 = process_cpu_s(w.pid), w.stats(), time.time()
        stop.set()
    finally:
        w.quit()
    statuses = s2["statuses"] - s1["statuses"]
    bound = len(wts) * (math.floor(seconds / 0.5) + 2)
    pct = 100 * (c1 - c0) / (t1 - t0)
    nums = {"worktrees": len(wts), "seconds": seconds, "edits": edits, "statuses": statuses, "status_bound": bound,
            "statuses_per_worktree_per_s": round(statuses / len(wts) / (t1 - t0), 3), "cpu_pct_of_core": round(pct, 3),
            "build_only": build_only, "peak_in_flight": s2["peak_in_flight"], "overflows": s2["overflows"], "storms": s2["storms"]}
    ok = (statuses <= bound and pct <= 1.0 and build_only["kept"] == 0 and build_only["statuses"] == 0
          and not missing)
    details = [f"{len(wts)} checkouts, {edits} edits in {seconds:.0f} s with a build writing: {statuses} statuses "
               f"(bound {bound}: one per 500 ms each), {pct:.3f} % of a core, peak {s2['peak_in_flight']} git runs at once",
               f"the build alone, 10 s: {build_only['files']} files written, {build_only['events']} events seen, "
               f"{build_only['kept']} kept, {build_only['wakes']} wakes, {build_only['statuses']} statuses, "
               f"{build_only['cpu_pct_of_core']} % of a core"]
    # The watcher's CPU in the storm beyond the build's alone, per status run: its side of each git
    # spawn (git's own CPU is in git's process, not counted).
    per_status = (pct - build_only["cpu_pct_of_core"]) / 100 * (t1 - t0) / max(1, statuses) * 1000
    nums["watcher_cpu_ms_per_status"] = round(per_status, 2)
    details.append(f"of which the build's events {build_only['cpu_pct_of_core']} %, and about {per_status:.1f} ms of the "
                   f"watcher's CPU per status run (starting git and reading its output); edit storms begun: {s2['storms']}")
    details += [f"no first message for: {m}" for m in missing[:5]]
    return Result("B3", f"Cost of Kaava's watching under activity: {fx.name}", "PASS" if ok else "FAIL", B3_CRIT,
                  details=details, numbers=nums)


# ---------------------------------------------------------------- B4: freshness

B4_CRIT = "P95 <= 2 s (a write, a commit), <= 1 s (a conflict, from MERGE_HEAD), from the change to the watcher's message"


def p95(xs: list[float]) -> float | None:
    return sorted(xs)[max(0, math.ceil(0.95 * len(xs)) - 1)] if xs else None


def b4(fx: Fixture, exe: Path, trials: int) -> Result:
    repo = fx.path
    path = str(repo)
    w = Watcher(exe, [repo])
    lat = {"write": [], "commit": [], "conflict": []}
    misses: list[str] = []
    try:
        w.wait_all_known()
        last = w.wait_for(lambda m: m["path"] == path and m["repo"])

        def state(after: int, pred, what: str):
            m = w.wait_for(lambda m: m["path"] == path and m["repo"] and pred(m["repo"]), after, timeout=10)
            if m is None:
                misses.append(what)
            return m

        for i in range(trials):
            n = w.seen()
            untracked = last["repo"]["dirty"]["untracked"]
            t = time.time() * 1000  # each latency from just before the change began
            (repo / f"fresh-{i}.txt").write_bytes(b"x")
            m = state(n, lambda r, u=untracked: r["dirty"]["untracked"] == u + 1, f"write {i}")
            if m:
                lat["write"].append(m["t"] - t)
                last = m
            n = w.seen()
            head = last["repo"].get("head")
            t = time.time() * 1000
            git(["add", "-A"], repo)
            git(["commit", "-q", "-m", f"fresh {i}"], repo)
            m = state(n, lambda r, h=head: r.get("head") != h, f"commit {i}")
            if m:
                lat["commit"].append(m["t"] - t)
                last = m
        for i in range(min(5, trials)):
            f = repo / "src" / "d0" / "f0.rs"
            git(["checkout", "-q", "-b", f"side-{i}"], repo)
            f.write_bytes(f"// side {i}\n".encode())
            git(["commit", "-qam", f"side {i}"], repo)
            git(["checkout", "-q", "main"], repo)
            f.write_bytes(f"// main {i}\n".encode())
            git(["commit", "-qam", f"main {i}"], repo)
            n = w.seen()
            t = time.time() * 1000
            git(["merge", "-q", f"side-{i}"], repo, check=False)
            m = state(n, lambda r: r.get("op") == "merge", f"conflict {i}")
            if m:
                lat["conflict"].append(m["t"] - t)
            git(["merge", "--abort"], repo)
            n = w.seen()
            last = state(n, lambda r: r.get("op") is None, f"abort {i}") or last
        storms = w.stats()["storms"]
    finally:
        w.quit()
    p = {k: p95(v) for k, v in lat.items()}
    ok = storms == 0 and not misses and all(v is not None for v in p.values()) and p["write"] <= 2000 and p["commit"] <= 2000 and p["conflict"] <= 1000
    nums = {f"{k}_p95_ms": (round(v) if v is not None else None) for k, v in p.items()}
    nums.update({f"{k}_n": len(v) for k, v in lat.items()})
    nums["misses"] = misses
    nums["storms"] = storms
    details_storm = f"edit storms begun: {storms} (one worktree's edit-commit cycle must never start one)"
    details = [f"{k}: p95 {nums[f'{k}_p95_ms']} ms over {len(v)} (max {round(max(v)) if v else None} ms)" for k, v in lat.items()]
    details += [details_storm] + [f"no message within 10 s: {m}" for m in misses[:5]]
    return Result("B4", f"Freshness of Kaava's watching: {fx.name}", "PASS" if ok else "FAIL", B4_CRIT,
                  details=details, numbers=nums)


# ---------------------------------------------------------------- B5 with Kaava watching

B5W_CRIT = "0 index.lock failures of the agent's add + commit loop while Kaava's watcher watches every checkout"


def b5_watched(fx: Fixture, exe: Path, seconds: float) -> Result:
    w = Watcher(exe, checkouts(fx))
    try:
        w.wait_all_known()
        s0 = w.stats()
        stats = lock_loop(fx.path, seconds, "none")
        s1 = w.stats()
    finally:
        w.quit()
    statuses = s1["statuses"] - s0["statuses"]
    ok = stats["agent_lock_fail"] == 0 and stats["agent_ops"] > 0
    details = [f"agent ({seconds:.0f} s): {stats['agent_lock_fail']} index.lock failures of {stats['agent_ops']} ops, "
               f"{stats['agent_other_fail']} other failures; Kaava ran {statuses} statuses meanwhile"]
    if stats["first_error"]:
        details.append(f"first error: {stats['first_error'][:140]}")
    if statuses == 0:
        details.append("the watcher ran no status during the loop: no contention was possible")
    return Result("B5", f"Lock contention with Kaava watching: {fx.name}", "PASS" if ok and statuses > 0 else "FAIL",
                  B5W_CRIT, details=details, numbers={"agent": stats, "statuses": statuses, "seconds": seconds})
