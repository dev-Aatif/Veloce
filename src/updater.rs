use crate::model::AppUpdateInfo;
use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tokio::process::Command;

const DEFAULT_GITHUB_REPO: &str = "dev-Aatif/Veloce";

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn repo_slug() -> String {
    if let Ok(custom) = std::env::var("VELOCE_UPDATE_REPO") {
        let trimmed = custom.trim();
        if is_valid_repo_slug(trimmed) {
            return trimmed.to_string();
        }
    }
    DEFAULT_GITHUB_REPO.to_string()
}

pub fn release_page_url() -> String {
    format!("https://github.com/{}/releases", repo_slug())
}

fn is_valid_repo_slug(slug: &str) -> bool {
    let mut parts = slug.split('/');
    let Some(owner) = parts.next() else {
        return false;
    };
    let Some(repo) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && !owner.is_empty()
        && !repo.is_empty()
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, is_prerelease) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed.split('+').next().unwrap_or(trimmed), false),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut nums = core.split('.');
    let major = nums.next()?.parse::<u64>().ok()?;
    let minor = nums.next()?.parse::<u64>().ok()?;
    let patch = match nums.next() {
        Some(p) => p.parse::<u64>().ok()?,
        None => 0,
    };
    if nums.next().is_some() {
        return None;
    }
    Some((major, minor, patch, is_prerelease))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let Some((cmaj, cmin, cpat, cpre)) = parse_semver(current) else {
        return false;
    };
    let Some((lmaj, lmin, lpat, lpre)) = parse_semver(latest) else {
        return false;
    };
    match (lmaj, lmin, lpat).cmp(&(cmaj, cmin, cpat)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => cpre && !lpre,
    }
}

pub fn is_trusted_github_asset_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

pub async fn check_for_app_update() -> Result<AppUpdateInfo> {
    let slug = repo_slug();
    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let current = env!("CARGO_PKG_VERSION").to_string();
    let ua = format!("Veloce/{current}");

    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "15",
            "-A",
            &ua,
            "-H",
            "Accept: application/vnd.github+json",
            &api_url,
        ])
        .output()
        .await
        .context("failed to run curl for update check")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            anyhow!("Update check failed ({})", output.status)
        } else {
            anyhow!("Update check failed: {stderr}")
        });
    }

    let release: GitHubRelease =
        serde_json::from_slice(&output.stdout).context("invalid GitHub release JSON")?;
    let arch = std::env::consts::ARCH;
    let preferred_name = format!("veloce-{}-{arch}-linux.tar.gz", release.tag_name);
    let fallback_suffix = format!("-{arch}-linux.tar.gz");

    let archive_asset = release
        .assets
        .iter()
        .find(|a| a.name == preferred_name)
        .or_else(|| release.assets.iter().find(|a| a.name.ends_with(&fallback_suffix)))
        .filter(|a| is_trusted_github_asset_url(&a.browser_download_url));

    let sha_asset = archive_asset.and_then(|arch_a| {
        let sha_name = format!("{}.sha256", arch_a.name);
        release
            .assets
            .iter()
            .find(|a| a.name == sha_name && is_trusted_github_asset_url(&a.browser_download_url))
    });

    let is_newer = is_newer_version(&current, &release.tag_name);
    let html_url = if is_trusted_github_asset_url(&release.html_url) {
        release.html_url
    } else {
        release_page_url()
    };

    Ok(AppUpdateInfo {
        current_version: current,
        latest_version: release.tag_name,
        is_newer,
        html_url,
        notes: release.body,
        download_url: archive_asset.map(|a| a.browser_download_url.clone()),
        sha256_url: sha_asset.map(|a| a.browser_download_url.clone()),
    })
}

