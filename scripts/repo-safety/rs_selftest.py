"""The harness's own tests: the scanners catch what they must and nothing else, and the delete never
follows a junction. `python -I scripts/repo-safety/harness.py selftest`."""
from __future__ import annotations

import os
import unittest
from pathlib import Path

import rs_checks
import rs_static
from rs_common import SCRATCH, check_scratch_root, reparse_points, run, safe_rmtree


class Lexers(unittest.TestCase):
    def test_rust_strings_comments_and_test_code(self):
        src = (
            'let a = Command::new("git");\n'
            '// Command::new("git") in a comment\n'
            '/* "git" in a block /* nested */ comment */\n'
            'let b = r#"C:\\Program Files\\Git\\mingw64\\bin\\git.exe"#;\n'
            "let c = 'g'; let d: &'static str = \"x\";\n"
            "#[cfg(test)]\nmod tests { fn t() { Command::new(\"git\"); } }\n"
        )
        _code, lits = rust_static_lits(src)
        self.assertEqual([t for _, t in lits if rs_static.names_git(t)],
                         ["git", "C:\\Program Files\\Git\\mingw64\\bin\\git.exe"])
        self.assertEqual([ln for ln, t in lits if t == "git"], [1])

    def test_ts_strings_and_comments(self):
        src = "const a = spawn('git', ['status']);\n// spawn(\"git\")\nconst b = `git status`;\n/* 'git' */\n"
        _code, lits = rs_static.ts_scan(src)
        self.assertEqual([ln for ln, t in lits if rs_static.names_git(t)], [1, 3])

    def test_names_git(self):
        for yes in ("git", "GIT.EXE", "Git.exe", "git status", r"C:\Program Files\Git\cmd\git.exe", "/usr/bin/git"):
            self.assertTrue(rs_static.names_git(yes), yes)
        for no in (".git", "gitdir:", "git-lfs", "a git repository", "MERGE_HEAD", "", "digit", "Git", "Git status"):
            self.assertFalse(rs_static.names_git(no), no)

    def test_wrapper_match(self):
        w = "crates/kaava-supervisor/src/git.rs"
        self.assertTrue(rs_static.is_wrapper("crates/kaava-supervisor/src/git.rs", w))
        self.assertTrue(rs_static.is_wrapper("crates/kaava-supervisor/src/git/status.rs", w))
        self.assertFalse(rs_static.is_wrapper("crates/kaava-supervisor/src/gitx.rs", w))
        self.assertFalse(rs_static.is_wrapper("crates/kaava-supervisor/src/session.rs", w))


def rust_static_lits(src):
    return rs_static.rust_scan(src)


