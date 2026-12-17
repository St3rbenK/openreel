use crate::app_paths;
use crate::autocaption;
use crate::captions::{CaptionPosition, CAPTION_COLORS};
use crate::export::{
    detect_hardware_encoder, encode_settings, estimated_size, export_project, ExportFormat,
    ExportOptions, ExportQuality, Resolution, FRAME_RATES,
};
use crate::media::{
    binary_available, find_binary, probe_media, spawn_preview_worker, thumbnail_frame,
    waveform_peaks, SharedFrameRef, PEAKS_PER_SECOND, THUMB_H, THUMB_W,
};
use crate::model::*;
use crate::project_io;
use crate::update;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, FontFamily, FontId, Layout,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

// OpenReel dark palette: deep blue-zinc surfaces with an indigo/cyan accent.
const COL_BG: Color32 = Color32::from_rgb(8, 9, 13);
const COL_PANEL: Color32 = Color32::from_rgb(15, 17, 24);
const COL_PANEL_2: Color32 = Color32::from_rgb(22, 25, 36);
const COL_PANEL_3: Color32 = Color32::from_rgb(11, 13, 19);
const COL_BORDER: Color32 = Color32::from_rgb(40, 45, 62);
const COL_MUTED: Color32 = Color32::from_rgb(150, 158, 176);
const COL_TEXT: Color32 = Color32::from_rgb(246, 247, 251);
const COL_ACCENT: Color32 = Color32::from_rgb(109, 106, 252);
const COL_ACCENT_SOFT: Color32 = Color32::from_rgb(42, 43, 106);
const COL_SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);
const COL_DANGER: Color32 = Color32::from_rgb(251, 113, 133);
const COL_WARN: Color32 = Color32::from_rgb(251, 191, 36);

