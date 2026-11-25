//! The terminal's font and size, read from the user's Windows Terminal settings (DESIGN §12a, plan
//! Task 14). **Read-only, always:** the file is opened for reading and nothing else, never written,
//! not even to add a profile. When Windows Terminal is not installed, or its settings cannot be
//! read or parsed, or set no font, the terminal uses WT's own default: Cascadia Mono, 12pt.
//!
//! - Where: the first that exists of the Store, Preview and unpackaged `settings.json`.
//! - Which profile: the one that runs the shell Kaava's sessions run (PowerShell 7 when `pwsh.exe`
//!   is on PATH, as the supervisor picks it, else Windows PowerShell), by its `source` or its
//!   `commandline`; else the `defaultProfile`. Values are layered as WT layers them:
//!   `profiles.defaults`, then the profile; `font.face` / `font.size` / `font.weight` /
//!   `font.cellHeight`, or the legacy `fontFace` / `fontSize` / `fontWeight`.
//! - Points become CSS pixels at 96 dpi (12pt = 16 px); the page's zoom does the OS scaling, as for
//!   the rest of the UI. Line height is 1.0 (the font's own, as WT) unless `font.cellHeight` sets it.
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What the terminal is drawn with.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalFont {
    /// The face, or a comma-separated list of faces, as WT takes it ("Cascadia Code, Segoe UI Emoji").
    pub face: String,
    /// The size in points, as the user set it.
    pub size_pt: f64,
    /// The size in CSS pixels at 96 dpi.
    pub size_px: f64,
    /// 100-900 (WT's names mapped to CSS weights).
    pub weight: u16,
    /// The cell height as a multiple of the font's own (WT's `font.cellHeight`); 1.0 when not set.
    pub line_height: f64,
    /// The WT profile the values came from ("PowerShell"), or None: the fallback.
    pub profile: Option<String>,
}

pub const FALLBACK_FACE: &str = "Cascadia Mono";
pub const FALLBACK_PT: f64 = 12.0;

impl TerminalFont {
    pub fn fallback() -> Self {
        TerminalFont { face: FALLBACK_FACE.into(), size_pt: FALLBACK_PT, size_px: px(FALLBACK_PT), weight: 400, line_height: 1.0, profile: None }
    }
}

/// Points to CSS pixels at 96 dpi.
fn px(pt: f64) -> f64 {
    pt * 96.0 / 72.0
}

/// The shell Kaava's sessions run, for picking the WT profile that runs it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// PowerShell 7 (`pwsh.exe`).
    Pwsh,
    /// Windows PowerShell (`powershell.exe`).
    WindowsPowerShell,
}

/// WT's settings files, in the order DESIGN §12a lists them: Store, Preview, unpackaged.
pub fn settings_paths(local_app_data: &Path) -> [PathBuf; 3] {
    [
        local_app_data.join(r"Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json"),
        local_app_data.join(r"Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json"),
        local_app_data.join(r"Microsoft\Windows Terminal\settings.json"),
    ]
}

/// The first of `paths` that can be read, read for reading only (`File::open`), or None.
pub fn read_first(paths: &[PathBuf]) -> Option<String> {
    use std::io::Read;
    paths.iter().find_map(|p| {
        let mut text = String::new();
        std::fs::File::open(p).ok()?.read_to_string(&mut text).ok()?;
        Some(text)
    })
}

/// The font for `shell` from WT's settings text, or the fallback when there is none, it does not
/// parse, or it sets no font. Never fails.
pub fn resolve(settings: Option<&str>, shell: Shell) -> TerminalFont {
    let Some(root) = parse(settings) else {
        return TerminalFont::fallback();
    };
    let (profile, layers) = profile_layers(&root, shell);
    // The profile's value, else the defaults' (WT's layering); within one layer `font.x`, else the legacy key.
    let get = |key: &str, legacy: &str| -> Option<&Value> {
        layers.iter().find_map(|layer| layer.get("font").and_then(|f| f.get(key)).or_else(|| layer.get(legacy)))
    };
    let face = get("face", "fontFace").and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty());
    let size_pt = get("size", "fontSize").and_then(Value::as_f64).filter(|s| (1.0..=128.0).contains(s));
    let weight = get("weight", "fontWeight").and_then(weight_of);
    let line_height = get("cellHeight", "").and_then(cell_height_of);
    if face.is_none() && size_pt.is_none() && weight.is_none() && line_height.is_none() {
        return TerminalFont::fallback();
    }
    let size_pt = size_pt.unwrap_or(FALLBACK_PT);
    TerminalFont {
        face: face.unwrap_or(FALLBACK_FACE).to_string(),
        size_pt,
        size_px: px(size_pt),
        weight: weight.unwrap_or(400),
        line_height: line_height.unwrap_or(1.0),
        profile: profile.and_then(|p| p.get("name")).and_then(Value::as_str).map(str::to_string).or_else(|| Some("defaults".into())),
    }
}

