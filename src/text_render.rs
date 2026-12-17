//! Renders text and caption clips to transparent PNG overlays using
//! system fonts, so exports don't depend on FFmpeg's optional drawtext
//! filter (missing from many FFmpeg builds).

use crate::model::{Clip, Project};
use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use std::path::{Path, PathBuf};

fn font_candidates(bold: bool) -> &'static [&'static str] {
    if bold {
        &[
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/System/Library/Fonts/Supplemental/Arial Black.ttf",
            "/Library/Fonts/Arial Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
        ]
    } else {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/Library/Fonts/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ]
    }
}

pub fn find_font_path(bold: bool) -> Option<PathBuf> {
    for c in font_candidates(bold) {
        if Path::new(c).exists() {
            return Some(PathBuf::from(c));
        }
    }
    for c in [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ] {
        if Path::new(c).exists() {
            return Some(PathBuf::from(c));
        }
    }
    None
}

fn parse_hex(s: &str) -> [u8; 3] {
    let s = s.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return [r, g, b];
        }
    }
    [255, 255, 255]
}

fn blend_pixel(img: &mut image::RgbaImage, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
    let (w, h) = img.dimensions();
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let px = img.get_pixel_mut(x as u32, y as u32);
    let dst_a = px.0[3] as f32 / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    let sr = rgb[0] as f32 / 255.0;
    let sg = rgb[1] as f32 / 255.0;
    let sb = rgb[2] as f32 / 255.0;
    let dr = px.0[0] as f32 / 255.0;
    let dg = px.0[1] as f32 / 255.0;
    let db = px.0[2] as f32 / 255.0;
    let out_r = (sr * a + dr * dst_a * (1.0 - a)) / out_a;
    let out_g = (sg * a + dg * dst_a * (1.0 - a)) / out_a;
    let out_b = (sb * a + db * dst_a * (1.0 - a)) / out_a;
    *px = image::Rgba([
        (out_r * 255.0).round().clamp(0.0, 255.0) as u8,
        (out_g * 255.0).round().clamp(0.0, 255.0) as u8,
        (out_b * 255.0).round().clamp(0.0, 255.0) as u8,
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]);
}

fn wrap_text(font: &FontVec, scale: PxScale, text: &str, max_width: f32) -> Vec<String> {
    let scaled = font.as_scaled(scale);
    let mut lines = Vec::new();
    for raw_line in text.replace("\r\n", "\n").split('\n') {
        if raw_line.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0.0_f32;
        for word in raw_line.split_whitespace() {
            let word_w: f32 = word
                .chars()
                .map(|ch| scaled.h_advance(font.glyph_id(ch)))
                .sum();
            let space_w = scaled.h_advance(font.glyph_id(' '));
            let extra = if current.is_empty() {
                word_w
            } else {
                space_w + word_w
            };
            if !current.is_empty() && current_w + extra > max_width {
                lines.push(std::mem::take(&mut current));
                current_w = 0.0;
            }
            if !current.is_empty() {
                current.push(' ');
                current_w += space_w;
            }
            current.push_str(word);
            current_w += word_w;
        }
        if !current.is_empty() || raw_line.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(text.to_string());
    }
    lines
}

/// Render a text/caption clip to a transparent RGBA PNG of size `width x height`.
pub fn render_text_png(
    clip: &Clip,
    project: &Project,
    width: u32,
    height: u32,
    output: &Path,
) -> Result<(), String> {
    let text = clip.text.clone().unwrap_or_default();
    let mut img = image::RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 0]));

    if text.trim().is_empty() {
        img.save(output)
            .map_err(|e| format!("Falha ao salvar texto: {e}"))?;
        return Ok(());
    }

    let bold = clip.bold.unwrap_or(false);
    let is_caption = clip.track == crate::model::TrackId::Caption;
    let default_size = if is_caption {
        project.height as f64 * 0.045
    } else {
        project.height as f64 * 0.07
    };
    let logical_font = clip.font_size.unwrap_or(default_size).max(8.0);
    let scale_factor = height as f64 / project.height.max(1) as f64;
    let font_px = (logical_font * scale_factor).max(6.0) as f32;
    let px_scale = PxScale::from(font_px);

    let font_path = find_font_path(bold)
        .ok_or_else(|| "Nenhuma fonte do sistema encontrada para renderizar textos".to_string())?;
    let font_data = std::fs::read(&font_path)
        .map_err(|e| format!("Não foi possível ler a fonte {}: {e}", font_path.display()))?;
    let font = FontVec::try_from_vec(font_data)
        .map_err(|e| format!("Fonte inválida {}: {e}", font_path.display()))?;

    let scaled = font.as_scaled(px_scale);
    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let line_gap = scaled.line_gap().max(font_px * 0.08);
    let line_height = (ascent - descent + line_gap).max(font_px);

    let max_width = width as f32 * 0.9;
    let lines = wrap_text(&font, px_scale, &text, max_width);
    let space_adv = scaled.h_advance(font.glyph_id(' '));
    let line_widths: Vec<f32> = lines
        .iter()
        .map(|line| {
            line.chars()
                .map(|ch| scaled.h_advance(font.glyph_id(ch)))
                .sum::<f32>()
                + line.chars().count().saturating_sub(1) as f32 * 0.0
        })
        .collect();
    let _ = space_adv;
    let block_w = line_widths.iter().cloned().fold(0.0_f32, f32::max);
    let block_h = lines.len() as f32 * line_height;

    let cx = (clip.x.unwrap_or(0.5) as f32) * width as f32;
    let default_y = if is_caption { 0.86 } else { 0.82 };
    let cy = (clip.y.unwrap_or(default_y) as f32) * height as f32;
    let block_left = cx - block_w / 2.0;
    let block_top = cy - block_h / 2.0;

    let default_y_bg = is_caption;
    if clip.background.unwrap_or(default_y_bg) {
        let pad = (font_px * 0.25).min(width as f32 * 0.06).max(2.0);
        let bg_left = (block_left - pad).floor().max(0.0) as i32;
        let bg_top = (block_top - pad * 0.55).floor().max(0.0) as i32;
        let bg_right = (block_left + block_w + pad).ceil().min(width as f32) as i32;
        let bg_bottom = (block_top + block_h + pad * 0.55).ceil().min(height as f32) as i32;
        let bg_alpha = if is_caption { 0.62 } else { 0.58 };
        for y in bg_top..bg_bottom {
            for x in bg_left..bg_right {
                blend_pixel(&mut img, x, y, [0, 0, 0], bg_alpha);
            }
        }
    }

    let rgb = parse_hex(clip.color.as_deref().unwrap_or("#ffffff"));

    for (line_idx, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let line_w = line_widths[line_idx];
        let line_left = cx - line_w / 2.0;
        let baseline = block_top + line_idx as f32 * line_height + ascent;
        let mut pen_x = line_left;
        for ch in line.chars() {
            let glyph_id = font.glyph_id(ch);
            let advance = scaled.h_advance(glyph_id);
            let glyph = glyph_id.with_scale_and_position(px_scale, point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if bold {
                        blend_pixel(&mut img, px, py, rgb, coverage);
                        blend_pixel(&mut img, px + 1, py, rgb, coverage * 0.85);
                    } else {
                        blend_pixel(&mut img, px, py, rgb, coverage);
                    }
                });
            }
            pen_x += advance;
        }
    }

    img.save(output)
        .map_err(|e| format!("Falha ao salvar texto: {e}"))?;
    Ok(())
}
