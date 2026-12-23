use crate::model::{ColorAdjust, CropRect, EditTool, EditorSession, Snapshot};
use anyhow::{Context, Result};
use image::{ImageFormat, RgbImage, RgbaImage, codecs::jpeg::JpegEncoder};
use lumaview_image::loader::FileVersion;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_DIB;

pub struct Patch {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub fn render_preview_base_bgra(session: &EditorSession) -> Vec<u8> {
    render_region(&session.snapshot(), None).bgra
}

/// Redactions precede color correction and vector overlays in every output.
/// Include the full connected set of intersecting filters to preserve block origins and blur edges.
pub fn render_region(snapshot: &Snapshot, area: Option<CropRect>) -> Patch {
    let (x, y, width, height, mut bgra) = region_pixels(snapshot, area);
    rgba_to_bgra_premul(&mut bgra);
    Patch {
        x,
        y,
        width,
        height,
        bgra,
    }
}

pub fn export_base_rgba(snapshot: &Snapshot) -> Vec<u8> {
    let mut pixels = region_pixels(snapshot, None).4;
    if !snapshot.doc.adjust.is_neutral() {
        apply_color_adjust(&mut pixels, &snapshot.doc.adjust);
    }
    pixels
}

fn region_pixels(snapshot: &Snapshot, area: Option<CropRect>) -> (u32, u32, u32, u32, Vec<u8>) {
    let doc = &snapshot.doc;
    let frame = doc.frame;
    let full = CropRect::new((0., 0.), (frame.width as f32, frame.height as f32));
    let mut r = area.unwrap_or(full);
    if area.is_some() {
        loop {
            let start = r;
            for a in doc.annotations.iter().filter(|a| a.tool.pixels()) {
                let b = a.rect.bounds();
                if r.overlaps(b) {
                    r = r.union(b)
                }
            }
            if r == start {
                break;
            }
        }
    }
    let r = r.normalized(full.x1, full.y1);
    let (x, y) = (r.x0.floor() as u32, r.y0.floor() as u32);
    let (width, height) = (r.x1.ceil() as u32 - x, r.y1.ceil() as u32 - y);
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for j in y..y + height {
        if frame.dx == 1 {
            let start = frame.index(x, j);
            out.extend_from_slice(&snapshot.base_rgba[start..start + width as usize * 4]);
        } else {
            for i in x..x + width {
                let n = frame.index(i, j);
                out.extend_from_slice(&snapshot.base_rgba[n..n + 4]);
            }
        }
    }
    for a in doc
        .annotations
        .iter()
        .filter(|a| a.tool.pixels() && r.overlaps(a.rect.bounds()))
    {
        let b = a.rect.offset(-(x as f32), -(y as f32));
        let filter = if a.tool == EditTool::Blur {
            apply_blur_rgba
        } else {
            apply_mosaic_rgba
        };
        filter(&mut out, width, height, b, a.style.size as u32);
    }
    (x, y, width, height, out)
}

/// Composite premultiplied WIC strokes in strips. Unpainted straight-alpha RGB stays byte-exact.
pub fn composite_bgra(base: &mut [u8], ink: &[u8]) {
    for (dst, src) in base
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(ink.as_chunks::<4>().0)
    {
        let sa = src[3] as u32;
        if sa == 0 {
            continue;
        }
        let remaining = dst[3] as u32 * (255 - sa);
        let a = sa * 255 + remaining;
        for i in 0..3 {
            let color = src[2 - i] as u32 * 65025 + dst[i] as u32 * remaining;
            dst[i] = ((color + a / 2) / a).min(255) as u8;
        }
        dst[3] = ((a + 127) / 255) as u8;
    }
}

/// Flattens straight-alpha RGBA onto a crisp white matte for formats without alpha (e.g. JPEG).
pub fn flatten_rgba_on_white(rgba: &[u8], w: u32, h: u32) -> RgbImage {
    let mut rgb = vec![255u8; (w as usize) * (h as usize) * 3];
    for (dst, src) in rgb
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        let a = src[3] as u32;
        if a == 255 {
            dst[0] = src[0];
            dst[1] = src[1];
            dst[2] = src[2];
        } else if a > 0 {
            let inv = 255 - a;
            dst[0] = ((src[0] as u32 * a + 255 * inv + 127) / 255) as u8;
            dst[1] = ((src[1] as u32 * a + 255 * inv + 127) / 255) as u8;
            dst[2] = ((src[2] as u32 * a + 255 * inv + 127) / 255) as u8;
        }
    }
    RgbImage::from_raw(w, h, rgb).expect("rgb dimensions match")
}