/// WT's settings text as JSON (JSONC stripped), or None when there is none or it does not parse.
pub fn parse(settings: Option<&str>) -> Option<Value> {
    settings.and_then(|s| serde_json::from_str::<Value>(&strip_jsonc(s)).ok())
}

/// The profile that runs `shell` (else the `defaultProfile`; hidden ones skipped), and the layers a
/// value is looked up in, as WT layers them: that profile, then `profiles.defaults`.
pub fn profile_layers(root: &Value, shell: Shell) -> (Option<&Value>, Vec<&Value>) {
    let (defaults, list) = match root.get("profiles") {
        Some(Value::Object(p)) => (p.get("defaults"), p.get("list").and_then(Value::as_array)),
        Some(Value::Array(list)) => (None, Some(list)),
        _ => (None, None),
    };
    let list: &[Value] = list.map_or(&[], Vec::as_slice);
    let visible = || list.iter().filter(|p| p.get("hidden").and_then(Value::as_bool) != Some(true));
    let profile = visible().find(|p| runs(p, shell)).or_else(|| {
        let default = root.get("defaultProfile")?.as_str()?;
        list.iter().find(|p| p.get("guid").and_then(Value::as_str).is_some_and(|g| g.eq_ignore_ascii_case(default)))
    });
    (profile, profile.into_iter().chain(defaults).collect())
}

/// Whether WT profile `p` runs `shell`: by its `source` (the dynamic PowerShell 7 profile), or by
/// the program its `commandline` starts.
fn runs(p: &Value, shell: Shell) -> bool {
    let source = p.get("source").and_then(Value::as_str).unwrap_or("");
    let program = p.get("commandline").and_then(Value::as_str).map(program_of).unwrap_or_default();
    match shell {
        Shell::Pwsh => source == "Windows.Terminal.PowershellCore" || program == "pwsh.exe" || program == "pwsh",
        Shell::WindowsPowerShell => program == "powershell.exe" || program == "powershell",
    }
}

/// The file name of the program a command line starts, lowercased: `"C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo` is `pwsh.exe`.
fn program_of(commandline: &str) -> String {
    let c = commandline.trim();
    let first = if let Some(rest) = c.strip_prefix('"') { rest.split('"').next().unwrap_or("") } else { c.split_whitespace().next().unwrap_or("") };
    first.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase()
}

/// WT's weight names (and numbers) as CSS weights, 100-900.
fn weight_of(v: &Value) -> Option<u16> {
    if let Some(n) = v.as_u64() {
        return (1..=1000).contains(&n).then(|| ((n as u16).clamp(100, 900) + 50) / 100 * 100);
    }
    Some(match v.as_str()? {
        "thin" => 100,
        "extra-light" => 200,
        "light" | "semi-light" => 300,
        "normal" => 400,
        "medium" => 500,
        "semi-bold" => 600,
        "bold" => 700,
        "extra-bold" => 800,
        "black" | "extra-black" => 900,
        _ => return None,
    })
}

/// `font.cellHeight` as a multiple of the font's height: a plain number ("1.2", or 1.2). A value in
/// units (px, pt) is not read: line height stays the font's own.
fn cell_height_of(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (0.5..=3.0).contains(&n).then_some(n)
}

/// JSONC (WT's settings) as JSON: `//` and `/* */` comments and trailing commas removed, strings
/// (escapes included) kept exactly.
pub fn strip_jsonc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '\\' {
                        if let Some(e) = chars.next() {
                            out.push(e);
                        }
                    } else if c == '"' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = '\0';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    // Trailing commas: a comma with only whitespace before the next `}` or `]` (comments are gone).
    let mut cleaned = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            cleaned.push(c);
            if c == '\\' && i + 1 < bytes.len() {
                cleaned.push(bytes[i + 1]);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            cleaned.push(c);
        } else if c == ',' && bytes[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|&n| n == '}' || n == ']') {
            // dropped
        } else {
            cleaned.push(c);
        }
        i += 1;
    }
    cleaned
}

