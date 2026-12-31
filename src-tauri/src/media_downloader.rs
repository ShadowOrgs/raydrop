use base64::Engine as _;
use directories::BaseDirs;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(feature = "desktop")]
use tauri::Emitter;
#[cfg(all(feature = "desktop", not(any(target_os = "android", target_os = "ios"))))]
use tauri::Manager;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaPreviewItem {
    pub id: String,
    pub kind: String, // "image" | "gif" | "video" | "audio"
    pub title: String,
    pub preview_url: String,
    pub download_url: String,
    pub ext: String,
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInspectResult {
    pub platform: String,
    pub source_url: String,
    pub title: String,
    pub author: Option<String>,
    pub thumbnail: Option<String>,
    pub duration_sec: Option<f64>,
    pub supports_mp3: bool,
    pub video_qualities: Vec<String>,
    pub items: Vec<MediaPreviewItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaDownloadOutput {
    pub file_path: String,
    pub filename: String,
    pub size_bytes: u64,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaGalleryItem {
    pub id: String,
    pub kind: String, // "image" | "gif" | "video" | "mp3"
    pub title: String,
    pub platform: String,
    pub source_url: String,
    pub file_path: String,
    pub filename: String,
    pub size_bytes: u64,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaCookieConfig {
    pub mode: String, // "auto" | "builtin" | "firefox" | "chrome" | "edge" | "custom" | "none"
    pub custom_cookies_path: Option<String>,
    pub saved_platforms: Vec<String>,
}

impl Default for MediaCookieConfig {
    fn default() -> Self {
        Self {
            mode: "auto".to_string(),
            custom_cookies_path: None,
            saved_platforms: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaCookieStatus {
    pub mode: String,
    pub custom_cookies_path: Option<String>,
    pub has_builtin_cookies: bool,
    pub builtin_cookie_count: usize,
    pub saved_platforms: Vec<String>,
}

fn media_downloader_data_dir() -> Result<PathBuf, String> {
    let base = BaseDirs::new()
        .map(|b| b.data_local_dir().join("raydrop").join("media-downloader"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-media-downloader"));
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    Ok(base)
}

fn builtin_cookies_txt_path() -> Result<PathBuf, String> {
    Ok(media_downloader_data_dir()?.join("cookies.txt"))
}

fn cookie_config_path() -> Result<PathBuf, String> {
    Ok(media_downloader_data_dir()?.join("cookie_config.json"))
}

fn read_cookie_config() -> MediaCookieConfig {
    let Ok(p) = cookie_config_path() else {
        return MediaCookieConfig::default();
    };
    let Ok(raw) = std::fs::read_to_string(p) else {
        return MediaCookieConfig::default();
    };
    serde_json::from_str::<MediaCookieConfig>(&raw).unwrap_or_default()
}

fn write_cookie_config(cfg: &MediaCookieConfig) -> Result<(), String> {
    let p = cookie_config_path()?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(p, json).map_err(|e| e.to_string())
}

fn count_netscape_cookies(path: &Path) -> usize {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return 0;
    };
    raw.lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#') && t.split('\t').count() >= 7
        })
        .count()
}

fn build_cookie_status() -> MediaCookieStatus {
    let cfg = read_cookie_config();
    let count = builtin_cookies_txt_path()
        .ok()
        .map(|p| count_netscape_cookies(&p))
        .unwrap_or(0);
    MediaCookieStatus {
        mode: cfg.mode,
        custom_cookies_path: cfg.custom_cookies_path,
        has_builtin_cookies: count > 0,
        builtin_cookie_count: count,
        saved_platforms: cfg.saved_platforms,
    }
}

fn resolve_ytdlp_cookie_args() -> Vec<String> {
    let cfg = read_cookie_config();
    match cfg.mode.as_str() {
        "none" => Vec::new(),
        "firefox" | "chrome" | "edge" => {
            vec!["--cookies-from-browser".to_string(), cfg.mode]
        }
        "custom" => {
            if let Some(p) = cfg.custom_cookies_path.filter(|s| Path::new(s).is_file()) {
                vec!["--cookies".to_string(), p]
            } else {
                Vec::new()
            }
        }
        _ => {
            if let Ok(p) = builtin_cookies_txt_path() {
                if p.is_file() && count_netscape_cookies(&p) > 0 {
                    return vec!["--cookies".to_string(), p.to_string_lossy().to_string()];
                }
            }
            Vec::new()
        }
    }
}

fn cookie_header_for_url(url: &str) -> Option<String> {
    let cfg = read_cookie_config();
    let cookie_path = match cfg.mode.as_str() {
        "none" | "firefox" | "chrome" | "edge" => return None,
        "custom" => cfg.custom_cookies_path.map(PathBuf::from)?,
        _ => builtin_cookies_txt_path().ok()?,
    };
    if !cookie_path.is_file() {
        return None;
    }
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if host.is_empty() {
        return None;
    }
    let raw = std::fs::read_to_string(cookie_path).ok()?;
    let mut pairs = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = t.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let dom = cols[0].trim().trim_start_matches('.').to_lowercase();
        if host == dom || host.ends_with(&format!(".{}", dom)) {
            pairs.push(format!("{}={}", cols[5], cols[6]));
        }
    }
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

fn gallery_index_path() -> Result<PathBuf, String> {
    let base = media_downloader_data_dir()?;
    Ok(base.join("gallery.json"))
}

fn read_gallery_index() -> Vec<MediaGalleryItem> {
    let Ok(p) = gallery_index_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(p) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<MediaGalleryItem>>(&raw).unwrap_or_default()
}

fn write_gallery_index(items: &[MediaGalleryItem]) -> Result<(), String> {
    let p = gallery_index_path()?;
    let json = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    std::fs::write(p, json).map_err(|e| e.to_string())
}

fn push_gallery_entry(item: MediaGalleryItem) {
    let mut items = read_gallery_index();
    items.retain(|x| x.file_path != item.file_path);
    items.insert(0, item);
    if items.len() > 200 {
        items.truncate(200);
    }
    let _ = write_gallery_index(&items);
}

fn managed_ytdlp_path() -> Result<PathBuf, String> {
    let base = BaseDirs::new()
        .map(|b| b.data_local_dir().join("raydrop").join("bin"))
        .unwrap_or_else(|| PathBuf::from(".raydrop-bin"));
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    Ok(base.join(name))
}

async fn find_or_install_ytdlp() -> Result<String, String> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        return Err("yt-dlp hanya didukung di Desktop (Windows/macOS/Linux).".to_string());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
    if let Ok(p) = managed_ytdlp_path() {
        if p.is_file() {
            return Ok(p.to_string_lossy().to_string());
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let winget = PathBuf::from(local_app).join("Microsoft\\WinGet\\Links\\yt-dlp.exe");
        if winget.is_file() {
            return Ok(winget.to_string_lossy().to_string());
        }
    }
    let mut probe = tokio::process::Command::new("yt-dlp");
    probe.arg("--version");
    #[cfg(target_os = "windows")]
    probe.creation_flags(0x08000000);
    if let Ok(out) = probe.output().await {
        if out.status.success() {
            return Ok("yt-dlp".to_string());
        }
    }

    let url = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        ("macos", _) => "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
        ("linux", "aarch64") => {
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64"
        }
        _ => "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
    };

    let target = managed_ytdlp_path()?;
    let tmp = target.with_extension("tmp");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh yt-dlp: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Gagal mengunduh yt-dlp: HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().to_string())
    }
}

async fn has_ffmpeg() -> bool {
    if find_ffmpeg_dir().is_some() {
        return true;
    }
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    cmd.output().await.map(|o| o.status.success()).unwrap_or(false)
}

fn find_ffmpeg_dir() -> Option<String> {
    if let Some(base) = BaseDirs::new() {
        let bin_dir = base.data_local_dir().join("raydrop").join("bin");
        let name = if cfg!(target_os = "windows") {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        };
        if bin_dir.join(name).is_file() {
            return Some(bin_dir.to_string_lossy().to_string());
        }
    }
    None
}

fn detect_platform(url: &str) -> String {
    let u = url.to_lowercase();
    if u.contains("youtube.com") || u.contains("youtu.be") {
        "youtube".to_string()
    } else if u.contains("instagram.com") || u.contains("instagr.am") {
        "instagram".to_string()
    } else if u.contains("pinterest.") || u.contains("pin.it") {
        "pinterest".to_string()
    } else if u.contains("facebook.com") || u.contains("fb.watch") || u.contains("fb.com") {
        "facebook".to_string()
    } else if u.contains("tiktok.com") {
        "tiktok".to_string()
    } else if u.contains("twitter.com") || u.contains("x.com") {
        "x".to_string()
    } else {
        "web".to_string()
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "raydrop_media".to_string()
    } else {
        trimmed.chars().take(72).collect()
    }
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("\\u0026", "&")
        .replace("\\u002F", "/")
        .replace("\\u002f", "/")
        .replace("\\/", "/")
}

fn extract_meta_content(html: &str, prop: &str) -> Option<String> {
    let patterns = [
        format!("property=\"{}\"", prop),
        format!("property='{}'", prop),
        format!("name=\"{}\"", prop),
        format!("name='{}'", prop),
    ];
    for pat in &patterns {
        if let Some(pos) = html.find(pat.as_str()) {
            let tag_start = html[..pos].rfind('<').unwrap_or_else(|| pos.saturating_sub(180));
            let tag_end = html[pos..]
                .find('>')
                .map(|i| pos + i + 1)
                .unwrap_or_else(|| (pos + 800).min(html.len()));
            let slice = &html[tag_start..tag_end];
            if let Some(c_pos) = slice.find("content=\"") {
                let rest = &slice[c_pos + 9..];
                if let Some(end) = rest.find('"') {
                    let val = decode_html_entities(&rest[..end]);
                    if !val.trim().is_empty() {
                        return Some(val);
                    }
                }
            }
            if let Some(c_pos) = slice.find("content='") {
                let rest = &slice[c_pos + 9..];
                if let Some(end) = rest.find('\'') {
                    let val = decode_html_entities(&rest[..end]);
                    if !val.trim().is_empty() {
                        return Some(val);
                    }
                }
            }
        }
    }
    None
}

fn extract_urls_matching(html: &str, needle: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0;
    while let Some(found) = html[idx..].find(needle) {
        let abs = idx + found;
        let start = html[..abs]
            .rfind(|c: char| c == '"' || c == '\'' || c.is_whitespace())
            .map(|i| i + 1)
            .unwrap_or(0);
        let end = html[abs..]
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c == '>' || c.is_whitespace())
            .map(|i| abs + i)
            .unwrap_or(html.len());
        let raw = decode_html_entities(&html[start..end]);
        if raw.starts_with("http") && !out.contains(&raw) {
            out.push(raw);
        }
        idx = abs + needle.len();
        if out.len() >= 12 {
            break;
        }
    }
    out
}

fn infer_ext_and_kind(url: &str, default_kind: &str) -> (String, String) {
    let lower = url.to_lowercase();
    if lower.contains(".gif") {
        ("gif".to_string(), "gif".to_string())
    } else if lower.contains(".mp4") || lower.contains(".webm") || lower.contains(".mov") {
        let ext = if lower.contains(".webm") {
            "webm"
        } else {
            "mp4"
        };
        ("video".to_string(), ext.to_string())
    } else if lower.contains(".png") {
        ("image".to_string(), "png".to_string())
    } else if lower.contains(".webp") {
        ("image".to_string(), "webp".to_string())
    } else if default_kind == "video" {
        ("video".to_string(), "mp4".to_string())
    } else {
        ("image".to_string(), "jpg".to_string())
    }
}

fn extract_instagram_shortcode(url: &str) -> Option<String> {
    let clean = url.split('?').next().unwrap_or(url);
    for marker in ["/p/", "/reel/", "/tv/"] {
        if let Some(pos) = clean.find(marker) {
            let rest = &clean[pos + marker.len()..];
            let code = rest.split('/').next().unwrap_or("").trim();
            if !code.is_empty() {
                return Some(code.to_string());
            }
        }
    }
    None
}

async fn try_instagram_uncropped_media(shortcode: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(6))
        .build()
        .ok()?;
    let media_url = format!("https://www.instagram.com/p/{}/media/?size=l", shortcode);
    let resp = client
        .get(&media_url)
        .header("User-Agent", "facebookexternalhit/1.1")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if ct.starts_with("image/") {
        Some(resp.url().to_string())
    } else {
        None
    }
}

fn normalize_x_status_url(url: &str) -> String {
    let clean = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    if let Some(pos) = clean.find("/status/") {
        let prefix = &clean[..pos + 8];
        let rest = &clean[pos + 8..];
        let status_id = rest.split('/').next().unwrap_or("").trim();
        if !status_id.is_empty() {
            return format!("{}{}", prefix, status_id);
        }
    }
    clean.to_string()
}

async fn inspect_fxtwitter(url: &str) -> Option<MediaInspectResult> {
    let clean = normalize_x_status_url(url);
    let api_url = if clean.contains("x.com/") {
        clean.replacen("https://x.com/", "https://api.fxtwitter.com/", 1)
            .replacen("http://x.com/", "https://api.fxtwitter.com/", 1)
    } else if clean.contains("twitter.com/") {
        clean.replacen("https://twitter.com/", "https://api.fxtwitter.com/", 1)
            .replacen("http://twitter.com/", "https://api.fxtwitter.com/", 1)
    } else {
        return None;
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .ok()?;
    let resp = client
        .get(&api_url)
        .header("User-Agent", "Raydrop/1.0")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let tweet = val.get("tweet")?;
    let title = tweet["text"].as_str().unwrap_or("X / Twitter Media").lines().next().unwrap_or("X Media").to_string();
    let author = tweet["author"]["name"].as_str().map(|s| s.to_string());
    let mut items: Vec<MediaPreviewItem> = Vec::new();
    let mut thumbnail: Option<String> = None;

    if let Some(videos) = tweet["media"]["videos"].as_array() {
        for (idx, v) in videos.iter().enumerate() {
            if let Some(v_url) = v["url"].as_str() {
                let thumb = v["thumbnail_url"].as_str().unwrap_or("").to_string();
                if thumbnail.is_none() && !thumb.is_empty() {
                    thumbnail = Some(thumb.clone());
                }
                items.push(MediaPreviewItem {
                    id: format!("x_vid_{}", idx + 1),
                    kind: "video".to_string(),
                    title: title.clone(),
                    preview_url: if thumb.is_empty() { v_url.to_string() } else { thumb },
                    download_url: v_url.to_string(),
                    ext: "mp4".to_string(),
                    resolution: v["height"].as_u64().map(|h| format!("{}p", h)),
                });
            }
        }
    }
    if let Some(photos) = tweet["media"]["photos"].as_array() {
        for (idx, p) in photos.iter().enumerate() {
            if let Some(p_url) = p["url"].as_str() {
                if thumbnail.is_none() {
                    thumbnail = Some(p_url.to_string());
                }
                items.push(MediaPreviewItem {
                    id: format!("x_img_{}", idx + 1),
                    kind: "image".to_string(),
                    title: title.clone(),
                    preview_url: p_url.to_string(),
                    download_url: p_url.to_string(),
                    ext: "jpg".to_string(),
                    resolution: None,
                });
            }
        }
    }
    if items.is_empty() {
        return None;
    }
    Some(MediaInspectResult {
        platform: "twitter".to_string(),
        source_url: url.to_string(),
        title,
        author,
        thumbnail,
        duration_sec: None,
        supports_mp3: items.iter().any(|i| i.kind == "video"),
        video_qualities: vec!["Best".to_string()],
        items,
    })
}

async fn inspect_html_social(url: &str, platform: &str) -> Option<MediaInspectResult> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(6))
        .build()
        .ok()?;

    let mut attempts: Vec<(String, &str)> = Vec::new();
    if platform == "instagram" || platform == "facebook" {
        let clean = url.split('?').next().unwrap_or(url).trim_end_matches('/');
        attempts.push((url.to_string(), "facebookexternalhit/1.1"));
        attempts.push((url.to_string(), "WhatsApp/2.23.20.0"));
        attempts.push((format!("{}/embed/captioned/", clean), "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"));
        attempts.push((format!("{}/embed/", clean), "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"));
    } else {
        attempts.push((url.to_string(), "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"));
        attempts.push((url.to_string(), "facebookexternalhit/1.1"));
    }

    let mut items: Vec<MediaPreviewItem> = Vec::new();
    let mut title = String::new();
    let mut thumbnail: Option<String> = None;

    for (target, ua) in attempts {
        let mut req = client
            .get(&target)
            .header("User-Agent", ua)
            .header("Accept-Language", "en-US,en;q=0.9,id;q=0.8");
        if let Some(cookie_hdr) = cookie_header_for_url(&target) {
            req = req.header("Cookie", cookie_hdr);
        }
        let Ok(resp) = req.send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(html) = resp.text().await else {
            continue;
        };

        if title.is_empty() {
            if let Some(t) = extract_meta_content(&html, "og:title")
                .or_else(|| extract_meta_content(&html, "twitter:title"))
            {
                title = t;
            }
        }

        if let Some(vid) = extract_meta_content(&html, "og:video")
            .or_else(|| extract_meta_content(&html, "og:video:secure_url"))
        {
            let (kind, ext) = infer_ext_and_kind(&vid, "video");
            items.push(MediaPreviewItem {
                id: format!("item_{}", items.len() + 1),
                kind,
                title: if title.is_empty() { "Video".to_string() } else { title.clone() },
                preview_url: vid.clone(),
                download_url: vid,
                ext,
                resolution: None,
            });
        }

        if platform == "pinterest" {
            let pin_origs = extract_urls_matching(&html, "https://i.pinimg.com/originals/");
            for u in pin_origs {
                if !items.iter().any(|x| x.download_url == u) {
                    let (kind, ext) = infer_ext_and_kind(&u, "image");
                    if thumbnail.is_none() {
                        thumbnail = Some(u.clone());
                    }
                    items.push(MediaPreviewItem {
                        id: format!("item_{}", items.len() + 1),
                        kind,
                        title: if title.is_empty() { "Pinterest Pin".to_string() } else { title.clone() },
                        preview_url: u.clone(),
                        download_url: u,
                        ext,
                        resolution: Some("Original".to_string()),
                    });
                }
            }
        }

        if platform == "instagram" {
            for pat in ["\"display_url\":\"", "\"video_url\":\""] {
                let mut idx = 0;
                while let Some(pos) = html[idx..].find(pat) {
                    let start = idx + pos + pat.len();
                    if let Some(end) = html[start..].find('"') {
                        let u = decode_html_entities(&html[start..start + end]);
                        if u.starts_with("http") && !items.iter().any(|x| x.download_url == u) {
                            let def_kind = if pat.contains("video") { "video" } else { "image" };
                            let (kind, ext) = infer_ext_and_kind(&u, def_kind);
                            if thumbnail.is_none() && kind == "image" {
                                thumbnail = Some(u.clone());
                            }
                            items.push(MediaPreviewItem {
                                id: format!("item_{}", items.len() + 1),
                                kind,
                                title: if title.is_empty() { "Instagram Media".to_string() } else { title.clone() },
                                preview_url: u.clone(),
                                download_url: u,
                                ext,
                                resolution: None,
                            });
                        }
                        idx = start + end;
                    } else {
                        break;
                    }
                    if items.len() >= 12 {
                        break;
                    }
                }
            }
        }

        if let Some(img) = extract_meta_content(&html, "og:image")
            .or_else(|| extract_meta_content(&html, "twitter:image"))
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        {
            let upgraded = if platform == "pinterest" {
                img.replace("/236x/", "/originals/")
                    .replace("/474x/", "/originals/")
                    .replace("/564x/", "/originals/")
                    .replace("/736x/", "/originals/")
            } else {
                img.clone()
            };
            if thumbnail.is_none() {
                thumbnail = Some(upgraded.clone());
            }
            if items.is_empty() {
                let (kind, ext) = infer_ext_and_kind(&upgraded, "image");
                items.push(MediaPreviewItem {
                    id: "item_1".to_string(),
                    kind,
                    title: if title.is_empty() { "Image".to_string() } else { title.clone() },
                    preview_url: upgraded.clone(),
                    download_url: upgraded,
                    ext,
                    resolution: None,
                });
            }
        }

        if !items.is_empty() {
            break;
        }
    }

    if items.is_empty() {
        return None;
    }

    Some(MediaInspectResult {
        platform: platform.to_string(),
        source_url: url.to_string(),
        title: if title.is_empty() {
            format!("{} Media", platform.to_uppercase())
        } else {
            title
        },
        author: None,
        thumbnail,
        duration_sec: None,
        supports_mp3: items.iter().any(|i| i.kind == "video"),
        video_qualities: vec!["Best".to_string()],
        items,
    })
}

