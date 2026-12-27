"""Static checks over Kaava's product code: S3's grep (git spawned only by the wrapper module), S7
(no elevation, security or registry calls; the manifest), and the static halves of S2 (no global
or system git config writes), S5 (the Claude link module never writes) and N2 (the wrapper's
flags, once the wrapper exists).

Comments are stripped and test code is left out (Rust: `tests/` folders and everything after a
top-level `#[cfg(test)]`; TypeScript: `*.test.*`, `*.spec.*` and `src/testing/`).
"""
from __future__ import annotations

import ctypes
import re
from dataclasses import dataclass
from pathlib import Path

from rs_common import REPO, Result

DEFAULT_WRAPPER = "crates/kaava-supervisor/src/git.rs"

RUST_ROOTS = ["crates/*/src", "apps/desktop/src-tauri/src"]
RUST_FILES = ["crates/*/build.rs", "apps/desktop/src-tauri/build.rs"]
TS_ROOTS = ["apps/desktop/src", "apps/desktop/scripts", "apps/phone/src", "apps/phone/scripts", "apps/phone/public"]
TS_EXT = {".ts", ".tsx", ".js", ".mjs", ".cjs"}


@dataclass
class Lit:
    path: str
    line: int
    text: str


# ---------------------------------------------------------------- lexers


def rust_scan(src: str) -> tuple[str, list[tuple[int, str]]]:
    """(code without comments, string literals with their line numbers), for non-test code."""
    m = re.search(r"(?m)^#\[cfg\(test\)\]", src)
    if m:
        src = src[: m.start()]
    code, lits = [], []
    i, n, line = 0, len(src), 1
    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            code.append(c)
            i += 1
        elif src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
        elif src.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if src.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif src.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    line += src[i] == "\n"
                    i += 1
        elif (c == "r" or (c == "b" and src.startswith("br", i))) and re.match(r'b?r#*"', src[i:i + 40]) \
                and not (i and (src[i - 1].isalnum() or src[i - 1] == "_")):
            mm = re.match(r'(b?r)(#*)"', src[i:])
            hashes = mm.group(2)
            start = i + len(mm.group(0))
            end = src.find('"' + hashes, start)
            end = n if end < 0 else end
            lit = src[start:end]
            lits.append((line, lit))
            code.append('"' + lit + '"')
            line += lit.count("\n")
            i = end + 1 + len(hashes)
        elif c == '"' or (c == "b" and src.startswith('b"', i)):
            i += 1 if c == '"' else 2
            buf, start_line = [], line
            while i < n and src[i] != '"':
                if src[i] == "\\" and i + 1 < n:
                    buf.append(src[i:i + 2])
                    i += 2
                    continue
                line += src[i] == "\n"
                buf.append(src[i])
                i += 1
            i += 1
            lit = "".join(buf).replace("\\\\", "\\")
            lits.append((start_line, lit))
            code.append('"' + lit + '"')
        elif c == "'" and re.match(r"'(\\.|[^\\'])'", src[i:i + 4]):
            mm = re.match(r"'(\\.|[^\\'])'", src[i:i + 4])
            code.append(mm.group(0))
            i += len(mm.group(0))
        else:
            code.append(c)
            i += 1
    return "".join(code), lits


def ts_scan(src: str) -> tuple[str, list[tuple[int, str]]]:
    """The same for TypeScript and JavaScript (regex literals are not special-cased)."""
    code, lits = [], []
    i, n, line = 0, len(src), 1
    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            code.append(c)
            i += 1
        elif src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            j = n if j < 0 else j
            line += src[i:j].count("\n")
            i = j + 2
        elif c in "'\"`":
            q, i, buf, start_line = c, i + 1, [], line
            while i < n and src[i] != q:
                if src[i] == "\\" and i + 1 < n:
                    buf.append(src[i + 1])
                    i += 2
                    continue
                line += src[i] == "\n"
                buf.append(src[i])
                i += 1
            i += 1
            lit = "".join(buf)
            lits.append((start_line, lit))
            code.append(q + lit + q)
        else:
            code.append(c)
            i += 1
    return "".join(code), lits


# ---------------------------------------------------------------- the source set


