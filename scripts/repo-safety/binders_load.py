"""The fixture of gate W1's `binders` load (docs/plans/2026-11-27-project-binders.md, Task 0),
built under %TEMP%\\kaava-repo-safety\\fixtures\\ only, with the harness's sandboxed git
(rs_common: no inherited GIT_*, a sandbox global config, git refused outside the scratch root).

    python scripts/repo-safety/binders_load.py <tag>      # builds fixtures\\binders-<tag>, prints {"root": ...}
    python scripts/repo-safety/binders_load.py <tag> --remove

The folders are apps/desktop/scripts/ui-perf-lib.mjs W1_LOAD's: `shop\\api` a repository with 4
linked worktrees (Claude Code's `.claude\\worktrees\\kaava-w1` on `worktree-kaava-w1`;
`wt\\api-fix` on `fix`, locked; `wt\\api-old` detached; `wt\\api-gone` on `gone`, its folder
deleted by hand, so git calls it prunable and Kaava shows it Missing), and plain folders for the
other roots. Kaava itself runs no git: only this fixture builder does, in the scratch root.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from rs_common import FIXTURES, assert_scratch, check_scratch_root, ensure_sandbox, git, safe_rmtree  # noqa: E402

BUILD = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"]
PLAIN = ["shop/web", "shop/infra", "mono/core", "mono/ui", "mono/docs", "notes", "lab", "site", "tools"]


def build(tag: str) -> Path:
    check_scratch_root()
    ensure_sandbox()
    root = FIXTURES / f"binders-{tag}"
    if root.exists():
        safe_rmtree(assert_scratch(root))
    api = root / "shop" / "api"
    api.mkdir(parents=True)
    for p in PLAIN:
        (root / p).mkdir(parents=True, exist_ok=True)
    (api / "README.md").write_text("binders fixture\n", encoding="utf-8", newline="\n")
    (api / ".gitignore").write_text(".claude/worktrees/\n", encoding="utf-8", newline="\n")
    git([*BUILD, "init", "-q", "-b", "main"], api)
    git([*BUILD, "add", "-A"], api)
    git([*BUILD, "commit", "-q", "-m", "fixture"], api)
    git([*BUILD, "worktree", "add", "-q", "-b", "worktree-kaava-w1", ".claude/worktrees/kaava-w1"], api)
    git([*BUILD, "worktree", "add", "-q", "-b", "fix", "../../wt/api-fix"], api)
    git([*BUILD, "worktree", "lock", "../../wt/api-fix"], api)
    git([*BUILD, "worktree", "add", "-q", "--detach", "../../wt/api-old"], api)
    git([*BUILD, "worktree", "add", "-q", "-b", "gone", "../../wt/api-gone"], api)
    safe_rmtree(assert_scratch(root / "wt" / "api-gone"))
    return root


def main(argv: list[str]) -> int:
    if not argv or not argv[0].replace("-", "").isalnum():
        print("usage: binders_load.py <tag> [--remove]", file=sys.stderr)
        return 2
    tag = argv[0]
    if "--remove" in argv[1:]:
        root = FIXTURES / f"binders-{tag}"
        if root.exists():
            # Linked worktrees outside the repository are plain folders here: deleted with the rest.
            safe_rmtree(assert_scratch(root))
        return 0
    root = build(tag)
    print(json.dumps({"root": str(root)}))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
