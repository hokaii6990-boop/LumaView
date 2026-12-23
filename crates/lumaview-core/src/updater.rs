use anyhow::{Context, Result, bail};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_NONE, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{HSTRING, PCWSTR};

type HmacSha256 = Hmac<Sha256>;

const UPDATE_BASE_URL: Option<&str> = option_env!("LUMAVIEW_UPDATE_BASE_URL");
const UPDATE_APP_KEY: Option<&str> = option_env!("LUMAVIEW_UPDATE_APP_KEY");
const UPDATE_PUBKEY_HEX: Option<&str> = option_env!("LUMAVIEW_UPDATE_PUBKEY_HEX");
const UPDATE_GITHUB_REPO: Option<&str> = option_env!("LUMAVIEW_UPDATE_GITHUB_REPO");

const GITHUB_ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

const INNO_UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{7E4C9A21-8B3F-4D62-9A15-6F8E2C4D7B91}_is1";
const LUMAVIEW_REG_KEY: &str = "Software\\LumaView";
const LUMAVIEW_CAPABILITIES_KEY: &str = "Software\\LumaView\\Capabilities";
const LUMAVIEW_FILE_ASSOC_KEY: &str = "Software\\LumaView\\Capabilities\\FileAssociations";
const REGISTERED_APPS_KEY: &str = "Software\\RegisteredApplications";
const APP_CLASSES_KEY: &str = "Software\\Classes\\Applications\\LumaView.exe";

const PROGID_DEFS: &[(&str, &str, i32)] = &[
    ("LumaView.Image", "LumaView 图片", 0),
    ("LumaView.PNG", "PNG 图像", -101),
    ("LumaView.JPG", "JPEG 图像", -102),
    ("LumaView.WEBP", "WebP 图像", -103),
    ("LumaView.GIF", "GIF 动图", -104),
    ("LumaView.SVG", "SVG 矢量图形", -105),
    ("LumaView.BMP", "BMP 位图", -106),
    ("LumaView.ICO", "ICO 图标", -107),
    ("LumaView.TIFF", "TIFF 图像", -108),
    ("LumaView.HEIC", "HEIC 图像", -109),
    ("LumaView.AVIF", "AVIF 图像", -110),
    ("LumaView.DNG", "DNG RAW 图像", -111),
    ("LumaView.TGA", "TGA 图像", -112),
    ("LumaView.QOI", "QOI 图像", -113),
    ("LumaView.JXR", "JPEG XR 图像", -114),
];

