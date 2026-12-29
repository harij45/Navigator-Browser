use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

/// Default GitHub repository (`owner/repo`) used for in-app update checks.
/// Set this to your public repo (or a public releases-only repo like `"yourname/navigator-releases"`),
/// or configure it live from `navigator://about`.
pub const DEFAULT_UPDATE_REPO: &str = "harij45/Navigator-Browser";
/// Optional pinned Ed25519 public key (base64, raw 32-byte key) for update signature verification.
/// Leave empty for unsigned/ad-hoc personal builds; override at build time via `NAVIGATOR_UPDATE_PUBKEY`.
pub const UPDATE_SIGNING_PUBLIC_KEY_B64: &str = "";

fn effective_update_pubkey_b64() -> Option<String> {
    if let Some(env_key) = option_env!("NAVIGATOR_UPDATE_PUBKEY") {
        let k = env_key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
    }
    let k = UPDATE_SIGNING_PUBLIC_KEY_B64.trim();
    if k.is_empty() {
        None
    } else {
        Some(k.to_string())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterSnapshot {
    pub status: String, // "idle" | "checking" | "available" | "up_to_date" | "downloading" | "verifying" | "ready" | "installing" | "error" | "not_configured"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub expected_sha256: Option<String>,
    pub expected_signature: Option<String>,
    pub verified_method: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress: f64,
    pub last_checked_at: Option<String>,
    pub error: Option<String>,
    pub repo: String,
    pub is_bundled_app: bool,
    pub arch: String,
    pub os_label: String,
    pub webkit_version: String,
    pub data_dir: String,
}

#[derive(Debug, Clone)]
struct StagedUpdate {
    version: String,
    target_app: PathBuf,
    staged_app: PathBuf,
    staging_dir: PathBuf,
    archive_path: PathBuf,
}

pub struct UpdaterState {
    inner: Mutex<UpdaterSnapshot>,
    staged: Mutex<Option<StagedUpdate>>,
}

impl UpdaterState {
    pub fn new(current_version: String, repo: String, data_dir: PathBuf) -> Self {
        let bundled = current_app_bundle_path().is_some();
        let arch = match std::env::consts::ARCH {
            "aarch64" => "Apple Silicon (arm64)".to_string(),
            "x86_64" => "Intel (x86_64)".to_string(),
            other => other.to_string(),
        };
        let os_label = {
            #[cfg(target_os = "macos")]
            {
                format!("macOS {}", detect_macos_version_label())
            }
            #[cfg(not(target_os = "macos"))]
            {
                std::env::consts::OS.to_string()
            }
        };
        let webkit_version = crate::native::detected_safari_version().to_string();
        let effective_repo = effective_repo_for(&repo);
        let initial_status = if effective_repo.is_empty() {
            "not_configured".to_string()
        } else {
            "idle".to_string()
        };
        Self {
            inner: Mutex::new(UpdaterSnapshot {
                status: initial_status,
                current_version,
                latest_version: None,
                release_notes: None,
                release_url: None,
                download_url: None,
                expected_sha256: None,
                expected_signature: None,
                verified_method: None,
                downloaded_bytes: 0,
                total_bytes: None,
                progress: 0.0,
                last_checked_at: None,
                error: None,
                repo: effective_repo,
                is_bundled_app: bundled,
                arch,
                os_label,
                webkit_version,
                data_dir: data_dir.to_string_lossy().to_string(),
            }),
            staged: Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> UpdaterSnapshot {
        self.inner.lock().unwrap().clone()
    }

    pub fn should_auto_check_on_open(&self) -> bool {
        let s = self.inner.lock().unwrap();
        if s.repo.is_empty() {
            return false;
        }
        match s.status.as_str() {
            "idle" | "error" => true,
            "up_to_date" => match s.last_checked_at.as_deref() {
                Some(iso) => chrono::DateTime::parse_from_rfc3339(iso)
                    .map(|dt| {
                        chrono::Utc::now().signed_duration_since(dt.with_timezone(&chrono::Utc))
                            >= chrono::Duration::minutes(5)
                    })
                    .unwrap_or(true),
                None => true,
            },
            _ => false,
        }
    }

    fn staged_update(&self) -> Option<StagedUpdate> {
        self.staged.lock().unwrap().clone()
    }

    fn set_staged_update(&self, staged: Option<StagedUpdate>) {
        *self.staged.lock().unwrap() = staged;
    }

    pub fn update<F: FnOnce(&mut UpdaterSnapshot)>(&self, f: F) -> UpdaterSnapshot {
        let mut guard = self.inner.lock().unwrap();
        f(&mut guard);
        guard.clone()
    }

    pub fn set_repo(&self, raw_repo: &str) -> UpdaterSnapshot {
        let clean = sanitize_github_repo(raw_repo);
        self.update(|s| {
            s.repo = clean.clone();
            s.error = None;
            if clean.is_empty() {
                s.status = "not_configured".to_string();
                s.latest_version = None;
                s.download_url = None;
                s.release_notes = None;
                s.release_url = None;
            } else if s.status == "not_configured" || s.status == "error" {
                s.status = "idle".to_string();
            }
        })
    }
}

pub fn sanitize_github_repo(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches("https://github.com/")
        .trim_start_matches("http://github.com/")
        .trim_start_matches("github.com/")
        .trim_end_matches(".git")
        .trim_matches('/');
    let mut parts = trimmed.split('/');
    let Some(owner) = parts.next() else {
        return String::new();
    };
    let Some(name) = parts.next() else {
        return String::new();
    };
    if parts.next().is_some() || owner.is_empty() || name.is_empty() {
        return String::new();
    }
    let valid_part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if valid_part(owner) && valid_part(name) {
        format!("{owner}/{name}")
    } else {
        String::new()
    }
}

pub fn effective_repo_for(configured: &str) -> String {
    let from_cfg = sanitize_github_repo(configured);
    if !from_cfg.is_empty() {
        return from_cfg;
    }
    if let Ok(env_val) = std::env::var("NAVIGATOR_UPDATE_REPO") {
        let from_env = sanitize_github_repo(&env_val);
        if !from_env.is_empty() {
            return from_env;
        }
    }
    sanitize_github_repo(DEFAULT_UPDATE_REPO)
}

#[cfg(target_os = "macos")]
fn detect_macos_version_label() -> String {
    std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
            None
        })
        .unwrap_or_default()
}

pub fn current_app_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut cur = exe.as_path();
    while let Some(parent) = cur.parent() {
        if parent
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(parent.to_path_buf());
        }
        cur = parent;
    }
    None
}

pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64, String)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    if cleaned.is_empty() {
        return None;
    }
    let (core, pre) = match cleaned.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (cleaned, String::new()),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut nums = core.split('.');
    let major: u64 = nums.next()?.parse().ok()?;
    let minor: u64 = nums.next().unwrap_or("0").parse().ok()?;
    let patch: u64 = nums.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch, pre))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some((cmaj, cmin, cpat, cpre)) = parse_semver_tuple(current) else {
        return false;
    };
    let Some((lmaj, lmin, lpat, lpre)) = parse_semver_tuple(candidate) else {
        return false;
    };
    match (lmaj, lmin, lpat).cmp(&(cmaj, cmin, cpat)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            // A stable release (empty pre-release) is newer than a pre-release of the same version.
            !cpre.is_empty() && lpre.is_empty()
        }
    }
}

#[derive(Debug, Deserialize)]
struct LatestManifest {
    version: String,
    notes: Option<String>,
    platforms: Option<std::collections::HashMap<String, ManifestPlatform>>,
}

#[derive(Debug, Deserialize)]
struct ManifestPlatform {
    url: String,
    sha256: Option<String>,
    signature: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    body: Option<String>,
    html_url: Option<String>,
    assets: Option<Vec<GhAsset>>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone)]
struct ResolvedRelease {
    version: String,
    notes: Option<String>,
    release_url: String,
    download_url: Option<String>,
    expected_sha256: Option<String>,
    expected_signature: Option<String>,
}

