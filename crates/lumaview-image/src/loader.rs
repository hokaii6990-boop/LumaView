use crate::metadata::{ExifSummary, extract_exif_summary};
use anyhow::{Context, Result};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::Orientation,
};
use moxcms::{ColorProfile, DataColorSpace, Layout, ProfileText, TransformExecutor};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use windows::Win32::Foundation::{GENERIC_READ, S_FALSE, S_OK};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICColorContext, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICColorContextProfile,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::{HSTRING, Interface};

// Small animations share all frames. Large ones retain compressed bytes and stream.
const MAX_ANIM_BYTES: usize = 8 * 1024 * 1024;

// Budget transient decoding, independently from the viewer's retained LRU.
// Estimate two full RGBA buffers. An oversized job runs by itself.
const DECODE_BUDGET: usize = 256 * 1024 * 1024;
static RESERVED: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static AVAILABLE: std::sync::Condvar = std::sync::Condvar::new();
struct DecodePermit {
    bytes: usize,
    pixels: u64,
}
impl DecodePermit {
    fn acquire(raw: &[u8]) -> Self {
        let dims = ImageReader::new(Cursor::new(raw))
            .with_guessed_format()
            .ok()
            .and_then(|reader| reader.into_dimensions().ok());
        let amount = dims
            .map_or(128 * 1024 * 1024, |(w, h)| {
                (w as usize).saturating_mul(h as usize).saturating_mul(8)
            })
            .clamp(1024 * 1024, DECODE_BUDGET);
        let mut used = RESERVED.lock().unwrap_or_else(|e| e.into_inner());
        while *used + amount > DECODE_BUDGET {
            used = AVAILABLE.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += amount;
        Self {
            bytes: amount,
            pixels: dims.map_or(0, |(w, h)| u64::from(w) * u64::from(h)),
        }
    }
}
impl Drop for DecodePermit {
    fn drop(&mut self) {
        let mut used = RESERVED.lock().unwrap_or_else(|e| e.into_inner());
        *used = used.saturating_sub(self.bytes);
        AVAILABLE.notify_all();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileVersion {
    len: u64,
    modified: std::time::SystemTime,
    created: Option<std::time::SystemTime>,
}
impl FileVersion {
    pub fn read(path: &Path) -> std::io::Result<Self> {
        let m = std::fs::metadata(path)?;
        Ok(Self {
            len: m.len(),
            modified: m.modified()?,
            created: m.created().ok(),
        })
    }
}

static SVG_FONT_RESOLVER: LazyLock<usvg::FontdbResolver> =
    LazyLock::new(usvg::FontdbResolver::system);

#[derive(Debug, Clone)]
pub struct ImageMeta {
    pub path: PathBuf,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    pub format_name: String,
    pub file_size: u64,
    pub has_alpha: bool,
    pub frame_count: usize,
    pub exif: ExifSummary,
}

#[derive(Debug, Clone)]
pub struct AnimFrame {
    pub bgra_premul: Arc<Vec<u8>>,
    pub delay_ms: u32,
}

#[derive(Debug)]
pub struct DecodedImage {
    pub meta: ImageMeta,
    /// Premultiplied BGRA8 pixels ready for direct Direct2D bitmap upload.
    pub bgra_premul: Vec<u8>,
    /// Complete short animation or the initial frame of a stream.
    pub frames: Vec<AnimFrame>,
    pub stream: Option<AnimationSource>,
    pub version: Option<FileVersion>,
    pub icc: bool,
}

impl DecodedImage {
    pub fn pixels(&self) -> &[u8] {
        self.frames
            .first()
            .map_or(self.bgra_premul.as_slice(), |f| f.bgra_premul.as_slice())
    }
    /// Downsample the already oriented, color-managed first frame without
    /// allocating a second full-resolution pixel buffer.
    pub fn thumbnail(&self, max_dim: u32) -> Option<Self> {
        let mut meta = self.meta.clone();
        let (width, height) = thumb_size(meta.width, meta.height, max_dim);
        // The filter averages each channel independently, so the BGRA order
        // and premultiplied alpha are preserved.
        let view = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
            meta.width,
            meta.height,
            self.pixels(),
        )?;
        let pixels = image::imageops::thumbnail(&view, width, height).into_raw();
        meta.width = width;
        meta.height = height;
        meta.frame_count = 1;
        Some(Self {
            meta,
            bgra_premul: pixels,
            frames: Vec::new(),
            stream: None,
            version: self.version,
            icc: self.icc,
        })
    }

    pub fn total_bytes(&self) -> usize {
        self.bgra_premul.len()
            + self.stream.as_ref().map_or(0, |s| s.raw.len())
            + self
                .frames
                .iter()
                .map(|f| f.bgra_premul.len())
                .sum::<usize>()
    }
}

pub fn is_supported_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "jpe"
            | "png"
            | "webp"
            | "gif"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "tga"
            | "qoi"
            | "svg"
            | "svgz"
            | "jxr"
            | "wdp"
            | "hdp"
            | "heic"
            | "heif"
            | "avif"
            | "dng"
    )
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn profile_description(profile: &ColorProfile) -> Option<String> {
    let text = profile.description.as_ref()?;
    let raw = match text {
        ProfileText::PlainString(s) => s.as_str(),
        ProfileText::Localizable(list) => list.first().map(|l| l.value.as_str()).unwrap_or(""),
        ProfileText::Description(d) => d.ascii_string.as_str(),
    };
    let trimmed = raw.trim().trim_matches('\0').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn build_srgb_transform(
    icc_bytes: Option<&[u8]>,
    enable_icc: bool,
) -> (
    Option<std::sync::Arc<dyn TransformExecutor<u8> + Send + Sync>>,
    Option<String>,
) {
    let Some(bytes) = icc_bytes else {
        return (None, None);
    };
    let Ok(src_profile) = ColorProfile::new_from_slice(bytes) else {
        return (None, None);
    };
    let desc = profile_description(&src_profile);

    if !enable_icc || src_profile.color_space != DataColorSpace::Rgb {
        return (None, desc);
    }

    if let Some(d) = &desc
        && d.eq_ignore_ascii_case("sRGB IEC61966-2.1")
    {
        return (None, desc);
    }

    let dst_profile = ColorProfile::new_srgb();
    match src_profile.create_transform_8bit(
        Layout::Rgba,
        &dst_profile,
        Layout::Rgba,
        Default::default(),
    ) {
        Ok(xf) => (Some(xf), desc),
        Err(_) => (None, desc),
    }
}

fn apply_transform_to_dynamic(
    dyn_img: DynamicImage,
    xf: Option<&(dyn TransformExecutor<u8> + Send + Sync)>,
) -> DynamicImage {
    let Some(transform) = xf else {
        return dyn_img;
    };
    let rgba = dyn_img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let src = rgba.into_raw();
    let mut dst = vec![0u8; src.len()];
    if transform.transform(&src, &mut dst).is_ok() {
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            d[3] = s[3];
        }
        if let Some(out) = RgbaImage::from_raw(w, h, dst) {
            return DynamicImage::ImageRgba8(out);
        }
    }
    DynamicImage::ImageRgba8(RgbaImage::from_raw(w, h, src).unwrap_or_default())
}

fn is_svg_candidate(path: &Path, raw: &[u8]) -> bool {
    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && matches!(ext.to_ascii_lowercase().as_str(), "svg" | "svgz")
    {
        return true;
    }
    let trimmed = raw
        .iter()
        .position(|&b| !b.is_ascii_whitespace())
        .map(|i| &raw[i..])
        .unwrap_or(&[]);
    trimmed.starts_with(b"<svg")
        || (trimmed.starts_with(b"<?xml") && trimmed.windows(4).any(|w| w == b"<svg"))
}

fn decode_svg(path: &Path, raw: &[u8]) -> Result<(DynamicImage, String)> {
    let mut opt = usvg::Options::default();
    if let Some(parent) = path.parent() {
        opt.resources_dir = Some(parent.to_path_buf());
    }
    let resolvers = usvg::Resolvers {
        font: &*SVG_FONT_RESOLVER,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(raw, &opt, &resolvers)
        .with_context(|| format!("SVG 解析失败: {}", path.display()))?;

    let size = tree.size();
    let nat_w = size.width().max(1.0);
    let nat_h = size.height().max(1.0);
    let max_edge = nat_w.max(nat_h);
    let scale = if max_edge < 1024.0 {
        1024.0 / max_edge
    } else if max_edge > 4096.0 {
        4096.0 / max_edge
    } else {
        1.0
    };
    let pw = (nat_w * scale).round().clamp(1.0, 4096.0) as u32;
    let ph = (nat_h * scale).round().clamp(1.0, 4096.0) as u32;

    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).context("SVG 像素缓冲分配失败")?;
    let sx = pw as f32 / nat_w;
    let sy = ph as f32 / nat_h;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );

