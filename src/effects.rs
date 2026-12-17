//! Shared FFmpeg filter helpers used by both preview and export so the
//! preview matches the rendered MP4 (color adjustments, fades, fit).
use crate::model::Clip;

pub fn atempo_chain(speed: f64) -> String {
    if (speed - 1.0).abs() < 1e-4 {
        return String::new();
    }
    let mut s = speed.clamp(0.1, 10.0);
    let mut parts: Vec<String> = Vec::new();
    while s < 0.5 - 1e-9 {
        parts.push("atempo=0.5".into());
        s /= 0.5;
    }
    while s > 2.0 + 1e-9 {
        parts.push("atempo=2".into());
        s /= 2.0;
    }
    if (s - 1.0).abs() > 1e-4 {
        parts.push(format!("atempo={s}"));
    }
    parts.join(",")
}

pub fn color_filters(clip: &Clip) -> Vec<String> {
    let (brightness, contrast, saturation, temperature) = clip.color_params();
    let mut filters = Vec::new();
    if brightness.abs() > 0.001
        || (contrast - 1.0).abs() > 0.001
        || (saturation - 1.0).abs() > 0.001
    {
        filters.push(format!(
            "eq=brightness={brightness:.3}:contrast={contrast:.3}:saturation={saturation:.3}"
        ));
    }
    if temperature.abs() > 0.001 {
        let warm = temperature * 0.25;
        let mid = temperature * 0.12;
        filters.push(format!(
            "colorbalance=rs={warm:.3}:bs={:.3}:rm={mid:.3}:bm={:.3}",
            -warm, -mid
        ));
    }
    filters
}

pub fn video_fade_filters(clip: &Clip, alpha: bool) -> Vec<String> {
    let mut filters = Vec::new();
    let dur = clip.duration.max(0.01);
    let fade_in = clip.video_fade_in.unwrap_or(0.0).clamp(0.0, dur);
    let fade_out = clip.video_fade_out.unwrap_or(0.0).clamp(0.0, dur);
    let alpha_opt = if alpha { ":alpha=1" } else { "" };
    if fade_in > 0.01 {
        filters.push(format!("fade=t=in:st=0:d={fade_in:.3}{alpha_opt}"));
    }
    if fade_out > 0.01 {
        let st = (dur - fade_out).max(0.0);
        filters.push(format!("fade=t=out:st={st:.3}:d={fade_out:.3}{alpha_opt}"));
    }
    filters
}

/// Fade multiplier (0..1) at a local clip time, used by the preview.
pub fn fade_factor(clip: &Clip, local_time: f64) -> f64 {
    let dur = clip.duration.max(0.01);
    let mut factor = 1.0_f64;
    let fade_in = clip.video_fade_in.unwrap_or(0.0).clamp(0.0, dur);
    let fade_out = clip.video_fade_out.unwrap_or(0.0).clamp(0.0, dur);
    if fade_in > 0.001 && local_time < fade_in {
        factor = factor.min((local_time / fade_in).clamp(0.0, 1.0));
    }
    if fade_out > 0.001 {
        let st = dur - fade_out;
        if local_time > st {
            factor = factor.min(((dur - local_time) / fade_out).clamp(0.0, 1.0));
        }
    }
    factor.max(0.0)
}

/// Available creative transitions (applied on clip entry and exit).
pub const TRANSITIONS: [(&str, &str); 9] = [
    ("none", "Nenhuma"),
    ("fade", "Fade preto"),
    ("fade_white", "Fade branco"),
    ("slide_left", "Deslizar ←"),
    ("slide_right", "Deslizar →"),
    ("slide_up", "Deslizar ↑"),
    ("slide_down", "Deslizar ↓"),
    ("zoom_in", "Zoom in"),
    ("zoom_out", "Zoom out"),
];