const EXT_ASSOC_DEFS: &[(&str, &str)] = &[
    (".jpg", "LumaView.JPG"),
    (".jpeg", "LumaView.JPG"),
    (".jpe", "LumaView.JPG"),
    (".png", "LumaView.PNG"),
    (".webp", "LumaView.WEBP"),
    (".gif", "LumaView.GIF"),
    (".bmp", "LumaView.BMP"),
    (".ico", "LumaView.ICO"),
    (".tif", "LumaView.TIFF"),
    (".tiff", "LumaView.TIFF"),
    (".tga", "LumaView.TGA"),
    (".qoi", "LumaView.QOI"),
    (".svg", "LumaView.SVG"),
    (".svgz", "LumaView.SVG"),
    (".jxr", "LumaView.JXR"),
    (".wdp", "LumaView.JXR"),
    (".hdp", "LumaView.JXR"),
    (".heic", "LumaView.HEIC"),
    (".heif", "LumaView.HEIC"),
    (".avif", "LumaView.AVIF"),
    (".dng", "LumaView.DNG"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub exe_sha256: String,
    pub exe_ed25519_sig: String,
    #[serde(default)]
    pub exe_gz_size: u64,
    #[serde(default)]
    pub published_at: String,
    #[serde(skip)]
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStage {
    RequestingTicket,
    Downloading,
    Verifying,
    Applying,
    Restarting,
}

#[derive(Debug, Clone)]
pub struct UpdateProgress {
    pub stage: UpdateStage,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    NotConfigured,
    UpToDate { current: String },
    Available(UpdateManifest),
}

#[derive(Deserialize)]
struct TicketResponse {
    download_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateChannel {
    Gateway,
    GitHub,
}

fn is_valid_github_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !name.is_empty()
        && !name.contains('/')
        && !owner.contains("..")
        && !name.contains("..")
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_safe_version(ver: &str) -> bool {
    !ver.is_empty() && ver.len() <= 32 && ver.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

fn is_allowed_github_url(raw: &str) -> bool {
    let Ok(parsed) = parse_url(raw) else {
        return false;
    };
    parsed.https
        && parsed.port == 443
        && GITHUB_ALLOWED_HOSTS
            .iter()
            .any(|h| parsed.host.eq_ignore_ascii_case(h))
}

fn active_channel() -> Option<UpdateChannel> {
    if matches!(
        (UPDATE_BASE_URL, UPDATE_APP_KEY, UPDATE_PUBKEY_HEX),
        (Some(u), Some(k), Some(p))
            if !u.trim().is_empty() && !k.trim().is_empty() && !p.trim().is_empty()
    ) {
        return Some(UpdateChannel::Gateway);
    }
    if let (Some(repo), Some(pub_key)) = (UPDATE_GITHUB_REPO, UPDATE_PUBKEY_HEX)
        && is_valid_github_repo(repo.trim())
        && !pub_key.trim().is_empty()
    {
        return Some(UpdateChannel::GitHub);
    }
    None
}

pub fn is_updater_configured() -> bool {
    active_channel().is_some()
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Compare two `major.minor.patch` semver strings. Returns true if `remote > current`.
pub fn is_newer_version(current: &str, remote: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let s = s.trim().trim_start_matches('v');
        let mut it = s.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    };
    parse(remote) > parse(current)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn hex_decode(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        bail!("invalid hex length");
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for chunk in s.as_bytes().as_chunks::<2>().0 {
        let str_pair = std::str::from_utf8(chunk)?;
        out.push(u8::from_str_radix(str_pair, 16)?);
    }
    Ok(out)
}

fn make_nonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let pid = std::process::id() as u64;
    let lo = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ pid.rotate_left(17);
    let hi = seq ^ (nanos.rotate_left(29)) ^ 0xA5A5_5A5A_1234_5678;
    format!("{hi:016x}{lo:016x}")
}

fn sign_request(
    method: &str,
    route: &str,
    extra: &str,
    app_key: &str,
) -> Result<(String, String, String)> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string();
    let nonce = make_nonce();
    let payload = format!("{method}\n{route}\n{ts}\n{nonce}\n{extra}");
    let mut mac = HmacSha256::new_from_slice(app_key.as_bytes()).context("init HMAC")?;
    mac.update(payload.as_bytes());
    let sig = hex_encode(&mac.finalize().into_bytes());
    Ok((ts, nonce, sig))
}

struct ParsedUrl {
    host: String,
    port: u16,
    base_path: String,
    https: bool,
}

fn parse_url(raw: &str) -> Result<ParsedUrl> {
    let trimmed = raw.trim().trim_end_matches('/');
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        bail!("更新地址必须以 https:// 开头");
    };

    let (host_port, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };

    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (
            h.to_string(),
            p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }),
        ),
        _ => (host_port.to_string(), if https { 443 } else { 80 }),
    };

    Ok(ParsedUrl {
        host,
        port,
        base_path: base_path.to_string(),
        https,
    })
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(ptr: *mut c_void) -> Option<Self> {
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }
    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn winhttp_request_with_options<F>(
    parsed: &ParsedUrl,
    method: &str,
    path_and_query: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
    disable_redirects: bool,
    mut on_chunk: F,
) -> Result<(u32, Option<String>)>
where
    F: FnMut(&[u8]) -> Result<()>,
{
    unsafe {
        let ua = HSTRING::from(format!("LumaView/{}", current_version()));
        let session = WinHttpHandle::new(WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))
        .ok_or_else(|| anyhow::anyhow!("WinHttpOpen 失败"))?;

        let _ = WinHttpSetTimeouts(session.raw(), 10_000, 10_000, 15_000, 30_000);

        let host_w = HSTRING::from(&parsed.host);
        let conn = WinHttpHandle::new(WinHttpConnect(
            session.raw(),
            PCWSTR(host_w.as_ptr()),
            parsed.port,
            0,
        ))
        .ok_or_else(|| anyhow::anyhow!("连接更新服务器失败"))?;

        let method_w = HSTRING::from(method);
        let path_w = HSTRING::from(path_and_query);
        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            Default::default()
        };
        let req = WinHttpHandle::new(WinHttpOpenRequest(
            conn.raw(),
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))
        .ok_or_else(|| anyhow::anyhow!("创建更新请求失败"))?;

        if disable_redirects {
            let feature = WINHTTP_DISABLE_REDIRECTS;
            let _ = WinHttpSetOption(
                Some(req.raw()),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(std::slice::from_raw_parts(
                    (&feature as *const u32).cast::<u8>(),
                    std::mem::size_of::<u32>(),
                )),
            );
        }

        let mut hdr_str = String::new();
        for (k, v) in extra_headers {
            hdr_str.push_str(k);
            hdr_str.push_str(": ");
            hdr_str.push_str(v);
            hdr_str.push_str("\r\n");
        }
        let hdr_wide: Vec<u16> = hdr_str.encode_utf16().collect();
        let hdr_slice = if hdr_wide.is_empty() {
            None
        } else {
            Some(hdr_wide.as_slice())
        };

        let (body_ptr, body_len) = match body {
            Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const c_void), b.len() as u32),
            _ => (None, 0),
        };

        let sent = WinHttpSendRequest(req.raw(), hdr_slice, body_ptr, body_len, body_len, 0);
        if sent.is_err() || WinHttpReceiveResponse(req.raw(), std::ptr::null_mut()).is_err() {
            bail!("请求更新服务器无响应，请检查网络");
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req.raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        );

        let location = if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            let mut loc_len: u32 = 0;
            let _ = WinHttpQueryHeaders(
                req.raw(),
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                None,
                &mut loc_len,
                std::ptr::null_mut(),
            );
            if (2..=8192).contains(&loc_len) {
                let mut buf = vec![0u16; (loc_len as usize).div_ceil(2)];
                let mut actual = loc_len;
                if WinHttpQueryHeaders(
                    req.raw(),
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    Some(buf.as_mut_ptr().cast::<c_void>()),
                    &mut actual,
                    std::ptr::null_mut(),
                )
                .is_ok()
                {
                    let len = (actual as usize / 2).min(buf.len());
                    let s = String::from_utf16_lossy(&buf[..len])
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                    (!s.is_empty()).then_some(s)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if location.is_none() {
            let mut buf = [0u8; 32 * 1024];
            loop {
                let mut avail: u32 = 0;
                if let Err(err) = WinHttpQueryDataAvailable(req.raw(), &mut avail) {
                    bail!("读取更新响应失败: {err}");
                }
                if avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(buf.len()) as u32;
                let mut read_bytes: u32 = 0;
                if let Err(err) = WinHttpReadData(
                    req.raw(),
                    buf.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut read_bytes,
                ) {
                    bail!("下载更新数据中断: {err}");
                }
                if read_bytes == 0 {
                    break;
                }
                on_chunk(&buf[..read_bytes as usize])?;
            }
        }

        Ok((status_code, location))
    }
}

