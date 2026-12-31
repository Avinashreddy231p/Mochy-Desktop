// typed access to AppSettings and its shared prefs json, so saved settings keep the same shape they always had

use crate::audio::eq::{Band, BandKind, EqSettings};
use crate::gfx::BlurQuality;
use mochy_core::library::AppSettings;
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Category {
    AudioLab,
    Playback,
    NowPlaying,
    Behavior,
    Appearance,
    Storage,
    Devices,
    Integrations,
    Modules,
    Profiles,
    Local,
    Advanced,
    Import,
}

impl Category {
    pub(crate) const ALL: [Category; 13] = [
        Category::AudioLab,
        Category::Playback,
        Category::NowPlaying,
        Category::Behavior,
        Category::Appearance,
        Category::Integrations,
        Category::Modules,
        Category::Storage,
        Category::Devices,
        Category::Profiles,
        Category::Local,
        Category::Import,
        Category::Advanced,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::AudioLab => "Audio Lab",
            Self::Playback => "Playback",
            Self::NowPlaying => "Now playing",
            Self::Behavior => "App behaviour",
            Self::Appearance => "Customisation",
            Self::Storage => "Storage",
            Self::Devices => "Device integration",
            Self::Integrations => "Integrations",
            Self::Modules => "Modules",
            Self::Profiles => "Profiles",
            Self::Local => "Local music",
            Self::Advanced => "Advanced",
            Self::Import => "Import & sync",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::AudioLab => "volume",
            Self::Playback => "play",
            Self::NowPlaying => "lyrics",
            Self::Behavior => "pointer",
            Self::Appearance => "sparkles",
            Self::Storage => "download",
            Self::Devices => "swap",
            Self::Integrations => "share",
            Self::Modules => "flask",
            Self::Profiles => "artist",
            Self::Local => "music",
            Self::Advanced => "settings",
            Self::Import => "library",
        }
    }

    pub(crate) fn from_str(s: &str) -> Option<Self> {
        match s {
            "audiolab" | "audio" => Some(Self::AudioLab),
            "playback" => Some(Self::Playback),
            "nowplaying" | "lyrics" => Some(Self::NowPlaying),
            "behavior" | "behaviour" => Some(Self::Behavior),
            "appearance" | "customisation" => Some(Self::Appearance),
            "storage" => Some(Self::Storage),
            "devices" | "link" => Some(Self::Devices),
            "integrations" | "discord" | "scrobble" | "lastfm" => Some(Self::Integrations),
            "modules" | "module" => Some(Self::Modules),
            "profiles" | "profile" => Some(Self::Profiles),
            "local" => Some(Self::Local),
            "advanced" => Some(Self::Advanced),
            "import" | "sync" => Some(Self::Import),
            _ => None,
        }
    }
}

pub(crate) struct SearchEntry {
    pub title: &'static str,
    pub keywords: &'static str,
    pub cat: Category,
    pub sub: Option<&'static str>,
}