async fn inspect_with_ytdlp(url: &str, platform: &str) -> Result<MediaInspectResult, String> {
    let ytdlp = find_or_install_ytdlp().await?;
    let mut cmd = tokio::process::Command::new(&ytdlp);
    let mut args = vec![
        "--dump-single-json".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
    ];
    args.extend(resolve_ytdlp_cookie_args());
    args.push(url.to_string());
    cmd.args(&args);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Gagal menjalankan yt-dlp: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().last().unwrap_or(err.trim()).to_string());
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Gagal parse metadata yt-dlp: {e}"))?;

    let title = val["title"].as_str().unwrap_or("Media").to_string();
    let author = val["uploader"]
        .as_str()
        .or_else(|| val["channel"].as_str())
        .map(|s| s.to_string());
    let thumbnail = val["thumbnail"].as_str().map(|s| s.to_string());
    let duration_sec = val["duration"].as_f64();

    let mut qualities: Vec<String> = Vec::new();
    if let Some(formats) = val["formats"].as_array() {
        for f in formats {
            if let Some(h) = f["height"].as_u64() {
                let q = format!("{}p", h);
                if [2160, 1440, 1080, 720, 480, 360].contains(&h) && !qualities.contains(&q) {
                    qualities.push(q);
                }
            }
        }
    }
    qualities.sort_by(|a, b| {
        let na: u32 = a.trim_end_matches('p').parse().unwrap_or(0);
        let nb: u32 = b.trim_end_matches('p').parse().unwrap_or(0);
        nb.cmp(&na)
    });
    if qualities.is_empty() {
        qualities.push("Best".to_string());
    }

    let mut items: Vec<MediaPreviewItem> = Vec::new();
    if let Some(entries) = val["entries"].as_array() {
        for (idx, ent) in entries.iter().take(10).enumerate() {
            let e_url = ent["url"].as_str().unwrap_or(url).to_string();
            let e_thumb = ent["thumbnail"].as_str().unwrap_or(&e_url).to_string();
            let ext = ent["ext"].as_str().unwrap_or("mp4").to_string();
            let kind = if ext == "gif" {
                "gif"
            } else if ["jpg", "jpeg", "png", "webp"].contains(&ext.as_str()) {
                "image"
            } else {
                "video"
            };
            items.push(MediaPreviewItem {
                id: format!("yt_{}", idx + 1),
                kind: kind.to_string(),
                title: ent["title"].as_str().unwrap_or(&title).to_string(),
                preview_url: e_thumb,
                download_url: e_url,
                ext,
                resolution: None,
            });
        }
    } else {
        let direct_url = val["url"].as_str().unwrap_or("").to_string();
        let ext = val["ext"].as_str().unwrap_or("mp4").to_string();
        let kind = if ext == "gif" {
            "gif"
        } else if ["jpg", "jpeg", "png", "webp"].contains(&ext.as_str()) {
            "image"
        } else {
            "video"
        };
        items.push(MediaPreviewItem {
            id: "yt_1".to_string(),
            kind: kind.to_string(),
            title: title.clone(),
            preview_url: thumbnail.clone().unwrap_or_else(|| direct_url.clone()),
            download_url: if direct_url.is_empty() {
                url.to_string()
            } else {
                direct_url
            },
            ext,
            resolution: qualities.first().cloned(),
        });
    }

    Ok(MediaInspectResult {
        platform: platform.to_string(),
        source_url: url.to_string(),
        title,
        author,
        thumbnail,
        duration_sec,
        supports_mp3: true,
        video_qualities: qualities,
        items,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn media_downloader_inspect(url: String) -> Result<MediaInspectResult, String> {
    let trimmed = url.trim().to_string();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("URL harus diawali http:// atau https://".to_string());
    }
    let platform = detect_platform(&trimmed);

    // Direct image / gif URL shortcut
    let lower = trimmed.to_lowercase();
    if [".jpg", ".jpeg", ".png", ".webp", ".gif"]
        .iter()
        .any(|ext| lower.split('?').next().unwrap_or("").ends_with(ext))
    {
        let (kind, ext) = infer_ext_and_kind(&trimmed, "image");
        return Ok(MediaInspectResult {
            platform,
            source_url: trimmed.clone(),
            title: "Direct Media".to_string(),
            author: None,
            thumbnail: Some(trimmed.clone()),
            duration_sec: None,
            supports_mp3: false,
            video_qualities: vec![],
            items: vec![MediaPreviewItem {
                id: "direct_1".to_string(),
                kind,
                title: "Direct Media".to_string(),
                preview_url: trimmed.clone(),
                download_url: trimmed,
                ext,
                resolution: None,
            }],
        });
    }

    if platform == "youtube" || platform == "tiktok" || platform == "facebook" {
        return inspect_with_ytdlp(&trimmed, &platform).await;
    }

    if platform == "twitter" {
        let norm_x = normalize_x_status_url(&trimmed);
        if let Some(fx) = inspect_fxtwitter(&norm_x).await {
            return Ok(fx);
        }
        return inspect_with_ytdlp(&norm_x, &platform).await;
    }

    if platform == "instagram" {
        if trimmed.contains("/reel/") || trimmed.contains("/tv/") {
            if let Ok(yt) = inspect_with_ytdlp(&trimmed, &platform).await {
                return Ok(yt);
            }
        }
        // Check HTML/social extractor first so multi-slide carousels return all slides
        let social_opt = inspect_html_social(&trimmed, &platform).await;
        if let Some(ref social) = social_opt {
            if social.items.len() > 1 {
                return Ok(social.clone());
            }
        }
        // For single-photo /p/ posts, prefer uncropped full-res image via /media/?size=l
        if let Some(shortcode) = extract_instagram_shortcode(&trimmed) {
            if let Some(full_img) = try_instagram_uncropped_media(&shortcode).await {
                let social_title = social_opt
                    .as_ref()
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| format!("Instagram {}", shortcode));
                let (kind, ext) = infer_ext_and_kind(&full_img, "image");
                return Ok(MediaInspectResult {
                    platform,
                    source_url: trimmed,
                    title: social_title.clone(),
                    author: None,
                    thumbnail: Some(full_img.clone()),
                    duration_sec: None,
                    supports_mp3: false,
                    video_qualities: vec![],
                    items: vec![MediaPreviewItem {
                        id: "ig_full_1".to_string(),
                        kind,
                        title: social_title,
                        preview_url: full_img.clone(),
                        download_url: full_img,
                        ext,
                        resolution: Some("Original".to_string()),
                    }],
                });
            }
        }
        if let Some(social) = social_opt {
            if social.items.iter().any(|i| i.kind == "image" || i.kind == "gif") {
                return Ok(social);
            }
            if let Ok(yt) = inspect_with_ytdlp(&trimmed, &platform).await {
                return Ok(yt);
            }
            return Ok(social);
        }
        return inspect_with_ytdlp(&trimmed, &platform).await;
    }

    // Pinterest & other platforms: try HTML/social extractor for images/GIFs first, then yt-dlp
    if let Some(social) = inspect_html_social(&trimmed, &platform).await {
        if social.items.iter().any(|i| i.kind == "image" || i.kind == "gif") {
            return Ok(social);
        }
        if let Ok(yt) = inspect_with_ytdlp(&trimmed, &platform).await {
            return Ok(yt);
        }
        return Ok(social);
    }

    inspect_with_ytdlp(&trimmed, &platform).await
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn media_downloader_fetch_preview_data_url(url: String) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .split(';')
        .next()
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > 15_000_000 {
        return Err("Preview terlalu besar".to_string());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", ct, b64))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn media_downloader_download(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
    url: String,
    direct_url: Option<String>,
    mode: String, // "image" | "gif" | "video" | "mp3"
    quality: Option<String>,
    save_dir: Option<String>,
    filename_hint: Option<String>,
) -> Result<MediaDownloadOutput, String> {
    let out_dir = if let Some(d) = save_dir.filter(|s| !s.trim().is_empty()) {
        PathBuf::from(d)
    } else {
        directories::UserDirs::new()
            .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    };
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("Gagal membuat folder tujuan: {e}"))?;

    let base_name = sanitize_filename(filename_hint.as_deref().unwrap_or("raydrop_media"));
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    #[cfg(feature = "desktop")]
    let _ = app.emit("media-downloader-progress", serde_json::json!({ "percent": 5, "status": "Memulai download..." }));

    // Direct HTTP download for images, GIFs, or direct MP4 URLs
    if let Some(d_url) = direct_url.filter(|s| s.starts_with("http") && (mode == "image" || mode == "gif" || !s.contains("youtube.com"))) {
        if mode == "image" || mode == "gif" || d_url.contains(".mp4") || d_url.contains("cdninstagram") || d_url.contains("pinimg.com") {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?;
            let resp = client
                .get(&d_url)
                .header(
                    "User-Agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
                )
                .send()
                .await
                .map_err(|e| format!("Gagal mengunduh media: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Server mengembalikan HTTP {}", resp.status()));
            }
            let ct = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_lowercase();
            let (_, guessed_ext) = infer_ext_and_kind(&d_url, &mode);
            let ext = if ct.contains("image/png") {
                "png"
            } else if ct.contains("image/gif") {
                "gif"
            } else if ct.contains("image/webp") {
                "webp"
            } else if ct.contains("video/mp4") {
                "mp4"
            } else if ct.contains("image/jpeg") {
                "jpg"
            } else {
                guessed_ext.as_str()
            };

            let filename = format!("{}_{}.{}", base_name, ts, ext);
            let dest = out_dir.join(&filename);
            let total = resp.content_length().unwrap_or(0);
            let mut written: u64 = 0;
            let mut file = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
            let mut stream = resp.bytes_stream();
            while let Some(chunk_res) = stream.next().await {
                let chunk = chunk_res.map_err(|e| e.to_string())?;
                file.write_all(&chunk).map_err(|e| e.to_string())?;
                written += chunk.len() as u64;
                if total > 0 {
                    let _pct = ((written * 100) / total).min(100);
                    #[cfg(feature = "desktop")]
                    let _ = app.emit("media-downloader-progress", serde_json::json!({ "percent": _pct, "status": "Mengunduh..." }));
                }
            }
            file.flush().map_err(|e| e.to_string())?;
            let path_str = dest.to_string_lossy().to_string();
            let platform = detect_platform(&url);
            push_gallery_entry(MediaGalleryItem {
                id: format!("dl_{}", ts),
                kind: mode.clone(),
                title: base_name.clone(),
                platform,
                source_url: url.clone(),
                file_path: path_str.clone(),
                filename: filename.clone(),
                size_bytes: written,
                created_at: ts,
            });
            #[cfg(feature = "desktop")]
            let _ = app.emit("media-downloader-progress", serde_json::json!({ "percent": 100, "status": "Selesai!" }));
            return Ok(MediaDownloadOutput {
                file_path: path_str,
                filename,
                size_bytes: written,
                kind: mode,
            });
        }
    }

    // Video / MP3 download via yt-dlp (with automatic client & format fallbacks for YouTube)
    let ytdlp = find_or_install_ytdlp().await?;
    let template = out_dir.join(format!("{}_{}.%(ext)s", base_name, ts));
    let ffmpeg_ok = has_ffmpeg().await;
    let ff_dir_opt = find_ffmpeg_dir();

    let mut attempts: Vec<Vec<String>> = Vec::new();
    let base_args = || -> Vec<String> {
        let mut a = vec![
            "--no-playlist".to_string(),
            "--no-warnings".to_string(),
            "--encoding".to_string(),
            "utf-8".to_string(),
            "--print".to_string(),
            "after_move:filepath".to_string(),
            "-o".to_string(),
            template.to_string_lossy().to_string(),
        ];
        if let Some(ref ff_dir) = ff_dir_opt {
            a.push("--ffmpeg-location".to_string());
            a.push(ff_dir.clone());
        }
        a.extend(resolve_ytdlp_cookie_args());
        a
    };

    if mode == "mp3" {
        let mut a1 = base_args();
        if ffmpeg_ok {
            a1.extend(["-x".to_string(), "--audio-format".to_string(), "mp3".to_string(), "--audio-quality".to_string(), "192K".to_string()]);
        } else {
            a1.extend(["-f".to_string(), "bestaudio[ext=m4a]/bestaudio/best".to_string()]);
        }
        a1.push(url.clone());
        attempts.push(a1);

        let mut a2 = base_args();
        a2.extend(["--extractor-args".to_string(), "youtube:player_client=tv,web".to_string()]);
        if ffmpeg_ok {
            a2.extend(["-x".to_string(), "--audio-format".to_string(), "mp3".to_string(), "--audio-quality".to_string(), "192K".to_string()]);
        } else {
            a2.extend(["-f".to_string(), "ba/b".to_string()]);
        }
        a2.push(url.clone());
        attempts.push(a2);
    } else {
        let max_h = quality
            .as_deref()
            .and_then(|q| q.trim_end_matches('p').parse::<u32>().ok());
        // Always require BOTH video + audio (vcodec!=none & acodec!=none) so YouTube never downloads audio-only .webm!
        let fmt_primary = if ffmpeg_ok {
            if let Some(h) = max_h {
                format!("bv*[vcodec!=none][height<={}]+ba[acodec!=none]/b[vcodec!=none][acodec!=none][height<={}]/bv*[vcodec!=none]+ba[acodec!=none]/b[vcodec!=none][acodec!=none]", h, h)
            } else {
                "bv*[vcodec!=none][ext=mp4]+ba[acodec!=none][ext=m4a]/bv*[vcodec!=none]+ba[acodec!=none]/b[vcodec!=none][acodec!=none][ext=mp4]/b[vcodec!=none][acodec!=none]".to_string()
            }
        } else if let Some(h) = max_h {
            format!("best[vcodec!=none][acodec!=none][height<={}][ext=mp4]/best[vcodec!=none][acodec!=none][height<={}]/best[vcodec!=none][acodec!=none][ext=mp4]/best[vcodec!=none][acodec!=none]", h, h)
        } else {
            "best[vcodec!=none][acodec!=none][ext=mp4]/best[vcodec!=none][acodec!=none]".to_string()
        };

        let mut a1 = base_args();
        a1.extend(["-f".to_string(), fmt_primary]);
        if ffmpeg_ok {
            a1.extend(["--merge-output-format".to_string(), "mp4".to_string()]);
        }
        a1.push(url.clone());
        attempts.push(a1);

        // Fallback 2: progressive mp4 via tv/web client (avoids android 403)
        let mut a2 = base_args();
        a2.extend([
            "--extractor-args".to_string(),
            "youtube:player_client=tv,web".to_string(),
            "-f".to_string(),
            if ffmpeg_ok {
                "bv*[vcodec!=none]+ba[acodec!=none]/b[vcodec!=none][acodec!=none]".to_string()
            } else {
                "best[vcodec!=none][acodec!=none][ext=mp4]/best[vcodec!=none][acodec!=none]".to_string()
            },
        ]);
        if ffmpeg_ok {
            a2.extend(["--merge-output-format".to_string(), "mp4".to_string()]);
        }
        a2.push(url.clone());
        attempts.push(a2);

        // Fallback 3: ios progressive mp4
        let mut a3 = base_args();
        a3.extend([
            "--extractor-args".to_string(),
            "youtube:player_client=ios".to_string(),
            "-f".to_string(),
            "best[vcodec!=none][acodec!=none][ext=mp4]/best[vcodec!=none][acodec!=none]".to_string(),
        ]);
        a3.push(url.clone());
        attempts.push(a3);
    }

    let mut out_opt: Option<std::process::Output> = None;
    let mut last_err = String::new();
    for args in attempts {
        let mut cmd = tokio::process::Command::new(&ytdlp);
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.args(&args);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000);
        let out = cmd
            .output()
            .await
            .map_err(|e| format!("Gagal menjalankan yt-dlp: {e}"))?;
        if out.status.success() {
            out_opt = Some(out);
            break;
        }
        let err = String::from_utf8_lossy(&out.stderr);
        last_err = err.lines().last().unwrap_or(err.trim()).to_string();
    }
    let out = out_opt.ok_or_else(|| format!("yt-dlp gagal: {}", last_err))?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let prefix = format!("{}_{}.", base_name, ts);
    let saved_path = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "NA" && Path::new(l).is_file())
        .last()
        .map(PathBuf::from)
        .or_else(|| {
            std::fs::read_dir(&out_dir)
                .ok()?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| {
                                n.starts_with(&prefix)
                                    && !n.ends_with(".part")
                                    && !n.ends_with(".ytdl")
                                    && !n.ends_with(".temp")
                            })
                            .unwrap_or(false)
                })
                .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        })
        .ok_or_else(|| "File hasil download tidak ditemukan.".to_string())?;

    let size_bytes = std::fs::metadata(&saved_path).map(|m| m.len()).unwrap_or(0);
    let filename = saved_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("media")
        .to_string();

    let path_str = saved_path.to_string_lossy().to_string();
    let platform = detect_platform(&url);
    push_gallery_entry(MediaGalleryItem {
        id: format!("dl_{}", ts),
        kind: mode.clone(),
        title: base_name,
        platform,
        source_url: url,
        file_path: path_str.clone(),
        filename: filename.clone(),
        size_bytes,
        created_at: ts,
    });

    #[cfg(feature = "desktop")]
    let _ = app.emit("media-downloader-progress", serde_json::json!({ "percent": 100, "status": "Selesai!" }));

    Ok(MediaDownloadOutput {
        file_path: path_str,
        filename,
        size_bytes,
        kind: mode,
    })
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_gallery_list() -> Result<Vec<MediaGalleryItem>, String> {
    let items = read_gallery_index()
        .into_iter()
        .filter(|item| Path::new(&item.file_path).is_file())
        .collect::<Vec<_>>();
    let _ = write_gallery_index(&items);
    Ok(items)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_gallery_delete(id: String) -> Result<Vec<MediaGalleryItem>, String> {
    let mut items = read_gallery_index();
    items.retain(|x| x.id != id);
    write_gallery_index(&items)?;
    Ok(items)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_gallery_read_data_url(file_path: String) -> Result<String, String> {
    let p = Path::new(&file_path);
    if !p.is_file() {
        return Err("File tidak ditemukan di disk.".to_string());
    }
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > 25_000_000 {
        return Err("File terlalu besar untuk preview inline (>25MB).".to_string());
    }
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", mime, b64))
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_open_folder(file_path: String) -> Result<(), String> {
    let p = Path::new(&file_path);
    #[cfg(target_os = "windows")]
    {
        if p.is_file() {
            let _ = std::process::Command::new("explorer")
                .args(["/select,", &file_path])
                .spawn();
        } else if let Some(parent) = p.parent() {
            let _ = std::process::Command::new("explorer").arg(parent).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        if p.is_file() {
            let _ = std::process::Command::new("open").args(["-R", &file_path]).spawn();
        } else if let Some(parent) = p.parent() {
            let _ = std::process::Command::new("open").arg(parent).spawn();
        }
    }
    #[cfg(target_os = "linux")]
    {
        let target = p.parent().unwrap_or(p);
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
    Ok(())
}

#[cfg(all(feature = "desktop", not(any(target_os = "android", target_os = "ios"))))]
fn sync_webview_cookies_to_disk(app: &tauri::AppHandle, platform_hint: Option<&str>) -> Result<MediaCookieStatus, String> {
    let win = app
        .get_webview_window("raydrop-social-login")
        .ok_or_else(|| "Jendela login belum terbuka.".to_string())?;
    let cookies = win.cookies().map_err(|e| format!("Gagal membaca cookies WebView: {e}"))?;
    let mut lines = vec!["# Netscape HTTP Cookie File".to_string()];
    let mut detected_platforms: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for c in &cookies {
        let domain = c.domain().unwrap_or("");
        if domain.is_empty() {
            continue;
        }
        let d_low = domain.to_lowercase();
        if d_low.contains("instagram") {
            detected_platforms.insert("instagram".to_string());
        } else if d_low.contains("x.com") || d_low.contains("twitter") {
            detected_platforms.insert("twitter".to_string());
        } else if d_low.contains("tiktok") {
            detected_platforms.insert("tiktok".to_string());
        } else if d_low.contains("facebook") {
            detected_platforms.insert("facebook".to_string());
        } else if d_low.contains("youtube") || d_low.contains("google") {
            detected_platforms.insert("youtube".to_string());
        } else if d_low.contains("pinterest") {
            detected_platforms.insert("pinterest".to_string());
        }
        let include_sub = if domain.starts_with('.') { "TRUE" } else { "FALSE" };
        let path = c.path().unwrap_or("/");
        let secure = if c.secure().unwrap_or(false) { "TRUE" } else { "FALSE" };
        let expiry = c
            .expires_datetime()
            .map(|dt| dt.unix_timestamp().max(0))
            .unwrap_or(1893456000);
        lines.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            domain,
            include_sub,
            path,
            secure,
            expiry,
            c.name(),
            c.value()
        ));
    }
    let out_path = builtin_cookies_txt_path()?;
    std::fs::write(&out_path, lines.join("\n")).map_err(|e| e.to_string())?;

    let mut cfg = read_cookie_config();
    if cfg.mode == "none" {
        cfg.mode = "auto".to_string();
    }
    for p in detected_platforms {
        if !cfg.saved_platforms.contains(&p) {
            cfg.saved_platforms.push(p);
        }
    }
    if let Some(hint) = platform_hint {
        if !hint.is_empty() && !cfg.saved_platforms.contains(&hint.to_string()) && cookies.len() > 0 {
            cfg.saved_platforms.push(hint.to_string());
        }
    }
    write_cookie_config(&cfg)?;
    let status = build_cookie_status();
    let _ = app.emit("media-downloader-cookies-updated", &status);
    Ok(status)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_get_cookie_status() -> Result<MediaCookieStatus, String> {
    Ok(build_cookie_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_set_cookie_mode(
    mode: String,
    custom_path: Option<String>,
) -> Result<MediaCookieStatus, String> {
    let mut cfg = read_cookie_config();
    cfg.mode = mode;
    if let Some(cp) = custom_path {
        let trimmed = cp.trim().to_string();
        cfg.custom_cookies_path = if trimmed.is_empty() { None } else { Some(trimmed) };
    }
    write_cookie_config(&cfg)?;
    Ok(build_cookie_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_import_cookies_txt(source_path: String) -> Result<MediaCookieStatus, String> {
    let src = Path::new(source_path.trim());
    if !src.is_file() {
        return Err("File cookies.txt tidak ditemukan.".to_string());
    }
    let count = count_netscape_cookies(src);
    if count == 0 {
        return Err("File cookies.txt tidak valid atau kosong (harus format Netscape cookies.txt).".to_string());
    }
    let dest = builtin_cookies_txt_path()?;
    std::fs::copy(src, &dest).map_err(|e| format!("Gagal menyalin cookies.txt: {e}"))?;
    let mut cfg = read_cookie_config();
    cfg.mode = "builtin".to_string();
    write_cookie_config(&cfg)?;
    Ok(build_cookie_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_clear_cookies() -> Result<MediaCookieStatus, String> {
    if let Ok(p) = builtin_cookies_txt_path() {
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
    let mut cfg = read_cookie_config();
    cfg.saved_platforms.clear();
    write_cookie_config(&cfg)?;
    Ok(build_cookie_status())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn media_downloader_open_login(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
    platform: String,
) -> Result<(), String> {
    #[cfg(any(not(feature = "desktop"), target_os = "android", target_os = "ios"))]
    {
        #[cfg(feature = "desktop")]
        let _ = app;
        let _ = platform;
        return Err("Login browser hanya didukung di aplikasi Desktop.".to_string());
    }
    #[cfg(all(feature = "desktop", not(any(target_os = "android", target_os = "ios"))))]
    {
        let login_url = match platform.to_lowercase().as_str() {
            "instagram" => "https://www.instagram.com/accounts/login/",
            "twitter" | "x" => "https://x.com/i/flow/login",
            "tiktok" => "https://www.tiktok.com/login",
            "facebook" => "https://www.facebook.com/",
            "youtube" => "https://accounts.google.com/ServiceLogin?service=youtube",
            "pinterest" => "https://www.pinterest.com/login/",
            _ => "https://www.instagram.com/accounts/login/",
        };
        let parsed: tauri::Url = login_url.parse().map_err(|e| format!("URL tidak valid: {e}"))?;

        if let Some(existing) = app.get_webview_window("raydrop-social-login") {
            let _ = existing.navigate(parsed);
            let _ = existing.set_focus();
            return Ok(());
        }

        let profile_dir = BaseDirs::new()
            .map(|b| b.data_local_dir().join("raydrop").join("social-webview-profile"))
            .unwrap_or_else(|| PathBuf::from(".raydrop-social-profile"));
        std::fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;

        let win = tauri::WebviewWindowBuilder::new(
            &app,
            "raydrop-social-login",
            tauri::WebviewUrl::External(parsed),
        )
        .title(format!("Raydrop Social Login ({}) — Tutup jendela setelah login", platform.to_uppercase()))
        .inner_size(980.0, 740.0)
        .center()
        .data_directory(profile_dir)
        .build()
        .map_err(|e| format!("Gagal membuka jendela login: {e}"))?;

        let app_handle = app.clone();
        let plat_clone = platform.clone();
        win.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                let _ = sync_webview_cookies_to_disk(&app_handle, Some(&plat_clone));
            }
        });
        Ok(())
    }
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub fn media_downloader_sync_login_cookies(
    #[cfg(feature = "desktop")] app: tauri::AppHandle,
    platform: Option<String>,
) -> Result<MediaCookieStatus, String> {
    #[cfg(any(not(feature = "desktop"), target_os = "android", target_os = "ios"))]
    {
        #[cfg(feature = "desktop")]
        let _ = app;
        let _ = platform;
        return Err("Login browser hanya didukung di aplikasi Desktop.".to_string());
    }
    #[cfg(all(feature = "desktop", not(any(target_os = "android", target_os = "ios"))))]
    {
        sync_webview_cookies_to_disk(&app, platform.as_deref())
    }
}