    // tiny-skia outputs premultiplied RGBA; convert cleanly to straight RGBA for DynamicImage.
    let mut straight = pixmap.take();
    for px in straight.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let a16 = a as u16;
            px[0] = (((px[0] as u16) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = (((px[1] as u16) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = (((px[2] as u16) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }
    let rgba = RgbaImage::from_raw(pw, ph, straight).context("SVG 尺寸不匹配")?;
    Ok((DynamicImage::ImageRgba8(rgba), "SVG".to_string()))
}

/// Fallback decoder using Windows Imaging Component (WIC) for CMYK JPEGs,
/// Group-4/16-bit TIFFs, JXR, and system-installed HEIC/AVIF/RAW codecs.
/// Reads directly from the already-fetched in-memory bytes and extracts embedded ICC profile bytes.
fn decode_with_wic(
    path: &Path,
    raw_bytes: &[u8],
    preview: bool,
) -> Result<(DynamicImage, String, Option<Vec<u8>>)> {
    let format_name = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("IMG")
        .to_ascii_uppercase();

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        let res = (|| -> Result<(DynamicImage, Option<Vec<u8>>)> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .context("初始化 Windows WIC 解码器失败")?;
            let decoder = if !raw_bytes.is_empty() {
                let stream = factory.CreateStream()?;
                stream.InitializeFromMemory(raw_bytes)?;
                factory
                    .CreateDecoderFromStream(
                        &stream,
                        std::ptr::null(),
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .with_context(|| format!("WIC 无法解析图片: {}", path.display()))?
            } else {
                let wide_path = HSTRING::from(path.as_os_str());
                factory
                    .CreateDecoderFromFilename(
                        &wide_path,
                        None,
                        GENERIC_READ,
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .with_context(|| format!("WIC 无法打开图片: {}", path.display()))?
            };
            let frame = decoder.GetFrame(0)?;

            // Extract embedded ICC color context if available.
            let mut icc_bytes: Option<Vec<u8>> = None;
            let mut ctx_count = 0u32;
            if frame.GetColorContexts(&mut [], &mut ctx_count).is_ok() && ctx_count > 0 {
                let count = (ctx_count as usize).min(4);
                let mut ctxs: Vec<Option<IWICColorContext>> = (0..count)
                    .map(|_| factory.CreateColorContext().ok())
                    .collect();
                if frame.GetColorContexts(&mut ctxs, &mut ctx_count).is_ok() {
                    for ctx in ctxs.into_iter().flatten() {
                        if ctx.GetType().ok() == Some(WICColorContextProfile) {
                            let mut prof_len = 0u32;
                            let _ = ctx.GetProfileBytes(&mut [], &mut prof_len);
                            if prof_len > 0 && prof_len <= 10 * 1024 * 1024 {
                                let mut buf = vec![0u8; prof_len as usize];
                                if ctx.GetProfileBytes(&mut buf, &mut prof_len).is_ok() {
                                    icc_bytes = Some(buf);
                                    break;
                                }
                            }
                        }
                    }
                }
            }

            if preview {
                // Ask the JPEG decoder for its native reduced resolution. Never
                // fall back to another full-size allocation for a preview.
                use windows::Win32::Graphics::Imaging::{
                    GUID_WICPixelFormat24bppBGR, IWICBitmapSourceTransform,
                    WICBitmapTransformRotate0,
                };
                let transform: IWICBitmapSourceTransform = frame.cast()?;
                let (mut w, mut h) = (0, 0);
                frame.GetSize(&mut w, &mut h)?;
                w = w.div_ceil(8);
                h = h.div_ceil(8);
                transform.GetClosestSize(&mut w, &mut h)?;
                let mut fmt = GUID_WICPixelFormat24bppBGR;
                transform.GetClosestPixelFormat(&mut fmt)?;
                anyhow::ensure!(
                    fmt == GUID_WICPixelFormat24bppBGR
                        && w > 0
                        && h > 0
                        && u64::from(w) * u64::from(h) <= 2_000_000,
                    "不支持快速预览"
                );
                let mut buf = vec![0; (w * h * 3) as usize];
                transform.CopyPixels(
                    std::ptr::null(),
                    w,
                    h,
                    &fmt,
                    WICBitmapTransformRotate0,
                    w * 3,
                    &mut buf,
                )?;
                for px in buf.as_chunks_mut::<3>().0 {
                    px.swap(0, 2);
                }
                let rgb = image::RgbImage::from_raw(w, h, buf).context("预览像素尺寸不匹配")?;
                return Ok((DynamicImage::ImageRgb8(rgb), icc_bytes));
            }
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let mut w = 0u32;
            let mut h = 0u32;
            converter.GetSize(&mut w, &mut h)?;
            let stride = w.checked_mul(4).context("图像宽度溢出")?;
            let total = (stride as usize)
                .checked_mul(h as usize)
                .context("图像尺寸过大")?;
            let mut buf = vec![0u8; total];
            converter.CopyPixels(std::ptr::null(), stride, &mut buf)?;
            let rgba = RgbaImage::from_raw(w, h, buf).context("WIC 像素缓冲尺寸不匹配")?;
            Ok((DynamicImage::ImageRgba8(rgba), icc_bytes))
        })();
        if should_uninit {
            CoUninitialize();
        }
        res.map(|(img, icc)| (img, format_name, icc))
    }
}

fn decode_dynamic_from_bytes(
    path: &Path,
    raw: &[u8],
    enable_icc: bool,
) -> Result<(DynamicImage, String, ExifSummary)> {
    if is_svg_candidate(path, raw) {
        let (img, fmt) = decode_svg(path, raw)?;
        let exif = ExifSummary {
            color_space: Some("sRGB (Vector)".to_string()),
            ..Default::default()
        };
        return Ok((img, fmt, exif));
    }

    let try_rust = || -> Result<(DynamicImage, String, Option<Vec<u8>>)> {
        let mut reader = ImageReader::new(Cursor::new(raw))
            .with_guessed_format()
            .with_context(|| format!("无法识别图片格式: {}", path.display()))?;

        if reader.format().is_none()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tga"))
        {
            reader.set_format(ImageFormat::Tga);
        }
        let format_name = reader
            .format()
            .map(|f| format!("{f:?}").to_ascii_uppercase())
            .unwrap_or_else(|| {
                path.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("IMG")
                    .to_ascii_uppercase()
            });

        let mut decoder = reader
            .into_decoder()
            .with_context(|| format!("图片解码器初始化失败: {}", path.display()))?;
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let icc = decoder.icc_profile().ok().flatten();
        let mut dyn_img = DynamicImage::from_decoder(decoder)
            .with_context(|| format!("图片解码失败: {}", path.display()))?;
        dyn_img.apply_orientation(orientation);
        Ok((dyn_img, format_name, icc))
    };

    let (mut dyn_img, format_name, icc_bytes) = match try_rust() {
        Ok(ok) => ok,
        Err(rust_err) => match decode_with_wic(path, raw, false) {
            Ok((mut wic_img, wic_fmt, wic_icc)) => {
                // Apply EXIF Orientation for WIC formats (HEIC / AVIF / DNG / CMYK JPEG)
                let summary = extract_exif_summary(raw, None);
                if let Some(ori_u8) = summary.orientation
                    && let Some(ori) = Orientation::from_exif(ori_u8)
                {
                    wic_img.apply_orientation(ori);
                }
                (wic_img, wic_fmt, wic_icc)
            }
            Err(_) => return Err(rust_err),
        },
    };

    let (xf, icc_desc) = build_srgb_transform(icc_bytes.as_deref(), enable_icc);
    dyn_img = apply_transform_to_dynamic(dyn_img, xf.as_deref());
    let exif = extract_exif_summary(raw, icc_desc.as_deref());
    Ok((dyn_img, format_name, exif))
}

/// Decodes an image and automatically applies EXIF orientation + ICC color management.
pub fn decode_dynamic_image(path: &Path) -> Result<(DynamicImage, String, u64)> {
    decode_with_options(path, true)
}

/// Batch conversion must not silently flatten a GIF, APNG or animated WebP.
pub fn decode_for_batch(path: &Path, icc: bool) -> Result<RgbaImage> {
    let version = FileVersion::read(path)?;
    let raw = std::fs::read(path)?;
    let _permit = DecodePermit::acquire(&raw);
    if let Some(mut anim) = animation(&raw, false)
        && (anim.format != ImageFormat::Gif || anim.frames.nth(1).is_some())
    {
        anyhow::bail!("动图已跳过，请单独导出需要的帧");
    }
    let (img, _, _) = decode_dynamic_from_bytes(path, &raw, icc)?;
    anyhow::ensure!(FileVersion::read(path)? == version, "图片在读取时被修改");
    Ok(img.into_rgba8())
}

pub fn decode_with_options(path: &Path, icc: bool) -> Result<(DynamicImage, String, u64)> {
    let raw = std::fs::read(path).with_context(|| format!("无法打开图片: {}", path.display()))?;
    let _permit = DecodePermit::acquire(&raw);
    let file_size = raw.len() as u64;
    let (img, fmt, _) = decode_dynamic_from_bytes(path, &raw, icc)?;
    Ok((img, fmt, file_size))
}

#[inline(always)]
fn mul_div255(c: u32, a: u32) -> u8 {
    let t = c * a + 128;
    ((t + (t >> 8)) >> 8) as u8
}

fn convert_rgba_in_place_to_premul_bgra(bytes: &mut [u8]) -> bool {
    let mut has_real_alpha = false;
    for px in bytes.as_chunks_mut::<4>().0 {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        let a = px[3];
        if a == 255 {
            px[0] = b;
            px[1] = g;
            px[2] = r;
        } else if a == 0 {
            has_real_alpha = true;
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else {
            has_real_alpha = true;
            let a32 = a as u32;
            px[0] = mul_div255(b as u32, a32);
            px[1] = mul_div255(g as u32, a32);
            px[2] = mul_div255(r as u32, a32);
        }
    }
    has_real_alpha
}

/// Decode an embedded sRGB UI asset for a premultiplied Direct2D bitmap.
pub fn decode_asset(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let (w, h, _, pixels) = dynamic_to_premul_bgra(image::load_from_memory(bytes)?);
    Ok((w, h, pixels))
}

fn dynamic_to_premul_bgra(dyn_img: DynamicImage) -> (u32, u32, bool, Vec<u8>) {
    match dyn_img {
        DynamicImage::ImageRgb8(rgb) => {
            let (w, h) = rgb.dimensions();
            let src = rgb.as_raw();
            let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
            for (rgb_px, dst_px) in src
                .as_chunks::<3>()
                .0
                .iter()
                .zip(out.as_chunks_mut::<4>().0)
            {
                dst_px[0] = rgb_px[2];
                dst_px[1] = rgb_px[1];
                dst_px[2] = rgb_px[0];
                dst_px[3] = 255;
            }
            (w, h, false, out)
        }
        DynamicImage::ImageLuma8(gray) => {
            let (w, h) = gray.dimensions();
            let src = gray.as_raw();
            let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
            for (&lum, dst_px) in src.iter().zip(out.as_chunks_mut::<4>().0) {
                dst_px[0] = lum;
                dst_px[1] = lum;
                dst_px[2] = lum;
                dst_px[3] = 255;
            }
            (w, h, false, out)
        }
        DynamicImage::ImageRgba8(rgba) => {
            let (w, h) = rgba.dimensions();
            let mut buf = rgba.into_raw();
            let any_alpha = convert_rgba_in_place_to_premul_bgra(&mut buf);
            (w, h, any_alpha, buf)
        }
        other => {
            let had_alpha = other.color().has_alpha();
            let rgba = other.into_rgba8();
            let (w, h) = rgba.dimensions();
            let mut buf = rgba.into_raw();
            let real_alpha = if had_alpha {
                convert_rgba_in_place_to_premul_bgra(&mut buf)
            } else {
                for px in buf.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                    px[3] = 255;
                }
                false
            };
            (w, h, real_alpha, buf)
        }
    }
}

#[derive(Clone, Debug)]
pub struct AnimationSource {
    raw: Arc<Vec<u8>>,
    icc: bool,
}
struct Animation<'a> {
    frames: image::Frames<'a>,
    transform: Option<Arc<dyn TransformExecutor<u8> + Send + Sync>>,
    description: Option<String>,
    format: ImageFormat,
}
fn animation(raw: &[u8], enable_icc: bool) -> Option<Animation<'_>> {
    let reader = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    if !matches!(
        format,
        ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Png
    ) {
        return None;
    }

    let (icc_bytes, frames_iter) = match format {
        ImageFormat::Gif => {
            let mut dec = GifDecoder::new(Cursor::new(raw)).ok()?;
            let icc = dec.icc_profile().ok().flatten();
            (icc, dec.into_frames())
        }
        ImageFormat::WebP => {
            let mut dec = WebPDecoder::new(Cursor::new(raw)).ok()?;
            if !dec.has_animation() {
                return None;
            }
            let icc = dec.icc_profile().ok().flatten();
            (icc, dec.into_frames())
        }
        ImageFormat::Png => {
            let mut dec = PngDecoder::new(Cursor::new(raw)).ok()?;
            if !dec.is_apng().unwrap_or(false) {
                return None;
            }
            let icc = dec.icc_profile().ok().flatten();
            let apng = dec.apng().ok()?;
            (icc, apng.into_frames())
        }
        _ => return None,
    };

    let (xf, icc_desc) = build_srgb_transform(icc_bytes.as_deref(), enable_icc);

    Some(Animation {
        frames: frames_iter,
        transform: xf,
        description: icc_desc,
        format,
    })
}
fn convert_frame(
    frame: image::Frame,
    xf: Option<&(dyn TransformExecutor<u8> + Send + Sync)>,
) -> AnimFrame {
    let (num, den) = frame.delay().numer_denom_ms();
    let raw_ms = num.checked_div(den).unwrap_or(num);
    let delay_ms = if raw_ms < 16 { 100 } else { raw_ms.min(10_000) };

    let rgba = frame.into_buffer();
    let mut buf = if let Some(transform) = xf {
        let src = rgba.into_raw();
        let mut dst = vec![0u8; src.len()];
        if transform.transform(&src, &mut dst).is_ok() {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                d[3] = s[3];
            }
            dst
        } else {
            src
        }
    } else {
        rgba.into_raw()
    };

    convert_rgba_in_place_to_premul_bgra(&mut buf);
    AnimFrame {
        bgra_premul: Arc::new(buf),
        delay_ms,
    }
}

impl AnimationSource {
    /// Dropping the window receiver cancels decoding even when paused.
    pub fn play(&self) -> std::sync::mpsc::Receiver<(usize, AnimFrame)> {
        let source = self.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut first_pass = true;
            loop {
                let Some(a) = animation(&source.raw, source.icc) else {
                    return;
                };
                let mut count = 0;
                let mut dims = None;
                for (i, res) in a.frames.enumerate() {
                    let Ok(frame) = res else { return };
                    let current = frame.buffer().dimensions();
                    if *dims.get_or_insert(current) != current {
                        return;
                    }
                    count += 1;
                    if first_pass && i == 0 {
                        continue;
                    }
                    let f = convert_frame(frame, a.transform.as_deref());
                    if tx.send((i, f)).is_err() {
                        return;
                    }
                }
                if count < 2 {
                    return;
                }
                first_pass = false;
            }
        });
        rx
    }
}