/// Audio/voice presets built from FFmpeg filters.
pub const AUDIO_PRESETS: [(&str, &str, &str); 7] = [
    ("none", "Original", ""),
    (
        "vocal",
        "Voz nítida",
        "highpass=f=90,acompressor=threshold=0.08:ratio=3:attack=5:release=120,equalizer=f=2800:t=q:w=1.2:g=3",
    ),
    ("bass", "Grave", "bass=g=6:f=110"),
    ("treble", "Agudo", "treble=g=5:f=6000"),
    (
        "radio",
        "Rádio",
        "highpass=f=350,lowpass=f=3200,acompressor=threshold=0.06:ratio=4:attack=3:release=80",
    ),
    ("echo", "Eco", "aecho=0.8:0.9:60:0.25"),
    ("denoise", "Reduzir ruído", "afftdn=nr=12:nf=-30"),
];

pub fn audio_fx_filters(clip: &Clip) -> Vec<String> {
    if clip.track != crate::model::TrackId::Audio
        && clip.track != crate::model::TrackId::Video
        && clip.track != crate::model::TrackId::Overlay
    {
        return Vec::new();
    }
    let Some(id) = clip.audio_preset.as_deref() else {
        return Vec::new();
    };
    AUDIO_PRESETS
        .iter()
        .find(|(pid, _, _)| *pid == id && !id.is_empty())
        .map(|(_, _, filters)| {
            filters
                .split(',')
                .filter(|f| !f.trim().is_empty())
                .map(|f| f.trim().to_string())
                .collect()
        })
        .unwrap_or_default()
}

pub fn chroma_filter(clip: &Clip) -> Option<String> {
    if !clip.chroma_enabled() {
        return None;
    }
    let raw = clip.chroma_key.as_deref().unwrap_or("#00ff00").trim();
    let hex = raw.trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    Some(format!(
        "colorkey=0x{}:{:.3}:{:.3}",
        hex,
        clip.chroma_similarity(),
        clip.chroma_blend()
    ))
}

