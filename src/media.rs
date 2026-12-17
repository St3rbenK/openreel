use crate::model::{uid, MediaAsset, MediaKind};
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub fn find_binary(name: &str) -> String {
    if let Ok(explicit) = std::env::var(format!("{}_PATH", name.to_uppercase())) {
        if Path::new(&explicit).exists() {
            return explicit;
        }
    }
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    // Prefer a binary bundled next to the application (app Resources, exe dir),
    // or downloaded into the app configuration folder.
    let mut local_candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            local_candidates.extend([
                dir.join(&exe_name),
                dir.join("bin").join(&exe_name),
                dir.join("ffmpeg").join(&exe_name),
                dir.join("ffmpeg").join("bin").join(&exe_name),
                dir.join("..").join("Resources").join(&exe_name),
                dir.join("..")
                    .join("Resources")
                    .join("ffmpeg")
                    .join(&exe_name),
                dir.join("..").join("Frameworks").join(&exe_name),
                dir.join("..").join("MacOS").join(&exe_name),
            ]);
        }
    }
    local_candidates.extend([
        crate::app_paths::config_dir()
            .join("ffmpeg")
            .join(&exe_name),
        crate::app_paths::config_dir()
            .join("ffmpeg")
            .join("bin")
            .join(&exe_name),
    ]);
    for c in local_candidates {
        if c.is_file() {
            return c.to_string_lossy().to_string();
        }
    }

    // Search PATH manually as a fallback (GUI apps on Windows may keep an old PATH).
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let c = dir.join(&exe_name);
            if c.is_file() {
                return c.to_string_lossy().to_string();
            }
        }
    }

    #[cfg(windows)]
    {
        let mut dirs: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(pf) = std::env::var("ProgramFiles") {
            dirs.push(std::path::PathBuf::from(&pf).join("ffmpeg").join("bin"));
        }
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            dirs.push(std::path::PathBuf::from(&pf86).join("ffmpeg").join("bin"));
        }
        if let Ok(program_data) = std::env::var("ProgramData") {
            dirs.push(
                std::path::PathBuf::from(&program_data)
                    .join("chocolatey")
                    .join("bin"),
            );
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local_path = std::path::PathBuf::from(&local);
            dirs.push(local_path.join("Microsoft").join("WinGet").join("Links"));
            dirs.push(local_path.join("Programs").join("ffmpeg").join("bin"));
            dirs.push(local_path.join("ffmpeg").join("bin"));
            let packages = local_path.join("Microsoft").join("WinGet").join("Packages");
            if let Ok(entries) = std::fs::read_dir(&packages) {
                for entry in entries.flatten() {
                    let package_dir = entry.path();
                    let label = entry.file_name().to_string_lossy().to_lowercase();
                    if label.contains("ffmpeg") {
                        if let Some(found) = find_file_bounded(&package_dir, &exe_name, 5) {
                            return found.to_string_lossy().to_string();
                        }
                    }
                }
            }
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let home = std::path::PathBuf::from(&profile);
            dirs.push(home.join("scoop").join("shims"));
            dirs.push(
                home.join("scoop")
                    .join("apps")
                    .join("ffmpeg")
                    .join("current")
                    .join("bin"),
            );
            dirs.push(home.join("bin"));
        }
        dirs.push(std::path::PathBuf::from(r"C:\ffmpeg\bin"));
        dirs.push(std::path::PathBuf::from(r"C:\ffmpeg"));
        dirs.push(std::path::PathBuf::from(r"C:\tools\ffmpeg\bin"));
        for dir in dirs {
            let c = dir.join(&exe_name);
            if c.is_file() {
                return c.to_string_lossy().to_string();
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut candidates: Vec<std::path::PathBuf> = vec![
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            "/opt/local/bin".into(),
            "/usr/bin".into(),
        ];
        if let Ok(prefix) = std::env::var("HOMEBREW_PREFIX") {
            candidates.insert(0, std::path::PathBuf::from(prefix).join("bin"));
        }
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(std::path::PathBuf::from(&home).join("bin").join(&exe_name));
            candidates.push(
                std::path::PathBuf::from(&home)
                    .join(".local")
                    .join("bin")
                    .join(&exe_name),
            );
        }
        for dir in candidates {
            let c = if dir.is_file() {
                dir
            } else {
                dir.join(&exe_name)
            };
            if c.is_file() {
                return c.to_string_lossy().to_string();
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for dir in [
            "/usr/bin",
            "/usr/local/bin",
            "/snap/bin",
            "/var/lib/snapd/snap/bin",
            "/home/linuxbrew/.linuxbrew/bin",
        ] {
            let c = Path::new(dir).join(&exe_name);
            if c.is_file() {
                return c.to_string_lossy().to_string();
            }
        }
    }

    name.to_string()
}

#[cfg(windows)]
fn find_file_bounded(dir: &Path, file_name: &str, depth: usize) -> Option<std::path::PathBuf> {
    if depth == 0 {
        return None;
    }
    let direct = dir.join(file_name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file_bounded(&path, file_name, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Friendly error for a failed Command spawn.
pub fn spawn_error(tool: &str, binary: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        format!("{tool} não encontrado. Instale o FFmpeg ou configure FFMPEG_PATH/FFPROBE_PATH.")
    } else {
        format!("Falha ao executar {tool} ({binary}): {error}")
    }
}

/// True when the given binary (ffmpeg/ffprobe) can be executed.
pub fn binary_available(name: &str) -> bool {
    Command::new(find_binary(name))
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn image_extensions() -> &'static [&'static str] {
    &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"]
}

/// Probe a media file with ffprobe and return a MediaAsset.
pub fn probe_media(path: &str) -> Result<MediaAsset, String> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(format!("Arquivo não encontrado: {path}"));
    }
    let ffprobe = find_binary("ffprobe");
    let output = Command::new(&ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            path,
        ])
        .output()
        .map_err(|e| spawn_error("FFprobe", &ffprobe, &e))?;

    if !output.status.success() {
        return Err(format!(
            "ffprobe não conseguiu ler o arquivo: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("JSON inválido do ffprobe: {e}"))?;
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let video_stream = streams
        .iter()
        .find(|s| s["codec_type"].as_str() == Some("video"));
    let audio_stream = streams
        .iter()
        .find(|s| s["codec_type"].as_str() == Some("audio"));

    let has_audio = audio_stream.is_some();
    let mut width = 0u32;
    let mut height = 0u32;
    if let Some(v) = video_stream {
        width = v["width"].as_u64().unwrap_or(0) as u32;
        height = v["height"].as_u64().unwrap_or(0) as u32;
    }

    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let kind = if image_extensions().contains(&ext.as_str()) {
        MediaKind::Image
    } else if video_stream.is_some() {
        MediaKind::Video
    } else if has_audio {
        MediaKind::Audio
    } else {
        return Err("Formato não suportado (sem trilha de vídeo ou áudio)".into());
    };

    let mut duration = json["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse::<f64>().ok())
        .unwrap_or(0.0);
    if duration <= 0.0 {
        if let Some(v) = video_stream {
            duration = v["duration"]
                .as_str()
                .and_then(|d| d.parse::<f64>().ok())
                .unwrap_or(0.0);
        }
    }
    if kind == MediaKind::Image {
        duration = 0.0;
    }

    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mídia")
        .to_string();

    Ok(MediaAsset {
        id: uid(),
        name,
        path: path.to_string(),
        kind,
        duration,
        width,
        height,
        has_audio,
    })
}

/// Extract a single RGBA frame scaled/padded to exactly pw x ph.
pub fn extract_frame(
    path: &str,
    kind: MediaKind,
    source_time: f64,
    pw: usize,
    ph: usize,
    alpha_pad: bool,
) -> Result<Vec<u8>, String> {
    let ffmpeg = find_binary("ffmpeg");
    let mut cmd = Command::new(&ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if kind != MediaKind::Image {
        cmd.args(["-ss", &format!("{:.3}", source_time.max(0.0))]);
    }
    cmd.arg("-i").arg(path);
    cmd.args(["-frames:v", "1", "-an"]);
    let vf = preview_filter(kind, pw, ph, alpha_pad, false, "");
    cmd.args(["-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = cmd
        .output()
        .map_err(|e| spawn_error("FFmpeg", &ffmpeg, &e))?;
    if !output.status.success() {
        return Err(format!(
            "FFmpeg não conseguiu ler o quadro: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let expected = pw * ph * 4;
    if output.stdout.len() < expected {
        return Err("Quadro incompleto retornado pelo FFmpeg".into());
    }
    Ok(output.stdout[..expected].to_vec())
}

fn preview_filter(
    kind: MediaKind,
    pw: usize,
    ph: usize,
    alpha_pad: bool,
    fit_cover: bool,
    extra_filters: &str,
) -> String {
    let mut vf = if fit_cover {
        format!(
            "scale={pw}:{ph}:force_original_aspect_ratio=increase,crop={pw}:{ph},format=rgba,fps=30"
        )
    } else {
        let pad = if alpha_pad { "black@0" } else { "black" };
        format!(
            "scale={pw}:{ph}:force_original_aspect_ratio=decrease,format=rgba,pad={pw}:{ph}:(ow-iw)/2:(oh-ih)/2:color={pad},fps=30"
        )
    };
    let _ = kind;
    if !extra_filters.is_empty() {
        vf.push(',');
        vf.push_str(extra_filters);
    }
    vf
}

pub const THUMB_W: usize = 240;
pub const THUMB_H: usize = 135;

/// Decode a 240x135 thumbnail frame as RGBA.
pub fn thumbnail_frame(path: &str, kind: MediaKind, duration: f64) -> Result<Vec<u8>, String> {
    let seek = if kind == MediaKind::Video {
        (duration / 2.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    extract_frame(path, kind, seek, THUMB_W, THUMB_H, false)
}

pub struct SharedFrame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub version: u64,
    pub error: Option<String>,
}

pub type SharedFrameRef = Arc<Mutex<SharedFrame>>;

pub fn new_shared_frame(width: usize, height: usize) -> SharedFrameRef {
    Arc::new(Mutex::new(SharedFrame {
        width,
        height,
        pixels: vec![0u8; width * height * 4],
        version: 0,
        error: None,
    }))
}

pub struct SpawnPreview {
    pub shared: SharedFrameRef,
    pub stop: Arc<AtomicBool>,
    pub handle: JoinHandle<()>,
}

/// Spawn an ffmpeg worker that decodes a clip's frames into `shared`.
/// When `playing` is true ffmpeg paces output at native frame rate (-re);
/// otherwise a single frame is extracted.
#[allow(clippy::too_many_arguments)]
pub fn spawn_preview_worker(
    ctx: egui::Context,
    path: String,
    kind: MediaKind,
    source_start: f64,
    remaining: f64,
    pw: usize,
    ph: usize,
    playing: bool,
    speed: f64,
    fit_cover: bool,
    extra_filters: String,
) -> SpawnPreview {
    let shared = new_shared_frame(pw, ph);
    let stop = Arc::new(AtomicBool::new(false));
    let shared2 = shared.clone();
    let stop2 = stop.clone();

    let handle = std::thread::spawn(move || {
        let ffmpeg = find_binary("ffmpeg");
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error"]);
        if kind != MediaKind::Image {
            cmd.args(["-ss", &format!("{:.3}", source_start.max(0.0))]);
            if playing {
                if (speed - 1.0).abs() > 0.001 {
                    cmd.args(["-readrate", &format!("{:.3}", speed.clamp(0.1, 10.0))]);
                } else {
                    cmd.arg("-re");
                }
            }
        }
        cmd.arg("-i").arg(&path);
        if kind != MediaKind::Image && playing {
            cmd.args(["-t", &format!("{:.3}", remaining.max(0.05))]);
        } else {
            cmd.args(["-frames:v", "1"]);
        }
        cmd.args(["-an"]);
        let vf = preview_filter(kind, pw, ph, true, fit_cover, &extra_filters);
        cmd.args(["-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Ok(mut s) = shared2.lock() {
                    s.error = Some(format!("Falha ao executar FFmpeg: {e}"));
                }
                ctx.request_repaint();
                return;
            }
        };
        let frame_size = pw * ph * 4;
        let mut buf = vec![0u8; frame_size];
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut got_frame = false;

        loop {
            if stop2.load(Ordering::Relaxed) {
                break;
            }
            match reader.read_exact(&mut buf) {
                Ok(()) => {
                    got_frame = true;
                    if let Ok(mut s) = shared2.lock() {
                        s.pixels.copy_from_slice(&buf);
                        s.version += 1;
                    }
                    ctx.request_repaint();
                    if !playing {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        if !got_frame && !stop2.load(Ordering::Relaxed) {
            if let Ok(mut s) = shared2.lock() {
                if s.error.is_none() {
                    s.error = Some("Não foi possível decodificar o quadro".into());
                }
            }
            ctx.request_repaint();
        }
    });

    SpawnPreview {
        shared,
        stop,
        handle,
    }
}

/// Waveform resolution: peaks per second of sound (same density as OpenCut).
pub const PEAKS_PER_SECOND: u32 = 50;

/// Compute the loudness outline of a file: peak level (0..1) per
/// `1/PEAKS_PER_SECOND` seconds, decoded via FFmpeg to mono 8 kHz PCM.
pub fn waveform_peaks(path: &str, per_second: u32) -> Result<Vec<f32>, String> {
    let ffmpeg = find_binary("ffmpeg");
    const RATE: u32 = 8_000;
    let output = Command::new(&ffmpeg)
        .args([
            "-v",
            "error",
            "-i",
            path,
            "-vn",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "s16le",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| spawn_error("FFmpeg", &ffmpeg, &e))?;
    if !output.status.success() {
        return Err(format!(
            "FFmpeg waveform falhou: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let bucket = ((RATE / per_second.max(1)).max(1)) as usize;
    let mut peaks = Vec::new();
    let mut peak = 0.0_f32;
    let mut count = 0usize;
    for chunk in output.stdout.chunks_exact(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0;
        peak = peak.max(sample.abs());
        count += 1;
        if count == bucket {
            peaks.push(peak.min(1.0));
            peak = 0.0;
            count = 0;
        }
    }
    if count > 0 {
        peaks.push(peak.min(1.0));
    }
    Ok(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_frames_waveform_and_thumbnail() {
        let ffmpeg = find_binary("ffmpeg");
        if Command::new(&ffmpeg).arg("-version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("openreel-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.mp4");
        let status = Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x90:rate=30:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-shortest",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());
        let path = src.to_string_lossy().to_string();

        let asset = probe_media(&path).unwrap();
        assert_eq!(asset.kind, MediaKind::Video);
        assert_eq!(asset.width, 160);
        assert_eq!(asset.height, 90);
        assert!(asset.has_audio);
        assert!(
            (asset.duration - 2.0).abs() < 0.4,
            "duration {}",
            asset.duration
        );

        let frame = extract_frame(&path, MediaKind::Video, 0.5, 32, 18, false).unwrap();
        assert_eq!(frame.len(), 32 * 18 * 4);
        assert!(frame.iter().any(|b| *b != 0));

        let thumb = thumbnail_frame(&path, MediaKind::Video, asset.duration).unwrap();
        assert_eq!(thumb.len(), THUMB_W * THUMB_H * 4);

        let peaks = waveform_peaks(&path, PEAKS_PER_SECOND).unwrap();
        assert!(!peaks.is_empty());
        assert!(peaks.iter().any(|p| *p > 0.01));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