// A zero frame count denotes a streaming animation before its first complete pass.
fn decode_animation(raw: &[u8], icc: bool, limit: usize) -> Option<(ImageMeta, Vec<AnimFrame>)> {
    let a = animation(raw, icc)?;
    let mut frames = vec![];
    let mut size = 0usize;
    let mut dims = (0, 0);
    let mut alpha = false;
    let mut streaming = false;
    for res in a.frames {
        let f = res.ok()?;
        let d = f.buffer().dimensions();
        if frames.is_empty() {
            dims = d;
        }
        if d != dims {
            return None;
        }
        size = size.saturating_add(f.buffer().len());
        if !frames.is_empty() && (size > limit || frames.len() >= 1024) {
            frames.truncate(1);
            streaming = true;
            break;
        }
        let converted = convert_frame(f, a.transform.as_deref());
        alpha |= converted
            .bgra_premul
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 255);
        frames.push(converted);
    }
    if !streaming && frames.len() < 2 {
        return None;
    }
    let meta = ImageMeta {
        file_name: String::new(),
        path: PathBuf::new(),
        width: dims.0,
        height: dims.1,
        format_name: if a.format == ImageFormat::Png {
            "APNG".into()
        } else {
            format!("{:?}", a.format).to_ascii_uppercase()
        },
        file_size: raw.len() as u64,
        has_alpha: alpha || streaming,
        frame_count: if streaming { 0 } else { frames.len() },
        exif: extract_exif_summary(raw, a.description.as_deref()),
    };
    Some((meta, frames))
}
pub struct JpegPreview {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn jpeg_preview(raw: &[u8], icc: bool) -> Result<JpegPreview> {
    let (mut img, _, profile) = decode_with_wic(Path::new("preview.jpg"), raw, true)?;
    if let Some(orientation) = extract_exif_summary(raw, None)
        .orientation
        .and_then(Orientation::from_exif)
    {
        img.apply_orientation(orientation);
    }
    let (xf, _) = build_srgb_transform(profile.as_deref(), icc);
    let (width, height, _, pixels) =
        dynamic_to_premul_bgra(apply_transform_to_dynamic(img, xf.as_deref()));
    Ok(JpegPreview {
        width,
        height,
        pixels,
    })
}

/// Decodes static or animated image media with optional ICC profile conversion.
pub fn decode_media(path: &Path, enable_icc: bool, allow_animation: bool) -> Result<DecodedImage> {
    decode_with_preview(path, enable_icc, allow_animation, |_| {})
}

/// Reads only the image header to check whether its decoded BGRA8 pixel buffer
/// would exceed `max_bytes`, avoiding wasted background prefetch decodes that
/// the LRU cache would immediately discard.
pub fn exceeds_decoded_budget(path: &Path, max_bytes: usize) -> bool {
    ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .is_some_and(|(w, h)| {
            u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4) > max_bytes as u64
        })
}