fn current_platform_keys() -> &'static [&'static str] {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        &["darwin-aarch64", "darwin-universal", "macos-aarch64", "macos-arm64"]
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        &["darwin-x86_64", "darwin-universal", "macos-x86_64"]
    }
    #[cfg(not(target_os = "macos"))]
    {
        &["linux-x86_64"]
    }
}

fn pick_github_asset_url(assets: &[GhAsset]) -> Option<String> {
    let arch_hints: &[&str] = match std::env::consts::ARCH {
        "aarch64" => &["aarch64", "arm64", "universal"],
        "x86_64" => &["x86_64", "x64", "intel", "universal"],
        _ => &[],
    };
    let is_archive = |name: &str| {
        let low = name.to_ascii_lowercase();
        (low.ends_with(".app.tar.gz") || low.ends_with(".tar.gz") || low.ends_with(".tgz") || low.ends_with(".zip"))
            && !low.ends_with(".sig")
    };
    // 1. Prefer architecture-matched `.app.tar.gz` or `.tar.gz` / `.zip`
    for hint in arch_hints {
        if let Some(a) = assets.iter().find(|a| {
            let low = a.name.to_ascii_lowercase();
            is_archive(&low) && low.contains(hint)
        }) {
            return Some(a.browser_download_url.clone());
        }
    }
    // 2. Fallback to any `.app.tar.gz`
    if let Some(a) = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".app.tar.gz"))
    {
        return Some(a.browser_download_url.clone());
    }
    // 3. Fallback to any `.tar.gz` / `.zip` archive
    assets
        .iter()
        .find(|a| is_archive(&a.name))
        .map(|a| a.browser_download_url.clone())
}

pub fn emit_updater_state(app: &AppHandle, state: &AppState, snap: &UpdaterSnapshot) {
    use tauri::Emitter;
    for target in [
        "browser-bar",
        "menu-popover",
        "browser-settings",
        "browser-about",
    ] {
        crate::emit_to_all_windows_chrome(app, state, target, "updater-state-changed", snap.clone());
    }
    let _ = app.emit_to("about", "updater-state-changed", snap.clone());
}

async fn fetch_latest_release(repo: &str) -> Result<ResolvedRelease, String> {
    let client = reqwest::Client::builder()
        .user_agent("Navigator-Updater/1.0")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let releases_page = format!("https://github.com/{repo}/releases/latest");
    let manifest_url = format!("https://github.com/{repo}/releases/latest/download/latest.json");

    if let Ok(resp) = client
        .get(&manifest_url)
        .header("Cache-Control", "no-cache")
        .header("Pragma", "no-cache")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(manifest) = resp.json::<LatestManifest>().await {
                let mut dl_url = None;
                let mut sha256 = None;
                let mut signature = None;
                if let Some(platforms) = manifest.platforms {
                    for key in current_platform_keys() {
                        if let Some(p) = platforms.get(*key) {
                            dl_url = Some(p.url.clone());
                            sha256 = p.sha256.clone();
                            signature = p.signature.clone();
                            break;
                        }
                    }
                }
                return Ok(ResolvedRelease {
                    version: manifest.version.trim().trim_start_matches(['v', 'V']).to_string(),
                    notes: manifest.notes.filter(|s| !s.trim().is_empty()),
                    release_url: releases_page,
                    download_url: dl_url,
                    expected_sha256: sha256,
                    expected_signature: signature,
                });
            }
        }
    }

    // Fallback to GitHub's native Releases API (works even without a latest.json manifest).
    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .map_err(|e| format!("Could not reach the update server: {e}"))?;

    if resp.status().as_u16() == 404 {
        return Err("No published updates are available yet.".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}.", resp.status().as_u16()));
    }

    let gh: GhRelease = resp
        .json()
        .await
        .map_err(|e| format!("Invalid update metadata: {e}"))?;
    let assets = gh.assets.unwrap_or_default();
    let dl_url = pick_github_asset_url(&assets);
    Ok(ResolvedRelease {
        version: gh.tag_name.trim().trim_start_matches(['v', 'V']).to_string(),
        notes: gh.body.filter(|s| !s.trim().is_empty()),
        release_url: gh.html_url.unwrap_or(releases_page),
        download_url: dl_url,
        expected_sha256: None,
        expected_signature: None,
    })
}

