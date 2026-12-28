//! GitHub Releases silent auto-updater ported from the Mimora reference implementation.

use crate::{host::HostService, AppState};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const REPO_URL: &str = "https://github.com/kuberbassi/controlon";
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/kuberbassi/controlon/releases/latest";
const ALLOWED_RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/kuberbassi/controlon/releases/download/";
const UPDATE_SIGNING_PUBLIC_KEY_B64: &str = include_str!("../../keys/update-signing.pub");
/// RFC 8410 DER SPKI prefix for a 32-byte raw Ed25519 public key.
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
const INSTALLER_ARGS: [&str; 3] = ["/S", "/UPDATE", "/R"];
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(10);
const PERIODIC_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
static TRAY_STATUS_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: u64,
    pub sha256_digest: Option<String>,
    #[serde(default)]
    pub checksums_url: Option<String>,
    #[serde(default)]
    pub checksums_sig_url: Option<String>,
    pub notes: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub status: String,
    pub message: String,
    pub info: Option<UpdateInfo>,
}

struct UpdateBusyGuard;

impl UpdateBusyGuard {
    fn try_acquire() -> Option<Self> {
        UPDATE_BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for UpdateBusyGuard {
    fn drop(&mut self) {
        UPDATE_BUSY.store(false, Ordering::SeqCst);
    }
}

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?;
    let mut parts = core.split('.');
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

fn select_installer_asset(
    assets: &[serde_json::Value],
) -> Option<(String, String, u64, Option<String>)> {
    let pick = |predicate: &dyn Fn(&str) -> bool| -> Option<(String, String, u64, Option<String>)> {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let lower = name.to_lowercase();
            if predicate(&lower) {
                let url = asset
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())?
                    .to_string();
                let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                let digest = asset
                    .get("digest")
                    .and_then(|v| v.as_str())
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(|s| s.to_lowercase());
                return Some((name.to_string(), url, size, digest));
            }
        }
        None
    };

    // Standard name: ControlON-<version>-windows-x64-setup.exe; fall back to legacy names.
    pick(&|n| n.ends_with("-windows-x64-setup.exe"))
        .or_else(|| pick(&|n| n.ends_with("-setup.exe")))
        .or_else(|| pick(&|n| n.ends_with(".exe")))
        .or_else(|| pick(&|n| n.ends_with(".msi")))
}

fn is_allowed_release_download_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with(ALLOWED_RELEASE_DOWNLOAD_PREFIX)
        || trimmed.starts_with("https://objects.githubusercontent.com/")
        || trimmed.starts_with("https://release-assets.githubusercontent.com/")
}

fn idle_tray_label(cached: Option<&UpdateInfo>) -> String {
    match cached {
        Some(info) if info.update_available && info.download_url.is_some() => {
            format!("Install Update (v{})", info.latest_version)
        }
        _ => "Check for Updates".to_owned(),
    }
}

fn update_tray_label(app: &AppHandle, text: &str, enabled: bool) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(guard) = state.tray_check_update_item.lock() {
            if let Some(item) = guard.as_ref() {
                let item = item.clone();
                let text = text.to_owned();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = item.set_text(text);
                    let _ = item.set_enabled(enabled);
                });
            }
        }
    }
}

fn schedule_tray_reset(app: AppHandle) {
    let gen = TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        if TRAY_STATUS_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let cached = app
            .try_state::<AppState>()
            .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
        let label = idle_tray_label(cached.as_ref());
        update_tray_label(&app, &label, true);
    });
}

fn cached_update(app: &AppHandle) -> Option<UpdateInfo> {
    app.try_state::<AppState>()
        .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()))
}

fn set_cached_update(app: &AppHandle, value: Option<UpdateInfo>) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut guard) = state.latest_update.lock() {
            *guard = value;
        }
    }
}