pub fn decode_with_preview(
    path: &Path,
    enable_icc: bool,
    allow_animation: bool,
    preview: impl FnOnce(Arc<Vec<u8>>),
) -> Result<DecodedImage> {
    let version = FileVersion::read(path).ok();
    let raw =
        Arc::new(std::fs::read(path).with_context(|| format!("无法打开图片: {}", path.display()))?);
    let permit = DecodePermit::acquire(&raw);
    if raw.starts_with(&[0xff, 0xd8, 0xff])
        && permit.pixels >= 12_000_000
        && raw.len() <= 64 * 1024 * 1024
    {
        preview(raw.clone());
    }
    let file_size = raw.len() as u64;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Untitled")
        .to_string();

    if allow_animation
        && let Some((mut meta, frames)) = decode_animation(&raw, enable_icc, MAX_ANIM_BYTES)
    {
        meta.path = path.to_owned();
        meta.file_name = file_name;
        let stream = (meta.frame_count == 0).then_some(AnimationSource {
            raw,
            icc: enable_icc,
        });
        return Ok(DecodedImage {
            meta,
            bgra_premul: Vec::new(),
            frames,
            stream,
            version,
            icc: enable_icc,
        });
    }

    let (dyn_img, format_name, exif) = decode_dynamic_from_bytes(path, &raw, enable_icc)?;
    let (width, height, has_alpha, bytes) = dynamic_to_premul_bgra(dyn_img);

    Ok(DecodedImage {
        meta: ImageMeta {
            path: path.to_path_buf(),
            file_name,
            width,
            height,
            format_name,
            file_size,
            has_alpha,
            frame_count: 1,
            exif,
        },
        bgra_premul: bytes,
        frames: Vec::new(),
        stream: None,
        version,
        icc: enable_icc,
    })
}