pub async fn check_for_updates(app: AppHandle, state: Arc<AppState>) -> UpdaterSnapshot {
    let current = state.updater.snapshot();
    if matches!(
        current.status.as_str(),
        "checking" | "downloading" | "verifying" | "installing"
    ) {
        return current;
    }
    let staged_ready = if current.status == "ready" {
        state
            .updater
            .staged_update()
            .filter(|st| st.staged_app.join("Contents/Info.plist").is_file())
    } else {
        None
    };

    let repo = {
        let configured = state.inner.read().unwrap().browser_settings.update_repo.clone();
        effective_repo_for(&configured)
    };
    if repo.is_empty() {
        let snap = state.updater.update(|s| {
            s.repo.clear();
            s.status = "not_configured".to_string();
            s.error = None;
        });
        emit_updater_state(&app, &state, &snap);
        return snap;
    }

    let current_ver = if staged_ready.is_some() {
        current.current_version.clone()
    } else {
        let s = state.updater.update(|st| {
            st.repo = repo.clone();
            st.status = "checking".to_string();
            st.error = None;
        });
        emit_updater_state(&app, &state, &s);
        s.current_version
    };

    match fetch_latest_release(&repo).await {
        Ok(rel) => {
            let now_iso = chrono::Utc::now().to_rfc3339();
            if let Some(staged) = staged_ready {
                if !is_newer_version(&staged.version, &rel.version) {
                    let snap = state.updater.update(|st| {
                        st.last_checked_at = Some(now_iso);
                        st.status = "ready".to_string();
                        st.error = None;
                    });
                    emit_updater_state(&app, &state, &snap);
                    return snap;
                }
                state.updater.set_staged_update(None);
            }
            let newer = is_newer_version(&current_ver, &rel.version);
            let snap = state.updater.update(|st| {
                st.last_checked_at = Some(now_iso);
                st.latest_version = Some(rel.version.clone());
                st.release_notes = rel.notes.clone();
                st.release_url = Some(rel.release_url.clone());
                st.download_url = rel.download_url.clone();
                st.expected_sha256 = rel.expected_sha256.clone();
                st.expected_signature = rel.expected_signature.clone();
                st.verified_method = None;
                st.error = None;
                st.downloaded_bytes = 0;
                st.total_bytes = None;
                st.progress = 0.0;
                st.status = if newer {
                    "available".to_string()
                } else {
                    "up_to_date".to_string()
                };
            });
            emit_updater_state(&app, &state, &snap);
            snap
        }
        Err(err) => {
            let now_iso = chrono::Utc::now().to_rfc3339();
            if staged_ready.is_some() {
                let snap = state.updater.update(|st| {
                    st.last_checked_at = Some(now_iso);
                    st.status = "ready".to_string();
                });
                emit_updater_state(&app, &state, &snap);
                return snap;
            }
            let snap = state.updater.update(|st| {
                st.last_checked_at = Some(now_iso);
                st.status = "error".to_string();
                st.error = Some(err);
            });
            emit_updater_state(&app, &state, &snap);
            snap
        }
    }
}

fn find_app_bundle_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                && p.join("Contents/Info.plist").is_file()
            {
                return Some(p);
            }
            if let Some(nested) = find_app_bundle_in_dir(&p) {
                return Some(nested);
            }
        }
    }
    None
}

