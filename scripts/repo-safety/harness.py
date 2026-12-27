"""Kaava's repo-safety harness (docs/research/2026-11-24-repo-safety.md, "Proposed benchmark and
safety checks"; results and how to run: docs/plans/2026-11-26-repo-safety-harness.md).

    python -I scripts/repo-safety/harness.py list        every check and benchmark, with its pass criteria
    python -I scripts/repo-safety/harness.py static      the static checks only (S3a, S7, S2s, S5s, S5t, S1w, S1c, S1i): no git, no fixtures
    python -I scripts/repo-safety/harness.py selftest    the harness's own tests (scanners, junction-safe delete)
    python -I scripts/repo-safety/harness.py run         build the fixtures, run everything that runs today, delete the fixtures
    python -I scripts/repo-safety/harness.py clean       delete the fixtures, junction-safe (results are kept)
    python -I scripts/repo-safety/harness.py watch       S1, B2, B3, B4, B5 against Kaava's own repo watcher
                                                         (kaava-repo-watch; rs_watch.py has the options)

`run` options: --fixtures small,large,mono (mono only if the disk allows), --variants
junction,submodule,lfs,longpath,eol, --worktrees 1,5,10, --b5-seconds 60, --no-b5, --keep,
--git-wrapper <path> (the one module allowed to spawn git; default crates/kaava-supervisor/src/git.rs),
--strict (WIRE counts as a failure), --max-gb 15.

Everything is built under %TEMP%\\kaava-repo-safety\\ and nowhere else. Git runs with a sandboxed
GIT_CONFIG_GLOBAL; the system config is read as is. Exit code 0 when nothing FAILed.
"""
from __future__ import annotations

import argparse
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script's folder off sys.path
sys.dont_write_bytecode = True  # no __pycache__ in the repo

import rs_bench  # noqa: E402
import rs_checks  # noqa: E402
import rs_fixtures as fxm  # noqa: E402
import rs_static  # noqa: E402
import rs_watch  # noqa: E402
from rs_common import (FIXTURES, SANDBOX, SCRATCH, Result, check_scratch_root, disk_free_bytes,  # noqa: E402
                       ensure_sandbox, environment, hash_files, print_result, safe_rmtree, save_results)

GB = 1e9


def static_results(wrapper: str) -> list[Result]:
    return [rs_static.s3_grep(wrapper), rs_static.s7(), rs_static.s2_static(), rs_static.s5_static(), rs_static.s5_shortcut(),
            rs_static.wrapper_flags(wrapper), rs_static.s1_coverage(wrapper), rs_static.s1_init(wrapper)]


def cmd_list(_args) -> int:
    rows = [
        ("S1", "PASS/FAIL", rs_checks.S1_SCOPE),
        ("S1p", "PASS/FAIL", "porcelain `git --no-optional-locks diff --stat` leaves .git alone (it doesn't: use diff-index)"),
        ("S1w", "static", "the wrapper's flags and no porcelain diff, once git.rs exists"),
        ("S1c", "static", "every git.rs `Call` is an S1 read path with all its arguments (or exempt, with what covers it)"),
        ("S1i", "static", "the wrapper's writes are New project's `git init` (INIT_ARGS, decided 2026-11-29), called only from project_new.rs, and a task's copy's (TaskCall, approved 2026-12-26)"),
        ("S2", "PASS/FAIL", "hash bracket of the global/system/sandbox git config; S2s: static half"),
        ("S3a", "static", "git spawned only by the wrapper module"),
        ("S4d/S4f", "PASS/FAIL", "reparse-point detector; the junction fixture reproduces GfW #6545"),
        ("S5", "PASS/FAIL", "hash bracket of Claude files; S5s: the Claude link module never writes"),
        ("S5t", "static", "only notify/shortcut.rs write_link/remove_link write the Start-menu shortcut; nothing else names shell-link COM"),
        ("S6d", "PASS/FAIL", "line-ending-only detector on the planted commit"),
        ("S6i", "PASS/FAIL", "diff-index (the worktree against a commit) honours --ignore-cr-at-eol: the review's RV5 probe"),
        ("S7", "static", "no elevation, security or registry calls; manifests asInvoker"),
        ("B5", "PASS/FAIL", "index.lock failures: plain polling vs --no-optional-locks (git itself)"),
        ("B6g/B7g", "INFO", "git's share of isolate and remove"),
        ("S1 (watch)", "PASS/FAIL", "`watch`: " + rs_watch.S1W_CRIT),
        ("B2", "PASS/FAIL", "`watch`: idle, " + rs_watch.B2_CRIT),
        ("B3", "PASS/FAIL", "`watch`: storm, " + rs_watch.B3_CRIT),
        ("B4", "PASS/FAIL", "`watch`: freshness, " + rs_watch.B4_CRIT),
        ("B5 (watch)", "PASS/FAIL", "`watch`: " + rs_watch.B5W_CRIT),
    ]
    for r in rows:
        print(f"{r[0]:<9} {r[1]:<10} {r[2]}")
    print()
    for r in rs_checks.pending() + rs_bench.not_runnable():
        print_result(r)
        print(f"               pass: {r.criteria}")
    return 0