fn winhttp_request<F>(
    parsed: &ParsedUrl,
    method: &str,
    path_and_query: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
    on_chunk: F,
) -> Result<u32>
where
    F: FnMut(&[u8]) -> Result<()>,
{
    Ok(winhttp_request_with_options(
        parsed,
        method,
        path_and_query,
        extra_headers,
        body,
        false,
        on_chunk,
    )?
    .0)
}

fn winhttp_get_github<F>(url: &str, extra_headers: &[(&str, &str)], mut on_chunk: F) -> Result<u32>
where
    F: FnMut(&[u8]) -> Result<()>,
{
    let mut current = url.to_string();
    for _ in 0..5 {
        if !is_allowed_github_url(&current) {
            bail!("更新下载地址不在允许的 GitHub HTTPS 域名列表中");
        }
        let parsed = parse_url(&current)?;
        let path_q = if parsed.base_path.is_empty() {
            "/"
        } else {
            parsed.base_path.as_str()
        };
        let (status, location) = winhttp_request_with_options(
            &parsed,
            "GET",
            path_q,
            extra_headers,
            None,
            true,
            &mut on_chunk,
        )?;
        if let Some(next) = location {
            current = next;
            continue;
        }
        return Ok(status);
    }
    bail!("GitHub 更新重定向次数过多")
}

/// Check the configured update channel (private gateway or GitHub Releases) for a newer signed release.
pub fn check_for_updates() -> Result<UpdateCheckResult> {
    match active_channel() {
        None => Ok(UpdateCheckResult::NotConfigured),
        Some(UpdateChannel::Gateway) => check_gateway_updates(),
        Some(UpdateChannel::GitHub) => check_github_updates(),
    }
}

fn check_gateway_updates() -> Result<UpdateCheckResult> {
    if !is_updater_configured() {
        return Ok(UpdateCheckResult::NotConfigured);
    }
    let base_url = UPDATE_BASE_URL.context("未配置更新服务器地址")?;
    let app_key = UPDATE_APP_KEY.context("未配置更新密钥")?;
    let parsed = parse_url(base_url)?;
    let cur = current_version();

    let (ts, nonce, sig) = sign_request("GET", "/v1/check", cur, app_key)?;
    let full_path = format!("{}/v1/check?v={cur}&arch=x64", parsed.base_path);
    let headers = [
        ("X-RD-TS", ts.as_str()),
        ("X-RD-Nonce", nonce.as_str()),
        ("X-RD-Sig", sig.as_str()),
    ];

    let mut resp_bytes = Vec::new();
    let status = winhttp_request(&parsed, "GET", &full_path, &headers, None, |chunk| {
        if resp_bytes.len() + chunk.len() > 256 * 1024 {
            bail!("更新清单异常过大");
        }
        resp_bytes.extend_from_slice(chunk);
        Ok(())
    })?;

    if status != 200 {
        bail!("检查更新失败 (HTTP {status})");
    }

    let manifest: UpdateManifest =
        serde_json::from_slice(&resp_bytes).context("解析更新清单失败")?;
    if is_newer_version(cur, &manifest.version) {
        Ok(UpdateCheckResult::Available(manifest))
    } else {
        Ok(UpdateCheckResult::UpToDate {
            current: cur.to_string(),
        })
    }
}