/// Exports the edited session safely to `dest` via a temporary sibling file + rename.
/// Supports JPG (with white alpha flattening + quality), PNG, WEBP, BMP.
pub fn export_image(snapshot: &Snapshot, rgba: Vec<u8>, dest: &Path) -> Result<u64> {
    export_to(snapshot, rgba, dest, true)
}

/// A new save-as target must still be free when the background encoder finishes.
pub fn export_to(snapshot: &Snapshot, rgba: Vec<u8>, dest: &Path, replace: bool) -> Result<u64> {
    let expected = if replace && dest.try_exists()? {
        Some(FileVersion::read(dest)?)
    } else {
        None
    };
    Ok(export_checked(snapshot, rgba, dest, expected)?.0)
}

pub fn export_checked(
    snapshot: &Snapshot,
    rgba: Vec<u8>,
    dest: &Path,
    expected: Option<FileVersion>,
) -> Result<(u64, FileVersion)> {
    write_rgba(
        snapshot.doc.width,
        snapshot.doc.height,
        snapshot.jpeg_quality,
        rgba,
        dest,
        expected,
    )
}

pub(crate) fn write_rgba(
    width: u32,
    height: u32,
    quality: u8,
    rgba: Vec<u8>,
    dest: &Path,
    expected: Option<FileVersion>,
) -> Result<(u64, FileVersion)> {
    anyhow::ensure!(
        u64::from(width) * u64::from(height) == rgba.len() as u64 / 4
            && rgba.len().is_multiple_of(4)
            && !rgba.is_empty(),
        "图像尺寸不匹配"
    );
    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    anyhow::ensure!(
        matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp"),
        "请另存为 PNG、JPEG、WebP 或 BMP"
    );
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp_name = format!(
        ".{}.{}.{}.lumaview_tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("out")
    );
    let tmp_path = dest.with_file_name(tmp_name);

    let file = File::create_new(&tmp_path)
        .with_context(|| format!("创建临时文件失败: {}", dest.display()))?;
    let write_res = (|| -> Result<_> {
        let mut writer = BufWriter::new(file);
        if matches!(ext.as_str(), "jpg" | "jpeg") {
            let rgb = flatten_rgba_on_white(&rgba, width, height);
            JpegEncoder::new_with_quality(&mut writer, quality.clamp(10, 100))
                .encode_image(&rgb)?;
        } else {
            let format = match ext.as_str() {
                "webp" => ImageFormat::WebP,
                "bmp" => ImageFormat::Bmp,
                _ => ImageFormat::Png,
            };
            let img = RgbaImage::from_raw(width, height, rgba).context("构建导出图像缓冲区失败")?;
            img.write_to(&mut writer, format)?;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        let bytes = writer.get_ref().metadata()?.len();
        drop(writer);
        // Serialize final check + rename across editors, without serializing encoders.
        static COMMIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _lock = COMMIT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = expected {
            anyhow::ensure!(
                FileVersion::read(dest).ok() == Some(v),
                "目标已变化，请另存为新文件"
            );
            std::fs::rename(&tmp_path, dest)?;
        } else {
            lumaview_core::paths::move_without_replace(&tmp_path, dest)?;
        }
        Ok((bytes, FileVersion::read(dest)?))
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res
}

/// Copies the live baked edited image directly to the Windows clipboard (CF_DIB).
pub fn copy_rgba_to_clipboard(
    hwnd: HWND,
    session: &crate::model::Document,
    rgba: &[u8],
) -> Result<()> {
    let w = session.width;
    let h = session.height;
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let pixel_bytes = (w as usize) * (h as usize) * 4;
    anyhow::ensure!(pixel_bytes == rgba.len(), "剪贴板像素长度无效");
    let total_size = header_size + pixel_bytes;

    let header = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: w as i32,
        biHeight: -(h as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: pixel_bytes as u32,
        ..Default::default()
    };

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size).context("GlobalAlloc failed")?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            anyhow::bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(
            &header as *const BITMAPINFOHEADER as *const u8,
            ptr,
            header_size,
        );
        let dst = std::slice::from_raw_parts_mut(ptr.add(header_size), pixel_bytes);
        write_dib_pixels(dst, rgba);
        let _ = GlobalUnlock(hmem);

        if let Err(err) = OpenClipboard(Some(hwnd)) {
            let _ = GlobalFree(Some(hmem));
            return Err(err).context("OpenClipboard failed");
        }
        let res =
            EmptyClipboard().and_then(|_| SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(hmem.0))));
        let _ = CloseClipboard();
        if let Err(err) = res {
            let _ = GlobalFree(Some(hmem));
            return Err(err).context("SetClipboardData failed");
        }
    }
    Ok(())
}

