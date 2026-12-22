//! Warpzone's common settings (display mode, vsync, volumes, language), set once in the
//! launcher for every game (`<home>/settings.json` or `WARPZONE_SETTINGS`, read through
//! `warpzone_kit::settings`), as changes to Horizon's own options.
//!
//! A value is applied when it differs from the one applied last (kept in a small marker
//! file beside options.txt): the launcher's choice wins once, and what the player changes
//! afterwards in Minecraft's own Options stays until the launcher's value changes again.

use std::path::Path;
use warpzone_kit::settings::{CommonSettings, DisplayMode, gain};

/// What to change in options.txt. `None`: leave the option as it is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes {
    /// `fullscreen`, `exclusiveFullscreen`.
    pub fullscreen: Option<(bool, bool)>,
    pub vsync: Option<bool>,
    /// Minecraft's linear volumes (`soundCategory_master`, `_music`, every other source).
    pub master: Option<f32>,
    pub music: Option<f32>,
    pub effects: Option<f32>,
    /// A Minecraft language code (`de_de`).
    pub language: Option<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// The values one application took, as the marker keeps them.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Applied {
    display: Option<String>,
    vsync: Option<bool>,
    master: Option<f32>,
    music: Option<f32>,
    effects: Option<f32>,
    language: Option<String>,
}

/// The common settings to apply (only those that changed since `marker` was written), and
/// the marker written for the next start. Without a settings file only the language is
/// taken (the system's, the first time): Minecraft's own defaults stay.
///
/// `existing`: options.txt was there before (an earlier version, or upstream Horizon). Then
/// the system's language is not forced on a player who may have picked another.
pub fn changes(marker: &Path, existing: bool) -> Changes {
    if !crate::enabled() {
        return Changes::default();
    }
    let path = warpzone_kit::settings::path();
    let settings = path.is_file().then(|| warpzone_kit::settings::load(&path));
    let before: Applied = std::fs::read_to_string(marker)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let system = system_language();
    let first = !marker.exists();
    let (mut changes, now) = diff(settings.as_ref(), &before, system.as_deref());
    let launcher_language = settings
        .as_ref()
        .is_some_and(|s| !s.language.is_empty() && s.language != "auto");
    if first && existing && !launcher_language {
        changes.language = None;
    }
    if now != before
        && let Ok(text) = serde_json::to_string(&now)
        && let Err(e) = std::fs::write(marker, text)
    {
        log::warn!("Warpzone: common settings marker not written: {e}");
    }
    changes
}

fn diff(
    settings: Option<&CommonSettings>,
    before: &Applied,
    system: Option<&str>,
) -> (Changes, Applied) {
    let mut now = before.clone();
    let mut out = Changes::default();
    if let Some(s) = settings {
        let display = match s.display {
            DisplayMode::Borderless => "borderless",
            DisplayMode::Fullscreen => "fullscreen",
            DisplayMode::Windowed => "windowed",
        };
        if before.display.as_deref() != Some(display) {
            out.fullscreen = Some(match s.display {
                DisplayMode::Borderless => (true, false),
                DisplayMode::Fullscreen => (true, true),
                DisplayMode::Windowed => (false, false),
            });
            now.display = Some(display.into());
        }
        if before.vsync != Some(s.vsync) {
            out.vsync = Some(s.vsync);
            now.vsync = Some(s.vsync);
        }
        // Perceptual volumes: Minecraft multiplies master by the source's volume, so each
        // takes its own v² (the product is the kit's music_gain / effects_gain).
        let v = &s.volume;
        for (value, was, slot) in [
            (v.master, before.master, &mut out.master),
            (v.music, before.music, &mut out.music),
            (v.effects, before.effects, &mut out.effects),
        ] {
            if was.is_none_or(|w| (w - value).abs() > 1e-4) {
                *slot = Some(gain(value));
            }
        }
        now.master = Some(v.master);
        now.music = Some(v.music);
        now.effects = Some(v.effects);
    }
    let wanted = match settings {
        Some(s) if !s.language.is_empty() && s.language != "auto" => Some(s.language.clone()),
        _ => system.map(String::from),
    };
    let wanted = wanted.as_deref().and_then(minecraft_language);
    if let Some(lang) = wanted
        && before.language.as_deref() != Some(lang.as_str())
    {
        now.language = Some(lang.clone());
        out.language = Some(lang);
    }
    (out, now)
}

/// The system's language: Android's (horizon-android sets `HORIZON_SYSTEM_LANGUAGE`), else
/// the locale's.
fn system_language() -> Option<String> {
    std::env::var("HORIZON_SYSTEM_LANGUAGE")
        .ok()
        .filter(|l| !l.is_empty())
        .or_else(sys_locale::get_locale)
}