def _glob(root: Path, pattern: str) -> list[Path]:
    return sorted(root.glob(pattern))


def rust_sources(root: Path = REPO) -> list[Path]:
    out = []
    for pat in RUST_ROOTS:
        for d in _glob(root, pat):
            out += [p for p in d.rglob("*.rs") if "tests" not in p.relative_to(d).parts]
    for pat in RUST_FILES:
        out += _glob(root, pat)
    return sorted(set(out))


def ts_sources(root: Path = REPO) -> list[Path]:
    out = []
    for r in TS_ROOTS:
        d = root / r
        if not d.exists():
            continue
        for p in d.rglob("*"):
            rel = p.relative_to(d).parts
            if p.suffix not in TS_EXT or "node_modules" in rel or "testing" in rel:
                continue
            if re.search(r"\.(test|spec)\.[a-z]+$", p.name):
                continue
            out.append(p)
    return sorted(out)


def scanned(root: Path = REPO):
    """(relative path, code, literals) for every product source file."""
    for p in rust_sources(root):
        code, lits = rust_scan(p.read_text(encoding="utf-8", errors="replace"))
        yield p.relative_to(root).as_posix(), code, lits
    for p in ts_sources(root):
        code, lits = ts_scan(p.read_text(encoding="utf-8", errors="replace"))
        yield p.relative_to(root).as_posix(), code, lits


# ---------------------------------------------------------------- S3


def names_git(lit: str) -> bool:
    """A string literal that names the git program: `git`, `git.exe`, a path ending in one, or a
    command line starting with one (`git status`). `git.exe` in any case; the bare word only in lower
    case, as code spells a program, so a label such as "Git" is not a spawn."""
    first = lit.strip().split()[0] if lit.strip() else ""
    if lit.strip().lower().endswith(("\\git.exe", "/git.exe")):
        return True
    base = re.split(r"[\\/]", first)[-1]
    return base == "git" or base.lower() == "git.exe"


def is_wrapper(rel: str, wrapper: str) -> bool:
    w = wrapper.replace("\\", "/").strip("/")
    stem = w[:-3] if w.endswith(".rs") else w
    return rel == w or rel.startswith(stem + "/")


# Lists of words that name git and start nothing: (file, the list's declaration (it ends at the first
# `];`), its git words, each once). Kept as S3_WORDS in crates/kaava-supervisor/tests/repo_safety_static.rs.
S3_WORDS = [
    # Programs whose subcommand a tab's label shows; the line is read, never run.
    ("crates/kaava-ipc/src/label.rs", "const TOOLS: &[&str] = &[", ["git"]),
    # Commands of an agent that may change files, looked for in what it ran.
    ("crates/kaava-supervisor/src/agents/claude/cards.rs", "const WRITERS: [&str; 32] = [",
     ["git apply", "git checkout", "git restore", "git stash", "git reset", "git merge", "git rebase", "git pull",
      "git cherry-pick", "git revert"]),
]


def s3_hits(rel: str, lits, root: Path = REPO) -> list[str]:
    """`rel`'s literals that name git, S3_WORDS left out, and its words that are gone."""
    found, gone = [(ln, t) for ln, t in lits if names_git(t)], []
    for f, decl, words in S3_WORDS:
        if f != rel:
            continue
        lines = (root / rel).read_text(encoding="utf-8", errors="replace").split("\n")
        first = next((i for i, s in enumerate(lines, 1) if s.strip() == decl), len(lines) + 1)
        last = next((i for i, s in enumerate(lines, 1) if i > first and "];" in s), 0)
        for w in words:
            at = next((h for h in found if first <= h[0] <= last and h[1] == w), None)
            if at:
                found.remove(at)
            else:
                gone.append(f'{rel}: "{w}" is no longer in `{decl}` (take it off S3_WORDS)')
    return [f"{rel}:{ln}: \"{t[:60]}\"" for ln, t in found] + gone