pub async fn check_for_update(current_version: &str) -> Result<UpdateInfo, String> {
    let http = reqwest::Client::builder()
        .user_agent(format!("ControlON/{current_version}"))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))?;

    let res = http
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;

    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("No public release found on GitHub yet.".into());
    }
    if res.status() == reqwest::StatusCode::FORBIDDEN
        || res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err("GitHub API rate limit reached; try again shortly.".into());
    }
    if !res.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", res.status()));
    }

    let body: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Invalid GitHub release payload: {e}"))?;

    let raw_tag = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or(current_version);
    let latest_version = raw_tag.trim().trim_start_matches(['v', 'V']).to_string();
    let release_url = body
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{REPO_URL}/releases/latest"));
    let notes = body
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let assets = body
        .get("assets")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let chosen = select_installer_asset(assets);
    let (asset_name, download_url, asset_size, sha256_digest) = match chosen {
        Some((name, url, sz, dig)) if is_allowed_release_download_url(&url) => {
            (Some(name), Some(url), sz, dig)
        }
        _ => (None, None, 0, None),
    };

    let find_asset_url = |target_name: &str| -> Option<String> {
        assets.iter().find_map(|asset| {
            let name = asset.get("name").and_then(|v| v.as_str())?;
            if name.eq_ignore_ascii_case(target_name) {
                let url = asset.get("browser_download_url").and_then(|v| v.as_str())?;
                is_allowed_release_download_url(url).then(|| url.to_string())
            } else {
                None
            }
        })
    };

    Ok(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: latest_version.clone(),
        update_available: is_newer_version(current_version, &latest_version),
        release_url,
        download_url,
        asset_name,
        asset_size,
        sha256_digest,
        checksums_url: find_asset_url("checksums-sha256.txt"),
        checksums_sig_url: find_asset_url("checksums-sha256.txt.sig"),
        notes,
    })
}

fn verify_ed25519_signature(
    manifest: &[u8],
    sig_b64: &str,
    spki_pub_b64: &str,
) -> Result<(), String> {
    let spki = BASE64_STANDARD
        .decode(spki_pub_b64.trim())
        .map_err(|_| "Embedded Ed25519 public key is invalid base64".to_string())?;
    if spki.len() != 44 || spki[..12] != ED25519_SPKI_PREFIX {
        return Err("Embedded Ed25519 public key has unexpected DER SPKI header".into());
    }
    let sig = BASE64_STANDARD
        .decode(sig_b64.trim())
        .map_err(|_| "Update manifest signature is invalid base64".to_string())?;
    UnparsedPublicKey::new(&ED25519, &spki[12..])
        .verify(manifest, &sig)
        .map_err(|_| "Ed25519 signature verification failed for release checksums".into())
}