/// The shell the supervisor would run: PowerShell 7 when `pwsh.exe` is on `path`, else Windows PowerShell.
pub fn shell_on(path: &std::ffi::OsStr) -> Shell {
    if std::env::split_paths(path).any(|d| d.join("pwsh.exe").is_file()) { Shell::Pwsh } else { Shell::WindowsPowerShell }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PWSH: &str = "{574e775e-4f2a-5b96-ac1e-a2962a402336}";
    const WINPS: &str = "{61c54bbd-c2c6-5271-96e7-009a87ff44bf}";

    /// WT's settings as it writes them: comments, a trailing comma, both PowerShells and a default.
    fn settings(defaults: &str, pwsh: &str, winps: &str, default: &str) -> String {
        format!(
            r#"// This file was initially generated by Windows Terminal
{{
    "$schema": "https://aka.ms/terminal-profiles-schema",
    "defaultProfile": "{default}", // the one a new tab opens
    /* block
       comment */
    "profiles": {{
        "defaults": {{ {defaults} }},
        "list": [
            {{ "guid": "{WINPS}", "name": "Windows PowerShell", "commandline": "%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", {winps} "hidden": false }},
            {{ "guid": "{PWSH}", "name": "PowerShell", "source": "Windows.Terminal.PowershellCore", {pwsh} "hidden": false }},
            {{ "guid": "{{0caa0dad-35be-5f56-a8ff-afceeeaa6101}}", "name": "Command Prompt", "commandline": "cmd.exe", "font": {{ "face": "Consolas" }}, }},
        ],
    }},
    "schemes": [],
}}"#
        )
    }

    #[test]
    fn jsonc_comments_and_trailing_commas_go_and_strings_stay_exactly() {
        let text = "{ // a comment\n \"a\": \"http://x // not a comment /* nor this */\", /* gone */ \"b\": [1, 2,], \"c\": \"q\\\"//\", }";
        let v: Value = serde_json::from_str(&strip_jsonc(text)).expect("JSON after stripping");
        assert_eq!(v["a"], "http://x // not a comment /* nor this */");
        assert_eq!(v["b"], serde_json::json!([1, 2]));
        assert_eq!(v["c"], "q\"//", "an escaped quote does not end the string");
        assert_eq!(strip_jsonc(r#"{"a":"x,}"}"#), r#"{"a":"x,}"}"#, "a comma before }} inside a string is kept");
    }

    #[test]
    fn the_profile_of_kaavas_shell_is_layered_over_the_defaults_and_points_become_pixels() {
        let s = settings(r#""font": { "face": "Cascadia Code", "size": 11 }"#, r#""font": { "size": 13.5 },"#, "", WINPS);
        let f = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((f.face.as_str(), f.size_pt, f.size_px, f.weight, f.line_height), ("Cascadia Code", 13.5, 18.0, 400, 1.0));
        assert_eq!(f.profile.as_deref(), Some("PowerShell"), "chosen by its source, not the default profile");
        let f = resolve(Some(&s), Shell::WindowsPowerShell);
        assert_eq!((f.face.as_str(), f.size_px), ("Cascadia Code", 11.0 * 96.0 / 72.0), "the defaults only");
        assert_eq!(f.profile.as_deref(), Some("Windows PowerShell"), "chosen by its commandline");
    }

    #[test]
    fn twelve_points_are_sixteen_pixels() {
        let s = settings(r#""font": { "size": 12 }"#, "", "", PWSH);
        assert_eq!(resolve(Some(&s), Shell::Pwsh).size_px, 16.0);
    }

    #[test]
    fn the_legacy_keys_are_read_and_font_keys_win_over_them_in_the_same_layer() {
        let s = settings(r#""fontFace": "Consolas", "fontSize": 10"#, r#""fontFace": "Fira Code", "font": { "face": "JetBrains Mono" },"#, "", PWSH);
        let f = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((f.face.as_str(), f.size_pt), ("JetBrains Mono", 10.0));
        let s = settings(r#""fontFace": "Consolas", "fontSize": 10"#, "", "", PWSH);
        assert_eq!(resolve(Some(&s), Shell::Pwsh).face, "Consolas");
    }

    #[test]
    fn weight_and_cell_height_are_read_when_set() {
        let s = settings("", r#""font": { "weight": "semi-bold", "cellHeight": "1.2" },"#, "", PWSH);
        let f = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((f.weight, f.line_height, f.face.as_str(), f.size_pt), (600, 1.2, FALLBACK_FACE, FALLBACK_PT));
        let s = settings("", r#""font": { "weight": 350, "cellHeight": "1.2px" },"#, "", PWSH);
        let f = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((f.weight, f.line_height), (400, 1.0), "350 rounds to 400; a height in pixels is not read");
    }

    #[test]
    fn with_no_profile_for_the_shell_the_default_profile_is_used() {
        let s = settings("", "", r#""font": { "face": "Lucida Console" },"#, WINPS).replace("Windows.Terminal.PowershellCore", "Something.Else");
        let f = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((f.face.as_str(), f.profile.as_deref()), ("Lucida Console", Some("Windows PowerShell")));
    }

    #[test]
    fn a_hidden_profile_is_not_the_shells_and_the_default_profile_is_used() {
        let s = settings("", r#""font": { "face": "Hidden Face" },"#, r#""font": { "face": "Lucida Console" },"#, WINPS);
        let hidden = s.replacen(r#""font": { "face": "Hidden Face" }, "hidden": false"#, r#""font": { "face": "Hidden Face" }, "hidden": true"#, 1);
        assert_ne!(hidden, s);
        assert_eq!(resolve(Some(&s), Shell::Pwsh).face, "Hidden Face");
        assert_eq!(resolve(Some(&hidden), Shell::Pwsh).face, "Lucida Console", "hidden in WT: the default profile instead");
    }

    #[test]
    fn a_missing_broken_or_fontless_file_gives_cascadia_mono_twelve_points() {
        let fallback = TerminalFont { face: "Cascadia Mono".into(), size_pt: 12.0, size_px: 16.0, weight: 400, line_height: 1.0, profile: None };
        assert_eq!(resolve(None, Shell::Pwsh), fallback, "no file");
        assert_eq!(resolve(Some("{ \"profiles\": { "), Shell::Pwsh), fallback, "broken JSON");
        assert_eq!(resolve(Some(""), Shell::Pwsh), fallback, "empty");
        assert_eq!(resolve(Some(&settings("", "", "", PWSH)), Shell::Pwsh), fallback, "no font set");
        assert_eq!(resolve(Some("[1, 2]"), Shell::Pwsh), fallback, "not an object");
        assert_eq!(resolve(Some(&settings(r#""font": { "size": "big", "face": 3 }"#, "", "", PWSH)), Shell::Pwsh), fallback, "values of the wrong type");
    }

    #[test]
    fn the_first_settings_file_that_exists_is_read_and_none_is_written() {
        let dir = std::env::temp_dir().join(format!("kaava-wt-font-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = settings_paths(&dir);
        assert_eq!(read_first(&paths), None, "none installed");
        std::fs::create_dir_all(paths[2].parent().unwrap()).unwrap();
        std::fs::write(&paths[2], "unpackaged").unwrap();
        assert_eq!(read_first(&paths).as_deref(), Some("unpackaged"));
        std::fs::create_dir_all(paths[1].parent().unwrap()).unwrap();
        std::fs::write(&paths[1], "preview").unwrap();
        assert_eq!(read_first(&paths).as_deref(), Some("preview"), "Preview before unpackaged");
        let before: Vec<_> = paths.iter().map(|p| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().unwrap()))).collect();
        let _ = read_first(&paths);
        let after: Vec<_> = paths.iter().map(|p| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().unwrap()))).collect();
        assert_eq!(before, after, "reading changes no file");
        assert!(paths[0].ends_with(r"Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_profile_is_matched_by_the_program_its_command_line_starts() {
        assert_eq!(program_of(r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo"#), "pwsh.exe");
        assert_eq!(program_of(r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"), "powershell.exe");
        assert_eq!(program_of("pwsh -nol"), "pwsh");
        assert_eq!(program_of("C:/tools/PWSH.EXE"), "pwsh.exe");
    }
}
