use crate::effects::{
    atempo_chain, audio_fx_filters, chroma_filter, color_filters, duck_volume_expr, keyframe_expr,
    mask_filter, transition_exprs, video_fade_filters,
};
use crate::media::find_binary;
use crate::model::{uid, MediaAsset, MediaKind, Project, TrackId};
use crate::text_render::render_text_png;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Output height (or width, for portrait) of an export, inspired by OpenCut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Source,
    P720,
    P1080,
    P1440,
    P2160,
}

impl Resolution {
    pub const ALL: [Self; 5] = [
        Self::Source,
        Self::P720,
        Self::P1080,
        Self::P1440,
        Self::P2160,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "Original",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "2K",
            Self::P2160 => "4K",
        }
    }

    fn short_side(self) -> Option<u32> {
        match self {
            Self::Source => None,
            Self::P720 => Some(720),
            Self::P1080 => Some(1080),
            Self::P1440 => Some(1440),
            Self::P2160 => Some(2160),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportQuality {
    Smaller,
    Recommended,
    Higher,
}

impl ExportQuality {
    pub const ALL: [Self; 3] = [Self::Smaller, Self::Recommended, Self::Higher];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smaller => "Arquivo menor",
            Self::Recommended => "Recomendado",
            Self::Higher => "Maior qualidade",
        }
    }

    fn bits_per_pixel(self) -> f32 {
        match self {
            Self::Smaller => 0.08,
            Self::Recommended => 0.15,
            Self::Higher => 0.25,
        }
    }

    fn crf(self) -> u32 {
        match self {
            Self::Smaller => 28,
            Self::Recommended => 20,
            Self::Higher => 16,
        }
    }

    fn preset(self) -> &'static str {
        match self {
            Self::Smaller => "veryfast",
            Self::Recommended => "medium",
            Self::Higher => "slow",
        }
    }
}

/// Frame rates offered; `None` keeps the project's frame rate.
pub const FRAME_RATES: [Option<u32>; 6] = [None, Some(24), Some(25), Some(30), Some(50), Some(60)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Mp4,
    Mp3,
    Gif,
}

impl ExportFormat {
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Mp3, Self::Gif];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (vídeo)",
            Self::Mp3 => "MP3 (áudio)",
            Self::Gif => "GIF animado",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mp3 => "mp3",
            Self::Gif => "gif",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub resolution: Resolution,
    pub frame_rate: Option<u32>,
    pub quality: ExportQuality,
    pub format: ExportFormat,
    pub hardware: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            resolution: Resolution::P1080,
            frame_rate: None,
            quality: ExportQuality::Recommended,
            format: ExportFormat::Mp4,
            hardware: false,
        }
    }
}