fn parse_checksum_for_asset(manifest: &str, asset_name: &str) -> Option<String> {
    for line in manifest.lines() {
        let mut parts = line.trim().split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(asset_name)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

async fn fetch_verified_manifest_hash(
    client: &reqwest::Client,
    checksums_url: &str,
    sig_url: &str,
    asset_name: &str,
) -> Result<String, String> {
    if !is_allowed_release_download_url(checksums_url)
        || !is_allowed_release_download_url(sig_url)
    {
        return Err("Checksums URL points outside the official ControlON repository.".into());
    }

    let sums_res = client
        .get(checksums_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch release checksums: {e}"))?;
    if !is_allowed_release_download_url(sums_res.url().as_str()) {
        return Err("Checksums download redirected to an untrusted host.".into());
    }
    if !sums_res.status().is_success() {
        return Err(format!(
            "Checksums fetch returned HTTP {}",
            sums_res.status()
        ));
    }
    let manifest_bytes = sums_res
        .bytes()
        .await
        .map_err(|e| format!("Failed to read release checksums: {e}"))?;
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err("Release checksums manifest exceeded size limit.".into());
    }

    let sig_res = client
        .get(sig_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch checksum signature: {e}"))?;
    if !is_allowed_release_download_url(sig_res.url().as_str()) {
        return Err("Signature download redirected to an untrusted host.".into());
    }
    if !sig_res.status().is_success() {
        return Err(format!("Signature fetch returned HTTP {}", sig_res.status()));
    }
    let sig_bytes = sig_res
        .bytes()
        .await
        .map_err(|e| format!("Failed to read checksum signature: {e}"))?;
    if sig_bytes.len() > MAX_SIGNATURE_BYTES {
        return Err("Release checksum signature exceeded size limit.".into());
    }
    let sig_text = std::str::from_utf8(&sig_bytes)
        .map_err(|_| "Release checksum signature is not valid UTF-8.".to_string())?;

    verify_ed25519_signature(&manifest_bytes, sig_text, UPDATE_SIGNING_PUBLIC_KEY_B64)?;

    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| "Release checksums manifest is not valid UTF-8.".to_string())?;
    parse_checksum_for_asset(manifest_text, asset_name)
        .ok_or_else(|| format!("Signed manifest does not contain a checksum for {asset_name}."))
}

pub async fn download_installer(
    app: &AppHandle,
    app_data_dir: &Path,
    info: &UpdateInfo,
    current_version: &str,
) -> Result<PathBuf, String> {
    let url = info
        .download_url
        .as_deref()
        .filter(|u| is_allowed_release_download_url(u))
        .ok_or_else(|| {
            "Release download URL is missing or points outside the official ControlON GitHub repository."
                .to_string()
        })?;

    let asset_name = info
        .asset_name
        .as_deref()
        .unwrap_or("ControlON-update-setup.exe");
    let safe_name: String = asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();

    let updates_dir = app_data_dir.join("updates");
    fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
    let dest = updates_dir.join(&safe_name);
    let part = updates_dir.join(format!("{safe_name}.part"));

    let client = reqwest::Client::builder()
        .user_agent(format!("ControlON/{current_version}"))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;

    let expected_sha256 = match (info.checksums_url.as_deref(), info.checksums_sig_url.as_deref()) {
        (Some(sums_url), Some(sig_url)) => {
            Some(fetch_verified_manifest_hash(&client, sums_url, sig_url, asset_name).await?)
        }
        _ => info.sha256_digest.clone(),
    };
    let expected_sha256 = expected_sha256.ok_or_else(|| {
        "Release is missing both a signed checksum manifest and SHA-256 digest; refusing unverified install.".to_string()
    })?;

    let mut res = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Installer download failed: {e}"))?;
    if !is_allowed_release_download_url(res.url().as_str()) {
        return Err("Installer download redirected to an untrusted host.".into());
    }
    if !res.status().is_success() {
        return Err(format!("Installer download returned HTTP {}", res.status()));
    }

    let total_bytes = res.content_length().unwrap_or(info.asset_size);
    let mut out = File::create(&part).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut first_two = [0u8; 2];
    let mut header_seen: usize = 0;
    let mut last_emit = Instant::now();
    let mut last_tray_bucket: i16 = -1;

    update_tray_label(app, &format!("Downloading v{}… 0%", info.latest_version), false);
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: "downloading".into(),
            downloaded_bytes: 0,
            total_bytes,
            percent: 0,
        },
    );

    loop {
        let chunk = match res.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(&part);
                return Err(format!("Installer download interrupted: {e}"));
            }
        };
        for &b in chunk.iter() {
            if header_seen < 2 {
                first_two[header_seen] = b;
                header_seen += 1;
            } else {
                break;
            }
        }
        if let Err(e) = out.write_all(&chunk) {
            drop(out);
            let _ = fs::remove_file(&part);
            return Err(e.to_string());
        }
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(100) {
            last_emit = Instant::now();
            let pct = if total_bytes > 0 {
                ((downloaded as f64 / total_bytes as f64) * 96.0).min(96.0) as u8
            } else {
                0
            };
            let bucket = (pct / 10) as i16;
            if bucket > last_tray_bucket {
                last_tray_bucket = bucket;
                update_tray_label(
                    app,
                    &format!("Downloading v{}… {pct}%", info.latest_version),
                    false,
                );
            }
            let _ = app.emit(
                "update-progress",
                UpdateProgress {
                    stage: "downloading".into(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: pct,
                },
            );
        }
    }
    if let Err(e) = out.flush() {
        drop(out);
        let _ = fs::remove_file(&part);
        return Err(e.to_string());
    }
    drop(out);

    update_tray_label(app, &format!("Verifying v{}…", info.latest_version), false);
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: "verifying".into(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.max(downloaded),
            percent: 98,
        },
    );

    if downloaded == 0 || (safe_name.to_lowercase().ends_with(".exe") && &first_two != b"MZ") {
        let _ = fs::remove_file(&part);
        return Err("Downloaded file is not a valid Windows installer.".into());
    }

    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(&expected_sha256) {
        let _ = fs::remove_file(&part);
        return Err("Installer SHA-256 verification failed.".into());
    }

    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&part, &dest).map_err(|e| e.to_string())?;

    update_tray_label(app, &format!("Installing v{}…", info.latest_version), false);
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: "launching".into(),
            downloaded_bytes: downloaded,
            total_bytes: downloaded,
            percent: 100,
        },
    );
    Ok(dest)
}