fn compute_sha256_digest(path: &Path) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("Could not read update file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("Failed hashing update: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let out = hasher.finalize();
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&out);
    Ok(digest)
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn verify_ed25519_digest(digest: &[u8; 32], sig_b64: &str, pubkey_b64: &str) -> Result<(), String> {
    use base64::Engine as _;
    let pk_bytes = base64::engine::general_purpose::STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|_| "Invalid pinned update public key encoding.".to_string())?;
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(sig_b64.trim())
        .map_err(|_| "Invalid update signature encoding.".to_string())?;
    let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pk_bytes);
    key.verify(digest, &sig_bytes)
        .map_err(|_| "Update cryptographic signature verification failed. Aborting install.".to_string())
}

fn parse_team_identifier(codesign_output: &str) -> Option<String> {
    for line in codesign_output.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("TeamIdentifier=") {
            let clean = val.trim();
            if !clean.is_empty() && !clean.eq_ignore_ascii_case("not set") {
                return Some(clean.to_string());
            }
            return None;
        }
    }
    None
}

fn verify_extracted_app_bundle(new_app: &Path, current_app: &Path) -> Result<(), String> {
    // 1. Verify bundle code signature integrity (works for both Developer ID and ad-hoc builds).
    let verify_out = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(new_app)
        .output()
        .map_err(|e| format!("Could not run codesign: {e}"))?;
    if !verify_out.status.success() {
        return Err("Downloaded app bundle failed codesign verification. Aborting install.".to_string());
    }

    // 2. Verify CFBundleIdentifier matches Navigator.
    let plist = new_app.join("Contents/Info.plist");
    let id_out = std::process::Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
        .arg(&plist)
        .output()
        .map_err(|e| format!("Could not inspect bundle identifier: {e}"))?;
    if !id_out.status.success() {
        return Err("Could not read bundle identifier from update.".to_string());
    }
    let bundle_id = String::from_utf8_lossy(&id_out.stdout).trim().to_string();
    if bundle_id != "com.navigator.desktop" {
        return Err(format!("Unexpected update bundle identifier ({bundle_id}). Aborting install."));
    }

    // 3. Enforce matching TeamIdentifier only when the currently running app is non-adhoc signed.
    if let Ok(cur_dv) = std::process::Command::new("/usr/bin/codesign")
        .args(["-dvv"])
        .arg(current_app)
        .output()
    {
        let cur_stderr = String::from_utf8_lossy(&cur_dv.stderr);
        if let Some(cur_team) = parse_team_identifier(&cur_stderr) {
            let new_dv = std::process::Command::new("/usr/bin/codesign")
                .args(["-dvv"])
                .arg(new_app)
                .output()
                .map_err(|e| format!("Could not inspect update TeamIdentifier: {e}"))?;
            let new_stderr = String::from_utf8_lossy(&new_dv.stderr);
            let new_team = parse_team_identifier(&new_stderr);
            if new_team.as_deref() != Some(cur_team.as_str()) {
                return Err("Update TeamIdentifier does not match the installed app. Aborting install.".to_string());
            }
        }
    }

    Ok(())
}

fn fail_update(app: &AppHandle, state: &AppState, msg: String) -> Result<UpdaterSnapshot, String> {
    let err_snap = state.updater.update(|s| {
        s.status = "error".to_string();
        s.error = Some(msg.clone());
    });
    emit_updater_state(app, state, &err_snap);
    Err(msg)
}

