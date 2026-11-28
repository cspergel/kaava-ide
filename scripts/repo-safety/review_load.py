"""The fixture of gate V6's own case (docs/plans/2026-11-27-review-cards-timeline.md: "a 64 MiB
transcript, the *large* fixture with 200 dirty files"), the UI perf harness's `reviewbig` case,
built under %TEMP%\\kaava-repo-safety\\fixtures\\ only, with the harness's sandboxed git
(rs_common: no inherited GIT_*, a sandbox global config, git refused outside the scratch root).

    python scripts/repo-safety/review_load.py            # builds fixtures\\review-large once, prints {"root": ...}
    python scripts/repo-safety/review_load.py --fresh    # builds it again
    python scripts/repo-safety/review_load.py --remove

The repository is rs_fixtures' `large` (50 000 files, 500 folders of 100, packed), built once and
kept (a few minutes and a few hundred MB: the marker `review-large.ready` beside it says it is
whole). Each call then makes exactly its 200 dirty files: `src/d0/f*.rs` and `src/d1/f*.rs`, each
its committed body plus one line, the same bytes every time (kaava-loadgen `--prefill-mib`'s Edit
calls name these files). Every other tracked file is left as committed. Kaava itself runs no git:
only this builder does, in the scratch root.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from rs_common import FIXTURES, assert_scratch, check_scratch_root, ensure_sandbox, safe_rmtree  # noqa: E402
from rs_fixtures import build_base, file_body  # noqa: E402

NAME = "review-large"
DIRTY_FOLDERS = 2
PER_FOLDER = 100


def dirty_body(d: int, f: int) -> bytes:
    """A dirty file's bytes: its committed body and one line more."""
    return file_body(d, f) + b"// dirty for the review's V6 case\n"


def make_dirty(root: Path) -> int:
    n = 0
    for d in range(DIRTY_FOLDERS):
        for f in range(PER_FOLDER):
            p = root / "src" / f"d{d}" / f"f{f}.rs"
            if not p.exists() or p.read_bytes() != dirty_body(d, f):
                p.write_bytes(dirty_body(d, f))
            n += 1
    return n


def build(fresh: bool) -> Path:
    check_scratch_root()
    ensure_sandbox()
    root = FIXTURES / NAME
    ready = FIXTURES / f"{NAME}.ready"
    if fresh or not ready.exists() or not (root / ".git").exists():
        if ready.exists():
            ready.unlink()
        build_base(NAME, "large")
        ready.write_text("built\n", encoding="utf-8", newline="\n")
    make_dirty(assert_scratch(root))
    return root


def main(argv: list[str]) -> int:
    if "--remove" in argv:
        root = FIXTURES / NAME
        if root.exists():
            safe_rmtree(assert_scratch(root))
        (FIXTURES / f"{NAME}.ready").unlink(missing_ok=True)
        return 0
    if any(a not in ("--fresh",) for a in argv):
        print("usage: review_load.py [--fresh | --remove]", file=sys.stderr)
        return 2
    root = build("--fresh" in argv)
    print(json.dumps({"root": str(root), "dirty": DIRTY_FOLDERS * PER_FOLDER}))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