const RULER_H: f32 = 26.0;
const LANE_H: f32 = 50.0;
const CLIP_H: f32 = 36.0;
const MIN_DURATION: f64 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BrowserTab {
    Media,
    Text,
    Captions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextPreset {
    Plain,
    Title,
    Label,
    Highlight,
    Neon,
}

impl TextPreset {
    const ALL: [Self; 5] = [
        Self::Plain,
        Self::Title,
        Self::Label,
        Self::Highlight,
        Self::Neon,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Playhead,
    Move,
    TrimLeft,
    TrimRight,
}

struct DragState {
    mode: Option<DragMode>,
    clip_id: Option<String>,
    before: Option<Project>,
    start_x: f32,
    orig_start: f64,
    orig_dur: f64,
    orig_in: f64,
    orig_speed: f64,
    max_source: f64,
    moved: bool,
    /// Other selected clips moved together with the dragged clip.
    moving: Vec<(String, f64)>,
}

impl Default for DragState {
    fn default() -> Self {
        Self {
            mode: None,
            clip_id: None,
            before: None,
            start_x: 0.0,
            orig_start: 0.0,
            orig_dur: 0.0,
            orig_in: 0.0,
            orig_speed: 1.0,
            max_source: 0.0,
            moved: false,
            moving: Vec::new(),
        }
    }
}

struct LayerPreview {
    shared: SharedFrameRef,
    stop: Arc<AtomicBool>,
    _handle: JoinHandle<()>,
    texture: Option<TextureHandle>,
    uploaded_version: u64,
    spawned_path: String,
    spawned_playing: bool,
    spawned_source: f64,
    spawned_pw: usize,
    spawned_ph: usize,
    spawned_kind: MediaKind,
    spawned_speed: f64,
    spawned_fit: bool,
    spawned_color: String,
}

enum ExportStatus {
    Working,
    Done,
    Error(String),
}

enum ExportMessage {
    Progress(f32),
    Done(Result<String, String>),
}

struct ExportModal {
    output: String,
    status: ExportStatus,
    progress: f32,
}

struct Toast {
    message: String,
    error: bool,
    since: Instant,
}

#[derive(Clone)]
struct ContextMenu {
    pos: Pos2,
    _clip_id: String,
}

struct PreviewDrag {
    clip_id: String,
    before: Project,
    orig_x: f64,
    orig_y: f64,
    start_mouse: Pos2,
    moved: bool,
}

enum UpdateDownloadMessage {
    Progress(f32),
    Done(Result<PathBuf, String>),
}

#[derive(Clone)]
enum ConfirmAction {
    New,
    Open,
    OpenPath(PathBuf),
    Quit,
}

pub struct OpenReelApp {
    startup_paths: Vec<PathBuf>,
    project: Project,
    past: Vec<Project>,
    future: Vec<Project>,
    current_time: f64,
    playing: bool,
    last_frame: Instant,
    selected: Option<String>,
    browser_tab: BrowserTab,
    pps: f32,
    snap_enabled: bool,
    snap_line: Option<f64>,
    drag: DragState,
    thumbnails: HashMap<String, Option<TextureHandle>>,
    waveforms: HashMap<String, Arc<Vec<f32>>>,
    waveform_tx: Sender<(String, Result<Vec<f32>, String>)>,
    waveform_rx: Receiver<(String, Result<Vec<f32>, String>)>,
    waveform_requested: HashSet<String>,
    pending_waveforms: usize,
    layers: HashMap<String, LayerPreview>,
    last_paused_spawn: Instant,
    export_options: ExportOptions,
    export_dialog_open: bool,
    export_rx: Option<Receiver<ExportMessage>>,
    export_cancel: Option<Arc<AtomicBool>>,
    export_modal: Option<ExportModal>,
    hw_encoder: Option<String>,
    toast: Option<Toast>,
    audio_children: HashMap<String, Child>,
    project_path: Option<PathBuf>,
    saved_project: Option<Project>,
    last_title: String,
    extra_selected: HashSet<String>,
    clipboard: Vec<Clip>,
    ripple_delete: bool,
    loop_playback: bool,
    context_menu: Option<ContextMenu>,
    context_menu_rect: Rect,
    preview_drag: Option<PreviewDrag>,
    last_edit: Option<(String, Instant)>,
    recent_projects: Vec<PathBuf>,
    show_recent: bool,
    pending_recovery: Option<Project>,
    confirm_action: Option<ConfirmAction>,
    allow_close: bool,
    last_autosave: Instant,
    update_checked: bool,
    update_checking: bool,
    update_rx: Option<Receiver<Result<update::ReleaseInfo, String>>>,
    update_info: Option<update::ReleaseInfo>,
    update_error: Option<String>,
    update_available: Option<update::ReleaseInfo>,
    show_update: bool,
    update_download_rx: Option<Receiver<UpdateDownloadMessage>>,
    update_download_progress: f32,
    update_downloading: bool,
    update_download_done: Option<Result<PathBuf, String>>,
    update_download_asset: Option<String>,
    ffmpeg_ok: bool,
    show_ffmpeg_help: bool,
    logo: TextureHandle,
    show_help: bool,
    auto_quality: autocaption::Quality,
    auto_language: autocaption::Language,
    autocaption_rx: Option<Receiver<autocaption::Event>>,
    autocaption_cancel: Option<Arc<AtomicBool>>,
    autocaption_status: String,
    autocaption_progress: f32,
    autocaption_busy: bool,
}

fn track_color(track: TrackId) -> Color32 {
    match track {
        TrackId::Video => Color32::from_rgb(79, 124, 255),
        TrackId::Overlay => Color32::from_rgb(224, 139, 45),
        TrackId::Text => Color32::from_rgb(164, 92, 255),
        TrackId::Caption => Color32::from_rgb(45, 212, 191),
        TrackId::Audio => Color32::from_rgb(34, 160, 107),
    }
}

fn color32_from_hex(s: &str) -> Color32 {
    match parse_hex_color(s) {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => Color32::WHITE,
    }
}

fn small_toggle(ui: &mut Ui, label: &str, active: bool) -> bool {
    let btn = egui::Button::new(RichText::new(label).size(11.0).color(if active {
        COL_TEXT
    } else {
        COL_MUTED
    }))
    .fill(if active { COL_ACCENT_SOFT } else { COL_PANEL_3 })
    .stroke(Stroke::new(
        1.0_f32,
        if active { COL_ACCENT } else { COL_BORDER },
    ))
    .min_size(vec2(0.0, 24.0));
    ui.add(btn).clicked()
}

fn choice_button(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let btn = egui::Button::new(RichText::new(label).size(11.0).color(if selected {
        Color32::WHITE
    } else {
        COL_TEXT
    }))
    .fill(if selected { COL_ACCENT } else { COL_PANEL_2 })
    .stroke(Stroke::new(
        1.0_f32,
        if selected { COL_ACCENT } else { COL_BORDER },
    ))
    .min_size(vec2(0.0, 24.0));
    ui.add(btn).clicked()
}

fn open_os_url(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

fn open_os_path(path: &Path) {
    let value = path.to_string_lossy().to_string();
    open_os_url(&value);
}

fn reveal_os_path(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(parent) = path.parent() {
            let _ = Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

/// Closest `(shift, point)` that brings any of `edges` within `threshold` of
/// a snap point, mimicking OpenCut's magnet.
fn snap_edges(points: &[f64], edges: &[f64], threshold: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for &edge in edges {
        for &point in points {
            let shift = point - edge;
            if shift.abs() <= threshold && best.map(|(b, _)| shift.abs() < b.abs()).unwrap_or(true)
            {
                best = Some((shift, point));
            }
        }
    }
    best
}

fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

fn to_hex_color(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn preview_resolution(width: u32, height: u32) -> (usize, usize) {
    let max_dim = 640.0_f32;
    let scale = max_dim / width.max(height).max(1) as f32;
    let mut pw = ((width as f32 * scale).round() as usize).max(2);
    let mut ph = ((height as f32 * scale).round() as usize).max(2);
    if pw % 2 == 1 {
        pw += 1;
    }
    if ph % 2 == 1 {
        ph += 1;
    }
    (pw, ph)
}

fn clip_rect_for(canvas: Rect, clip: &Clip, pps: f32, track_idx: usize) -> Rect {
    let x = canvas.left() + (clip.start as f32) * pps;
    let w = ((clip.duration as f32) * pps).max(10.0);
    let y = canvas.top() + RULER_H + track_idx as f32 * LANE_H + 8.0;
    Rect::from_min_size(pos2(x, y), vec2(w, CLIP_H))
}

impl OpenReelApp {
    pub fn new(cc: &eframe::CreationContext<'_>, startup_paths: Vec<PathBuf>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = COL_BG;
        visuals.window_fill = COL_PANEL;
        visuals.extreme_bg_color = COL_PANEL_3;
        visuals.faint_bg_color = Color32::from_rgb(22, 22, 26);
        visuals.code_bg_color = COL_PANEL_3;
        visuals.widgets.noninteractive.bg_fill = COL_PANEL;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, COL_BORDER);
        visuals.widgets.inactive.bg_fill = COL_PANEL_2;
        visuals.widgets.inactive.weak_bg_fill = COL_PANEL_2;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(36, 36, 42);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(36, 36, 42);
        visuals.widgets.active.bg_fill = COL_ACCENT;
        visuals.widgets.active.weak_bg_fill = COL_ACCENT;
        visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(109, 106, 252, 125);
        visuals.selection.stroke = Stroke::new(1.0_f32, COL_ACCENT);
        visuals.window_stroke = Stroke::new(1.0_f32, COL_BORDER);
        visuals.window_rounding = 12.0.into();
        visuals.menu_rounding = 10.0.into();
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.rounding = 7.0.into();
            widget.expansion = 0.0;
        }
        visuals.widgets.inactive.fg_stroke.color = COL_TEXT;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, COL_BORDER);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(78, 86, 112));
        visuals.widgets.active.fg_stroke.color = COL_TEXT;
        cc.egui_ctx.set_visuals(visuals);

        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = vec2(8.0, 7.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 27.0;
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.combo_width = 110.0;
        cc.egui_ctx.set_style(style);

        let logo = image::load_from_memory(include_bytes!("../packaging/icons/256x256.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                cc.egui_ctx.load_texture(
                    "openreel-logo",
                    ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw()),
                    TextureOptions::LINEAR,
                )
            })
            .unwrap_or_else(|| {
                cc.egui_ctx.load_texture(
                    "openreel-logo-fallback",
                    ColorImage::from_rgba_unmultiplied([1, 1], &[109, 106, 252, 255]),
                    TextureOptions::LINEAR,
                )
            });

        let (waveform_tx, waveform_rx) = channel();
        let recent_projects = app_paths::load_recent();
        let pending_recovery = project_io::load(&app_paths::autosave_path())
            .ok()
            .map(|loaded| loaded.project)
            .filter(|p| !p.assets.is_empty() || !p.clips.is_empty());

        Self {
            startup_paths,
            project: Project::default(),
            past: Vec::new(),
            future: Vec::new(),
            current_time: 0.0,
            playing: false,
            last_frame: Instant::now(),
            selected: None,
            browser_tab: BrowserTab::Media,
            pps: 70.0,
            snap_enabled: true,
            snap_line: None,
            drag: DragState::default(),
            thumbnails: HashMap::new(),
            waveforms: HashMap::new(),
            waveform_tx,
            waveform_rx,
            waveform_requested: HashSet::new(),
            pending_waveforms: 0,
            layers: HashMap::new(),
            last_paused_spawn: Instant::now() - Duration::from_secs(1),
            export_options: ExportOptions::default(),
            export_dialog_open: false,
            export_rx: None,
            export_cancel: None,
            export_modal: None,
            hw_encoder: detect_hardware_encoder().map(|s| s.to_string()),
            toast: None,
            audio_children: HashMap::new(),
            project_path: None,
            saved_project: Some(Project::default()),
            last_title: String::new(),
            extra_selected: HashSet::new(),
            clipboard: Vec::new(),
            ripple_delete: false,
            loop_playback: false,
            context_menu: None,
            context_menu_rect: Rect::NOTHING,
            preview_drag: None,
            last_edit: None,
            recent_projects,
            show_recent: false,
            pending_recovery,
            confirm_action: None,
            allow_close: false,
            last_autosave: Instant::now() - Duration::from_secs(10),
            update_checked: false,
            update_checking: false,
            update_rx: None,
            update_info: None,
            update_error: None,
            update_available: None,
            show_update: false,
            update_download_rx: None,
            update_download_progress: 0.0,
            update_downloading: false,
            update_download_done: None,
            update_download_asset: None,
            ffmpeg_ok: binary_available("ffmpeg") && binary_available("ffprobe"),
            show_ffmpeg_help: false,
            logo,
            show_help: false,
            auto_quality: autocaption::Quality::Fast,
            auto_language: autocaption::Language::from_system(),
            autocaption_rx: None,
            autocaption_cancel: None,
            autocaption_status: String::new(),
            autocaption_progress: 0.0,
            autocaption_busy: false,
        }
    }

    fn is_dirty(&self) -> bool {
        self.saved_project
            .as_ref()
            .map(|saved| saved != &self.project)
            .unwrap_or(false)
    }

    fn reset_transient_caches(&mut self) {
        for (_, layer) in self.layers.drain() {
            layer.stop.store(true, Ordering::Relaxed);
        }
        self.thumbnails.clear();
        self.waveforms.clear();
        self.waveform_requested.clear();
        self.pending_waveforms = 0;
        // Drain any stale waveform results.
        while self.waveform_rx.try_recv().is_ok() {}
        self.stop_audio();
    }

    fn queue_waveforms(&mut self, assets: &[MediaAsset]) {
        for asset in assets {
            if !asset.has_audio || self.waveform_requested.contains(&asset.id) {
                continue;
            }
            self.waveform_requested.insert(asset.id.clone());
            self.pending_waveforms += 1;
            let tx = self.waveform_tx.clone();
            let id = asset.id.clone();
            let path = asset.path.clone();
            std::thread::spawn(move || {
                let result = waveform_peaks(&path, PEAKS_PER_SECOND);
                let _ = tx.send((id, result));
            });
        }
    }

    fn poll_waveforms(&mut self) {
        while let Ok((id, result)) = self.waveform_rx.try_recv() {
            self.pending_waveforms = self.pending_waveforms.saturating_sub(1);
            if let Ok(peaks) = result {
                self.waveforms.insert(id, Arc::new(peaks));
            }
        }
    }

    fn clear_autosave(&self) {
        let _ = std::fs::remove_file(app_paths::autosave_path());
    }

    fn remember_recent(&mut self, path: &Path) {
        let pb = path.to_path_buf();
        self.recent_projects.retain(|p| p != &pb);
        self.recent_projects.insert(0, pb);
        self.recent_projects.truncate(8);
        app_paths::save_recent(&self.recent_projects);
    }

    fn do_new_project(&mut self) {
        self.past.clear();
        self.future.clear();
        self.project = Project::default();
        self.saved_project = Some(Project::default());
        self.project_path = None;
        self.selected = None;
        self.extra_selected.clear();
        self.current_time = 0.0;
        self.playing = false;
        self.export_dialog_open = false;
        self.export_modal = None;
        self.export_rx = None;
        self.context_menu = None;
        self.preview_drag = None;
        self.last_edit = None;
        self.reset_transient_caches();
        self.clear_autosave();
        self.toast_msg("Novo projeto criado.", false);
    }

    fn request_new(&mut self) {
        if self.is_dirty() {
            self.confirm_action = Some(ConfirmAction::New);
        } else {
            self.do_new_project();
        }
    }

    fn do_open_project_path(&mut self, path: PathBuf) {
        match project_io::load(&path) {
            Ok(loaded) => {
                self.past.clear();
                self.future.clear();
                self.project = loaded.project;
                self.saved_project = Some(self.project.clone());
                self.project_path = Some(path.clone());
                self.selected = None;
                self.extra_selected.clear();
                self.current_time = 0.0;
                self.playing = false;
                self.context_menu = None;
                self.preview_drag = None;
                self.last_edit = None;
                self.reset_transient_caches();
                let assets = self.project.assets.clone();
                self.queue_waveforms(&assets);
                self.clear_autosave();
                self.remember_recent(&path);
                if loaded.missing.is_empty() {
                    self.toast_msg("Projeto aberto.", false);
                } else {
                    self.toast_msg(
                        format!(
                            "Projeto aberto, mas mídias não encontradas: {}",
                            loaded.missing.join(", ")
                        ),
                        true,
                    );
                }
            }
            Err(e) => self.toast_msg(e, true),
        }
    }

    fn open_project_dialog(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Abrir projeto")
            .add_filter("Projeto OpenReel", &["json"])
            .pick_file();
        if let Some(path) = chosen {
            self.do_open_project_path(path);
        }
    }

    fn request_open(&mut self) {
        if self.is_dirty() {
            self.confirm_action = Some(ConfirmAction::Open);
        } else {
            self.open_project_dialog();
        }
    }

    fn request_open_recent(&mut self, path: PathBuf) {
        if self.is_dirty() {
            self.confirm_action = Some(ConfirmAction::OpenPath(path));
        } else {
            self.do_open_project_path(path);
        }
    }

    fn perform_confirm_action(&mut self, ctx: &Context, action: ConfirmAction) {
        match action {
            ConfirmAction::New => self.do_new_project(),
            ConfirmAction::Open => self.open_project_dialog(),
            ConfirmAction::OpenPath(path) => self.do_open_project_path(path),
            ConfirmAction::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn save_project_as(&mut self) -> bool {
        let base_name: String = self
            .project
            .name
            .chars()
            .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
            .collect();
        let base_name = if base_name.trim().is_empty() {
            "projeto".to_string()
        } else {
            base_name.trim().to_string()
        };
        let chosen = rfd::FileDialog::new()
            .set_title("Salvar projeto")
            .set_file_name(format!("{base_name}.{}", project_io::EXTENSION))
            .add_filter("Projeto OpenReel", &["json"])
            .save_file();
        let Some(mut path) = chosen else { return false };
        if !path.to_string_lossy().to_lowercase().ends_with(".json") {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(".openreel.json");
            path.set_file_name(name);
        }
        self.write_project(&path)
    }

    fn save_project(&mut self) -> bool {
        if let Some(path) = self.project_path.clone() {
            self.write_project(&path)
        } else {
            self.save_project_as()
        }
    }

    fn write_project(&mut self, path: &Path) -> bool {
        match project_io::save(path, &self.project) {
            Ok(()) => {
                self.project_path = Some(path.to_path_buf());
                self.saved_project = Some(self.project.clone());
                self.clear_autosave();
                self.remember_recent(path);
                self.last_edit = None;
                self.toast_msg(format!("Projeto salvo em {}", path.display()), false);
                true
            }
            Err(e) => {
                self.toast_msg(e, true);
                false
            }
        }
    }

    fn start_update_check(&mut self, ctx: &Context) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.update_error = None;
        let (tx, rx) = channel();
        self.update_rx = Some(rx);
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let result = update::check_latest();
            let _ = tx.send(result);
            ctx2.request_repaint();
        });
    }

    fn poll_update(&mut self, ctx: &Context) {
        if self.update_rx.is_some() {
            let mut finished = false;
            let mut result = None;
            if let Some(rx) = &self.update_rx {
                match rx.try_recv() {
                    Ok(res) => {
                        result = Some(res);
                        finished = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(150));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        result = Some(Err("Verificação de atualização interrompida.".into()));
                        finished = true;
                    }
                }
            }
            if finished {
                self.update_rx = None;
                self.update_checking = false;
                match result {
                    Some(Ok(info)) => {
                        if update::is_newer(&info.version, update::current_version()) {
                            self.update_available = Some(info.clone());
                            self.toast_msg(
                                format!(
                                    "Nova atualização v{} disponível. Clique em Atualização para baixar.",
                                    info.version
                                ),
                                false,
                            );
                        } else {
                            self.update_available = None;
                        }
                        self.update_info = Some(info);
                        self.update_error = None;
                    }
                    Some(Err(e)) => {
                        self.update_error = Some(e);
                    }
                    None => {}
                }
            }
        }
        if self.update_download_rx.is_some() {
            let mut messages = Vec::new();
            if let Some(rx) = &self.update_download_rx {
                while let Ok(msg) = rx.try_recv() {
                    messages.push(msg);
                }
            }
            for msg in messages {
                match msg {
                    UpdateDownloadMessage::Progress(p) => {
                        self.update_download_progress = p;
                    }
                    UpdateDownloadMessage::Done(res) => {
                        self.update_downloading = false;
                        self.update_download_rx = None;
                        self.update_download_done = Some(res);
                    }
                }
            }
            if self.update_download_rx.is_some() {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
    }

    fn start_update_download(&mut self, asset: update::ReleaseAsset, ctx: &Context) {
        if self.update_downloading {
            return;
        }
        let mut dest = update::downloads_dir().join(&asset.name);
        if dest.exists() {
            let stem = dest
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "openreel-update".into());
            let ext = dest
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            dest = update::downloads_dir().join(format!("{stem}-new{ext}"));
        }
        self.update_downloading = true;
        self.update_download_progress = 0.0;
        self.update_download_done = None;
        self.update_download_asset = Some(asset.name.clone());
        let (tx, rx) = channel();
        self.update_download_rx = Some(rx);
        let ctx2 = ctx.clone();
        let ctx3 = ctx.clone();
        let url = asset.browser_download_url.clone();
        let dest_clone = dest.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let result = update::download_asset(&url, &dest_clone, move |p| {
                let _ = progress_tx.send(UpdateDownloadMessage::Progress(p));
                ctx2.request_repaint();
            });
            let _ = tx.send(UpdateDownloadMessage::Done(result.map(|_| dest_clone)));
            ctx3.request_repaint();
        });
    }

    fn total(&self) -> f64 {
        self.project.total_duration()
    }

    fn is_clip_selected(&self, id: &str) -> bool {
        self.selected.as_deref() == Some(id) || self.extra_selected.contains(id)
    }

    fn selected_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        if let Some(primary) = &self.selected {
            ids.push(primary.clone());
        }
        for id in &self.extra_selected {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids.retain(|id| self.project.clip(id).is_some());
        ids
    }

    fn timeline_hit(&self, rect: Rect, pos: Pos2) -> Option<(String, DragMode)> {
        if pos.y < rect.top() + RULER_H {
            return None;
        }
        let idx = ((pos.y - rect.top() - RULER_H) / LANE_H).floor() as usize;
        if idx >= TRACKS.len() {
            return None;
        }
        let track = TRACKS[idx];
        let mut candidates: Vec<&Clip> = Vec::new();
        for sel_id in self.selected_ids() {
            if let Some(c) = self.project.clip(&sel_id) {
                if c.track == track {
                    candidates.push(c);
                }
            }
        }
        for c in self.project.clips.iter() {
            if c.track == track && !candidates.iter().any(|x| x.id == c.id) {
                candidates.push(c);
            }
        }
        for clip in candidates {
            let clip_rect = clip_rect_for(rect, clip, self.pps, idx);
            if clip_rect.contains(pos) {
                let near_left = (pos.x - clip_rect.left()).abs() <= 9.0;
                let near_right = (clip_rect.right() - pos.x).abs() <= 9.0;
                let mode = if near_left {
                    DragMode::TrimLeft
                } else if near_right {
                    DragMode::TrimRight
                } else {
                    DragMode::Move
                };
                return Some((clip.id.clone(), mode));
            }
        }
        None
    }

    fn snap_points(&self, exclude_clip: Option<&str>) -> Vec<f64> {
        let mut points = vec![0.0, self.current_time];
        for c in &self.project.clips {
            if Some(c.id.as_str()) == exclude_clip {
                continue;
            }
            points.push(c.start);
            points.push(c.end());
        }
        points
    }

    fn toast_msg(&mut self, message: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            error,
            since: Instant::now(),
        });
    }

    fn push_history(&mut self, before: Project) {
        if self.past.len() >= 80 {
            self.past.remove(0);
        }
        self.past.push(before);
        self.future.clear();
        self.last_edit = None;
    }

    fn commit(&mut self, next: Project) {
        if next == self.project {
            return;
        }
        let before = self.project.clone();
        self.push_history(before);
        self.project = next;
        self.after_project_change();
    }

    fn commit_coalesced(&mut self, key: String, next: Project) {
        if next == self.project {
            return;
        }
        let now = Instant::now();
        let same = self
            .last_edit
            .as_ref()
            .map(|(k, at)| k == &key && now.duration_since(*at) < Duration::from_millis(1200))
            .unwrap_or(false);
        if !same {
            let before = self.project.clone();
            self.push_history(before);
        }
        self.last_edit = Some((key, now));
        self.project = next;
        let total = self.total();
        self.current_time = clamp(self.current_time, 0.0, total);
        if let Some(sel) = &self.selected {
            if self.project.clip(sel).is_none() {
                self.selected = self.extra_selected.iter().next().cloned();
            }
        }
        self.extra_selected
            .retain(|id| self.project.clip(id).is_some());
    }

    fn after_project_change(&mut self) {
        let total = self.total();
        self.current_time = clamp(self.current_time, 0.0, total);
        if let Some(sel) = &self.selected {
            if self.project.clip(sel).is_none() {
                self.selected = None;
            }
        }
        self.extra_selected
            .retain(|id| self.project.clip(id).is_some());
        if self.selected.is_none() && !self.extra_selected.is_empty() {
            self.selected = self.extra_selected.iter().next().cloned();
        }
        self.preview_drag = None;
        self.playing = false;
        self.stop_audio();
    }

    fn undo(&mut self) {
        if let Some(prev) = self.past.pop() {
            let current = std::mem::replace(&mut self.project, prev);
            self.future.push(current);
            self.last_edit = None;
            self.after_project_change();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            let current = std::mem::replace(&mut self.project, next);
            self.past.push(current);
            self.last_edit = None;
            self.after_project_change();
        }
    }

    fn stop_audio(&mut self) {
        for (_, mut child) in self.audio_children.drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn active_audio_clips(&self, t: f64) -> Vec<Clip> {
        self.project
            .clips
            .iter()
            .filter(|c| {
                matches!(c.track, TrackId::Audio | TrackId::Video | TrackId::Overlay)
                    && t >= c.start
                    && t < c.end()
                    && c.volume.unwrap_or(1.0) > 0.001
                    && self
                        .project
                        .asset(&c.asset_id)
                        .map(|a| a.has_audio)
                        .unwrap_or(false)
            })
            .cloned()
            .collect()
    }

    fn ensure_audio_preview(&mut self) {
        let t = self.current_time;
        let active = self.active_audio_clips(t);
        let active_ids: HashSet<String> = active.iter().map(|c| c.id.clone()).collect();
        let stale: Vec<String> = self
            .audio_children
            .keys()
            .filter(|id| !active_ids.contains(*id))
            .cloned()
            .collect();
        for id in stale {
            if let Some(mut child) = self.audio_children.remove(&id) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        for clip in active {
            if self.audio_children.contains_key(&clip.id) {
                continue;
            }
            let Some(asset) = self.project.asset(&clip.asset_id).cloned() else {
                continue;
            };
            let ffplay = find_binary("ffplay");
            let speed = clip.speed();
            let source = clip.in_point + (t - clip.start) * speed;
            let remaining_tl = (clip.end() - t).max(0.05);
            let source_remaining = remaining_tl * speed;
            let volume = clip.volume.unwrap_or(1.0).clamp(0.0, 4.0);
            let mut af_filters: Vec<String> = Vec::new();
            let tempo = crate::effects::atempo_chain(speed);
            if !tempo.is_empty() {
                af_filters.push(tempo);
            }
            af_filters.extend(crate::effects::audio_fx_filters(&clip));
            let duck_expr = crate::effects::duck_volume_expr(&self.project, &clip, t);
            if let Some(duck) = duck_expr {
                af_filters.push(format!("volume='({duck})*{volume:.4}':eval=frame"));
            } else if (volume - 1.0).abs() > 0.001 {
                af_filters.push(format!("volume={volume:.4}"));
            }
            let fade_in = clip
                .fade_in
                .unwrap_or(0.0)
                .clamp(0.0, clip.duration.max(0.0));
            if fade_in > 0.01 && t <= clip.start + 0.05 {
                af_filters.push(format!("afade=t=in:st=0:d={fade_in:.3}"));
            }
            let fade_out = clip
                .fade_out
                .unwrap_or(0.0)
                .clamp(0.0, clip.duration.max(0.0));
            if fade_out > 0.01 {
                let d = fade_out.min(remaining_tl);
                let st = (remaining_tl - d).max(0.0);
                if d > 0.01 {
                    af_filters.push(format!("afade=t=out:st={st:.3}:d={d:.3}"));
                }
            }
            let af = af_filters.join(",");
            let mut cmd = Command::new(&ffplay);
            cmd.args([
                "-nodisp",
                "-autoexit",
                "-loglevel",
                "quiet",
                "-vn",
                "-ss",
                &format!("{:.3}", source.max(0.0)),
                "-t",
                &format!("{:.3}", source_remaining),
            ]);
            if !af.is_empty() {
                cmd.args(["-af", &af]);
            }
            cmd.arg(&asset.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let spawned = cmd.spawn();
            if let Ok(child) = spawned {
                self.audio_children.insert(clip.id.clone(), child);
            }
        }
    }

    fn toggle_play(&mut self) {
        let total = self.total();
        if total <= 0.0 {
            return;
        }
        if !self.playing && self.current_time >= total - 0.02 {
            self.current_time = 0.0;
        }
        self.playing = !self.playing;
        if self.playing {
            self.last_frame = Instant::now();
            self.stop_audio();
            self.ensure_audio_preview();
        } else {
            self.stop_audio();
        }
    }

    fn restart(&mut self) {
        self.playing = false;
        self.stop_audio();
        self.current_time = 0.0;
    }

    fn seek(&mut self, t: f64) {
        self.playing = false;
        self.stop_audio();
        self.current_time = clamp(t, 0.0, self.total());
    }

    fn import_paths(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        let mut assets = Vec::new();
        let mut last_error: Option<String> = None;
        for path in files {
            let path_str = path.to_string_lossy().to_string();
            match probe_media(&path_str) {
                Ok(asset) => assets.push(asset),
                Err(e) => last_error = Some(format!("{}: {}", path_str, e)),
            }
        }
        if !assets.is_empty() {
            let count = assets.len();
            self.queue_waveforms(&assets);
            let mut next = self.project.clone();
            next.assets.extend(assets);
            self.commit(next);
            self.toast_msg(
                format!("{count} mídia(s) importada(s). Escolha a trilha no painel de mídia."),
                false,
            );
        }
        if let Some(err) = last_error {
            let missing_tools = err.contains("não encontrado")
                || err.contains("program not found")
                || err.contains("No such file");
            if missing_tools {
                self.ffmpeg_ok = binary_available("ffmpeg") && binary_available("ffprobe");
                if !self.ffmpeg_ok {
                    self.show_ffmpeg_help = true;
                }
            }
            self.toast_msg(err, true);
        }
    }

    fn import_media(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Importar mídia")
            .add_filter(
                "Vídeo, áudio e imagem",
                &[
                    "mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "m4a", "aac", "flac",
                    "ogg", "png", "jpg", "jpeg", "webp", "bmp",
                ],
            )
            .pick_files();
        if let Some(files) = files {
            self.import_paths(files);
        }
    }

    fn ensure_thumbnails(&mut self, ctx: &Context) {
        let missing: Vec<MediaAsset> = self
            .project
            .assets
            .iter()
            .filter(|a| !self.thumbnails.contains_key(&a.id))
            .cloned()
            .collect();
        for asset in missing {
            if asset.kind == MediaKind::Audio {
                self.thumbnails.insert(asset.id.clone(), None);
                continue;
            }
            let texture = thumbnail_frame(&asset.path, asset.kind, asset.duration)
                .ok()
                .map(|pixels| {
                    let image = ColorImage::from_rgba_unmultiplied([THUMB_W, THUMB_H], &pixels);
                    ctx.load_texture(format!("thumb-{}", asset.id), image, TextureOptions::LINEAR)
                });
            self.thumbnails.insert(asset.id.clone(), texture);
        }
    }

    fn add_asset_to_timeline(&mut self, index: usize, target: Option<TrackId>) {
        let Some(asset) = self.project.assets.get(index).cloned() else {
            return;
        };
        let track = match asset.kind {
            MediaKind::Audio => TrackId::Audio,
            MediaKind::Image => TrackId::Overlay,
            MediaKind::Video => TrackId::Video,
        };
        let track = match (asset.kind, target) {
            (MediaKind::Video, Some(TrackId::Overlay)) => TrackId::Overlay,
            (MediaKind::Video, Some(TrackId::Video)) => TrackId::Video,
            (MediaKind::Image, Some(TrackId::Overlay)) => TrackId::Overlay,
            (MediaKind::Image, Some(TrackId::Video)) => TrackId::Video,
            _ => track,
        };
        let duration = if asset.kind == MediaKind::Image || asset.duration <= 0.0 {
            5.0
        } else {
            asset.duration.max(0.2)
        };
        let has_audio = asset.has_audio;
        let clip = Clip {
            id: uid(),
            asset_id: asset.id.clone(),
            track,
            start: round2(self.current_time.max(0.0)),
            duration: round2(duration),
            in_point: 0.0,
            volume: if asset.kind == MediaKind::Image || !has_audio {
                None
            } else {
                Some(1.0)
            },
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
        };
        let mut next = self.project.clone();
        next.clips.push(clip.clone());
        self.commit(next);
        self.selected = Some(clip.id);
    }

    fn add_text_preset(&mut self, preset: TextPreset) {
        let h = self.project.height as f64;
        let (text, color, font_size, x, y, bold, background) = match preset {
            TextPreset::Plain => (
                "Texto",
                "#ffffff",
                (h * 0.065).round(),
                0.5,
                0.5,
                false,
                false,
            ),
            TextPreset::Title => (
                "Título",
                "#ffffff",
                (h * 0.09).round(),
                0.5,
                0.3,
                true,
                false,
            ),
            TextPreset::Label => (
                "Etiqueta",
                "#ffd60a",
                (h * 0.034).round().max(18.0),
                0.2,
                0.15,
                false,
                true,
            ),
            TextPreset::Highlight => (
                "Destaque",
                "#ffd60a",
                (h * 0.06).round().max(24.0),
                0.5,
                0.78,
                true,
                true,
            ),
            TextPreset::Neon => (
                "Neon",
                "#22d3ee",
                (h * 0.085).round().max(24.0),
                0.5,
                0.45,
                true,
                false,
            ),
        };
        let clip = Clip {
            id: uid(),
            asset_id: String::new(),
            track: TrackId::Text,
            start: round2(self.current_time.max(0.0)),
            duration: 4.0,
            in_point: 0.0,
            volume: None,
            text: Some(text.into()),
            color: Some(color.into()),
            font_size: Some(font_size),
            x: Some(x),
            y: Some(y),
            speed: None,
            fade_in: None,
            fade_out: None,
            bold: Some(bold),
            background: Some(background),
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
        };
        let mut next = self.project.clone();
        next.clips.push(clip.clone());
        self.commit(next);
        self.selected = Some(clip.id);
        self.toast_msg("Texto adicionado. Edite o conteúdo no inspetor.", false);
    }

    fn add_caption_at_playhead(&mut self) {
        let start = round2(self.current_time.max(0.0));
        let clip = Clip {
            id: uid(),
            asset_id: String::new(),
            track: TrackId::Caption,
            start,
            duration: 3.0,
            in_point: 0.0,
            volume: None,
            text: Some("Nova legenda".into()),
            color: Some("#ffffff".into()),
            font_size: Some((self.project.height as f64 * 0.045).round().max(18.0)),
            x: Some(0.5),
            y: Some(CaptionPosition::Bottom.y()),
            speed: None,
            fade_in: None,
            fade_out: None,
            bold: Some(false),
            background: Some(true),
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
        };
        let mut next = self.project.clone();
        next.clips.push(clip.clone());
        self.commit(next);
        self.selected = Some(clip.id);
        self.toast_msg(
            "Legenda adicionada. Edite o texto e o estilo no inspetor.",
            false,
        );
    }

    fn import_srt(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Importar legendas SRT")
            .add_filter("Legendas SRT", &["srt"])
            .pick_file();
        let Some(path) = chosen else { return };
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                self.toast_msg(format!("Não foi possível ler o SRT: {e}"), true);
                return;
            }
        };
        let cues = crate::captions::srt::parse(&content);
        if cues.is_empty() {
            self.toast_msg("Nenhuma legenda válida encontrada no arquivo SRT.", true);
            return;
        }
        let h = self.project.height as f64;
        let mut next = self.project.clone();
        let count = cues.len();
        for (start, end, text) in cues {
            let duration = round2((end - start).max(0.3));
            next.clips.push(Clip {
                id: uid(),
                asset_id: String::new(),
                track: TrackId::Caption,
                start: round2(start.max(0.0)),
                duration,
                in_point: 0.0,
                volume: None,
                text: Some(text),
                color: Some("#ffffff".into()),
                font_size: Some((h * 0.045).round().max(18.0)),
                x: Some(0.5),
                y: Some(CaptionPosition::Bottom.y()),
                speed: None,
                fade_in: None,
                fade_out: None,
                bold: Some(false),
                background: Some(true),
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
            });
        }
        self.commit(next);
        self.toast_msg(format!("{count} legenda(s) importada(s) do SRT."), false);
    }

    fn export_srt(&mut self) {
        let captions: Vec<(f64, f64, String)> = self
            .project
            .caption_clips()
            .map(|c| (c.start, c.end(), c.text.clone().unwrap_or_default()))
            .collect();
        if captions.is_empty() {
            self.toast_msg("Adicione legendas antes de exportar o SRT.", false);
            return;
        }
        let chosen = rfd::FileDialog::new()
            .set_title("Exportar legendas SRT")
            .set_file_name("legendas.srt")
            .add_filter("Legendas SRT", &["srt"])
            .save_file();
        let Some(mut path) = chosen else { return };
        if !path.to_string_lossy().to_lowercase().ends_with(".srt") {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(".srt");
            path.set_file_name(name);
        }
        let text = crate::captions::srt::write(
            captions
                .iter()
                .map(|(start, end, text)| (*start, *end, text.as_str())),
        );
        match std::fs::write(&path, text) {
            Ok(()) => self.toast_msg(format!("Legendas salvas em {}", path.display()), false),
            Err(e) => self.toast_msg(format!("Não foi possível salvar o SRT: {e}"), true),
        }
    }

    fn set_xfade(&mut self, clip_id: &str, kind: Option<&str>, duration: f64) {
        let mut main_clips: Vec<Clip> = self
            .project
            .clips
            .iter()
            .filter(|c| c.track == TrackId::Video)
            .cloned()
            .collect();
        main_clips.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let Some(pos) = main_clips.iter().position(|c| c.id == clip_id) else {
            return;
        };
        let Some(next) = main_clips.get(pos + 1).cloned() else {
            return;
        };
        let Some(a) = self.project.clip(clip_id).cloned() else {
            return;
        };
        let new_kind = kind.and_then(|k| {
            if k == "none" || !crate::effects::valid_xfade(k) {
                None
            } else {
                Some(k.to_string())
            }
        });
        let max_d = (a.duration.min(next.duration) * 0.8).max(0.05);
        let new_d = if new_kind.is_some() {
            duration.clamp(0.05, max_d)
        } else {
            0.0
        };
        let a_end = a.start + a.duration;
        let desired_next_start = a_end - new_d;
        let delta = desired_next_start - next.start;
        let mut next_project = self.project.clone();
        if delta.abs() > 1e-4 {
            for c in &mut next_project.clips {
                if c.id != a.id && c.start >= next.start - 0.001 {
                    c.start = round2((c.start + delta).max(0.0));
                }
            }
        }
        if let Some(c) = next_project.clip_mut(clip_id) {
            c.xfade = new_kind;
        }
        self.commit(next_project);
    }

    fn split_selected(&mut self) {
        let Some(clip_id) = self.selected.clone() else {
            self.toast_msg("Selecione um clipe na timeline para dividir.", false);
            return;
        };
        let Some(clip) = self.project.clip(&clip_id).cloned() else {
            return;
        };
        let t = self.current_time;
        if t <= clip.start + 0.08 || t >= clip.end() - 0.08 {
            self.toast_msg(
                "Posicione o playhead dentro do clipe selecionado para dividir.",
                false,
            );
            return;
        }
        let left_dur = round2(t - clip.start);
        let right_dur = round2(clip.duration - left_dur);
        let mut right_clip = clip.clone();
        right_clip.id = uid();
        right_clip.start = t;
        right_clip.duration = right_dur;
        if !clip.is_text_like() {
            right_clip.in_point = round2(clip.in_point + left_dur * clip.speed());
        }
        let mut next = self.project.clone();
        if let Some(c) = next.clip_mut(&clip_id) {
            c.duration = left_dur;
        }
        next.clips.push(right_clip.clone());
        self.commit(next);
        self.selected = Some(right_clip.id);
        self.extra_selected.clear();
    }

    fn select_all_clips(&mut self) {
        let ids: Vec<String> = self.project.clips.iter().map(|c| c.id.clone()).collect();
        if let Some(first) = ids.first() {
            self.selected = Some(first.clone());
            self.extra_selected = ids.into_iter().skip(1).collect();
        }
    }

    fn copy_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        self.clipboard = self
            .project
            .clips
            .iter()
            .filter(|c| ids.contains(&c.id))
            .cloned()
            .collect();
        let n = self.clipboard.len();
        self.toast_msg(format!("{n} clipe(s) copiado(s)."), false);
    }

    fn paste_clips(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let min_start = self
            .clipboard
            .iter()
            .map(|c| c.start)
            .fold(f64::INFINITY, f64::min);
        let offset = self.current_time - min_start;
        let mut next = self.project.clone();
        let mut new_ids = Vec::new();
        for mut c in self.clipboard.clone() {
            c.id = uid();
            c.start = round2((c.start + offset).max(0.0));
            new_ids.push(c.id.clone());
            next.clips.push(c);
        }
        self.commit(next);
        self.selected = new_ids.first().cloned();
        self.extra_selected = new_ids.into_iter().skip(1).collect();
    }

    fn duplicate_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let clip_ids: Vec<String> = ids.clone();
        let clips: Vec<Clip> = self
            .project
            .clips
            .iter()
            .filter(|c| clip_ids.contains(&c.id))
            .cloned()
            .collect();
        if clips.is_empty() {
            return;
        }
        let min_start = clips.iter().map(|c| c.start).fold(f64::INFINITY, f64::min);
        let max_end = clips.iter().map(|c| c.end()).fold(0.0_f64, f64::max);
        let offset = (max_end - min_start).max(0.2);
        let mut next = self.project.clone();
        let mut new_ids = Vec::new();
        for mut c in clips {
            c.id = uid();
            c.start = round2(c.start + offset);
            new_ids.push(c.id.clone());
            next.clips.push(c);
        }
        self.commit(next);
        self.selected = new_ids.first().cloned();
        self.extra_selected = new_ids.into_iter().skip(1).collect();
        self.toast_msg(
            format!("{} clipe(s) duplicado(s).", self.selected_ids().len()),
            false,
        );
    }

    fn delete_selected(&mut self) {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        let removed: Vec<(f64, f64)> = self
            .project
            .clips
            .iter()
            .filter(|c| ids.contains(&c.id))
            .map(|c| (c.start, c.end()))
            .collect();
        let mut next = self.project.clone();
        next.clips.retain(|c| !ids.contains(&c.id));
        if self.ripple_delete {
            let mut removed = removed;
            removed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            for c in &mut next.clips {
                let shift: f64 = removed
                    .iter()
                    .filter(|(_, re)| *re <= c.start + 1e-6)
                    .map(|(rs, re)| re - rs)
                    .sum();
                c.start = round2((c.start - shift).max(0.0));
            }
        }
        self.commit(next);
        self.selected = None;
        self.extra_selected.clear();
        self.preview_drag = None;
    }

    fn start_autocaption(&mut self) {
        if self.autocaption_busy {
            return;
        }
        if self.total() <= 0.0 {
            self.toast_msg("Adicione mídia à timeline antes de gerar legendas.", false);
            return;
        }
        let has_audio = self.project.clips.iter().any(|c| {
            matches!(c.track, TrackId::Audio | TrackId::Video | TrackId::Overlay)
                && self
                    .project
                    .asset(&c.asset_id)
                    .map(|a| a.has_audio)
                    .unwrap_or(false)
        });
        if !has_audio {
            self.toast_msg("Nenhum clipe com áudio na timeline para transcrever.", true);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let rx = autocaption::spawn(
            self.project.clone(),
            self.auto_quality,
            self.auto_language,
            cancel.clone(),
        );
        self.autocaption_rx = Some(rx);
        self.autocaption_cancel = Some(cancel);
        self.autocaption_busy = true;
        self.autocaption_status = "Iniciando legenda automática…".into();
        self.autocaption_progress = 0.0;
    }

    fn finish_autocaption(&mut self, cues: Vec<(f64, f64, String)>) {
        if cues.is_empty() {
            self.toast_msg("Nenhuma fala foi detectada no áudio.", false);
            return;
        }
        let h = self.project.height as f64;
        let count = cues.len();
        let mut next = self.project.clone();
        next.clips.retain(|c| c.track != TrackId::Caption);
        for (start, end, text) in cues {
            let duration = round2((end - start).max(0.3));
            next.clips.push(Clip {
                id: uid(),
                asset_id: String::new(),
                track: TrackId::Caption,
                start: round2(start.max(0.0)),
                duration,
                in_point: 0.0,
                volume: None,
                text: Some(text),
                color: Some("#ffffff".into()),
                font_size: Some((h * 0.045).round().max(18.0)),
                x: Some(0.5),
                y: Some(CaptionPosition::Bottom.y()),
                speed: None,
                fade_in: None,
                fade_out: None,
                bold: Some(false),
                background: Some(true),
                ..Default::default()
            });
        }
        self.commit(next);
        self.browser_tab = BrowserTab::Captions;
        self.toast_msg(
            format!("{count} legenda(s) gerada(s) automaticamente com Whisper."),
            false,
        );
    }

    fn poll_autocaption(&mut self, ctx: &Context) {
        if self.autocaption_rx.is_some() {
            let mut messages = Vec::new();
            if let Some(rx) = &self.autocaption_rx {
                while let Ok(ev) = rx.try_recv() {
                    messages.push(ev);
                }
            }
            let mut finished: Option<Result<Vec<(f64, f64, String)>, String>> = None;
            for ev in messages {
                match ev {
                    autocaption::Event::Downloading(p) => {
                        self.autocaption_status = "Baixando modelo de fala (Whisper)…".into();
                        self.autocaption_progress = p;
                    }
                    autocaption::Event::Reading => {
                        self.autocaption_status = "Extraindo áudio da timeline…".into();
                        self.autocaption_progress = 0.0;
                    }
                    autocaption::Event::Transcribing(p) => {
                        self.autocaption_status = "Transcrevendo fala…".into();
                        self.autocaption_progress = p;
                    }
                    autocaption::Event::Done(cues) => {
                        finished = Some(Ok(cues));
                    }
                    autocaption::Event::Failed(e) => {
                        finished = Some(Err(e));
                    }
                }
            }
            if let Some(result) = finished {
                self.autocaption_rx = None;
                self.autocaption_cancel = None;
                self.autocaption_busy = false;
                match result {
                    Ok(cues) => self.finish_autocaption(cues),
                    Err(e) => {
                        if e.to_lowercase().contains("cancelad") {
                            self.toast_msg("Geração de legendas cancelada.", false);
                        } else {
                            self.toast_msg(e, true);
                        }
                    }
                }
            } else if self.autocaption_rx.is_some() {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
    }

    fn start_export(&mut self) {
        let total = self.total();
        if total <= 0.0 {
            self.toast_msg("Adicione mídia à timeline antes de exportar.", false);
            return;
        }
        let base_name: String = self
            .project
            .name
            .chars()
            .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
            .collect();
        let base_name = if base_name.trim().is_empty() {
            "video".to_string()
        } else {
            base_name.trim().to_string()
        };
        let ext = self.export_options.format.extension();
        let filter_name = match self.export_options.format {
            ExportFormat::Mp4 => "Vídeo MP4",
            ExportFormat::Mp3 => "Áudio MP3",
            ExportFormat::Gif => "GIF animado",
        };
        let chosen = rfd::FileDialog::new()
            .set_title("Exportar")
            .set_file_name(format!("{base_name}.{ext}"))
            .add_filter(filter_name, &[ext])
            .save_file();
        let Some(path) = chosen else { return };
        let mut output = path.to_string_lossy().to_string();
        if !output.to_lowercase().ends_with(&format!(".{ext}")) {
            output.push_str(&format!(".{ext}"));
        }
        self.playing = false;
        self.stop_audio();
        let project = self.project.clone();
        let output_clone = output.clone();
        let options = self.export_options;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel_flag.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let result = export_project(
                &project,
                &output_clone,
                options,
                Some(cancel_thread.as_ref()),
                &mut |frac| {
                    let _ = progress_tx.send(ExportMessage::Progress(frac));
                },
            );
            let _ = tx.send(ExportMessage::Done(result));
        });
        self.export_rx = Some(rx);
        self.export_cancel = Some(cancel_flag);
        self.export_modal = Some(ExportModal {
            output,
            status: ExportStatus::Working,
            progress: 0.0,
        });
    }

    // ------------------------------------------------------------------
    // Preview
    // ------------------------------------------------------------------

    fn preview_stage_rect(&self, rect: Rect) -> Rect {
        let avail = rect.shrink(14.0);
        let scale = (avail.width() / self.project.width as f32)
            .min(avail.height() / self.project.height as f32)
            .max(0.01);
        let stage_size = vec2(
            self.project.width as f32 * scale,
            self.project.height as f32 * scale,
        );
        Rect::from_center_size(rect.center(), stage_size)
    }

    fn text_clip_rect(&self, clip: &Clip, stage: Rect) -> Rect {
        let is_caption = clip.track == TrackId::Caption;
        let default_size = if is_caption {
            self.project.height as f64 * 0.045
        } else {
            self.project.height as f64 * 0.07
        };
        let scale = stage.width() / self.project.width.max(1) as f32;
        let font_px = ((clip.font_size.unwrap_or(default_size) as f32) * scale).max(4.0);
        let text = clip.text.clone().unwrap_or_default();
        let lines = text.lines().count().max(1) as f32;
        let max_chars = text
            .lines()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let width = (max_chars * font_px * 0.58)
            .min(stage.width() * 0.92)
            .max(font_px * 1.2);
        let height = (lines * font_px * 1.18).max(font_px * 1.2);
        let default_y = if is_caption { 0.86 } else { 0.82 };
        let center = pos2(
            stage.left() + (clip.x.unwrap_or(0.5) as f32) * stage.width(),
            stage.top() + (clip.y.unwrap_or(default_y) as f32) * stage.height(),
        );
        Rect::from_center_size(center, vec2(width, height))
    }

    fn paint_preview(&mut self, ctx: &Context, ui: &mut Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 10.0, COL_PANEL_3);
        painter.rect_stroke(
            rect,
            10.0_f32,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 12)),
        );

        let (pw, ph) = preview_resolution(self.project.width, self.project.height);
        let stage = self.preview_stage_rect(rect);
        let scale = stage.width() / self.project.width.max(1) as f32;
        painter.rect_filled(stage, 4.0, Color32::BLACK);
        painter.rect_stroke(
            stage,
            4.0,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
        );

        let t = self.current_time;
        let playing = self.playing;
        let mut active: Vec<(Clip, MediaAsset, f64)> = self
            .project
            .clips
            .iter()
            .filter(|c| {
                matches!(c.track, TrackId::Video | TrackId::Overlay) && t >= c.start && t < c.end()
            })
            .filter_map(|c| {
                let asset = self.project.asset(&c.asset_id)?.clone();
                if asset.kind == MediaKind::Audio {
                    return None;
                }
                let speed = if asset.kind == MediaKind::Image {
                    1.0
                } else {
                    c.speed()
                };
                let source_time = c.in_point + (t - c.start).max(0.0) * speed;
                Some((c.clone(), asset, source_time))
            })
            .collect();
        active.sort_by(|a, b| {
            a.0.track.order().cmp(&b.0.track.order()).then(
                a.0.start
                    .partial_cmp(&b.0.start)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
        });

        let active_ids: HashSet<String> = active.iter().map(|(c, _, _)| c.id.clone()).collect();
        let stale: Vec<String> = self
            .layers
            .keys()
            .filter(|k| !active_ids.contains(*k))
            .cloned()
            .collect();
        for id in stale {
            if let Some(layer) = self.layers.remove(&id) {
                layer.stop.store(true, Ordering::Relaxed);
            }
        }

        let mut layer_error: Option<String> = None;

        for (clip, asset, source_time) in &active {
            let playing_flag = playing && asset.kind == MediaKind::Video;
            let speed = if asset.kind == MediaKind::Image {
                1.0
            } else {
                clip.speed()
            };
            let fit_cover = clip.fit_cover();
            let mut filter_parts = crate::effects::color_filters(clip);
            if let Some(chroma) = crate::effects::chroma_filter(clip) {
                filter_parts.insert(0, chroma);
            }
            if let Some(mask) = crate::effects::mask_filter(clip) {
                filter_parts.push(mask);
            }
            let extra_filters = filter_parts.join(",");
            let spawn_source = if asset.kind == MediaKind::Video {
                source_time.max(0.0)
            } else {
                0.0
            };
            let need_spawn = match self.layers.get(&clip.id) {
                None => true,
                Some(layer) => {
                    layer.spawned_path != asset.path
                        || layer.spawned_pw != pw
                        || layer.spawned_ph != ph
                        || layer.spawned_kind != asset.kind
                        || layer.spawned_playing != playing_flag
                        || (layer.spawned_speed - speed).abs() > 1e-4
                        || layer.spawned_fit != fit_cover
                        || layer.spawned_color != extra_filters
                        || (!playing_flag && (layer.spawned_source - spawn_source).abs() > 0.045)
                }
            };

            if need_spawn {
                if !playing_flag && self.last_paused_spawn.elapsed() < Duration::from_millis(55) {
                    ctx.request_repaint_after(Duration::from_millis(55));
                    continue;
                }
                let old_texture = if let Some(old) = self.layers.remove(&clip.id) {
                    old.stop.store(true, Ordering::Relaxed);
                    old.texture
                } else {
                    None
                };
                let remaining = (clip.end() - t).max(0.05) * speed;
                let spawned = spawn_preview_worker(
                    ctx.clone(),
                    asset.path.clone(),
                    asset.kind,
                    spawn_source,
                    remaining,
                    pw,
                    ph,
                    playing_flag,
                    speed,
                    fit_cover,
                    extra_filters.clone(),
                );
                if !playing_flag {
                    self.last_paused_spawn = Instant::now();
                }
                self.layers.insert(
                    clip.id.clone(),
                    LayerPreview {
                        shared: spawned.shared,
                        stop: spawned.stop,
                        _handle: spawned.handle,
                        texture: old_texture,
                        uploaded_version: 0,
                        spawned_path: asset.path.clone(),
                        spawned_playing: playing_flag,
                        spawned_source: spawn_source,
                        spawned_pw: pw,
                        spawned_ph: ph,
                        spawned_kind: asset.kind,
                        spawned_speed: speed,
                        spawned_fit: fit_cover,
                        spawned_color: extra_filters.clone(),
                    },
                );
            }
        }

        // Upload latest frames and draw layers.
        for (clip, _asset, _source_time) in &active {
            let Some(layer) = self.layers.get_mut(&clip.id) else {
                continue;
            };
            let (version, w, h, pixels_opt, err) = {
                let shared = layer.shared.lock().unwrap();
                (
                    shared.version,
                    shared.width,
                    shared.height,
                    if shared.version > layer.uploaded_version {
                        Some(shared.pixels.clone())
                    } else {
                        None
                    },
                    shared.error.clone(),
                )
            };
            if let Some(err) = err {
                if layer_error.is_none() {
                    layer_error = Some(err);
                }
            }
            if let Some(pixels) = pixels_opt {
                let image = ColorImage::from_rgba_unmultiplied([w, h], &pixels);
                match &mut layer.texture {
                    Some(tex) => tex.set(image, TextureOptions::LINEAR),
                    None => {
                        layer.texture = Some(ctx.load_texture(
                            format!("preview-{}", clip.id),
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                layer.uploaded_version = version;
            }
        }
        // Active cross-fade (xfade) transitions between adjacent main clips.
        let mut xfade_info: HashMap<String, (String, f64)> = HashMap::new();
        {
            let mut mains: Vec<&Clip> = self
                .project
                .clips
                .iter()
                .filter(|c| c.track == TrackId::Video)
                .collect();
            mains.sort_by(|a, b| {
                a.start
                    .partial_cmp(&b.start)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for pair in mains.windows(2) {
                let a = pair[0];
                let b = pair[1];
                if let Some(kind) = a.xfade.as_deref() {
                    if crate::effects::valid_xfade(kind) {
                        let overlap = a.start + a.duration - b.start;
                        if overlap > 0.02 && t >= b.start && t < a.start + a.duration {
                            let progress = ((t - b.start) / overlap).clamp(0.0, 1.0);
                            xfade_info.insert(b.id.clone(), (kind.to_string(), progress));
                        }
                    }
                }
            }
        }
        let stage_painter = painter.with_clip_rect(stage);
        for (clip, _asset, _source_time) in &active {
            if let Some(layer) = self.layers.get(&clip.id) {
                if let Some(tex) = &layer.texture {
                    let local = (t - clip.start).max(0.0);
                    let fade = crate::effects::fade_factor(clip, local);
                    let (trans_dx, trans_dy, trans_scale, trans_alpha) =
                        crate::effects::transition_transform(clip, local);
                    let (base_scale, base_px, base_py, base_rot, base_opacity) =
                        if clip.track == TrackId::Overlay {
                            clip.transform_at(local)
                        } else {
                            (1.0, 0.5, 0.5, 0.0, 1.0)
                        };
                    let mut factor = (fade * base_opacity * trans_alpha).clamp(0.0, 1.0);
                    let mut dx_f = trans_dx;
                    let mut dy_f = trans_dy;
                    let mut clip_painter = stage_painter.clone();
                    if let Some((kind, progress)) = xfade_info.get(&clip.id) {
                        let p = *progress as f32;
                        let pf = *progress;
                        match kind.as_str() {
                            "wipeleft" => {
                                let reveal = Rect::from_min_max(
                                    pos2(stage.right() - stage.width() * p, stage.top()),
                                    stage.max,
                                );
                                clip_painter = painter.with_clip_rect(stage.intersect(reveal));
                            }
                            "wiperight" => {
                                let reveal = Rect::from_min_max(
                                    stage.min,
                                    pos2(stage.left() + stage.width() * p, stage.bottom()),
                                );
                                clip_painter = painter.with_clip_rect(stage.intersect(reveal));
                            }
                            "wipeup" => {
                                let reveal = Rect::from_min_max(
                                    pos2(stage.left(), stage.bottom() - stage.height() * p),
                                    stage.max,
                                );
                                clip_painter = painter.with_clip_rect(stage.intersect(reveal));
                            }
                            "wipedown" => {
                                let reveal = Rect::from_min_max(
                                    stage.min,
                                    pos2(stage.right(), stage.top() + stage.height() * p),
                                );
                                clip_painter = painter.with_clip_rect(stage.intersect(reveal));
                            }
                            "slideleft" => dx_f += 1.0 - pf,
                            "slideright" => dx_f -= 1.0 - pf,
                            "slideup" => dy_f += 1.0 - pf,
                            "slidedown" => dy_f -= 1.0 - pf,
                            _ => factor *= pf,
                        }
                    }
                    let tint = Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (factor.clamp(0.0, 1.0) * 255.0).round() as u8,
                    );
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    let scale_t = (base_scale * trans_scale) as f32;
                    let rect_w = stage.width() * scale_t;
                    let rect_h = stage.height() * scale_t;
                    let left = stage.left()
                        + (stage.width() - rect_w) * base_px as f32
                        + dx_f as f32 * stage.width();
                    let top = stage.top()
                        + (stage.height() - rect_h) * base_py as f32
                        + dy_f as f32 * stage.height();
                    let rect = Rect::from_min_size(pos2(left, top), vec2(rect_w, rect_h));
                    let rot = base_rot as f32;
                    if rot.abs() < 0.01 {
                        clip_painter.image(tex.id(), rect, uv, tint);
                    } else {
                        let rad = rot.to_radians();
                        let (sin, cos) = rad.sin_cos();
                        let center = rect.center();
                        let corners = [
                            rect.left_top(),
                            rect.right_top(),
                            rect.right_bottom(),
                            rect.left_bottom(),
                        ];
                        let uvs = [
                            pos2(0.0, 0.0),
                            pos2(1.0, 0.0),
                            pos2(1.0, 1.0),
                            pos2(0.0, 1.0),
                        ];
                        let mut mesh = egui::Mesh::with_texture(tex.id());
                        for (i, corner) in corners.iter().enumerate() {
                            let v = *corner - center;
                            let rotated = pos2(
                                center.x + v.x * cos - v.y * sin,
                                center.y + v.x * sin + v.y * cos,
                            );
                            mesh.vertices.push(egui::epaint::Vertex {
                                pos: rotated,
                                uv: uvs[i],
                                color: tint,
                            });
                        }
                        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                        clip_painter.add(egui::Shape::mesh(mesh));
                    }
                }
            }
        }

        // Text and caption overlays rendered directly with egui.
        let mut text_drawn = false;
        for clip in self
            .project
            .clips
            .iter()
            .filter(|c| c.is_text_like() && t >= c.start && t < c.end())
        {
            let text = clip.text.clone().unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            text_drawn = true;
            let rgb = clip
                .color
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or([255, 255, 255]);
            let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let is_caption = clip.track == TrackId::Caption;
            let default_size = if is_caption {
                self.project.height as f64 * 0.045
            } else {
                self.project.height as f64 * 0.07
            };
            let logical_size = clip.font_size.unwrap_or(default_size) as f32;
            let font_size = (logical_size * scale).max(4.0);
            let galley = painter.layout(
                text,
                FontId::new(font_size, FontFamily::Proportional),
                color,
                stage.width() * 0.9,
            );
            let default_y = if is_caption { 0.86 } else { 0.82 };
            let center = pos2(
                stage.left() + (clip.x.unwrap_or(0.5) as f32) * stage.width(),
                stage.top() + (clip.y.unwrap_or(default_y) as f32) * stage.height(),
            );
            let pos = center - galley.size() / 2.0;
            let background = clip.background.unwrap_or(is_caption);
            if background {
                let pad = (font_size * 0.22).max(3.0);
                let bg_rect = Rect::from_min_size(
                    pos - vec2(pad, pad * 0.55),
                    galley.size() + vec2(pad * 2.0, pad * 1.1),
                );
                painter.rect_filled(bg_rect, 4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 165));
            }
            if clip.bold.unwrap_or(false) {
                painter.galley(pos + vec2(0.8, 0.0), galley.clone(), color);
            }
            painter.galley(pos, galley, color);
        }

        if let Some(sel) = &self.selected {
            if let Some(clip) = self.project.clip(sel) {
                if clip.is_text_like() && t >= clip.start && t < clip.end() {
                    let r = self.text_clip_rect(clip, stage).expand(10.0);
                    painter.rect_stroke(r, 4.0_f32, Stroke::new(1.5_f32, COL_ACCENT));
                }
            }
        }

        if let Some(err) = layer_error {
            painter.text(
                pos2(rect.center().x, rect.bottom() - 14.0),
                Align2::CENTER_CENTER,
                err,
                FontId::proportional(11.0),
                COL_DANGER,
            );
        }

        if active.is_empty() && !text_drawn {
            if self.project.assets.is_empty() && self.project.clips.is_empty() {
                let center = stage.center();
                let logo_rect =
                    Rect::from_center_size(pos2(center.x, center.y - 66.0), vec2(86.0, 86.0));
                painter.image(
                    self.logo.id(),
                    logo_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 245),
                );
                painter.text(
                    pos2(center.x, center.y + 4.0),
                    Align2::CENTER_CENTER,
                    "Comece seu próximo vídeo",
                    FontId::proportional(18.0),
                    Color32::from_rgb(238, 241, 250),
                );
                painter.text(
                    pos2(center.x, center.y + 29.0),
                    Align2::CENTER_CENTER,
                    "Importe mídias no painel esquerdo ou arraste e solte arquivos aqui",
                    FontId::proportional(11.5),
                    COL_MUTED,
                );
                painter.text(
                    pos2(center.x, center.y + 52.0),
                    Align2::CENTER_CENTER,
                    "MP4 · MOV · MKV · WEBM · MP3 · WAV · PNG · JPG",
                    FontId::proportional(9.5),
                    Color32::from_rgb(85, 95, 118),
                );
            } else {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Arraste mídia do painel esquerdo para a timeline",
                    FontId::proportional(12.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 70),
                );
            }
        }

        // Badge (rounded pill)
        let badge = format!(
            "{}×{} · {} fps",
            self.project.width,
            self.project.height,
            if (self.project.fps.fract()).abs() < 1e-6 {
                format!("{:.0}", self.project.fps)
            } else {
                format!("{:.2}", self.project.fps)
            }
        );
        let badge_galley = painter.layout_no_wrap(
            badge,
            FontId::proportional(10.0),
            Color32::from_rgb(168, 178, 202),
        );
        let badge_rect = Rect::from_min_size(
            pos2(rect.left() + 10.0, rect.top() + 10.0),
            badge_galley.size() + vec2(16.0, 8.0),
        );
        painter.rect_filled(
            badge_rect,
            7.0,
            Color32::from_rgba_unmultiplied(9, 11, 17, 205),
        );
        painter.rect_stroke(
            badge_rect,
            7.0_f32,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
        );
        painter.galley(
            badge_rect.min + vec2(8.0, 4.0),
            badge_galley,
            Color32::from_rgb(168, 178, 202),
        );
    }

    // ------------------------------------------------------------------
    // Panels
    // ------------------------------------------------------------------

    fn ui_top(&mut self, ctx: &Context) {
        let mut new_clicked = false;
        let mut open_clicked = false;
        let mut save_clicked = false;
        let mut export_clicked = false;
        let mut recent_clicked = false;
        let mut update_clicked = false;
        let mut help_clicked = false;
        let exporting = self.export_rx.is_some();
        let update_version = self.update_available.as_ref().map(|i| i.version.clone());
        let current_version = update::current_version();
        let ffmpeg_ok = self.ffmpeg_ok;
        let can_export = self.total() > 0.0;
        let dirty = self.is_dirty();

        egui::TopBottomPanel::top("topbar")
            .exact_height(50.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(4.0);
                    let logo_rect = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover()).0;
                    ui.painter().image(
                        self.logo.id(),
                        logo_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("OpenReel")
                            .strong()
                            .size(14.0)
                            .color(COL_TEXT),
                    );
                    ui.label(
                        RichText::new("/")
                            .size(12.0)
                            .color(Color32::from_rgb(72, 78, 100)),
                    );
                    let mut name = self.project.name.clone();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut name)
                                .desired_width(205.0)
                                .frame(false)
                                .hint_text("Nome do projeto"),
                        )
                        .changed()
                    {
                        self.project.name = name;
                    }
                    if dirty {
                        ui.label(RichText::new("● não salvo").size(10.0).color(COL_MUTED));
                    } else if self.project_path.is_some() {
                        ui.label(
                            RichText::new("✓ salvo")
                                .size(10.0)
                                .color(Color32::from_rgb(108, 125, 150)),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let export_btn = egui::Button::new(
                            RichText::new(if exporting {
                                "Exportando…"
                            } else {
                                "Exportar"
                            })
                            .strong()
                            .color(Color32::WHITE)
                            .size(12.0),
                        )
                        .fill(COL_ACCENT)
                        .stroke(Stroke::NONE)
                        .min_size(vec2(90.0, 30.0));
                        if ui
                            .add_enabled(can_export && !exporting, export_btn)
                            .on_hover_text("Exportar vídeo/áudio/GIF via FFmpeg")
                            .clicked()
                        {
                            export_clicked = true;
                        }
                        for (label, action) in [
                            ("Salvar", &mut save_clicked),
                            ("Abrir", &mut open_clicked),
                            ("Novo", &mut new_clicked),
                        ] {
                            let btn =
                                egui::Button::new(RichText::new(label).size(11.5).color(COL_TEXT))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(56.0, 28.0));
                            if ui.add(btn).clicked() {
                                *action = true;
                            }
                        }
                        if !self.recent_projects.is_empty() {
                            let btn = egui::Button::new(
                                RichText::new("Recentes").size(11.5).color(COL_TEXT),
                            )
                            .fill(COL_PANEL_3)
                            .stroke(Stroke::new(1.0_f32, COL_BORDER))
                            .min_size(vec2(68.0, 28.0));
                            if ui.add(btn).on_hover_text("Abrir projeto recente").clicked() {
                                recent_clicked = true;
                            }
                        }
                        let help_btn = egui::Button::new(
                            RichText::new("?").strong().size(12.0).color(COL_TEXT),
                        )
                        .fill(COL_PANEL_3)
                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                        .min_size(vec2(28.0, 28.0));
                        if ui
                            .add(help_btn)
                            .on_hover_text("Ajuda, atalhos e sobre (F1)")
                            .clicked()
                        {
                            help_clicked = true;
                        }
                        if let Some(version) = &update_version {
                            let btn = egui::Button::new(
                                RichText::new(format!("⬆ Atualização v{version}"))
                                    .strong()
                                    .color(Color32::from_rgb(6, 26, 20))
                                    .size(10.5),
                            )
                            .fill(COL_SUCCESS)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(142.0, 28.0));
                            if ui
                                .add(btn)
                                .on_hover_text("Nova versão disponível — clique para atualizar")
                                .clicked()
                            {
                                update_clicked = true;
                            }
                        }
                        let version_btn = egui::Button::new(
                            RichText::new(format!("v{current_version}"))
                                .size(10.5)
                                .color(COL_MUTED),
                        )
                        .fill(COL_PANEL_3)
                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                        .min_size(vec2(54.0, 28.0));
                        if ui
                            .add(version_btn)
                            .on_hover_text("Verificar atualizações no GitHub")
                            .clicked()
                        {
                            update_clicked = true;
                        }
                        if !ffmpeg_ok {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⚠ FFmpeg ausente")
                                            .strong()
                                            .color(Color32::from_rgb(40, 22, 4))
                                            .size(10.5),
                                    )
                                    .fill(COL_WARN)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(118.0, 28.0)),
                                )
                                .on_hover_text("FFmpeg é necessário para importar e exportar")
                                .clicked()
                            {
                                self.show_ffmpeg_help = true;
                            }
                        }
                        ui.label(
                            RichText::new("● Local")
                                .size(10.0)
                                .color(Color32::from_rgb(118, 132, 156)),
                        );
                    });
                });
            });

        if new_clicked {
            self.request_new();
        }
        if open_clicked {
            self.request_open();
        }
        if save_clicked {
            self.save_project();
        }
        if export_clicked {
            self.export_dialog_open = true;
        }
        if recent_clicked {
            self.show_recent = true;
        }
        if help_clicked {
            self.show_help = true;
        }
        if update_clicked {
            self.show_update = true;
            if self.update_info.is_none() && !self.update_checking {
                self.start_update_check(ctx);
            }
        }
    }

    fn ui_left(&mut self, ctx: &Context) {
        let mut import_clicked = false;
        let mut add_asset: Option<(usize, Option<TrackId>)> = None;
        let mut add_preset: Option<TextPreset> = None;
        let mut add_caption = false;
        let mut import_srt = false;
        let mut export_srt = false;
        let mut select_caption: Option<(String, f64)> = None;
        let mut new_tab = self.browser_tab;
        let mut auto_start = false;
        let mut auto_cancel = false;
        let mut auto_quality_sel: Option<autocaption::Quality> = None;
        let mut auto_language_sel: Option<autocaption::Language> = None;

        egui::SidePanel::left("media_panel")
            .exact_width(252.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let tabs = [
                        (BrowserTab::Media, "Mídia"),
                        (BrowserTab::Text, "Texto"),
                        (BrowserTab::Captions, "Legendas"),
                    ];
                    let w = (ui.available_width() - 12.0) / 3.0;
                    for (tab, label) in tabs {
                        let selected = self.browser_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .size(11.5)
                                .color(if selected { COL_TEXT } else { COL_MUTED }),
                        )
                        .fill(if selected { COL_ACCENT_SOFT } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if selected {
                                COL_ACCENT
                            } else {
                                Color32::TRANSPARENT
                            },
                        ))
                        .min_size(vec2(w, 30.0));
                        if ui.add(btn).clicked() {
                            new_tab = tab;
                        }
                    }
                });
                ui.separator();

                match self.browser_tab {
                    BrowserTab::Media => {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("＋ Importar mídia")
                                        .strong()
                                        .color(Color32::WHITE)
                                        .size(12.0),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(ui.available_width(), 30.0)),
                            )
                            .on_hover_text("Ou arraste e solte arquivos na janela")
                            .clicked()
                        {
                            import_clicked = true;
                        }
                        ui.add_space(2.0);
                        ScrollArea::vertical()
                            .id_salt("media_scroll")
                            .show(ui, |ui| {
                                if self.project.assets.is_empty() {
                                    ui.add_space(10.0);
                                    egui::Frame::default()
                                        .fill(COL_PANEL_3)
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                                        ))
                                        .show(ui, |ui| {
                                            ui.add_space(18.0);
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new("Solte arquivos aqui")
                                                        .strong()
                                                        .size(12.5)
                                                        .color(COL_TEXT),
                                                );
                                                ui.add_space(4.0);
                                                ui.label(
                                                    RichText::new(
                                                        "Vídeos, imagens e áudios do seu computador",
                                                    )
                                                    .size(10.5)
                                                    .color(COL_MUTED),
                                                );
                                                ui.add_space(2.0);
                                                ui.label(
                                                    RichText::new(
                                                        "ou use o botão Importar mídia acima",
                                                    )
                                                    .size(9.5)
                                                    .color(Color32::from_rgb(105, 115, 138)),
                                                );
                                            });
                                            ui.add_space(18.0);
                                        });
                                }

                                for (i, asset) in self.project.assets.iter().enumerate() {
                                    egui::Frame::group(ui.style())
                                        .fill(COL_PANEL_2)
                                        .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 14)))
                                        .show(ui, |ui| {
                                            let thumb_size = vec2(ui.available_width(), 100.0);
                                            let (rect, _) =
                                                ui.allocate_exact_size(thumb_size, Sense::hover());
                                            let p = ui.painter_at(rect);
                                            p.rect_filled(rect, 6.0, COL_PANEL_3);
                                            let tex_opt = self
                                                .thumbnails
                                                .get(&asset.id)
                                                .and_then(|t| t.as_ref());
                                            if let Some(tex) = tex_opt {
                                                let scale = (rect.width() / THUMB_W as f32)
                                                    .min(rect.height() / THUMB_H as f32);
                                                let size = vec2(
                                                    THUMB_W as f32 * scale,
                                                    THUMB_H as f32 * scale,
                                                );
                                                let img_rect =
                                                    Rect::from_center_size(rect.center(), size);
                                                p.image(
                                                    tex.id(),
                                                    img_rect,
                                                    Rect::from_min_max(
                                                        pos2(0.0, 0.0),
                                                        pos2(1.0, 1.0),
                                                    ),
                                                    Color32::WHITE,
                                                );
                                            } else {
                                                p.text(
                                                    rect.center(),
                                                    Align2::CENTER_CENTER,
                                                    asset.kind.label().to_uppercase(),
                                                    FontId::proportional(11.0),
                                                    track_color(match asset.kind {
                                                        MediaKind::Video => TrackId::Video,
                                                        MediaKind::Image => TrackId::Overlay,
                                                        MediaKind::Audio => TrackId::Audio,
                                                    }),
                                                );
                                            }
                                            p.text(
                                                pos2(rect.left() + 6.0, rect.bottom() - 11.0),
                                                Align2::LEFT_CENTER,
                                                asset.kind.label(),
                                                FontId::proportional(9.5),
                                                Color32::from_rgb(229, 233, 244),
                                            );

                                            let display_name: String =
                                                if asset.name.chars().count() > 28 {
                                                    let mut s: String =
                                                        asset.name.chars().take(27).collect();
                                                    s.push('…');
                                                    s
                                                } else {
                                                    asset.name.clone()
                                                };
                                            ui.label(
                                                RichText::new(display_name).strong().size(11.5),
                                            );
                                            let sub = match asset.kind {
                                                MediaKind::Image => {
                                                    if asset.width > 0 && asset.height > 0 {
                                                        format!("{}×{}", asset.width, asset.height)
                                                    } else {
                                                        "Imagem".to_string()
                                                    }
                                                }
                                                MediaKind::Video => format!(
                                                    "{} · {}×{}",
                                                    format_duration(asset.duration),
                                                    asset.width,
                                                    asset.height
                                                ),
                                                MediaKind::Audio => format_duration(asset.duration),
                                            };
                                            ui.label(RichText::new(sub).size(10.0).color(COL_MUTED));

                                            match asset.kind {
                                                MediaKind::Audio => {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("＋ Áudio").size(11.0),
                                                            )
                                                            .min_size(vec2(
                                                                ui.available_width(),
                                                                25.0,
                                                            )),
                                                        )
                                                        .clicked()
                                                    {
                                                        add_asset = Some((i, None));
                                                    }
                                                }
                                                MediaKind::Video | MediaKind::Image => {
                                                    let bw = (ui.available_width() - 4.0) / 2.0;
                                                    ui.horizontal(|ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new("＋ Principal")
                                                                        .size(10.5),
                                                                )
                                                                .min_size(vec2(bw, 25.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            add_asset =
                                                                Some((i, Some(TrackId::Video)));
                                                        }
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new("＋ Overlay")
                                                                        .size(10.5),
                                                                )
                                                                .min_size(vec2(bw, 25.0)),
                                                            )
                                                            .clicked()
                                                        {
                                                            add_asset =
                                                                Some((i, Some(TrackId::Overlay)));
                                                        }
                                                    });
                                                }
                                            }
                                        });
                                    ui.add_space(4.0);
                                }
                                if !self.project.assets.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "Vídeos vão para a trilha principal ou overlay; músicas vão para áudio no playhead.",
                                        )
                                        .size(10.0)
                                        .color(COL_MUTED),
                                    );
                                }
                            });
                    }
                    BrowserTab::Text => {
                        ScrollArea::vertical()
                            .id_salt("text_scroll")
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Clique para adicionar no playhead")
                                        .size(10.5)
                                        .color(COL_MUTED),
                                );
                                ui.add_space(2.0);
                                for preset in TextPreset::ALL {
                                    let (label, size, bold, color) = match preset {
                                        TextPreset::Plain => ("Texto", 13.0, false, COL_TEXT),
                                        TextPreset::Title => ("Título", 19.0, true, COL_TEXT),
                                        TextPreset::Label => (
                                            "Etiqueta",
                                            11.0,
                                            false,
                                            Color32::from_rgb(255, 214, 10),
                                        ),
                                        TextPreset::Highlight => (
                                            "Destaque",
                                            14.0,
                                            true,
                                            Color32::from_rgb(255, 214, 10),
                                        ),
                                        TextPreset::Neon => (
                                            "Neon",
                                            17.0,
                                            true,
                                            Color32::from_rgb(34, 211, 238),
                                        ),
                                    };
                                    let mut rich =
                                        RichText::new(label).size(size).color(color);
                                    if bold {
                                        rich = rich.strong();
                                    }
                                    let btn = egui::Button::new(rich)
                                        .fill(COL_PANEL_3)
                                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                        .min_size(vec2(ui.available_width(), 58.0));
                                    if ui.add(btn).clicked() {
                                        add_preset = Some(preset);
                                    }
                                    ui.add_space(2.0);
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Edite as palavras, a cor e a posição no inspetor. Arraste o clipe na timeline para mudar o tempo.",
                                    )
                                    .size(10.0)
                                    .color(COL_MUTED),
                                );
                            });
                    }
                    BrowserTab::Captions => {
                        ScrollArea::vertical()
                            .id_salt("captions_scroll")
                            .show(ui, |ui| {
                                let caption_count = self.project.caption_clips().count();
                                ui.label(
                                    RichText::new(format!(
                                        "{caption_count} legenda(s) na timeline"
                                    ))
                                    .size(10.5)
                                    .color(COL_MUTED),
                                );
                                ui.add_space(2.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("＋ Adicionar legenda").size(11.5),
                                        )
                                        .min_size(vec2(ui.available_width(), 26.0)),
                                    )
                                    .clicked()
                                {
                                    add_caption = true;
                                }
                                ui.horizontal(|ui| {
                                    let bw = (ui.available_width() - 4.0) / 2.0;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Importar SRT").size(11.0),
                                            )
                                            .min_size(vec2(bw, 25.0)),
                                        )
                                        .clicked()
                                    {
                                        import_srt = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Exportar SRT").size(11.0),
                                            )
                                            .min_size(vec2(bw, 25.0)),
                                        )
                                        .clicked()
                                    {
                                        export_srt = true;
                                    }
                                });
                                ui.add_space(6.0);
                                ui.separator();
                                ui.label(
                                    RichText::new("LEGENDAS AUTOMÁTICAS (WHISPER LOCAL)")
                                        .strong()
                                        .size(10.0)
                                        .color(COL_MUTED),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    for q in autocaption::Quality::ALL {
                                        if choice_button(
                                            ui,
                                            q.label(),
                                            self.auto_quality == q,
                                        ) {
                                            auto_quality_sel = Some(q);
                                        }
                                    }
                                });
                                let mut lang = self.auto_language;
                                egui::ComboBox::from_id_salt("whisper_lang")
                                    .selected_text(lang.label())
                                    .show_ui(ui, |ui| {
                                        for l in autocaption::Language::ALL {
                                            ui.selectable_value(&mut lang, l, l.label());
                                        }
                                    });
                                if lang != self.auto_language {
                                    auto_language_sel = Some(lang);
                                }
                                if self.autocaption_busy {
                                    let bar_w = ui.available_width();
                                    let (bar_rect, _) =
                                        ui.allocate_exact_size(vec2(bar_w, 7.0), Sense::hover());
                                    let painter = ui.painter();
                                    painter.rect_filled(bar_rect, 4.0, COL_PANEL_3);
                                    let fill_w =
                                        bar_rect.width() * self.autocaption_progress.clamp(0.0, 1.0);
                                    painter.rect_filled(
                                        Rect::from_min_size(
                                            bar_rect.min,
                                            vec2(fill_w, bar_rect.height()),
                                        ),
                                        4.0,
                                        COL_ACCENT,
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {:.0}%",
                                            self.autocaption_status,
                                            self.autocaption_progress * 100.0
                                        ))
                                        .size(10.0)
                                        .color(COL_MUTED),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Cancelar geração").size(10.5),
                                            )
                                            .min_size(vec2(ui.available_width(), 26.0)),
                                        )
                                        .clicked()
                                    {
                                        auto_cancel = true;
                                    }
                                } else {
                                    let btn = egui::Button::new(
                                        RichText::new("✨ Gerar legendas automáticas")
                                            .strong()
                                            .color(Color32::WHITE)
                                            .size(11.0),
                                    )
                                    .fill(COL_ACCENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(ui.available_width(), 27.0));
                                    if ui.add(btn).clicked() {
                                        auto_start = true;
                                    }
                                    ui.label(
                                        RichText::new(
                                            "Processa o áudio da timeline localmente com whisper.cpp. O modelo é baixado na primeira vez; substitui as legendas atuais.",
                                        )
                                        .size(9.5)
                                        .color(COL_MUTED),
                                    );
                                }
                                ui.add_space(4.0);
                                ui.separator();
                                if caption_count == 0 {
                                    ui.label(
                                        RichText::new(
                                            "Crie legendas no playhead ou importe um arquivo .srt. O estilo (cor, tamanho, fundo e posição) fica no inspetor.",
                                        )
                                        .size(10.0)
                                        .color(COL_MUTED),
                                    );
                                }
                                let mut caps: Vec<Clip> =
                                    self.project.caption_clips().cloned().collect();
                                caps.sort_by(|a, b| {
                                    a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)
                                });
                                for cap in caps {
                                    let selected =
                                        self.selected.as_deref() == Some(cap.id.as_str());
                                    let text = cap
                                        .text
                                        .clone()
                                        .unwrap_or_default()
                                        .replace('\n', " ");
                                    let preview: String = if text.chars().count() > 42 {
                                        let mut s: String = text.chars().take(41).collect();
                                        s.push('…');
                                        s
                                    } else {
                                        text
                                    };
                                    let label = format!(
                                        "{} → {}\n{}",
                                        crate::captions::format_timestamp(cap.start),
                                        crate::captions::format_timestamp(cap.end()),
                                        preview
                                    );
                                    let btn = egui::Button::new(
                                        RichText::new(label)
                                            .size(10.5)
                                            .color(if selected { COL_TEXT } else { COL_MUTED }),
                                    )
                                    .fill(if selected {
                                        COL_ACCENT_SOFT
                                    } else {
                                        COL_PANEL_2
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if selected { COL_ACCENT } else { COL_BORDER },
                                    ))
                                    .min_size(vec2(ui.available_width(), 42.0));
                                    if ui.add(btn).clicked() {
                                        select_caption = Some((cap.id.clone(), cap.start));
                                    }
                                    ui.add_space(2.0);
                                }
                            });
                    }
                }
            });

        self.browser_tab = new_tab;
        if import_clicked {
            self.import_media();
        }
        if let Some((i, track)) = add_asset {
            self.add_asset_to_timeline(i, track);
        }
        if let Some(preset) = add_preset {
            self.add_text_preset(preset);
        }
        if add_caption {
            self.add_caption_at_playhead();
        }
        if import_srt {
            self.import_srt();
        }
        if export_srt {
            self.export_srt();
        }
        if let Some((id, start)) = select_caption {
            self.selected = Some(id);
            self.browser_tab = BrowserTab::Captions;
            self.seek(start);
        }
        if let Some(q) = auto_quality_sel {
            self.auto_quality = q;
        }
        if let Some(l) = auto_language_sel {
            self.auto_language = l;
        }
        if auto_cancel {
            if let Some(flag) = &self.autocaption_cancel {
                flag.store(true, Ordering::Relaxed);
                self.autocaption_status = "Cancelando…".into();
            }
        }
        if auto_start {
            self.start_autocaption();
        }
    }

    fn ui_right(&mut self, ctx: &Context) {
        egui::SidePanel::right("inspector_panel")
            .exact_width(282.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("INSPETOR")
                        .strong()
                        .size(11.0)
                        .color(COL_MUTED),
                );
                ScrollArea::vertical()
                    .id_salt("inspector_scroll")
                    .show(ui, |ui| {
                        let selected = self
                            .selected
                            .as_ref()
                            .and_then(|id| self.project.clip(id).cloned());
                        if let Some(clip) = selected {
                            self.inspector_clip_ui(ui, &clip);
                        } else {
                            self.inspector_project_ui(ui);
                        }
                    });
            });
    }

    fn inspector_project_ui(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("FORMATO DO PROJETO")
                .strong()
                .size(10.0)
                .color(COL_MUTED),
        );
        let presets = [
            ("16:9 · 1080p", 1920u32, 1080u32),
            ("9:16 · Vertical", 1080, 1920),
            ("1:1 · Quadrado", 1080, 1080),
            ("16:9 · 720p", 1280, 720),
        ];
        ui.columns(2, |cols| {
            for (idx, (label, w, h)) in presets.iter().enumerate() {
                let col = &mut cols[idx % 2];
                let active = self.project.width == *w && self.project.height == *h;
                let btn = egui::Button::new(RichText::new(*label).size(10.0).color(if active {
                    Color32::WHITE
                } else {
                    COL_TEXT
                }))
                .fill(if active { COL_ACCENT_SOFT } else { COL_PANEL_3 })
                .stroke(Stroke::new(
                    1.0_f32,
                    if active { COL_ACCENT } else { COL_BORDER },
                ));
                if col.add_sized([col.available_width(), 25.0], btn).clicked() {
                    let mut next = self.project.clone();
                    next.width = *w;
                    next.height = *h;
                    self.commit(next);
                }
            }
        });

        let mut width = self.project.width;
        let mut height = self.project.height;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Largura").size(11.0).color(COL_MUTED));
            if ui
                .add(egui::DragValue::new(&mut width).range(240..=7680))
                .changed()
            {
                let mut next = self.project.clone();
                next.width = width.max(240);
                self.commit(next);
            }
            ui.label(RichText::new("Altura").size(11.0).color(COL_MUTED));
            if ui
                .add(egui::DragValue::new(&mut height).range(240..=7680))
                .changed()
            {
                let mut next = self.project.clone();
                next.height = height.max(240);
                self.commit(next);
            }
        });

        let mut fps = self.project.fps;
        ui.label(RichText::new("Taxa de quadros").size(11.0).color(COL_MUTED));
        egui::ComboBox::from_id_salt("fps_combo")
            .selected_text(format!("{:.0} fps", fps))
            .show_ui(ui, |ui| {
                for option in [24.0_f64, 25.0, 30.0, 50.0, 60.0] {
                    ui.selectable_value(&mut fps, option, format!("{:.0} fps", option));
                }
            });
        if (fps - self.project.fps).abs() > 0.001 {
            let mut next = self.project.clone();
            next.fps = fps;
            self.commit(next);
        }
        if let Some(path) = &self.project_path {
            ui.label(
                RichText::new(format!(
                    "Arquivo: {}",
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ))
                .size(10.0)
                .color(COL_MUTED),
            );
        }

        ui.separator();
        ui.label(RichText::new("ÁUDIO").strong().size(10.0).color(COL_MUTED));
        let duck_on = self.project.auto_duck == Some(true);
        let duck_label = if duck_on {
            "Ducking automático · ligado"
        } else {
            "Ducking automático · desligado"
        };
        if small_toggle(ui, duck_label, duck_on) {
            let mut next = self.project.clone();
            next.auto_duck = if duck_on { None } else { Some(true) };
            self.commit(next);
        }
        ui.label(
            RichText::new(
                "Abaixa clipes da trilha Áudio para 35% enquanto clipes de Vídeo/Overlay com som estiverem ativos. Aplicado no preview, exportação e transcrição.",
            )
            .size(9.5)
            .color(COL_MUTED),
        );
        ui.separator();
        ui.label(RichText::new("RESUMO").strong().size(10.0).color(COL_MUTED));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Duração").color(COL_MUTED).size(11.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format_time(self.total())).strong().size(11.5));
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Clipes").color(COL_MUTED).size(11.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(self.project.clips.len().to_string())
                        .strong()
                        .size(11.5),
                );
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mídias").color(COL_MUTED).size(11.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(self.project.assets.len().to_string())
                        .strong()
                        .size(11.5),
                );
            });
        });

        ui.separator();
        ui.label(
            RichText::new(
                "Selecione um clipe na timeline para ajustar duração, velocidade, volume, fades, texto e legendas. Arraste as bordas dos clipes para cortar e o playhead para navegar.",
            )
            .size(10.0)
            .color(COL_MUTED),
        );
    }

    fn inspector_clip_ui(&mut self, ui: &mut Ui, original: &Clip) {
        let mut updated = original.clone();
        let mut changed = false;
        let mut split_clicked = false;
        let mut delete_clicked = false;
        let mut xfade_action: Option<(Option<String>, f64)> = None;

        ui.label(
            RichText::new(original.track.label().to_uppercase())
                .strong()
                .size(10.0)
                .color(COL_MUTED),
        );
        let title = if original.is_text_like() {
            original
                .text
                .clone()
                .unwrap_or_else(|| "Texto".into())
                .replace('\n', " ")
        } else {
            self.project
                .asset(&original.asset_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "Mídia".into())
        };
        let title: String = if title.chars().count() > 34 {
            let mut s: String = title.chars().take(33).collect();
            s.push('…');
            s
        } else {
            title
        };
        ui.label(RichText::new(title).strong().size(12.5).color(COL_TEXT));

        ui.separator();
        ui.label(RichText::new("Tempo").strong().size(11.0).color(COL_MUTED));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Início").size(11.0).color(COL_MUTED));
            let mut start = updated.start;
            if ui
                .add(
                    egui::DragValue::new(&mut start)
                        .speed(0.05)
                        .range(0.0..=1_000_000.0),
                )
                .changed()
            {
                updated.start = round2(start.max(0.0));
                changed = true;
            }
            ui.label(RichText::new("Duração").size(11.0).color(COL_MUTED));
            let mut dur = updated.duration;
            if ui
                .add(
                    egui::DragValue::new(&mut dur)
                        .speed(0.05)
                        .range(0.1..=1_000_000.0),
                )
                .changed()
            {
                updated.duration = round2(dur.max(0.1));
                changed = true;
            }
        });
        if !original.is_text_like() && original.track != TrackId::Overlay {
            ui.label(
                RichText::new(format!(
                    "Entrada na mídia: {} · velocidade {:.2}×",
                    format_duration(original.in_point),
                    original.speed()
                ))
                .size(10.0)
                .color(COL_MUTED),
            );
        }

        if original.is_text_like() {
            let is_caption = original.track == TrackId::Caption;
            ui.separator();
            ui.label(
                RichText::new(if is_caption { "Legenda" } else { "Texto" })
                    .strong()
                    .size(11.0)
                    .color(COL_MUTED),
            );
            let mut text = updated.text.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::multiline(&mut text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Digite o texto…"),
                )
                .changed()
            {
                updated.text = Some(text);
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tamanho").size(11.0).color(COL_MUTED));
                let default_size = if is_caption {
                    self.project.height as f64 * 0.045
                } else {
                    self.project.height as f64 * 0.07
                };
                let mut size = updated.font_size.unwrap_or(default_size);
                if ui
                    .add(
                        egui::DragValue::new(&mut size)
                            .speed(0.5)
                            .range(8.0..=500.0),
                    )
                    .changed()
                {
                    updated.font_size = Some(size.max(8.0));
                    changed = true;
                }
                let bold = updated.bold.unwrap_or(false);
                if small_toggle(ui, "B", bold) {
                    updated.bold = Some(!bold);
                    changed = true;
                }
                let bg = updated.background.unwrap_or(is_caption);
                if small_toggle(ui, "Fundo", bg) {
                    updated.background = Some(!bg);
                    changed = true;
                }
            });

            ui.label(RichText::new("Cor").size(11.0).color(COL_MUTED));
            let current_color = updated.color.clone().unwrap_or_else(|| "#ffffff".into());
            ui.horizontal_wrapped(|ui| {
                for hex in CAPTION_COLORS {
                    let selected = current_color.eq_ignore_ascii_case(hex);
                    let btn = egui::Button::new("")
                        .fill(color32_from_hex(hex))
                        .stroke(Stroke::new(
                            if selected { 2.0_f32 } else { 1.0_f32 },
                            if selected {
                                Color32::from_rgb(129, 140, 248)
                            } else {
                                COL_BORDER
                            },
                        ))
                        .min_size(vec2(21.0, 21.0));
                    if ui.add(btn).clicked() {
                        updated.color = Some(hex.to_string());
                        changed = true;
                    }
                }
                let mut rgb = parse_hex_color(&current_color).unwrap_or([255, 255, 255]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    updated.color = Some(to_hex_color(rgb));
                    changed = true;
                }
            });

            if is_caption {
                ui.label(RichText::new("Posição").size(11.0).color(COL_MUTED));
                let current_pos =
                    CaptionPosition::from_y(updated.y.unwrap_or(CaptionPosition::Bottom.y()));
                ui.horizontal(|ui| {
                    for pos in CaptionPosition::ALL {
                        if choice_button(ui, pos.label(), current_pos == pos) {
                            updated.y = Some(pos.y());
                            updated.x = Some(0.5);
                            changed = true;
                        }
                    }
                });
            } else {
                let mut x = updated.x.unwrap_or(0.5);
                if ui
                    .add(egui::Slider::new(&mut x, 0.0..=1.0).text("X"))
                    .changed()
                {
                    updated.x = Some(x);
                    changed = true;
                }
                let mut y = updated.y.unwrap_or(0.82);
                if ui
                    .add(egui::Slider::new(&mut y, 0.0..=1.0).text("Y"))
                    .changed()
                {
                    updated.y = Some(y);
                    changed = true;
                }
            }
        }

        let asset = self.project.asset(&original.asset_id).cloned();
        let has_audio = asset.as_ref().map(|a| a.has_audio).unwrap_or(false);
        let is_video = asset
            .as_ref()
            .map(|a| a.kind == MediaKind::Video)
            .unwrap_or(false);
        let is_image = asset
            .as_ref()
            .map(|a| a.kind == MediaKind::Image)
            .unwrap_or(false);
        let show_speed = match original.track {
            TrackId::Video => is_video,
            TrackId::Overlay => is_video,
            TrackId::Audio => !is_image,
            _ => false,
        };

        if show_speed {
            ui.separator();
            ui.label(
                RichText::new("Velocidade")
                    .strong()
                    .size(11.0)
                    .color(COL_MUTED),
            );
            let speed = updated.speed();
            let mut new_speed: Option<f64> = None;
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new("−").min_size(vec2(26.0, 24.0)))
                    .clicked()
                {
                    new_speed = Some((speed - 0.05).clamp(0.1, 8.0));
                }
                ui.label(
                    RichText::new(format!("{speed:.2}×"))
                        .strong()
                        .size(12.0)
                        .monospace(),
                );
                if ui
                    .add(egui::Button::new("+").min_size(vec2(26.0, 24.0)))
                    .clicked()
                {
                    new_speed = Some((speed + 0.05).clamp(0.1, 8.0));
                }
            });
            ui.horizontal_wrapped(|ui| {
                for preset in [0.25_f64, 0.5, 1.0, 1.5, 2.0, 4.0] {
                    let label = if (preset - preset.round()).abs() < 1e-6 {
                        format!("{preset:.0}×")
                    } else {
                        format!("{preset:.2}×")
                    };
                    if choice_button(ui, &label, (speed - preset).abs() < 1e-3) {
                        new_speed = Some(preset);
                    }
                }
            });
            if let Some(s) = new_speed {
                let source_span = updated.duration * speed;
                updated.speed = Some(s);
                updated.duration = round2((source_span / s).max(0.1));
                if let Some(fi) = updated.fade_in {
                    updated.fade_in = Some(fi.min(updated.duration / 2.0));
                }
                if let Some(fo) = updated.fade_out {
                    updated.fade_out = Some(fo.min(updated.duration / 2.0));
                }
                changed = true;
            }
            ui.label(
                RichText::new("O clipe encurta ao acelerar; o áudio mantém o tom.")
                    .size(10.0)
                    .color(COL_MUTED),
            );
        }

        let is_visual = match original.track {
            TrackId::Video => is_video,
            TrackId::Overlay => is_video || is_image,
            _ => false,
        };
        let local_now = clamp(
            self.current_time - original.start,
            0.0,
            original.duration.max(0.0),
        );

        if is_visual {
            ui.separator();
            ui.label(
                RichText::new("COR E FILTROS")
                    .strong()
                    .size(10.0)
                    .color(COL_MUTED),
            );
            let (b0, c0, s0, t0) = updated.color_params();
            let presets: [(&str, f64, f64, f64, f64); 6] = [
                ("Original", 0.0, 1.0, 1.0, 0.0),
                ("P&B", 0.0, 1.1, 0.0, 0.0),
                ("Vívido", 0.04, 1.18, 1.35, 0.05),
                ("Quente", 0.03, 1.05, 1.1, 0.45),
                ("Frio", 0.0, 1.05, 1.05, -0.45),
                ("Cinema", -0.03, 1.2, 0.85, 0.12),
            ];
            ui.horizontal_wrapped(|ui| {
                for (label, b, c, sat, temp) in presets {
                    let active = (b0 - b).abs() < 0.01
                        && (c0 - c).abs() < 0.01
                        && (s0 - sat).abs() < 0.01
                        && (t0 - temp).abs() < 0.01;
                    if choice_button(ui, label, active) {
                        updated.brightness = Some(b);
                        updated.contrast = Some(c);
                        updated.saturation = Some(sat);
                        updated.temperature = Some(temp);
                        changed = true;
                    }
                }
            });
            let mut brightness = updated.brightness.unwrap_or(0.0);
            if ui
                .add(egui::Slider::new(&mut brightness, -1.0..=1.0).text("Brilho"))
                .changed()
            {
                updated.brightness = Some(brightness);
                changed = true;
            }
            let mut contrast = updated.contrast.unwrap_or(1.0);
            if ui
                .add(egui::Slider::new(&mut contrast, 0.0..=2.0).text("Contraste"))
                .changed()
            {
                updated.contrast = Some(contrast);
                changed = true;
            }
            let mut saturation = updated.saturation.unwrap_or(1.0);
            if ui
                .add(egui::Slider::new(&mut saturation, 0.0..=2.0).text("Saturação"))
                .changed()
            {
                updated.saturation = Some(saturation);
                changed = true;
            }
            let mut temperature = updated.temperature.unwrap_or(0.0);
            if ui
                .add(egui::Slider::new(&mut temperature, -1.0..=1.0).text("Temperatura"))
                .changed()
            {
                updated.temperature = Some(temperature);
                changed = true;
            }

            ui.separator();
            ui.label(
                RichText::new("ENQUADRAMENTO")
                    .strong()
                    .size(10.0)
                    .color(COL_MUTED),
            );
            ui.horizontal(|ui| {
                if choice_button(ui, "Caber", !updated.fit_cover()) {
                    updated.fit = None;
                    changed = true;
                }
                if choice_button(ui, "Preencher", updated.fit_cover()) {
                    updated.fit = Some("cover".into());
                    changed = true;
                }
            });

            if original.track == TrackId::Video {
                let mut mains: Vec<Clip> = self
                    .project
                    .clips
                    .iter()
                    .filter(|c| c.track == TrackId::Video)
                    .cloned()
                    .collect();
                mains.sort_by(|a, b| {
                    a.start
                        .partial_cmp(&b.start)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                if let Some(pos) = mains.iter().position(|c| c.id == original.id) {
                    if let Some(next) = mains.get(pos + 1) {
                        ui.separator();
                        ui.label(
                            RichText::new("TRANSIÇÃO XFADE PARA O PRÓXIMO CLIPE")
                                .strong()
                                .size(10.0)
                                .color(COL_MUTED),
                        );
                        let valid_kind = original
                            .xfade
                            .as_deref()
                            .filter(|k| crate::effects::valid_xfade(k));
                        let current_kind = valid_kind.unwrap_or("none");
                        let max_d = (original.duration.min(next.duration) * 0.8).max(0.05);
                        let overlap = (original.end() - next.start).max(0.0);
                        let active_overlap = valid_kind.is_some() && overlap > 0.02;
                        let current_d = if active_overlap {
                            overlap.clamp(0.05, max_d)
                        } else {
                            0.35_f64.min(max_d)
                        };
                        let next_name = self
                            .project
                            .asset(&next.asset_id)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| "próximo clipe".into());
                        ui.label(
                            RichText::new(format!("Próximo: {next_name}"))
                                .size(9.5)
                                .color(COL_MUTED),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if choice_button(ui, "Nenhuma", current_kind == "none") {
                                xfade_action = Some((None, 0.0));
                            }
                            for (id, label) in crate::effects::XFADE_TRANSITIONS {
                                if choice_button(ui, label, current_kind == id) {
                                    xfade_action = Some((Some(id.to_string()), current_d));
                                }
                            }
                        });
                        if current_kind != "none" {
                            let mut td = current_d;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Duração").size(11.0).color(COL_MUTED));
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut td)
                                            .speed(0.05)
                                            .range(0.05..=max_d)
                                            .suffix(" s"),
                                    )
                                    .changed()
                                {
                                    xfade_action = Some((Some(current_kind.to_string()), td));
                                }
                            });
                            if !active_overlap {
                                ui.label(
                                    RichText::new(
                                        "Sem sobreposição com o próximo clipe: aumente a duração ou reposicione o clipe seguinte.",
                                    )
                                    .size(9.5)
                                    .color(COL_MUTED),
                                );
                            }
                        }
                        ui.label(
                            RichText::new(
                                "Cria uma sobreposição entre este clipe e o próximo (a timeline encolhe). Renderizado com xfade no preview/exportação.",
                            )
                            .size(9.0)
                            .color(COL_MUTED),
                        );
                    }
                }
            }

            ui.separator();
            ui.label(
                RichText::new("CHROMA KEY")
                    .strong()
                    .size(10.0)
                    .color(COL_MUTED),
            );
            let chroma_on = updated.chroma_enabled();
            if small_toggle(ui, "Remover fundo (chroma key)", chroma_on) {
                if chroma_on {
                    updated.chroma_key = None;
                    updated.chroma_similarity = None;
                    updated.chroma_blend = None;
                } else {
                    updated.chroma_key = Some("#00ff00".into());
                    updated.chroma_similarity = Some(0.12);
                    updated.chroma_blend = Some(0.08);
                }
                changed = true;
            }
            if updated.chroma_enabled() {
                let current_chroma = updated
                    .chroma_key
                    .clone()
                    .unwrap_or_else(|| "#00ff00".into());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cor-chave").size(11.0).color(COL_MUTED));
                    let mut rgb = parse_hex_color(&current_chroma).unwrap_or([0, 255, 0]);
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        updated.chroma_key = Some(to_hex_color(rgb));
                        changed = true;
                    }
                    let mut sim = updated.chroma_similarity();
                    if ui
                        .add(egui::Slider::new(&mut sim, 0.01..=0.5).text("Semelhança"))
                        .changed()
                    {
                        updated.chroma_similarity = Some(sim);
                        changed = true;
                    }
                });
                let mut blend = updated.chroma_blend();
                if ui
                    .add(egui::Slider::new(&mut blend, 0.0..=0.4).text("Suavidade"))
                    .changed()
                {
                    updated.chroma_blend = Some(blend);
                    changed = true;
                }
            }

            ui.separator();
            ui.label(
                RichText::new("TRANSIÇÃO (ENTRADA/SAÍDA)")
                    .strong()
                    .size(10.0)
                    .color(COL_MUTED),
            );
            ui.horizontal_wrapped(|ui| {
                for (id, label) in crate::effects::TRANSITIONS {
                    let active = updated.transition_kind() == id;
                    if choice_button(ui, label, active) {
                        updated.transition = if id == "none" {
                            None
                        } else {
                            Some(id.to_string())
                        };
                        changed = true;
                    }
                }
            });
            if updated.transition_kind() != "none" {
                let max_td = (updated.duration / 2.0).min(5.0).max(0.05);
                let mut td = updated
                    .transition_duration
                    .unwrap_or(0.35)
                    .clamp(0.05, max_td);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Duração").size(11.0).color(COL_MUTED));
                    if ui
                        .add(
                            egui::DragValue::new(&mut td)
                                .speed(0.05)
                                .range(0.05..=max_td)
                                .suffix(" s"),
                        )
                        .changed()
                    {
                        updated.transition_duration = Some(td);
                        changed = true;
                    }
                    ui.label(
                        RichText::new("aplicada na entrada e saída")
                            .size(9.5)
                            .color(COL_MUTED),
                    );
                });
            }

            if original.track == TrackId::Overlay {
                ui.separator();
                ui.label(
                    RichText::new("TRANSFORMAR OVERLAY")
                        .strong()
                        .size(10.0)
                        .color(COL_MUTED),
                );
                let has_kfs = !updated.keyframes.is_empty();
                let (mut scale_t, mut pos_x, mut pos_y, mut rotation, mut opacity) = if has_kfs {
                    updated.transform_at(local_now)
                } else {
                    (
                        updated.transform_scale(),
                        updated.transform_pos_x(),
                        updated.transform_pos_y(),
                        updated.transform_rotation(),
                        updated.transform_opacity(),
                    )
                };
                let mut transform_changed = false;
                if ui
                    .add(egui::Slider::new(&mut scale_t, 0.1..=3.0).text("Escala"))
                    .changed()
                {
                    transform_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut pos_x, 0.0..=1.0).text("Posição X"))
                    .changed()
                {
                    transform_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut pos_y, 0.0..=1.0).text("Posição Y"))
                    .changed()
                {
                    transform_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut rotation, -180.0..=180.0).text("Rotação"))
                    .changed()
                {
                    transform_changed = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut opacity, 0.0..=1.0)
                            .text("Opacidade")
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                    .changed()
                {
                    transform_changed = true;
                }
                if transform_changed {
                    changed = true;
                    if has_kfs {
                        let kf = crate::model::Keyframe {
                            t: round2(local_now),
                            scale: scale_t,
                            pos_x,
                            pos_y,
                            rotation,
                            opacity,
                        };
                        if let Some(existing) = updated
                            .keyframes
                            .iter_mut()
                            .find(|k| (k.t - local_now).abs() < 0.06)
                        {
                            *existing = kf;
                        } else {
                            updated.keyframes.push(kf);
                        }
                        updated.keyframes.sort_by(|a, b| {
                            a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal)
                        });
                    } else {
                        updated.scale = Some(scale_t);
                        updated.pos_x = Some(pos_x);
                        updated.pos_y = Some(pos_y);
                        updated.rotation = Some(rotation);
                        updated.opacity = Some(opacity);
                    }
                }
                ui.label(
                    RichText::new("Máscara de forma")
                        .size(10.5)
                        .color(COL_MUTED),
                );
                ui.horizontal_wrapped(|ui| {
                    let current_mask = updated.mask.clone().unwrap_or_else(|| "none".into());
                    for (id, label) in crate::effects::MASKS {
                        if choice_button(ui, label, current_mask == id) {
                            updated.mask = if id == "none" {
                                None
                            } else {
                                Some(id.to_string())
                            };
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("＋ Keyframe no playhead").size(10.5))
                                .min_size(vec2(ui.available_width() * 0.56, 24.0)),
                        )
                        .on_hover_text("Grava a transformação atual no tempo do playhead")
                        .clicked()
                    {
                        let kf = crate::model::Keyframe {
                            t: round2(local_now),
                            scale: scale_t,
                            pos_x,
                            pos_y,
                            rotation,
                            opacity,
                        };
                        if let Some(existing) = updated
                            .keyframes
                            .iter_mut()
                            .find(|k| (k.t - local_now).abs() < 0.06)
                        {
                            *existing = kf;
                        } else {
                            updated.keyframes.push(kf);
                        }
                        updated.keyframes.sort_by(|a, b| {
                            a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal)
                        });
                        changed = true;
                    }
                    if !updated.keyframes.is_empty()
                        && ui
                            .add(
                                egui::Button::new(RichText::new("Limpar keyframes").size(10.0))
                                    .min_size(vec2(ui.available_width(), 24.0)),
                            )
                            .clicked()
                    {
                        updated.keyframes.clear();
                        changed = true;
                    }
                });
                if !updated.keyframes.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "{} keyframe(s) — ajuste os sliders em tempos diferentes para animar",
                            updated.keyframes.len()
                        ))
                        .size(9.5)
                        .color(COL_MUTED),
                    );
                    let kfs = updated.keyframes.clone();
                    ui.horizontal_wrapped(|ui| {
                        for kf in kfs {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("{:.2}s ✕", kf.t)).size(9.5),
                                    )
                                    .small(),
                                )
                                .on_hover_text("Remover keyframe")
                                .clicked()
                            {
                                updated.keyframes.retain(|k| (k.t - kf.t).abs() > 0.001);
                                changed = true;
                            }
                        }
                    });
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Redefinir transformação").size(10.5))
                            .min_size(vec2(ui.available_width(), 24.0)),
                    )
                    .clicked()
                {
                    updated.scale = None;
                    updated.pos_x = None;
                    updated.pos_y = None;
                    updated.rotation = None;
                    updated.opacity = None;
                    updated.keyframes.clear();
                    changed = true;
                }
            }

            ui.separator();
            ui.label(
                RichText::new("FADE DE VÍDEO")
                    .strong()
                    .size(10.0)
                    .color(COL_MUTED),
            );
            let max_vfade = (updated.duration / 2.0).min(10.0).max(0.01);
            let mut vfade_in = updated.video_fade_in.unwrap_or(0.0);
            let mut vfade_out = updated.video_fade_out.unwrap_or(0.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Entrada").size(11.0).color(COL_MUTED));
                if ui
                    .add(
                        egui::DragValue::new(&mut vfade_in)
                            .speed(0.05)
                            .range(0.0..=max_vfade)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    updated.video_fade_in = Some(vfade_in);
                    changed = true;
                }
                ui.label(RichText::new("Saída").size(11.0).color(COL_MUTED));
                if ui
                    .add(
                        egui::DragValue::new(&mut vfade_out)
                            .speed(0.05)
                            .range(0.0..=max_vfade)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    updated.video_fade_out = Some(vfade_out);
                    changed = true;
                }
            });
        }

        if has_audio && !original.is_text_like() {
            ui.separator();
            ui.label(
                RichText::new("Áudio do clipe")
                    .strong()
                    .size(11.0)
                    .color(COL_MUTED),
            );
            let mut volume = updated.volume.unwrap_or(1.0);
            if ui
                .add(
                    egui::Slider::new(&mut volume, 0.0..=2.0)
                        .text("Volume")
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                )
                .changed()
            {
                updated.volume = Some(volume);
                changed = true;
            }
            ui.label(
                RichText::new("Efeito de voz / áudio")
                    .size(11.0)
                    .color(COL_MUTED),
            );
            ui.horizontal_wrapped(|ui| {
                let current = updated
                    .audio_preset
                    .clone()
                    .unwrap_or_else(|| "none".to_string());
                for (id, label, _) in crate::effects::AUDIO_PRESETS {
                    if choice_button(ui, label, current == id) {
                        updated.audio_preset = if id == "none" {
                            None
                        } else {
                            Some(id.to_string())
                        };
                        changed = true;
                    }
                }
            });
            let max_fade = (updated.duration / 2.0).min(10.0).max(0.01);
            let mut fade_in = updated.fade_in.unwrap_or(0.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Fade in").size(11.0).color(COL_MUTED));
                if ui
                    .add(
                        egui::DragValue::new(&mut fade_in)
                            .speed(0.05)
                            .range(0.0..=max_fade)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    updated.fade_in = Some(fade_in);
                    changed = true;
                }
                ui.label(RichText::new("Fade out").size(11.0).color(COL_MUTED));
                let mut fade_out = updated.fade_out.unwrap_or(0.0);
                if ui
                    .add(
                        egui::DragValue::new(&mut fade_out)
                            .speed(0.05)
                            .range(0.0..=max_fade)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    updated.fade_out = Some(fade_out);
                    changed = true;
                }
            });
        }

        if changed {
            let mut next = self.project.clone();
            if let Some(c) = next.clip_mut(&original.id) {
                *c = updated;
            }
            self.commit_coalesced(format!("clip:{}", original.id), next);
        }
        if let Some((kind, duration)) = xfade_action {
            self.set_xfade(&original.id, kind.as_deref(), duration);
        }

        ui.separator();
        if ui
            .add_sized(
                [ui.available_width(), 28.0],
                egui::Button::new(RichText::new("✂ Dividir no playhead").size(11.5)),
            )
            .clicked()
        {
            split_clicked = true;
        }
        if ui
            .add_sized(
                [ui.available_width(), 28.0],
                egui::Button::new(
                    RichText::new("🗑 Remover clipe")
                        .size(11.5)
                        .color(COL_DANGER),
                )
                .fill(COL_PANEL_3)
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(248, 113, 113, 90),
                )),
            )
            .clicked()
        {
            delete_clicked = true;
        }
        ui.label(
            RichText::new(format!("Playhead: {}", format_time(self.current_time)))
                .size(10.0)
                .color(COL_MUTED),
        );

        if split_clicked {
            self.split_selected();
        }
        if delete_clicked {
            self.delete_selected();
        }
    }

    fn ui_center(&mut self, ctx: &Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            let avail = ui.available_size();
            let transport_h = 46.0;
            let preview_size = vec2(avail.x.max(120.0), (avail.y - transport_h).max(140.0));
            let (rect, response) = ui.allocate_exact_size(preview_size, Sense::click());
            let stage = self.preview_stage_rect(rect);

            let (pos_opt, pressed, down, released) = ctx.input(|i| {
                (
                    i.pointer.interact_pos(),
                    i.pointer.primary_pressed(),
                    i.pointer.primary_down(),
                    i.pointer.primary_released(),
                )
            });
            let mut clicked_on_text = false;
            if pressed {
                if let Some(pos) = pos_opt {
                    if stage.contains(pos) {
                        let t = self.current_time;
                        let active_text: Vec<Clip> = self
                            .project
                            .clips
                            .iter()
                            .filter(|c| c.is_text_like() && t >= c.start && t < c.end())
                            .cloned()
                            .collect();
                        let mut hit: Option<Clip> = None;
                        for clip in active_text.into_iter().rev() {
                            if self.text_clip_rect(&clip, stage).expand(6.0).contains(pos) {
                                hit = Some(clip);
                                break;
                            }
                        }
                        if hit.is_none() {
                            if let Some(sel) = &self.selected {
                                if let Some(c) = self.project.clip(sel).cloned() {
                                    if c.is_text_like() && t >= c.start && t < c.end() {
                                        hit = Some(c);
                                    }
                                }
                            }
                        }
                        if let Some(clip) = hit {
                            clicked_on_text = true;
                            if self.playing {
                                self.playing = false;
                                self.stop_audio();
                            }
                            self.selected = Some(clip.id.clone());
                            self.extra_selected.clear();
                            let is_caption = clip.track == TrackId::Caption;
                            self.preview_drag = Some(PreviewDrag {
                                clip_id: clip.id.clone(),
                                before: self.project.clone(),
                                orig_x: clip.x.unwrap_or(0.5),
                                orig_y: clip.y.unwrap_or(if is_caption { 0.86 } else { 0.82 }),
                                start_mouse: pos,
                                moved: false,
                            });
                            self.context_menu = None;
                        }
                    }
                }
            }
            if down {
                if let Some((clip_id, orig_x, orig_y, start_mouse, moved, is_caption)) =
                    self.preview_drag.as_ref().map(|d| {
                        let is_cap = self
                            .project
                            .clip(&d.clip_id)
                            .map(|c| c.track == TrackId::Caption)
                            .unwrap_or(false);
                        (
                            d.clip_id.clone(),
                            d.orig_x,
                            d.orig_y,
                            d.start_mouse,
                            d.moved,
                            is_cap,
                        )
                    })
                {
                    let _ = is_caption;
                    if let Some(pos) = pos_opt {
                        let mut moved_now = moved;
                        if (pos - start_mouse).length() > 2.0 {
                            moved_now = true;
                        }
                        if let Some(d) = self.preview_drag.as_mut() {
                            d.moved = moved_now;
                        }
                        if moved_now && stage.width() > 1.0 && stage.height() > 1.0 {
                            let dx = (pos.x - start_mouse.x) / stage.width();
                            let dy = (pos.y - start_mouse.y) / stage.height();
                            let nx = clamp(orig_x + dx as f64, 0.0, 1.0);
                            let ny = clamp(orig_y + dy as f64, 0.0, 1.0);
                            if let Some(c) = self.project.clip_mut(&clip_id) {
                                c.x = Some(nx);
                                c.y = Some(ny);
                            }
                        }
                    }
                }
            }
            if released {
                if let Some(drag) = self.preview_drag.take() {
                    if drag.moved && drag.before != self.project {
                        self.push_history(drag.before);
                    }
                }
            }
            if response.clicked() && !clicked_on_text {
                self.toggle_play();
            }
            self.paint_preview(ctx, ui, rect);

            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let restart_btn = egui::Button::new(RichText::new("↺").size(14.0).color(COL_TEXT))
                    .fill(COL_PANEL_3)
                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                    .min_size(vec2(32.0, 31.0));
                if ui
                    .add(restart_btn)
                    .on_hover_text("Voltar ao início")
                    .clicked()
                {
                    self.restart();
                }
                let total = self.total();
                let play_label = if self.playing {
                    "⏸  Pausar"
                } else {
                    "▶  Reproduzir"
                };
                if ui
                    .add_enabled(
                        total > 0.0,
                        egui::Button::new(
                            RichText::new(play_label)
                                .strong()
                                .color(Color32::WHITE)
                                .size(12.0),
                        )
                        .fill(COL_ACCENT)
                        .stroke(Stroke::NONE)
                        .min_size(vec2(108.0, 31.0)),
                    )
                    .on_hover_text("Espaço")
                    .clicked()
                {
                    self.toggle_play();
                }
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format_time(self.current_time))
                        .strong()
                        .monospace()
                        .size(12.5),
                );
                ui.label(
                    RichText::new(format!("/ {}", format_time(total)))
                        .color(COL_MUTED)
                        .monospace()
                        .size(11.0),
                );
                ui.add_space(2.0);
                if small_toggle(ui, "↻ Repetir", self.loop_playback) {
                    self.loop_playback = !self.loop_playback;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("F1 ajuda · Espaço play/pause · S dividir · ⌘S salvar")
                            .size(9.5)
                            .color(Color32::from_rgb(104, 114, 136)),
                    );
                });
            });
            ui.add_space(3.0);
        });
    }

    // ------------------------------------------------------------------
    // Timeline
    // ------------------------------------------------------------------

    fn ui_timeline(&mut self, ctx: &Context) {
        let mut undo_clicked = false;
        let mut redo_clicked = false;
        let mut split_clicked = false;
        let mut delete_clicked = false;
        let mut fit_clicked = false;

        egui::TopBottomPanel::bottom("timeline_panel")
            .exact_height(340.0)
            .show(ctx, |ui| {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.past.is_empty(), egui::Button::new("↶").small())
                        .on_hover_text("Desfazer (⌘/Ctrl+Z)")
                        .clicked()
                    {
                        undo_clicked = true;
                    }
                    if ui
                        .add_enabled(!self.future.is_empty(), egui::Button::new("↷").small())
                        .on_hover_text("Refazer (⇧⌘/Ctrl+Z)")
                        .clicked()
                    {
                        redo_clicked = true;
                    }
                    ui.separator();
                    if ui
                        .add(egui::Button::new(RichText::new("✂ Dividir").size(11.0)).small())
                        .on_hover_text("Dividir clipe no playhead (S)")
                        .clicked()
                    {
                        split_clicked = true;
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(RichText::new("🗑 Remover").size(11.0)).small(),
                        )
                        .on_hover_text("Remover clipe selecionado (Del)")
                        .clicked()
                    {
                        delete_clicked = true;
                    }
                    ui.separator();
                    if small_toggle(ui, "Ímã", self.snap_enabled) {
                        self.snap_enabled = !self.snap_enabled;
                        self.snap_line = None;
                    }
                    if small_toggle(ui, "Ripple", self.ripple_delete) {
                        self.ripple_delete = !self.ripple_delete;
                    }
                    ui.separator();
                    ui.label(RichText::new("Zoom").size(10.5).color(COL_MUTED));
                    ui.add(egui::Slider::new(&mut self.pps, 20.0..=220.0).show_value(false));
                    ui.label(
                        RichText::new(format!("{:.0}px/s", self.pps))
                            .size(10.5)
                            .color(COL_MUTED),
                    );
                    if ui
                        .add(egui::Button::new(RichText::new("Ajustar").size(10.5)).small())
                        .on_hover_text("Ajustar zoom à duração da timeline")
                        .clicked()
                    {
                        fit_clicked = true;
                    }
                });
                ui.separator();

                let total = self.total();
                let content_w = ((total.max(20.0) + 10.0) as f32 * self.pps).max(860.0);
                let timeline_h = RULER_H + LANE_H * TRACKS.len() as f32;

                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(150.0, timeline_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            self.paint_track_labels(ui, timeline_h);
                        },
                    );
                    ScrollArea::horizontal()
                        .id_salt("timeline_scroll")
                        .drag_to_scroll(false)
                        .show(ui, |ui| {
                            self.timeline_canvas(ui, content_w, timeline_h);
                        });
                });
            });

        if fit_clicked {
            let total = self.total().max(5.0) as f32;
            let usable = (ctx.screen_rect().width() - 252.0 - 282.0 - 180.0).max(300.0);
            self.pps = (usable / total).clamp(20.0, 220.0);
        }
        if undo_clicked {
            self.undo();
        }
        if redo_clicked {
            self.redo();
        }
        if split_clicked {
            self.split_selected();
        }
        if delete_clicked {
            self.delete_selected();
        }
    }

    fn paint_track_labels(&mut self, ui: &mut Ui, height: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(150.0, height), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::from_rgb(18, 18, 22));
        let ruler_rect = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_H));
        p.rect_filled(ruler_rect, 0.0, COL_PANEL);
        p.text(
            pos2(rect.left() + 10.0, rect.top() + RULER_H * 0.5),
            Align2::LEFT_CENTER,
            "TIMELINE",
            FontId::proportional(10.0),
            COL_MUTED,
        );
        for (i, track) in TRACKS.iter().enumerate() {
            let y = rect.top() + RULER_H + i as f32 * LANE_H;
            p.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
            );
            if i == TRACKS.len() - 1 {
                p.line_segment(
                    [
                        pos2(rect.left(), y + LANE_H),
                        pos2(rect.right(), y + LANE_H),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                );
            }
            p.circle_filled(
                pos2(rect.left() + 15.0, y + LANE_H * 0.5),
                3.5,
                track_color(*track),
            );
            p.text(
                pos2(rect.left() + 26.0, y + LANE_H * 0.5 - 7.0),
                Align2::LEFT_CENTER,
                track.label(),
                FontId::proportional(11.0),
                COL_TEXT,
            );
            p.text(
                pos2(rect.left() + 26.0, y + LANE_H * 0.5 + 8.0),
                Align2::LEFT_CENTER,
                track.hint(),
                FontId::proportional(9.0),
                COL_MUTED,
            );
        }
        p.line_segment(
            [
                pos2(rect.right() - 0.5, rect.top()),
                pos2(rect.right() - 0.5, rect.bottom()),
            ],
            Stroke::new(1.0_f32, COL_BORDER),
        );
    }

    fn timeline_canvas(&mut self, ui: &mut Ui, content_w: f32, height: f32) {
        let (rect, _response) =
            ui.allocate_exact_size(vec2(content_w, height), Sense::click_and_drag());
        self.handle_timeline_input(ui, rect, content_w);
        self.paint_timeline(ui, rect);
    }

    fn handle_timeline_input(&mut self, ui: &Ui, rect: Rect, content_w: f32) {
        let (pos_opt, pressed, down, released) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
            )
        });

        let shift = ui.input(|i| i.modifiers.shift);
        if pressed {
            if let Some(pos) = pos_opt {
                if rect.contains(pos) {
                    if let Some((id, mode)) = self.timeline_hit(rect, pos) {
                        if shift {
                            if self.selected.is_none() {
                                self.selected = Some(id.clone());
                            } else if self.selected.as_deref() == Some(id.as_str()) {
                                // keep primary
                            } else if self.extra_selected.contains(&id) {
                                self.extra_selected.remove(&id);
                            } else {
                                self.extra_selected.insert(id.clone());
                            }
                        } else if !self.is_clip_selected(&id) {
                            self.extra_selected.clear();
                            self.selected = Some(id.clone());
                        } else if self.selected.as_deref() != Some(id.as_str()) {
                            self.extra_selected.remove(&id);
                            self.selected = Some(id.clone());
                        }
                        self.context_menu = None;
                        if let Some(clip) = self.project.clip(&id).cloned() {
                            let max_source = self.project.source_max_duration(&clip);
                            let mut moving = Vec::new();
                            if mode == DragMode::Move && self.selected_ids().len() > 1 {
                                for sel_id in self.selected_ids() {
                                    if sel_id != id {
                                        if let Some(c) = self.project.clip(&sel_id) {
                                            moving.push((sel_id.clone(), c.start));
                                        }
                                    }
                                }
                            }
                            self.drag = DragState {
                                mode: Some(mode),
                                clip_id: Some(id),
                                before: Some(self.project.clone()),
                                start_x: pos.x,
                                orig_start: clip.start,
                                orig_dur: clip.duration,
                                orig_in: clip.in_point,
                                orig_speed: clip.speed(),
                                max_source,
                                moved: false,
                                moving,
                            };
                        }
                        return;
                    }
                    // Clicked empty area / ruler: scrub playhead and clear selection.
                    self.selected = None;
                    self.extra_selected.clear();
                    self.context_menu = None;
                    self.playing = false;
                    self.stop_audio();
                    let content_x = pos.x - rect.left();
                    self.current_time = clamp((content_x / self.pps) as f64, 0.0, self.total());
                    self.snap_line = None;
                    self.drag = DragState {
                        mode: Some(DragMode::Playhead),
                        before: None,
                        start_x: pos.x,
                        ..DragState::default()
                    };
                }
            }
        }

        let secondary = ui.input(|i| i.pointer.secondary_clicked());
        if secondary {
            if let Some(pos) = pos_opt {
                if rect.contains(pos) {
                    if let Some((id, _)) = self.timeline_hit(rect, pos) {
                        if !self.is_clip_selected(&id) {
                            self.extra_selected.clear();
                            self.selected = Some(id.clone());
                        }
                        self.context_menu = Some(ContextMenu { pos, _clip_id: id });
                    } else {
                        self.context_menu = None;
                    }
                }
            }
        }

        if down {
            if let Some(mode) = self.drag.mode {
                if mode == DragMode::Playhead {
                    if let Some(pos) = pos_opt {
                        let content_x = (pos.x - rect.left()).max(0.0).min(content_w);
                        let mut time = (content_x / self.pps) as f64;
                        let threshold = 8.0 / self.pps as f64;
                        if self.snap_enabled {
                            let points = self.snap_points(None);
                            if let Some((_, point)) = snap_edges(&points, &[time], threshold) {
                                time = point;
                                self.snap_line = Some(point);
                            } else {
                                self.snap_line = None;
                            }
                        } else {
                            self.snap_line = None;
                        }
                        self.current_time = clamp(time, 0.0, self.total());
                    }
                } else if let Some(pos) = pos_opt {
                    let dx = pos.x - self.drag.start_x;
                    if dx.abs() > 2.0 {
                        self.drag.moved = true;
                    }
                    if self.drag.moved {
                        let delta = dx as f64 / self.pps as f64;
                        let clip_id = self.drag.clip_id.clone();
                        let orig_start = self.drag.orig_start;
                        let orig_dur = self.drag.orig_dur;
                        let orig_in = self.drag.orig_in;
                        let orig_speed = self.drag.orig_speed;
                        let max_source = self.drag.max_source;
                        let threshold = 8.0 / self.pps as f64;
                        let snap_on = self.snap_enabled;
                        if let Some(clip_id) = clip_id {
                            let points = if snap_on {
                                self.snap_points(Some(&clip_id))
                            } else {
                                Vec::new()
                            };
                            match mode {
                                DragMode::Move => {
                                    let raw = (orig_start + delta).max(0.0);
                                    let mut new_start = raw;
                                    self.snap_line = None;
                                    if snap_on {
                                        if let Some((shift, point)) =
                                            snap_edges(&points, &[raw, raw + orig_dur], threshold)
                                        {
                                            new_start = (raw + shift).max(0.0);
                                            self.snap_line = Some(point);
                                        }
                                    }
                                    new_start = round2(new_start);
                                    if let Some(c) = self.project.clip_mut(&clip_id) {
                                        c.start = new_start;
                                    }
                                    let others = self.drag.moving.clone();
                                    for (other_id, orig) in others {
                                        let new_other = round2((orig + delta).max(0.0));
                                        if let Some(c) = self.project.clip_mut(&other_id) {
                                            c.start = new_other;
                                        }
                                    }
                                }
                                DragMode::TrimLeft => {
                                    let end = orig_start + orig_dur;
                                    let mut raw_start = orig_start + delta;
                                    self.snap_line = None;
                                    if snap_on {
                                        if let Some((shift, point)) =
                                            snap_edges(&points, &[raw_start], threshold)
                                        {
                                            raw_start += shift;
                                            self.snap_line = Some(point);
                                        }
                                    }
                                    let mut new_start =
                                        round2(clamp(raw_start, 0.0, end - MIN_DURATION));
                                    let mut new_dur = round2(end - new_start);
                                    let new_in;
                                    if max_source.is_finite() {
                                        let desired =
                                            orig_in + (new_start - orig_start) * orig_speed;
                                        if desired < 0.0 {
                                            new_start = round2(orig_start - orig_in / orig_speed);
                                            new_dur = round2(end - new_start);
                                            new_in = 0.0;
                                        } else {
                                            new_in = round2(desired.max(0.0));
                                        }
                                    } else {
                                        new_in = 0.0;
                                    }
                                    if let Some(c) = self.project.clip_mut(&clip_id) {
                                        c.start = new_start;
                                        c.duration = new_dur;
                                        c.in_point = new_in;
                                    }
                                }
                                DragMode::TrimRight => {
                                    let start = orig_start;
                                    let mut raw_end = start + orig_dur + delta;
                                    self.snap_line = None;
                                    if snap_on {
                                        if let Some((shift, point)) =
                                            snap_edges(&points, &[raw_end], threshold)
                                        {
                                            raw_end += shift;
                                            self.snap_line = Some(point);
                                        }
                                    }
                                    let max_dur = if max_source.is_finite() {
                                        ((max_source - orig_in) / orig_speed).max(MIN_DURATION)
                                    } else {
                                        f64::INFINITY
                                    };
                                    let new_dur =
                                        round2(clamp(raw_end - start, MIN_DURATION, max_dur));
                                    if let Some(c) = self.project.clip_mut(&clip_id) {
                                        c.duration = new_dur;
                                    }
                                }
                                DragMode::Playhead => {}
                            }
                        }
                    }
                }
            }
        }

        if released {
            if let Some(mode) = self.drag.mode {
                if mode != DragMode::Playhead && self.drag.moved {
                    if let Some(before) = self.drag.before.take() {
                        if before != self.project {
                            self.push_history(before);
                        }
                    }
                }
            }
            self.snap_line = None;
            self.drag = DragState::default();
        }
    }

    fn paint_timeline(&self, ui: &Ui, rect: Rect) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, COL_PANEL_3);
        let ruler_rect = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_H));
        p.rect_filled(ruler_rect, 0.0, COL_PANEL);

        let step = if self.pps >= 90.0 {
            1.0
        } else if self.pps >= 45.0 {
            2.0
        } else if self.pps >= 25.0 {
            5.0
        } else {
            10.0
        };
        let visible = (rect.width() / self.pps) as f64;
        let mut mark = 0.0_f64;
        while mark <= visible + step {
            let x = rect.left() + (mark as f32 * self.pps);
            p.line_segment(
                [pos2(x, ruler_rect.top()), pos2(x, ruler_rect.top() + 8.0)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
            );
            p.line_segment(
                [pos2(x, rect.top() + RULER_H), pos2(x, rect.bottom())],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 7)),
            );
            p.text(
                pos2(x + 4.0, ruler_rect.top() + 16.0),
                Align2::LEFT_CENTER,
                format_short(mark),
                FontId::proportional(9.5),
                COL_MUTED,
            );
            mark += step;
        }
        p.line_segment(
            [
                pos2(rect.left(), rect.top() + RULER_H - 0.5),
                pos2(rect.right(), rect.top() + RULER_H - 0.5),
            ],
            Stroke::new(1.0_f32, COL_BORDER),
        );

        for (i, _track) in TRACKS.iter().enumerate() {
            let y = rect.top() + RULER_H + i as f32 * LANE_H;
            let lane_rect = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), LANE_H));
            let fill = if i % 2 == 0 {
                Color32::from_rgba_unmultiplied(255, 255, 255, 3)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 7)
            };
            p.rect_filled(lane_rect, 0.0, fill);
            p.line_segment(
                [
                    pos2(rect.left(), y + LANE_H - 0.5),
                    pos2(rect.right(), y + LANE_H - 0.5),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 12)),
            );
        }

        for clip in &self.project.clips {
            let Some(track_idx) = TRACKS.iter().position(|t| *t == clip.track) else {
                continue;
            };
            let clip_rect = clip_rect_for(rect, clip, self.pps, track_idx);
            if clip_rect.right() < rect.left() || clip_rect.left() > rect.right() {
                continue;
            }
            let base = track_color(clip.track);
            p.rect_filled(clip_rect, 6.0, base);
            let selected = self.is_clip_selected(&clip.id);
            let clipped = p.with_clip_rect(clip_rect);

            let asset = self.project.asset(&clip.asset_id);
            if !clip.is_text_like() {
                if let Some(asset) = asset {
                    if asset.kind != MediaKind::Audio {
                        if let Some(Some(tex)) = self.thumbnails.get(&asset.id) {
                            let tile_w = (clip_rect.height() * 16.0 / 9.0).max(24.0);
                            let tiles = ((clip_rect.width() / tile_w).ceil() as usize).min(28);
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            for n in 0..tiles {
                                let tile = Rect::from_min_size(
                                    pos2(clip_rect.left() + n as f32 * tile_w, clip_rect.top()),
                                    vec2(tile_w, clip_rect.height()),
                                );
                                clipped.image(
                                    tex.id(),
                                    tile,
                                    uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 205),
                                );
                            }
                        }
                        clipped.rect_filled(
                            clip_rect,
                            0.0,
                            Color32::from_rgba_unmultiplied(8, 8, 12, 76),
                        );
                    } else if clip.track == TrackId::Audio {
                        if let Some(peaks) = self.waveforms.get(&asset.id) {
                            let speed = clip.speed().max(0.01);
                            let step_px = 3.0_f32;
                            let count = ((clip_rect.width() - 6.0) / step_px).max(0.0) as usize;
                            let mid_y = clip_rect.center().y;
                            let half_h = clip_rect.height() * 0.36;
                            let per_sec = PEAKS_PER_SECOND as f64;
                            for b in 0..count {
                                let frac =
                                    (b as f32 * step_px) / (clip_rect.width() - 6.0).max(1.0);
                                let src_t = clip.in_point + frac as f64 * clip.duration * speed;
                                let idx = (src_t * per_sec) as usize;
                                if idx < peaks.len() {
                                    let peak = peaks[idx].clamp(0.03, 1.0);
                                    let x = clip_rect.left() + 3.0 + b as f32 * step_px;
                                    let h = peak * half_h;
                                    clipped.line_segment(
                                        [pos2(x, mid_y - h), pos2(x, mid_y + h)],
                                        Stroke::new(
                                            1.5_f32,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 130),
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            let stroke = if selected {
                Stroke::new(2.0_f32, Color32::from_rgb(199, 210, 254))
            } else {
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 40))
            };
            p.rect_stroke(clip_rect, 6.0, stroke);

            let label = if clip.is_text_like() {
                clip.text
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Texto".into())
                    .replace('\n', " ")
            } else {
                self.project
                    .asset(&clip.asset_id)
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "Mídia".into())
            };
            let icon = match clip.track {
                TrackId::Video => "▶",
                TrackId::Overlay => "▣",
                TrackId::Text => "T",
                TrackId::Caption => "CC",
                TrackId::Audio => "♪",
            };
            clipped.text(
                pos2(clip_rect.left() + 8.0, clip_rect.center().y),
                Align2::LEFT_CENTER,
                format!("{icon} {label}"),
                FontId::proportional(10.5),
                Color32::WHITE,
            );
            if clip_rect.width() > 86.0 {
                let speed = clip.speed();
                let dur_text = if (speed - 1.0).abs() > 1e-3 {
                    format!("{} · {:.2}×", format_duration(clip.duration), speed)
                } else {
                    format_duration(clip.duration)
                };
                clipped.text(
                    pos2(clip_rect.right() - 7.0, clip_rect.center().y),
                    Align2::RIGHT_CENTER,
                    dur_text,
                    FontId::proportional(9.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                );
            }
            if selected {
                p.rect_filled(
                    Rect::from_min_size(clip_rect.min, vec2(5.0, clip_rect.height())),
                    2.0,
                    Color32::from_rgba_unmultiplied(10, 10, 14, 130),
                );
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(clip_rect.right() - 5.0, clip_rect.top()),
                        vec2(5.0, clip_rect.height()),
                    ),
                    2.0,
                    Color32::from_rgba_unmultiplied(10, 10, 14, 130),
                );
            }
        }

        if let Some(snap_t) = self.snap_line {
            if self.snap_enabled {
                let sx = rect.left() + (snap_t as f32 * self.pps);
                p.line_segment(
                    [pos2(sx, ruler_rect.top()), pos2(sx, rect.bottom())],
                    Stroke::new(1.5_f32, Color32::from_rgb(250, 204, 21)),
                );
                p.rect_filled(
                    Rect::from_center_size(pos2(sx, ruler_rect.top() + 5.0), vec2(8.0, 8.0)),
                    2.0,
                    Color32::from_rgb(250, 204, 21),
                );
            }
        }

        let px = rect.left() + (self.current_time as f32 * self.pps);
        let play_color = Color32::from_rgb(244, 63, 94);
        p.line_segment(
            [pos2(px, ruler_rect.top()), pos2(px, rect.bottom())],
            Stroke::new(2.0_f32, play_color),
        );
        let head = Rect::from_center_size(pos2(px, ruler_rect.top() + 5.0), vec2(12.0, 10.0));
        p.rect_filled(head, 3.0, play_color);
    }

    // ------------------------------------------------------------------
    // Overlays: toast + export modal
    // ------------------------------------------------------------------

    fn ui_overlays(&mut self, ctx: &Context) {
        if let Some(toast) = &self.toast {
            if toast.since.elapsed() > Duration::from_millis(4500) {
                self.toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
        if let Some(toast) = &self.toast {
            let stroke = if toast.error {
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(248, 113, 113, 150))
            } else {
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(74, 222, 128, 90))
            };
            let fill = if toast.error {
                Color32::from_rgb(38, 20, 23)
            } else {
                COL_PANEL_2
            };
            let text_color = if toast.error {
                Color32::from_rgb(254, 202, 202)
            } else {
                COL_TEXT
            };
            let message = toast.message.clone();
            egui::Area::new(egui::Id::new("openreel_toast"))
                .order(egui::Order::Foreground)
                .anchor(Align2::RIGHT_BOTTOM, [-16.0, -356.0])
                .show(ctx, |ui| {
                    egui::Frame::default()
                        .fill(fill)
                        .stroke(stroke)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(RichText::new(message).size(11.5).color(text_color));
                                ui.add_space(8.0);
                            });
                        });
                });
        }

        // Poll export progress/result.
        let mut progress: Option<f32> = None;
        let mut finished: Option<Result<String, String>> = None;
        if let Some(rx) = &self.export_rx {
            loop {
                match rx.try_recv() {
                    Ok(ExportMessage::Progress(p)) => progress = Some(p),
                    Ok(ExportMessage::Done(res)) => {
                        finished = Some(res);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(80));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = Some(Err("Exportação interrompida".into()));
                        break;
                    }
                }
            }
        }
        if let Some(p) = progress {
            if let Some(modal) = self.export_modal.as_mut() {
                modal.progress = p.clamp(0.0, 1.0);
            }
        }
        if let Some(res) = finished {
            self.export_rx = None;
            self.export_cancel = None;
            if let Some(modal) = self.export_modal.as_mut() {
                modal.status = match res {
                    Ok(_) => {
                        modal.progress = 1.0;
                        ExportStatus::Done
                    }
                    Err(e) => ExportStatus::Error(e),
                };
            }
        }

        // Export options dialog.
        if self.export_dialog_open && self.export_modal.is_none() {
            let mut options = self.export_options;
            let mut cancel = false;
            let mut go = false;
            let mut aspect_choice: Option<(u32, u32, f64)> = None;
            let total = self.total();
            egui::Window::new(RichText::new("Exportar").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(440.0);
                    ui.add_space(2.0);
                    ui.label(RichText::new("Formato").size(10.5).color(COL_MUTED));
                    ui.horizontal_wrapped(|ui| {
                        for fmt in ExportFormat::ALL {
                            if choice_button(ui, fmt.label(), options.format == fmt) {
                                options.format = fmt;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Redes sociais / formato do projeto")
                            .size(10.5)
                            .color(COL_MUTED),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (label, w, h, fps) in [
                            ("YouTube 16:9", 1920u32, 1080u32, 30.0_f64),
                            ("TikTok/Reels 9:16", 1080, 1920, 30.0),
                            ("Instagram 1:1", 1080, 1080, 30.0),
                            ("60 fps", 1920, 1080, 60.0),
                        ] {
                            let active = self.project.width == w
                                && self.project.height == h
                                && (self.project.fps - fps).abs() < 0.5;
                            if choice_button(ui, label, active) {
                                aspect_choice = Some((w, h, fps));
                            }
                        }
                    });
                    if options.format == ExportFormat::Mp4 {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Resolução").size(10.5).color(COL_MUTED));
                        ui.horizontal_wrapped(|ui| {
                            for res in Resolution::ALL {
                                if choice_button(ui, res.label(), options.resolution == res) {
                                    options.resolution = res;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Taxa de quadros").size(10.5).color(COL_MUTED));
                        ui.horizontal_wrapped(|ui| {
                            for rate in FRAME_RATES {
                                let label = match rate {
                                    Some(fps) => format!("{fps} fps"),
                                    None => format!("Original ({:.0} fps)", self.project.fps),
                                };
                                if choice_button(ui, &label, options.frame_rate == rate) {
                                    options.frame_rate = rate;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Qualidade").size(10.5).color(COL_MUTED));
                        ui.horizontal_wrapped(|ui| {
                            for quality in ExportQuality::ALL {
                                if choice_button(ui, quality.label(), options.quality == quality) {
                                    options.quality = quality;
                                }
                            }
                        });
                        if let Some(enc) = self.hw_encoder.as_ref() {
                            ui.add_space(4.0);
                            if small_toggle(
                                ui,
                                &format!("Aceleração por hardware ({enc})"),
                                options.hardware,
                            ) {
                                options.hardware = !options.hardware;
                            }
                        }
                    }
                    ui.add_space(8.0);
                    let preview_project = if let Some((w, h, fps)) = aspect_choice {
                        let mut p = self.project.clone();
                        p.width = w;
                        p.height = h;
                        p.fps = fps;
                        p
                    } else {
                        self.project.clone()
                    };
                    let settings = encode_settings(&preview_project, options);
                    let estimated = estimated_size(&settings, total);
                    let summary = match options.format {
                        ExportFormat::Mp4 => {
                            let fps_text = if (settings.frame_rate.fract()).abs() < 1e-6 {
                                format!("{:.0} fps", settings.frame_rate)
                            } else {
                                format!("{:.2} fps", settings.frame_rate)
                            };
                            format!(
                                "{} × {} · {} · MP4 (H.264 + AAC) · ~{:.1} MB",
                                settings.width,
                                settings.height,
                                fps_text,
                                (estimated / 1_000_000.0).max(0.1)
                            )
                        }
                        ExportFormat::Mp3 => format!(
                            "MP3 320 kbps · somente áudio · ~{:.1} MB",
                            ((320_000.0 * total / 8.0) / 1_000_000.0).max(0.1)
                        ),
                        ExportFormat::Gif => {
                            "GIF animado · 15 fps · largura até 480 px · sem áudio".to_string()
                        }
                    };
                    ui.label(RichText::new(summary).size(10.5).color(COL_MUTED));
                    ui.add_space(10.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let export_btn = egui::Button::new(
                                RichText::new("Exportar…").strong().color(Color32::WHITE),
                            )
                            .fill(COL_ACCENT)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(96.0, 28.0));
                            if ui.add(export_btn).clicked() {
                                go = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Cancelar").size(11.5))
                                        .fill(COL_PANEL_3)
                                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                        .min_size(vec2(84.0, 28.0)),
                                )
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    });
                });
            self.export_options = options;
            if let Some((w, h, fps)) = aspect_choice {
                let mut next = self.project.clone();
                next.width = w;
                next.height = h;
                next.fps = fps;
                self.commit(next);
                self.export_options.resolution = Resolution::P1080;
                self.export_options.frame_rate = None;
            }
            if cancel {
                self.export_dialog_open = false;
            } else if go {
                self.export_dialog_open = false;
                self.start_export();
            }
        }

        // Export progress/result modal.
        if let Some(modal) = self.export_modal.take() {
            let cancel_flag = self.export_cancel.clone();
            let title = match &modal.status {
                ExportStatus::Working => "Exportando",
                ExportStatus::Done => "Pronto!",
                ExportStatus::Error(e) if e.contains("cancelada") => "Exportação cancelada",
                ExportStatus::Error(_) => "Não foi possível exportar",
            };
            let mut close_clicked = false;
            egui::Window::new(RichText::new(title).strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(430.0);
                    ui.vertical_centered(|ui| match &modal.status {
                        ExportStatus::Working => {
                            ui.add_space(8.0);
                            ui.spinner();
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Renderizando a timeline com FFmpeg…").size(12.0),
                            );
                            ui.add_space(4.0);
                            let bar_w = ui.available_width().min(360.0);
                            let (bar_rect, _) =
                                ui.allocate_exact_size(vec2(bar_w, 8.0), Sense::hover());
                            let painter = ui.painter();
                            painter.rect_filled(bar_rect, 4.0, COL_PANEL_2);
                            let fill_w = bar_rect.width() * modal.progress.clamp(0.0, 1.0);
                            painter.rect_filled(
                                Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height())),
                                4.0,
                                COL_ACCENT,
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("{:.0}%", modal.progress * 100.0))
                                    .strong()
                                    .size(12.0),
                            );
                            ui.label(
                                RichText::new("Processamento 100% local no seu computador.")
                                    .size(10.0)
                                    .color(COL_MUTED),
                            );
                            ui.add_space(6.0);
                            if let Some(flag) = &cancel_flag {
                                let cancelling = flag.load(Ordering::Relaxed);
                                if ui
                                    .add_enabled(
                                        !cancelling,
                                        egui::Button::new(
                                            RichText::new(if cancelling {
                                                "Cancelando…"
                                            } else {
                                                "Cancelar exportação"
                                            })
                                            .size(11.0),
                                        )
                                        .fill(COL_PANEL_3)
                                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                        .min_size(vec2(150.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    flag.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                        ExportStatus::Done => {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Vídeo exportado com sucesso!")
                                    .strong()
                                    .color(COL_SUCCESS),
                            );
                            ui.add_space(4.0);
                            ScrollArea::horizontal()
                                .id_salt("export_path_scroll")
                                .show(ui, |ui| {
                                    ui.monospace(RichText::new(&modal.output).size(10.5));
                                });
                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Fechar").strong().color(Color32::WHITE),
                                    )
                                    .fill(COL_ACCENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(84.0, 28.0)),
                                )
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        }
                        ExportStatus::Error(err) => {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Erro").strong().color(COL_DANGER));
                            ui.add_space(4.0);
                            ScrollArea::vertical()
                                .id_salt("export_err_scroll")
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    ui.label(RichText::new(err).size(11.0));
                                });
                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Fechar").strong().color(Color32::WHITE),
                                    )
                                    .fill(COL_ACCENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(84.0, 28.0)),
                                )
                                .clicked()
                            {
                                close_clicked = true;
                            }
                        }
                    });
                });
            if !close_clicked {
                self.export_modal = Some(modal);
            }
        }
        self.ui_context_menu(ctx);
        self.ui_modals(ctx);
        let hovered = ctx.input(|i| i.raw.hovered_files.len());
        if hovered > 0 {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("openreel_drop_overlay"),
            ));
            painter.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(9, 9, 11, 205));
            painter.rect_stroke(
                screen.shrink(26.0),
                14.0_f32,
                Stroke::new(2.0_f32, COL_ACCENT),
            );
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Solte aqui para importar mídia",
                FontId::proportional(20.0),
                COL_TEXT,
            );
        }
    }

    fn ui_context_menu(&mut self, ctx: &Context) {
        if let Some(menu) = self.context_menu.clone() {
            let mut action: Option<&'static str> = None;
            let area = egui::Area::new(egui::Id::new("openreel_clip_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(menu.pos)
                .show(ctx, |ui| {
                    egui::Frame::default()
                        .fill(COL_PANEL_2)
                        .stroke(Stroke::new(1.0_f32, COL_BORDER))
                        .show(ui, |ui| {
                            ui.set_min_width(196.0);
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    let has_sel = !self.selected_ids().is_empty();
                                    let item = |ui: &mut Ui, label: &str, enabled: bool| -> bool {
                                        ui.add_enabled(
                                            enabled,
                                            egui::Button::new(
                                                RichText::new(label).size(11.5).color(COL_TEXT),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .min_size(vec2(176.0, 24.0)),
                                        )
                                        .clicked()
                                    };
                                    if item(ui, "✂  Dividir no playhead", true) {
                                        action = Some("split");
                                    }
                                    if item(ui, "⧉  Duplicar", has_sel) {
                                        action = Some("duplicate");
                                    }
                                    if item(ui, "📋  Copiar", has_sel) {
                                        action = Some("copy");
                                    }
                                    if item(ui, "📥  Colar no playhead", !self.clipboard.is_empty())
                                    {
                                        action = Some("paste");
                                    }
                                    ui.separator();
                                    if item(ui, "🗑  Remover", has_sel) {
                                        action = Some("delete");
                                    }
                                });
                                ui.add_space(4.0);
                            });
                            ui.add_space(4.0);
                        });
                });
            self.context_menu_rect = area.response.rect;
            if let Some(act) = action {
                match act {
                    "split" => self.split_selected(),
                    "duplicate" => self.duplicate_selected(),
                    "copy" => self.copy_selected(),
                    "paste" => self.paste_clips(),
                    "delete" => self.delete_selected(),
                    _ => {}
                }
                self.context_menu = None;
            } else {
                let primary_pressed = ctx.input(|i| i.pointer.primary_pressed());
                let pos = ctx.input(|i| i.pointer.interact_pos());
                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.context_menu = None;
                } else if primary_pressed {
                    if let Some(p) = pos {
                        if !self.context_menu_rect.contains(p) {
                            self.context_menu = None;
                        }
                    }
                }
            }
        }
    }

    fn ui_modals(&mut self, ctx: &Context) {
        // Recovery prompt for an autosave left by a previous session.
        if self.pending_recovery.is_some() {
            let mut choice: Option<bool> = None;
            egui::Window::new(RichText::new("Recuperar sessão?").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(440.0);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Encontramos alterações não salvas de uma sessão anterior. Deseja recuperá-las?",
                        )
                        .size(12.0),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Recuperar").strong().color(Color32::WHITE),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(96.0, 28.0)),
                            )
                            .clicked()
                        {
                            choice = Some(true);
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Descartar").size(11.5))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(90.0, 28.0)),
                            )
                            .clicked()
                        {
                            choice = Some(false);
                        }
                    });
                });
            match choice {
                Some(true) => {
                    if let Some(project) = self.pending_recovery.take() {
                        self.past.clear();
                        self.future.clear();
                        self.project = project;
                        self.saved_project = Some(Project::default());
                        self.project_path = None;
                        self.selected = None;
                        self.extra_selected.clear();
                        self.current_time = 0.0;
                        self.playing = false;
                        self.reset_transient_caches();
                        let assets = self.project.assets.clone();
                        self.queue_waveforms(&assets);
                        self.toast_msg("Sessão recuperada.", false);
                    }
                }
                Some(false) => {
                    self.pending_recovery = None;
                    self.clear_autosave();
                }
                None => {}
            }
        }

        // Unsaved changes confirmation (New / Open / Quit).
        if let Some(action) = self.confirm_action.clone() {
            let mut choice: Option<u8> = None;
            egui::Window::new(RichText::new("Alterações não salvas").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(430.0);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "O projeto atual tem alterações que ainda não foram salvas. O que deseja fazer?",
                        )
                        .size(12.0),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Salvar e continuar")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(130.0, 28.0)),
                            )
                            .clicked()
                        {
                            choice = Some(0);
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Descartar").size(11.5))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(88.0, 28.0)),
                            )
                            .clicked()
                        {
                            choice = Some(1);
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancelar").size(11.5))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(84.0, 28.0)),
                            )
                            .clicked()
                        {
                            choice = Some(2);
                        }
                    });
                });
            match choice {
                Some(0) => {
                    if self.save_project() {
                        self.confirm_action = None;
                        self.perform_confirm_action(ctx, action);
                    }
                }
                Some(1) => {
                    self.confirm_action = None;
                    self.clear_autosave();
                    self.perform_confirm_action(ctx, action);
                }
                Some(2) => {
                    self.confirm_action = None;
                }
                _ => {}
            }
        }

        // Recent projects window.
        if self.show_recent {
            let mut chosen: Option<PathBuf> = None;
            let mut close = false;
            egui::Window::new(RichText::new("Projetos recentes").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(430.0);
                    if self.recent_projects.is_empty() {
                        ui.label(
                            RichText::new("Nenhum projeto recente.")
                                .size(11.5)
                                .color(COL_MUTED),
                        );
                    }
                    for path in self.recent_projects.clone() {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        let folder = path
                            .parent()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        let label = format!(
                            "{name}
{folder}"
                        );
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).size(11.0))
                                    .fill(COL_PANEL_2)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(ui.available_width(), 38.0)),
                            )
                            .clicked()
                        {
                            chosen = Some(path.clone());
                            close = true;
                        }
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Fechar").size(11.5))
                                .min_size(vec2(ui.available_width(), 26.0)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                });
            if let Some(path) = chosen {
                self.show_recent = false;
                self.request_open_recent(path);
            } else if close {
                self.show_recent = false;
            }
        }

        if self.show_ffmpeg_help {
            let mut close = false;
            let mut open_download = false;
            let mut retry = false;
            egui::Window::new(RichText::new("FFmpeg não encontrado").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(460.0);
                    ui.label(
                        RichText::new(
                            "O OpenReel usa o FFmpeg/FFprobe para importar mídias, gerar waveforms e exportar vídeos. Instale o FFmpeg e reinicie o app:",
                        )
                        .size(11.5),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new("macOS (Homebrew)").strong().size(11.0));
                    ui.monospace("brew install ffmpeg");
                    ui.add_space(4.0);
                    ui.label(RichText::new("Ubuntu / Debian").strong().size(11.0));
                    ui.monospace("sudo apt install ffmpeg");
                    ui.add_space(4.0);
                    ui.label(RichText::new("Fedora / openSUSE").strong().size(11.0));
                    ui.monospace("sudo dnf install ffmpeg");
                    ui.add_space(4.0);
                    ui.label(RichText::new("Windows").strong().size(11.0));
                    ui.monospace("winget install Gyan.FFmpeg");
                    ui.label(
                        RichText::new(
                            "No instalador MSI/portable do Windows a partir da v0.6.0, o FFmpeg já é incluído na pasta ffmpeg do app.",
                        )
                        .size(10.0)
                        .color(COL_MUTED),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Alternativa: coloque ffmpeg/ffprobe ao lado do executável do OpenReel (ou na subpasta ffmpeg), ou defina as variáveis FFMPEG_PATH e FFPROBE_PATH. O app também procura automaticamente em Program Files, Chocolatey, Scoop e WinGet.",
                        )
                        .size(10.0)
                        .color(COL_MUTED),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Abrir ffmpeg.org")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(132.0, 27.0)),
                            )
                            .clicked()
                        {
                            open_download = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Já instalei — verificar").size(11.5),
                                )
                                .fill(COL_PANEL_3)
                                .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                .min_size(vec2(164.0, 27.0)),
                            )
                            .clicked()
                        {
                            retry = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Fechar").size(11.5))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(84.0, 27.0)),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            if retry {
                self.ffmpeg_ok = binary_available("ffmpeg") && binary_available("ffprobe");
                if self.ffmpeg_ok {
                    self.show_ffmpeg_help = false;
                    self.toast_msg("FFmpeg encontrado! Já pode importar e exportar.", false);
                } else {
                    self.toast_msg(
                        "FFmpeg ainda não encontrado. Instale e clique em verificar novamente.",
                        true,
                    );
                }
            }
            if open_download {
                open_os_url("https://ffmpeg.org/download.html");
            }
            if close {
                self.show_ffmpeg_help = false;
            }
        }

        if self.show_help {
            let mut close = false;
            let mut go_update = false;
            let mut open_github = false;
            let mut open_releases = false;
            egui::Window::new(RichText::new("Ajuda e sobre").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(520.0);
                    ui.horizontal(|ui| {
                        let (logo_rect, _) =
                            ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                        ui.painter().image(
                            self.logo.id(),
                            logo_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.vertical(|ui| {
                            ui.label(RichText::new("OpenReel").strong().size(18.0));
                            ui.label(
                                RichText::new(format!(
                                    "Versão {} · Editor de vídeo open source (MIT)",
                                    update::current_version()
                                ))
                                .size(11.0)
                                .color(COL_MUTED),
                            );
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(if self.ffmpeg_ok {
                                        "● FFmpeg OK"
                                    } else {
                                        "● FFmpeg ausente"
                                    })
                                    .size(10.0)
                                    .color(if self.ffmpeg_ok {
                                        COL_SUCCESS
                                    } else {
                                        COL_WARN
                                    }),
                                );
                                ui.label(
                                    RichText::new("· 100% local, sem upload")
                                        .size(10.0)
                                        .color(COL_MUTED),
                                );
                            });
                        });
                    });
                    ui.add_space(4.0);
                    ui.separator();
                    ui.label(
                        RichText::new("ATALHOS DE TECLADO")
                            .strong()
                            .size(10.0)
                            .color(COL_MUTED),
                    );
                    let shortcuts = [
                        ("Espaço", "Reproduzir / pausar"),
                        ("J / K / L", "Voltar 1s / pausar / reproduzir"),
                        (", / .", "Quadro anterior / próximo"),
                        ("S, C ou ⌘/Ctrl+B", "Dividir clipe no playhead"),
                        ("Del / Backspace", "Remover seleção"),
                        ("⌘/Ctrl+C / V / D", "Copiar / colar / duplicar"),
                        ("⌘/Ctrl+A", "Selecionar todos os clipes"),
                        ("⌘/Ctrl+Z / ⇧Z", "Desfazer / refazer"),
                        ("Z", "Ajustar zoom à timeline"),
                        ("⌘/Ctrl+N / O / S", "Novo / abrir / salvar"),
                        ("F1", "Abrir esta ajuda"),
                    ];
                    egui::Grid::new("openreel_shortcuts")
                        .num_columns(2)
                        .spacing([20.0, 5.0])
                        .show(ui, |ui| {
                            for (key, desc) in shortcuts {
                                ui.label(
                                    RichText::new(key).strong().size(10.5).color(COL_TEXT),
                                );
                                ui.label(RichText::new(desc).size(10.5).color(COL_MUTED));
                                ui.end_row();
                            }
                        });
                    ui.add_space(4.0);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Verificar atualizações").size(11.0),
                                )
                                .fill(COL_PANEL_3)
                                .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                .min_size(vec2(140.0, 26.0)),
                            )
                            .clicked()
                        {
                            go_update = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("GitHub").size(11.0))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(72.0, 26.0)),
                            )
                            .clicked()
                        {
                            open_github = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Releases").size(11.0))
                                    .fill(COL_PANEL_3)
                                    .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                    .min_size(vec2(78.0, 26.0)),
                            )
                            .clicked()
                        {
                            open_releases = true;
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Inspirado no OpenCut (MIT). FFmpeg/FFprobe são requisitos de runtime; as legendas automáticas usam whisper.cpp local. O OpenReel não é afiliado ao CapCut/ByteDance.",
                        )
                        .size(9.5)
                        .color(COL_MUTED),
                    );
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Fechar").strong().color(Color32::WHITE),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(84.0, 28.0)),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            if go_update {
                self.show_help = false;
                self.show_update = true;
                self.start_update_check(ctx);
            }
            if open_github {
                open_os_url("https://github.com/St3rbenK/openreel");
            }
            if open_releases {
                open_os_url("https://github.com/St3rbenK/openreel/releases");
            }
            if close {
                self.show_help = false;
            }
        }

        // Update dialog / "localzinho" de atualização.
        if self.show_update {
            let available = self.update_available.clone();
            let info = self.update_info.clone();
            let checking = self.update_checking;
            let error = self.update_error.clone();
            let downloading = self.update_downloading;
            let progress = self.update_download_progress;
            let done = self.update_download_done.clone();
            let dl_asset = self.update_download_asset.clone();
            let mut close = false;
            let mut retry = false;
            let mut download_asset: Option<update::ReleaseAsset> = None;
            let mut open_url: Option<String> = None;
            let mut open_path: Option<PathBuf> = None;
            let mut reveal_path: Option<PathBuf> = None;

            egui::Window::new(RichText::new("Atualizações").strong())
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(480.0);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("OpenReel v{}", update::current_version()))
                                .strong()
                                .size(12.5),
                        );
                        ui.label(
                            RichText::new("· verificação via GitHub Releases")
                                .size(10.0)
                                .color(COL_MUTED),
                        );
                    });
                    ui.add_space(4.0);
                    if checking {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Verificando atualizações…").size(11.5));
                        });
                    }
                    if let Some(err) = &error {
                        ui.label(
                            RichText::new(err)
                                .size(11.0)
                                .color(COL_DANGER),
                        );
                    }
                    if let Some(av) = &available {
                        ui.label(
                            RichText::new(format!("Nova versão v{} disponível!", av.version))
                                .strong()
                                .size(13.0)
                                .color(COL_SUCCESS),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Você está na v{}. Atualize para receber as novidades e correções.",
                                update::current_version()
                            ))
                            .size(10.5)
                            .color(COL_MUTED),
                        );
                        if !av.body.trim().is_empty() {
                            ui.add_space(4.0);
                            ScrollArea::vertical()
                                .id_salt("update_notes_scroll")
                                .max_height(140.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(av.body.trim())
                                            .size(10.5)
                                            .color(COL_MUTED),
                                    );
                                });
                        }
                        ui.add_space(6.0);
                        if let Some(asset) = update::recommended_asset(&av.assets) {
                            ui.label(
                                RichText::new(format!(
                                    "Instalador recomendado para este sistema: {}",
                                    asset.name
                                ))
                                .size(10.5)
                                .color(COL_TEXT),
                            );
                            if downloading {
                                let bar_w = ui.available_width().min(420.0);
                                let (bar_rect, _) =
                                    ui.allocate_exact_size(vec2(bar_w, 8.0), Sense::hover());
                                let painter = ui.painter();
                                painter.rect_filled(bar_rect, 4.0, COL_PANEL_2);
                                let fill_w = bar_rect.width() * progress.clamp(0.0, 1.0);
                                painter.rect_filled(
                                    Rect::from_min_size(
                                        bar_rect.min,
                                        vec2(fill_w, bar_rect.height()),
                                    ),
                                    4.0,
                                    COL_ACCENT,
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "Baixando {}… {:.0}%",
                                        dl_asset.as_deref().unwrap_or("instalador"),
                                        progress * 100.0
                                    ))
                                    .size(10.5)
                                    .color(COL_MUTED),
                                );
                            } else {
                                let btn = egui::Button::new(
                                    RichText::new("⬇ Baixar instalador")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(COL_ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(160.0, 28.0));
                                if ui.add(btn).clicked() {
                                    download_asset = Some(asset.clone());
                                }
                            }
                        }
                        if let Some(result) = &done {
                            ui.add_space(4.0);
                            match result {
                                Ok(path) => {
                                    ui.label(
                                        RichText::new("Instalador baixado com sucesso!")
                                            .strong()
                                            .size(11.5)
                                            .color(COL_SUCCESS),
                                    );
                                    ScrollArea::horizontal()
                                        .id_salt("update_download_path_scroll")
                                        .show(ui, |ui| {
                                            ui.monospace(
                                                RichText::new(path.display().to_string())
                                                    .size(10.0),
                                            );
                                        });
                                    ui.horizontal(|ui| {
                                        let open_btn = egui::Button::new(
                                            RichText::new("Abrir instalador")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(COL_ACCENT)
                                        .stroke(Stroke::NONE)
                                        .min_size(vec2(130.0, 27.0));
                                        if ui.add(open_btn).clicked() {
                                            open_path = Some(path.clone());
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Mostrar pasta").size(11.0),
                                                )
                                                .fill(COL_PANEL_3)
                                                .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                                .min_size(vec2(104.0, 27.0)),
                                            )
                                            .clicked()
                                        {
                                            reveal_path = Some(path.clone());
                                        }
                                    });
                                }
                                Err(e) => {
                                    ui.label(
                                        RichText::new(format!("Falha no download: {e}"))
                                            .size(11.0)
                                            .color(COL_DANGER),
                                    );
                                }
                            }
                        }
                        if !downloading && !av.assets.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Outros instaladores desta versão:")
                                    .size(10.0)
                                    .color(COL_MUTED),
                            );
                            ui.horizontal_wrapped(|ui| {
                                for asset in &av.assets {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(&asset.name).size(9.5),
                                            )
                                            .small(),
                                        )
                                        .on_hover_text(format!(
                                            "Baixar {} ({:.1} MB)",
                                            asset.name,
                                            asset.size as f64 / 1_000_000.0
                                        ))
                                        .clicked()
                                    {
                                        download_asset = Some(asset.clone());
                                    }
                                }
                            });
                        }
                        if !av.html_url.is_empty() {
                            ui.add_space(4.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Abrir página da release no navegador")
                                            .size(10.5),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE),
                                )
                                .clicked()
                            {
                                open_url = Some(av.html_url.clone());
                            }
                        }
                    } else if !checking {
                        if let Some(info) = &info {
                            ui.label(
                                RichText::new(format!(
                                    "Você está na versão mais recente (v{} · release {}).",
                                    update::current_version(),
                                    info.tag
                                ))
                                .size(11.5)
                                .color(COL_SUCCESS),
                            );
                        } else if error.is_none() {
                            ui.label(
                                RichText::new(
                                    "Clique em verificar para consultar a última release no GitHub.",
                                )
                                .size(11.0)
                                .color(COL_MUTED),
                            );
                        }
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Verificar novamente").size(11.0),
                                )
                                .fill(COL_PANEL_3)
                                .stroke(Stroke::new(1.0_f32, COL_BORDER))
                                .min_size(vec2(140.0, 27.0)),
                            )
                            .clicked()
                        {
                            retry = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Fechar")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(COL_ACCENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(84.0, 27.0)),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                });
            if retry {
                self.update_download_done = None;
                self.start_update_check(ctx);
            }
            if let Some(asset) = download_asset {
                self.start_update_download(asset, ctx);
            }
            if let Some(url) = open_url {
                open_os_url(&url);
            }
            if let Some(path) = open_path {
                open_os_path(&path);
            }
            if let Some(path) = reveal_path {
                reveal_os_path(&path);
            }
            if close {
                self.show_update = false;
            }
        }
    }

    // ------------------------------------------------------------------
    // Per-frame update
    // ------------------------------------------------------------------

    fn handle_shortcuts(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let undo = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        let redo = ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            ) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
        });
        let save_as = ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::S,
            )
        });
        let save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let open = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
        let new = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N));
        if redo {
            self.redo();
        } else if undo {
            self.undo();
        }
        if new {
            self.request_new();
        } else if open {
            self.request_open();
        } else if save_as {
            self.save_project_as();
        } else if save {
            self.save_project();
        }
        let space = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        if space {
            self.toggle_play();
        }
        let split = ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::S)
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::B)
        });
        if split {
            self.split_selected();
        }
        let delete = ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        });
        if delete {
            self.delete_selected();
        }
        let copy = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::C));
        let paste = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::V));
        let duplicate = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D));
        let select_all = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A));
        if copy {
            self.copy_selected();
        }
        if paste {
            self.paste_clips();
        }
        if duplicate {
            self.duplicate_selected();
        }
        if select_all {
            self.select_all_clips();
        }
        let fit = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Z));
        if fit {
            let total = self.total().max(5.0) as f32;
            let usable = (ctx.screen_rect().width() - 252.0 - 282.0 - 180.0).max(300.0);
            self.pps = (usable / total).clamp(20.0, 220.0);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::J)) {
            let t = (self.current_time - 1.0).max(0.0);
            self.seek(t);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::K)) {
            self.playing = false;
            self.stop_audio();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::L)) {
            if !self.playing {
                self.toggle_play();
            }
        }
        let step = 1.0 / self.project.fps.max(1.0);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Comma)) {
            self.playing = false;
            self.stop_audio();
            self.current_time = (self.current_time - step).max(0.0);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Period)) {
            self.playing = false;
            self.stop_audio();
            self.current_time = (self.current_time + step).min(self.total());
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.show_help = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.context_menu = None;
            self.preview_drag = None;
            self.extra_selected.clear();
            self.show_help = false;
            self.show_recent = false;
            self.show_update = false;
        }
        let split_c = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C));
        if split_c {
            self.split_selected();
        }
    }
}