/// Best hardware H.264 encoder available in the local FFmpeg build, if any.
pub fn detect_hardware_encoder() -> Option<&'static str> {
    let ffmpeg = find_binary("ffmpeg");
    let output = Command::new(&ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    for enc in ["h264_videotoolbox", "h264_nvenc", "h264_qsv", "h264_amf"] {
        if text.contains(enc) {
            return Some(enc);
        }
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub struct EncodeSettings {
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    pub bits_per_pixel: f32,
    pub crf: u32,
    pub preset: &'static str,
}

pub fn encode_settings(project: &Project, options: ExportOptions) -> EncodeSettings {
    let base_width = project.width.max(2);
    let base_height = project.height.max(2);
    let (width, height) = match options.resolution.short_side() {
        Some(short) => {
            let scale = short as f64 / base_width.min(base_height) as f64;
            (
                (base_width as f64 * scale).round() as u32,
                (base_height as f64 * scale).round() as u32,
            )
        }
        None => (base_width, base_height),
    };
    let width = (width.max(2) & !1).max(2);
    let height = (height.max(2) & !1).max(2);
    let frame_rate = options
        .frame_rate
        .map(|f| f as f64)
        .unwrap_or(project.fps)
        .clamp(1.0, 60.0);
    EncodeSettings {
        width,
        height,
        frame_rate,
        bits_per_pixel: options.quality.bits_per_pixel(),
        crf: options.quality.crf(),
        preset: options.quality.preset(),
    }
}

/// About how big the exported file will be, in bytes.
pub fn estimated_size(settings: &EncodeSettings, duration: f64) -> f64 {
    let video = settings.width as f64
        * settings.height as f64
        * settings.frame_rate
        * settings.bits_per_pixel as f64;
    (video + 192_000.0) * duration / 8.0
}

fn fps_fmt(v: f64) -> String {
    if (v.fract()).abs() < 1e-6 {
        format!("{:.0}", v)
    } else {
        format!("{:.3}", v)
    }
}

struct VisualChainInfo {
    chain: String,
    label: String,
    x_expr: String,
    y_expr: String,
}

fn build_visual_chain(
    idx: usize,
    clip: &crate::model::Clip,
    asset: &MediaAsset,
    width: u32,
    height: u32,
    fps: f64,
) -> VisualChainInfo {
    let speed = if asset.kind == MediaKind::Image {
        1.0
    } else {
        clip.speed()
    };
    let dur = clip.duration.max(0.01);
    let is_overlay = clip.track == TrackId::Overlay;
    let label = format!("cs{idx}");
    let mut chain = format!("[{idx}:v]");
    if clip.fit_cover() {
        chain.push_str(&format!(
            "scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height},format=rgba"
        ));
    } else {
        chain.push_str(&format!(
            "scale={width}:{height}:force_original_aspect_ratio=decrease,format=rgba,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black@0"
        ));
    }
    if let Some(chroma) = chroma_filter(clip) {
        chain.push(',');
        chain.push_str(&chroma);
    }
    let color = color_filters(clip).join(",");
    if !color.is_empty() {
        chain.push(',');
        chain.push_str(&color);
    }
    if let Some(mask) = mask_filter(clip) {
        chain.push(',');
        chain.push_str(&mask);
    }
    chain.push_str(&format!(",fps={}", fps_fmt(fps)));
    if (speed - 1.0).abs() > 1e-4 {
        chain.push_str(&format!(",setpts=PTS/{speed:.4}"));
    }
    chain.push_str(&format!(",trim=duration={dur:.3},setpts=PTS-STARTPTS"));
    let fades = video_fade_filters(clip, is_overlay).join(",");
    if !fades.is_empty() {
        chain.push(',');
        chain.push_str(&fades);
    }
    let kind = clip.transition_kind();
    if !is_overlay && (kind == "fade" || kind == "fade_white") {
        let d = clip.transition_duration();
        let fade_color = if kind == "fade_white" {
            "white"
        } else {
            "black"
        };
        chain.push_str(&format!(
            ",fade=t=in:st=0:d={d:.3}:color={fade_color},fade=t=out:st={:.3}:d={d:.3}:color={fade_color}",
            (dur - d).max(0.0)
        ));
    }
    let (trans_dx, trans_dy, trans_scale, _trans_alpha) = transition_exprs(clip, "t");
    let trans_alpha_geq = transition_exprs(clip, "T").3;

    let base_scale = if is_overlay {
        clip.transform_scale()
    } else {
        1.0
    };
    let kf_scale = if is_overlay {
        keyframe_expr(&clip.keyframes, |k| k.scale, "t")
    } else {
        None
    };
    let scale_base_expr = kf_scale
        .clone()
        .unwrap_or_else(|| format!("{base_scale:.6}"));
    let scale_expr = if let Some(ts) = &trans_scale {
        format!("({scale_base_expr})*({ts})")
    } else {
        scale_base_expr
    };
    let dynamic_scale = kf_scale.is_some() || trans_scale.is_some();
    if dynamic_scale {
        chain.push_str(&format!(
            ",scale=w='max(2,iw*({scale_expr}))':h='max(2,ih*({scale_expr}))':eval=frame"
        ));
    } else if (base_scale - 1.0).abs() > 1e-4 {
        chain.push_str(&format!(",scale=iw*{base_scale:.4}:ih*{base_scale:.4}"));
    }

    let rotation = if is_overlay {
        clip.transform_rotation()
    } else {
        0.0
    };
    let kf_rot = if is_overlay {
        keyframe_expr(&clip.keyframes, |k| k.rotation.to_radians(), "t")
    } else {
        None
    };
    if let Some(rot_expr) = kf_rot {
        chain.push_str(&format!(",rotate='{rot_expr}':c=none"));
    } else if rotation.abs() > 0.01 {
        let rad = rotation.to_radians();
        chain.push_str(&format!(",rotate={rad:.5}:c=none"));
    }

    let kf_opacity = if is_overlay {
        keyframe_expr(&clip.keyframes, |k| k.opacity, "T")
    } else {
        None
    };
    let static_opacity = if is_overlay {
        clip.transform_opacity()
    } else {
        1.0
    };
    let overlay_transition_alpha = if is_overlay { trans_alpha_geq } else { None };
    let needs_geq = kf_opacity.is_some()
        || overlay_transition_alpha.is_some()
        || (is_overlay && static_opacity < 0.999);
    if needs_geq {
        let mut alpha = kf_opacity.unwrap_or_else(|| format!("{static_opacity:.6}"));
        if let Some(ta) = &overlay_transition_alpha {
            alpha = format!("({alpha})*({ta})");
        }
        chain.push_str(&format!(
            ",geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*({alpha})'"
        ));
    }
    chain.push_str(&format!("[{label}]"));

    let kf_px = if is_overlay {
        keyframe_expr(&clip.keyframes, |k| k.pos_x, "t")
    } else {
        None
    };
    let kf_py = if is_overlay {
        keyframe_expr(&clip.keyframes, |k| k.pos_y, "t")
    } else {
        None
    };
    let px_expr = kf_px.unwrap_or_else(|| {
        if is_overlay {
            format!("{:.6}", clip.transform_pos_x())
        } else {
            "0.5".into()
        }
    });
    let py_expr = kf_py.unwrap_or_else(|| {
        if is_overlay {
            format!("{:.6}", clip.transform_pos_y())
        } else {
            "0.5".into()
        }
    });
    let mut x_expr = format!("(main_w-overlay_w)*({px_expr})");
    if let Some(dx) = &trans_dx {
        x_expr = format!("{x_expr}+({dx})*main_w");
    }
    let mut y_expr = format!("(main_h-overlay_h)*({py_expr})");
    if let Some(dy) = &trans_dy {
        y_expr = format!("{y_expr}+({dy})*main_h");
    }
    VisualChainInfo {
        chain,
        label,
        x_expr,
        y_expr,
    }
}

/// Render the project to an MP4 file using FFmpeg filter_complex.
/// `on_progress` receives a fraction in 0..=1 as FFmpeg writes frames.
pub fn export_project(
    project: &Project,
    output: &str,
    options: ExportOptions,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(f32),
) -> Result<String, String> {
    if output.trim().is_empty() {
        return Err("Caminho de saída vazio".into());
    }
    let total = project.total_duration();
    if total <= 0.01 {
        return Err("A timeline está vazia. Adicione mídia antes de exportar.".into());
    }
    match options.format {
        ExportFormat::Mp3 => {
            return export_mp3(project, output, cancel, on_progress);
        }
        ExportFormat::Gif => {
            return export_gif(project, output, options, cancel, on_progress);
        }
        ExportFormat::Mp4 => {}
    }

    let settings = encode_settings(project, options);
    let width = settings.width;
    let height = settings.height;
    let fps = settings.frame_rate;

    let mut clips: Vec<_> = project
        .clips
        .iter()
        .filter(|c| c.duration > 0.01 && c.start >= 0.0)
        .cloned()
        .collect();
    clips.sort_by(|a, b| {
        a.track.order().cmp(&b.track.order()).then(
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });

    let ffmpeg = find_binary("ffmpeg");
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!(
            "color=c=0x000000:s={width}x{height}:r={}:d={total:.3}",
            fps_fmt(fps)
        ),
    ];

    struct InputRef {
        idx: usize,
        clip: crate::model::Clip,
        asset: crate::model::MediaAsset,
    }

    let mut inputs: Vec<InputRef> = Vec::new();
    let mut next_idx = 1usize;

    for clip in &clips {
        if clip.is_text_like() {
            continue;
        }
        let Some(asset) = project.asset(&clip.asset_id) else {
            continue;
        };
        if !Path::new(&asset.path).exists() {
            return Err(format!("Mídia não encontrada: {}", asset.path));
        }
        let speed = if asset.kind == MediaKind::Image {
            1.0
        } else {
            clip.speed()
        };
        let source_dur = clip.duration * speed;
        match clip.track {
            TrackId::Video | TrackId::Overlay => {
                if asset.kind == MediaKind::Image {
                    args.push("-loop".into());
                    args.push("1".into());
                    args.push("-t".into());
                    args.push(format!("{:.3}", clip.duration));
                    args.push("-i".into());
                    args.push(asset.path.clone());
                } else {
                    args.push("-ss".into());
                    args.push(format!("{:.3}", clip.in_point.max(0.0)));
                    args.push("-t".into());
                    args.push(format!("{:.3}", source_dur));
                    args.push("-i".into());
                    args.push(asset.path.clone());
                }
                inputs.push(InputRef {
                    idx: next_idx,
                    clip: clip.clone(),
                    asset: asset.clone(),
                });
                next_idx += 1;
            }
            TrackId::Audio => {
                args.push("-ss".into());
                args.push(format!("{:.3}", clip.in_point.max(0.0)));
                args.push("-t".into());
                args.push(format!("{:.3}", source_dur));
                args.push("-i".into());
                args.push(asset.path.clone());
                inputs.push(InputRef {
                    idx: next_idx,
                    clip: clip.clone(),
                    asset: asset.clone(),
                });
                next_idx += 1;
            }
            TrackId::Text | TrackId::Caption => {}
        }
    }

    // Render text and caption clips to transparent PNG overlays.
    // This avoids FFmpeg's optional drawtext filter, which many builds lack.
    struct TextInput {
        idx: usize,
        clip: crate::model::Clip,
    }
    let mut text_inputs: Vec<TextInput> = Vec::new();
    let temp_dir =
        std::env::temp_dir().join(format!("openreel-export-{}-{}", std::process::id(), uid()));
    std::fs::create_dir_all(&temp_dir)
        .map_err(|e| format!("Não foi possível criar pasta temporária: {e}"))?;
    let cleanup = || {
        let _ = std::fs::remove_dir_all(&temp_dir);
    };

    for clip in clips
        .iter()
        .filter(|c| matches!(c.track, TrackId::Text | TrackId::Caption))
    {
        let text = clip.text.clone().unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let png_path = temp_dir.join(format!("text-{}.png", next_idx));
        if let Err(e) = render_text_png(clip, project, width, height, &png_path) {
            cleanup();
            return Err(e);
        }
        args.push("-loop".into());
        args.push("1".into());
        args.push("-t".into());
        args.push(format!("{:.3}", clip.duration.max(0.01)));
        args.push("-i".into());
        args.push(png_path.to_string_lossy().to_string());
        text_inputs.push(TextInput {
            idx: next_idx,
            clip: clip.clone(),
        });
        next_idx += 1;
    }

    let mut filters: Vec<String> = Vec::new();
    filters.push(format!(
        "[0:v]trim=duration={total:.3},setpts=PTS-STARTPTS,fps={}[base0]",
        fps_fmt(fps)
    ));

    let mut visual_chains: HashMap<String, VisualChainInfo> = HashMap::new();
    for input in inputs
        .iter()
        .filter(|i| matches!(i.clip.track, TrackId::Video | TrackId::Overlay))
    {
        let info = build_visual_chain(input.idx, &input.clip, &input.asset, width, height, fps);
        filters.push(info.chain.clone());
        visual_chains.insert(input.clip.id.clone(), info);
    }

    struct XfadeStep {
        kind: String,
        overlap: f64,
    }
    struct MainGroup {
        ids: Vec<String>,
        steps: Vec<XfadeStep>,
    }
    let mut main_clips: Vec<crate::model::Clip> = clips
        .iter()
        .filter(|c| c.track == TrackId::Video && visual_chains.contains_key(&c.id))
        .cloned()
        .collect();
    main_clips.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut groups: Vec<MainGroup> = Vec::new();
    let mut mi = 0usize;
    while mi < main_clips.len() {
        let mut group = MainGroup {
            ids: vec![main_clips[mi].id.clone()],
            steps: Vec::new(),
        };
        let mut cur = mi;
        while cur + 1 < main_clips.len() {
            let a = &main_clips[cur];
            let b = &main_clips[cur + 1];
            if let Some(kind) = a.xfade.as_deref() {
                if crate::effects::valid_xfade(kind) {
                    let overlap = a.start + a.duration - b.start;
                    if overlap >= 0.05
                        && overlap <= a.duration - 0.01
                        && overlap <= b.duration - 0.01
                    {
                        group.steps.push(XfadeStep {
                            kind: kind.to_string(),
                            overlap,
                        });
                        group.ids.push(b.id.clone());
                        cur += 1;
                        continue;
                    }
                }
            }
            break;
        }
        groups.push(group);
        mi = cur + 1;
    }

    let mut base_label = "base0".to_string();
    let mut stage_count = 0usize;

    for (gi, group) in groups.iter().enumerate() {
        let first = project
            .clip(&group.ids[0])
            .cloned()
            .unwrap_or_else(|| main_clips[0].clone());
        let next_base = format!("base{}", stage_count + 1);
        if group.ids.len() == 1 {
            let Some(info) = visual_chains.get(&group.ids[0]) else {
                continue;
            };
            let clip_start = first.start.max(0.0);
            let vlabel = format!("vt{gi}");
            filters.push(format!(
                "[{}]tpad=start_duration={clip_start:.3}:start_mode=add:color=black@0,setpts=PTS-STARTPTS[{vlabel}]",
                info.label
            ));
            filters.push(format!(
                "[{base_label}][{vlabel}]overlay=x='{}':y='{}':eof_action=pass[{next_base}]",
                info.x_expr, info.y_expr
            ));
        } else {
            let mut prev_label = String::new();
            let mut prefix_dur = 0.0_f64;
            for (j, cid) in group.ids.iter().enumerate() {
                let Some(clip) = project.clip(cid).cloned() else {
                    continue;
                };
                let Some(info) = visual_chains.get(cid) else {
                    continue;
                };
                let dur = clip.duration.max(0.01);
                let bg_label = format!("gbg{gi}_{j}");
                let g_label = format!("gg{gi}_{j}");
                filters.push(format!(
                    "color=c=black@0:s={width}x{height}:r={}:d={dur:.3}[{bg_label}]",
                    fps_fmt(fps)
                ));
                filters.push(format!(
                    "[{bg_label}][{}]overlay=x='{}':y='{}':shortest=1,format=rgba[{g_label}]",
                    info.label, info.x_expr, info.y_expr
                ));
                if j == 0 {
                    prev_label = g_label;
                    prefix_dur = dur;
                } else {
                    let step = &group.steps[j - 1];
                    let overlap = step.overlap.min((prefix_dur - 0.001).max(0.01)).max(0.01);
                    let offset = (prefix_dur - overlap).max(0.0);
                    let xf_label = format!("gx{gi}_{j}");
                    filters.push(format!(
                        "[{prev_label}][{g_label}]xfade=transition={}:duration={overlap:.3}:offset={offset:.3}[{xf_label}]",
                        step.kind
                    ));
                    prev_label = xf_label;
                    prefix_dur = offset + dur;
                }
            }
            let clip_start = first.start.max(0.0);
            let vlabel = format!("vg{gi}");
            filters.push(format!(
                "[{prev_label}]tpad=start_duration={clip_start:.3}:start_mode=add:color=black@0,setpts=PTS-STARTPTS[{vlabel}]"
            ));
            filters.push(format!(
                "[{base_label}][{vlabel}]overlay=0:0:eof_action=pass[{next_base}]"
            ));
        }
        base_label = next_base;
        stage_count += 1;
    }

    // Overlay track clips on top of the main video composition.
    let mut overlays: Vec<&InputRef> = inputs
        .iter()
        .filter(|i| i.clip.track == TrackId::Overlay)
        .collect();
    overlays.sort_by(|a, b| {
        a.clip
            .start
            .partial_cmp(&b.clip.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for input in overlays {
        let Some(info) = visual_chains.get(&input.clip.id) else {
            continue;
        };
        let start = input.clip.start.max(0.0);
        let vlabel = format!("vo{}", input.idx);
        filters.push(format!(
            "[{}]tpad=start_duration={start:.3}:start_mode=add:color=black@0,setpts=PTS-STARTPTS[{vlabel}]",
            info.label
        ));
        let next_base = format!("base{}", stage_count + 1);
        filters.push(format!(
            "[{base_label}][{vlabel}]overlay=x='{}':y='{}':eof_action=pass[{next_base}]",
            info.x_expr, info.y_expr
        ));
        base_label = next_base;
        stage_count += 1;
    }

    // Text and caption overlays (transparent PNG layers).
    for input in &text_inputs {
        let clip = &input.clip;
        let start = clip.start.max(0.0);
        let dur = clip.duration.max(0.01);
        let tlabel = format!("t{}", input.idx);
        filters.push(format!(
            "[{}:v]format=rgba,trim=duration={dur:.3},setpts=PTS-STARTPTS,tpad=start_duration={start:.3}:start_mode=add:color=black@0,setpts=PTS-STARTPTS[{tlabel}]",
            input.idx
        ));
        let next_base = format!("base{}", stage_count + 1);
        filters.push(format!(
            "[{base_label}][{tlabel}]overlay=0:0:eof_action=pass[{next_base}]"
        ));
        base_label = next_base;
        stage_count += 1;
    }

    let video_out = base_label;

    // Audio mix
    let mut audio_labels: Vec<String> = Vec::new();
    for input in &inputs {
        if !input.asset.has_audio {
            continue;
        }
        if !matches!(
            input.clip.track,
            TrackId::Video | TrackId::Overlay | TrackId::Audio
        ) {
            continue;
        }
        let clip = &input.clip;
        let vol = clip.volume.unwrap_or(1.0).clamp(0.0, 4.0);
        if vol <= 0.001 {
            continue;
        }
        let speed = clip.speed();
        let source_dur = clip.duration * speed;
        let delay_ms = (clip.start.max(0.0) * 1000.0).round() as u64;
        let alabel = format!("a{}", input.idx);
        let mut chain = format!(
            "[{}:a]atrim=duration={source_dur:.3},asetpts=PTS-STARTPTS",
            input.idx
        );
        let tempo = atempo_chain(speed);
        if !tempo.is_empty() {
            chain.push(',');
            chain.push_str(&tempo);
        }
        for fx in audio_fx_filters(clip) {
            chain.push(',');
            chain.push_str(&fx);
        }
        let fade_in = clip
            .fade_in
            .unwrap_or(0.0)
            .clamp(0.0, clip.duration.max(0.0));
        let fade_out = clip
            .fade_out
            .unwrap_or(0.0)
            .clamp(0.0, clip.duration.max(0.0));
        if fade_in > 0.01 {
            chain.push_str(&format!(",afade=t=in:st=0:d={fade_in:.3}"));
        }
        if fade_out > 0.01 {
            let st = (clip.duration - fade_out).max(0.0);
            chain.push_str(&format!(",afade=t=out:st={st:.3}:d={fade_out:.3}"));
        }
        if let Some(duck) = duck_volume_expr(project, clip, 0.0) {
            chain.push_str(&format!(
                ",adelay=delays={delay_ms}:all=1,volume='({duck})*{vol:.4}':eval=frame[{alabel}]"
            ));
        } else {
            chain.push_str(&format!(
                ",adelay=delays={delay_ms}:all=1,volume={vol:.4}[{alabel}]"
            ));
        }
        filters.push(chain);
        audio_labels.push(alabel);
    }

    if audio_labels.is_empty() {
        args.push("-f".into());
        args.push("lavfi".into());
        args.push("-i".into());
        args.push("anullsrc=r=48000:cl=stereo".into());
        let idx = next_idx;
        filters.push(format!("[{idx}:a]atrim=duration={total:.3}[aout]"));
    } else if audio_labels.len() == 1 {
        filters.push(format!(
            "[{}]apad=whole_dur={total:.3},atrim=duration={total:.3}[aout]",
            audio_labels[0]
        ));
    } else {
        let joined: String = audio_labels
            .iter()
            .map(|l| format!("[{l}]"))
            .collect::<Vec<_>>()
            .join("");
        filters.push(format!(
            "{joined}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,apad=whole_dur={total:.3},atrim=duration={total:.3}[aout]",
            audio_labels.len()
        ));
    }

    let filter_complex = filters.join(";");
    args.push("-filter_complex".into());
    args.push(filter_complex);
    args.push("-map".into());
    args.push(format!("[{video_out}]"));
    args.push("-map".into());
    args.push("[aout]".into());
    let hw = if options.hardware {
        detect_hardware_encoder()
    } else {
        None
    };
    if let Some(encoder) = hw {
        let bitrate =
            ((width as f64 * height as f64 * fps * settings.bits_per_pixel as f64).round() as u64)
                .max(600_000);
        args.push("-c:v".into());
        args.push(encoder.to_string());
        args.push("-b:v".into());
        args.push(bitrate.to_string());
        if encoder == "h264_nvenc" {
            args.push("-preset".into());
            args.push("p4".into());
        }
    } else {
        args.push("-c:v".into());
        args.push("libx264".into());
        args.push("-preset".into());
        args.push(settings.preset.into());
        args.push("-crf".into());
        args.push(settings.crf.to_string());
    }
    args.push("-pix_fmt".into());
    args.push("yuv420p".into());
    args.push("-r".into());
    args.push(fps_fmt(fps));
    args.push("-c:a".into());
    args.push("aac".into());
    args.push("-b:a".into());
    args.push("192k".into());
    args.push("-t".into());
    args.push(format!("{total:.3}"));
    args.push("-movflags".into());
    args.push("+faststart".into());

    let result = run_ffmpeg_progress(args, output, total, cancel, on_progress);
    cleanup();
    let _ = ffmpeg;
    result?;
    Ok(output.to_string())
}

fn run_ffmpeg_progress(
    mut args: Vec<String>,
    output: &str,
    total: f64,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let ffmpeg = find_binary("ffmpeg");
    args.push("-progress".into());
    args.push("pipe:1".into());
    args.push("-nostats".into());
    args.push("-stats_period".into());
    args.push("0.25".into());
    args.push(output.to_string());

    let mut child = Command::new(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Falha ao executar ffmpeg ({ffmpeg}): {e}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stderr_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut s);
        }
        s
    });

    let mut cancelled = false;
    if let Some(stdout) = stdout {
        let reader = BufReader::new(stdout);
        let mut last_reported = -1.0_f32;
        for line in reader.lines().map_while(Result::ok) {
            if let Some(flag) = cancel {
                if flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    let _ = child.kill();
                    break;
                }
            }
            if let Some(value) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = value.trim().parse::<i64>() {
                    let frac = ((us as f64 / 1_000_000.0) / total.max(0.01)).clamp(0.0, 1.0) as f32;
                    if frac - last_reported > 0.005 || frac >= 1.0 {
                        on_progress(frac);
                        last_reported = frac;
                    }
                }
            }
        }
    }

    if cancelled {
        let _ = child.wait();
        let _ = stderr_thread.join();
        return Err("Exportação cancelada.".into());
    }
    let status = child.wait();
    let stderr_text = stderr_thread.join().unwrap_or_default();
    let status = status.map_err(|e| format!("Erro ao aguardar o FFmpeg: {e}"))?;
    if !status.success() {
        return Err(format!(
            "FFmpeg falhou ao exportar:\n{}",
            stderr_text.trim()
        ));
    }
    on_progress(1.0);
    Ok(())
}

