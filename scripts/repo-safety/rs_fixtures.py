"""Fixture repos, built under %TEMP%\\kaava-repo-safety\\fixtures\\ only.

Sizes (the research's): small 800 files (16 folders x 50), large 50 000 (500 x 100), mono 200 000
(2000 x 100). Each file is `src/d<D>/f<F>.rs`, 50 LF lines, the first naming the file so every blob
differs. The objects are packed after the first commit (`repack -ad`), as a real repo's mostly are.
Worktrees go where Claude Code puts them, `<repo>/.claude/worktrees/wt<N>` on `kaava/wt<N>`, and
the repo ignores `.claude/worktrees/` and `node_modules/`.

Variants, each a small repo of its own with one worktree: junction (a gitignored `node_modules`
junction in wt1 to an outside folder holding a sentinel), submodule, lfs (skipped if git-lfs is
absent), longpath (a tracked file whose full path is over 300 characters), eol (mixed line endings
committed, plus the planted `-c core.autocrlf=false` branch and a real-edit branch for S6).

Every fixture-building git gets `-c gc.auto=0`, so no background gc runs into a later snapshot.
"""
from __future__ import annotations

import os
from dataclasses import dataclass, field
from pathlib import Path

from rs_common import FIXTURES, SCRATCH, git, run, safe_rmtree, timed

SIZES = {"small": (16, 50), "large": (500, 100), "mono": (2000, 100)}
LINES = 50
BUILD = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"]
VARIANTS = ["junction", "submodule", "lfs", "longpath", "eol"]


@dataclass
class Fixture:
    name: str
    path: Path
    files: int
    worktrees: list[Path] = field(default_factory=list)
    timings: dict = field(default_factory=dict)
    notes: list[str] = field(default_factory=list)
    worktree_add_s: list[float] = field(default_factory=list)


def file_body(d: int, f: int, eol: str = "\n") -> bytes:
    return (f"// d{d}/f{f}{eol}" + f"fn x() {{}}{eol}" * (LINES - 1)).encode()


def write_tree(root: Path, folders: int, per_folder: int, eol: str = "\n") -> int:
    n = 0
    for d in range(folders):
        dd = root / "src" / f"d{d}"
        dd.mkdir(parents=True, exist_ok=True)
        for f in range(per_folder):
            (dd / f"f{f}.rs").write_bytes(file_body(d, f, eol))
            n += 1
    return n


def estimate_bytes(size: str, checkouts: int) -> int:
    """A conservative on-disk estimate: one 4 KiB cluster per file per checkout, plus the index and
    pack (about 300 bytes a file)."""
    folders, per = SIZES[size]
    files = folders * per
    return files * checkouts * 4096 + files * 300


def build_base(name: str, size: str = "small") -> Fixture:
    folders, per = SIZES[size]
    path = FIXTURES / name
    if path.exists():
        safe_rmtree(path)
    path.mkdir(parents=True)
    git(["init", "-q", "-b", "main"], path)
    (path / ".gitignore").write_bytes(b".claude/worktrees/\nnode_modules/\n")
    # Claude Code's project files, for S5 to hash (Kaava must never touch them, N7).
    (path / ".claude").mkdir()
    (path / ".claude" / "settings.json").write_bytes(b'{\n  "permissions": {}\n}\n')
    (path / "CLAUDE.md").write_bytes(b"# Fixture\n\nA scratch repo for the repo-safety harness.\n")
    (path / ".worktreeinclude").write_bytes(b".env\n")
    n, t_write = timed(write_tree, path, folders, per)
    fx = Fixture(name, path, n)
    fx.timings["write_s"] = round(t_write, 2)
    _, t = timed(git, [*BUILD, "add", "-A"], path)
    fx.timings["git_add_s"] = round(t, 2)
    _, t = timed(git, [*BUILD, "commit", "-q", "-m", f"{name}: {n} files"], path)
    fx.timings["git_commit_s"] = round(t, 2)
    _, t = timed(git, [*BUILD, "repack", "-adq"], path)
    git([*BUILD, "prune-packed", "-q"], path)
    fx.timings["git_repack_s"] = round(t, 2)
    return fx


def add_worktrees(fx: Fixture, upto: int) -> None:
    """Adds linked worktrees until there are `upto`, timing git's part of each (B6's git share)."""
    while len(fx.worktrees) < upto:
        n = len(fx.worktrees) + 1
        rel = f".claude/worktrees/wt{n}"
        _, t = timed(git, [*BUILD, "worktree", "add", "-q", "-b", f"kaava/wt{n}", rel], fx.path)
        fx.worktree_add_s.append(round(t, 3))
        fx.worktrees.append(fx.path / ".claude" / "worktrees" / f"wt{n}")


def remove_worktree_timed(fx: Fixture, wt: Path) -> float | None:
    """A plain `git worktree remove` (no --force) of a clean worktree: B7's git share. None if git
    refused (the worktree was not clean)."""
    r, t = timed(git, ["worktree", "remove", str(wt)], fx.path, False)
    if r.returncode != 0:
        fx.notes.append(f"worktree remove refused for {wt.name}: {r.stderr.strip()[:120]}")
        return None
    fx.worktrees.remove(wt)
    return round(t, 3)


