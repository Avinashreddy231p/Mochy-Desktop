// Multi-client Innertube video playback ladder ported from Flow-Tube/Flow-Desktop.
// Tries direct-URL clients in order with a per-client timeout and bot-wall cooldown tracking.

use super::client::YouTubeClient;
use super::innertube::InnerTube;
use super::models::VideoStreamInfo;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long any single client gets before the ladder moves on.
const PER_CLIENT_TIMEOUT: Duration = Duration::from_secs(6);

/// How long a gated/failing client stays demoted at the back of the ladder.
const GATE_COOLDOWN: Duration = Duration::from_secs(5 * 60);

pub const ANDROID_VR_1_65_10: YouTubeClient = YouTubeClient {
    name: "ANDROID_VR",
    version: "1.65.10",
    id: "28",
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
    os_name: Some("Android"),
    os_version: Some("12L"),
    device_make: Some("Oculus"),
    device_model: Some("Quest 3"),
    api_origin: "https://www.youtube.com",
    api_format_version: "2",
    client_screen: Some("WATCH"),
    platform: Some("MOBILE"),
    own_visitor_id: true,
    send_origin_headers: false,
};

pub const ANDROID_VR: YouTubeClient = YouTubeClient {
    name: "ANDROID_VR",
    version: "1.61.48",
    id: "28",
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12; en_US; Quest 3; Build/SQ3A.220605.009.A1; Cronet/132.0.6808.3)",
    os_name: Some("Android"),
    os_version: Some("12"),
    device_make: Some("Oculus"),
    device_model: Some("Quest 3"),
    api_origin: "https://www.youtube.com",
    api_format_version: "2",
    client_screen: Some("WATCH"),
    platform: Some("MOBILE"),
    own_visitor_id: true,
    send_origin_headers: false,
};

pub const ANDROID_VR_NO_AUTH: YouTubeClient = YouTubeClient {
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12; en_US; Oculus Quest 3; Build/SQ3A.220605.009.A1; Cronet/132.0.6808.3)",
    ..ANDROID_VR
};

pub const ANDROID_VR_1_43_32: YouTubeClient = YouTubeClient {
    version: "1.43.32",
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.43.32 (Linux; U; Android 12; en_US; Quest 3; Build/SQ3A.220605.009.A1; Cronet/107.0.5284.2)",
    ..ANDROID_VR
};

pub const ANDROID: YouTubeClient = YouTubeClient {
    name: "ANDROID",
    version: "21.03.38",
    id: "3",
    user_agent: "com.google.android.youtube/21.03.38 (Linux; U; Android 14) gzip",
    os_name: Some("Android"),
    os_version: Some("14"),
    device_make: Some("Google"),
    device_model: Some("Pixel 6 Pro"),
    api_origin: "https://www.youtube.com",
    api_format_version: "2",
    client_screen: Some("WATCH"),
    platform: Some("MOBILE"),
    own_visitor_id: true,
    send_origin_headers: false,
};

/// Direct-URL playback ladder in Flow-Desktop's priority order (unsigned H.264 MP4 capable).
const VIDEO_LADDER: &[(&str, &YouTubeClient)] = &[
    ("VISIONOS", &YouTubeClient::VISION_OS),
    ("ANDROID_VR_1_65_10", &ANDROID_VR_1_65_10),
    ("ANDROID_VR", &ANDROID_VR),
    ("ANDROID_VR_NO_AUTH", &ANDROID_VR_NO_AUTH),
    ("ANDROID_VR_1_43_32", &ANDROID_VR_1_43_32),
    ("ANDROID", &ANDROID),
    ("IPAD_OS", &YouTubeClient::IPAD_OS),
];

fn gates() -> &'static Mutex<HashMap<&'static str, Instant>> {
    static GATES: OnceLock<Mutex<HashMap<&'static str, Instant>>> = OnceLock::new();
    GATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_gated(key: &'static str) -> bool {
    let mut map = gates().lock().unwrap_or_else(|e| e.into_inner());
    match map.get(key).copied() {
        Some(until) if Instant::now() < until => true,
        Some(_) => {
            map.remove(key);
            false
        }
        None => false,
    }
}

fn mark_gated(key: &'static str) {
    let mut map = gates().lock().unwrap_or_else(|e| e.into_inner());
    map.insert(key, Instant::now() + GATE_COOLDOWN);
}

fn ordered_ladder() -> Vec<(&'static str, &'static YouTubeClient)> {
    let (mut fresh, mut demoted) = (Vec::new(), Vec::new());
    for &(key, client) in VIDEO_LADDER {
        if is_gated(key) {
            demoted.push((key, client));
        } else {
            fresh.push((key, client));
        }
    }
    fresh.extend(demoted);
    fresh
}

/// Resolves a playable adaptive H.264 MP4 video stream using Flow-Desktop's multi-client ladder.
pub async fn resolve_video_stream(
    innertube: &InnerTube,
    video_id: &str,
    max_height: u32,
) -> Result<VideoStreamInfo, String> {
    for (key, client) in ordered_ladder() {
        let attempt = tokio::time::timeout(
            PER_CLIENT_TIMEOUT,
            innertube.video_stream_with_client(client, video_id, max_height),
        )
        .await;
        match attempt {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(err)) => {
                if err.contains("LOGIN_REQUIRED") || err.contains("bot") || err.contains("403") {
                    mark_gated(key);
                }
            }
            Err(_) => {
                mark_gated(key);
            }
        }
    }
    Err("Flow Video Engine couldn't find a playable H.264 video stream across all clients.".into())
}
