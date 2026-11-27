"""Shared pieces of the repo-safety harness: the scratch root and its guards, git with a sandboxed
global config, junction-safe deletion, hashing, and results.

Stdlib only. Every process is started with CREATE_NO_WINDOW and a null stdin, so nothing takes the
foreground and nothing waits for an answer.
"""
from __future__ import annotations

import ctypes
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

CREATE_NO_WINDOW = 0x08000000
FILE_ATTRIBUTE_REPARSE_POINT = 0x400

# The scratch root. Never inside a repo, never the user's Kaava state, never %TEMP%\kaava-test.
SCRATCH = Path(tempfile.gettempdir()) / "kaava-repo-safety"
FIXTURES = SCRATCH / "fixtures"
RESULTS = SCRATCH / "results"
SANDBOX = SCRATCH / "sandbox"
FORBIDDEN_ROOTS = [
    Path(tempfile.gettempdir()) / "kaava-test",
    Path(os.environ.get("LOCALAPPDATA", tempfile.gettempdir())) / "Kaava",
]

# The worktree this harness lives in (scripts/repo-safety/ -> repo root).
REPO = Path(__file__).resolve().parents[2]


# ---------------------------------------------------------------- results


@dataclass
class Result:
    """One check or benchmark. status: PASS, FAIL, SKIP (feature not built), NOT_RUNNABLE (needs
    Kaava running), WIRE (the feature it waits for now exists: wire the check), INFO."""

    id: str
    title: str
    status: str
    criteria: str
    details: list[str] = field(default_factory=list)
    numbers: dict = field(default_factory=dict)
    needs: str = ""

    def line(self) -> str:
        return f"[{self.status:<12}] {self.id:<10} {self.title}"


def print_result(r: Result) -> None:
    print(r.line(), flush=True)
    for d in r.details:
        print(f"               {d}", flush=True)
    if r.status in ("SKIP", "NOT_RUNNABLE", "WIRE") and r.needs:
        print(f"               needs: {r.needs}", flush=True)