pub(crate) const SEARCH_INDEX: &[SearchEntry] = &[
    SearchEntry { title: "Equalizer", keywords: "eq bands presets preamp", cat: Category::AudioLab, sub: Some("eq") },
    SearchEntry { title: "Audio Quality", keywords: "bitrate auto high low stream", cat: Category::AudioLab, sub: Some("quality") },
    SearchEntry { title: "Even out songs", keywords: "normalize loudness volume", cat: Category::Playback, sub: None },
    SearchEntry { title: "Pause when muted", keywords: "mute pause", cat: Category::Playback, sub: None },
    SearchEntry { title: "Save last state", keywords: "remember queue restart", cat: Category::Playback, sub: None },
    SearchEntry { title: "Keep shuffle on", keywords: "persistent shuffle", cat: Category::Playback, sub: None },
    SearchEntry { title: "Skip silence", keywords: "trim quiet", cat: Category::Playback, sub: None },
    SearchEntry { title: "Autoplay", keywords: "endless radio infinite continue", cat: Category::Playback, sub: None },
    SearchEntry { title: "Crossfade", keywords: "transition gapless fade blend mix audio lab", cat: Category::AudioLab, sub: Some("transition") },
    SearchEntry { title: "Lyrics source", keywords: "provider auto apple musixmatch lrclib", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Player style", keywords: "square cover edge full player look lyrics fade estilo del reproductor cuadrado de borde a borde", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Discord", keywords: "rich presence status rpc", cat: Category::Integrations, sub: Some("discord") },
    SearchEntry { title: "Last.fm", keywords: "scrobble lastfm audioscrobbler", cat: Category::Integrations, sub: Some("lastfm") },
    SearchEntry { title: "ListenBrainz", keywords: "scrobble listenbrainz", cat: Category::Integrations, sub: Some("listenbrainz") },
    SearchEntry { title: "Modules", keywords: "addon plugin extension source lyrics", cat: Category::Modules, sub: None },
    SearchEntry { title: "Profiles", keywords: "account people passcode password lock switch", cat: Category::Profiles, sub: None },
    SearchEntry { title: "Updates", keywords: "update version github release", cat: Category::Advanced, sub: None },
    SearchEntry { title: "Lyrics text size", keywords: "scale size font", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Romanise lyrics", keywords: "romaji korean hangul pinyin", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Readings in Hangul (Japanese, Chinese)", keywords: "korean hangul pronunciation japanese chinese 한글 발음", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Apple Music animated covers", keywords: "animated covers apple music tidal motion canvas moving background mirror", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "High quality animated covers", keywords: "sharpest best quality hd animated covers motion canvas", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "YouTube video background", keywords: "youtube video music video cover mv", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Distance blur", keywords: "lyrics blur", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "High quality bloom", keywords: "glow bloom lyrics", cat: Category::NowPlaying, sub: None },
    SearchEntry { title: "Data saver", keywords: "bandwidth low", cat: Category::Behavior, sub: None },
    SearchEntry { title: "Language", keywords: "language idioma langue sistema korean english spanish french portuguese 한국어 언어 español français português", cat: Category::Behavior, sub: None },
    SearchEntry { title: "Background restriction", keywords: "background ram memory battery sleep light low power", cat: Category::Behavior, sub: None },
    SearchEntry { title: "Hide explicit songs", keywords: "explicit filter home", cat: Category::Behavior, sub: None },
    #[cfg(target_os = "linux")]
    SearchEntry { title: "Keep playing in tray when closed", keywords: "tray close background minimize indicator", cat: Category::Behavior, sub: None },
    #[cfg(target_os = "linux")]
    SearchEntry { title: "Show playback buttons in top bar", keywords: "tray panel gnome top bar pill buttons controls", cat: Category::Behavior, sub: None },
    //some olaceholder for corner sadius
    SearchEntry { title: "Cover rounding", keywords: "corner radius artwork", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Auto-advance Home hero", keywords: "hero carousel", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Animated ambient backdrop", keywords: "background colors", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Blur", keywords: "glass frosted", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Blur quality", keywords: "blur ultra low high gpu smooth blocky", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Animations", keywords: "motion springs", cat: Category::Appearance, sub: None },
    SearchEntry { title: "Storage & backups", keywords: "cache export import json", cat: Category::Storage, sub: None },
    SearchEntry { title: "Downloads folder", keywords: "download save location path directory offline storage", cat: Category::Storage, sub: None },
    SearchEntry { title: "Include downloads in Local music", keywords: "download local library offline show songs", cat: Category::Storage, sub: None },
    SearchEntry { title: "Save lyrics with downloads", keywords: "download lyrics offline lrc", cat: Category::Storage, sub: None },
    SearchEntry { title: "Save covers with downloads", keywords: "download artwork cover image offline", cat: Category::Storage, sub: None },
    SearchEntry { title: "Device integration", keywords: "phone pair remote sync", cat: Category::Devices, sub: None },
    SearchEntry { title: "Show device playlists in Playlists", keywords: "mirror synced device playlists auto show library sidebar", cat: Category::Devices, sub: None },
    SearchEntry { title: "Local music folders", keywords: "flac mp3 m4a local", cat: Category::Local, sub: None },
    SearchEntry { title: "Use my source order", keywords: "lyrics provider order priority custom sort override", cat: Category::Advanced, sub: None },
    SearchEntry { title: "Artist separators", keywords: "local offline split multiple artists delimiter comma semicolon slash feat ft", cat: Category::Local, sub: None },
    SearchEntry { title: "Reset whole app", keywords: "factory reset erase wipe clear all data profiles start fresh", cat: Category::Advanced, sub: None },
    SearchEntry { title: "Bring your music", keywords: "import spotify apple music tidal csv zip backup playlist transfer", cat: Category::Import, sub: None },
    SearchEntry { title: "Keep in sync with YouTube Music", keywords: "youtube account likes playlists sign in", cat: Category::Import, sub: None },
];

#[derive(Clone, Copy)]
pub(crate) struct EqPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub gains: [f32; 6],
}