fn check_github_updates() -> Result<UpdateCheckResult> {
    let repo = UPDATE_GITHUB_REPO.context("未配置 GitHub 更新仓库")?.trim();
    if !is_valid_github_repo(repo) {
        bail!("GitHub 更新仓库配置格式异常");
    }
    let cur = current_version();
    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut resp_bytes = Vec::new();
    let status = winhttp_get_github(
        &api_url,
        &[("Accept", "application/vnd.github+json")],
        |chunk| {
            if resp_bytes.len() + chunk.len() > 1024 * 1024 {
                bail!("GitHub 发布信息异常过大");
            }
            resp_bytes.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if status == 403 || status == 429 {
        bail!("GitHub 接口访问受限，请稍后再试");
    }
    if status != 200 {
        bail!("检查 GitHub 更新失败 (HTTP {status})");
    }
    let release: GitHubRelease =
        serde_json::from_slice(&resp_bytes).context("解析 GitHub 发布信息失败")?;
    let rel_ver = release.tag_name.trim().trim_start_matches('v');
    if !is_safe_version(rel_ver) {
        bail!("GitHub 发布版本号格式异常");
    }
    if !is_newer_version(cur, rel_ver) {
        return Ok(UpdateCheckResult::UpToDate {
            current: cur.to_string(),
        });
    }

    let manifest_asset = release
        .assets
        .iter()
        .find(|a| a.name == "manifest.json")
        .context("该 GitHub 版本未附带签名清单 manifest.json，请前往 Releases 页面下载安装包")?;
    let gz_name = format!("LumaView-{rel_ver}.exe.gz");
    let gz_asset = release
        .assets
        .iter()
        .find(|a| a.name == gz_name)
        .context("该 GitHub 版本未附带在线更新包，请前往 Releases 页面下载安装包")?;
    if !is_allowed_github_url(&manifest_asset.browser_download_url)
        || !is_allowed_github_url(&gz_asset.browser_download_url)
    {
        bail!("GitHub 资产下载地址异常");
    }

    let mut manifest_bytes = Vec::new();
    let m_status = winhttp_get_github(&manifest_asset.browser_download_url, &[], |chunk| {
        if manifest_bytes.len() + chunk.len() > 256 * 1024 {
            bail!("更新清单异常过大");
        }
        manifest_bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    if m_status != 200 {
        bail!("下载 GitHub 更新清单失败 (HTTP {m_status})");
    }
    let mut manifest: UpdateManifest =
        serde_json::from_slice(&manifest_bytes).context("解析更新清单失败")?;
    if manifest.version.trim() != rel_ver {
        bail!("更新清单版本与 GitHub Release 标签不一致");
    }
    if manifest.notes.trim().is_empty() && !release.body.trim().is_empty() {
        manifest.notes = release.body.lines().next().unwrap_or("").trim().to_string();
    }
    manifest.download_url = Some(gz_asset.browser_download_url.clone());
    Ok(UpdateCheckResult::Available(manifest))
}

fn verify_ed25519_with_key(
    pub_hex: &str,
    version: &str,
    sha256_hex: &str,
    sig_hex: &str,
) -> Result<()> {
    let pub_bytes = hex_decode(pub_hex).context("更新公钥格式错误")?;
    let pub_arr: [u8; 32] = pub_bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("更新公钥长度非法"))?;
    let vk = VerifyingKey::from_bytes(&pub_arr).context("构造 Ed25519 公钥失败")?;

    let sig_bytes = hex_decode(sig_hex).context("签名格式错误")?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Ed25519 签名长度非法"))?;
    let sig = Signature::from_bytes(&sig_arr);

    let message = format!("lumaview:{version}:{sha256_hex}");
    vk.verify(message.as_bytes(), &sig)
        .map_err(|_| anyhow::anyhow!("更新包数字签名校验失败，已拒绝安装"))?;
    Ok(())
}

fn verify_ed25519(version: &str, sha256_hex: &str, sig_hex: &str) -> Result<()> {
    let pub_hex = UPDATE_PUBKEY_HEX.context("未配置更新公钥")?;
    verify_ed25519_with_key(pub_hex, version, sha256_hex, sig_hex)
}

fn to_wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn reg_open_hkcu(subkey: &str, access: u32) -> Option<HKEY> {
    let w_subkey = to_wide(subkey);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(w_subkey.as_ptr()),
            Some(0),
            windows::Win32::System::Registry::REG_SAM_FLAGS(access),
            &mut hkey,
        )
        .is_ok()
        {
            Some(hkey)
        } else {
            None
        }
    }
}

fn reg_read_hkcu_str(subkey: &str, name: Option<&str>) -> Option<String> {
    let hkey = reg_open_hkcu(subkey, KEY_QUERY_VALUE.0)?;
    let w_name = name.map(to_wide);
    let p_name = w_name
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    unsafe {
        let mut ty = REG_VALUE_TYPE::default();
        let mut bytes_len: u32 = 0;
        let ok = RegQueryValueExW(
            hkey,
            p_name,
            None,
            Some(&mut ty),
            None,
            Some(&mut bytes_len),
        )
        .is_ok();
        if !ok || ty != REG_SZ || bytes_len < 2 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (bytes_len as usize).div_ceil(2)];
        let ok = RegQueryValueExW(
            hkey,
            p_name,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return None;
        }
        let u16_len = (bytes_len as usize / 2).min(buf.len());
        let end = buf[..u16_len]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_len);
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

fn reg_set_hkcu_raw(subkey: &str, name: Option<&str>, ty: REG_VALUE_TYPE, data: &[u8]) {
    let w_subkey = to_wide(subkey);
    let w_name = name.map(to_wide);
    let p_name = w_name
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(w_subkey.as_ptr()),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let _ = RegSetValueExW(hkey, p_name, Some(0), ty, Some(data));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn reg_set_hkcu_str(subkey: &str, name: Option<&str>, val: &str) {
    let w_val = to_wide(val);
    let bytes = unsafe {
        std::slice::from_raw_parts(
            w_val.as_ptr() as *const u8,
            w_val.len() * std::mem::size_of::<u16>(),
        )
    };
    reg_set_hkcu_raw(subkey, name, REG_SZ, bytes);
}

fn reg_set_hkcu_none(subkey: &str, name: &str) {
    reg_set_hkcu_raw(subkey, Some(name), REG_NONE, &[]);
}

fn update_registry_version(new_version: &str) {
    for (subkey, val_name) in [
        (LUMAVIEW_REG_KEY, "Version"),
        (INNO_UNINSTALL_KEY, "DisplayVersion"),
    ] {
        if let Some(hkey) = reg_open_hkcu(subkey, KEY_SET_VALUE.0) {
            let w_name = to_wide(val_name);
            let w_val = to_wide(new_version);
            unsafe {
                let bytes = std::slice::from_raw_parts(
                    w_val.as_ptr() as *const u8,
                    w_val.len() * std::mem::size_of::<u16>(),
                );
                let _ = RegSetValueExW(hkey, PCWSTR(w_name.as_ptr()), Some(0), REG_SZ, Some(bytes));
                let _ = RegCloseKey(hkey);
            }
        }
    }
}

/// Synchronizes per-format HKCU ProgIDs, capabilities, and Explorer icon cache
/// for installed copies whose user previously enabled file associations.
pub fn sync_installed_file_associations(force_notify: bool) {
    let Ok(raw_exe) = crate::paths::canonical_exe_path() else {
        return;
    };
    let exe_str = crate::ipc::normalize_ipc_path(&raw_exe);
    let Some(exe_dir) = std::path::Path::new(&exe_str).parent() else {
        return;
    };
    let Some(install_dir) = reg_read_hkcu_str(LUMAVIEW_REG_KEY, Some("InstallDir")) else {
        return;
    };
    fn norm_dir(s: &str) -> &str {
        s.trim_end_matches(['\\', '/'])
    }
    if !norm_dir(&exe_dir.to_string_lossy()).eq_ignore_ascii_case(norm_dir(&install_dir)) {
        return;
    }

    let Some(assoc_hkey) = reg_open_hkcu(LUMAVIEW_FILE_ASSOC_KEY, KEY_QUERY_VALUE.0) else {
        return;
    };
    unsafe {
        let _ = RegCloseKey(assoc_hkey);
    }

    let expected_jpg_icon = format!("\"{exe_str}\",-102");
    let expected_app_icon = format!("\"{exe_str}\",0");
    let already_synced = reg_read_hkcu_str(LUMAVIEW_FILE_ASSOC_KEY, Some(".png")).as_deref()
        == Some("LumaView.PNG")
        && reg_read_hkcu_str("Software\\Classes\\LumaView.JPG\\DefaultIcon", None).as_deref()
            == Some(expected_jpg_icon.as_str())
        && reg_read_hkcu_str("Software\\Classes\\LumaView.Image\\DefaultIcon", None).as_deref()
            == Some(expected_app_icon.as_str());

    if already_synced {
        if force_notify {
            unsafe {
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
        }
        return;
    }

    let open_cmd = format!("\"{exe_str}\" \"%1\"");
    for &(progid, label, icon_id) in PROGID_DEFS {
        let base = format!("Software\\Classes\\{progid}");
        reg_set_hkcu_str(&base, None, label);
        reg_set_hkcu_str(
            &format!("{base}\\DefaultIcon"),
            None,
            &format!("\"{exe_str}\",{icon_id}"),
        );
        let open_key = format!("{base}\\shell\\open");
        reg_set_hkcu_str(&open_key, None, "使用 LumaView 打开");
        reg_set_hkcu_str(&open_key, Some("MultiSelectModel"), "Player");
        reg_set_hkcu_str(&format!("{open_key}\\command"), None, &open_cmd);
    }

    reg_set_hkcu_str(APP_CLASSES_KEY, Some("FriendlyAppName"), "LumaView");
    reg_set_hkcu_str(
        &format!("{APP_CLASSES_KEY}\\DefaultIcon"),
        None,
        &expected_app_icon,
    );
    let app_open = format!("{APP_CLASSES_KEY}\\shell\\open");
    reg_set_hkcu_str(&app_open, Some("MultiSelectModel"), "Player");
    reg_set_hkcu_str(&format!("{app_open}\\command"), None, &open_cmd);

    reg_set_hkcu_str(
        LUMAVIEW_CAPABILITIES_KEY,
        Some("ApplicationName"),
        "LumaView",
    );
    reg_set_hkcu_str(
        LUMAVIEW_CAPABILITIES_KEY,
        Some("ApplicationDescription"),
        "极致轻量化多窗口看图与按需图像编辑工具",
    );
    for &(ext, progid) in EXT_ASSOC_DEFS {
        reg_set_hkcu_none(&format!("{APP_CLASSES_KEY}\\SupportedTypes"), ext);
        reg_set_hkcu_none(
            &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
            progid,
        );
        reg_set_hkcu_str(LUMAVIEW_FILE_ASSOC_KEY, Some(ext), progid);
    }
    reg_set_hkcu_str(
        REGISTERED_APPS_KEY,
        Some("LumaView"),
        LUMAVIEW_CAPABILITIES_KEY,
    );

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Cleans up leftover `LumaView.exe.old.*` binaries after an atomic update restart.
pub fn cleanup_old_update_backups() {
    let Ok(exe) = crate::paths::canonical_exe_path() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.starts_with("LumaView.exe.old.") || s == "LumaView.exe.new.lumaview.tmp" {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Only the UI thread may commit this verified update, after checking every window.
pub struct PreparedUpdate {
    target_exe: PathBuf,
    staged_exe: PathBuf,
    version: String,
}

impl Drop for PreparedUpdate {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.staged_exe);
    }
}

pub fn prepare_update<F>(manifest: &UpdateManifest, mut on_progress: F) -> Result<PreparedUpdate>
where
    F: FnMut(UpdateProgress),
{
    if !is_safe_version(&manifest.version) {
        bail!("更新版本号格式异常");
    }
    if !is_newer_version(current_version(), &manifest.version) {
        bail!("目标版本不高于当前版本，已取消安装");
    }
    let channel = active_channel().context("未配置更新源")?;
    let total = manifest.exe_gz_size.max(1);
    let updates_dir = crate::paths::updates_dir();
    fs::create_dir_all(&updates_dir).context("创建更新缓存目录失败")?;
    let gz_path = updates_dir.join(format!("LumaView-{}.exe.gz", manifest.version));

    let mut gz_file = File::create(&gz_path).context("创建更新临时文件失败")?;
    let mut downloaded: u64 = 0;
    let mut last_pct: u8 = 5;

    let dl_status = match channel {
        UpdateChannel::Gateway => {
            let base_url = UPDATE_BASE_URL.context("未配置更新服务器")?;
            let app_key = UPDATE_APP_KEY.context("未配置更新密钥")?;
            let parsed = parse_url(base_url)?;

            on_progress(UpdateProgress {
                stage: UpdateStage::RequestingTicket,
                percent: 2,
                downloaded_bytes: 0,
                total_bytes: manifest.exe_gz_size,
            });

            let (ts, nonce, sig) = sign_request("POST", "/v1/ticket", &manifest.version, app_key)?;
            let ticket_path = format!("{}/v1/ticket", parsed.base_path);
            let ticket_body = serde_json::json!({ "version": manifest.version }).to_string();
            let headers = [
                ("Content-Type", "application/json"),
                ("X-RD-TS", ts.as_str()),
                ("X-RD-Nonce", nonce.as_str()),
                ("X-RD-Sig", sig.as_str()),
            ];

            let mut ticket_resp_bytes = Vec::new();
            let ticket_status = winhttp_request(
                &parsed,
                "POST",
                &ticket_path,
                &headers,
                Some(ticket_body.as_bytes()),
                |chunk| {
                    ticket_resp_bytes.extend_from_slice(chunk);
                    Ok(())
                },
            )?;
            if ticket_status == 429 {
                let _ = fs::remove_file(&gz_path);
                bail!("更新下载频率受限，请稍后再试");
            }
            if ticket_status != 200 {
                let _ = fs::remove_file(&gz_path);
                bail!("获取更新票据失败 (HTTP {ticket_status})");
            }
            let ticket: TicketResponse =
                serde_json::from_slice(&ticket_resp_bytes).context("解析下载票据失败")?;
            let dl_path = {
                let raw_dl = ticket.download_url.trim();
                if !raw_dl.starts_with("/dl/") || raw_dl.contains("..") {
                    let _ = fs::remove_file(&gz_path);
                    bail!("下载票据路径异常");
                }
                format!("{}{}", parsed.base_path, raw_dl)
            };

            on_progress(UpdateProgress {
                stage: UpdateStage::Downloading,
                percent: 5,
                downloaded_bytes: 0,
                total_bytes: manifest.exe_gz_size,
            });
            winhttp_request(&parsed, "GET", &dl_path, &[], None, |chunk| {
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                if downloaded > 256 * 1024 * 1024 {
                    bail!("更新包体积超过安全上限");
                }
                gz_file.write_all(chunk)?;
                let pct = (5 + (downloaded.saturating_mul(83)) / total).min(88) as u8;
                if pct > last_pct {
                    last_pct = pct;
                    on_progress(UpdateProgress {
                        stage: UpdateStage::Downloading,
                        percent: pct,
                        downloaded_bytes: downloaded,
                        total_bytes: manifest.exe_gz_size,
                    });
                }
                Ok(())
            })?
        }
        UpdateChannel::GitHub => {
            let Some(url) = manifest.download_url.as_deref() else {
                let _ = fs::remove_file(&gz_path);
                bail!("缺少 GitHub 更新包下载地址");
            };
            on_progress(UpdateProgress {
                stage: UpdateStage::Downloading,
                percent: 5,
                downloaded_bytes: 0,
                total_bytes: manifest.exe_gz_size,
            });
            winhttp_get_github(url, &[], |chunk| {
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                if downloaded > 256 * 1024 * 1024 {
                    bail!("更新包体积超过安全上限");
                }
                gz_file.write_all(chunk)?;
                let pct = (5 + (downloaded.saturating_mul(83)) / total).min(88) as u8;
                if pct > last_pct {
                    last_pct = pct;
                    on_progress(UpdateProgress {
                        stage: UpdateStage::Downloading,
                        percent: pct,
                        downloaded_bytes: downloaded,
                        total_bytes: manifest.exe_gz_size,
                    });
                }
                Ok(())
            })?
        }
    };
    drop(gz_file);

    if dl_status != 200 {
        let _ = fs::remove_file(&gz_path);
        bail!("下载更新包失败 (HTTP {dl_status})");
    }

    on_progress(UpdateProgress {
        stage: UpdateStage::Verifying,
        percent: 91,
        downloaded_bytes: downloaded,
        total_bytes: manifest.exe_gz_size.max(downloaded),
    });
    let target_exe = crate::paths::canonical_exe_path().context("定位当前 LumaView.exe 失败")?;
    let exe_dir = target_exe
        .parent()
        .context("无法解析 LumaView 安装目录")?
        .to_path_buf();
    let staged_exe = exe_dir.join("LumaView.exe.new.lumaview.tmp");

    const MAX_DECOMPRESSED_EXE_BYTES: u64 = 128 * 1024 * 1024;
    let decompress_res = (|| -> Result<String> {
        let in_file = File::open(&gz_path).context("打开已下载更新包失败")?;
        let mut decoder = GzDecoder::new(in_file);
        let mut out_file = File::create(&staged_exe).context("创建新版临时文件失败")?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut written: u64 = 0;
        loop {
            let n = decoder.read(&mut buf).context("解压更新包失败")?;
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > MAX_DECOMPRESSED_EXE_BYTES {
                bail!("更新包解压体积超过安全上限");
            }
            hasher.update(&buf[..n]);
            out_file.write_all(&buf[..n]).context("写入新版程序失败")?;
        }
        out_file.flush()?;
        Ok(hex_encode(&hasher.finalize()))
    })();

    let _ = fs::remove_file(&gz_path);
    let actual_sha256 = match decompress_res {
        Ok(h) => h,
        Err(err) => {
            let _ = fs::remove_file(&staged_exe);
            return Err(err);
        }
    };

    if !actual_sha256.eq_ignore_ascii_case(manifest.exe_sha256.trim()) {
        let _ = fs::remove_file(&staged_exe);
        bail!("更新包 SHA-256 校验不匹配，已取消安装");
    }

    if let Err(err) = verify_ed25519(&manifest.version, &actual_sha256, &manifest.exe_ed25519_sig) {
        let _ = fs::remove_file(&staged_exe);
        return Err(err);
    }

    Ok(PreparedUpdate {
        target_exe,
        staged_exe,
        version: manifest.version.clone(),
    })
}

/// Verified update whose executable has already been swapped on disk.
/// Call [`CommittedUpdate::relaunch`] only after all windows, GPU/COM resources,
/// the IPC pipe, and the single-instance mutex have been released.
pub struct CommittedUpdate {
    target_exe: PathBuf,
    backup_exe: PathBuf,
    version: String,
}

impl PreparedUpdate {
    /// Atomically backs up the current executable and moves the verified update into place.
    /// Does not spawn the new executable or terminate the current process so the caller can
    /// tear down windows, GPU devices, IPC pipe, and single-instance mutex cleanly first.
    pub fn commit(self) -> Result<CommittedUpdate> {
        let backup_exe = self
            .target_exe
            .with_file_name(format!("LumaView.exe.old.{}", std::process::id()));
        fs::rename(&self.target_exe, &backup_exe).context("无法备份当前程序")?;
        if let Err(err) = fs::rename(&self.staged_exe, &self.target_exe) {
            fs::rename(&backup_exe, &self.target_exe).with_context(|| {
                format!(
                    "替换程序失败 ({err})，请从 {} 恢复原程序",
                    backup_exe.display()
                )
            })?;
            bail!("替换新版程序失败，已恢复原程序: {err}");
        }
        Ok(CommittedUpdate {
            target_exe: self.target_exe.clone(),
            backup_exe,
            version: self.version.clone(),
        })
    }
}

impl CommittedUpdate {
    /// Spawns the newly installed executable and updates the installed version in the registry.
    /// Rolls back to the backed-up executable if spawning fails.
    pub fn relaunch(self, paths: &[PathBuf]) -> Result<()> {
        if let Err(err) = Command::new(&self.target_exe)
            .arg("--relaunch-after-update")
            .args(paths)
            .spawn()
        {
            fs::rename(&self.backup_exe, &self.target_exe).with_context(|| {
                format!(
                    "新版启动失败 ({err})，请从 {} 恢复原程序",
                    self.backup_exe.display()
                )
            })?;
            bail!("新版启动失败，已恢复原程序: {err}");
        }
        update_registry_version(&self.version);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn semver_comparison_handles_v_prefix_and_ordering() {
        assert!(is_newer_version("0.1.3", "0.2.0"));
        assert!(is_newer_version("v0.1.9", "0.1.10"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.2.1", "0.2.0"));
    }

    #[test]
    fn hmac_and_ed25519_signing_roundtrip() {
        let (ts, nonce, sig_hex) = sign_request("GET", "/v1/check", "0.2.0", "test-key").unwrap();
        assert!(!ts.is_empty());
        assert_eq!(nonce.len(), 32);
        assert_eq!(sig_hex.len(), 64);

        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pub_hex = hex_encode(sk.verifying_key().as_bytes());
        let sha = "a".repeat(64);
        let msg = format!("lumaview:0.2.0:{sha}");
        let ed_sig = hex_encode(&sk.sign(msg.as_bytes()).to_bytes());
        verify_ed25519_with_key(&pub_hex, "0.2.0", &sha, &ed_sig).unwrap();
        assert!(verify_ed25519_with_key(&pub_hex, "0.2.1", &sha, &ed_sig).is_err());
    }

    #[test]
    fn file_assoc_progid_mappings_are_consistent() {
        use std::collections::HashSet;
        assert_eq!(PROGID_DEFS[0], ("LumaView.Image", "LumaView 图片", 0));
        assert_eq!(PROGID_DEFS.len(), 15);
        for (idx, &(_, _, icon_id)) in PROGID_DEFS.iter().skip(1).enumerate() {
            assert_eq!(icon_id, -(101 + idx as i32));
        }
        let known: HashSet<&str> = PROGID_DEFS.iter().map(|&(p, _, _)| p).collect();
        for &(ext, progid) in EXT_ASSOC_DEFS {
            assert!(ext.starts_with('.'));
            assert!(known.contains(progid), "unknown ProgID {progid} for {ext}");
        }
    }

    #[test]
    fn prepared_update_commit_swaps_and_rolls_back_on_error() {
        let dir = std::env::temp_dir().join(format!(
            "lv-updater-commit-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("LumaView.exe");
        let staged = dir.join("LumaView.exe.new.lumaview.tmp");

        fs::write(&target, b"old-binary").unwrap();
        fs::write(&staged, b"new-binary").unwrap();

        let prepared = PreparedUpdate {
            target_exe: target.clone(),
            staged_exe: staged.clone(),
            version: "0.10.1".to_string(),
        };
        let committed = prepared.commit().unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-binary");
        assert_eq!(fs::read(&committed.backup_exe).unwrap(), b"old-binary");
        assert!(!staged.exists());

        // Non-executable bytes fail to spawn and must restore the original target binary.
        assert!(committed.relaunch(&[]).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");

        // Missing staged binary must roll back the backup to target_exe.
        let broken = PreparedUpdate {
            target_exe: target.clone(),
            staged_exe: dir.join("missing.tmp"),
            version: "0.10.1".to_string(),
        };
        assert!(broken.commit().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn github_repo_and_url_allowlist_validation() {
        assert!(is_valid_github_repo("hokaii6990-boop/LumaView"));
        assert!(!is_valid_github_repo("owner/repo/extra"));
        assert!(!is_valid_github_repo("../LumaView"));
        assert!(!is_valid_github_repo("owner/"));

        assert!(is_allowed_github_url(
            "https://api.github.com/repos/hokaii6990-boop/LumaView/releases/latest"
        ));
        assert!(is_allowed_github_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(is_allowed_github_url(
            "https://release-assets.githubusercontent.com/abc"
        ));
        assert!(!is_allowed_github_url("http://github.com/a/b"));
        assert!(!is_allowed_github_url(
            "https://evil.example.com/manifest.json"
        ));
        assert!(!is_allowed_github_url("https://github.com:8443/a/b"));

        assert!(is_safe_version("0.11.0"));
        assert!(!is_safe_version("../0.11.0"));
        assert!(!is_safe_version("0.11.0-beta"));
    }
}