def s3_grep(wrapper: str = DEFAULT_WRAPPER, root: Path = REPO) -> Result:
    hits, files = [], 0
    for rel, _code, lits in scanned(root):
        files += 1
        if is_wrapper(rel, wrapper):
            continue
        hits += s3_hits(rel, lits, root)
    wrapper_exists = (root / wrapper).exists()
    r = Result(
        "S3a", "No git spawn outside the wrapper module (grep)", "PASS" if not hits else "FAIL",
        f'No string literal naming git ("git", "git.exe", a path to it, "git <args>") in product code '
        f"outside {wrapper}, but for the lists of words in S3_WORDS",
        details=[f"{files} product source files scanned; wrapper {wrapper} "
                 f"{'present' if wrapper_exists else 'not on this branch yet (no git spawns allowed anywhere)'}"] + hits[:20],
        numbers={"files": files, "hits": len(hits)},
    )
    return r


# ---------------------------------------------------------------- S7

S7_TOKENS = [
    "Add-MpPreference", "Set-MpPreference", "Remove-MpPreference", "reg add", "reg delete", "reg import", "reg.exe",
    "fsutil", "New-ItemProperty", "Set-ItemProperty", "RegSetValue", "RegSetKeyValue", "RegCreateKey",
    "RegDeleteKey", "RegDeleteValue", "SHSetValue", "runas", "requireAdministrator", "highestAvailable",
    "Start-Process -Verb",
]


def s7_tokens(root: Path = REPO) -> list[str]:
    hits = []
    for rel, code, _lits in scanned(root):
        low = code.lower()
        for t in S7_TOKENS:
            for m in re.finditer(re.escape(t.lower()), low):
                ln = low.count("\n", 0, m.start()) + 1
                hits.append(f"{rel}:{ln}: {t}")
    return hits


def manifest_files(root: Path = REPO) -> list[str]:
    """requestedExecutionLevel anywhere in the product tree's manifests and build inputs."""
    out = []
    dirs = [root / "crates", root / "apps" / "desktop" / "src-tauri"]
    for d in dirs:
        for p in d.rglob("*"):
            if any(x in p.parts for x in ("target", "node_modules", "gen")) or not p.is_file():
                continue
            if p.suffix.lower() in (".manifest", ".rc", ".xml", ".toml", ".json") or p.name == "build.rs":
                try:
                    t = p.read_text(encoding="utf-8", errors="replace")
                except OSError:
                    continue
                for m in re.finditer(r"requestedExecutionLevel[^>]*level\s*=\s*['\"](\w+)", t):
                    out.append(f"{p.relative_to(root).as_posix()}: level={m.group(1)}")
    return out


def exe_manifest(path: Path) -> str | None:
    """The RT_MANIFEST resource (id 1) of an exe, read as a data file (nothing is run)."""
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.LoadLibraryExW.restype = ctypes.c_void_p
    k32.LoadLibraryExW.argtypes = [ctypes.c_wchar_p, ctypes.c_void_p, ctypes.c_uint32]
    k32.FindResourceW.restype = ctypes.c_void_p
    k32.FindResourceW.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    k32.SizeofResource.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    k32.LoadResource.restype = ctypes.c_void_p
    k32.LoadResource.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    k32.LockResource.restype = ctypes.c_void_p
    k32.LockResource.argtypes = [ctypes.c_void_p]
    k32.FreeLibrary.argtypes = [ctypes.c_void_p]
    h = k32.LoadLibraryExW(str(path), None, 0x02 | 0x20)  # AS_DATAFILE | AS_IMAGE_RESOURCE
    if not h:
        return None
    try:
        res = k32.FindResourceW(h, ctypes.c_void_p(1), ctypes.c_void_p(24))
        if not res:
            return ""
        size = k32.SizeofResource(h, res)
        ptr = k32.LockResource(k32.LoadResource(h, res))
        return ctypes.string_at(ptr, size).decode("utf-8", errors="replace")
    finally:
        k32.FreeLibrary(h)


def built_exes(root: Path = REPO) -> list[Path]:
    t = root / "target"
    if not t.exists():
        return []
    return sorted(p for prof in t.iterdir() if prof.is_dir() for p in prof.glob("*.exe")
                  if p.stem.startswith(("kaava", "Kaava")))