// the default 6 band equalizer layout
pub(crate) const EQ_FREQS: [f32; 6] = [60.0, 230.0, 910.0, 3600.0, 7500.0, 14000.0];
pub(crate) const EQ_LABELS: [&str; 6] = ["60", "230", "910", "3.6k", "7.5k", "14k"];
pub(crate) const EQ_TYPES: [&str; 6] = ["LSC", "PK", "PK", "PK", "PK", "HSC"];

pub(crate) const EQ_PRESETS: &[EqPreset] = &[
    EqPreset { id: "flat", name: "Flat", gains: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
    EqPreset { id: "bass", name: "Bass nya mendat mendut", gains: [5.5, 3.0, 0.0, -0.5, 0.5, 1.0] },
    EqPreset { id: "vocal", name: "Vocal", gains: [-1.5, 0.5, 3.5, 4.0, 1.5, -0.5] },
    EqPreset { id: "warm", name: "Warm", gains: [3.0, 2.5, 0.5, -1.5, -2.0, -2.5] },
    EqPreset { id: "bright", name: "Bright", gains: [-1.0, 0.0, 1.0, 2.5, 4.0, 4.5] },
    EqPreset { id: "vshape", name: "V-Shape", gains: [4.5, 1.5, -2.5, -1.0, 2.5, 4.5] },
    EqPreset { id: "late", name: "Late Night", gains: [-3.5, 1.0, 2.0, 1.5, -1.0, -3.0] },
];

pub(crate) fn pref_bool(settings: &AppSettings, path: &[&str], default: bool) -> bool {
    dig(&settings.prefs, path).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn pref_f32(settings: &AppSettings, path: &[&str], default: f32) -> f32 {
    dig(&settings.prefs, path).and_then(Value::as_f64).map(|v| v as f32).unwrap_or(default)
}

pub(crate) fn pref_str<'a>(settings: &'a AppSettings, path: &[&str], default: &'a str) -> &'a str {
    dig(&settings.prefs, path).and_then(Value::as_str).unwrap_or(default)
}

pub(crate) const MINI_PLAYER_SIZES: &[(&str, &str, f32)] = &[
    ("xs", "V. small", 0.78),
    ("sm", "Small", 0.88),
    ("md", "Medium", 1.00),
    ("lg", "Large", 1.15),
    ("xl", "XL", 1.32),
    ("xxl", "XXL", 1.50),
];

pub(crate) fn mini_player_size(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniPlayerSize"], "md")
}

pub(crate) fn mini_player_scale(settings: &AppSettings) -> f32 {
    let cur = mini_player_size(settings);
    MINI_PLAYER_SIZES.iter().find(|(id, _, _)| *id == cur).map_or(1.0, |(_, _, s)| *s)
}

pub(crate) const MINI_OPACITIES: &[(&str, f32)] = &[
    ("60%", 0.60),
    ("75%", 0.75),
    ("85%", 0.85),
    ("95%", 0.95),
    ("100%", 1.00),
];

pub(crate) fn mini_opacity(settings: &AppSettings) -> f32 {
    pref_f32(settings, &["appearance", "miniOpacity"], 1.0).clamp(0.60, 1.00)
}

pub(crate) fn mini_notch_style(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniNotchStyle"], "black")
}

pub(crate) fn mini_notch_ears(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniNotchEars"], true)
}

pub(crate) fn mini_notch_content(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniNotchContent"], "lyric")
}

pub(crate) fn mini_karaoke(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniKaraoke"], true)
}

pub(crate) fn mini_notch_max_w(settings: &AppSettings) -> f32 {
    match pref_str(settings, &["appearance", "miniNotchMaxW"], "normal") {
        "compact" => 360.0,
        "wide" => 780.0,
        _ => 560.0,
    }
}

pub(crate) fn mini_notch_max_w_id(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniNotchMaxW"], "normal")
}

pub(crate) fn mini_notch_height_id(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniNotchHeight"], "normal")
}

pub(crate) fn mini_notch_height(settings: &AppSettings) -> f32 {
    match mini_notch_height_id(settings) {
        "slim" => 30.0,
        "tall" => 46.0,
        "xtall" => 54.0,
        _ => 38.0,
    }
}

pub(crate) fn mini_hover_expand(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniHoverExpand"], true)
}

pub(crate) fn mini_collapse_delay_ms(settings: &AppSettings) -> u64 {
    match pref_str(settings, &["appearance", "miniCollapseDelay"], "normal") {
        "fast" => 150,
        "relaxed" => 700,
        _ => 320,
    }
}

pub(crate) fn mini_collapse_delay_id(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniCollapseDelay"], "normal")
}

pub(crate) fn mini_default_mode(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniDefaultMode"], "lyrics")
}

pub(crate) fn mini_hide_taskbar(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniHideTaskbar"], false)
}

pub(crate) fn mini_click_through(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniClickThrough"], false)
}

pub(crate) fn mini_show_on_launch(settings: &AppSettings) -> bool {
    pref_bool(settings, &["appearance", "miniShowOnLaunch"], false)
}

pub(crate) fn mini_lyrics_size_id(settings: &AppSettings) -> &str {
    pref_str(settings, &["appearance", "miniLyricsSize"], "normal")
}

pub(crate) fn mini_lyrics_font_size(settings: &AppSettings) -> f32 {
    match mini_lyrics_size_id(settings) {
        "xs" => 11.5,
        "sm" => 13.0,
        "lg" => 17.5,
        "xl" => 20.5,
        "xxl" => 24.0,
        "xxxl" => 28.0,
        _ => 15.0,
    }
}

pub(crate) fn set_pref(settings: &mut AppSettings, path: &[&str], val: Value) {
    if !settings.prefs.is_object() {
        settings.prefs = json!({});
    }
    let mut cur = &mut settings.prefs;
    for &key in &path[..path.len().saturating_sub(1)] {
        if !cur.get(key).is_some_and(Value::is_object) {
            cur[key] = json!({});
        }
        cur = &mut cur[key];
    }
    if let Some(&last) = path.last() {
        cur[last] = val;
    }
}

fn dig<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = root;
    for &key in path {
        cur = cur.get(key)?;
    }
    Some(cur)
}

// reads the 6-band EQ gains from settings.prefs.audioLab.eq.nodes (falling back to flat)
pub(crate) fn eq_gains(settings: &AppSettings) -> [f32; 6] {
    let mut gains = [0.0f32; 6];
    if let Some(arr) = dig(&settings.prefs, &["audioLab", "eq", "nodes"]).and_then(Value::as_array) {
        for (i, slot) in gains.iter_mut().enumerate() {
            if let Some(g) = arr.get(i).and_then(|n| n.get("gain")).and_then(Value::as_f64) {
                *slot = (g as f32).clamp(-12.0, 12.0);
            }
        }
    }
    gains
}

pub(crate) fn set_eq_gains(settings: &mut AppSettings, gains: [f32; 6], preset_id: &str) {
    let nodes: Vec<Value> = (0..6)
        .map(|i| {
            json!({
                "id": format!("b{i}"),
                "type": EQ_TYPES[i],
                "freq": EQ_FREQS[i],
                "gain": (gains[i] * 10.0).round() / 10.0,
                "q": if i == 0 || i == 5 { 0.71 } else { 1.41 },
                "enabled": true,
            })
        })
        .collect();
    set_pref(settings, &["audioLab", "eq", "nodes"], Value::Array(nodes));
    set_pref(settings, &["audioLab", "eq", "presetId"], Value::String(preset_id.to_string()));
}

// builds the live biquad EqSettings sent straight to the audio player
pub(crate) fn build_eq_settings(settings: &AppSettings) -> EqSettings {
    let enabled = pref_bool(settings, &["audioLab", "eq", "enabled"], false);
    let auto_preamp = pref_bool(settings, &["audioLab", "eq", "autoPreamp"], true);
    let user_preamp = pref_f32(settings, &["audioLab", "eq", "preamp"], 0.0).clamp(-12.0, 12.0);
    let gains = eq_gains(settings);
    let bands: Vec<Band> = (0..6)
        .map(|i| Band {
            kind: BandKind::parse(EQ_TYPES[i]),
            freq: EQ_FREQS[i],
            gain_db: gains[i],
            q: if i == 0 || i == 5 { 0.71 } else { 1.41 },
            enabled: true,
        })
        .collect();
    let mut eq = EqSettings { enabled, preamp_db: user_preamp, bands };
    if auto_preamp {
        // drop headroom by peak boost across audible frequencies so loud boosts never clip
        let mut max_boost = 0.0f32;
        for step in 0..32 {
            let f = 20.0 * (1000.0f32).powf(step as f32 / 31.0);
            let db = crate::audio::eq::curve_db(&EqSettings { preamp_db: 0.0, ..eq.clone() }, f, 48_000.0);
            max_boost = max_boost.max(db);
        }
        eq.preamp_db = (user_preamp - max_boost).clamp(-18.0, 12.0);
    }
    eq
}

// convenience getters for settings read every frame by Shell / Lyrics / Home
pub(crate) fn blur_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["appearance", "blur"], true)
}

