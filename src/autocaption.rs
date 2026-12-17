//! Automatic captions: the timeline's sound is transcribed locally by
//! whisper.cpp. The multilingual model is downloaded once, from a pinned
//! Hugging Face revision, and checked against its SHA-256.
//! Adapted from OpenCut's `autocaption.rs` (MIT).

use crate::app_paths;
use crate::effects::{atempo_chain, audio_fx_filters};
use crate::model::{Clip, Project, TrackId};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const SAMPLE_RATE: u32 = 16_000;
const MAX_CAPTION_CHARS: i32 = 42;
const MODEL_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    code: &'static str,
    name: &'static str,
}

impl Language {
    pub const AUTO: Self = Self {
        code: "auto",
        name: "Automático",
    };

    pub const ALL: [Self; 17] = [
        Self::AUTO,
        Self {
            code: "pt",
            name: "Português",
        },
        Self {
            code: "en",
            name: "English",
        },
        Self {
            code: "es",
            name: "Español",
        },
        Self {
            code: "fr",
            name: "Français",
        },
        Self {
            code: "de",
            name: "Deutsch",
        },
        Self {
            code: "it",
            name: "Italiano",
        },
        Self {
            code: "nl",
            name: "Nederlands",
        },
        Self {
            code: "ru",
            name: "Русский",
        },
        Self {
            code: "ja",
            name: "日本語",
        },
        Self {
            code: "ko",
            name: "한국어",
        },
        Self {
            code: "zh",
            name: "中文",
        },
        Self {
            code: "ar",
            name: "العربية",
        },
        Self {
            code: "hi",
            name: "हिन्दी",
        },
        Self {
            code: "tr",
            name: "Türkçe",
        },
        Self {
            code: "pl",
            name: "Polski",
        },
        Self {
            code: "id",
            name: "Bahasa Indonesia",
        },
    ];

    pub fn label(self) -> &'static str {
        self.name
    }

    pub fn code(self) -> &'static str {
        self.code
    }

    pub fn from_system() -> Self {
        let locale = sys_locale::get_locale().unwrap_or_default().to_lowercase();
        let prefix = locale.split(['-', '_']).next().unwrap_or_default();
        Self::ALL
            .into_iter()
            .skip(1)
            .find(|language| language.code == prefix)
            .unwrap_or(Self::AUTO)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Fast,
    Better,
    Best,
}

struct Model {
    file: &'static str,
    size: u64,
    sha256: &'static str,
}

impl Quality {
    fn model(self) -> Model {
        match self {
            Self::Fast => Model {
                file: "ggml-base-q8_0.bin",
                size: 81_768_585,
                sha256: "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9",
            },
            Self::Better => Model {
                file: "ggml-small-q8_0.bin",
                size: 264_464_607,
                sha256: "49c8fb02b65e6049d5fa6c04f81f53b867b5ec9540406812c643f177317f779f",
            },
            Self::Best => Model {
                file: "ggml-medium-q5_0.bin",
                size: 539_212_467,
                sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
            },
        }
    }

    pub const ALL: [Self; 3] = [Self::Fast, Self::Better, Self::Best];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "Rápido (81 MB)",
            Self::Better => "Melhor (264 MB)",
            Self::Best => "Máximo (539 MB)",
        }
    }

    pub fn is_downloaded(self) -> bool {
        let model = self.model();
        model_path(&model)
            .metadata()
            .map(|meta| meta.len() == model.size)
            .unwrap_or(false)
    }
}

fn models_dir() -> PathBuf {
    app_paths::config_dir().join("models")
}

fn model_path(model: &Model) -> PathBuf {
    models_dir().join(model.file)
}

pub enum Event {
    Downloading(f32),
    Reading,
    Transcribing(f32),
    Done(Vec<(f64, f64, String)>),
    Failed(String),
}

