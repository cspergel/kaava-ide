//! The terminal's colours from the user's Windows Terminal profile (Customize → Terminal colours →
//! Windows Terminal's scheme). **Read-only, always,** like the font (wt_font.rs): the same settings
//! file, opened for reading only, the same profile, layered the same way.
//!
//! - The scheme's name: the profile's `colorScheme`, else `profiles.defaults`', else WT's own
//!   default, Campbell. WT also takes `{ "dark": …, "light": … }` (a scheme per app theme): both
//!   are resolved, and the page picks by its theme.
//! - The scheme: the user's `schemes` first (one named as a built-in replaces it, as in WT), then
//!   WT's built-in schemes, which are not in settings.json and so are embedded below. A name found
//!   nowhere gives Campbell, and says so.
//! - A profile (or the defaults) may override a scheme's `foreground`, `background`, `cursorColor`
//!   and `selectionBackground`, as in WT.
//! - The reply is xterm.js's theme, ready to set (WT's `purple` is `magenta`; the cursor's text is
//!   the background; the selection translucent, since WT's default `#FFFFFF` drawn opaque would hide
//!   the letters), and whether the scheme is light (its background past the middle luminance). A
//!   colour missing or not `#rgb` / `#rrggbb` in a user's scheme is taken from Campbell.
use crate::wt_font::{self, Shell};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// One resolved scheme, as xterm.js takes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scheme {
    /// The scheme shown (Campbell when the one asked for was not found).
    pub name: String,
    /// The name the settings asked for but that no scheme has, if any.
    pub missing: Option<String>,
    /// Its background is light (relative luminance over 0.179, where black and white text meet).
    pub light: bool,
    /// Customize's words, as the font's line says it: "One Half Dark · from Windows Terminal (PowerShell)".
    pub label: String,
    /// xterm.js's `ITheme`: foreground, background, cursor, cursorAccent, selectionBackground
    /// (`rgba(…, 0.35)`) and the 16 ANSI colours (`#rrggbb`).
    pub theme: BTreeMap<&'static str, String>,
}

/// The selection's opacity over the text.
const SELECTION_ALPHA: f64 = 0.35;

fn channel(hex: &str, i: usize) -> u8 {
    u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0)
}

/// WCAG's relative luminance of `#rrggbb`.
fn luminance(hex: &str) -> f64 {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(channel(hex, 1)) + 0.7152 * lin(channel(hex, 3)) + 0.0722 * lin(channel(hex, 5))
}

/// A scheme's colours (`KEYS`, `#rrggbb`) as the reply gives them.
fn finish(name: String, missing: Option<String>, mut colors: BTreeMap<&'static str, String>, from: Option<&str>) -> Scheme {
    let label = match (&missing, from) {
        (Some(asked), _) => format!("{DEFAULT_SCHEME} · \"{asked}\" is not in Windows Terminal's schemes"),
        (None, None) => format!("{name} · Windows Terminal's default"),
        (None, Some(profile)) => format!("{name} · from Windows Terminal ({profile})"),
    };
    let light = luminance(&colors["background"]) > 0.179;
    let sel = &colors["selectionBackground"];
    let rgba = format!("rgba({}, {}, {}, {SELECTION_ALPHA})", channel(sel, 1), channel(sel, 3), channel(sel, 5));
    colors.insert("selectionBackground", rgba);
    colors.insert("cursorAccent", colors["background"].clone());
    Scheme { name, missing, light, label, theme: colors }
}

/// The scheme for each app theme (the same one unless the settings name one per theme).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSchemes {
    /// The WT profile the name came from ("PowerShell"), "defaults", or None: WT's own default.
    pub profile: Option<String>,
    pub dark: Scheme,
    pub light: Scheme,
}

/// xterm.js's names, in the order of each built-in's colours below.
const KEYS: [&str; 20] = [
    "foreground", "background", "cursor", "selectionBackground", "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightMagenta", "brightCyan", "brightWhite",
];

