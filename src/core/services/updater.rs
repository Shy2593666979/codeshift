use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Shy2593666979/codeshift/releases/latest";
const INSTALLER_ASSET_NAME: &str = "CodeShift-Setup.exe";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub setup_url: Option<String>,
    pub setup_size: u64,
    pub checksums_url: Option<String>,
}

pub struct DownloadProgress {
    downloaded: AtomicU64,
    total: AtomicU64,
    phase: Mutex<&'static str>,
}

impl DownloadProgress {
    pub fn new(total: u64) -> Arc<Self> {
        Arc::new(Self {
            downloaded: AtomicU64::new(0),
            total: AtomicU64::new(total),
            phase: Mutex::new("正在连接下载服务器…"),
        })
    }

    pub fn set_phase(&self, phase: &'static str) {
        if let Ok(mut g) = self.phase.lock() {
            *g = phase;
        }
    }

    pub fn set_bytes(&self, downloaded: u64, total: u64) {
        self.downloaded.store(downloaded, Ordering::Relaxed);
        if total > 0 {
            self.total.store(total, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> (u64, u64, &'static str) {
        let dl = self.downloaded.load(Ordering::Relaxed);
        let tot = self.total.load(Ordering::Relaxed);
        let phase = self.phase.lock().map(|g| *g).unwrap_or("正在下载…");
        (dl, tot, phase)
    }
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

fn is_trusted_download_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if !lower.starts_with("https://") {
        return false;
    }
    let host = lower
        .strip_prefix("https://")
        .and_then(|s| s.split('/').next())
        .unwrap_or("");
    matches!(
        host,
        "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    )
}

fn parse_release_json(val: &Value) -> Result<ReleaseInfo> {
    let tag = val
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Release 缺少版本号")?
        .to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let html_url = val
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/Shy2593666979/codeshift/releases/latest")
        .to_string();

    let mut setup_url = None;
    let mut setup_size = 0u64;
    let mut checksums_url = None;

    if let Some(assets) = val.get("assets").and_then(Value::as_array) {
        for asset in assets {
            let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
            let url = asset
                .get("browser_download_url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| is_trusted_download_url(u))
                .map(ToString::to_string);
            if name.eq_ignore_ascii_case(INSTALLER_ASSET_NAME) {
                setup_url = url;
                setup_size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
            } else if name.eq_ignore_ascii_case(CHECKSUMS_ASSET_NAME) {
                checksums_url = url;
            }
        }
    }

    Ok(ReleaseInfo {
        version,
        html_url,
        setup_url,
        setup_size,
        checksums_url,
    })
}

fn parse_sha256_for_file(checksums: &str, filename: &str) -> Option<String> {
    for line in checksums.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn build_client(timeout_secs: u64) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(format!("CodeShift/{CURRENT_VERSION}"))
        .build()
        .context("无法初始化网络客户端")
}

pub fn check_latest() -> Result<Option<ReleaseInfo>> {
    if crate::quota::is_demo_mode() {
        return Ok(None);
    }
    let client = build_client(12)?;
    let resp = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                anyhow::anyhow!("连接 GitHub 超时")
            } else {
                anyhow::anyhow!("无法连接 GitHub 检查更新")
            }
        })?;
    if !resp.status().is_success() {
        bail!("检查更新失败（HTTP {}）", resp.status().as_u16());
    }
    let body: Value = resp.json().context("无法解析版本信息")?;
    let info = parse_release_json(&body)?;
    if is_newer_version(&info.version, CURRENT_VERSION) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

pub fn download_and_verify_installer(
    release: &ReleaseInfo,
    progress: &DownloadProgress,
) -> Result<PathBuf> {
    let url = release
        .setup_url
        .as_deref()
        .context("当前 Release 暂未包含安装程序，请前往 GitHub 手动下载")?;
    ensure!(is_trusted_download_url(url), "不受信任的下载地址");

    let client = build_client(300)?;

    // 1. Fetch optional SHA256SUMS.txt first so we can verify integrity immediately after download.
    let expected_sha256 = if let Some(sum_url) = release.checksums_url.as_deref() {
        progress.set_phase("正在获取校验信息…");
        match client.get(sum_url).send() {
            Ok(resp) if resp.status().is_success() => resp
                .text()
                .ok()
                .and_then(|txt| parse_sha256_for_file(&txt, INSTALLER_ASSET_NAME)),
            _ => None,
        }
    } else {
        None
    };

    // 2. Stream download CodeShift-Setup.exe into a clean temp path while computing SHA-256.
    progress.set_phase("正在下载新版本安装包…");
    let mut resp = client
        .get(url)
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                anyhow::anyhow!("下载超时，请重试或前往 GitHub 下载")
            } else {
                anyhow::anyhow!("下载失败，请检查网络连接")
            }
        })?;
    ensure!(
        resp.status().is_success(),
        "下载失败（HTTP {}）",
        resp.status().as_u16()
    );

