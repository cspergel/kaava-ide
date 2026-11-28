"""The fixture of gate C17 (docs/plans/2026-11-26-master-controller.md: "the strip open with 50 git
versions"), the UI perf harness's `plantimeline` case, built under
%TEMP%\\kaava-repo-safety\\fixtures\\ only, with the harness's sandboxed git (rs_common: no inherited
GIT_*, a sandbox global config, git refused outside the scratch root).

    python scripts/repo-safety/plan_load.py <tag> <versions folder>   # builds fixtures\\plan-<tag>, prints {"root": ...}
    python scripts/repo-safety/plan_load.py <tag> --remove

A repository whose `docs/BUILD-PLAN.json` has one commit per file of `<versions folder>` (taken in
name order: `node apps/desktop/scripts/ui-perf.mjs planversions <folder>` writes them, version k
with task 1.1's state flipped k times), each commit an hour after the one before from a fixed
start, by the sandbox's identity: the same commits, ids included, every time. Made fresh per run
(50 commits take a few seconds). Kaava itself runs no git: only this builder does.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from rs_common import FIXTURES, assert_scratch, check_scratch_root, ensure_sandbox, git, safe_rmtree  # noqa: E402

BUILD = ["-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"]
# 2026-11-01T00:00:00Z: the first version's time; each next one an hour later.
START = 1_793_491_200
PLAN = Path("docs") / "BUILD-PLAN.json"


def build(tag: str, versions: Path) -> tuple[Path, int]:
    check_scratch_root()
    ensure_sandbox()
    files = sorted(p for p in versions.iterdir() if p.is_file())
    if not files:
        raise SystemExit(f"no versions in {versions}")
    root = FIXTURES / f"plan-{tag}"
    if root.exists():
        safe_rmtree(assert_scratch(root))
    (root / "docs").mkdir(parents=True)
    git([*BUILD, "init", "-q", "-b", "main"], root)
    for k, f in enumerate(files):
        (root / PLAN).write_bytes(f.read_bytes())
        when = f"@{START + 3600 * k} +0000"
        git([*BUILD, "add", "--", PLAN.as_posix()], root)
        git([*BUILD, "commit", "-q", "-m", f"plan: made-up version {k + 1}"], root, env_extra={"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when})
    return root, len(files)


def main(argv: list[str]) -> int:
    if len(argv) != 2 or not argv[0].replace("-", "").isalnum():
        print("usage: plan_load.py <tag> <versions folder> | <tag> --remove", file=sys.stderr)
        return 2
    tag = argv[0]
    if argv[1] == "--remove":
        root = FIXTURES / f"plan-{tag}"
        if root.exists():
            safe_rmtree(assert_scratch(root))
        return 0
    root, n = build(tag, Path(argv[1]))
    print(json.dumps({"root": str(root), "versions": n}))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
