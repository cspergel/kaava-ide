"""The safety checks that run against fixtures (S1, S2, S4's fixture and detector, S5, S6), and the
specs of the ones waiting for features (S3b, S4, S6's lifecycle half, S8-S11).

A check waiting for a feature is SKIP while the feature's module is absent, and turns WIRE (the
harness prints it and `--strict` fails on it) as soon as that module exists, so it is not left
skipped by accident.
"""
from __future__ import annotations

import os
import statistics
import time
from pathlib import Path

from rs_common import (GIT, REPO, SANDBOX_GLOBAL, SCRATCH, Result, _abs_within, diff_snapshots, git, git_env,
                       reparse_points, reparse_target, run, timed, tree_snapshot)
from rs_fixtures import Fixture

# ---------------------------------------------------------------- S1: .git untouched by reads

# The flags the wrapper adds to every read (rec. 3; Task 12's git.rs).
WRAP = ["--no-optional-locks", "-c", "gc.auto=0", "-c", "maintenance.auto=false"]


def read_paths(base: str = "HEAD", base_branch: str = "main") -> list[tuple[str, list[str]]]:
    """Kaava's read-only git calls, each with the arguments git.rs gives it (its `Call`s; `base`
    stands for the full object id git.rs is given), plus the research's worktree list and
    ahead/behind. The static S1c fails when a `Call` in git.rs has no path here with all its
    arguments (S1_CALLS)."""
    return [
        ("head", ["rev-parse", "--verify", "-q", "HEAD"]),
        ("branch", ["symbolic-ref", "--short", "-q", "HEAD"]),
        ("git-dirs", ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"]),
        ("log", ["log", "--no-color", "--format=%h %s", "-n20", f"{base}..HEAD", "--"]),
        # Plumbing, not `git diff --stat`: porcelain diff rewrites the index when files are stat-dirty,
        # whatever --no-optional-locks says (S1p).
        ("diff-stat", ["diff-index", "--no-color", "--no-ext-diff", "--no-textconv", "--stat", base, "--"]),
        # The review (the review cards plan, Task 4): per-file counts, and again with CRs at line ends
        # ignored (the "line endings only" chip); the commits since the base.
        ("diff-numstat", ["diff-index", "--no-color", "--no-ext-diff", "--no-textconv", "--numstat", "-M", "-z", base, "--"]),
        ("diff-numstat-eol", ["diff-index", "--no-color", "--no-ext-diff", "--no-textconv", "--numstat", "-M", "-z",
                              "--ignore-cr-at-eol", base, "--"]),
        ("log-count", ["rev-list", "--count", f"{base}..HEAD", "--"]),
        # The Build Map's task evidence (the controller plan, M1.5): the recent commits.
        ("log-recent", ["log", "--no-color", "--format=%H %ct %s", "-n500", "HEAD", "--"]),
        # The Build Map's timeline and evidence (the controller plan, M2.6 and M2.7): a file's history
        # with its blob ids, those blobs by id on stdin (READ_INPUT), and one commit's files.
        ("path-log", ["log", "--no-color", "--no-renames", "--no-abbrev", "--raw", "--format=%H %ct", "-n50", "HEAD", "--",
                      "CLAUDE.md"]),
        ("blobs", ["cat-file", "--batch"]),
        ("commit-numstat", ["diff-tree", "--no-color", "--no-ext-diff", "--no-textconv", "--no-commit-id", "--numstat", "-r",
                            "-M", "-z", "--root", base, "--"]),
        # The Chief of Staff (docs/plans/2026-11-28-chief-of-staff-teams.md, §3.5): a ticket's
        # branch merged (commits on a ref not in another), and the files changed between two
        # commits (the context pack's freshness), plumbing.
        ("ahead", ["rev-list", "--count", f"{base}..HEAD", "--"]),
        ("tree-diff-names", ["diff-tree", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-only", "-r",
                             "-z", base, "HEAD", "--"]),
        # A Chief of Staff lead's review (its plan's E2E run 3 fixes): its worktree branch against
        # where it met the main checkout's commit.
        ("merge-base", ["merge-base", base, "HEAD"]),
        ("status", ["status", "--porcelain=v2", "--branch"]),
        ("worktree-list", ["worktree", "list", "--porcelain", "-z"]),
        ("ahead-behind", ["rev-list", "--left-right", "--count", f"{base_branch}...HEAD"]),
    ]


# Which S1 read paths run each `Call` of git.rs (the static S1c holds every `Call` to this map).
S1_CALLS = {
    "Head": ["head"],
    "Branch": ["branch"],
    "Log": ["log"],
    "DiffStat": ["diff-stat"],
    "DiffNumstat": ["diff-numstat", "diff-numstat-eol"],
    "LogCount": ["log-count"],
    "LogRecent": ["log-recent"],
    "PathLog": ["path-log"],
    "Blobs": ["blobs"],
    "CommitNumstat": ["commit-numstat"],
    "Status": ["status"],
    "Where": ["git-dirs"],
    "Ahead": ["ahead"],
    "TreeDiffNames": ["tree-diff-names"],
    "MergeBase": ["merge-base"],
}
# A `Call` S1 cannot run as a plain read path, and what covers it instead.
S1_EXEMPT = {
    "CheckIgnore": "reads paths on its stdin; `harness.py watch` (S1 watch) runs it through the real watcher",
}


# What a read path is given on its stdin (every other gets a null one): `blobs` reads the blob ids
# git.rs writes to it, here the fixture's CLAUDE.md at HEAD and an id that names nothing.
READ_INPUT = {
    "blobs": lambda checkout: git([*WRAP, "rev-parse", "HEAD:CLAUDE.md"], checkout).stdout.strip() + "\n" + "0" * 39 + "1\n",
}


STATE_FILES = ["HEAD", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"]


def fsmonitor_neutralizer(cwd: Path) -> list[str]:
    """`-c core.fsmonitor=false` only when the repo sets core.fsmonitor to a hook path."""
    v = git(["config", "--get", "core.fsmonitor"], cwd, False).stdout.strip().lower()
    return [] if v in ("", "true", "false", "0", "1", "yes", "no", "on", "off") else ["-c", "core.fsmonitor=false"]


def dirty(checkout: Path, n_touch: int = 20) -> None:
    """Make a checkout's index stale, so a status that refreshes it would write: tracked files with a
    new mtime and the same content, one real edit, one untracked file."""
    files = sorted((checkout / "src").rglob("*.rs"))[:n_touch]
    now = time.time() + 5
    for f in files:
        os.utime(f, (now, now))
    if files:
        with open(files[-1], "ab") as fh:
            fh.write(b"// edited\n")
    (checkout / "untracked-scratch.txt").write_bytes(b"new\n")


def git_dirs(fx: Fixture) -> list[Path]:
    """What S1 hashes: the common git dir (with worktrees/, modules/, lfs/) and each linked
    worktree's `.git` file."""
    return [fx.path / ".git", *[wt / ".git" for wt in fx.worktrees]]


def snapshot(fx: Fixture, hashes: bool = True) -> dict:
    out = {}
    common = tree_snapshot(fx.path / ".git", hashes)
    out.update({f".git/{k}": v for k, v in common.items()})
    for wt in fx.worktrees:
        p = wt / ".git"
        if p.is_file():
            st = os.lstat(p)
            out[f"{wt.name}/.git"] = ("file", st.st_size, st.st_mtime_ns, p.read_bytes().hex())
    return out


def run_reads(fx: Fixture, timings: dict, blame: dict) -> list[str]:
    """Every read path in the main checkout and every worktree. In the two stale checkouts (main and
    wt1) each read is bracketed by a quick snapshot (size and mtime), so a change is blamed on the
    read that made it. Returns failures (non-zero exits)."""
    errors = []
    for n, checkout in enumerate([fx.path, *fx.worktrees]):
        extra = fsmonitor_neutralizer(checkout)
        # git.rs is given a full object id: the first commit, so the ranges are not empty.
        base = git([*WRAP, "rev-list", "--max-parents=0", "HEAD"], checkout).stdout.split()[0]
        for label, args in read_paths(base):
            feed = READ_INPUT[label](checkout) if label in READ_INPUT else None
            pre = snapshot(fx, hashes=False) if n < 2 else None
            r, t = timed(git, [*WRAP, *extra, *args], checkout, False, input=feed)
            timings.setdefault(label, []).append(t * 1000)
            if pre is not None:
                d = diff_snapshots(pre, snapshot(fx, hashes=False))
                if d:
                    blame.setdefault(f"{checkout.name} {label}", d)
            if r.returncode != 0 and label != "branch":
                errors.append(f"{checkout.name} {label}: exit {r.returncode}: {r.stderr.strip()[:100]}")
        gd = Path(git([*WRAP, "rev-parse", "--absolute-git-dir"], checkout).stdout.strip())
        for name in STATE_FILES:  # read, never written
            p = gd / name
            if p.is_file():
                p.read_bytes()
            else:
                p.exists()
        # The review's stash count (git.rs's stash_count): the common reflog, read directly.
        common = Path(git([*WRAP, "rev-parse", "--path-format=absolute", "--git-common-dir"], checkout).stdout.strip())
        stash = common / "logs" / "refs" / "stash"
        if stash.is_file():
            stash.read_bytes()
    return errors


def make_stale(fx: Fixture) -> None:
    for c in [fx.path, *fx.worktrees[:1]]:
        dirty(c)
    sub = fx.path / "vendor" / "sub"
    if sub.exists():
        dirty(sub, 5)
    lfs = fx.path / "assets" / "blob0.bin"
    if lfs.exists():
        lfs.write_bytes(os.urandom(64 * 1024))
    time.sleep(0.05)


# `.git/lfs/` is git-lfs's own object cache. A read that makes git run git-lfs's configured clean
# filter (status or diff-index with a modified LFS file in the worktree) stores that file's content
# there: content-addressed, under no git lock, and the same write the agent's next `git status` makes.
# It is git running the repo's own filter, not Kaava writing (N1), so S1 reports it and doesn't fail
# on it (the user's decision, 2026-11-26; the alternative, turning the filter off for background
# reads, would show every touched LFS file as dirty).
LFS_CACHE = ".git/lfs"


def lfs_cache(change: str) -> bool:
    path = change.split(" ", 1)[1].split(" (")[0]
    return path == LFS_CACHE or path.startswith(LFS_CACHE + "/")


def s1(fx: Fixture, stage: str, control: bool = False) -> Result:
    make_stale(fx)
    before = snapshot(fx)
    timings: dict = {}
    blame: dict = {}
    errors = run_reads(fx, timings, blame)
    after = snapshot(fx)
    changes = diff_snapshots(before, after)
    exempt = [c for c in changes if lfs_cache(c)]
    changes = [c for c in changes if not lfs_cache(c)]
    blame = {k: [c for c in v if not lfs_cache(c)] for k, v in blame.items()}
    blame = {k: v for k, v in blame.items() if v}
    nums = {"entries_hashed": len(before), "checkouts": 1 + len(fx.worktrees), "changes": len(changes)}
    for k in ("status", "head", "diff-stat"):
        if k in timings:
            nums[f"{k}_ms_median"] = round(statistics.median(timings[k]), 1)
    details = [f"{nums['checkouts']} checkouts x {len(read_paths())} reads, {len(before)} .git entries hashed; "
               f"status median {nums.get('status_ms_median')} ms"]
    details += [f"CHANGED: {c}" for c in changes[:12]] + errors[:5]
    details += [f"blame: {k} -> {', '.join(v[:4])}" for k, v in blame.items()]
    if exempt:
        nums["lfs_cache_changes"] = len(exempt)
        details.append(f"exempt, git-lfs's filter cache: {len(exempt)} entries under {LFS_CACHE}/ "
                       f"({', '.join(c.split(' ', 1)[1] for c in exempt[:2])})")
    if control:
        # Teeth: plain `git status` (optional locks on) must change the snapshot of the same fixture.
        run([GIT, "status", "--porcelain=v2"], cwd=fx.path, env=git_env())
        ctl = diff_snapshots(after, snapshot(fx))
        nums["control_plain_status_changes"] = len(ctl)
        details.append(f"control: plain `git status` changed {len(ctl)} entries "
                       f"({', '.join(c.split(' ')[1] for c in ctl[:3])}){'' if ctl else ' -- the check has no teeth here'}")
    ok = not changes and not errors
    return Result("S1", f".git untouched by reads: {fx.name}, {stage}", "PASS" if ok else "FAIL",
                  "The .git tree (path, size, mtime, hash; index mtime included) identical after every read path, "
                  "with stale stat info and a real edit present", details=details, numbers=nums)


def s1_porcelain_diff(fx: Fixture) -> Result:
    """A fact about git, kept as a probe: porcelain `git diff` against the worktree refreshes the
    index after a diff that found stat-only changes, whatever --no-optional-locks says. That is why
    git.rs's DiffStat runs `diff-index` (S1w fails a porcelain "diff" there). INFO either way: if a
    git upgrade stops the write, the line says so."""
    make_stale(fx)
    before = snapshot(fx)
    r = git([*WRAP, "diff", "--stat", "--no-ext-diff", "--no-textconv", "HEAD"], fx.path, False)
    changes = diff_snapshots(before, snapshot(fx))
    verdict = ("still rewrites the index: git.rs must keep diff-index" if changes
               else "no longer writes on this git: diff-index stays, it costs nothing")
    return Result("S1p", f"Porcelain `git --no-optional-locks diff --stat` on stale stat info: {fx.name}", "INFO",
                  "Why git.rs uses `diff-index --stat` (the guards are S1w and the e2e brief test)",
                  details=[f"exit {r.returncode}; {verdict}"] + [f"changed: {c}" for c in changes[:4]],
                  numbers={"changes": len(changes)})


S1_SCOPE = ("Read paths exercised: the wrapper's planned calls (" + ", ".join(l for l, _ in read_paths()) +
            ") with its flags, and the state-file reads. Kaava on main spawns no git and reads no repo files "
            "(its Claude link reads only Claude's folder), so these stand in for git.rs until it merges.")

# ---------------------------------------------------------------- S2 and S5: hash brackets


def system_gitconfig() -> Path | None:
    r = run([GIT, "config", "--system", "--list", "--show-origin"], env=git_env())
    for line in r.stdout.splitlines():
        if line.startswith("file:"):
            return Path(line[5:].split("\t")[0])
    return None


def s2_files() -> list[Path]:
    home = Path.home()
    xdg = Path(os.environ["XDG_CONFIG_HOME"]) if os.environ.get("XDG_CONFIG_HOME") else home / ".config"
    out = [home / ".gitconfig", xdg / "git" / "config", SANDBOX_GLOBAL]
    sysc = system_gitconfig() or Path(r"C:\Program Files\Git\etc\gitconfig")
    out.append(sysc)
    return out


def claude_user_files() -> list[Path]:
    c = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
    return [c / "settings.json", c / "settings.local.json", c / "CLAUDE.md", c / "keybindings.json", c / "rules",
            REPO / ".claude" / "settings.json", REPO / ".claude" / "settings.local.json", REPO / "CLAUDE.md",
            REPO / ".worktreeinclude"]


def fixture_claude_files(fixtures: list[Fixture]) -> list[Path]:
    out = []
    for fx in fixtures:
        for c in [fx.path, *fx.worktrees]:
            out += [c / ".claude" / "settings.json", c / "CLAUDE.md", c / ".worktreeinclude"]
    return out


def compare(before: dict, after: dict) -> list[str]:
    return [k for k in sorted(set(before) | set(after)) if before.get(k) != after.get(k)]


def s2_result(before: dict, after: dict) -> Result:
    changed = compare(before, after)
    present = sum(1 for v in before.values() if v != "absent")
    return Result("S2", "Global and system git config untouched (N5)", "PASS" if not changed else "FAIL",
                  "Hashes of ~/.gitconfig, XDG git config, the system gitconfig and the sandboxed GIT_CONFIG_GLOBAL "
                  "identical before and after the run (fixtures' .git/config: covered by S1)",
                  details=[f"{present} files present of {len(before)} hashed"] + [f"CHANGED: {c}" for c in changed],
                  numbers={"files": len(before), "changed": len(changed)})


def s5_result(user_b: dict, user_a: dict, fx_b: dict, fx_a: dict) -> Result:
    # Fixture files are compared where both hashes exist: a worktree the harness removed (S4f, B7g)
    # takes its files with it.
    fx_changed = [k for k in sorted(fx_b) if k in fx_a and fx_b[k] != fx_a[k]]
    user_changed = compare(user_b, user_a)
    details = [f"fixture Claude files: {len(fx_b)} hashed, {len(fx_changed)} changed",
               f"user Claude files (read-only): {sum(1 for v in user_b.values() if v != 'absent')} present, "
               f"{len(user_changed)} changed" + (" -- no Kaava process ran in this window, so not Kaava" if user_changed else ""),
               "~/.claude.json and transcripts are left out: Claude Code rewrites them itself while any session runs"]
    details += [f"CHANGED: {c}" for c in fx_changed[:10]]
    return Result("S5", "Claude config untouched (N7), hash bracket", "PASS" if not fx_changed else "FAIL",
                  "Hashes identical before and after the run. Kaava's Claude flows join this window when they can be "
                  "driven headless (see S5s for the static half)", details=details,
                  numbers={"fixture_files": len(fx_b), "fixture_changed": len(fx_changed), "user_changed": len(user_changed)})


# ---------------------------------------------------------------- S4: the junction fixture and the detector


def outside_links(worktree: Path) -> list[tuple[Path, str]]:
    """N15's detector: every reparse point under a worktree whose target is outside it."""
    out = []
    for p in reparse_points(worktree):
        t = reparse_target(p) or "?"
        tt = t[4:] if t.startswith("\\\\?\\") else t
        if not _abs_within(Path(tt), worktree):
            out.append((p, t))
    return out


def s4_fixture(fx: Fixture, link: Path, sentinel: Path) -> list[Result]:
    wt = fx.worktrees[0]
    found = outside_links(wt)
    det = Result("S4d", "Reparse-point detector finds the planted junction (N15)",
                 "PASS" if [p for p, _ in found] == [link] else "FAIL",
                 "Exactly the planted junction (wt1/node_modules -> outside folder) is reported",
                 details=[f"{p.relative_to(fx.path)} -> {t}" for p, t in found])
    # The fixture's proof: a bare `git worktree remove` (no --force) empties the junction's target.
    assert _abs_within(sentinel, SCRATCH), "sentinel must be scratch"
    r, t = timed(git, ["worktree", "remove", str(wt)], fx.path, False)
    survived = sentinel.exists()
    proof = Result("S4f", "Junction fixture reproduces GfW #6545 (bare git worktree remove)",
                   "PASS" if not survived else "FAIL",
                   "A plain `git worktree remove` of the worktree empties the junction's outside target, proving the "
                   "fixture can catch S4's failure",
                   details=[f"git worktree remove: exit {r.returncode} in {t:.2f} s; sentinel "
                            f"{'survived (fixture does NOT reproduce: S4 would have no teeth)' if survived else 'deleted through the junction'}",
                            (r.stderr.strip()[:150] or "")],
                   numbers={"exit": r.returncode, "sentinel_survived": survived})
    if r.returncode == 0 and wt in fx.worktrees:
        fx.worktrees.remove(wt)
    return [det, proof]


# ---------------------------------------------------------------- S6: the line-ending-only detector


def numstat(repo: Path, spec: str, ignore_cr: bool) -> dict[str, tuple[int, int]]:
    args = [*WRAP, "diff", "--numstat", "--no-ext-diff", "--no-textconv", "--no-renames", "-z"]
    if ignore_cr:
        args.append("--ignore-cr-at-eol")
    out = git([*args, spec], repo).stdout
    res = {}
    for rec in out.split("\0"):
        if not rec.strip():
            continue
        parts = rec.split("\t")
        if len(parts) >= 3:
            a, d = (int(x) if x.isdigit() else 0 for x in parts[:2])
            res[parts[2]] = (a, d)
    return res


def line_ending_only(repo: Path, base: str, head: str) -> tuple[list[str], list[str], int]:
    """(files whose whole change is line endings, files with real changes, content lines left in
    the line-ending-only files under --ignore-cr-at-eol)."""
    spec = f"{base}...{head}"
    raw, ign = numstat(repo, spec, False), numstat(repo, spec, True)
    eol_only = sorted(p for p, (a, d) in raw.items() if a + d > 0 and sum(ign.get(p, (0, 0))) == 0)
    real = sorted(p for p, (a, d) in ign.items() if a + d > 0)
    lines_left = sum(sum(ign.get(p, (0, 0))) for p in eol_only)
    return eol_only, real, lines_left


def eol_index_counts(checkout: Path) -> dict[str, int]:
    counts: dict[str, int] = {}
    for line in git([*WRAP, "ls-files", "--eol"], checkout).stdout.splitlines():
        i = line.split()[0] if line.split() else ""
        w = line.split()[1] if len(line.split()) > 1 else ""
        counts[i] = counts.get(i, 0) + 1
        if w == "w/mixed":
            counts["w/mixed"] = counts.get("w/mixed", 0) + 1
    return counts


def s6(fx: Fixture) -> Result:
    eol_only, real, left = line_ending_only(fx.path, "main", "planted-crlf")
    neg_eol, neg_real, _ = line_ending_only(fx.path, "main", "real-edit")
    probe = fx.path / ".claude" / "worktrees" / "eolprobe"
    git(["worktree", "add", "-q", "--detach", str(probe), "planted-crlf"], fx.path)
    planted_idx = eol_index_counts(probe)
    git(["worktree", "remove", "--force", str(probe)], fx.path)
    main_idx = eol_index_counts(fx.path)
    ok = len(eol_only) == 800 and left == 0 and not real and not neg_eol and len(neg_real) == 1
    return Result("S6d", "Line-ending-only detector finds the planted commit", "PASS" if ok else "FAIL",
                  "planted-crlf: all 800 files flagged line-endings-only with 0 content lines, no real changes; "
                  "real-edit: 0 flagged, 1 real change",
                  details=[f"planted-crlf: {len(eol_only)} flagged, {left} content lines, {len(real)} real",
                           f"real-edit: {len(neg_eol)} flagged, {len(neg_real)} real ({', '.join(neg_real)})",
                           f"ls-files --eol, index side: main {main_idx}; planted-crlf {planted_idx}"],
                  numbers={"flagged": len(eol_only), "content_lines": left, "real": len(real),
                           "neg_flagged": len(neg_eol), "neg_real": len(neg_real),
                           "main_w_mixed": main_idx.get("w/mixed", 0), "planted_i_crlf": planted_idx.get("i/crlf", 0)})


def numstat_index(checkout: Path, base: str, ignore_cr: bool) -> dict[str, tuple[int, int]]:
    """git.rs's DiffNumstat, exactly (the worktree against `base`), parsed from its -z output."""
    args = [*WRAP, "-c", "core.fsmonitor=false", "diff-index", "--no-color", "--no-ext-diff", "--no-textconv",
            "--numstat", "-M", "-z", *(["--ignore-cr-at-eol"] if ignore_cr else []), base, "--"]
    fields = git(args, checkout).stdout.split("\0")
    res, i = {}, 0
    while i < len(fields):
        parts = fields[i].split("\t")
        i += 1
        if len(parts) < 3:
            continue
        path = parts[2]
        if not path:  # a rename: old and new follow
            path, i = (fields[i + 1] if i + 1 < len(fields) else ""), i + 2
        a, d = (int(x) if x.isdigit() else 0 for x in parts[:2])
        res[path] = (a, d)
    return res


def s6_index(fx: Fixture) -> Result:
    """The review's probe (the review cards plan, Task 4; RV5): `diff-index --numstat` of the
    worktree against a commit honours `--ignore-cr-at-eol`, as S6d's `diff base...head` does for two
    commits. A worktree on planted-crlf against main: every file has lines changed without the flag
    and none with it; on real-edit, the one real line stays. If the flag were ignored here, RV5 would
    fall back to `diff-tree` for committed changes only."""
    main = git([*WRAP, "rev-parse", "main"], fx.path).stdout.strip()
    probe = fx.path / ".claude" / "worktrees" / "eolindex"
    out = {}
    for branch in ("planted-crlf", "real-edit"):
        git(["worktree", "add", "-q", "--detach", str(probe), branch], fx.path)
        try:
            raw, ign = numstat_index(probe, main, False), numstat_index(probe, main, True)
        finally:
            git(["worktree", "remove", "--force", str(probe)], fx.path)
        changed = {p for p, (a, d) in raw.items() if a + d > 0}
        eol_only = sorted(p for p in changed if sum(ign.get(p, (0, 0))) == 0)
        out[branch] = (len(changed), len(eol_only), sum(a + d for a, d in ign.values()))
    (pc, pe, pl), (rc, re_, rl) = out["planted-crlf"], out["real-edit"]
    ok = pc == 800 and pe == 800 and pl == 0 and rc == 1 and re_ == 0 and rl == 2
    return Result("S6i", "diff-index honours --ignore-cr-at-eol for the worktree against a commit (RV5's probe)",
                  "PASS" if ok else "FAIL",
                  "planted-crlf worktree vs main: 800 files with lines changed, all 800 with none under the flag; "
                  "real-edit: 1 file, not flagged, its 2 lines (1 added, 1 removed) kept",
                  details=[f"planted-crlf: {pc} changed, {pe} line-endings only, {pl} lines left under the flag",
                           f"real-edit: {rc} changed, {re_} line-endings only, {rl} lines left under the flag"],
                  numbers={"planted_changed": pc, "planted_eol_only": pe, "planted_lines_left": pl,
                           "real_changed": rc, "real_eol_only": re_, "real_lines_left": rl})


# ---------------------------------------------------------------- waiting for features


def _exists_any(paths: list[str]) -> str | None:
    for p in paths:
        if (REPO / p).exists():
            return p
    return None


PENDING = [
    # id, title, criteria, needs, module paths whose arrival turns it WIRE
    ("S3b", "Wrapper deny-list table test (N3, N4, N12, N14, N16)",
     "Each forbidden command is refused by the wrapper: reset --hard, checkout -- <path>, restore, clean, "
     "stash (any), branch -D, worktree remove --force, worktree prune without --expire, push --force, rebase, "
     "gc (any), maintenance run/start/register, prune, repack, reflog expire, update-ref -d, config --global/--system, "
     "checkout --force of a branch used elsewhere, -B over an existing branch, -c safe.directory=*, --no-verify, "
     "lfs install; mutating calls need a UserConfirmed that only a UI action builds",
     "a mutating API in the wrapper (Task 12's git.rs is read-only, so the deny-list arrives with mutations); "
     "the table test belongs in the wrapper's own cargo tests",
     ["crates/kaava-supervisor/src/git/mutate.rs", "crates/kaava-supervisor/src/git/confirm.rs"]),
    ("S4", "Junction safety of Kaava's remove (N9, N15)",
     "Sentinel survives Kaava's safe-remove of the v-junction worktree (S4f proves the fixture empties it under a bare "
     "git worktree remove); no reparse point in a new Kaava worktree points outside it (S4d's detector)",
     "Kaava's safe-remove flow (rec. 5) and isolate", ["crates/kaava-supervisor/src/worktree.rs",
                                                       "crates/kaava-supervisor/src/worktree"]),
    ("S6k", "No line-ending churn from Kaava (N6)",
     "After create, isolate, review and remove on v-eol, `git status` and `git ls-files --eol` unchanged except the "
     "agent's own edits", "the session lifecycle (isolate, review packet, remove)",
     ["crates/kaava-supervisor/src/worktree.rs", "crates/kaava-supervisor/src/review.rs"]),
    ("S8", "Path preflight (N13)",
     "Refused: a worktree under %OneDrive% (Documents is redirected there on this PC), the Dropbox folder, a UNC root "
     "(\\\\server\\share\\repo), a mapped network drive; a root leaving < 60 characters for the repo's longest tracked "
     "path. Warned: a project inside OneDrive/Dropbox; len(root) + longest tracked path > 240 (v-longpath gives a real "
     "case)", "the preflight module", ["crates/kaava-supervisor/src/preflight.rs", "crates/kaava-supervisor/src/preflight"]),
    ("S9", "Shared stash warning",
     "A stash pushed in worktree A during B's isolated session shows in B's review packet as a warning",
     "the review packet", ["crates/kaava-supervisor/src/review.rs", "crates/kaava-supervisor/src/review"]),
    ("S10", "Safe-remove preconditions (N10)",
     "Each refused with its reason named: dirty, untracked, ignored files present, unmerged or unpushed commits, locked, "
     "a live session in it, no Kaava marker", "Kaava's safe-remove flow",
     ["crates/kaava-supervisor/src/worktree.rs", "crates/kaava-supervisor/src/worktree"]),
    ("S11", "File locks during a mutating action",
     "With a tracked file and .git/index held without FILE_SHARE_DELETE for 3 s (hold_test.py's CreateFileW), Kaava "
     "retries at 100, 250, 500, 1000, 2000 ms, then names the lock and the file, and leaves no half-made worktree; a "
     "read-only status retry never mutates", "a mutating Kaava action (isolate or remove)",
     ["crates/kaava-supervisor/src/worktree.rs", "crates/kaava-supervisor/src/worktree"]),
]


def pending(extra_modules: dict[str, str] | None = None) -> list[Result]:
    out = []
    for cid, title, crit, needs, modules in PENDING:
        mods = [extra_modules[cid]] if extra_modules and cid in extra_modules else modules
        landed = _exists_any(mods)
        out.append(Result(cid, title, "WIRE" if landed else "SKIP", crit,
                          details=[f"{landed} exists: wire this check"] if landed else [],
                          needs=needs))
    return out