pub(crate) fn element_blur_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["appearance", "elementBlur"], true)
}

// ultra low stays the default since it's what the intel macs can afford every frame
pub(crate) fn blur_quality(s: &AppSettings) -> BlurQuality {
    match pref_str(s, &["appearance", "blurQuality"], "ultraLow") {
        "high" => BlurQuality::High,
        "low" => BlurQuality::Low,
        _ => BlurQuality::UltraLow,
    }
}

pub(crate) fn animations_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["appearance", "animations"], true)
}

pub(crate) fn high_bloom_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "lyricsHighBloom"], s.lyrics_glow)
}

// japanese and chinese readings in hangul, on by default when the app speaks korean, the way the phone does it
pub(crate) fn hangul_readings(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "hangulReadings"], crate::i18n::korean())
}

// "system", "en", "ko", "es", "fr", "pt-BR"
pub(crate) fn language(s: &AppSettings) -> &str {
    pref_str(s, &["behavior", "language"], "system")
}

pub(crate) fn romanize_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "romanizeLyrics"], true)
}

// the full player's cover as a square card with softly fading lyrics, instead of the edge to edge cover melting into the wash
pub(crate) fn square_player(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "squarePlayer"], false)
}

// covers move unless they're switched off or data saver is on, the way the phone keeps them still to save data
pub(crate) fn animated_covers_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "animatedCovers"], true) && !pref_bool(s, &["behavior", "dataSaver"], false)
}