/// WT's name for each of `KEYS` in a scheme.
fn wt_key(key: &str) -> &str {
    match key {
        "cursor" => "cursorColor",
        "magenta" => "purple",
        "brightMagenta" => "brightPurple",
        k => k,
    }
}

pub const DEFAULT_SCHEME: &str = "Campbell";

/// Windows Terminal's built-in colour schemes, as its defaults.json (WT 1.25) defines them, which
/// settings.json does not contain. Windows Terminal is © Microsoft Corporation, MIT License
/// (https://github.com/microsoft/terminal). A scheme there with no `selectionBackground` has WT's
/// default, #FFFFFF. Order: `KEYS`.
const BUILT_IN: [(&str, [&str; 20]); 16] = [
    ("Dimidium", ["#BAB7B6", "#141414", "#37E57B", "#8DB8E5", "#000000", "#CF494C", "#60B442", "#DB9C11", "#0575D8", "#AF5ED2", "#1DB6BB", "#BAB7B6", "#817E7E", "#FF643B", "#37E57B", "#FCCD1A", "#688DFD", "#ED6FE9", "#32E0FB", "#DEE3E4"]),
    ("Ottosson", ["#BEBEBE", "#000000", "#FFFFFF", "#92A4FD", "#000000", "#BE2C21", "#3FAE3A", "#BE9A4A", "#204DBE", "#BB54BE", "#00A7B2", "#BEBEBE", "#808080", "#FF3E30", "#58EA51", "#FFC944", "#2F6AFF", "#FC74FF", "#00E1F0", "#FFFFFF"]),
    ("Campbell", ["#CCCCCC", "#0C0C0C", "#FFFFFF", "#FFFFFF", "#0C0C0C", "#C50F1F", "#13A10E", "#C19C00", "#0037DA", "#881798", "#3A96DD", "#CCCCCC", "#767676", "#E74856", "#16C60C", "#F9F1A5", "#3B78FF", "#B4009E", "#61D6D6", "#F2F2F2"]),
    ("Campbell Powershell", ["#CCCCCC", "#012456", "#FFFFFF", "#FFFFFF", "#0C0C0C", "#C50F1F", "#13A10E", "#C19C00", "#0037DA", "#881798", "#3A96DD", "#CCCCCC", "#767676", "#E74856", "#16C60C", "#F9F1A5", "#3B78FF", "#B4009E", "#61D6D6", "#F2F2F2"]),
    ("Vintage", ["#C0C0C0", "#000000", "#FFFFFF", "#FFFFFF", "#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#C0C0C0", "#808080", "#FF0000", "#00FF00", "#FFFF00", "#0000FF", "#FF00FF", "#00FFFF", "#FFFFFF"]),
    ("One Half Dark", ["#DCDFE4", "#282C34", "#FFFFFF", "#FFFFFF", "#282C34", "#E06C75", "#98C379", "#E5C07B", "#61AFEF", "#C678DD", "#56B6C2", "#DCDFE4", "#5A6374", "#E06C75", "#98C379", "#E5C07B", "#61AFEF", "#C678DD", "#56B6C2", "#DCDFE4"]),
    ("One Half Light", ["#383A42", "#FAFAFA", "#4F525D", "#383A42", "#383A42", "#E45649", "#50A14F", "#C18301", "#0184BC", "#A626A4", "#0997B3", "#FAFAFA", "#4F525D", "#DF6C75", "#98C379", "#E4C07A", "#61AFEF", "#C577DD", "#56B5C1", "#FFFFFF"]),
    ("Solarized Dark", ["#839496", "#002B36", "#FFFFFF", "#FFFFFF", "#002B36", "#DC322F", "#859900", "#B58900", "#268BD2", "#D33682", "#2AA198", "#EEE8D5", "#073642", "#CB4B16", "#586E75", "#657B83", "#839496", "#6C71C4", "#93A1A1", "#FDF6E3"]),
    ("Solarized Light", ["#657B83", "#FDF6E3", "#002B36", "#2C4D57", "#002B36", "#DC322F", "#859900", "#B58900", "#268BD2", "#D33682", "#2AA198", "#EEE8D5", "#073642", "#CB4B16", "#586E75", "#657B83", "#839496", "#6C71C4", "#93A1A1", "#FDF6E3"]),
    ("Tango Dark", ["#D3D7CF", "#000000", "#FFFFFF", "#FFFFFF", "#000000", "#CC0000", "#4E9A06", "#C4A000", "#3465A4", "#75507B", "#06989A", "#D3D7CF", "#555753", "#EF2929", "#8AE234", "#FCE94F", "#729FCF", "#AD7FA8", "#34E2E2", "#EEEEEC"]),
    ("Tango Light", ["#555753", "#FFFFFF", "#000000", "#141414", "#000000", "#CC0000", "#4E9A06", "#C4A000", "#3465A4", "#75507B", "#06989A", "#D3D7CF", "#555753", "#EF2929", "#8AE234", "#FCE94F", "#729FCF", "#AD7FA8", "#34E2E2", "#EEEEEC"]),
    ("Dark+", ["#CCCCCC", "#1E1E1E", "#808080", "#FFFFFF", "#000000", "#CD3131", "#0DBC79", "#E5E510", "#2472C8", "#BC3FBC", "#11A8CD", "#E5E5E5", "#666666", "#F14C4C", "#23D18B", "#F5F543", "#3B8EEA", "#D670D6", "#29B8DB", "#E5E5E5"]),
    ("VSCode Dark Modern", ["#CCCCCC", "#1F1F1F", "#FFFFFF", "#264F78", "#000000", "#CD3131", "#0DBC79", "#E5E510", "#2472C8", "#BC3FBC", "#11A8CD", "#E5E5E5", "#666666", "#F14C4C", "#23D18B", "#F5F543", "#3B8EEA", "#D670D6", "#29B8DB", "#E5E5E5"]),
    ("VSCode Light Modern", ["#3B3B3B", "#FFFFFF", "#000000", "#ADD6FF", "#000000", "#CD3131", "#00BC00", "#949800", "#0451A5", "#BC05BC", "#0598BC", "#555555", "#666666", "#CD3131", "#14CE14", "#B5BA00", "#0451A5", "#BC05BC", "#0598BC", "#A5A5A5"]),
    ("CGA", ["#AAAAAA", "#000000", "#00AA00", "#FFFFFF", "#000000", "#AA0000", "#00AA00", "#AA5500", "#0000AA", "#AA00AA", "#00AAAA", "#AAAAAA", "#555555", "#FF5555", "#55FF55", "#FFFF55", "#5555FF", "#FF55FF", "#55FFFF", "#FFFFFF"]),
    ("IBM 5153", ["#AAAAAA", "#000000", "#00AA00", "#FFFFFF", "#000000", "#AA0000", "#00AA00", "#C47E00", "#0000AA", "#AA00AA", "#00AAAA", "#AAAAAA", "#555555", "#FF5555", "#55FF55", "#FFFF55", "#5555FF", "#FF55FF", "#55FFFF", "#FFFFFF"]),
];