fn write_dib_pixels(dst: &mut [u8], rgba: &[u8]) {
    for (d, s) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        *d = [s[2], s[1], s[0], s[3]];
    }
}

fn rgba_to_bgra_premul(bytes: &mut [u8]) {
    for px in bytes.as_chunks_mut::<4>().0 {
        let r = px[0] as u32;
        let g = px[1] as u32;
        let b = px[2] as u32;
        let a = px[3] as u32;
        if a == 255 {
            px[0] = b as u8;
            px[1] = g as u8;
            px[2] = r as u8;
        } else if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else {
            px[0] = ((b * a + 127) / 255) as u8;
            px[1] = ((g * a + 127) / 255) as u8;
            px[2] = ((r * a + 127) / 255) as u8;
        }
    }
}

/// Applies `ColorAdjust` using the exact same 5x4 matrix used by GPU `CLSID_D2D1ColorMatrix`.
pub fn apply_color_adjust(rgba: &mut [u8], adj: &ColorAdjust) {
    let m = adj.to_matrix_5x4();
    for px in rgba.as_chunks_mut::<4>().0 {
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;

        let ro = (r * m[0] + g * m[4] + b * m[8] + m[16]).clamp(0.0, 1.0);
        let go = (r * m[1] + g * m[5] + b * m[9] + m[17]).clamp(0.0, 1.0);
        let bo = (r * m[2] + g * m[6] + b * m[10] + m[18]).clamp(0.0, 1.0);

        px[0] = (ro * 255.0 + 0.5) as u8;
        px[1] = (go * 255.0 + 0.5) as u8;
        px[2] = (bo * 255.0 + 0.5) as u8;
    }
}

fn apply_mosaic_rgba(rgba: &mut [u8], w: u32, h: u32, rect: CropRect, block: u32) {
    let CropRect { x0, y0, x1, y1 } = rect;
    let l = (x0.min(x1) as i32).clamp(0, w as i32);
    let r = (x0.max(x1) as i32).clamp(0, w as i32);
    let t = (y0.min(y1) as i32).clamp(0, h as i32);
    let b = (y0.max(y1) as i32).clamp(0, h as i32);
    if r <= l || b <= t {
        return;
    }
    let bs = (block as i32).max(2);
    let mut by = t;
    while by < b {
        let ye = (by + bs).min(b);
        let mut bx = l;
        while bx < r {
            let xe = (bx + bs).min(r);
            let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
            for y in by..ye {
                for x in bx..xe {
                    let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                    sr += rgba[idx] as u64;
                    sg += rgba[idx + 1] as u64;
                    sb += rgba[idx + 2] as u64;
                    cnt += 1;
                }
            }
            {
                // Each tile is nonempty by the loop bounds.
                let (ar, ag, ab) = ((sr / cnt) as u8, (sg / cnt) as u8, (sb / cnt) as u8);
                for y in by..ye {
                    for x in bx..xe {
                        let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                        rgba[idx] = ar;
                        rgba[idx + 1] = ag;
                        rgba[idx + 2] = ab;
                    }
                }
            }
            bx += bs;
        }
        by += bs;
    }
}