impl Drop for OpenReelApp {
    fn drop(&mut self) {
        for (_, layer) in self.layers.drain() {
            layer.stop.store(true, Ordering::Relaxed);
        }
        self.stop_audio();
    }
}

impl eframe::App for OpenReelApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().min(0.1);
        self.last_frame = now;

        if ctx.input(|i| i.viewport().close_requested()) && self.is_dirty() && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_action = Some(ConfirmAction::Quit);
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.import_paths(dropped);
        }

        self.handle_shortcuts(ctx);

        if !self.update_checked {
            self.update_checked = true;
            self.start_update_check(ctx);
            if !self.startup_paths.is_empty() {
                let paths = std::mem::take(&mut self.startup_paths);
                if let Some(project_file) = paths
                    .iter()
                    .find(|p| p.to_string_lossy().to_lowercase().ends_with(".json"))
                {
                    self.do_open_project_path(project_file.clone());
                } else {
                    self.import_paths(paths);
                }
            }
        }

        if self.playing {
            let total = self.total();
            self.current_time += dt;
            if self.current_time >= total {
                if self.loop_playback && total > 0.0 {
                    self.current_time = 0.0;
                    self.stop_audio();
                    self.ensure_audio_preview();
                } else {
                    self.current_time = total;
                    self.playing = false;
                    self.stop_audio();
                    self.snap_line = None;
                }
            } else {
                self.ensure_audio_preview();
            }
            ctx.request_repaint();
        }

        self.poll_waveforms();
        if self.pending_waveforms > 0 {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        if self.pending_recovery.is_none()
            && self.is_dirty()
            && self.last_autosave.elapsed() > Duration::from_millis(2500)
        {
            self.last_autosave = Instant::now();
            let _ = project_io::save(&app_paths::autosave_path(), &self.project);
        }

        let title = format!(
            "{}{} — OpenReel",
            if self.project.name.trim().is_empty() {
                "Sem título"
            } else {
                self.project.name.trim()
            },
            if self.is_dirty() { " •" } else { "" }
        );
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        self.poll_update(ctx);
        self.poll_autocaption(ctx);

        self.ensure_thumbnails(ctx);
        self.ui_top(ctx);
        self.ui_left(ctx);
        self.ui_right(ctx);
        self.ui_timeline(ctx);
        self.ui_center(ctx);
        self.ui_overlays(ctx);
    }
}