pub fn spawn(
    project: Project,
    quality: Quality,
    language: Language,
    cancel: Arc<AtomicBool>,
) -> Receiver<Event> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("auto-captions".into())
        .spawn(move || {
            let result = run(project, quality, language, &cancel, &tx);
            let _ = tx.send(match result {
                Ok(cues) => Event::Done(cues),
                Err(error) => Event::Failed(error),
            });
        })
        .expect("failed to start auto caption thread");
    rx
}

fn run(
    project: Project,
    quality: Quality,
    language: Language,
    cancel: &Arc<AtomicBool>,
    events: &Sender<Event>,
) -> Result<Vec<(f64, f64, String)>, String> {
    let model = quality.model();
    let path = model_path(&model);
    if !quality.is_downloaded() {
        download(&model, &path, cancel, events)?;
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("Cancelado.".into());
    }
    let _ = events.send(Event::Reading);
    let samples = timeline_audio(&project, cancel)?;
    if samples.is_empty() {
        return Err("A timeline não tem áudio para transcrever.".into());
    }
    transcribe(&path, &samples, language, cancel, events)
}

fn download(
    model: &Model,
    path: &Path,
    cancel: &AtomicBool,
    events: &Sender<Event>,
) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| format!("Não foi possível criar a pasta de modelos: {e}"))?;
    let partial = path.with_extension("part");
    let url = format!("{MODEL_BASE_URL}/{}", model.file);
    let response = ureq::get(&url)
        .set(
            "User-Agent",
            &format!("OpenReel/{}", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("Não foi possível baixar o modelo de fala: {e}"))?;
    let mut reader = response.into_reader();
    let mut file = std::fs::File::create(&partial)
        .map_err(|e| format!("Não foi possível salvar o modelo: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut received: u64 = 0;
    let mut last_report: u64 = 0;
    let _ = events.send(Event::Downloading(0.0));
    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(&partial);
            return Err("Cancelado.".into());
        }
        let count = reader
            .read(&mut buffer)
            .map_err(|e| format!("Download do modelo interrompido: {e}"))?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        file.write_all(&buffer[..count])
            .map_err(|e| format!("Não foi possível salvar o modelo: {e}"))?;
        received += count as u64;
        if received - last_report > (1 << 20) {
            last_report = received;
            let _ = events.send(Event::Downloading(
                (received as f32 / model.size as f32).min(1.0),
            ));
        }
    }
    drop(file);
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if digest != model.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Err(
            "O modelo baixado está corrompido (checksum inválido). Tente novamente.".into(),
        );
    }
    std::fs::rename(&partial, path).map_err(|e| format!("Não foi possível salvar o modelo: {e}"))
}

fn timeline_audio(project: &Project, cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    let total = project.total_duration();
    if total <= 0.01 {
        return Err("A timeline está vazia.".into());
    }
    let mut clips: Vec<Clip> = project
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
    let ffmpeg = crate::media::find_binary("ffmpeg");
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
    ];
    let mut filters: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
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
        let delay_ms = (clip.start.max(0.0) * 1000.0).round() as u64;
        if let Some(duck) = crate::effects::duck_volume_expr(project, clip, 0.0) {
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
        return Err("Nenhum clipe com áudio na timeline para transcrever.".into());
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
    args.push("-ac".into());
    args.push("1".into());
    args.push("-ar".into());
    args.push(SAMPLE_RATE.to_string());
    args.push("-f".into());
    args.push("s16le".into());
    args.push("-".into());
    let mut child = Command::new(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| crate::media::spawn_error("FFmpeg", &ffmpeg, &e))?;
    let mut stdout = child.stdout.take().unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelado.".into());
        }
        let n = stdout
            .read(&mut buf)
            .map_err(|e| format!("Erro ao extrair áudio: {e}"))?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Erro ao aguardar FFmpeg: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "FFmpeg não conseguiu extrair o áudio: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let samples: Vec<f32> = raw
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    Ok(samples)
}