/// A language tag (`de`, `de-AT`, `zh-Hans`, `pt_BR`) as Minecraft's language code, for the
/// languages Minecraft has. `None` for one it lacks.
pub fn minecraft_language(tag: &str) -> Option<String> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    let tag = tag.split('.').next().unwrap_or("");
    let mut parts = tag.split('-');
    let lang = parts.next().filter(|l| !l.is_empty())?;
    let rest: Vec<&str> = parts.collect();
    let code = match (lang, rest.first().copied()) {
        ("zh", Some("hant" | "tw" | "hk" | "mo")) => "zh_tw",
        ("zh", _) => "zh_cn",
        ("pt", Some("br")) => "pt_br",
        ("pt", _) => "pt_pt",
        ("en", Some("gb" | "au" | "nz" | "ie")) => "en_gb",
        ("en", _) => "en_us",
        ("es", Some("mx")) => "es_mx",
        ("es", Some("ar")) => "es_ar",
        ("es", _) => "es_es",
        ("fr", Some("ca")) => "fr_ca",
        ("fr", _) => "fr_fr",
        ("de", Some("at")) => "de_at",
        ("de", Some("ch")) => "de_ch",
        ("de", _) => "de_de",
        ("ru", _) => "ru_ru",
        ("uk", _) => "uk_ua",
        ("it", _) => "it_it",
        ("ja", _) => "ja_jp",
        ("ko", _) => "ko_kr",
        ("nl", _) => "nl_nl",
        ("pl", _) => "pl_pl",
        ("sv", _) => "sv_se",
        ("da", _) => "da_dk",
        ("nb" | "nn" | "no", _) => "no_no",
        ("fi", _) => "fi_fi",
        ("cs", _) => "cs_cz",
        ("tr", _) => "tr_tr",
        ("hu", _) => "hu_hu",
        ("el", _) => "el_gr",
        _ => return None,
    };
    Some(code.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_become_minecraft_codes() {
        assert_eq!(minecraft_language("de").as_deref(), Some("de_de"));
        assert_eq!(minecraft_language("zh-Hans").as_deref(), Some("zh_cn"));
        assert_eq!(minecraft_language("pt_BR.UTF-8").as_deref(), Some("pt_br"));
        assert_eq!(minecraft_language("en-GB").as_deref(), Some("en_gb"));
        assert_eq!(minecraft_language("xx"), None);
    }

    #[test]
    fn launcher_values_apply_once_then_the_players_own_stay() {
        let s = CommonSettings::from_json(
            r#"{"display":"windowed","vsync":false,"volume":{"master":0.5,"music":1,"effects":1},"language":"fr"}"#,
        );
        let (c, applied) = diff(Some(&s), &Applied::default(), Some("de-DE"));
        assert_eq!(c.fullscreen, Some((false, false)));
        assert_eq!(c.vsync, Some(false));
        assert_eq!(c.master, Some(0.25));
        assert_eq!(c.music, Some(1.0));
        assert_eq!(c.language.as_deref(), Some("fr_fr"));
        // Next start, nothing changed in the launcher: nothing is touched.
        let (c, again) = diff(Some(&s), &applied, Some("de-DE"));
        assert!(c.is_empty(), "{c:?}");
        assert_eq!(again, applied);
        // The launcher's music volume changes: only that one.
        let s2 = CommonSettings::from_json(
            r#"{"display":"windowed","vsync":false,"volume":{"master":0.5,"music":0.5,"effects":1},"language":"fr"}"#,
        );
        let (c, _) = diff(Some(&s2), &applied, Some("de-DE"));
        assert_eq!(
            c,
            Changes {
                music: Some(0.25),
                ..Changes::default()
            }
        );
    }

    #[test]
    fn without_a_settings_file_the_system_language_is_taken_once() {
        let (c, applied) = diff(None, &Applied::default(), Some("ru_RU.UTF-8"));
        assert_eq!(c.language.as_deref(), Some("ru_ru"));
        assert_eq!(c.fullscreen, None);
        let (c, _) = diff(None, &applied, Some("ru_RU.UTF-8"));
        assert!(c.is_empty());
        // "auto" in the launcher is the system's language.
        let s = CommonSettings::from_json(r#"{"language":"auto"}"#);
        let (c, _) = diff(Some(&s), &Applied::default(), Some("es-ES"));
        assert_eq!(c.language.as_deref(), Some("es_es"));
        assert_eq!(c.fullscreen, Some((true, false)));
    }
}
