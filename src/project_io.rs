//! Project files (`.openreel.json`): the edit saved as readable JSON,
//! inspired by OpenCut's project file format (atomic writes + relative
//! media paths so a moved project folder can relink its media).

use crate::model::Project;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

pub const EXTENSION: &str = "openreel.json";
const FORMAT: &str = "openreel-project";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: String,
    version: u32,
    app_version: String,
    #[serde(default)]
    relative_paths: HashMap<String, PathBuf>,
    project: Project,
}

pub struct Loaded {
    pub project: Project,
    pub missing: Vec<String>,
}

fn relative_to(target: &Path, base: &Path) -> Option<PathBuf> {
    let target: Vec<Component> = target.components().collect();
    let base: Vec<Component> = base.components().collect();
    let common = target.iter().zip(&base).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let mut relative = PathBuf::new();
    for _ in common..base.len() {
        relative.push("..");
    }
    for part in &target[common..] {
        relative.push(part.as_os_str());
    }
    Some(relative)
}

pub fn save(path: &Path, project: &Project) -> Result<(), String> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let relative_paths = project
        .assets
        .iter()
        .filter_map(|asset| {
            Some((
                asset.id.clone(),
                relative_to(Path::new(&asset.path), folder)?,
            ))
        })
        .collect();
    let file = ProjectFile {
        format: FORMAT.to_string(),
        version: VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        relative_paths,
        project: project.clone(),
    };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Não foi possível salvar: {e}"))?;
    }
    // Write beside, then swap in, so a crash never leaves half a project.
    let partial = path.with_extension("openreel-partial");
    std::fs::write(&partial, json).map_err(|e| format!("Não foi possível salvar: {e}"))?;
    std::fs::rename(&partial, path).map_err(|e| format!("Não foi possível salvar: {e}"))
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let json = std::fs::read_to_string(path).map_err(|e| format!("Não foi possível abrir: {e}"))?;
    let file: ProjectFile =
        serde_json::from_str(&json).map_err(|e| format!("Arquivo de projeto inválido: {e}"))?;
    if file.format != FORMAT {
        return Err("Este arquivo não é um projeto do OpenReel".into());
    }
    if file.version > VERSION {
        return Err(format!(
            "Projeto criado por uma versão mais nova do OpenReel ({}). Atualize o app.",
            file.app_version
        ));
    }
    let mut project = file.project;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut missing = Vec::new();
    for asset in &mut project.assets {
        let original = PathBuf::from(&asset.path);
        if original.exists() {
            continue;
        }
        let moved = file
            .relative_paths
            .get(&asset.id)
            .map(|rel| folder.join(rel))
            .filter(|candidate| candidate.exists());
        match moved {
            Some(found) => asset.path = found.to_string_lossy().to_string(),
            None => missing.push(asset.name.clone()),
        }
    }
    Ok(Loaded { project, missing })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, MediaAsset, MediaKind, Project, TrackId};

    #[test]
    fn project_round_trips_and_reports_missing_media() {
        let dir =
            std::env::temp_dir().join(format!("openreel-project-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let media = dir.join("clip.mp4");
        std::fs::write(&media, b"fake").unwrap();
        let project = Project {
            name: "Teste".into(),
            width: 1080,
            height: 1920,
            fps: 30.0,
            auto_duck: None,
            assets: vec![MediaAsset {
                id: "a1".into(),
                name: "clip.mp4".into(),
                path: media.to_string_lossy().to_string(),
                kind: MediaKind::Video,
                duration: 3.0,
                width: 1080,
                height: 1920,
                has_audio: true,
            }],
            clips: vec![Clip {
                id: "c1".into(),
                asset_id: "a1".into(),
                track: TrackId::Video,
                start: 0.0,
                duration: 3.0,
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
                ..Default::default()
            }],
        };
        let file = dir.join("proj.openreel.json");
        save(&file, &project).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.project, project);
        assert!(loaded.missing.is_empty());

        std::fs::remove_file(&media).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.missing, vec!["clip.mp4".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
