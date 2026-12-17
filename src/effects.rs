//! Shared FFmpeg filter helpers used by both preview and export so the
//! preview matches the rendered MP4 (color adjustments, fades, fit).
use crate::model::Clip;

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
