use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Video => "Vídeo",
            MediaKind::Audio => "Áudio",
            MediaKind::Image => "Imagem",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackId {
    Video,
    Overlay,
    Text,
    Caption,
    Audio,
}

impl TrackId {
    pub fn label(self) -> &'static str {
        match self {
            TrackId::Video => "Vídeo",
            TrackId::Overlay => "Overlay",
            TrackId::Text => "Texto",
            TrackId::Caption => "Legendas",
            TrackId::Audio => "Áudio",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            TrackId::Video => "Trilha principal",
            TrackId::Overlay => "Sobreposições",
            TrackId::Text => "Títulos e etiquetas",
            TrackId::Caption => "Legendas e SRT",
            TrackId::Audio => "Música e narração",
        }
    }

    pub fn order(self) -> u8 {
        match self {
            TrackId::Video => 0,
            TrackId::Overlay => 1,
            TrackId::Text => 2,
            TrackId::Caption => 3,
            TrackId::Audio => 4,
        }
    }
}

pub const TRACKS: [TrackId; 5] = [
    TrackId::Video,
    TrackId::Overlay,
    TrackId::Text,
    TrackId::Caption,
    TrackId::Audio,
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: MediaKind,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    pub asset_id: String,
    pub track: TrackId,
    pub start: f64,
    pub duration: f64,
    pub in_point: f64,
    pub volume: Option<f64>,
    pub text: Option<String>,
    pub color: Option<String>,
    pub font_size: Option<f64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Playback speed multiplier (1.0 = normal). Faster clips consume more
    /// source per timeline second.
    #[serde(default)]
    pub speed: Option<f64>,
    #[serde(default)]
    pub fade_in: Option<f64>,
    #[serde(default)]
    pub fade_out: Option<f64>,
    #[serde(default)]
    pub bold: Option<bool>,
    #[serde(default)]
    pub background: Option<bool>,
    /// Visual fit: `None`/`contain` fits inside the canvas, `cover` fills/crops.
    #[serde(default)]
    pub fit: Option<String>,
    /// Overlay transform: scale multiplier, normalized position, rotation in degrees, opacity 0..1.
    #[serde(default)]
    pub scale: Option<f64>,
    #[serde(default)]
    pub pos_x: Option<f64>,
    #[serde(default)]
    pub pos_y: Option<f64>,
    #[serde(default)]
    pub rotation: Option<f64>,
    #[serde(default)]
    pub opacity: Option<f64>,
    /// Color adjustments (FFmpeg `eq` + `colorbalance`).
    #[serde(default)]
    pub brightness: Option<f64>,
    #[serde(default)]
    pub contrast: Option<f64>,
    #[serde(default)]
    pub saturation: Option<f64>,
    #[serde(default)]
    pub temperature: Option<f64>,
    /// Video fade in/out to black (basic transition).
    #[serde(default)]
    pub video_fade_in: Option<f64>,
    #[serde(default)]
    pub video_fade_out: Option<f64>,
    /// Optional audio/voice filter preset id (see `effects::AUDIO_PRESETS`).
    #[serde(default)]
    pub audio_preset: Option<String>,
    /// Chroma key removal color (#RRGGBB) for visual clips.
    #[serde(default)]
    pub chroma_key: Option<String>,
    /// Chroma similarity 0.01..=1 (default 0.1) and blend 0..=1 (default 0.1).
    #[serde(default)]
    pub chroma_similarity: Option<f64>,
    #[serde(default)]
    pub chroma_blend: Option<f64>,
    /// Creative transition used on clip entry/exit.
    #[serde(default)]
    pub transition: Option<String>,
    #[serde(default)]
    pub transition_duration: Option<f64>,
    /// Keyframes for overlay transforms (local time in seconds, 0..duration).
    #[serde(default)]
    pub keyframes: Vec<Keyframe>,
    /// Cross-fade (FFmpeg xfade) transition to the next clip on the main track.
    #[serde(default)]
    pub xfade: Option<String>,
    /// Shape mask for visual clips: circle, oval, rounded, diamond.
    #[serde(default)]
    pub mask: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// Seconds from clip start (0..clip.duration).
    pub t: f64,
    pub scale: f64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub rotation: f64,
    pub opacity: f64,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            id: String::new(),
            asset_id: String::new(),
            track: TrackId::Video,
            start: 0.0,
            duration: 1.0,
            in_point: 0.0,
            volume: Some(1.0),
            text: None,
            color: None,
            font_size: None,
            x: None,
            y: None,
            speed: Some(1.0),
            fade_in: None,
            fade_out: None,
            bold: None,
            background: None,
            fit: None,
            scale: None,
            pos_x: None,
            pos_y: None,
            rotation: None,
            opacity: None,
            brightness: None,
            contrast: None,
            saturation: None,
            temperature: None,
            video_fade_in: None,
            video_fade_out: None,
            audio_preset: None,
            chroma_key: None,
            chroma_similarity: None,
            chroma_blend: None,
            transition: None,
            transition_duration: None,
            keyframes: Vec::new(),
            xfade: None,
            mask: None,
        }
    }
}