/// A colour as WT takes it, `#rgb` or `#rrggbb`, as lowercase `#rrggbb`; None for anything else.
fn color(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    let hex = s.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        3 => Some(format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>().to_ascii_lowercase())),
        _ => None,
    }
}

fn built_in(name: &str) -> Option<BTreeMap<&'static str, String>> {
    let (_, values) = BUILT_IN.iter().find(|(n, _)| *n == name)?;
    Some(KEYS.iter().zip(values).map(|(k, v)| (*k, v.to_ascii_lowercase())).collect())
}

fn campbell() -> BTreeMap<&'static str, String> {
    built_in(DEFAULT_SCHEME).expect("Campbell is built in")
}

/// The scheme named `name` (its name, the name missing, its colours): the user's (`schemes`,
/// missing colours from Campbell), else WT's built-in, else Campbell with `missing` set.
type Found = (String, Option<String>, BTreeMap<&'static str, String>);
fn scheme(root: &Value, name: &str) -> Found {
    let user = root.get("schemes").and_then(Value::as_array).and_then(|list| list.iter().find(|s| s.get("name").and_then(Value::as_str) == Some(name)));
    if let Some(s) = user {
        let base = campbell();
        let colors = KEYS.iter().map(|k| (*k, s.get(wt_key(k)).and_then(color).unwrap_or_else(|| base[k].clone()))).collect();
        return (name.to_string(), None, colors);
    }
    match built_in(name) {
        Some(colors) => (name.to_string(), None, colors),
        None => (DEFAULT_SCHEME.into(), Some(name.to_string()), campbell()),
    }
}

/// The schemes for `shell`'s profile from WT's settings text (wt_font's profile and layers). Never fails.
pub fn resolve(settings: Option<&str>, shell: Shell) -> TerminalSchemes {
    let wts_default = || {
        let (name, missing, colors) = scheme(&Value::Null, DEFAULT_SCHEME);
        finish(name, missing, colors, None)
    };
    let fallback = || TerminalSchemes { profile: None, dark: wts_default(), light: wts_default() };
    let Some(root) = wt_font::parse(settings) else { return fallback() };
    if !root.is_object() {
        return fallback();
    }
    let (profile, layers) = wt_font::profile_layers(&root, shell);
    // The first layer that names a scheme (a name, or one per theme), and which layer it was.
    let named = layers.iter().enumerate().find_map(|(i, l)| match l.get("colorScheme") {
        Some(Value::String(n)) if !n.trim().is_empty() => Some((i, n.clone(), n.clone())),
        Some(Value::Object(o)) => {
            let dark = o.get("dark").and_then(Value::as_str).filter(|n| !n.trim().is_empty());
            let light = o.get("light").and_then(Value::as_str).filter(|n| !n.trim().is_empty());
            let (d, l) = (dark.or(light)?, light.or(dark)?);
            Some((i, d.to_string(), l.to_string()))
        }
        _ => None,
    });
    let from = match named {
        Some((i, _, _)) if profile.is_some() && i == 0 => profile.and_then(|p| p.get("name")).and_then(Value::as_str).map(str::to_string),
        Some(_) => Some("defaults".to_string()),
        None => None,
    };
    let (dark_name, light_name) = named.map(|(_, d, l)| (d, l)).unwrap_or_else(|| (DEFAULT_SCHEME.into(), DEFAULT_SCHEME.into()));
    // A profile's own colours over the scheme's (the profile's first, then the defaults').
    let overrides = |(name, missing, mut colors): Found| {
        for key in ["foreground", "background", "cursor", "selectionBackground"] {
            if let Some(c) = layers.iter().find_map(|l| l.get(wt_key(key)).and_then(color)) {
                colors.insert(key, c);
            }
        }
        finish(name, missing, colors, from.as_deref())
    };
    let (dark, light) = (overrides(scheme(&root, &dark_name)), overrides(scheme(&root, &light_name)));
    TerminalSchemes { profile: from, dark, light }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PWSH: &str = "{574e775e-4f2a-5b96-ac1e-a2962a402336}";

    /// WT's settings with the PowerShell 7 profile and its defaults (each a JSON fragment), and user schemes.
    fn settings(defaults: &str, pwsh: &str, schemes: &str) -> String {
        format!(
            r#"// generated by Windows Terminal
{{
    "defaultProfile": "{PWSH}",
    "profiles": {{
        "defaults": {{ {defaults} }},
        "list": [
            {{ "guid": "{PWSH}", "name": "PowerShell", "source": "Windows.Terminal.PowershellCore", {pwsh} "hidden": false }},
        ],
    }},
    "schemes": [ {schemes} ],
}}"#
        )
    }

    #[test]
    fn the_profiles_scheme_is_used_over_the_defaults() {
        let s = settings(r#""colorScheme": "Vintage""#, r#""colorScheme": "One Half Dark","#, "");
        let r = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.light.name.as_str(), r.profile.as_deref()), ("One Half Dark", "One Half Dark", Some("PowerShell")));
        assert_eq!(r.dark.theme["background"], "#282c34");
        assert_eq!(r.dark.theme["magenta"], "#c678dd", "WT's purple is xterm.js's magenta");
        assert_eq!(r.dark.missing, None);
    }

    #[test]
    fn with_none_in_the_profile_the_defaults_scheme_is_used() {
        let s = settings(r#""colorScheme": "Tango Light""#, "", "");
        let r = resolve(Some(&s), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.profile.as_deref()), ("Tango Light", Some("defaults")));
        assert_eq!(r.dark.theme["foreground"], "#555753");
        assert_eq!(r.dark.theme["brightWhite"], "#eeeeec");
    }

    #[test]
    fn a_built_in_scheme_by_name_has_wts_values() {
        let r = resolve(Some(&settings("", r#""colorScheme": "Solarized Light","#, "")), Shell::Pwsh);
        let c = &r.dark.theme;
        assert_eq!(c.len(), 21, "20 colours and the cursor's text");
        assert_eq!((c["background"].as_str(), c["foreground"].as_str(), c["cursor"].as_str(), c["selectionBackground"].as_str()), ("#fdf6e3", "#657b83", "#002b36", "rgba(44, 77, 87, 0.35)"));
        assert_eq!((c["cursorAccent"].as_str(), r.dark.light), ("#fdf6e3", true));
        assert_eq!((c["black"].as_str(), c["brightMagenta"].as_str(), c["brightWhite"].as_str()), ("#002b36", "#6c71c4", "#fdf6e3"));
    }

    #[test]
    fn a_missing_scheme_falls_back_to_campbell_and_says_which_was_asked_for() {
        let r = resolve(Some(&settings("", r#""colorScheme": "Dracula","#, "")), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.dark.missing.as_deref()), ("Campbell", Some("Dracula")));
        assert_eq!(r.dark.theme["background"], "#0c0c0c");
        assert_eq!(r.dark.theme["foreground"], "#cccccc");
    }

    #[test]
    fn nothing_set_no_file_or_a_broken_one_is_campbell_wts_default() {
        for text in [None, Some("{ broken"), Some(""), Some("[1]")] {
            let r = resolve(text, Shell::Pwsh);
            assert_eq!((r.dark.name.as_str(), r.dark.missing.as_deref(), r.profile.as_deref()), ("Campbell", None, None), "{text:?}");
            assert_eq!(r.dark.theme["background"], "#0c0c0c");
            assert!(!r.dark.light, "Campbell is dark");
            assert_eq!(r.light, r.dark);
        }
        let r = resolve(Some(&settings("", "", "")), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.profile.as_deref()), ("Campbell", None), "no colorScheme anywhere");
    }

    #[test]
    fn a_user_scheme_overrides_a_built_in_of_the_same_name_and_fills_what_it_lacks_from_campbell() {
        let mine = r##"{ "name": "Campbell", "background": "#101820", "foreground": "#FED", "purple": "#AA33CC", "red": "not a colour" }"##;
        let r = resolve(Some(&settings("", r#""colorScheme": "Campbell","#, mine)), Shell::Pwsh);
        assert_eq!((r.dark.theme["background"].as_str(), r.dark.theme["foreground"].as_str(), r.dark.theme["magenta"].as_str()), ("#101820", "#ffeedd", "#aa33cc"));
        assert_eq!(r.dark.theme["red"], "#c50f1f", "a bad colour is Campbell's");
        assert_eq!(r.dark.theme["green"], "#13a10e", "a missing colour is Campbell's");
        let own = r##"{ "name": "Mine", "background": "#202020", "foreground": "#e0e0e0" }"##;
        let r = resolve(Some(&settings("", r#""colorScheme": "Mine","#, own)), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.dark.theme["background"].as_str()), ("Mine", "#202020"));
    }

    #[test]
    fn a_scheme_per_theme_resolves_both_and_one_alone_serves_both() {
        let r = resolve(Some(&settings("", r#""colorScheme": { "dark": "One Half Dark", "light": "One Half Light" },"#, "")), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.light.name.as_str()), ("One Half Dark", "One Half Light"));
        let r = resolve(Some(&settings("", r#""colorScheme": { "light": "Tango Light" },"#, "")), Shell::Pwsh);
        assert_eq!((r.dark.name.as_str(), r.light.name.as_str()), ("Tango Light", "Tango Light"));
    }

    #[test]
    fn a_profiles_own_colours_override_its_scheme() {
        let r = resolve(Some(&settings(r##""cursorColor": "#ff0000""##, r##""colorScheme": "Vintage", "background": "#111111","##, "")), Shell::Pwsh);
        assert_eq!((r.dark.theme["background"].as_str(), r.dark.theme["cursor"].as_str(), r.dark.theme["foreground"].as_str()), ("#111111", "#ff0000", "#c0c0c0"));
    }

    /// The reply is xterm.js's theme: the cursor's text is the background, the selection translucent,
    /// and light or dark by the background's luminance, at the middle (0.179).
    #[test]
    fn the_reply_is_xtermjs_theme_and_says_whether_the_scheme_is_light() {
        let mut colors = campbell();
        colors.insert("selectionBackground", "#383a42".into());
        let s = finish("X".into(), None, colors.clone(), None);
        assert_eq!((s.theme["selectionBackground"].as_str(), s.theme["cursorAccent"].as_str(), s.theme["red"].as_str()), ("rgba(56, 58, 66, 0.35)", "#0c0c0c", "#c50f1f"));
        let tone = |bg: &str| {
            let mut c = colors.clone();
            c.insert("background", bg.into());
            finish("X".into(), None, c, None).light
        };
        assert_eq!([tone("#fafafa"), tone("#fdf6e3"), tone("#767676"), tone("#757575"), tone("#012456"), tone("#282c34")], [true, true, true, false, false, false]);
    }

    /// Customize says the scheme and where it came from, as the font's line does.
    #[test]
    fn the_label_says_the_scheme_and_where_it_came_from() {
        let r = resolve(Some(&settings("", r#""colorScheme": "One Half Dark","#, "")), Shell::Pwsh);
        assert_eq!(r.dark.label, "One Half Dark · from Windows Terminal (PowerShell)");
        let r = resolve(Some(&settings(r#""colorScheme": "Vintage""#, "", "")), Shell::Pwsh);
        assert_eq!(r.dark.label, "Vintage · from Windows Terminal (defaults)");
        assert_eq!(resolve(None, Shell::Pwsh).dark.label, "Campbell · Windows Terminal's default");
        let r = resolve(Some(&settings("", r#""colorScheme": "Dracula","#, "")), Shell::Pwsh);
        assert_eq!(r.dark.label, "Campbell · \"Dracula\" is not in Windows Terminal's schemes");
    }

    #[test]
    fn every_built_in_has_valid_colours_and_campbell_is_one() {
        assert!(BUILT_IN.iter().any(|(n, _)| *n == DEFAULT_SCHEME));
        for (name, values) in BUILT_IN {
            for v in values {
                assert!(color(&Value::String(v.into())).is_some(), "{name}: {v}");
            }
        }
        for n in ["Campbell", "Campbell Powershell", "One Half Dark", "One Half Light", "Tango Dark", "Tango Light", "Vintage", "Solarized Dark", "Solarized Light"] {
            assert!(built_in(n).is_some(), "{n}");
        }
    }

    #[test]
    fn reading_the_scheme_changes_no_file() {
        let dir = std::env::temp_dir().join(format!("kaava-wt-scheme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = wt_font::settings_paths(&dir);
        std::fs::create_dir_all(paths[0].parent().unwrap()).unwrap();
        let text = settings("", r#""colorScheme": "One Half Light","#, "");
        std::fs::write(&paths[0], &text).unwrap();
        let before = std::fs::metadata(&paths[0]).map(|m| (m.len(), m.modified().unwrap())).unwrap();
        let read = wt_font::read_first(&paths);
        let r = resolve(read.as_deref(), Shell::Pwsh);
        assert_eq!(r.light.name, "One Half Light");
        let after = std::fs::metadata(&paths[0]).map(|m| (m.len(), m.modified().unwrap())).unwrap();
        assert_eq!(before, after, "reading changes no file");
        assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