// sharpest animated cover quality is on by default unless turned off or data saver is active
pub(crate) fn canvas_high_quality(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "canvasBestQuality"], true) && !pref_bool(s, &["behavior", "dataSaver"], false)
}

// youtube music video playback in the player cover, toggled from the player sheet or settings
pub(crate) fn yt_video_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "ytVideoBackground"], false) && !pref_bool(s, &["behavior", "dataSaver"], false)
}

// automatically show synced playlists from paired devices inside Library -> Playlists and the sidebar rail
pub(crate) fn auto_show_device_playlists(s: &AppSettings) -> bool {
    pref_bool(s, &["devices", "autoShowDevicePlaylists"], false)
}
pub(crate) fn profile_name(s: &AppSettings) -> String {
    let saved = pref_str(s, &["profile", "name"], "").trim();
    if !saved.is_empty() {
        return saved.to_string();
    }
    whoami::realname()
        .ok()
        .and_then(|n| n.split_whitespace().next().map(str::to_string))
        .unwrap_or_default()
}

pub(crate) fn profile_avatar_path(s: &AppSettings) -> Option<String> {
    let p = pref_str(s, &["profile", "avatarPath"], "").trim();
    if p.is_empty() { None } else { Some(p.to_string()) }
}

pub(crate) fn profile_card_number(s: &AppSettings) -> String {
    let saved = pref_str(s, &["profile", "cardNumber"], "").trim();
    if !saved.is_empty() {
        return saved.to_string();
    }
    let seed_name = profile_name(s);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed_name.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let num = (hash % 89_999_999_999) + 10_000_000_000;
    format!("{num:011}")
}