class ScanATree(unittest.TestCase):
    """S3a, S7 and S1w over a synthetic source tree: a planted violation is caught, and the same
    spawn inside the configured wrapper is allowed."""

    def setUp(self):
        check_scratch_root()
        self.root = SCRATCH / "selftest" / "tree"
        safe_rmtree(self.root)
        src = self.root / "crates" / "kaava-supervisor" / "src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text("pub mod git;\n", encoding="utf-8")
        (src / "git.rs").write_text(
            'fn spawn() { std::process::Command::new("git").args(["--no-optional-locks", "-c", "gc.auto=0", "-c", '
            '"maintenance.auto=false", "-c", "core.fsmonitor=false", "--exec-path"]).env("GIT_TERMINAL_PROMPT", "0")'
            '.stdin(Stdio::null()); }\n', encoding="utf-8")
        self.src = src

    def tearDown(self):
        safe_rmtree(SCRATCH / "selftest")

    def test_clean_tree_passes_and_planted_spawn_fails(self):
        self.assertEqual(rs_static.s3_grep(root=self.root).status, "PASS")
        (self.src / "session.rs").write_text('fn f() { let _ = Command::new("git.exe"); }\n', encoding="utf-8")
        r = rs_static.s3_grep(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("session.rs:1", " ".join(r.details))

    def test_a_list_of_words_excuses_nothing_else(self):
        for rel, decl, words in rs_static.S3_WORDS:
            p = self.root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            lst = decl + "\n    " + ", ".join(f'"{w}"' for w in words) + ",\n];\n"
            spawn = f'fn f() {{ Command::new("{words[0]}"); }}\n'
            p.write_text(lst, encoding="utf-8")
            r = rs_static.s3_grep(root=self.root)
            self.assertEqual(r.status, "PASS", r.details)
            for bad in (lst + spawn, spawn + lst, lst.replace(",\n];", ', "git push",\n];'), spawn):
                p.write_text(bad, encoding="utf-8")
                self.assertEqual(rs_static.s3_grep(root=self.root).status, "FAIL", bad)
            p.unlink()

    def test_another_wrapper_path(self):
        self.assertEqual(rs_static.s3_grep("crates/kaava-supervisor/src/vcs.rs", root=self.root).status, "FAIL")

    def test_wrapper_flags(self):
        self.assertEqual(rs_static.wrapper_flags(root=self.root).status, "PASS")
        text = (self.src / "git.rs").read_text(encoding="utf-8")
        (self.src / "git.rs").write_text(text.replace('"--exec-path"', '"--exec-path", "diff"'), encoding="utf-8")
        self.assertEqual(rs_static.wrapper_flags(root=self.root).status, "FAIL", "porcelain diff allowed")
        (self.src / "git.rs").write_text('fn spawn() { Command::new("git").arg("status"); }\n', encoding="utf-8")
        self.assertEqual(rs_static.wrapper_flags(root=self.root).status, "FAIL")
        self.assertEqual(rs_static.wrapper_flags("crates/none/src/git.rs", root=self.root).status, "SKIP")

    def test_s1_coverage(self):
        """S1c over a planted wrapper: a `Call` S1 runs with every flag passes; a flag S1 does not
        pass, a `Call` with no read path, and a wrapper with no `Call` enum fail."""
        wrapper = (
            "pub enum Call {\n    Head,\n    DiffNumstat { base: String, ignore_cr: bool },\n    CheckIgnore,\n}\n"
            "impl Call {\n    fn args(&self) -> Option<Vec<String>> {\n        Some(match self {\n"
            '            Call::Head => vec!["rev-parse".into(), "--verify".into(), "-q".into(), "HEAD".into()],\n'
            "            Call::DiffNumstat { base, ignore_cr } if rev(base) => {\n"
            '                let mut a = vec!["diff-index".into(), "--numstat".into(), "-M".into(), "-z".into()];\n'
            '                if *ignore_cr { a.push("--ignore-cr-at-eol".into()); }\n'
            '                a.extend([base.clone(), "--".into()]); a\n            }\n'
            '            Call::CheckIgnore => vec!["check-ignore".into(), "--stdin".into(), "-z".into()],\n'
            "            Call::DiffNumstat { .. } => return None,\n        })\n    }\n\n    fn takes_input(&self) {}\n}\n")
        (self.src / "git.rs").write_text(wrapper, encoding="utf-8")
        r = rs_static.s1_coverage(root=self.root)
        self.assertEqual(r.status, "PASS", r.details)
        (self.src / "git.rs").write_text(wrapper.replace('"-z".into()];', '"-z".into(), "--find-copies".into()];'),
                                         encoding="utf-8")
        r = rs_static.s1_coverage(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("DiffNumstat: S1 runs it without --find-copies (in diff-numstat)", " ".join(r.details))
        # A flag given only under an `if` needs one read path with it, not all.
        (self.src / "git.rs").write_text(wrapper.replace('"--ignore-cr-at-eol"', '"--ignore-space-at-eol"'),
                                         encoding="utf-8")
        r = rs_static.s1_coverage(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("without --ignore-space-at-eol", " ".join(r.details))
        (self.src / "git.rs").write_text(wrapper.replace("    CheckIgnore,\n", "    CheckIgnore,\n    Blame,\n"),
                                         encoding="utf-8")
        r = rs_static.s1_coverage(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("Call::Blame has no S1 read path", " ".join(r.details))
        (self.src / "git.rs").write_text("fn nothing() {}\n", encoding="utf-8")
        self.assertEqual(rs_static.s1_coverage(root=self.root).status, "FAIL", "no enum: no teeth")
        self.assertEqual(rs_static.s1_coverage("crates/none/src/git.rs", root=self.root).status, "SKIP")

    def test_s1_init_allows_only_init_args_and_its_one_caller(self):
        """S1i over a planted wrapper: "init" as INIT_ARGS, called from project_new.rs `create`,
        passes; "init" anywhere else, another write ("commit", "config --add"), another caller, or
        no INIT_ARGS at all fail. A path part (`.join("stash")`) is no argument."""
        wrapper = ('pub const INIT_ARGS: [&str; 1] = ["init"];\n'
                   'pub fn init_new_project(d: &Path) { init_command(d); }\n'
                   'pub fn stash_count(c: &Path) { c.join("logs").join("stash"); }\n'
                   'fn args() { vec!["rev-parse".into(), "status".into()] }\n')
        (self.src / "git.rs").write_text(wrapper, encoding="utf-8")
        (self.src / "project_new.rs").write_text("pub fn create() { crate::git::init_new_project(&d); }\n", encoding="utf-8")
        r = rs_static.s1_init(root=self.root)
        self.assertEqual(r.status, "PASS", r.details)
        for bad in ['fn x() { c.args(["init", "--bare"]); }\n', 'fn x() { c.arg("init"); }\n', 'fn x() { c.arg("commit"); }\n',
                    'fn x() { c.arg("config --add x y"); }\n', 'fn x() { c.args(["remote", "add"]); }\n']:
            (self.src / "git.rs").write_text(wrapper + bad, encoding="utf-8")
            self.assertEqual(rs_static.s1_init(root=self.root).status, "FAIL", bad)
        (self.src / "git.rs").write_text(wrapper, encoding="utf-8")
        (self.src / "server.rs").write_text("fn handle() { crate::git::init_new_project(&p); }\n", encoding="utf-8")
        r = rs_static.s1_init(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("server.rs: init_new_project called from fn handle", " ".join(r.details))
        (self.src / "server.rs").unlink()
        (self.src / "git.rs").write_text(wrapper.replace('["init"]', '[]'), encoding="utf-8")
        self.assertEqual(rs_static.s1_init(root=self.root).status, "FAIL", "no INIT_ARGS: no teeth")

    def test_s1_init_of_the_real_wrapper(self):
        self.assertEqual(rs_static.s1_init().status, "PASS", rs_static.s1_init().details)

    def test_s1_coverage_of_the_real_wrapper(self):
        self.assertEqual(rs_static.s1_coverage().status, "PASS", rs_static.s1_coverage().details)

    def test_s5t_allows_only_the_approved_shortcut_writers(self):
        notify = self.src / "notify"
        notify.mkdir(parents=True, exist_ok=True)
        good = ("fn plan() {}\nfn write_link() { link.Save(&p, true)?; }\nfn remove_link() { std::fs::remove_file(&p)?; }\n"
                "#[cfg(test)]\nmod tests { fn t() { std::fs::write(&p, b\"x\").unwrap(); } }\n")
        (notify / "shortcut.rs").write_text(good, encoding="utf-8")
        r = rs_static.s5_shortcut(root=self.root)
        self.assertEqual(r.status, "PASS", r.details)
        (notify / "shortcut.rs").write_text(good.replace("fn plan() {}", "fn plan() { std::fs::write(&p, b\"x\")?; }"), encoding="utf-8")
        self.assertEqual(rs_static.s5_shortcut(root=self.root).status, "FAIL", "a write in another function")
        (notify / "shortcut.rs").write_text(good, encoding="utf-8")
        (self.src / "elsewhere.rs").write_text("use windows::Win32::UI::Shell::IShellLinkW;\n", encoding="utf-8")
        r = rs_static.s5_shortcut(root=self.root)
        self.assertEqual(r.status, "FAIL")
        self.assertIn("names IShellLinkW", " ".join(r.details))

    def test_s5t_of_the_real_module(self):
        self.assertEqual(rs_static.s5_shortcut().status, "PASS", rs_static.s5_shortcut().details)

    def test_s7_catches_a_registry_write(self):
        self.assertEqual(rs_static.s7(root=self.root, exes=[]).status, "PASS")
        (self.src / "x.rs").write_text('fn f() { run("powershell", "Add-MpPreference -ExclusionPath C:\\\\x"); }\n',
                                       encoding="utf-8")
        self.assertEqual(rs_static.s7(root=self.root, exes=[]).status, "FAIL")

    def test_s7_reads_a_real_manifest(self):
        m = rs_static.exe_manifest(Path(os.environ["SystemRoot"]) / "System32" / "whoami.exe")
        self.assertIsNotNone(m, "LoadLibraryEx as a data file failed")
        self.assertIn("assembly", m or "")


class JunctionSafeDelete(unittest.TestCase):
    def test_delete_unlinks_and_keeps_the_target(self):
        check_scratch_root()
        base = SCRATCH / "selftest" / "junction"
        safe_rmtree(SCRATCH / "selftest")
        target = SCRATCH / "selftest" / "outside"
        target.mkdir(parents=True)
        (target / "sentinel.txt").write_text("keep\n", encoding="utf-8")
        (base / "node_modules-parent").mkdir(parents=True)
        link = base / "node_modules-parent" / "node_modules"
        run(["cmd", "/c", "mklink", "/J", str(link), str(target)], check=True)
        self.assertEqual(reparse_points(base), [link])
        self.assertEqual(len(rs_checks.outside_links(base)), 1)
        safe_rmtree(base)
        self.assertFalse(base.exists())
        self.assertTrue((target / "sentinel.txt").exists(), "the junction's target was followed")
        safe_rmtree(SCRATCH / "selftest")

    def test_refuses_outside_scratch(self):
        with self.assertRaises(SystemExit):
            safe_rmtree(Path(os.environ["TEMP"]) / "kaava-test")


class Redaction(unittest.TestCase):
    def test_profile_path_and_name_become_placeholders(self):
        import getpass

        from rs_common import redact
        home = str(Path.home())
        got = redact({"a": [home + "\\AppData\\x", home.replace("\\", "/") + "/y"], "n": 3,
                      "u": f"user {getpass.getuser().upper()}"})
        self.assertNotIn(Path.home().name.lower(), str(got).lower())
        self.assertIn("<user>", got["a"][0])
        self.assertEqual(got["n"], 3)

    def test_lfs_cache_is_exempt_and_nothing_else(self):
        self.assertTrue(rs_checks.lfs_cache("added .git/lfs/objects/b4"))
        self.assertTrue(rs_checks.lfs_cache("changed .git/lfs (mtime)"))
        self.assertFalse(rs_checks.lfs_cache("changed .git/index (mtime, hash)"))
        self.assertFalse(rs_checks.lfs_cache("added .git/lfsx"))


class Detector(unittest.TestCase):
    def test_line_ending_only_logic(self):
        raw = {"a.rs": (50, 50), "b.rs": (1, 1), "c.rs": (0, 0)}
        ign = {"a.rs": (0, 0), "b.rs": (1, 1)}
        orig = rs_checks.numstat
        try:
            rs_checks.numstat = lambda repo, spec, ignore_cr: ign if ignore_cr else raw
            self.assertEqual(rs_checks.line_ending_only(Path("."), "main", "x"), (["a.rs"], ["b.rs"], 0))
        finally:
            rs_checks.numstat = orig


class IndexProbe(unittest.TestCase):
    def test_numstat_index_parses_renames_and_binaries(self):
        out = "3\t1\tsrc/a.rs\0-\t-\tlogo.png\0" + "0\t0\t\0old.rs\0new.rs\0"
        orig = rs_checks.git
        try:
            rs_checks.git = lambda args, cwd, check=True: type("R", (), {"stdout": out})()
            self.assertEqual(rs_checks.numstat_index(Path("."), "x", False),
                             {"src/a.rs": (3, 1), "logo.png": (0, 0), "new.rs": (0, 0)})
        finally:
            rs_checks.git = orig


class WatchHelpers(unittest.TestCase):
    """rs_watch.py's pure parts: the p95 (nearest rank) and the watcher's place."""

    def test_p95_is_the_nearest_rank(self):
        import rs_watch
        self.assertIsNone(rs_watch.p95([]))
        self.assertEqual(rs_watch.p95([5]), 5)
        self.assertEqual(rs_watch.p95(list(range(1, 21))), 19)
        self.assertEqual(rs_watch.p95(list(range(1, 101))), 95)
        self.assertEqual(rs_watch.p95([3, 1, 2]), 3)

    def test_an_explicit_watcher_must_exist(self):
        import rs_watch
        self.assertIsNone(rs_watch.find_watcher(str(SCRATCH / "no-such" / "kaava-repo-watch.exe")))
