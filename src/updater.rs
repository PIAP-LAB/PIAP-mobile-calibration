use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use semver::Version;
use serde::Deserialize;

use crate::config::{latest_release_api_url, APP_VERSION};
use crate::storage::data_dir;

static HTTP_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

/// Metadata for a newer GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub html_url: String,
    pub apk_download_url: Option<String>,
    pub apk_name: Option<String>,
    pub apk_size_bytes: Option<u64>,
}

/// Outcome of launching the downloaded APK installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Android system package installer activity was launched.
    InstallerLaunched,
    /// Android opened the "Install unknown apps" permission screen for this app.
    PermissionRequested,
    /// Non-Android platform: APK was saved locally.
    SavedLocallyOnly,
}

/// UI-facing state for the GitHub Releases auto-updater.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable(ReleaseInfo),
    Downloading(ReleaseInfo),
    Downloaded {
        path: String,
        release: ReleaseInfo,
        needs_permission: bool,
        installer_launched: bool,
    },
    Error(String),
}

#[derive(Debug, Deserialize)]
struct GithubReleaseDto {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<GithubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GithubAssetDto {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Compares semantic versions, returning `true` when `candidate_tag` is strictly newer than `current`.
#[must_use]
pub fn is_newer_version(current: &str, candidate_tag: &str) -> bool {
    let cur_clean = current.trim().trim_start_matches(['v', 'V']);
    let cand_clean = candidate_tag.trim().trim_start_matches(['v', 'V']);
    match (Version::parse(cur_clean), Version::parse(cand_clean)) {
        (Ok(cur), Ok(cand)) => cand > cur,
        _ => false,
    }
}

/// Parses a GitHub Releases API JSON payload and selects the preferred signed `.apk` asset.
pub fn parse_github_release(json: &str) -> Result<ReleaseInfo, String> {
    let dto: GithubReleaseDto =
        serde_json::from_str(json).map_err(|e| format!("Invalid GitHub release payload: {e}"))?;

    let mut apk_asset: Option<GithubAssetDto> = None;
    for asset in dto.assets {
        let lower = asset.name.to_ascii_lowercase();
        if !lower.ends_with(".apk") {
            continue;
        }
        if !lower.contains("unsigned") {
            apk_asset = Some(asset);
            break;
        }
        if apk_asset.is_none() {
            apk_asset = Some(asset);
        }
    }

    let clean_version = dto
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    Ok(ReleaseInfo {
        version: clean_version,
        tag: dto.tag_name,
        notes: dto.body.unwrap_or_default(),
        html_url: dto.html_url,
        apk_download_url: apk_asset.as_ref().map(|a| a.browser_download_url.clone()),
        apk_name: apk_asset.as_ref().map(|a| a.name.clone()),
        apk_size_bytes: apk_asset.map(|a| a.size),
    })
}

/// Checks GitHub Releases for a version newer than `APP_VERSION`.
pub async fn check_for_updates() -> Result<Option<ReleaseInfo>, String> {
    let client = shared_http_client()?;
    let response = client
        .get(latest_release_api_url())
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Network error checking GitHub updates: {e}"))?;

    if response.status().as_u16() == 404 {
        // No releases have been published yet.
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("GitHub API returned status {}", response.status()));
    }

    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read GitHub response: {e}"))?;
    let release = parse_github_release(&body)?;
    if is_newer_version(APP_VERSION, &release.tag) {
        Ok(Some(release))
    } else {
        Ok(None)
    }
}

fn updates_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        android_jni::updates_dir().unwrap_or_else(|_| data_dir().join("updates"))
    }
    #[cfg(not(target_os = "android"))]
    {
        data_dir().join("updates")
    }
}

/// Downloads the APK asset for `release` into the local updates directory and returns its file path.
pub async fn download_apk(release: &ReleaseInfo) -> Result<String, String> {
    let url = release
        .apk_download_url
        .as_deref()
        .ok_or_else(|| "Latest GitHub release does not contain an .apk asset.".to_string())?;
    let file_name = release
        .apk_name
        .as_deref()
        .unwrap_or("piap-calibration-update.apk");

    let client = shared_http_client()?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to download APK: {e}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "APK download failed with HTTP status {}",
            response.status()
        ));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed reading APK bytes: {e}"))?;

    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create updates folder: {e}"))?;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            if entry_path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
            {
                let _ = fs::remove_file(entry_path);
            }
        }
    }
    let dest = dir.join(file_name);
    fs::write(&dest, &bytes)
        .map_err(|e| format!("Failed to write APK to {}: {e}", dest.display()))?;

    Ok(dest.display().to_string())
}