impl Clip {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.0).clamp(0.1, 10.0)
    }

    pub fn is_text_like(&self) -> bool {
        matches!(self.track, TrackId::Text | TrackId::Caption)
    }

    pub fn fit_cover(&self) -> bool {
        self.fit.as_deref() == Some("cover")
    }

    pub fn transform_scale(&self) -> f64 {
        self.scale.unwrap_or(1.0).clamp(0.05, 5.0)
    }

    pub fn transform_pos_x(&self) -> f64 {
        self.pos_x.unwrap_or(0.5).clamp(0.0, 1.0)
    }

    pub fn transform_pos_y(&self) -> f64 {
        self.pos_y.unwrap_or(0.5).clamp(0.0, 1.0)
    }

    pub fn transform_rotation(&self) -> f64 {
        self.rotation.unwrap_or(0.0).clamp(-360.0, 360.0)
    }

    pub fn transform_opacity(&self) -> f64 {
        self.opacity.unwrap_or(1.0).clamp(0.0, 1.0)
    }

    /// (brightness, contrast, saturation, temperature)
    pub fn color_params(&self) -> (f64, f64, f64, f64) {
        (
            self.brightness.unwrap_or(0.0).clamp(-1.0, 1.0),
            self.contrast.unwrap_or(1.0).clamp(0.0, 2.0),
            self.saturation.unwrap_or(1.0).clamp(0.0, 2.0),
            self.temperature.unwrap_or(0.0).clamp(-1.0, 1.0),
        )
    }

    pub fn chroma_enabled(&self) -> bool {
        self.chroma_key
            .as_deref()
            .map(|c| !c.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn chroma_similarity(&self) -> f64 {
        self.chroma_similarity.unwrap_or(0.1).clamp(0.01, 1.0)
    }

    pub fn chroma_blend(&self) -> f64 {
        self.chroma_blend.unwrap_or(0.1).clamp(0.0, 1.0)
    }

    pub fn transition_kind(&self) -> &str {
        self.transition.as_deref().unwrap_or("none")
    }

    pub fn transition_duration(&self) -> f64 {
        self.transition_duration
            .unwrap_or(0.35)
            .clamp(0.05, self.duration.max(0.1) / 2.0)
    }

    /// Interpolated transform at a local clip time (seconds from clip start).
    pub fn transform_at(&self, local_time: f64) -> (f64, f64, f64, f64, f64) {
        if self.keyframes.is_empty() {
            return (
                self.transform_scale(),
                self.transform_pos_x(),
                self.transform_pos_y(),
                self.transform_rotation(),
                self.transform_opacity(),
            );
        }
        let mut kfs = self.keyframes.clone();
        kfs.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
        if local_time <= kfs[0].t {
            let k = &kfs[0];
            return (k.scale, k.pos_x, k.pos_y, k.rotation, k.opacity);
        }
        let last = kfs.last().unwrap();
        if local_time >= last.t {
            return (
                last.scale,
                last.pos_x,
                last.pos_y,
                last.rotation,
                last.opacity,
            );
        }
        for pair in kfs.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            if local_time >= a.t && local_time <= b.t {
                let span = (b.t - a.t).max(1e-6);
                let f = ((local_time - a.t) / span).clamp(0.0, 1.0);
                return (
                    a.scale + (b.scale - a.scale) * f,
                    a.pos_x + (b.pos_x - a.pos_x) * f,
                    a.pos_y + (b.pos_y - a.pos_y) * f,
                    a.rotation + (b.rotation - a.rotation) * f,
                    a.opacity + (b.opacity - a.opacity) * f,
                );
            }
        }
        (
            last.scale,
            last.pos_x,
            last.pos_y,
            last.rotation,
            last.opacity,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub assets: Vec<MediaAsset>,
    pub clips: Vec<Clip>,
    /// Lower audio-track music automatically while video clips have sound.
    #[serde(default)]
    pub auto_duck: Option<bool>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Meu vídeo".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            assets: Vec::new(),
            clips: Vec::new(),
            auto_duck: None,
        }
    }
}

impl Project {
    pub fn total_duration(&self) -> f64 {
        self.clips
            .iter()
            .map(|c| c.start.max(0.0) + c.duration.max(0.0))
            .fold(0.0_f64, f64::max)
    }

    pub fn asset(&self, id: &str) -> Option<&MediaAsset> {
        self.assets.iter().find(|a| a.id == id)
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    pub fn source_max_duration(&self, clip: &Clip) -> f64 {
        if clip.is_text_like() {
            return f64::INFINITY;
        }
        match self.asset(&clip.asset_id) {
            Some(asset) if asset.kind != MediaKind::Image => asset.duration.max(0.1),
            _ => f64::INFINITY,
        }
    }

    pub fn caption_clips(&self) -> impl Iterator<Item = &Clip> {
        self.clips.iter().filter(|c| c.track == TrackId::Caption)
    }
}

pub fn uid() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("id-{nanos:x}-{n:x}")
}

pub fn clamp(v: f64, min: f64, max: f64) -> f64 {
    v.max(min).min(max)
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// mm:ss.cc
pub fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let m = (s / 60.0).floor() as i64;
    let sec = (s % 60.0).floor() as i64;
    let cs = ((s - s.floor()) * 100.0).floor() as i64;
    format!("{:02}:{:02}.{:02}", m, sec, cs)
}

pub fn format_short(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn format_duration(seconds: f64) -> String {
    if seconds <= 0.0 {
        return "—".to_string();
    }
    if seconds < 60.0 {
        format!("{:.1}s", seconds)
    } else {
        format_time(seconds)[..5].to_string()
    }
}