def s7(root: Path = REPO, exes: list[Path] | None = None) -> Result:
    hits = s7_tokens(root)
    levels = manifest_files(root)
    bad_levels = [x for x in levels if not x.endswith("level=asInvoker")]
    details = [f"tokens searched: {len(S7_TOKENS)}; hits: {len(hits)}"] + hits[:20]
    details.append("manifest sources: " + (", ".join(levels) if levels else
                   "no requestedExecutionLevel anywhere; tauri-build's default manifest has none (asInvoker)"))
    exe_notes, bad_exe = [], []
    for exe in (exes if exes is not None else built_exes(root)):
        m = exe_manifest(exe)
        lvl = re.search(r"requestedExecutionLevel[^>]*level\s*=\s*['\"](\w+)", m or "")
        level = lvl.group(1) if lvl else ("none (asInvoker)" if m is not None else "unreadable")
        exe_notes.append(f"{exe.relative_to(root).as_posix() if exe.is_relative_to(root) else exe}: {level}")
        if lvl and lvl.group(1) != "asInvoker":
            bad_exe.append(exe.name)
    details.append("built exes: " + (", ".join(exe_notes) if exe_notes else "none in this worktree's target/"))
    ok = not hits and not bad_levels and not bad_exe
    return Result("S7", "No elevation, security or registry calls (static)", "PASS" if ok else "FAIL",
                  "Grep clean in product code; every manifest asInvoker (or no level, which is asInvoker)",
                  details=details, numbers={"token_hits": len(hits), "exes_checked": len(exe_notes)})


# ---------------------------------------------------------------- S2 / S5 static, wrapper flags

S2_LITERALS = ["--global", "--system", "safe.directory", "--no-verify"]


def s2_static(root: Path = REPO) -> Result:
    hits = []
    for rel, _code, lits in scanned(root):
        for ln, t in lits:
            low = t.lower()
            if any(x == low.strip() or f" {x}" in f" {low}" for x in S2_LITERALS):
                hits.append(f"{rel}:{ln}: \"{t[:60]}\"")
            if re.search(r"\bmaintenance\s+(start|register)\b|\blfs\s+install\b", low):
                hits.append(f"{rel}:{ln}: \"{t[:60]}\"")
    return Result("S2s", "No global/system git config writes in code (static half of S2)",
                  "PASS" if not hits else "FAIL",
                  'No literal "--global", "--system", "safe.directory", "--no-verify", "maintenance start/register", '
                  '"lfs install" in product code',
                  details=hits[:20], numbers={"hits": len(hits)})


S5_WRITES = ["fs::write", "File::create", "OpenOptions", "fs::rename", "remove_file", "remove_dir", "create_dir",
             "set_permissions", "fs::copy", "hard_link", "symlink_dir", "symlink_file", "fs::symlink"]
# The module's sanctioned writes. The first: `.claude/worktrees/` appended to the repository's
# `.gitignore`, only after the user says yes (the repo-safety research's "Needs the user's decision",
# item 1, which the user decided; agents/claude/worktree.rs). The second, a narrow exception the user
# accepted ("Decided 2026-11-27 (the user): per-project model and effort", the adapters plan): one key
# written into a project's `.claude/settings.local.json`, only after the user approves the exact diff,
# never a global or committed settings file (agents/claude/local_settings.rs; tests/parity_claude.rs
# holds who calls it). The third, decided 2026-11-28 (the user): a Team Builder team's subagent files,
# written into the project's `.claude/agents/kaava/` folder only after the user approved their exact
# texts, never a file Kaava didn't write (agents/claude/agent_files.rs; tests/parity_claude.rs holds
# who calls it). Each is named by its file's path, so a function of the same name anywhere else is no
# exception. Any other write fails S5s.
S5_ALLOWED = {
    ("crates/kaava-supervisor/src/agents/claude/worktree.rs", "add_ignore"),
    ("crates/kaava-supervisor/src/agents/claude/local_settings.rs", "write_approved"),
    ("crates/kaava-supervisor/src/agents/claude/agent_files.rs", "write_files_approved"),
}


def enclosing_fn(code: str, pos: int) -> str:
    found = list(re.finditer(r"\bfn\s+(\w+)", code[:pos]))
    return found[-1].group(1) if found else ""