/// Launches the platform package installer for a downloaded APK when supported.
pub fn install_apk(apk_path: &str) -> Result<InstallOutcome, String> {
    #[cfg(target_os = "android")]
    {
        android_jni::install_apk(apk_path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = apk_path;
        Ok(InstallOutcome::SavedLocallyOnly)
    }
}

#[cfg(target_os = "android")]
mod android_jni {
    use std::path::PathBuf;

    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

    use super::InstallOutcome;

    fn clear_pending_exception(env: &mut JNIEnv<'_>) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    fn with_android_env<T>(
        f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }
            .map_err(|e| format!("Failed to acquire Android JavaVM: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("Failed to attach thread to Android JVM: {e}"))?;
        let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
        let res = f(&mut env, &activity);
        if res.is_err() {
            clear_pending_exception(&mut env);
        }
        res
    }

    fn load_updater_class<'a>(
        env: &mut JNIEnv<'a>,
        activity: &JObject<'_>,
    ) -> Result<JClass<'a>, String> {
        let class_loader = env
            .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .and_then(|v| v.l())
            .map_err(|e| format!("Failed to get Android ClassLoader: {e}"))?;
        let class_name = env
            .new_string("pl.piap.calibration.ApkUpdater")
            .map_err(|e| format!("Failed to allocate ApkUpdater class name: {e}"))?;
        let cls_obj = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .and_then(|v| v.l())
            .map_err(|e| format!("Failed to load ApkUpdater class: {e}"))?;
        Ok(JClass::from(cls_obj))
    }

    pub fn updates_dir() -> Result<PathBuf, String> {
        with_android_env(|env, activity| {
            let cls = load_updater_class(env, activity)?;
            let ret = env
                .call_static_method(
                    &cls,
                    "getUpdatesDir",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(activity)],
                )
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling ApkUpdater.getUpdatesDir: {e}"))?;
            let jstr = JString::from(ret);
            let dir_str: String = env
                .get_string(&jstr)
                .map_err(|e| format!("Failed decoding updates directory path: {e}"))?
                .into();
            Ok(PathBuf::from(dir_str))
        })
    }

    pub fn install_apk(apk_path: &str) -> Result<InstallOutcome, String> {
        with_android_env(|env, activity| {
            let cls = load_updater_class(env, activity)?;
            let j_path = env
                .new_string(apk_path)
                .map_err(|e| format!("Failed allocating APK path string: {e}"))?;
            let ret = env
                .call_static_method(
                    &cls,
                    "installApk",
                    "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(activity), JValue::Object(&j_path)],
                )
                .and_then(|v| v.l())
                .map_err(|e| format!("Failed calling ApkUpdater.installApk: {e}"))?;
            let jstr = JString::from(ret);
            let outcome: String = env
                .get_string(&jstr)
                .map_err(|e| format!("Failed decoding installer outcome: {e}"))?
                .into();
            match outcome.as_str() {
                "OK" => Ok(InstallOutcome::InstallerLaunched),
                "NEEDS_PERMISSION" => Ok(InstallOutcome::PermissionRequested),
                other => Err(other.strip_prefix("ERR:").unwrap_or(other).to_string()),
            }
        })
    }
}

fn shared_http_client() -> Result<&'static reqwest::Client, String> {
    HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(format!("piap-calibration-mobile-suite/{APP_VERSION}"))
                .build()
                .map_err(|e| format!("Failed to build HTTP client: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_with_optional_v_prefix() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }

    #[test]
    fn parses_github_release_and_picks_apk_asset() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "body": "Added paired humidity calibration tables.",
            "html_url": "https://github.com/PIAP-LAB/PIAP-mobile-callibration/releases/tag/v0.2.0",
            "assets": [
                {
                    "name": "checksums.sha256",
                    "browser_download_url": "https://example.com/checksums.sha256",
                    "size": 128
                },
                {
                    "name": "piap-calibration-mobile-suite-v0.2.0.apk",
                    "browser_download_url": "https://example.com/app.apk",
                    "size": 12345678
                }
            ]
        }"#;

        let info = parse_github_release(json).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.tag, "v0.2.0");
        assert_eq!(
            info.apk_download_url.as_deref(),
            Some("https://example.com/app.apk")
        );
        assert_eq!(
            info.apk_name.as_deref(),
            Some("piap-calibration-mobile-suite-v0.2.0.apk")
        );
        assert_eq!(info.apk_size_bytes, Some(12_345_678));
    }

    #[test]
    fn prefers_signed_apk_over_unsigned_apk() {
        let json = r#"{
            "tag_name": "v0.3.0",
            "html_url": "https://github.com/PIAP-LAB/PIAP-mobile-callibration/releases/tag/v0.3.0",
            "assets": [
                {
                    "name": "app-release-unsigned.apk",
                    "browser_download_url": "https://example.com/unsigned.apk",
                    "size": 1000
                },
                {
                    "name": "piap-calibration-mobile-suite-v0.3.0-signed.apk",
                    "browser_download_url": "https://example.com/signed.apk",
                    "size": 2000
                }
            ]
        }"#;

        let info = parse_github_release(json).unwrap();
        assert_eq!(
            info.apk_name.as_deref(),
            Some("piap-calibration-mobile-suite-v0.3.0-signed.apk")
        );
        assert_eq!(
            info.apk_download_url.as_deref(),
            Some("https://example.com/signed.apk")
        );
    }
}