pub fn decode_image(path: &Path) -> Result<DecodedImage> {
    decode_media(path, true, true)
}

fn thumb_size(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    let longest = u64::from(w.max(h)).max(1);
    let target = u64::from(max_dim.max(32)).min(longest);
    let scale = |v: u32| ((u64::from(v) * target + longest / 2) / longest).max(1) as u32;
    (scale(w), scale(h))
}

/// Decodes a compact premultiplied-BGRA thumbnail (at most `max_dim` px per side) for the filmstrip.
pub fn decode_thumbnail(path: &Path, max_dim: u32) -> Result<DecodedImage> {
    decode_thumbnail_with_options(path, max_dim, true)
}
pub fn decode_thumbnail_with_options(
    path: &Path,
    max_dim: u32,
    enable_icc: bool,
) -> Result<DecodedImage> {
    let version = FileVersion::read(path).ok();
    let raw = std::fs::read(path).with_context(|| format!("无法读取缩略图: {}", path.display()))?;
    let _permit = DecodePermit::acquire(&raw);
    let file_size = raw.len() as u64;
    let (mut dyn_img, format_name, exif) = decode_dynamic_from_bytes(path, &raw, enable_icc)?;
    let (nw, nh) = thumb_size(dyn_img.width(), dyn_img.height(), max_dim);
    // For opaque 8-bit sources reduce RGB before expanding to BGRA.
    // For transparency, premultiply first so invisible colors cannot bleed.
    if matches!(
        dyn_img,
        DynamicImage::ImageRgb8(_) | DynamicImage::ImageLuma8(_)
    ) && (dyn_img.width(), dyn_img.height()) != (nw, nh)
    {
        dyn_img = dyn_img.thumbnail_exact(nw, nh);
    }
    let (width, height, has_alpha, bytes) = dynamic_to_premul_bgra(dyn_img);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Untitled")
        .to_string();

    let image = DecodedImage {
        meta: ImageMeta {
            path: path.to_path_buf(),
            file_name,
            width,
            height,
            format_name,
            file_size,
            has_alpha,
            frame_count: 1,
            exif,
        },
        bgra_premul: bytes,
        frames: Vec::new(),
        stream: None,
        version,
        icc: enable_icc,
    };
    if (width, height) == (nw, nh) {
        Ok(image)
    } else {
        image.thumbnail(max_dim).context("无效的缩略图像素数据")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_reaches_last_frame_in_cached_and_streaming_modes() {
        let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
        for i in 0..300 {
            gif.extend_from_slice(&[
                33,
                249,
                4,
                0,
                10,
                0,
                0,
                0,
                44,
                0,
                0,
                0,
                0,
                1,
                0,
                1,
                0,
                0,
                2,
                2,
                if i % 2 == 0 { 68 } else { 76 },
                1,
                0,
            ]);
        }
        gif.push(59);
        let (m, all) = decode_animation(&gif, true, MAX_ANIM_BYTES).unwrap();
        assert_eq!(m.frame_count, 300);
        let (m, first) = decode_animation(&gif, true, 4).unwrap();
        assert_eq!(m.frame_count, 0);
        assert_eq!(first.len(), 1);
        let rx = AnimationSource {
            raw: Arc::new(gif),
            icc: true,
        }
        .play();
        for i in 1..=300 {
            let (index, frame) = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
            assert_eq!(index, i % 300);
            assert_eq!(frame.bgra_premul, all[index].bgra_premul);
            assert_eq!(frame.delay_ms, 100);
        }
    }
    #[test]
    fn jpeg_preview_uses_reduced_decoder_output() {
        let bytes = include_bytes!("../../../assets/theme-landscape.jpg");
        let preview = jpeg_preview(bytes, true).unwrap();
        assert_eq!((preview.width, preview.height), (132, 75));
        assert_eq!(preview.pixels.len(), 132 * 75 * 4);
        // Minimal EXIF APP1 with Orientation=6 (rotate 90 degrees clockwise).
        let mut rotated = bytes[..2].to_vec();
        rotated.extend_from_slice(b"\xff\xe1\0\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
        rotated.extend_from_slice(&bytes[2..]);
        let portrait = jpeg_preview(&rotated, false).unwrap();
        assert_eq!((portrait.width, portrait.height), (75, 132));
        assert!(
            preview
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
    }

    #[test]
    fn disk_and_reused_thumbnails_agree() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for name in ["theme-landscape.jpg", "logo-256.png"] {
            let path = assets.join(name);
            let full = decode_media(&path, false, true).unwrap();
            let reused = full.thumbnail(128).unwrap();
            let disk = decode_thumbnail_with_options(&path, 128, false).unwrap();
            assert_eq!(reused.pixels(), disk.pixels());
            assert_eq!(reused.meta.width, 128);
            assert_eq!(reused.meta.height, disk.meta.height);
            assert_eq!(reused.version, disk.version);
            assert!(!reused.icc);
        }
        assert_eq!(thumb_size(4000, 6000, 128), (85, 128));
        assert_eq!(thumb_size(1, 10000, 128), (1, 128));
        assert_eq!(thumb_size(4, 3, 128), (4, 3));
    }

    #[test]
    fn thumbnail_uses_premultiplied_first_frame_and_drops_animation() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-256.png");
        let mut image = decode_image(&path).unwrap();
        image.bgra_premul.clear();
        image.meta.width = 64;
        image.meta.height = 2;
        image.meta.frame_count = 2;
        let mut pixels = [255, 0, 0, 255, 0, 255, 0, 0].repeat(64);
        convert_rgba_in_place_to_premul_bgra(&mut pixels);
        image.frames = vec![
            AnimFrame {
                bgra_premul: Arc::new(pixels),
                delay_ms: 100
            };
            2
        ];
        let thumb = image.thumbnail(32).unwrap();
        assert_eq!(thumb.pixels(), [0, 0, 128, 128].repeat(32));
        assert_eq!(thumb.meta.frame_count, 1);
        assert!(thumb.frames.is_empty());
        assert!(thumb.stream.is_none());
    }

    #[test]
    fn headerless_tga_uses_extension() {
        let (img, fmt, _) = decode_dynamic_from_bytes(
            Path::new("test.TGA"),
            &[
                0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 32, 1, 2, 3,
            ],
            false,
        )
        .unwrap();
        assert_eq!(fmt, "TGA");
        assert_eq!(img.to_rgb8().into_raw(), [3, 2, 1]);
    }
    #[test]
    fn premul_bgra_conversion_exact_and_detects_opaque_alpha() {
        for c in 0u32..=255 {
            for a in 0u32..=255 {
                let exact = ((c * a + 127) / 255) as u8;
                let fast = mul_div255(c, a);
                assert!((exact as i16 - fast as i16).abs() <= 1);
            }
        }
        assert_eq!(mul_div255(255, 255), 255);
        assert_eq!(mul_div255(0, 255), 0);
        assert_eq!(mul_div255(200, 0), 0);

        let mut opaque = vec![10, 20, 30, 255, 40, 50, 60, 255];
        assert!(!convert_rgba_in_place_to_premul_bgra(&mut opaque));
        assert_eq!(opaque, vec![30, 20, 10, 255, 60, 50, 40, 255]);

        let mut semi = vec![200, 100, 50, 128, 10, 20, 30, 0];
        assert!(convert_rgba_in_place_to_premul_bgra(&mut semi));
        assert_eq!(semi[3], 128);
        assert_eq!(&semi[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn svg_vector_rendering_produces_nonempty_alpha_image() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><circle cx="16" cy="16" r="12" fill="#0284C7"/></svg>"##;
        let (img, fmt) = decode_svg(Path::new("icon.svg"), svg).unwrap();
        assert_eq!(fmt, "SVG");
        assert_eq!((img.width(), img.height()), (1024, 1024));
        let rgba = img.into_rgba8();
        let center = rgba.get_pixel(512, 512);
        assert_eq!(center.0[3], 255);
        assert!(center.0[2] > 180);
    }

    #[test]
    fn icc_display_p3_transforms_to_srgb_cleanly() {
        let p3 = ColorProfile::new_display_p3();
        assert_eq!(p3.color_space, DataColorSpace::Rgb);
        let srgb = ColorProfile::new_srgb();
        let xf = p3
            .create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgba, Default::default())
            .unwrap();
        let img =
            DynamicImage::ImageRgba8(RgbaImage::from_raw(1, 1, vec![255, 0, 0, 200]).unwrap());
        let out = apply_transform_to_dynamic(img, Some(&*xf)).into_rgba8();
        assert_eq!(out.get_pixel(0, 0).0[3], 200);
    }

    #[test]
    fn exceeds_decoded_budget_checks_header_dimensions() {
        let logo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-256.png");
        // 256 * 256 * 4 = 262_144 bytes
        assert!(!exceeds_decoded_budget(&logo, 262_144));
        assert!(exceeds_decoded_budget(&logo, 262_143));
    }
}