/// Step 1: Download, verify, and stage the update bundle without restarting yet.
/// Transitions updater state to `"ready"` so the user can manually click "Restart to Update".
pub async fn install_available_update(
    app: AppHandle,
    state: Arc<AppState>,
) -> Result<UpdaterSnapshot, String> {
    let snap = state.updater.snapshot();
    if matches!(
        snap.status.as_str(),
        "downloading" | "verifying" | "installing"
    ) {
        return Ok(snap);
    }
    if snap.status == "ready"
        && state
            .updater
            .staged_update()
            .is_some_and(|st| st.staged_app.join("Contents/Info.plist").is_file())
    {
        return Ok(snap);
    }
    let Some(download_url) = snap.download_url.clone() else {
        return Err(
            "This release does not include a macOS .app.tar.gz or .zip update archive.".to_string(),
        );
    };
    let Some(target_app) = current_app_bundle_path() else {
        return Err(
            "In-app updates can only be installed inside the packaged Navigator.app bundle."
                .to_string(),
        );
    };

    state.updater.set_staged_update(None);
    let starting = state.updater.update(|s| {
        s.status = "downloading".to_string();
        s.error = None;
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.progress = 0.0;
    });
    emit_updater_state(&app, &state, &starting);

    let updates_dir = state.data_dir.join("updates");
    let _ = std::fs::create_dir_all(&updates_dir);
    let is_zip = download_url.to_ascii_lowercase().ends_with(".zip");
    let archive_path = updates_dir.join(if is_zip {
        "Navigator-update.zip"
    } else {
        "Navigator-update.app.tar.gz"
    });
    let staging_dir = updates_dir.join("staging");
    let _ = std::fs::remove_dir_all(&staging_dir);
    let _ = std::fs::create_dir_all(&staging_dir);

    let client = match reqwest::Client::builder()
        .user_agent("Navigator-Updater/1.0")
        .build()
    {
        Ok(c) => c,
        Err(e) => return fail_update(&app, &state, format!("HTTP client error: {e}")),
    };

    let mut resp = match client.get(&download_url).send().await {
        Ok(r) => r,
        Err(e) => return fail_update(&app, &state, format!("Failed to download update: {e}")),
    };
    if !resp.status().is_success() {
        return fail_update(
            &app,
            &state,
            format!("Download failed with HTTP {}.", resp.status().as_u16()),
        );
    }

    let total = resp.content_length();
    let mut file = match tokio::fs::File::create(&archive_path).await {
        Ok(f) => f,
        Err(e) => return fail_update(&app, &state, format!("Could not write update file: {e}")),
    };
    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();

    use tokio::io::AsyncWriteExt;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if let Err(e) = file.write_all(&chunk).await {
                    return fail_update(&app, &state, format!("Disk write error: {e}"));
                }
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                    last_emit = std::time::Instant::now();
                    let pct = total
                        .filter(|&t| t > 0)
                        .map(|t| (downloaded as f64 / t as f64).clamp(0.0, 1.0))
                        .unwrap_or(0.0);
                    let prog_snap = state.updater.update(|s| {
                        s.downloaded_bytes = downloaded;
                        s.total_bytes = total;
                        s.progress = pct;
                    });
                    emit_updater_state(&app, &state, &prog_snap);
                }
            }
            Ok(None) => break,
            Err(e) => return fail_update(&app, &state, format!("Download interrupted: {e}")),
        }
    }
    let _ = file.flush().await;
    drop(file);

    let verify_snap = state.updater.update(|s| {
        s.status = "verifying".to_string();
        s.downloaded_bytes = downloaded;
        s.total_bytes = total.or(Some(downloaded));
        s.progress = 1.0;
    });
    emit_updater_state(&app, &state, &verify_snap);

    let digest = match compute_sha256_digest(&archive_path) {
        Ok(d) => d,
        Err(err) => {
            let _ = std::fs::remove_file(&archive_path);
            return fail_update(&app, &state, err);
        }
    };
    let actual_hex = bytes_to_hex(&digest);
    let mut sha_checked = false;
    if let Some(ref expected) = snap.expected_sha256 {
        if !expected.trim().is_empty() {
            if !actual_hex.eq_ignore_ascii_case(expected.trim()) {
                let _ = std::fs::remove_file(&archive_path);
                return fail_update(
                    &app,
                    &state,
                    "Downloaded update checksum mismatch. Aborting install.".to_string(),
                );
            }
            sha_checked = true;
        }
    }
    let mut sig_checked = false;
    if let Some(pubkey_b64) = effective_update_pubkey_b64() {
        let Some(ref sig_b64) = snap.expected_signature else {
            let _ = std::fs::remove_file(&archive_path);
            return fail_update(
                &app,
                &state,
                "Update manifest is missing required Ed25519 signature. Aborting install.".to_string(),
            );
        };
        if let Err(err) = verify_ed25519_digest(&digest, sig_b64, &pubkey_b64) {
            let _ = std::fs::remove_file(&archive_path);
            return fail_update(&app, &state, err);
        }
        sig_checked = true;
    }

    let extract_ok = if is_zip {
        std::process::Command::new("/usr/bin/ditto")
            .args(["-xk"])
            .arg(&archive_path)
            .arg(&staging_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    } else {
        std::process::Command::new("/usr/bin/tar")
            .args(["-xzf"])
            .arg(&archive_path)
            .arg("-C")
            .arg(&staging_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if !extract_ok {
        return fail_update(
            &app,
            &state,
            "Failed to extract the downloaded update archive.".to_string(),
        );
    }

    let Some(new_app) = find_app_bundle_in_dir(&staging_dir) else {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return fail_update(
            &app,
            &state,
            "Downloaded archive did not contain a valid macOS .app bundle.".to_string(),
        );
    };

    if let Err(err) = verify_extracted_app_bundle(&new_app, &target_app) {
        let _ = std::fs::remove_dir_all(&staging_dir);
        let _ = std::fs::remove_file(&archive_path);
        return fail_update(&app, &state, err);
    }

    let verified_method = if sig_checked && sha_checked {
        "Ed25519 + SHA-256 + Bundle Check"
    } else if sig_checked {
        "Ed25519 + Bundle Check"
    } else if sha_checked {
        "SHA-256 + Bundle Check"
    } else {
        "Bundle Check"
    }
    .to_string();

    // Strip any quarantine attribute on the extracted bundle ONLY after verification succeeds.
    let _ = std::process::Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&new_app)
        .status();

    let staged_version = snap
        .latest_version
        .clone()
        .unwrap_or_else(|| snap.current_version.clone());
    state.updater.set_staged_update(Some(StagedUpdate {
        version: staged_version,
        target_app,
        staged_app: new_app,
        staging_dir,
        archive_path,
    }));

    let ready_snap = state.updater.update(|s| {
        s.status = "ready".to_string();
        s.verified_method = Some(verified_method.clone());
        s.error = None;
        s.progress = 1.0;
    });
    emit_updater_state(&app, &state, &ready_snap);
    Ok(ready_snap)
}

/// Step 2: Apply the previously downloaded & staged update and restart Navigator.
pub fn apply_staged_update_and_restart(
    app: AppHandle,
    state: Arc<AppState>,
) -> Result<UpdaterSnapshot, String> {
    let snap = state.updater.snapshot();
    if snap.status == "installing" {
        return Ok(snap);
    }
    let Some(staged) = state.updater.staged_update() else {
        let reset = state.updater.update(|s| {
            s.status = if s.latest_version.is_some() && s.download_url.is_some() {
                "available".to_string()
            } else {
                "idle".to_string()
            };
            s.error = Some("No downloaded update is ready to install.".to_string());
        });
        emit_updater_state(&app, &state, &reset);
        return Err("No downloaded update is ready to install.".to_string());
    };

    if !staged.staged_app.join("Contents/Info.plist").is_file() {
        state.updater.set_staged_update(None);
        let reset = state.updater.update(|s| {
            s.status = "available".to_string();
            s.error = Some("The staged update files were removed. Please download again.".to_string());
        });
        emit_updater_state(&app, &state, &reset);
        return Err("The staged update files were removed. Please download again.".to_string());
    }

    let inst_snap = state.updater.update(|s| {
        s.status = "installing".to_string();
        s.error = None;
        s.progress = 1.0;
    });
    emit_updater_state(&app, &state, &inst_snap);

    let pid = std::process::id();
    let updates_dir = state.data_dir.join("updates");
    let _ = std::fs::create_dir_all(&updates_dir);
    let script_path = updates_dir.join("apply-update.sh");
    let script = r#"#!/bin/sh
PID="$1"
TARGET="$2"
NEW_APP="$3"
STAGING="$4"
ARCHIVE="$5"
BACKUP="${TARGET}.update-backup"

# Wait up to 15s for the running app process to exit cleanly.
i=0
while kill -0 "$PID" 2>/dev/null && [ "$i" -lt 75 ]; do
  sleep 0.2
  i=$((i + 1))
done

rm -rf "$BACKUP"
if mv "$TARGET" "$BACKUP"; then
  if mv "$NEW_APP" "$TARGET"; then
    rm -rf "$BACKUP"
  else
    mv "$BACKUP" "$TARGET"
  fi
fi

/usr/bin/xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null || true
/usr/bin/open "$TARGET"
rm -rf "$STAGING" "$ARCHIVE"
"#;
    if let Err(e) = std::fs::write(&script_path, script) {
        return fail_update(&app, &state, format!("Failed to write update helper script: {e}"));
    }

    if let Err(e) = std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .arg(pid.to_string())
        .arg(&staged.target_app)
        .arg(&staged.staged_app)
        .arg(&staged.staging_dir)
        .arg(&staged.archive_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return fail_update(&app, &state, format!("Failed to start update installer: {e}"));
    }

    // Bypass any multi-tab exit confirmation since the user explicitly requested restart-to-update.
    crate::set_bypass_quit_confirm(true);
    crate::storage::mark_session_clean_shutdown(&state.data_dir);

    // Exit cleanly so the helper script can swap the bundle and relaunch Navigator.
    let app_exit = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(180)).await;
        app_exit.exit(0);
    });

    Ok(inst_snap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "1.0.0"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc.1"));
    }

    #[test]
    fn sanitize_github_repo_normalizes_urls_and_rejects_junk() {
        assert_eq!(
            sanitize_github_repo("https://github.com/octocat/navigator.git"),
            "octocat/navigator"
        );
        assert_eq!(sanitize_github_repo("  octocat/navigator/ "), "octocat/navigator");
        assert_eq!(sanitize_github_repo("just-one-segment"), "");
        assert_eq!(sanitize_github_repo("a/b/c"), "");
        assert_eq!(sanitize_github_repo("bad owner/repo"), "");
    }

    #[test]
    fn pick_github_asset_url_prefers_matching_archive_and_skips_signatures() {
        let assets = vec![
            GhAsset {
                name: "Navigator_0.2.0_aarch64.dmg".into(),
                browser_download_url: "https://example.com/app.dmg".into(),
            },
            GhAsset {
                name: "Navigator_0.2.0_universal.app.tar.gz.sig".into(),
                browser_download_url: "https://example.com/app.tar.gz.sig".into(),
            },
            GhAsset {
                name: "Navigator_0.2.0_universal.app.tar.gz".into(),
                browser_download_url: "https://example.com/app.tar.gz".into(),
            },
        ];
        assert_eq!(
            pick_github_asset_url(&assets).as_deref(),
            Some("https://example.com/app.tar.gz")
        );
    }

    #[test]
    fn ed25519_digest_verification_and_team_id_parsing() {
        use base64::Engine as _;
        use ring::rand::SystemRandom;
        use ring::signature::{Ed25519KeyPair, KeyPair};

        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(key_pair.public_key().as_ref());

        let digest = [0x42u8; 32];
        let sig = key_pair.sign(&digest);
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.as_ref());
        assert!(verify_ed25519_digest(&digest, &sig_b64, &pub_b64).is_ok());

        let tampered = [0x43u8; 32];
        assert!(verify_ed25519_digest(&tampered, &sig_b64, &pub_b64).is_err());

        let wrong_pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let wrong_kp = Ed25519KeyPair::from_pkcs8(wrong_pkcs8.as_ref()).unwrap();
        let wrong_pub_b64 = base64::engine::general_purpose::STANDARD.encode(wrong_kp.public_key().as_ref());
        assert!(verify_ed25519_digest(&digest, &sig_b64, &wrong_pub_b64).is_err());

        assert_eq!(parse_team_identifier("Signature=adhoc\nTeamIdentifier=not set\n"), None);
        assert_eq!(
            parse_team_identifier("Authority=Developer ID\nTeamIdentifier=ABCDE12345\n").as_deref(),
            Some("ABCDE12345")
        );
    }
}
