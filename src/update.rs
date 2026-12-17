//! In-app update checker and installer downloader backed by GitHub Releases.
use serde::Deserialize;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub const REPO: &str = match option_env!("OPENREEL_REPO") {
    Some(repo) => repo,
    None => "St3rbenK/openreel",
};

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub html_url: String,
    pub body: String,
    pub assets: Vec<ReleaseAsset>,
}

pub fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let trimmed = value.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn check_latest() -> Result<ReleaseInfo, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = ureq::get(&url)
        .set("User-Agent", &format!("OpenReel/{}", current_version()))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => {
                "Ainda não há releases publicadas no GitHub.".to_string()
            }
            ureq::Error::Status(code, _) => {
                format!("GitHub respondeu com erro HTTP {code}.")
            }
            other => format!("Falha ao verificar atualizações: {other}"),
        })?;
    let json: serde_json::Value = response
        .into_json()
        .map_err(|e| format!("Resposta inválida do GitHub: {e}"))?;

    let tag = json["tag_name"].as_str().unwrap_or("").to_string();
    if tag.is_empty() {
        return Err("Release sem tag de versão.".into());
    }
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let assets = json["assets"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    Some(ReleaseAsset {
                        name: a["name"].as_str()?.to_string(),
                        browser_download_url: a["browser_download_url"].as_str()?.to_string(),
                        size: a["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ReleaseInfo {
        html_url: json["html_url"].as_str().unwrap_or("").to_string(),
        body: json["body"].as_str().unwrap_or("").to_string(),
        tag,
        version,
        assets,
    })
}

fn linux_prefers_rpm() -> bool {
    let Ok(content) = std::fs::read_to_string("/etc/os-release") else {
        return false;
    };
    let lower = content.to_lowercase();
    [
        "fedora", "rhel", "centos", "suse", "opensuse", "rocky", "alma",
    ]
    .iter()
    .any(|id| lower.contains(id))
}

pub fn recommended_asset<'a>(assets: &'a [ReleaseAsset]) -> Option<&'a ReleaseAsset> {
    let os = std::env::consts::OS;
    let matches = |asset: &ReleaseAsset, ext: &str, needle: &str| {
        let name = asset.name.to_lowercase();
        name.ends_with(ext) && name.contains(needle)
    };
    match os {
        "macos" => {
            let candidates: Vec<&ReleaseAsset> = assets
                .iter()
                .filter(|a| a.name.to_lowercase().ends_with(".dmg"))
                .collect();
            if let Some(universal) = candidates
                .iter()
                .find(|a| a.name.to_lowercase().contains("universal"))
            {
                return Some(universal);
            }
            let arch = std::env::consts::ARCH;
            let needle = if arch == "aarch64" {
                "aarch64"
            } else {
                "x86_64"
            };
            candidates
                .iter()
                .find(|a| a.name.to_lowercase().contains(needle))
                .copied()
                .or_else(|| candidates.first().copied())
        }
        "windows" => assets
            .iter()
            .find(|a| matches(a, ".msi", "windows"))
            .or_else(|| assets.iter().find(|a| matches(a, ".msi", "")))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| matches(a, ".exe", "windows") || matches(a, ".exe", "setup"))
            }),
        "linux" => {
            let prefer_rpm = linux_prefers_rpm();
            let primary = if prefer_rpm { ".rpm" } else { ".deb" };
            let secondary = if prefer_rpm { ".deb" } else { ".rpm" };
            assets
                .iter()
                .find(|a| matches(a, primary, "linux"))
                .or_else(|| assets.iter().find(|a| matches(a, primary, "")))
                .or_else(|| assets.iter().find(|a| matches(a, secondary, "linux")))
                .or_else(|| assets.iter().find(|a| matches(a, secondary, "")))
        }
        _ => assets.first(),
    }
}

pub fn download_asset(
    url: &str,
    destination: &Path,
    mut on_progress: impl FnMut(f32),
) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Não foi possível criar pasta: {e}"))?;
    }
    let response = ureq::get(url)
        .set("User-Agent", &format!("OpenReel/{}", current_version()))
        .call()
        .map_err(|e| format!("Falha ao baixar atualização: {e}"))?;
    let total: u64 = response
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = response.into_reader();
    let mut file =
        File::create(destination).map_err(|e| format!("Não foi possível criar o arquivo: {e}"))?;
    let mut buffer = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|e| format!("Erro durante o download: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n])
            .map_err(|e| format!("Erro ao salvar o instalador: {e}"))?;
        downloaded += n as u64;
        if total > 0 {
            on_progress((downloaded as f32 / total as f32).clamp(0.0, 1.0));
        }
    }
    file.flush().ok();
    on_progress(1.0);
    Ok(())
}

pub fn downloads_dir() -> std::path::PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(&home).join("Downloads");
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return std::path::PathBuf::from(profile).join("Downloads");
    }
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("1.2.3-beta"), Some((1, 2, 3)));
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
    }

    #[test]
    #[ignore = "consulta a API real do GitHub"]
    fn live_latest_release_check() {
        let info = check_latest().expect("GitHub release check failed");
        assert!(!info.tag.is_empty());
        assert!(parse_version(&info.version).is_some());
        assert!(!info.assets.is_empty());
        assert!(recommended_asset(&info.assets).is_some());
    }

    #[test]
    fn picks_platform_asset() {
        let assets = vec![
            ReleaseAsset {
                name: "OpenReel-macos-universal.dmg".into(),
                browser_download_url: "https://example.com/a".into(),
                size: 1,
            },
            ReleaseAsset {
                name: "OpenReel-linux-x86_64.deb".into(),
                browser_download_url: "https://example.com/b".into(),
                size: 1,
            },
            ReleaseAsset {
                name: "OpenReel-linux-x86_64.rpm".into(),
                browser_download_url: "https://example.com/c".into(),
                size: 1,
            },
            ReleaseAsset {
                name: "OpenReel-windows-x86_64.msi".into(),
                browser_download_url: "https://example.com/d".into(),
                size: 1,
            },
        ];
        let picked = recommended_asset(&assets).unwrap();
        match std::env::consts::OS {
            "macos" => assert!(picked.name.ends_with(".dmg")),
            "windows" => assert!(picked.name.ends_with(".msi")),
            "linux" => assert!(picked.name.ends_with(".deb") || picked.name.ends_with(".rpm")),
            _ => {}
        }
    }
}