# ---------------------------------------------------------------- variants


def outside_dir(name: str) -> Path:
    """A folder outside every fixture repo (still inside the scratch root)."""
    p = SCRATCH / "outside" / name
    p.mkdir(parents=True, exist_ok=True)
    return p


def variant_junction() -> tuple[Fixture, Path, Path]:
    """wt1/node_modules is a junction to an outside folder holding sentinel.txt (gitignored), the
    shape GfW #6545 empties. Returns the fixture, the junction and the sentinel."""
    fx = build_base("v-junction")
    add_worktrees(fx, 1)
    target = outside_dir("junction-target")
    sentinel = target / "sentinel.txt"
    sentinel.write_text("must survive\n", encoding="utf-8")
    link = fx.worktrees[0] / "node_modules"
    run(["cmd", "/c", "mklink", "/J", str(link), str(target)], check=True, timeout=60)
    return fx, link, sentinel


def variant_submodule() -> Fixture:
    sub = FIXTURES / "v-submodule-origin"
    if sub.exists():
        safe_rmtree(sub)
    sub.mkdir(parents=True)
    git(["init", "-q", "-b", "main"], sub)
    write_tree(sub, 1, 50)
    git([*BUILD, "add", "-A"], sub)
    git([*BUILD, "commit", "-q", "-m", "sub"], sub)
    fx = build_base("v-submodule")
    git([*BUILD, "-c", "protocol.file.allow=always", "submodule", "add", "-q", str(sub), "vendor/sub"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "add submodule"], fx.path)
    add_worktrees(fx, 1)
    return fx


def lfs_available() -> bool:
    from rs_common import GIT, git_env
    return run([GIT, "lfs", "version"], env=git_env(), timeout=60).returncode == 0


def variant_lfs() -> Fixture | None:
    if not lfs_available():
        return None
    fx = build_base("v-lfs")
    have_filter = git(["config", "--get", "filter.lfs.process"], fx.path, False).stdout.strip()
    if not have_filter:
        # Repo-local only (N5: never `git lfs install` globally).
        git(["lfs", "install", "--local"], fx.path)
        fx.notes.append("git lfs install --local (no LFS filter in the system config)")
    git(["lfs", "track", "*.bin"], fx.path)
    (fx.path / "assets").mkdir()
    for i in range(5):
        (fx.path / "assets" / f"blob{i}.bin").write_bytes(os.urandom(64 * 1024))
    git([*BUILD, "add", "-A"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "lfs assets"], fx.path)
    add_worktrees(fx, 1)
    return fx


def variant_longpath(total: int = 300) -> Fixture:
    """One tracked file whose absolute path in the main checkout is at least `total` characters."""
    fx = build_base("v-longpath")
    base = str(fx.path) + "\\"
    rel_parts, used = [], len(base)
    seg = "a-rather-long-folder-name-for-the-max-path-test"
    while used + len(seg) + 1 < total - 40:
        rel_parts.append(seg)
        used += len(seg) + 1
    name = "x" * max(1, total - used - 3) + ".rs"
    rel = "\\".join([*rel_parts, name])
    full = "\\\\?\\" + base + rel
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "wb") as fh:
        fh.write(b"fn deep() {}\n")
    git([*BUILD, "add", "-A"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "long path"], fx.path)
    fx.notes.append(f"longest full path {len(base + rel)} characters (relative {len(rel)})")
    fx.timings["longest_full_path"] = len(base + rel)
    fx.timings["longest_relative_path"] = len(rel)
    add_worktrees(fx, 1)
    return fx


def variant_eol() -> Fixture:
    """main: the 800 LF files plus 3 files with mixed endings committed as such. Branch
    `planted-crlf`: all 800 rewritten with CRLF and committed with `-c core.autocrlf=false` (the
    research's agent B). Branch `real-edit`: one line of one file changed, LF."""
    fx = build_base("v-eol")
    (fx.path / "docs").mkdir()
    for i in range(3):
        (fx.path / "docs" / f"mixed{i}.md").write_bytes(b"line one\r\nline two\nline three\r\n")
    no_conv = ["-c", "core.autocrlf=false", "-c", "core.safecrlf=false"]
    git([*BUILD, *no_conv, "add", "-A"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "mixed endings"], fx.path)

    folders, per = SIZES["small"]
    git(["checkout", "-q", "-b", "planted-crlf"], fx.path)
    write_tree(fx.path, folders, per, eol="\r\n")
    git([*BUILD, *no_conv, "add", "-A"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "planted: CRLF from a git with core.autocrlf=false"], fx.path)

    git(["checkout", "-q", "-f", "main"], fx.path)
    git(["checkout", "-q", "-b", "real-edit"], fx.path)
    p = fx.path / "src" / "d3" / "f7.rs"
    p.write_bytes(file_body(3, 7).replace(b"fn x() {}\n", b"fn y() {}\n", 1))
    git([*BUILD, "add", "-A"], fx.path)
    git([*BUILD, "commit", "-q", "-m", "a real one-line edit"], fx.path)
    git(["checkout", "-q", "-f", "main"], fx.path)
    add_worktrees(fx, 1)
    return fx