def cmd_static(args) -> int:
    results = static_results(args.git_wrapper)
    for r in results:
        print_result(r)
    return 1 if any(r.status == "FAIL" for r in results) else 0


def cmd_clean(_args) -> int:
    check_scratch_root()
    for p in (FIXTURES, SCRATCH / "outside", SANDBOX, SCRATCH / "selftest"):
        safe_rmtree(p)
    print(f"deleted fixtures under {SCRATCH} (results kept in {SCRATCH / 'results'})")
    return 0


def cmd_selftest(_args) -> int:
    import unittest

    import rs_selftest
    suite = unittest.defaultTestLoader.loadTestsFromModule(rs_selftest)
    ok = unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful()
    return 0 if ok else 1


class Run:
    def __init__(self, args):
        self.args = args
        self.results: list[Result] = []
        self.claude_fx_before: dict = {}
        self.claude_fx_after: dict = {}
        self.free_start = disk_free_bytes(SCRATCH)
        self.free_min = self.free_start

    def add(self, r: Result | list[Result]) -> None:
        for x in r if isinstance(r, list) else [r]:
            self.results.append(x)
            print_result(x)

    def note_disk(self) -> None:
        self.free_min = min(self.free_min, disk_free_bytes(SCRATCH))

    def drop(self, fx: fxm.Fixture) -> None:
        self.note_disk()
        self.claude_fx_after.update(hash_files(rs_checks.fixture_claude_files([fx])))
        if not self.args.keep:
            safe_rmtree(fx.path)

    def built(self, fx: fxm.Fixture) -> None:
        self.claude_fx_before.update(hash_files(rs_checks.fixture_claude_files([fx])))
        self.add(Result("FX", f"Fixture built: {fx.name} ({fx.files} files)", "INFO", "",
                        details=[", ".join(f"{k} {v}" for k, v in fx.timings.items())] + fx.notes,
                        numbers=dict(fx.timings)))

    # ------------------------------------------------------------ variants

    def variants(self) -> None:
        for v in self.args.variants:
            print(f"--- variant {v}", flush=True)
            if v == "junction":
                fx, link, sentinel = fxm.variant_junction()
                self.built(fx)
                self.add(rs_checks.s4_fixture(fx, link, sentinel))
                self.add(rs_checks.s1(fx, "junction variant", control=False))
            elif v == "submodule":
                fx = fxm.variant_submodule()
                self.built(fx)
                self.add(rs_checks.s1(fx, "submodule variant", control=True))
                safe_rmtree(FIXTURES / "v-submodule-origin") if not self.args.keep else None
            elif v == "lfs":
                fx = fxm.variant_lfs()
                if fx is None:
                    self.add(Result("S1", ".git untouched by reads: lfs variant", "SKIP",
                                    "as S1", needs="Git LFS (not installed; the harness never installs it)"))
                    continue
                self.built(fx)
                self.add(rs_checks.s1(fx, "lfs variant (a modified LFS file present)", control=False))
            elif v == "longpath":
                fx = fxm.variant_longpath()
                self.built(fx)
                self.add(rs_checks.s1(fx, "longpath variant", control=False))
            elif v == "eol":
                fx = fxm.variant_eol()
                self.built(fx)
                self.add(rs_checks.s6(fx))
                self.add(rs_checks.s6_index(fx))
                self.add(rs_checks.s1(fx, "eol variant", control=False))
            else:
                raise SystemExit(f"unknown variant {v}")
            self.drop(fx)

    # ------------------------------------------------------------ sizes

    def plan_sizes(self) -> list[str]:
        counts = max(self.args.worktrees) + 1
        sizes, total = [], 0.0
        free = disk_free_bytes(SCRATCH)
        for s in self.args.fixtures:
            est = fxm.estimate_bytes(s, counts)
            if total + est > self.args.max_gb * GB or free - (total + est) < 20 * GB:
                self.add(Result("FX", f"Fixture {s}", "SKIP",
                                f"estimated {est / GB:.1f} GB with {counts} checkouts",
                                needs=f"disk: {free / GB:.0f} GB free; the run keeps under {self.args.max_gb} GB "
                                      f"and 20 GB free"))
                continue
            sizes.append(s)
            total += est  # sizes run one after the other and are deleted, but stay conservative
        return sizes

    def size(self, s: str) -> None:
        print(f"--- fixture {s}", flush=True)
        fx = fxm.build_base(s, s)
        self.built(fx)
        try:
            stages = sorted(set(self.args.worktrees))
            for i, n in enumerate(stages):
                fxm.add_worktrees(fx, n)
                self.note_disk()
                self.add(rs_checks.s1(fx, f"{n} worktree{'s' if n != 1 else ''}", control=i == len(stages) - 1))
            self.add(rs_checks.s1_porcelain_diff(fx))
            if not self.args.no_b5:
                self.add(rs_bench.b5(fx, self.args.b5_seconds))
            # git's share of remove: the last worktrees are untouched (S1 dirties only wt1).
            removes = [fxm.remove_worktree_timed(fx, wt) for wt in list(fx.worktrees[1:])[-3:]]
            self.add(rs_bench.b6_b7_git(fx, removes))
        finally:
            self.drop(fx)

    def go(self) -> int:
        check_scratch_root()
        ensure_sandbox()
        env = environment()
        print(f"git: {env['git']}; lfs: {env['git_lfs']}; scratch {SCRATCH}; {env['disk_free_gb']} GB free", flush=True)
        s2_before = hash_files(rs_checks.s2_files())
        s5_user_before = hash_files(rs_checks.claude_user_files())
        self.add(static_results(self.args.git_wrapper))
        t0 = time.time()
        try:
            self.variants()
            for s in self.plan_sizes():
                self.size(s)
        finally:
            if not self.args.keep:
                safe_rmtree(SCRATCH / "outside")
                safe_rmtree(FIXTURES)
        self.add(rs_checks.s2_result(s2_before, hash_files(rs_checks.s2_files())))
        self.add(rs_checks.s5_result(s5_user_before, hash_files(rs_checks.claude_user_files()),
                                     self.claude_fx_before, self.claude_fx_after))
        self.add(rs_checks.pending())
        self.add(rs_bench.not_runnable())
        if not self.args.keep:
            safe_rmtree(SANDBOX)
        disk = {"free_start_gb": round(self.free_start / GB, 2), "free_min_gb": round(self.free_min / GB, 2),
                "peak_used_gb_approx": round((self.free_start - self.free_min) / GB, 2),
                "free_end_gb": round(disk_free_bytes(SCRATCH) / GB, 2), "minutes": round((time.time() - t0) / 60, 1)}
        out = save_results(self.results, env, {"disk": disk, "args": vars(self.args)})
        fails = [r for r in self.results if r.status == "FAIL" or (self.args.strict and r.status == "WIRE")]
        counts = {s: sum(1 for r in self.results if r.status == s) for s in
                  ("PASS", "FAIL", "SKIP", "WIRE", "NOT_RUNNABLE", "INFO")}
        print(f"\n{counts}; disk {disk}; results {out}", flush=True)
        return 1 if fails else 0