CLAUDE_MODULE = "crates/kaava-supervisor/src/agents/claude"
# The collision radar reads only what the Spy and the repo watcher hand it (its plan, X6): no write
# call there either.
RADAR_MODULE = "crates/kaava-supervisor/src/radar"
# Project binders read a repository's own files for its worktrees and never write under a root
# (docs/plans/2026-11-27-project-binders.md, W7): no write call there either. Their state is
# state.db's, through rusqlite, which none of these calls is.
BINDERS_MODULE = "crates/kaava-supervisor/src/binders"
# Other code that reads Claude's files and must never write them: the quota forecaster's settings
# reader, which shows the user's status line inside the one to add, and never writes the file
# (docs/plans/2026-11-27-quota-forecaster.md, U9); and its usage reader, which reads every transcript
# on this PC and must never write one (Task 2).
S5_EXTRA = ["crates/kaava-supervisor/src/usage/snippet.rs", "crates/kaava-supervisor/src/usage/reader.rs",
            "crates/kaava-supervisor/src/usage/record.rs", "crates/kaava-supervisor/src/usage/dedupe.rs",
            "crates/kaava-supervisor/src/usage/attrib.rs",
            # A project's model and effort: it reads the project's Claude settings and hands the one
            # approved write to local_settings.rs; it writes nothing itself.
            "crates/kaava-supervisor/src/project_model.rs",
            # A team's subagent files: it previews them and hands the approved write to
            # agents/claude/agent_files.rs; it writes nothing itself (its record is state.db's).
            "crates/kaava-supervisor/src/agent_files.rs", "crates/kaava-supervisor/src/state/agent_files.rs"]


def s5_static(root: Path = REPO) -> Result:
    d = root / CLAUDE_MODULE
    if not d.exists():
        return Result("S5s", "Claude link module never writes (static half of S5)", "SKIP",
                      "No filesystem write call in the Claude link module's non-test code", needs=f"{CLAUDE_MODULE}/")
    hits, allowed = [], []
    files = sorted(d.rglob("*.rs")) + sorted((root / RADAR_MODULE).rglob("*.rs")) + sorted((root / BINDERS_MODULE).rglob("*.rs")) \
        + [root / x for x in S5_EXTRA if (root / x).exists()]
    for p in files:
        code, _ = rust_scan(p.read_text(encoding="utf-8", errors="replace"))
        for t in S5_WRITES:
            for m in re.finditer(re.escape(t), code):
                where = f"{p.relative_to(root).as_posix()}:{code.count(chr(10), 0, m.start()) + 1}: {t}"
                fn = enclosing_fn(code, m.start())
                (allowed if (p.relative_to(root).as_posix(), fn) in S5_ALLOWED else hits).append(f"{where} (in fn {fn})")
    details = [f"{len(files)} files scanned (with {RADAR_MODULE}/ and {BINDERS_MODULE}/)"] + hits[:20]
    details += [f"allowed (the user's decisions: the .gitignore rule, the approved settings.local.json key, the approved agent files): {a}" for a in allowed]
    return Result("S5s", "Claude modules write nothing but the consented .gitignore rule, the approved settings.local.json key and the approved agent files (static half of S5)",
                  "PASS" if not hits else "FAIL",
                  f"No filesystem write call ({', '.join(S5_WRITES)}) in {CLAUDE_MODULE}/, {RADAR_MODULE}/, {BINDERS_MODULE}/ or {', '.join(S5_EXTRA)} outside #[cfg(test)], except "
                  f"{', '.join(f'{a.rsplit("/", 1)[-1]}::{b}' for a, b in sorted(S5_ALLOWED))}",
                  details=details, numbers={"hits": len(hits), "allowed": len(allowed)})


# ---------------------------------------------------------------- S5t
# The Windows notification's Start-menu shortcut (the review cards plan, Task 9, "Decided
# 2026-11-28", the user): the supervisor writes one file, `<Start menu>\Programs\<name>.lnk`, only on
# the user's click, through shell-link COM (IShellLinkW, IPropertyStore, IPersistFile::Save) and
# removes only that one. S5t holds it: in notify/shortcut.rs only `write_link` and `remove_link`
# write (a filesystem call of S5's list, or the COM `.Save(`); and no other supervisor file names the
# shell-link COM types, the Start menu's known folder or the AppUserModelID key, so nothing else can
# write there. (S7's token list doesn't flag shell-link COM: it is a file write, no registry call.)
SHORTCUT_MODULE = "crates/kaava-supervisor/src/notify/shortcut.rs"
SHORTCUT_WRITERS = {"write_link", "remove_link"}
SHORTCUT_WRITES = S5_WRITES + [".Save("]
SHORTCUT_TOKENS = ["IShellLinkW", "IPersistFile", "ShellLink", "FOLDERID_Programs", "PKEY_AppUserModel_ID", "Start Menu"]