def redact(value):
    """`value` with the user's profile folder and name replaced by `<user>`: results get pasted into
    docs and reports, and the paths they hold (scratch, known folders, git errors) name the user."""
    import getpass

    if isinstance(value, dict):
        return {k: redact(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [redact(v) for v in value]
    if not isinstance(value, str):
        return value
    home = str(Path.home())
    for spelling in {home, home.replace("\\", "/")}:
        value = re.sub(re.escape(spelling), lambda m: m.group(0).replace(Path.home().name, "<user>"), value, flags=re.I)
    try:
        user = getpass.getuser()
    except Exception:  # noqa: BLE001
        return value
    return re.sub(re.escape(user), "<user>", value, flags=re.I) if len(user) >= 3 else value


def save_results(results: list[Result], env: dict, extra: dict | None = None) -> Path:
    RESULTS.mkdir(parents=True, exist_ok=True)
    out = RESULTS / time.strftime("results-%Y%m%d-%H%M%S.json")
    payload = {"environment": env, "results": [asdict(r) for r in results]}
    if extra:
        payload.update(extra)
    out.write_text(json.dumps(redact(payload), indent=2), encoding="utf-8")
    return out


# ---------------------------------------------------------------- guards


def _is_within(path: Path, root: Path) -> bool:
    try:
        path.resolve().relative_to(root.resolve())
        return True
    except ValueError:
        return False


def inside_git_repo(path: Path) -> Path | None:
    """The first ancestor of `path` (or itself) holding a `.git`, if any."""
    p = path.resolve()
    for d in [p, *p.parents]:
        if (d / ".git").exists():
            return d
    return None


def check_scratch_root() -> None:
    """Refuse to run if the scratch root is somewhere it must not be."""
    root = SCRATCH.resolve()
    if not _is_within(root, Path(tempfile.gettempdir())):
        raise SystemExit(f"scratch root {root} is not under %TEMP%")
    for bad in FORBIDDEN_ROOTS:
        if _is_within(root, bad) or _is_within(bad, root):
            raise SystemExit(f"scratch root {root} overlaps {bad}")
    repo = inside_git_repo(root.parent)
    if repo is not None:
        raise SystemExit(f"scratch root {root} is inside the git repo {repo}")
    if _is_within(root, REPO):
        raise SystemExit("scratch root is inside the Kaava worktree")


def assert_scratch(path: Path) -> Path:
    """`path` resolved, after checking it is inside the scratch root."""
    p = Path(path).resolve()
    if not _is_within(p, SCRATCH) or p == SCRATCH.resolve():
        raise SystemExit(f"refusing to touch {p}: not inside {SCRATCH}")
    return p


# ---------------------------------------------------------------- processes


def run(args: list[str], cwd: Path | str | None = None, env: dict | None = None, timeout: float = 1800,
        check: bool = False, input: str | None = None) -> subprocess.CompletedProcess:
    """A process with no window and a null stdin (or `input` on it); output captured as text."""
    stdin = {"input": input} if input is not None else {"stdin": subprocess.DEVNULL}
    r = subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True,
                       encoding="utf-8", errors="replace", timeout=timeout, creationflags=CREATE_NO_WINDOW, **stdin)
    if check and r.returncode != 0:
        raise RuntimeError(f"{args[:4]} in {cwd}: exit {r.returncode}: {r.stderr.strip()[:400]}")
    return r


def find_git() -> str:
    """The real git.exe (mingw64\\bin), not the cmd\\ wrapper: the research saw ~280 ms outliers
    through the wrapper. KAAVA_RS_GIT overrides."""
    if os.environ.get("KAAVA_RS_GIT"):
        return os.environ["KAAVA_RS_GIT"]
    direct = Path(r"C:\Program Files\Git\mingw64\bin\git.exe")
    if direct.exists():
        return str(direct)
    which = shutil.which("git")
    if not which:
        raise SystemExit("git not found")
    exec_path = run([which, "--exec-path"], check=True).stdout.strip()
    for cand in (Path(exec_path).parents[1] / "bin" / "git.exe", Path(exec_path) / "git.exe"):
        if cand.exists():
            return str(cand)
    return which


GIT = find_git()

SANDBOX_GLOBAL = SANDBOX / "gitconfig"
# The sandboxed global config: the user's global sets core.longpaths=true (Appendix A), which the
# long-path fixture needs. Identity for fixture commits. Nothing else.
SANDBOX_GLOBAL_TEXT = (
    "[core]\n\tlongpaths = true\n"
    "[user]\n\tname = repo-safety\n\temail = repo-safety@example.invalid\n"
    "[init]\n\tdefaultBranch = main\n"
)


def git_env(extra: dict | None = None) -> dict:
    """The environment for every git the harness runs: no inherited GIT_* (this harness runs inside a
    worktree of the real repo), the global config a sandbox file, no prompts. The system config is
    left in place on purpose: the research measured with it (core.autocrlf=true, core.fscache=true)."""
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
    env.update({
        "GIT_CONFIG_GLOBAL": str(SANDBOX_GLOBAL),
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_AUTHOR_NAME": "repo-safety", "GIT_AUTHOR_EMAIL": "repo-safety@example.invalid",
        "GIT_COMMITTER_NAME": "repo-safety", "GIT_COMMITTER_EMAIL": "repo-safety@example.invalid",
    })
    if extra:
        env.update(extra)
    return env


def ensure_sandbox() -> None:
    SANDBOX.mkdir(parents=True, exist_ok=True)
    if not SANDBOX_GLOBAL.exists():
        SANDBOX_GLOBAL.write_text(SANDBOX_GLOBAL_TEXT, encoding="utf-8", newline="\n")


def git(args: list[str], cwd: Path | str, check: bool = True, timeout: float = 3600,
        env_extra: dict | None = None, input: str | None = None) -> subprocess.CompletedProcess:
    cwd = Path(cwd)
    if not _is_within(cwd, SCRATCH):
        raise SystemExit(f"refusing to run git in {cwd}: only fixtures under {SCRATCH}")
    return run([GIT, *args], cwd=cwd, env=git_env(env_extra), timeout=timeout, check=check, input=input)


def timed(fn, *a, **kw):
    s = time.perf_counter()
    out = fn(*a, **kw)
    return out, time.perf_counter() - s


# ---------------------------------------------------------------- hashing


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def tree_snapshot(root: Path, hashes: bool = True) -> dict[str, tuple]:
    """Every entry under `root` (not following reparse points): relative path -> (kind, size,
    mtime_ns, sha256 for files). Directories carry their mtime too, so a created-then-deleted
    `index.lock` still shows up as a changed `.git` mtime."""
    snap: dict[str, tuple] = {}
    root = Path(root)
    st = os.stat(root, follow_symlinks=False)
    snap["."] = ("dir", 0, st.st_mtime_ns, "")
    stack = [root]
    while stack:
        d = stack.pop()
        with os.scandir(d) as it:
            for e in it:
                # os.lstat, not DirEntry.stat: on Windows the latter returns the directory listing's
                # copy of the times, which NTFS updates lazily (an idle .git showed changed dirs).
                st = os.lstat(e.path)
                rel = os.path.relpath(e.path, root).replace("\\", "/")
                if st.st_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT:
                    snap[rel] = ("reparse", 0, st.st_mtime_ns, "")
                elif stat.S_ISDIR(st.st_mode):
                    snap[rel] = ("dir", 0, st.st_mtime_ns, "")
                    stack.append(Path(e.path))
                else:
                    snap[rel] = ("file", st.st_size, st.st_mtime_ns, sha256_file(Path(e.path)) if hashes else "")
    return snap


def diff_snapshots(a: dict, b: dict) -> list[str]:
    out = []
    for k in sorted(set(a) | set(b)):
        if k not in a:
            out.append(f"added {k}")
        elif k not in b:
            out.append(f"removed {k}")
        elif a[k] != b[k]:
            what = [n for n, x, y in zip(("kind", "size", "mtime", "hash"), a[k], b[k]) if x != y]
            out.append(f"changed {k} ({', '.join(what)})")
    return out


def hash_files(paths: list[Path]) -> dict[str, str]:
    """path -> sha256, or 'absent'."""
    out = {}
    for p in paths:
        p = Path(p)
        if p.is_file():
            out[str(p)] = sha256_file(p)
        elif p.is_dir():
            for f in sorted(x for x in p.rglob("*") if x.is_file()):
                out[str(f)] = sha256_file(f)
        else:
            out[str(p)] = "absent"
    return out


# ---------------------------------------------------------------- reparse points and deletion


def reparse_points(root: Path) -> list[Path]:
    """Every reparse point (junction, symlink) under `root`, without descending into any."""
    found = []
    stack = [Path(root)]
    while stack:
        d = stack.pop()
        try:
            it = os.scandir(d)
        except FileNotFoundError:
            continue
        with it:
            for e in it:
                st = e.stat(follow_symlinks=False)
                if st.st_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT:
                    found.append(Path(e.path))
                elif stat.S_ISDIR(st.st_mode):
                    stack.append(Path(e.path))
    return found


def reparse_target(p: Path) -> str | None:
    try:
        return os.readlink(p)
    except OSError:
        return None


def _abs_within(path: Path, root: Path) -> bool:
    """Containment by spelling, without resolving: resolving a junction follows it."""
    p, r = os.path.normcase(os.path.abspath(path)), os.path.normcase(os.path.abspath(root))
    return p.startswith(r.rstrip("\\") + "\\")


def unlink_reparse_point(p: Path) -> None:
    """Remove the link only: a directory link with `cmd /c rmdir` (never /s), a file link with
    os.unlink. The link must sit inside the scratch root; its target may be anywhere."""
    p = Path(os.path.abspath(p))
    if not _abs_within(p, SCRATCH):
        raise SystemExit(f"refusing to unlink {p}: not inside {SCRATCH}")
    st = os.lstat(p)
    if not st.st_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT:
        raise SystemExit(f"refusing to unlink {p}: not a reparse point")
    if st.st_file_attributes & 0x10:  # FILE_ATTRIBUTE_DIRECTORY: a junction or a directory symlink
        run(["cmd", "/c", "rmdir", str(p)], check=True, timeout=60)
    else:
        os.unlink(p)
    if os.path.lexists(p):
        raise RuntimeError(f"could not unlink {p}")


def _long(p: Path) -> str:
    s = os.path.abspath(p)
    return s if s.startswith("\\\\?\\") else "\\\\?\\" + s


def safe_rmtree(path: Path) -> None:
    """Delete a scratch folder without ever following a junction: unlink every reparse point
    non-recursively first, check none is left, then remove the rest."""
    path = Path(os.path.abspath(path))
    if not _abs_within(path, SCRATCH):
        raise SystemExit(f"refusing to delete {path}: not inside {SCRATCH}")
    if not os.path.lexists(path):
        return
    if os.lstat(path).st_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT:
        unlink_reparse_point(path)
        return
    for link in reparse_points(path):
        unlink_reparse_point(link)
    left = reparse_points(path)
    if left:
        raise RuntimeError(f"reparse points left under {path}: {left[:3]}")

    def on_err(func, p, exc):
        os.chmod(p, stat.S_IWRITE)
        func(p)

    if sys.version_info >= (3, 12):
        shutil.rmtree(_long(path), onexc=on_err)
    else:  # pragma: no cover
        shutil.rmtree(_long(path), onerror=lambda f, p, e: on_err(f, p, e))


# ---------------------------------------------------------------- environment record


def known_folder(guid: str) -> str | None:
    """SHGetKnownFolderPath, e.g. Documents = FDD39AD0-238F-46AF-ADB4-6C85480369C7."""
    try:
        class GUID(ctypes.Structure):
            _fields_ = [("a", ctypes.c_ulong), ("b", ctypes.c_ushort), ("c", ctypes.c_ushort), ("d", ctypes.c_ubyte * 8)]

        g = GUID()
        ctypes.windll.ole32.CLSIDFromString(ctypes.c_wchar_p("{" + guid + "}"), ctypes.byref(g))
        out = ctypes.c_wchar_p()
        if ctypes.windll.shell32.SHGetKnownFolderPath(ctypes.byref(g), 0, None, ctypes.byref(out)) != 0:
            return None
        v = out.value
        ctypes.windll.ole32.CoTaskMemFree(out)
        return v
    except Exception:  # noqa: BLE001
        return None


def disk_free_bytes(path: Path) -> int:
    p = Path(path)
    while not p.exists():
        p = p.parent
    return shutil.disk_usage(p).free


def environment() -> dict:
    """Appendix A's facts, read-only: git version and every setting that changes the numbers."""
    import platform
    import winreg

    def cfg(scope_args: list[str], key: str, sandboxed: bool) -> str | None:
        env = git_env() if sandboxed else {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
        r = run([GIT, "config", *scope_args, "--get", key], env=env, timeout=60)
        return r.stdout.strip() or None

    keys = ["core.autocrlf", "core.eol", "core.fscache", "core.symlinks", "core.longpaths", "core.fsmonitor",
            "core.untrackedCache", "feature.manyFiles", "core.safecrlf", "filter.lfs.process"]
    env = {
        "date": time.strftime("%Y-%m-%d %H:%M"),
        "windows": platform.platform(),
        "python": sys.version.split()[0],
        "git": run([GIT, "--version"]).stdout.strip(),
        "git_exe": GIT,
        "git_lfs": (run([GIT, "lfs", "version"], env=git_env()).stdout.strip() or None),
        "config_system": {k: cfg(["--system"], k, True) for k in keys},
        "config_user_global_read_only": {k: cfg(["--global"], k, False) for k in keys},
        "config_sandbox_global": SANDBOX_GLOBAL_TEXT.replace("\n", " ").replace("\t", ""),
        "documents_known_folder": known_folder("FDD39AD0-238F-46AF-ADB4-6C85480369C7"),
        "onedrive": os.environ.get("OneDrive"),
        "scratch": str(SCRATCH),
        "disk_free_gb": round(disk_free_bytes(SCRATCH) / 1e9, 1),
    }
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\FileSystem") as k:
            env["LongPathsEnabled"] = winreg.QueryValueEx(k, "LongPathsEnabled")[0]
    except OSError:
        env["LongPathsEnabled"] = None
    r = run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
             "$s=Get-MpComputerStatus; \"$($s.RealTimeProtectionEnabled) $($s.AMProductVersion)\""], timeout=60)
    env["defender_realtime_and_version"] = r.stdout.strip() or None
    return env