/// Fast O(W*H) 3-pass separable sliding-window Gaussian approximation blur.
pub fn apply_blur_rgba(rgba: &mut [u8], w: u32, h: u32, rect: CropRect, radius: u32) {
    let CropRect { x0, y0, x1, y1 } = rect;
    let l = (x0.min(x1) as i32).clamp(0, w as i32);
    let r = (x0.max(x1) as i32).clamp(0, w as i32);
    let t = (y0.min(y1) as i32).clamp(0, h as i32);
    let b = (y0.max(y1) as i32).clamp(0, h as i32);
    let rw = (r - l) as usize;
    let rh = (b - t) as usize;
    if rw < 2 || rh < 2 {
        return;
    }

    let rad = (radius as i32).clamp(1, 64) as usize;
    let mut cur = vec![0u8; rw * rh * 3];
    let mut tmp = vec![0u8; rw * rh * 3];

    for y in 0..rh {
        let src_row = (t as usize + y) * (w as usize) + l as usize;
        for x in 0..rw {
            let s = (src_row + x) * 4;
            let d = (y * rw + x) * 3;
            cur[d] = rgba[s];
            cur[d + 1] = rgba[s + 1];
            cur[d + 2] = rgba[s + 2];
        }
    }

    // 3 passes of sliding-window box blur converge smoothly to true Gaussian blur in O(rw * rh).
    for _ in 0..3 {
        // Horizontal sliding window: cur -> tmp
        for y in 0..rh {
            let row_off = y * rw;
            let win = (rad * 2 + 1) as u32;
            let first = row_off * 3;
            let last = (row_off + rw - 1) * 3;

            let (mut sr, mut sg, mut sb) = (
                cur[first] as u32 * (rad as u32 + 1),
                cur[first + 1] as u32 * (rad as u32 + 1),
                cur[first + 2] as u32 * (rad as u32 + 1),
            );
            for kx in 1..=rad {
                let idx = (row_off + kx.min(rw - 1)) * 3;
                sr += cur[idx] as u32;
                sg += cur[idx + 1] as u32;
                sb += cur[idx + 2] as u32;
            }

            for x in 0..rw {
                let dst = (row_off + x) * 3;
                tmp[dst] = (sr / win) as u8;
                tmp[dst + 1] = (sg / win) as u8;
                tmp[dst + 2] = (sb / win) as u8;

                let rem_i = if x <= rad {
                    first
                } else {
                    (row_off + x - rad) * 3
                };
                let add_i = if x + rad + 1 >= rw {
                    last
                } else {
                    (row_off + x + rad + 1) * 3
                };
                sr = sr + cur[add_i] as u32 - cur[rem_i] as u32;
                sg = sg + cur[add_i + 1] as u32 - cur[rem_i + 1] as u32;
                sb = sb + cur[add_i + 2] as u32 - cur[rem_i + 2] as u32;
            }
        }

        // Vertical sliding window: tmp -> cur
        for x in 0..rw {
            let win = (rad * 2 + 1) as u32;
            let first = x * 3;
            let last = ((rh - 1) * rw + x) * 3;

            let (mut sr, mut sg, mut sb) = (
                tmp[first] as u32 * (rad as u32 + 1),
                tmp[first + 1] as u32 * (rad as u32 + 1),
                tmp[first + 2] as u32 * (rad as u32 + 1),
            );
            for ky in 1..=rad {
                let idx = (ky.min(rh - 1) * rw + x) * 3;
                sr += tmp[idx] as u32;
                sg += tmp[idx + 1] as u32;
                sb += tmp[idx + 2] as u32;
            }

            for y in 0..rh {
                let dst = (y * rw + x) * 3;
                cur[dst] = (sr / win) as u8;
                cur[dst + 1] = (sg / win) as u8;
                cur[dst + 2] = (sb / win) as u8;

                let rem_i = if y <= rad {
                    first
                } else {
                    ((y - rad) * rw + x) * 3
                };
                let add_i = if y + rad + 1 >= rh {
                    last
                } else {
                    ((y + rad + 1) * rw + x) * 3
                };
                sr = sr + tmp[add_i] as u32 - tmp[rem_i] as u32;
                sg = sg + tmp[add_i + 1] as u32 - tmp[rem_i + 1] as u32;
                sb = sb + tmp[add_i + 2] as u32 - tmp[rem_i + 2] as u32;
            }
        }
    }

    for y in 0..rh {
        let dst_row = (t as usize + y) * (w as usize) + l as usize;
        for x in 0..rw {
            let s = (y * rw + x) * 3;
            let d = (dst_row + x) * 4;
            rgba[d] = cur[s];
            rgba[d + 1] = cur[s + 1];
            rgba[d + 2] = cur[s + 2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ColorPreset;

    #[test]
    fn clipboard_dib_matches_straight_alpha_export() {
        let mut pixels = [23, 46, 99, 2, 100, 100, 100, 255];
        composite_bgra(&mut pixels, &[0, 0, 0, 0, 0, 0, 128, 128]);
        assert_eq!(pixels, [23, 46, 99, 2, 178, 50, 50, 255]);
        let mut dib = [0; 8];
        write_dib_pixels(&mut dib, &pixels);
        assert_eq!(dib, [99, 46, 23, 2, 50, 50, 178, 255]);
    }

    #[test]
    fn color_matrix_matches_reference_color_adjust() {
        let mut adj = ColorAdjust::default();
        adj.apply_preset(ColorPreset::Vivid);
        adj.brightness = 0.12;
        adj.contrast = 0.25;
        adj.saturation = -0.30;
        adj.warmth = 0.40;

        let mut buf = vec![120, 80, 200, 255, 10, 240, 30, 128];
        apply_color_adjust(&mut buf, &adj);

        // Reference calculation
        let b_add = adj.brightness * 255.0;
        let c_fac = (1.0 + adj.contrast).max(0.05);
        let s_fac = (1.0 + adj.saturation).max(0.0);
        let warm_r = adj.warmth * 34.0;
        let warm_b = -adj.warmth * 34.0;

        let mut r = 120.0 + b_add + warm_r;
        let mut g = 80.0 + b_add;
        let mut b = 200.0 + b_add + warm_b;
        r = (r - 128.0) * c_fac + 128.0;
        g = (g - 128.0) * c_fac + 128.0;
        b = (b - 128.0) * c_fac + 128.0;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = (luma + (r - luma) * s_fac).clamp(0.0, 255.0);
        g = (luma + (g - luma) * s_fac).clamp(0.0, 255.0);
        b = (luma + (b - luma) * s_fac).clamp(0.0, 255.0);

        assert!((buf[0] as i32 - r.round() as i32).abs() <= 1);
        assert!((buf[1] as i32 - g.round() as i32).abs() <= 1);
        assert!((buf[2] as i32 - b.round() as i32).abs() <= 1);
        assert_eq!(buf[3], 255);
        assert_eq!(buf[7], 128);
    }

    #[test]
    fn jpeg_white_matte_flattening_preserves_white_not_black() {
        let rgba = vec![0, 0, 0, 0, 200, 100, 50, 255];
        let rgb = flatten_rgba_on_white(&rgba, 2, 1);
        assert_eq!(rgb.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(rgb.get_pixel(1, 0).0, [200, 100, 50]);
    }

    #[test]
    fn sliding_window_gaussian_blur_smooths_edge_without_overflow() {
        let w = 20u32;
        let h = 20u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 10..w {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = 255;
            }
        }
        apply_blur_rgba(&mut rgba, w, h, CropRect::new((2., 2.), (18., 18.)), 4);
        let mid_left = rgba[(10 * w as usize + 8) * 4];
        let mid_right = rgba[(10 * w as usize + 11) * 4];
        assert!(mid_left > 0 && mid_left < 200);
        assert!(mid_right > mid_left);
    }
}

#[test]
fn overwrite_rejects_changed_destination_and_leaves_no_staging_file() {
    let dir = std::env::temp_dir().join(format!("lumaview-conflict-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("photo.jpg");
    let snap = EditorSession::new(file.clone(), 1, 1, vec![1, 2, 3, 255]).snapshot();
    let (_, original) = export_checked(&snap, vec![1, 2, 3, 255], &file, None).unwrap();
    std::fs::write(&file, b"other edit").unwrap();
    assert!(export_checked(&snap, vec![4, 5, 6, 255], &file, Some(original)).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"other edit");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