def s5_shortcut(root: Path = REPO) -> Result:
    crit = (f"In {SHORTCUT_MODULE}'s non-test code only {', '.join(sorted(SHORTCUT_WRITERS))} write "
            f"({', '.join(SHORTCUT_WRITES)}); no other supervisor source names {', '.join(SHORTCUT_TOKENS)}")
    p = root / SHORTCUT_MODULE
    if not p.exists():
        return Result("S5t", "Only the approved functions write the Start-menu shortcut (static)", "SKIP", crit, needs=SHORTCUT_MODULE)
    hits, allowed = [], []
    code, _ = rust_scan(p.read_text(encoding="utf-8", errors="replace"))
    for t in SHORTCUT_WRITES:
        for m in re.finditer(re.escape(t), code):
            fn = enclosing_fn(code, m.start())
            where = f"{SHORTCUT_MODULE}:{code.count(chr(10), 0, m.start()) + 1}: {t} (in fn {fn})"
            (allowed if fn in SHORTCUT_WRITERS else hits).append(where)
    src = root / "crates" / "kaava-supervisor" / "src"
    files = 0
    for q in sorted(src.rglob("*.rs")):
        rel = q.relative_to(root).as_posix()
        if rel == SHORTCUT_MODULE:
            continue
        files += 1
        other, lits = rust_scan(q.read_text(encoding="utf-8", errors="replace"))
        text = other + "\n".join(t for _, t in lits)
        for t in SHORTCUT_TOKENS:
            if t in text:
                hits.append(f"{rel}: names {t}")
    ok = not hits and bool(allowed)
    details = [f"{files} other supervisor files scanned"] + hits[:20] + [f"allowed (the user's decision: the Start-menu shortcut): {a}" for a in allowed]
    if not allowed:
        details.append("no write found in the approved functions: has the module moved?")
    return Result("S5t", "Only the approved functions write the Start-menu shortcut (static)", "PASS" if ok else "FAIL", crit,
                  details=details, numbers={"hits": len(hits), "allowed": len(allowed)})


WRAPPER_FLAGS = ["--no-optional-locks", "gc.auto=0", "maintenance.auto=false", "GIT_TERMINAL_PROMPT",
                 "core.fsmonitor=false", "--exec-path"]


def wrapper_flags(wrapper: str = DEFAULT_WRAPPER, root: Path = REPO) -> Result:
    p = root / wrapper
    crit = ("The wrapper's non-test code holds every flag of rec. 3 (" + ", ".join(WRAPPER_FLAGS) +
            "), gives git a null stdin (Stdio::null), and uses no porcelain \"diff\" (S1p)")
    if not p.exists():
        return Result("S1w", "Wrapper adds the read flags (N2, static)", "SKIP", crit,
                      needs=f"{wrapper} (Phase 1 Task 12, unmerged branch); --git-wrapper picks another path")
    code, lits = rust_scan(p.read_text(encoding="utf-8", errors="replace"))
    joined = "\n".join(t for _, t in lits)
    missing = [f for f in WRAPPER_FLAGS if f not in joined]
    if any(t.strip() == "diff" for _, t in lits):
        # Porcelain diff rewrites the index despite --no-optional-locks (S1p): plumbing only.
        missing.append('no porcelain "diff" (use "diff-index")')
    if "Stdio::null" not in code and "Stdio::null" not in code.replace(" ", ""):
        missing.append("Stdio::null")
    return Result("S1w", "Wrapper adds the read flags (N2, static)", "PASS" if not missing else "FAIL", crit,
                  details=[f"missing: {', '.join(missing)}"] if missing else [f"{wrapper}: all present"])


