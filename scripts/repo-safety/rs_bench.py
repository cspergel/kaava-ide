"""Benchmarks. B5 runs today: it measures git itself (the research's `lock_test.py` loop). B6 and B7
report git's share of isolate and remove, timed while the fixtures are built and cleaned. B1-B4 and
Kaava's shares of B6/B7 need the UI or the supervisor's repo watching, which don't exist yet: their
specs and the helpers they will use are here, marked NOT_RUNNABLE.
"""
from __future__ import annotations

import ctypes
import statistics
import threading
import time
from ctypes import wintypes
from pathlib import Path

from rs_common import GIT, Result, git_env, run
from rs_fixtures import Fixture

# ---------------------------------------------------------------- B5


def lock_loop(repo: Path, seconds: float, pollers: str) -> dict:
    """One 'agent' runs add + commit in a loop while two pollers run status back to back.
    pollers: 'none' (the agent alone), 'plain' (`git status`, optional locks on: what a careless
    watcher does) or 'nol' (`git --no-optional-locks status`: what Kaava's wrapper does)."""
    env = git_env()
    stop = time.time() + seconds
    stats = {"agent_ops": 0, "agent_lock_fail": 0, "agent_other_fail": 0, "poll_ops": 0, "poll_fail": 0}
    first_err: list[str] = []
    lock = threading.Lock()

    def agent():
        i = 0
        while time.time() < stop:
            i += 1
            p = repo / "src" / "d5" / f"agent{i % 7}.rs"
            p.write_bytes(f"// {i}\n".encode())
            # gc.auto=0: the point is index.lock; a detached auto-gc would outlive the loop.
            for args in (["-c", "gc.auto=0", "add", "-A"], ["-c", "gc.auto=0", "commit", "-q", "-m", f"c{i}"]):
                r = run([GIT, *args], cwd=repo, env=env, timeout=600)
                with lock:
                    stats["agent_ops"] += 1
                    if r.returncode != 0:
                        if "index.lock" in r.stderr:
                            stats["agent_lock_fail"] += 1
                            if not first_err:
                                first_err.append(r.stderr.strip().splitlines()[0].replace(str(repo), "<repo>"))
                        elif "nothing to commit" not in r.stdout + r.stderr:
                            stats["agent_other_fail"] += 1

    def poller():
        pre = ["--no-optional-locks"] if pollers == "nol" else []
        while time.time() < stop:
            r = run([GIT, *pre, "status", "--porcelain=v2", "--branch"], cwd=repo, env=env, timeout=600)
            with lock:
                stats["poll_ops"] += 1
                stats["poll_fail"] += r.returncode != 0

    threads = [threading.Thread(target=agent)]
    if pollers != "none":
        threads += [threading.Thread(target=poller), threading.Thread(target=poller)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    stats["first_error"] = first_err[0] if first_err else ""
    return stats


def b5(fx: Fixture, seconds: float, control_seconds: float = 20) -> Result:
    alone = lock_loop(fx.path, control_seconds, "none")
    plain = lock_loop(fx.path, seconds, "plain")
    nol = lock_loop(fx.path, seconds, "nol")

    def pct(s):
        return f"{s['agent_lock_fail']} of {s['agent_ops']} ({100 * s['agent_lock_fail'] / max(1, s['agent_ops']):.0f} %)"

    details = [
        f"agent alone ({control_seconds:.0f} s): {pct(alone)} index.lock failures",
        f"plain `git status` x2 ({seconds:.0f} s): {pct(plain)}; {plain['poll_ops']} polls",
        f"`--no-optional-locks` x2 ({seconds:.0f} s): {pct(nol)}; {nol['poll_ops']} polls",
    ]
    if plain["first_error"]:
        details.append(f"first error (plain): {plain['first_error'][:140]}")
    if plain["agent_lock_fail"] == 0:
        details.append("plain polling caused no failure at this size: the baseline has no teeth here")
    ok = nol["agent_lock_fail"] == 0 and alone["agent_lock_fail"] == 0
    return Result("B5", f"Lock contention, git level: {fx.name} ({fx.files} files)", "PASS" if ok else "FAIL",
                  "0 index.lock failures with --no-optional-locks pollers (research baseline: plain polling 81-127 of "
                  "370-438, 22-29 %; --no-optional-locks 0 of 470)",
                  details=details, numbers={"alone": alone, "plain": plain, "no_optional_locks": nol, "seconds": seconds},
                  needs="with Kaava watching the repo instead of the stand-in pollers: the supervisor's repo watching")


# ---------------------------------------------------------------- B6 / B7, git's share


def b6_b7_git(fx: Fixture, removes: list[float]) -> list[Result]:
    ref = {"small": (0.34, 0.19), "large": (11.0, 4.5)}.get(fx.name, (None, None))
    adds = fx.worktree_add_s
    out = []
    if adds:
        out.append(Result("B6g", f"Isolate, git's share (`git worktree add`): {fx.name}", "INFO",
                          f"Reference: Kaava's whole isolate must fit small <= 1.5 s, large with progress; research's git "
                          f"share {ref[0]} s" if ref[0] else "Reference for Kaava's isolate budget",
                          details=[f"{len(adds)} adds: median {statistics.median(adds):.2f} s, max {max(adds):.2f} s"],
                          numbers={"median_s": round(statistics.median(adds), 3), "max_s": max(adds), "n": len(adds)}))
    good = [r for r in removes if r is not None]
    if good:
        out.append(Result("B7g", f"Remove, git's share (`git worktree remove`, clean): {fx.name}", "INFO",
                          f"Reference: Kaava's safe-remove small <= 1 s, large with progress; research's git share "
                          f"{ref[1]} s" if ref[1] else "Reference for Kaava's remove budget",
                          details=[f"{len(good)} removes: median {statistics.median(good):.2f} s"],
                          numbers={"median_s": round(statistics.median(good), 3), "n": len(good)}))
    return out


# ---------------------------------------------------------------- not runnable yet

SPECS = [
    ("B1", "Warm project switch",
     "Five projects (fixtures), 2-3 live sessions each (10+). Switch 100 times by the rail and by keyboard; time from "
     "input to the first frame showing the target's terminal and status, from the UI's performance marks (as the "
     "terminal spike's benchmarks collect them). Count agent restarts and git spawns per switch (ETW or a process "
     "snapshot diff of git.exe children of the supervisor)",
     "P95 < 150 ms; 0 restarts; 0 synchronous git spawns on the switch path",
     "the project rail and per-project status in the desktop UI, with performance marks; the supervisor's status cache"),
    ("B2", "Idle cost of repo watching",
     "10 worktrees of large, no activity, 10 minutes. Supervisor CPU from GetProcessTimes (rs_bench.process_cpu_s) with "
     "watching on and off; git spawns per minute; wakeups",
     "<= 0.1 % of a core more than with watching off; <= 1 git spawn per worktree per 5 min",
     "the supervisor's repo watching (ReadDirectoryChangesW on the git dirs and worktrees, the safety poll) and a switch "
     "to turn it off"),
    ("B3", "Cost under agent activity",
     "rs_bench.edit_storm edits 1 file/s in each of 5 worktrees; one of them also runs npm install and cargo build",
     "Status refreshes <= 1 per worktree per 500 ms (debounced); watching <= 1 % of a core; the UI frame budget held",
     "the supervisor's repo watching with its debounce, and a count of status runs it can report"),
    ("B4", "Freshness",
     "Time from a file write, a git commit or a merge conflict to the project chip changing",
     "P95 <= 2 s (dirty, ahead/behind); <= 1 s (conflict, from MERGE_HEAD)",
     "the project status chips in the UI (or a supervisor event with a timestamp)"),
    ("B6", "Isolate time (Kaava)",
     "\"New isolated session\" and \"Isolate this session\" on small and large, click to a live prompt in the new "
     "worktree; UI responsiveness during it",
     "small <= 1.5 s; large shows progress and never blocks the UI thread (git's share: B6g)",
     "isolate in the supervisor and the UI"),
    ("B7", "Remove time (Kaava)",
     "Safe-remove of a clean worktree", "small <= 1 s; large with progress (git's share: B7g)",
     "the safe-remove flow"),
]


# Run by `harness.py watch` against the supervisor's own watcher (rs_watch.py), not by `run`.
WATCHED = {"B2", "B3", "B4"}


def not_runnable() -> list[Result]:
    return [Result(i, t, "SKIP" if i in WATCHED else "NOT_RUNNABLE", f"{how}. Pass: {crit}",
                   needs="`harness.py watch` runs it against Kaava's watcher (kaava-repo-watch)" if i in WATCHED else needs)
            for i, t, how, crit, needs in SPECS]


def process_cpu_s(pid: int) -> float:
    """Kernel + user CPU seconds of a running process (B2, B3), by PID; read-only access."""
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.OpenProcess.restype = wintypes.HANDLE
    h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        raise OSError(ctypes.get_last_error(), f"OpenProcess {pid}")
    try:
        c, e, kt, ut = (wintypes.FILETIME() for _ in range(4))
        if not k.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(kt), ctypes.byref(ut)):
            raise OSError(ctypes.get_last_error(), "GetProcessTimes")
        f = lambda t: (t.dwHighDateTime << 32 | t.dwLowDateTime) / 1e7  # noqa: E731
        return f(kt) + f(ut)
    finally:
        k.CloseHandle(h)


def edit_storm(worktrees: list[Path], seconds: float, per_second: float = 1.0) -> int:
    """B3's scripted agent: one file edited per second in each worktree. Returns the edit count."""
    stop, n = time.time() + seconds, 0
    while time.time() < stop:
        for wt in worktrees:
            p = wt / "src" / "d1" / "storm.rs"
            p.write_bytes(f"// {n}\n".encode())
            n += 1
        time.sleep(1 / per_second)
    return n