pub async fn install_app_update(
    download_url: &str,
    sha256_url: Option<&str>,
    version: &str,
) -> Result<String> {
    if !is_trusted_github_asset_url(download_url) {
        return Err(anyhow!("Untrusted download URL rejected"));
    }
    if let Some(sha) = sha256_url
        && !is_trusted_github_asset_url(sha)
    {
        return Err(anyhow!("Untrusted checksum URL rejected"));
    }

    let exe_path = std::env::current_exe().context("cannot determine current executable path")?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| anyhow!("invalid executable directory"))?;

    // Verify we can write to the executable's directory before downloading.
    let probe_path = exe_dir.join(format!(".veloce-write-probe-{}", std::process::id()));
    if std::fs::write(&probe_path, b"").is_err() {
        return Err(anyhow!(
            "Cannot self-update executable in read-only directory ({}). Update via your package manager or download from GitHub.",
            exe_dir.display()
        ));
    }
    let _ = std::fs::remove_file(&probe_path);

    let temp_root = std::env::temp_dir().join(format!("veloce-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_root);
    std::fs::create_dir_all(&temp_root).context("failed to create temporary update directory")?;
    let _guard = TempDirGuard(temp_root.clone());

    let archive_path = temp_root.join("veloce-update.tar.gz");
    let extract_dir = temp_root.join("extracted");
    std::fs::create_dir_all(&extract_dir)?;

    let ua = format!("Veloce/{}", env!("CARGO_PKG_VERSION"));
    let dl_out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "180",
            "-A",
            &ua,
            "-o",
            archive_path
                .to_str()
                .ok_or_else(|| anyhow!("invalid archive path"))?,
            download_url,
        ])
        .output()
        .await
        .context("failed to run curl to download Veloce update")?;

    if !dl_out.status.success() {
        let stderr = String::from_utf8_lossy(&dl_out.stderr).trim().to_string();
        return Err(anyhow!("Download failed: {stderr}"));
    }

    if let Some(sha_url) = sha256_url {
        let sha_path = temp_root.join("veloce-update.sha256");
        let sha_out = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "30",
                "-A",
                &ua,
                "-o",
                sha_path
                    .to_str()
                    .ok_or_else(|| anyhow!("invalid checksum path"))?,
                sha_url,
            ])
            .output()
            .await
            .context("failed to download SHA-256 checksum")?;
        if !sha_out.status.success() {
            return Err(anyhow!("Failed to download SHA-256 checksum"));
        }

        let expected_raw = std::fs::read_to_string(&sha_path)?;
        let expected_hex = expected_raw
            .split_whitespace()
            .next()
            .ok_or_else(|| anyhow!("Empty SHA-256 checksum file"))?
            .to_ascii_lowercase();

        let sum_out = Command::new("sha256sum")
            .arg(&archive_path)
            .output()
            .await
            .context("failed to run sha256sum")?;
        if !sum_out.status.success() {
            return Err(anyhow!("sha256sum verification failed"));
        }
        let actual_raw = String::from_utf8_lossy(&sum_out.stdout);
        let actual_hex = actual_raw
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if expected_hex.len() != 64 || expected_hex != actual_hex {
            return Err(anyhow!(
                "Checksum verification failed for downloaded Veloce archive"
            ));
        }
    }

    let tar_out = Command::new("tar")
        .args([
            "-xzf",
            archive_path
                .to_str()
                .ok_or_else(|| anyhow!("invalid archive path"))?,
            "-C",
            extract_dir
                .to_str()
                .ok_or_else(|| anyhow!("invalid extract path"))?,
        ])
        .output()
        .await
        .context("failed to extract Veloce archive")?;
    if !tar_out.status.success() {
        let stderr = String::from_utf8_lossy(&tar_out.stderr).trim().to_string();
        return Err(anyhow!("Archive extraction failed: {stderr}"));
    }

    let new_bin = extract_dir.join("veloce");
    if !new_bin.is_file() {
        return Err(anyhow!("Release archive did not contain 'veloce' binary"));
    }

    let staged_bin = exe_dir.join(format!(".veloce.new.{}", std::process::id()));
    std::fs::copy(&new_bin, &staged_bin).context("failed to stage new binary")?;
    std::fs::set_permissions(&staged_bin, std::fs::Permissions::from_mode(0o755))
        .context("failed to mark updated binary executable")?;
    if let Err(err) = std::fs::rename(&staged_bin, &exe_path) {
        let _ = std::fs::remove_file(&staged_bin);
        return Err(err).context("failed to replace Veloce executable");
    }

    refresh_user_desktop_assets(&extract_dir, &exe_path);

    Ok(format!("Updated Veloce to {version}. Restart to apply."))
}

fn refresh_user_desktop_assets(extract_dir: &Path, exe_path: &Path) {
    let Some(data_home) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    else {
        return;
    };

    let desktop_src = extract_dir.join("data/io.github.veloce.App.desktop");
    let apps_dir = data_home.join("applications");
    if desktop_src.is_file()
        && apps_dir.is_dir()
        && let Ok(content) = std::fs::read_to_string(&desktop_src)
    {
        let updated = content.replace("Exec=veloce", &format!("Exec={}", exe_path.display()));
        let _ = std::fs::write(apps_dir.join("io.github.veloce.App.desktop"), updated);
    }

    let icon_src = extract_dir.join("data/icons/hicolor/scalable/apps/io.github.veloce.App.svg");
    let hicolor_dir = data_home.join("icons/hicolor");
    let icon_dir = hicolor_dir.join("scalable/apps");
    if icon_src.is_file() && std::fs::create_dir_all(&icon_dir).is_ok() {
        let _ = std::fs::copy(icon_src, icon_dir.join("io.github.veloce.App.svg"));
        let index_dst = hicolor_dir.join("index.theme");
        let index_src = Path::new("/usr/share/icons/hicolor/index.theme");
        if !index_dst.exists() && index_src.is_file() {
            let _ = std::fs::copy(index_src, index_dst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_newer_version, is_trusted_github_asset_url, is_valid_repo_slug, parse_semver};

    #[test]
    fn compares_semver_tags_correctly() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0, false)));
        assert_eq!(parse_semver("0.2.3-rc1"), Some((0, 2, 3, true)));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0-rc1", "v0.1.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "v0.1.0-rc1"));
    }

    #[test]
    fn validates_github_urls_and_slugs() {
        assert!(is_valid_repo_slug("dev-Aatif/Veloce"));
        assert!(!is_valid_repo_slug("bad/slug/extra"));
        assert!(is_trusted_github_asset_url(
            "https://github.com/dev-Aatif/Veloce/releases/download/v0.1.0/veloce.tar.gz"
        ));
        assert!(is_trusted_github_asset_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_trusted_github_asset_url("http://github.com/insecure"));
        assert!(!is_trusted_github_asset_url("https://evil.example.com/a.tar.gz"));
    }
}