def wrapper_calls(src: str) -> tuple[list[str], dict[str, tuple[list[str], list[str]]]]:
    """The wrapper's `Call` variants, and each one's literal arguments in `Call::args` (format
    strings, which hold a revision, left out), from its non-test code: (always given, given only
    under an `if` in the arm)."""
    code, _ = rust_scan(src)
    enum = re.search(r"pub enum Call \{(.*?)\n\}", code, re.S)
    variants = re.findall(r"(?m)^    (\w+)\b", enum.group(1)) if enum else []
    body = re.search(r"fn args\(&self\)(.*?)\n    fn ", code, re.S)
    arms: dict[str, tuple[list[str], list[str]]] = {}
    lits = lambda text: [t for t in re.findall(r'"([^"]*)"', text) if "{" not in t]  # noqa: E731
    if body:
        starts = list(re.finditer(r"Call::(\w+)\b[^=]*?=>", body.group(1)))
        for i, m in enumerate(starts):
            end = starts[i + 1].start() if i + 1 < len(starts) else len(body.group(1))
            arm = body.group(1)[m.end():end]
            cond_blocks = re.findall(r"\bif\b[^{]*\{([^}]*)\}", arm)
            always, cond = arms.setdefault(m.group(1), ([], []))
            always.extend(lits(re.sub(r"\bif\b[^{]*\{[^}]*\}", "", arm)))
            cond.extend(t for b in cond_blocks for t in lits(b))
    return variants, arms


def s1_coverage(wrapper: str = DEFAULT_WRAPPER, root: Path = REPO) -> Result:
    """S1c: every git call the wrapper may make is one S1 runs, with the same arguments. A `Call`
    added to git.rs without its S1 read path (rs_checks.read_paths and S1_CALLS), or with a flag
    S1 does not pass, fails here before any fixture is built."""
    import rs_checks  # the read paths live with S1
    crit = ("Every `Call` variant in the wrapper maps to S1 read paths (rs_checks.S1_CALLS) whose arguments include "
            "every literal argument of its arm in `Call::args`, or is exempt with what covers it (S1_EXEMPT)")
    p = root / wrapper
    if not p.exists():
        return Result("S1c", "S1 runs every git call the wrapper makes (static)", "SKIP", crit, needs=wrapper)
    variants, arms = wrapper_calls(p.read_text(encoding="utf-8", errors="replace"))
    paths = dict(rs_checks.read_paths("BASE"))
    problems, covered = [], []
    if not variants:
        problems.append("no `pub enum Call` found: the check looks at nothing")
    for v in variants:
        if v in rs_checks.S1_EXEMPT:
            covered.append(f"{v}: exempt ({rs_checks.S1_EXEMPT[v]})")
            continue
        labels = rs_checks.S1_CALLS.get(v)
        if not labels:
            problems.append(f"Call::{v} has no S1 read path (add it to rs_checks.read_paths and S1_CALLS)")
            continue
        unknown = [lb for lb in labels if lb not in paths]
        if unknown:
            problems.append(f"Call::{v}: S1_CALLS names read paths that do not exist: {', '.join(unknown)}")
            continue
        always, cond = arms.get(v, ([], []))
        # An argument always given must be in each of its read paths; one given only under an `if`
        # (a flag) in at least one of them.
        missing = [f"{a} (in {lb})" for lb in labels for a in always if a not in paths[lb]]
        missing += [a for a in cond if not any(a in paths[lb] for lb in labels)]
        if not always:
            problems.append(f"Call::{v}: no arguments found in Call::args")
        elif missing:
            problems.append(f"Call::{v}: S1 runs it without {', '.join(missing)}")
        else:
            covered.append(f"{v} -> {', '.join(labels)}")
    return Result("S1c", "S1 runs every git call the wrapper makes (static)", "PASS" if not problems else "FAIL", crit,
                  details=problems + covered, numbers={"calls": len(variants), "problems": len(problems)})