fn export_mp3(
    project: &Project,
    output: &str,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(f32),
) -> Result<String, String> {
    let total = project.total_duration();
    let mut clips: Vec<_> = project
        .clips
        .iter()
        .filter(|c| {
            c.duration > 0.01
                && c.start >= 0.0
                && matches!(c.track, TrackId::Audio | TrackId::Video | TrackId::Overlay)
                && project
                    .asset(&c.asset_id)
                    .map(|a| a.has_audio)
                    .unwrap_or(false)
        })
        .cloned()
        .collect();
    clips.sort_by(|a, b| {
        a.track.order().cmp(&b.track.order()).then(
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
    ];
    let mut filters = Vec::new();
    let mut labels = Vec::new();
    let mut idx = 0usize;
    for clip in &clips {
        let Some(asset) = project.asset(&clip.asset_id) else {
            continue;
        };
        if !Path::new(&asset.path).exists() {
            return Err(format!("Mídia não encontrada: {}", asset.path));
        }
        let vol = clip.volume.unwrap_or(1.0).clamp(0.0, 4.0);
        if vol <= 0.001 {
            continue;
        }
        let speed = clip.speed();
        let source_dur = clip.duration * speed;
        args.push("-ss".into());
        args.push(format!("{:.3}", clip.in_point.max(0.0)));
        args.push("-t".into());
        args.push(format!("{:.3}", source_dur));
        args.push("-i".into());
        args.push(asset.path.clone());
        let label = format!("a{idx}");
        let mut chain = format!("[{idx}:a]atrim=duration={source_dur:.3},asetpts=PTS-STARTPTS");
        let tempo = atempo_chain(speed);
        if !tempo.is_empty() {
            chain.push(',');
            chain.push_str(&tempo);
        }
        for fx in audio_fx_filters(clip) {
            chain.push(',');
            chain.push_str(&fx);
        }
        let delay_ms = (clip.start.max(0.0) * 1000.0).round() as u64;
        if let Some(duck) = duck_volume_expr(project, clip, 0.0) {
            chain.push_str(&format!(
                ",adelay=delays={delay_ms}:all=1,volume='({duck})*{vol:.4}':eval=frame[{label}]"
            ));
        } else {
            chain.push_str(&format!(
                ",adelay=delays={delay_ms}:all=1,volume={vol:.4}[{label}]"
            ));
        }
        filters.push(chain);
        labels.push(label);
        idx += 1;
    }
    if labels.is_empty() {
        return Err("Nenhum clipe com áudio para exportar em MP3.".into());
    }
    if labels.len() == 1 {
        filters.push(format!(
            "[{}]apad=whole_dur={total:.3},atrim=duration={total:.3}[aout]",
            labels[0]
        ));
    } else {
        let joined: String = labels.iter().map(|l| format!("[{l}]")).collect();
        filters.push(format!(
            "{joined}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,apad=whole_dur={total:.3},atrim=duration={total:.3}[aout]",
            labels.len()
        ));
    }
    args.push("-filter_complex".into());
    args.push(filters.join(";"));
    args.push("-map".into());
    args.push("[aout]".into());
    args.push("-vn".into());
    args.push("-c:a".into());
    args.push("libmp3lame".into());
    args.push("-q:a".into());
    args.push("2".into());
    args.push("-t".into());
    args.push(format!("{total:.3}"));
    run_ffmpeg_progress(args, output, total, cancel, on_progress)?;
    Ok(output.to_string())
}

fn export_gif(
    project: &Project,
    output: &str,
    options: ExportOptions,
    cancel: Option<&AtomicBool>,
    on_progress: &mut dyn FnMut(f32),
) -> Result<String, String> {
    let temp_dir =
        std::env::temp_dir().join(format!("openreel-gif-{}-{}", std::process::id(), uid()));
    std::fs::create_dir_all(&temp_dir)
        .map_err(|e| format!("Não foi possível criar pasta temporária: {e}"))?;
    let temp_mp4 = temp_dir.join("source.mp4");
    let temp_opts = ExportOptions {
        format: ExportFormat::Mp4,
        hardware: false,
        quality: ExportQuality::Smaller,
        ..options
    };
    let res = export_project(
        project,
        &temp_mp4.to_string_lossy(),
        temp_opts,
        cancel,
        &mut |p| on_progress(p * 0.72),
    );
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(e);
    }
    if let Some(flag) = cancel {
        if flag.load(Ordering::Relaxed) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err("Exportação cancelada.".into());
        }
    }
    let total = project.total_duration();
    let vf = "fps=15,scale=480:-2:force_original_aspect_ratio=decrease:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse";
    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        temp_mp4.to_string_lossy().to_string(),
        "-vf".into(),
        vf.into(),
        "-loop".into(),
        "0".into(),
    ];
    let res = run_ffmpeg_progress(args, output, total, cancel, &mut |p| {
        on_progress(0.72 + p * 0.28)
    });
    let _ = std::fs::remove_dir_all(&temp_dir);
    res?;
    Ok(output.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_settings_scale_to_short_side() {
        let project = Project::default(); // 1920x1080
        let settings = encode_settings(
            &project,
            ExportOptions {
                resolution: Resolution::P720,
                frame_rate: Some(24),
                quality: ExportQuality::Recommended,
                format: ExportFormat::Mp4,
                hardware: false,
            },
        );
        assert_eq!(settings.width, 1280);
        assert_eq!(settings.height, 720);
        assert_eq!(settings.frame_rate, 24.0);
        assert!(estimated_size(&settings, 10.0) > 0.0);
    }

    #[test]
    fn atempo_chains_extremes() {
        assert_eq!(atempo_chain(1.0), "");
        assert_eq!(atempo_chain(0.25), "atempo=0.5,atempo=0.5");
        assert_eq!(atempo_chain(4.0), "atempo=2,atempo=2");
    }

    #[test]
    fn exports_timeline_with_speed_overlay_and_captions() {
        let ffmpeg = find_binary("ffmpeg");
        if Command::new(&ffmpeg).arg("-version").output().is_err() {
            return; // FFmpeg not installed in this environment.
        }
        let dir = std::env::temp_dir().join(format!("openreel-export-test-{}", std::process::id()));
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
                "testsrc=size=320x180:rate=30:duration=4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=4",
                "-shortest",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-t",
                "4",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let png = dir.join("overlay.png");
        let status = Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x64:d=1",
                "-frames:v",
                "1",
            ])
            .arg(&png)
            .status()
            .unwrap();
        assert!(status.success());

        let video = crate::model::MediaAsset {
            id: "a1".into(),
            name: "src.mp4".into(),
            path: src.to_string_lossy().to_string(),
            kind: MediaKind::Video,
            duration: 4.0,
            width: 320,
            height: 180,
            has_audio: true,
        };
        let image = crate::model::MediaAsset {
            id: "a2".into(),
            name: "overlay.png".into(),
            path: png.to_string_lossy().to_string(),
            kind: MediaKind::Image,
            duration: 0.0,
            width: 64,
            height: 64,
            has_audio: false,
        };
        let project = Project {
            name: "Teste".into(),
            width: 640,
            height: 360,
            fps: 30.0,
            assets: vec![video, image],
            auto_duck: Some(true),
            clips: vec![
                crate::model::Clip {
                    id: "c1".into(),
                    asset_id: "a1".into(),
                    track: TrackId::Video,
                    start: 0.0,
                    duration: 1.5,
                    in_point: 0.5,
                    volume: Some(0.8),
                    text: None,
                    color: None,
                    font_size: None,
                    x: None,
                    y: None,
                    speed: Some(2.0),
                    fade_in: Some(0.2),
                    fade_out: Some(0.2),
                    bold: None,
                    background: None,
                    fit: Some("cover".into()),
                    brightness: Some(0.05),
                    contrast: Some(1.1),
                    saturation: Some(1.2),
                    temperature: Some(0.2),
                    video_fade_in: Some(0.15),
                    video_fade_out: Some(0.15),
                    audio_preset: Some("vocal".into()),
                    transition: Some("zoom_in".into()),
                    transition_duration: Some(0.25),
                    xfade: Some("wipeleft".into()),
                    ..Default::default()
                },
                crate::model::Clip {
                    id: "c2".into(),
                    asset_id: "a2".into(),
                    track: TrackId::Overlay,
                    start: 0.3,
                    duration: 0.5,
                    in_point: 0.0,
                    volume: None,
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
                    fit: Some("cover".into()),
                    scale: Some(0.5),
                    pos_x: Some(0.25),
                    pos_y: Some(0.35),
                    rotation: Some(12.0),
                    opacity: Some(0.8),
                    mask: Some("circle".into()),
                    chroma_key: Some("#0000ff".into()),
                    chroma_similarity: Some(0.1),
                    chroma_blend: Some(0.05),
                    transition: Some("slide_left".into()),
                    transition_duration: Some(0.2),
                    keyframes: vec![
                        crate::model::Keyframe {
                            t: 0.0,
                            scale: 0.5,
                            pos_x: 0.25,
                            pos_y: 0.35,
                            rotation: 12.0,
                            opacity: 0.8,
                        },
                        crate::model::Keyframe {
                            t: 0.5,
                            scale: 0.8,
                            pos_x: 0.6,
                            pos_y: 0.6,
                            rotation: 0.0,
                            opacity: 1.0,
                        },
                    ],
                    ..Default::default()
                },
                crate::model::Clip {
                    id: "c4".into(),
                    asset_id: "a1".into(),
                    track: TrackId::Video,
                    start: 1.2,
                    duration: 1.0,
                    in_point: 1.5,
                    volume: Some(0.5),
                    speed: Some(1.0),
                    ..Default::default()
                },
                crate::model::Clip {
                    id: "c5".into(),
                    asset_id: "a1".into(),
                    track: TrackId::Audio,
                    start: 0.0,
                    duration: 2.0,
                    in_point: 0.0,
                    volume: Some(0.4),
                    speed: Some(1.0),
                    ..Default::default()
                },
                crate::model::Clip {
                    id: "c3".into(),
                    asset_id: String::new(),
                    track: TrackId::Caption,
                    start: 0.2,
                    duration: 1.0,
                    in_point: 0.0,
                    volume: None,
                    text: Some("Olá legenda".into()),
                    color: Some("#ffffff".into()),
                    font_size: Some(36.0),
                    x: Some(0.5),
                    y: Some(0.86),
                    speed: None,
                    fade_in: None,
                    fade_out: None,
                    bold: Some(true),
                    background: Some(true),
                    ..Default::default()
                },
            ],
        };

        let out = dir.join("out.mp4");
        let mut progress: Vec<f32> = Vec::new();
        let result = export_project(
            &project,
            &out.to_string_lossy(),
            ExportOptions {
                resolution: Resolution::P720,
                frame_rate: Some(24),
                quality: ExportQuality::Smaller,
                format: ExportFormat::Mp4,
                hardware: false,
            },
            None,
            &mut |p| progress.push(p),
        );
        assert!(result.is_ok(), "export failed: {:?}", result.err());
        assert!(out.exists());
        assert!(progress.last().copied().unwrap_or(0.0) >= 0.999);

        let probe = Command::new(find_binary("ffprobe"))
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height:format=duration",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout).to_string();
        assert!(text.contains("width=1280"), "probe: {text}");
        assert!(text.contains("height=720"), "probe: {text}");
        let duration: f64 = text
            .lines()
            .find_map(|l| l.strip_prefix("duration="))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0.0);
        assert!((duration - 2.2).abs() < 0.3, "duration: {duration}");

        // Audio-only MP3
        let mp3 = dir.join("out.mp3");
        let mp3_result = export_project(
            &project,
            &mp3.to_string_lossy(),
            ExportOptions {
                format: ExportFormat::Mp3,
                ..Default::default()
            },
            None,
            &mut |_| {},
        );
        assert!(mp3_result.is_ok(), "mp3 failed: {:?}", mp3_result.err());
        assert!(std::fs::metadata(&mp3)
            .map(|m| m.len() > 500)
            .unwrap_or(false));

        // Animated GIF
        let gif = dir.join("out.gif");
        let gif_result = export_project(
            &project,
            &gif.to_string_lossy(),
            ExportOptions {
                format: ExportFormat::Gif,
                resolution: Resolution::Source,
                frame_rate: Some(15),
                quality: ExportQuality::Smaller,
                hardware: false,
            },
            None,
            &mut |_| {},
        );
        assert!(gif_result.is_ok(), "gif failed: {:?}", gif_result.err());
        assert!(std::fs::metadata(&gif)
            .map(|m| m.len() > 500)
            .unwrap_or(false));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