fn transcribe(
    model: &Path,
    samples: &[f32],
    language: Language,
    cancel: &Arc<AtomicBool>,
    events: &Sender<Event>,
) -> Result<Vec<(f64, f64, String)>, String> {
    let context = WhisperContext::new_with_params(model, WhisperContextParameters::default())
        .map_err(|e| format!("Não foi possível carregar o modelo de fala: {e}"))?;
    let mut state = context
        .create_state()
        .map_err(|e| format!("Não foi possível iniciar o reconhecimento de fala: {e}"))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language.code()));
    params.set_n_threads(
        std::thread::available_parallelism()
            .map(|n| n.get().min(8))
            .unwrap_or(4) as i32,
    );
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_token_timestamps(true);
    params.set_max_len(MAX_CAPTION_CHARS);
    params.set_split_on_word(true);
    let progress = events.clone();
    params.set_progress_callback_safe(move |percent: i32| {
        let _ = progress.send(Event::Transcribing(percent as f32 / 100.0));
    });
    unsafe extern "C" fn should_abort(flag: *mut std::ffi::c_void) -> bool {
        unsafe { &*(flag as *const AtomicBool) }.load(Ordering::SeqCst)
    }
    unsafe {
        params.set_abort_callback(Some(should_abort));
        params.set_abort_callback_user_data(Arc::as_ptr(cancel) as *mut std::ffi::c_void);
    }
    let _ = events.send(Event::Transcribing(0.0));
    state.full(params, samples).map_err(|e| {
        if cancel.load(Ordering::SeqCst) {
            "Cancelado.".to_string()
        } else {
            format!("Falha no reconhecimento de fala: {e}")
        }
    })?;
    let mut cues = Vec::new();
    for segment in state.as_iter() {
        let text = segment
            .to_str_lossy()
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        let marker = (text.starts_with('[') && text.ends_with(']'))
            || (text.starts_with('(') && text.ends_with(')'));
        if text.is_empty() || marker {
            continue;
        }
        let start = segment.start_timestamp() as f64 / 100.0;
        let end = (segment.end_timestamp() as f64 / 100.0).max(start + 0.3);
        cues.push((start, end, text));
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "baixa o modelo e usa OPENREEL_SPEECH_FIXTURE"]
    fn live_transcribes_speech() {
        let Some(path) = std::env::var_os("OPENREEL_SPEECH_FIXTURE").map(PathBuf::from) else {
            panic!("set OPENREEL_SPEECH_FIXTURE to an audio/video file with speech");
        };
        let mut asset = crate::media::probe_media(&path.to_string_lossy()).unwrap();
        let id = asset.id.clone();
        asset.id = id.clone();
        let project = Project {
            name: "Speech test".into(),
            width: 1280,
            height: 720,
            fps: 30.0,
            assets: vec![asset.clone()],
            auto_duck: None,
            clips: vec![Clip {
                id: "c1".into(),
                asset_id: id,
                track: TrackId::Video,
                start: 0.0,
                duration: asset.duration.max(0.5),
                in_point: 0.0,
                volume: Some(1.0),
                speed: Some(1.0),
                ..Default::default()
            }],
        };
        let rx = spawn(
            project,
            Quality::Fast,
            Language::ALL[1],
            Arc::new(AtomicBool::new(false)),
        );
        let mut cues = Vec::new();
        while let Ok(event) = rx.recv() {
            match event {
                Event::Downloading(p) => eprintln!("download {:.0}%", p * 100.0),
                Event::Reading => eprintln!("reading audio"),
                Event::Transcribing(p) => eprintln!("transcribing {:.0}%", p * 100.0),
                Event::Done(found) => {
                    cues = found;
                    break;
                }
                Event::Failed(error) => panic!("{error}"),
            }
        }
        for (start, end, text) in &cues {
            eprintln!("{start:5.2} -> {end:5.2}  {text}");
        }
        assert!(!cues.is_empty());
        let all = cues
            .iter()
            .map(|(_, _, t)| t.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            all.contains("teste") || all.contains("legenda") || all.contains("olá"),
            "{all}"
        );
    }
}