fn format_date_from_unix_days(days: i64) -> String {
    // Howard Hinnant's Gregorian civil-from-days conversion
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mon = MONTHS.get((m - 1).clamp(0, 11) as usize).copied().unwrap_or("Jan");
    format!("{mon} {d}, {year}")
}

pub(crate) fn profile_joined_label(s: &AppSettings) -> String {
    let saved = pref_str(s, &["profile", "joinedLabel"], "").trim();
    if !saved.is_empty() {
        return saved.to_string();
    }
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    format_date_from_unix_days(days)
}

pub(crate) fn ensure_profile_card_meta(s: &mut AppSettings) -> bool {
    let mut changed = false;
    if pref_str(s, &["profile", "cardNumber"], "").trim().is_empty() {
        let num = profile_card_number(s);
        set_pref(s, &["profile", "cardNumber"], json!(num));
        changed = true;
    }
    if pref_str(s, &["profile", "joinedLabel"], "").trim().is_empty() {
        let joined = profile_joined_label(s);
        set_pref(s, &["profile", "joinedLabel"], json!(joined));
        changed = true;
    }
    changed
}

pub(crate) fn high_quality_stream(s: &AppSettings) -> bool {
    if pref_bool(s, &["behavior", "dataSaver"], false) {
        return false;
    }
    s.audio_quality != "low" && s.high_quality_audio
}

pub(crate) fn autoplay_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["playback", "autoplay"], true)
}

// 0 means songs join with no gap and no fade
pub(crate) fn crossfade_secs(s: &AppSettings) -> f32 {
    if pref_str(s, &["playback", "transition"], "gapless") != "crossfade" {
        return 0.0;
    }
    pref_f32(s, &["playback", "crossfadeSecs"], 6.0).clamp(1.0, 12.0)
}

// the canvas also moves behind the player as its background, not only in the cover's square
pub(crate) fn canvas_background_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["nowPlaying", "canvasBackground"], true)
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn close_to_tray_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["behavior", "closeToTray"], true)
}

#[cfg(target_os = "linux")]
pub(crate) fn top_bar_controls_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["behavior", "topBarControls"], false)
}

pub(crate) fn auto_update_check(s: &AppSettings) -> bool {
    pref_bool(s, &["updates", "autoCheck"], true)
}

// frees gpu and memory while the window sits hidden or unfocused in the background
pub(crate) fn background_restriction_enabled(s: &AppSettings) -> bool {
    pref_bool(s, &["behavior", "backgroundRestriction"], true)
}

pub(crate) fn downloads_folder(s: &AppSettings) -> Option<String> {
    let raw = pref_str(s, &["downloads", "folder"], "").trim();
    (!raw.is_empty()).then(|| raw.to_string())
}

pub(crate) fn include_downloads_in_local(s: &AppSettings) -> bool {
    pref_bool(s, &["downloads", "includeInLocal"], false)
}

pub(crate) fn downloads_save_lyrics(s: &AppSettings) -> bool {
    pref_bool(s, &["downloads", "saveLyrics"], true)
}

pub(crate) fn downloads_save_covers(s: &AppSettings) -> bool {
    pref_bool(s, &["downloads", "saveCovers"], true)
}

pub(crate) fn downloads_save_video(s: &AppSettings) -> bool {
    pref_bool(s, &["downloads", "saveVideo"], false)
}

pub(crate) fn downloads_video_quality(s: &AppSettings) -> &str {
    pref_str(s, &["downloads", "videoQuality"], "1080")
}

pub(crate) fn downloads_video_max_height(s: &AppSettings) -> u32 {
    match downloads_video_quality(s) {
        "2160" | "4k" | "4K" => 2160,
        "1440" | "2k" | "2K" => 1440,
        "1080" => 1080,
        "720" => 720,
        "480" => 480,
        _ => 1080,
    }
}