    let total = resp.content_length().unwrap_or(release.setup_size);
    progress.set_bytes(0, total);

    let update_dir = std::env::temp_dir().join("CodeShift-Updates");
    fs::create_dir_all(&update_dir).context("无法创建临时下载目录")?;
    let safe_ver: String = release
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let final_path = update_dir.join(format!("CodeShift-Setup-{safe_ver}.exe"));
    let part_path = update_dir.join(format!("CodeShift-Setup-{safe_ver}.exe.part"));

    let mut file = File::create(&part_path).context("无法创建安装包临时文件")?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut downloaded = 0u64;

    loop {
        let n = resp.read(&mut buf).context("下载中断，请重试")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).context("写入安装包失败")?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        progress.set_bytes(downloaded, total);
    }
    file.flush()?;
    drop(file);

    ensure!(downloaded > 0, "下载的安装包为空");

    // 3. Verify SHA-256 digest against SHA256SUMS.txt if present.
    progress.set_phase("正在校验安装包完整性…");
    let actual_sha256 = format!("{:x}", hasher.finalize());
    if let Some(expected) = expected_sha256 {
        if actual_sha256 != expected {
            let _ = fs::remove_file(&part_path);
            bail!("安装包 SHA-256 校验未通过，已取消安装");
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).context("无法准备安装程序")?;
    progress.set_bytes(downloaded, downloaded);
    progress.set_phase("正在启动安装程序…");

    Ok(final_path)
}

pub fn launch_installer(installer_path: &Path) -> Result<()> {
    ensure!(installer_path.is_file(), "安装程序不存在");
    Command::new(installer_path)
        .spawn()
        .context("无法启动安装程序")?;
    Ok(())
}

pub fn format_mb(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("v0.1.1", "0.1.0"));
        assert!(is_newer_version("v0.2.0", "0.1.9"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));
        assert!(!is_newer_version("invalid", "0.1.0"));
    }

    #[test]
    fn parses_release_and_sha256sums() {
        let payload = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Shy2593666979/codeshift/releases/tag/v0.2.0",
            "assets": [
                {
                    "name": "CodeShift-Setup.exe",
                    "size": 6_420_000,
                    "browser_download_url": "https://github.com/Shy2593666979/codeshift/releases/download/v0.2.0/CodeShift-Setup.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "size": 180,
                    "browser_download_url": "https://github.com/Shy2593666979/codeshift/releases/download/v0.2.0/SHA256SUMS.txt"
                }
            ]
        });
        let info = parse_release_json(&payload).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert!(info.setup_url.is_some());
        assert_eq!(info.setup_size, 6_420_000);
        assert!(info.checksums_url.is_some());

        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  CodeShift-Setup.exe\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  CodeShift.exe\n";
        assert_eq!(
            parse_sha256_for_file(sums, "CodeShift-Setup.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert!(!is_trusted_download_url("http://github.com/foo"));
        assert!(!is_trusted_download_url("https://evil.example.com/setup.exe"));
    }
}