/// Preview transition: returns (dx, dy as fractions of stage, scale multiplier, alpha).
pub fn transition_transform(clip: &Clip, local_time: f64) -> (f64, f64, f64, f64) {
    let kind = clip.transition_kind();
    if kind == "none" || kind.is_empty() {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let d = clip.transition_duration().max(0.001);
    let dur = clip.duration.max(0.01);
    let entry = (local_time / d).clamp(0.0, 1.0);
    let exit = ((dur - local_time) / d).clamp(0.0, 1.0);
    match kind {
        "fade" | "fade_white" => (0.0, 0.0, 1.0, entry.min(exit)),
        "slide_left" => {
            let dx = if local_time < d {
                1.0 - entry
            } else if local_time > dur - d {
                -(1.0 - exit)
            } else {
                0.0
            };
            (dx, 0.0, 1.0, 1.0)
        }
        "slide_right" => {
            let dx = if local_time < d {
                -1.0 + entry
            } else if local_time > dur - d {
                1.0 - exit
            } else {
                0.0
            };
            (dx, 0.0, 1.0, 1.0)
        }
        "slide_up" => {
            let dy = if local_time < d {
                1.0 - entry
            } else if local_time > dur - d {
                -(1.0 - exit)
            } else {
                0.0
            };
            (0.0, dy, 1.0, 1.0)
        }
        "slide_down" => {
            let dy = if local_time < d {
                -1.0 + entry
            } else if local_time > dur - d {
                1.0 - exit
            } else {
                0.0
            };
            (0.0, dy, 1.0, 1.0)
        }
        "zoom_in" => {
            let scale = if local_time < d {
                0.65 + 0.35 * entry
            } else if local_time > dur - d {
                1.0 + 0.35 * (1.0 - exit)
            } else {
                1.0
            };
            (0.0, 0.0, scale, 1.0)
        }
        "zoom_out" => {
            let scale = if local_time < d {
                1.35 - 0.35 * entry
            } else if local_time > dur - d {
                0.65 + 0.35 * exit
            } else {
                1.0
            };
            (0.0, 0.0, scale, 1.0)
        }
        _ => (0.0, 0.0, 1.0, 1.0),
    }
}

/// FFmpeg expression for transition effects using a time variable (`t` for
/// scale/overlay/rotate, `T` for geq). Returns (dx, dy, scale_mul, alpha).
pub fn transition_exprs(
    clip: &Clip,
    var: &str,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let kind = clip.transition_kind();
    if kind == "none" || kind.is_empty() {
        return (None, None, None, None);
    }
    let d = clip.transition_duration().max(0.001);
    let dur = clip.duration.max(0.01);
    let entry = format!("min(1,{var}/{d:.4})");
    let exit = format!("min(1,({dur:.4}-{var})/{d:.4})");
    match kind {
        "fade" | "fade_white" => {
            let alpha = format!("max(0,min({entry},{exit}))");
            (None, None, None, Some(alpha))
        }
        "slide_left" => {
            let dx = format!(
                "if(lt({var},{d:.4}),1-{var}/{d:.4},if(gt({var},{dur:.4}-{d:.4}),-1+({dur:.4}-{var})/{d:.4},0))"
            );
            (Some(dx), None, None, None)
        }
        "slide_right" => {
            let dx = format!(
                "if(lt({var},{d:.4}),-1+{var}/{d:.4},if(gt({var},{dur:.4}-{d:.4}),1-({dur:.4}-{var})/{d:.4},0))"
            );
            (Some(dx), None, None, None)
        }
        "slide_up" => {
            let dy = format!(
                "if(lt({var},{d:.4}),1-{var}/{d:.4},if(gt({var},{dur:.4}-{d:.4}),-1+({dur:.4}-{var})/{d:.4},0))"
            );
            (None, Some(dy), None, None)
        }
        "slide_down" => {
            let dy = format!(
                "if(lt({var},{d:.4}),-1+{var}/{d:.4},if(gt({var},{dur:.4}-{d:.4}),1-({dur:.4}-{var})/{d:.4},0))"
            );
            (None, Some(dy), None, None)
        }
        "zoom_in" => {
            let scale = format!(
                "if(lt({var},{d:.4}),0.65+0.35*min(1,{var}/{d:.4}),if(gt({var},{dur:.4}-{d:.4}),1+0.35*(1-min(1,({dur:.4}-{var})/{d:.4})),1))"
            );
            (None, None, Some(scale), None)
        }
        "zoom_out" => {
            let scale = format!(
                "if(lt({var},{d:.4}),1.35-0.35*min(1,{var}/{d:.4}),if(gt({var},{dur:.4}-{d:.4}),0.65+0.35*min(1,({dur:.4}-{var})/{d:.4}),1))"
            );
            (None, None, Some(scale), None)
        }
        _ => (None, None, None, None),
    }
}

/// Piecewise-linear FFmpeg expression over keyframes, or `None` when empty.
pub fn keyframe_expr(
    keyframes: &[crate::model::Keyframe],
    get: impl Fn(&crate::model::Keyframe) -> f64,
    var: &str,
) -> Option<String> {
    if keyframes.is_empty() {
        return None;
    }
    let mut kfs = keyframes.to_vec();
    kfs.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    if kfs.len() == 1 {
        return Some(format!("{:.6}", get(&kfs[0])));
    }
    let n = kfs.len();
    let mut expr = format!("{:.6}", get(&kfs[n - 1]));
    for i in (0..n - 1).rev() {
        let a = &kfs[i];
        let b = &kfs[i + 1];
        let va = get(a);
        let vb = get(b);
        let span = (b.t - a.t).max(1e-4);
        let lerp = format!("({va:.6}+({vb:.6}-{va:.6})*(({var}-{:.4})/{span:.4}))", a.t);
        expr = format!("if(lt({var},{:.4}),{lerp},{expr})", b.t);
    }
    let v0 = get(&kfs[0]);
    Some(format!("if(lt({var},{:.4}),{v0:.6},{expr})", kfs[0].t))
}

/// Shape masks available for visual clips.
pub const MASKS: [(&str, &str); 5] = [
    ("none", "Nenhuma"),
    ("circle", "Círculo"),
    ("oval", "Oval"),
    ("rounded", "Arredondado"),
    ("diamond", "Diamante"),
];

/// FFmpeg `geq` alpha mask for the selected shape (normalized to canvas W/H).
pub fn mask_filter(clip: &Clip) -> Option<String> {
    let kind = clip.mask.as_deref().unwrap_or("none");
    let expr = match kind {
        "circle" => "if(lte(pow(X-W/2,2)+pow(Y-H/2,2),pow(min(W,H)/2,2)),1,0)".to_string(),
        "oval" => "if(lte(pow((X-W/2)/(W/2),2)+pow((Y-H/2)/(H/2),2),1),1,0)".to_string(),
        "rounded" => {
            let r = "(min(W,H)*0.18)";
            format!(
                "if(lte(pow(max(abs(X-W/2)-(W/2-{r}),0),2)+pow(max(abs(Y-H/2)-(H/2-{r}),0),2),pow({r},2)),1,0)"
            )
        }
        "diamond" => "if(lte(abs(X-W/2)/(W/2)+abs(Y-H/2)/(H/2),1),1,0)".to_string(),
        _ => return None,
    };
    Some(format!(
        "geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*({expr})'"
    ))
}

/// Cross-clip xfade transitions between adjacent clips on the main video track.
pub const XFADE_TRANSITIONS: [(&str, &str); 18] = [
    ("fade", "Fade"),
    ("dissolve", "Dissolver"),
    ("fadeblack", "Fade preto"),
    ("fadewhite", "Fade branco"),
    ("wipeleft", "Wipe ←"),
    ("wiperight", "Wipe →"),
    ("wipeup", "Wipe ↑"),
    ("wipedown", "Wipe ↓"),
    ("slideleft", "Slide ←"),
    ("slideright", "Slide →"),
    ("slideup", "Slide ↑"),
    ("slidedown", "Slide ↓"),
    ("circleopen", "Círculo abrindo"),
    ("circleclose", "Círculo fechando"),
    ("radial", "Radial"),
    ("pixelize", "Pixelizar"),
    ("smoothleft", "Suave ←"),
    ("hblur", "Desfoque"),
];

fn is_xfade_kind(kind: &str) -> bool {
    XFADE_TRANSITIONS.iter().any(|(id, _)| *id == kind)
}

pub fn valid_xfade(kind: &str) -> bool {
    is_xfade_kind(kind)
}

/// Volume expression (0.35 while any video/overlay clip with sound is active).
/// `time_shift` maps expression time to timeline time (0 for exports; start
/// time for preview playback).
pub fn duck_volume_expr(
    project: &crate::model::Project,
    clip: &Clip,
    time_shift: f64,
) -> Option<String> {
    if project.auto_duck != Some(true) || clip.track != crate::model::TrackId::Audio {
        return None;
    }
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for c in &project.clips {
        if !matches!(
            c.track,
            crate::model::TrackId::Video | crate::model::TrackId::Overlay
        ) {
            continue;
        }
        if c.volume.unwrap_or(1.0) <= 0.001 {
            continue;
        }
        if project
            .asset(&c.asset_id)
            .map(|a| a.has_audio)
            .unwrap_or(false)
        {
            intervals.push((c.start, c.start + c.duration));
        }
    }
    if intervals.is_empty() {
        return None;
    }
    intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in intervals {
        if let Some(last) = merged.last_mut() {
            if a <= last.1 + 0.02 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        merged.push((a, b));
    }
    let terms: Vec<String> = merged
        .iter()
        .filter_map(|(a, b)| {
            let sa = (a - time_shift).max(0.0);
            let sb = b - time_shift;
            if sb <= 0.0 {
                None
            } else {
                Some(format!("between(t,{sa:.3},{sb:.3})"))
            }
        })
        .collect();
    if terms.is_empty() {
        return None;
    }
    Some(format!("if(gt({},0),0.35,1.0)", terms.join("+")))
}