WATCH_CHECKS = ["s1", "b2", "b3", "b4", "b5"]


def cmd_watch(args) -> int:
    """S1, B2-B5 with Kaava's own watcher (rs_watch.py), each size built, checked and deleted."""
    check_scratch_root()
    ensure_sandbox()
    exe = rs_watch.find_watcher(args.watcher)
    results: list[Result] = []

    def add(r: Result) -> None:
        results.append(r)
        print_result(r)

    if exe is None:
        add(Result("W", "Kaava's repo watcher", "SKIP", "kaava-repo-watch runs the checks",
                   needs="cargo build -p kaava-supervisor --bin kaava-repo-watch (or --watcher <exe>)"))
        return 0
    env = environment()
    print(f"watcher {exe.name}; git: {env['git']}; scratch {SCRATCH}; {env['disk_free_gb']} GB free", flush=True)
    only = args.only or WATCH_CHECKS
    n = max(args.worktrees) if args.worktrees else 5
    try:
        for s in args.fixtures:
            est = fxm.estimate_bytes(s, n + 1)
            if est > args.max_gb * GB or disk_free_bytes(SCRATCH) - est < 20 * GB:
                add(Result("FX", f"Fixture {s}", "SKIP", f"estimated {est / GB:.1f} GB", needs="disk"))
                continue
            print(f"--- fixture {s} with {n} worktrees", flush=True)
            fx = fxm.build_base(f"w-{s}", s)
            try:
                fxm.add_worktrees(fx, n)
                if "s1" in only:
                    add(rs_watch.s1_watched(fx, exe))
                if "b2" in only:
                    add(rs_watch.b2(fx, exe, args.b2_seconds))
                if "b3" in only:
                    add(rs_watch.b3(fx, exe, args.b3_seconds))
                if "b5" in only:
                    add(rs_watch.b5_watched(fx, exe, args.b5_seconds))
                if "b4" in only:  # last: it commits and merges in the main checkout
                    add(rs_watch.b4(fx, exe, args.b4_trials))
            finally:
                if not args.keep:
                    safe_rmtree(fx.path)
    finally:
        if not args.keep:
            safe_rmtree(FIXTURES)
    out = save_results(results, env, {"args": vars(args), "watcher": exe.name})
    counts = {s: sum(1 for r in results if r.status == s) for s in ("PASS", "FAIL", "SKIP", "INFO")}
    print(f"\n{counts}; results {out}", flush=True)
    return 1 if any(r.status == "FAIL" for r in results) else 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("command", choices=["list", "static", "selftest", "run", "clean", "watch"])
    ap.add_argument("--watcher", help="watch: the kaava-repo-watch exe (default: the cargo target folders)")
    ap.add_argument("--only", type=lambda s: [x for x in s.split(",") if x], help="watch: some of s1,b2,b3,b4,b5")
    ap.add_argument("--b2-seconds", type=float, default=600)
    ap.add_argument("--b3-seconds", type=float, default=60)
    ap.add_argument("--b4-trials", type=int, default=20)
    ap.add_argument("--git-wrapper", default=rs_static.DEFAULT_WRAPPER)
    ap.add_argument("--fixtures", default="small,large,mono", type=lambda s: [x for x in s.split(",") if x])
    ap.add_argument("--variants", default=",".join(fxm.VARIANTS), type=lambda s: [x for x in s.split(",") if x])
    ap.add_argument("--worktrees", default="1,5,10", type=lambda s: [int(x) for x in s.split(",") if x])
    ap.add_argument("--b5-seconds", type=float, default=60)
    ap.add_argument("--no-b5", action="store_true")
    ap.add_argument("--keep", action="store_true", help="keep the fixtures (delete later with `clean`)")
    ap.add_argument("--strict", action="store_true")
    ap.add_argument("--max-gb", type=float, default=15)
    args = ap.parse_args()
    if args.command == "watch" and "--fixtures" not in sys.argv:
        args.fixtures = ["small"]
    if args.command == "watch" and "--worktrees" not in sys.argv:
        args.worktrees = [5]
    for s in args.fixtures:
        if s not in fxm.SIZES:
            ap.error(f"unknown fixture {s}")
    for c in args.only or []:
        if c not in WATCH_CHECKS:
            ap.error(f"unknown watch check {c}")
    return {"list": cmd_list, "static": cmd_static, "selftest": cmd_selftest, "clean": cmd_clean,
            "run": lambda a: Run(a).go(), "watch": cmd_watch}[args.command](args)


if __name__ == "__main__":
    sys.exit(main())