pub fn spawn_installer(installer_path: &Path) -> Result<(), String> {
    let lower = installer_path.to_string_lossy().to_lowercase();
    if lower.ends_with(".msi") {
        Command::new("msiexec")
            .args(["/i", &installer_path.to_string_lossy(), "/passive"])
            .spawn()
            .map_err(|e| format!("Failed to launch MSI installer: {e}"))?;
    } else {
        // Per-user NSIS installer: /S silent (no UAC), /UPDATE preserves data, /R relaunches.
        Command::new(installer_path)
            .args(INSTALLER_ARGS)
            .spawn()
            .map_err(|e| format!("Failed to launch setup installer: {e}"))?;
    }
    Ok(())
}

pub fn cleanup_updates_dir(app_data_dir: &Path) {
    let dir = app_data_dir.join("updates");
    if dir.exists() {
        let _ = fs::remove_dir_all(dir);
    }
}

async fn apply_update(app: &AppHandle, info: &UpdateInfo) -> Result<(), String> {
    let app_data_dir = app
        .try_state::<AppState>()
        .map(|st| st.app_data_dir.clone())
        .ok_or_else(|| "Application state is unavailable.".to_owned())?;
    let current_version = app.package_info().version.to_string();

    TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst);
    let _ = app.emit("update-installing", true);

    let installer_path = match download_installer(app, &app_data_dir, info, &current_version).await {
        Ok(path) => path,
        Err(err) => {
            let _ = app.emit("update-installing", false);
            let _ = app.emit("update-error", err.clone());
            update_tray_label(app, &idle_tray_label(cached_update(app).as_ref()), true);
            return Err(err);
        }
    };

    if let Some(state) = app.try_state::<AppState>() {
        state.quit.store(true, Ordering::Release);
    }
    if let Some(host) = app.try_state::<HostService>() {
        host.shutdown();
    }

    if let Err(err) = spawn_installer(&installer_path) {
        if let Some(state) = app.try_state::<AppState>() {
            state.quit.store(false, Ordering::Release);
        }
        let _ = app.emit("update-installing", false);
        let _ = app.emit("update-error", err.clone());
        update_tray_label(app, &idle_tray_label(cached_update(app).as_ref()), true);
        return Err(err);
    }

    app.exit(0);
    Ok(())
}