pub(crate) fn search_matches(query: &str) -> Vec<&'static SearchEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    SEARCH_INDEX
        .iter()
        .filter(|e| {
            let translated = |s: &str| crate::i18n::tr_exact(s).is_some_and(|t| t.to_lowercase().contains(&q));
            let ko = |s: &str| crate::i18n::ko(s).is_some_and(|k| k.contains(&q));
            e.title.to_lowercase().contains(&q) || e.keywords.to_lowercase().contains(&q) || e.cat.label().to_lowercase().contains(&q) || translated(e.title) || translated(e.cat.label()) || ko(e.title) || ko(e.cat.label())
        })
        .collect()
}

pub(crate) fn artist_separators(settings: &AppSettings) -> Vec<String> {
    if let Some(arr) = dig(&settings.prefs, &["local", "artistSeparators"]).and_then(Value::as_array) {
        return arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    mochy_core::local::DEFAULT_ARTIST_SEPARATORS.iter().map(|s| s.to_string()).collect()
}

pub(crate) fn set_artist_separators(settings: &mut AppSettings, seps: Vec<String>) {
    let cleaned: Vec<String> = seps.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let arr = Value::Array(cleaned.iter().map(|s| Value::String(s.clone())).collect());
    set_pref(settings, &["local", "artistSeparators"], arr);
    mochy_core::local::set_artist_separators(cleaned);
}

pub(crate) fn sync_artist_separators(settings: &AppSettings) {
    mochy_core::local::set_artist_separators(artist_separators(settings));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_default_preserves_explicit_languages_and_player_style() {
        let mut s = AppSettings::default();
        assert_eq!(language(&s), "system");
        assert!(!square_player(&s));
        set_pref(&mut s, &["nowPlaying", "squarePlayer"], json!(true));
        for code in ["es", "en", "ko", "fr", "pt-BR", "system"] {
            set_pref(&mut s, &["behavior", "language"], json!(code));
            assert_eq!(language(&s), code);
            assert!(square_player(&s));
        }
        assert!(search_matches("cuadrado").iter().any(|e| e.title == "Player style"));
        assert!(search_matches("idioma").iter().any(|e| e.title == "Language"));
    }

    #[test]
    fn search_finds_settings_across_categories() {
        assert!(search_matches("equalizer").iter().any(|e| e.cat == Category::AudioLab));
        assert!(search_matches("phone").iter().any(|e| e.cat == Category::Devices));
        assert!(search_matches("bloom").iter().any(|e| e.cat == Category::NowPlaying));
        assert!(search_matches("spotify").iter().any(|e| e.cat == Category::Import));
        assert!(search_matches("descriptions").is_empty());
        assert!(search_matches("한글").iter().any(|e| e.cat == Category::NowPlaying));
    }

    #[test]
    fn eq_auto_preamp_prevents_clipping() {
        let mut s = AppSettings::default();
        set_pref(&mut s, &["audioLab", "eq", "enabled"], json!(true));
        set_pref(&mut s, &["audioLab", "eq", "autoPreamp"], json!(true));
        set_eq_gains(&mut s, [6.0, 0.0, 0.0, 0.0, 0.0, 0.0], "custom");
        let built = build_eq_settings(&s);
        assert!(built.enabled);
        assert!(built.preamp_db <= -5.5, "expected negative preamp headroom, got {}", built.preamp_db);
    }

    #[test]
    fn profile_card_metadata_initializes_and_formats_dates() {
        assert_eq!(format_date_from_unix_days(0), "Jan 1, 1970");
        assert_eq!(format_date_from_unix_days(20_426), "Dec 4, 2025");
        let mut s = AppSettings::default();
        set_pref(&mut s, &["profile", "name"], json!("Kuldip"));
        assert!(ensure_profile_card_meta(&mut s));
        let num = profile_card_number(&s);
        assert_eq!(num.len(), 11);
        assert!(num.chars().all(|c| c.is_ascii_digit()));
        assert!(!ensure_profile_card_meta(&mut s));
    }

    #[test]
    fn the_player_runs_edge_to_edge_until_the_square_one_is_picked() {
        let mut s = AppSettings::default();
        assert!(!square_player(&s));
        set_pref(&mut s, &["nowPlaying", "squarePlayer"], json!(true));
        assert!(square_player(&s));
    }
}
