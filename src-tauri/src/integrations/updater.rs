use crate::discovery::detect_local_os;
use crate::integrations::streaming::open_url_or_path;
use crate::models::{OsKind, UpdateInfo};
use serde::Deserialize;
use std::time::Duration;

const GITHUB_RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/luizcfs/sync-systems/releases/latest";
const GITHUB_REPO_PREFIX: &str = "https://github.com/luizcfs/sync-systems/";
const GITHUB_OBJECTS_PREFIX: &str = "https://objects.githubusercontent.com/";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn select_best_asset_for_os(
    os: OsKind,
    assets: &[(String, String)],
) -> Option<(String, String)> {
    match os {
        OsKind::Macos => assets
            .iter()
            .find(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                lower.ends_with(".dmg") && (lower.contains("aarch64") || lower.contains("arm64"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|(name, _)| name.to_ascii_lowercase().ends_with(".dmg"))
            })
            .cloned(),
        OsKind::Windows => assets
            .iter()
            .find(|(name, _)| name.to_ascii_lowercase().ends_with("-setup.exe"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|(name, _)| name.to_ascii_lowercase().ends_with(".exe"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|(name, _)| name.to_ascii_lowercase().ends_with(".msi"))
            })
            .cloned(),
        OsKind::Steamos | OsKind::Linux => assets
            .iter()
            .find(|(name, _)| name.to_ascii_lowercase().ends_with(".appimage"))
            .cloned(),
        _ => None,
    }
}

pub async fn check_github_updates() -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("Erro ao inicializar cliente HTTP: {e}"))?;

    let resp = client
        .get(GITHUB_RELEASES_LATEST_API)
        .header("User-Agent", format!("SyncSystems/{CURRENT_VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Não foi possível consultar atualizações no GitHub: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub Releases respondeu com status {} ao checar atualizações.",
            resp.status()
        ));
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Erro ao ler JSON de release do GitHub: {e}"))?;

    let latest_version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    let update_available = is_newer_version(CURRENT_VERSION, &release.tag_name);

    let asset_pairs: Vec<(String, String)> = release
        .assets
        .into_iter()
        .map(|a| (a.name, a.browser_download_url))
        .collect();
    let best_asset = select_best_asset_for_os(detect_local_os(), &asset_pairs);

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        latest_version,
        update_available,
        release_name: release.name,
        release_notes: release.body,
        release_url: release.html_url,
        asset_name: best_asset.as_ref().map(|(n, _)| n.clone()),
        download_url: best_asset.map(|(_, u)| u),
        published_at: release.published_at,
    })
}

pub fn open_validated_release_url(url: &str) -> Result<String, String> {
    if !url.starts_with(GITHUB_REPO_PREFIX) && !url.starts_with(GITHUB_OBJECTS_PREFIX) {
        return Err("URL de atualização recusada: apenas links oficiais do repositório são permitidos.".into());
    }
    open_url_or_path(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("0.3.0", "v0.4.0"));
        assert!(is_newer_version("0.3.0", "0.3.1"));
        assert!(!is_newer_version("0.3.0", "v0.3.0"));
        assert!(!is_newer_version("0.4.0", "v0.3.9"));
        assert!(is_newer_version("0.9.9", "v1.0.0"));
    }

    #[test]
    fn selects_platform_specific_installer_asset() {
        let assets = vec![
            (
                "SyncSystems_0.4.0_x64-setup.exe".to_string(),
                "https://github.com/luizcfs/sync-systems/releases/download/v0.4.0/SyncSystems_0.4.0_x64-setup.exe".to_string(),
            ),
            (
                "SyncSystems_0.4.0_aarch64.dmg".to_string(),
                "https://github.com/luizcfs/sync-systems/releases/download/v0.4.0/SyncSystems_0.4.0_aarch64.dmg".to_string(),
            ),
            (
                "SyncSystems_0.4.0_amd64.AppImage".to_string(),
                "https://github.com/luizcfs/sync-systems/releases/download/v0.4.0/SyncSystems_0.4.0_amd64.AppImage".to_string(),
            ),
        ];

        assert_eq!(
            select_best_asset_for_os(OsKind::Windows, &assets).unwrap().0,
            "SyncSystems_0.4.0_x64-setup.exe"
        );
        assert_eq!(
            select_best_asset_for_os(OsKind::Macos, &assets).unwrap().0,
            "SyncSystems_0.4.0_aarch64.dmg"
        );
        assert_eq!(
            select_best_asset_for_os(OsKind::Steamos, &assets).unwrap().0,
            "SyncSystems_0.4.0_amd64.AppImage"
        );
    }
}