pub async fn run_check_or_install(
    app: &AppHandle,
    install: bool,
    surface_errors: bool,
) -> Result<UpdateCheckResult, String> {
    let _guard = UpdateBusyGuard::try_acquire()
        .ok_or_else(|| "An update check or installation is already running.".to_owned())?;

    let current_version = app.package_info().version.to_string();
    TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst);
    let _ = app.emit("update-checking", true);
    update_tray_label(app, "Checking for Updates…", false);

    let info = match check_for_update(&current_version).await {
        Ok(info) => {
            let _ = app.emit("update-checking", false);
            info
        }
        Err(err) => {
            let _ = app.emit("update-checking", false);
            if surface_errors {
                let _ = app.emit("update-error", err.clone());
                update_tray_label(app, "Update Check Failed", true);
                schedule_tray_reset(app.clone());
            } else {
                update_tray_label(app, &idle_tray_label(cached_update(app).as_ref()), true);
            }
            return Err(err);
        }
    };

    if !info.update_available {
        set_cached_update(app, Some(info.clone()));
        let _ = app.emit("update-checked", info.clone());
        if surface_errors {
            update_tray_label(app, &format!("Up to date (v{current_version})"), true);
            schedule_tray_reset(app.clone());
        } else {
            update_tray_label(app, "Check for Updates", true);
        }
        return Ok(UpdateCheckResult {
            status: "up-to-date".into(),
            message: format!("You are up to date (v{current_version})."),
            info: Some(info),
        });
    }

    set_cached_update(app, Some(info.clone()));
    let _ = app.emit("update-checked", info.clone());
    let _ = app.emit("update-available", info.clone());

    if !install || info.download_url.is_none() {
        update_tray_label(app, &idle_tray_label(Some(&info)), true);
        let msg = if info.download_url.is_some() {
            format!("Update v{} is available on GitHub Releases.", info.latest_version)
        } else {
            format!(
                "Update v{} is available, but no Windows installer asset was found.",
                info.latest_version
            )
        };
        return Ok(UpdateCheckResult {
            status: "available".into(),
            message: msg,
            info: Some(info),
        });
    }

    apply_update(app, &info).await?;
    Ok(UpdateCheckResult {
        status: "installing".into(),
        message: format!("Installing update v{}…", info.latest_version),
        info: Some(info),
    })
}