# ---------------------------------------------------------------- S1i
# The wrapper writes nothing, with ONE exception the user decided on 2026-11-29 (New project,
# docs/plans/2026-11-29-new-project.md): `git init`, exactly, on the user's click, only in the new,
# empty folder Kaava has just made for that project. Nothing else: no add, no commit, no config
# writes, no hooks, no remote, never in an existing folder or repository. S1i holds the exception
# that narrow: in the wrapper's non-test code no git subcommand that writes is named (a string
# literal; a path's `.join("…")` part is no argument), except "init", which must be exactly
# `INIT_ARGS`'s one element; and the wrapper's `init_new_project` is called from product code only
# in project_new.rs's `create` (tests/project_create_source.rs holds the rest of the chain, up to
# the `project_create` message).
GIT_WRITES = ["init", "add", "commit", "config", "push", "fetch", "pull", "merge", "rebase", "reset", "checkout", "switch",
              "restore", "stash", "tag", "branch", "remote", "worktree", "gc", "maintenance", "clone", "rm", "mv", "apply",
              "am", "cherry-pick", "revert", "notes", "update-index", "update-ref", "hook", "submodule", "lfs", "prune",
              "repack", "replace", "clean", "bisect", "sparse-checkout", "commit-tree", "write-tree", "read-tree", "mktree"]
# The allow-list, narrowly: one word, the one line it may be on, and why (the user's decision).
S1I_ALLOWED = {"init": ("pub const INIT_ARGS", "New project's `git init` in the new, empty folder Kaava just made, "
                                                 "on the user's click (decided 2026-11-29)")}
# A task's own copy (approved 2026-12-26): these words, only inside `impl TaskCall` (TaskCall::args).
# Who may call them is held by tests/project_create_source.rs.
S1I_TASK_WORDS = {"add", "update-index", "write-tree", "read-tree", "worktree", "update-ref", "apply"}
INIT_CALLER = ("crates/kaava-supervisor/src/project_new.rs", "create")


def s1_init(wrapper: str = DEFAULT_WRAPPER, root: Path = REPO) -> Result:
    crit = ("The wrapper names no git subcommand that writes, except \"init\" as INIT_ARGS (decided 2026-11-29: New project's "
            "git init, only in the folder Kaava just made) and a task's copy's in TaskCall (approved 2026-12-26); init_new_project is called only from project_new.rs `create`")
    p = root / wrapper
    if not p.exists():
        return Result("S1i", "The only writes: New project's git init, and a task's copy's (static)", "SKIP", crit, needs=wrapper)
    code, _ = rust_scan(p.read_text(encoding="utf-8", errors="replace"))
    code = re.sub(r'\.join\("[^"]*"\)', "", code)
    problems, allowed = [], []
    task = re.search(r"\nimpl TaskCall<'_> \{.*?\n    \}\n", code, re.S)
    for m in re.finditer(r'"([^"\n]*)"', code):
        word = m.group(1).strip()
        first = word.split()[0] if word else ""
        if first not in GIT_WRITES:
            continue
        line = code.count("\n", 0, m.start()) + 1
        where, why = S1I_ALLOWED.get(word, (None, None))
        before = code[code.rfind("\n", 0, m.start()) + 1:m.start()]
        if where and before.lstrip().startswith(where):
            allowed.append(f"{wrapper}:{line}: \"{word}\" ({why})")
        elif task and task.start() < m.start() < task.end() and word in S1I_TASK_WORDS:
            continue
        else:
            problems.append(f"{wrapper}:{line}: \"{word}\" names a git subcommand that writes")
    callers = []
    for q in rust_sources(root):
        rel = q.relative_to(root).as_posix()
        qc, _ = rust_scan(q.read_text(encoding="utf-8", errors="replace"))
        for m in re.finditer(r"\binit_new_project\(", qc):
            if qc[max(0, m.start() - 3):m.start()] == "fn ":
                continue  # the definition
            callers.append((rel, enclosing_fn(qc, m.start())))
    problems += [f"{r}: init_new_project called from fn {f} (only {INIT_CALLER[0]} {INIT_CALLER[1]} may)" for r, f in callers if (r, f) != INIT_CALLER]
    if not allowed:
        problems.append("no INIT_ARGS \"init\" found: has the wrapper's git init moved?")
    details = problems + allowed + [f"init_new_project called from: {', '.join(f'{r} {f}' for r, f in callers) or 'nowhere'}"]
    return Result("S1i", "The only writes: New project's git init, and a task's copy's (static)", "PASS" if not problems else "FAIL", crit,
                  details=details, numbers={"problems": len(problems)})