pub fn spawn_background_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_CHECK_DELAY).await;
        loop {
            let auto_update = app
                .try_state::<AppState>()
                .and_then(|st| st.settings.lock().ok().map(|s| s.auto_update))
                .unwrap_or(true);
            if auto_update {
                // Defer unattended restart while a phone controller is actively connected.
                let is_idle = app
                    .try_state::<HostService>()
                    .map(|h| h.connected_count() == 0)
                    .unwrap_or(true);
                let _ = run_check_or_install(&app, is_idle, false).await;
            }
            tokio::time::sleep(PERIODIC_CHECK_INTERVAL).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn semver_comparison_handles_multi_digit_and_tags() {
        assert!(is_newer_version("2.0.3", "v2.0.4"));
        assert!(is_newer_version("2.0.9", "v2.0.10"));
        assert!(is_newer_version("2.0.3", "v2.1.0-beta.1"));
        assert!(!is_newer_version("2.0.3", "v2.0.3"));
        assert!(!is_newer_version("2.1.0", "v2.0.9"));
        assert!(!is_newer_version("2.0.3", "invalid"));
    }

    #[test]
    fn installer_selection_prefers_standard_windows_x64_name() {
        let assets = vec![
            json!({
                "name": "ControlON-2.0.4-windows-x64.msi",
                "browser_download_url": "https://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON-2.0.4-windows-x64.msi",
                "size": 1
            }),
            json!({
                "name": "ControlON_2.0.4_x64-setup.exe",
                "browser_download_url": "https://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON_2.0.4_x64-setup.exe",
                "size": 2
            }),
            json!({
                "name": "ControlON-2.0.4-windows-x64-setup.exe",
                "browser_download_url": "https://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON-2.0.4-windows-x64-setup.exe",
                "size": 3,
                "digest": "sha256:ABCDEF123456"
            }),
        ];
        let picked = select_installer_asset(&assets).unwrap();
        assert_eq!(picked.0, "ControlON-2.0.4-windows-x64-setup.exe");
        assert_eq!(picked.2, 3);
        assert_eq!(picked.3.as_deref(), Some("abcdef123456"));
    }

    #[test]
    fn installer_selection_falls_back_to_legacy_and_msi() {
        let legacy = vec![json!({
            "name": "ControlON-Windows-x64-setup.exe",
            "browser_download_url": "https://github.com/kuberbassi/controlon/releases/download/v2.0.3/ControlON-Windows-x64-setup.exe",
            "size": 10
        })];
        assert_eq!(
            select_installer_asset(&legacy).unwrap().0,
            "ControlON-Windows-x64-setup.exe"
        );

        let msi = vec![json!({
            "name": "ControlON-2.0.4-windows-x64.msi",
            "browser_download_url": "https://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON-2.0.4-windows-x64.msi",
            "size": 10
        })];
        assert_eq!(
            select_installer_asset(&msi).unwrap().0,
            "ControlON-2.0.4-windows-x64.msi"
        );
    }

    #[test]
    fn installer_runs_silently_and_relaunches() {
        assert_eq!(INSTALLER_ARGS, ["/S", "/UPDATE", "/R"]);
    }

    #[test]
    fn release_download_url_policy_rejects_untrusted_origins() {
        assert!(is_allowed_release_download_url(
            "https://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON-2.0.4-windows-x64-setup.exe"
        ));
        assert!(is_allowed_release_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(is_allowed_release_download_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/456"
        ));
        assert!(!is_allowed_release_download_url(
            "https://github.com/evil/controlon/releases/download/v2.0.4/ControlON.exe"
        ));
        assert!(!is_allowed_release_download_url(
            "https://evil.example.com/setup.exe"
        ));
        assert!(!is_allowed_release_download_url(
            "http://github.com/kuberbassi/controlon/releases/download/v2.0.4/ControlON.exe"
        ));
    }

    #[test]
    fn embedded_ed25519_public_key_has_valid_spki_header() {
        let spki = BASE64_STANDARD
            .decode(UPDATE_SIGNING_PUBLIC_KEY_B64.trim())
            .unwrap();
        assert_eq!(spki.len(), 44);
        assert_eq!(&spki[..12], &ED25519_SPKI_PREFIX);
    }

    #[test]
    fn ed25519_manifest_verification_accepts_valid_and_rejects_tampered() {
        use ring::rand::SystemRandom;
        use ring::signature::{Ed25519KeyPair, KeyPair};

        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut spki = Vec::with_capacity(44);
        spki.extend_from_slice(&ED25519_SPKI_PREFIX);
        spki.extend_from_slice(kp.public_key().as_ref());
        let pub_b64 = BASE64_STANDARD.encode(&spki);

        let manifest = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  ControlON-2.0.12-windows-x64-setup.exe\n";
        let sig_b64 = BASE64_STANDARD.encode(kp.sign(manifest).as_ref());

        assert!(verify_ed25519_signature(manifest, &sig_b64, &pub_b64).is_ok());
        assert!(verify_ed25519_signature(b"tampered", &sig_b64, &pub_b64).is_err());
        assert!(verify_ed25519_signature(manifest, "not-base64!!!", &pub_b64).is_err());
        assert!(
            verify_ed25519_signature(manifest, &sig_b64, UPDATE_SIGNING_PUBLIC_KEY_B64).is_err()
        );
    }

    #[test]
    fn parse_checksum_for_asset_matches_standard_and_binary_mode() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let binary_manifest = format!("{hash} *ControlON-2.0.12-windows-x64-setup.exe\n");
        assert_eq!(
            parse_checksum_for_asset(&binary_manifest, "ControlON-2.0.12-windows-x64-setup.exe")
                .as_deref(),
            Some(hash)
        );
        let text_manifest = format!(
            "{}  ControlON-2.0.12-windows-x64-setup.exe\n",
            hash.to_ascii_uppercase()
        );
        assert_eq!(
            parse_checksum_for_asset(&text_manifest, "controlon-2.0.12-windows-x64-setup.exe")
                .as_deref(),
            Some(hash)
        );
        assert!(parse_checksum_for_asset(&binary_manifest, "Other.exe").is_none());
        let bad_hex = format!(
            "{}  ControlON-2.0.12-windows-x64-setup.exe\n",
            "g".repeat(64)
        );
        assert!(
            parse_checksum_for_asset(&bad_hex, "ControlON-2.0.12-windows-x64-setup.exe").is_none()
        );
    }
}
