//! Non-destructive, aspect-preserving image export for current views and batches.
use anyhow::{Context, Result, ensure};
use image::{RgbaImage, imageops};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Original,
    Longest,
    Width,
    Height,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Bmp,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub format: Format,
    pub size: Size,
    pub value: u32,
    pub quality: u8,
}

impl Options {
    pub fn validate(&self) -> Result<()> {
        match self.size {
            Size::Original => {}
            Size::Percent => ensure!((1..=400).contains(&self.value), "比例范围为 1 至 400%"),
            _ => ensure!(
                (1..=32768).contains(&self.value),
                "尺寸范围为 1 至 32768 像素"
            ),
        }
        Ok(())
    }

    pub fn dimensions(&self, w: u32, h: u32) -> Result<(u32, u32)> {
        ensure!(w > 0 && h > 0, "原图尺寸无效");
        self.validate()?;
        let v = self.value;
        let (nw, nh) = if self.size == Size::Original {
            (u64::from(w), u64::from(h))
        } else {
            let (num, den) = match self.size {
                Size::Original => unreachable!(),
                Size::Longest => (v.min(w.max(h)), w.max(h)),
                Size::Width => (v, w),
                Size::Height => (v, h),
                Size::Percent => (v, 100),
            };
            let scale = |n: u32| {
                ((u64::from(n) * u64::from(num) + u64::from(den) / 2) / u64::from(den)).max(1)
            };
            (scale(w), scale(h))
        };
        ensure!(
            nw.max(nh) <= 32768 && nw * nh <= 64_000_000,
            "输出尺寸超出上限，请减小目标尺寸"
        );
        if nw == u64::from(w) && nh == u64::from(h) {
            return Ok((w, h));
        }
        // The separable resize filter allocates an intermediate f32 RGBA strip.
        ensure!(
            u64::from(w) * nh <= 64_000_000,
            "缩放所需内存过大，请减小目标尺寸"
        );
        Ok((nw as u32, nh as u32))
    }

    pub fn write_copy(
        &self,
        src: &Path,
        dir: &Path,
        w: u32,
        h: u32,
        pixels: Vec<u8>,
    ) -> Result<(PathBuf, u64)> {
        let (nw, nh) = self.dimensions(w, h)?;
        let pixels = if (nw, nh) == (w, h) {
            pixels
        } else {
            resize(w, h, pixels, nw, nh)?
        };
        let stem = src.file_stem().unwrap_or_default().to_string_lossy();
        let stem = if stem.is_empty() { "图片" } else { &stem };
        let ext = self.format.extension();
        for n in 1..=100_000 {
            let name = if n == 1 {
                format!("{stem}_export.{ext}")
            } else {
                format!("{stem}_export_{n}.{ext}")
            };
            let path = dir.join(name);
            if path.try_exists()? {
                continue;
            }
            // Even if a competing writer wins after the check, the final move cannot replace it.
            let (bytes, _) =
                crate::pipeline::write_rgba(nw, nh, self.quality, pixels, &path, None)?;
            return Ok((path, bytes));
        }
        anyhow::bail!("同名文件过多，请更换目录")
    }
}

fn resize(w: u32, h: u32, pixels: Vec<u8>, nw: u32, nh: u32) -> Result<Vec<u8>> {
    let mut src = RgbaImage::from_raw(w, h, pixels).context("像素长度无效")?;
    // Filter premultiplied colors so transparent backgrounds cannot tint edges.
    for px in src.pixels_mut() {
        let a = u16::from(px[3]);
        if a != 255 {
            for c in &mut px.0[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    let mut dst = imageops::resize(&src, nw, nh, imageops::FilterType::Triangle);
    for px in dst.pixels_mut() {
        let a = u16::from(px[3]);
        if a != 255 {
            for c in &mut px.0[..3] {
                *c = (u16::from(*c) * 255 + a / 2)
                    .checked_div(a)
                    .unwrap_or(0)
                    .min(255) as u8;
            }
        }
    }
    Ok(dst.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn options(size: Size, value: u32) -> Options {
        Options {
            size,
            value,
            format: Format::Png,
            quality: 92,
        }
    }

    #[test]
    fn dimensions_round_and_constrain_real_aspect_ratios() {
        let longest = options(Size::Longest, 1920);
        assert_eq!(longest.dimensions(4000, 3000).unwrap(), (1920, 1440));
        assert_eq!(longest.dimensions(3000, 4000).unwrap(), (1440, 1920));
        assert_eq!(longest.dimensions(640, 480).unwrap(), (640, 480));
        assert_eq!(
            options(Size::Width, 12000).dimensions(4, 1).unwrap(),
            (12000, 3000)
        );
        assert_eq!(
            options(Size::Height, 100).dimensions(5, 3).unwrap(),
            (167, 100)
        );
        assert_eq!(
            options(Size::Percent, 1).dimensions(49, 150).unwrap(),
            (1, 2)
        );
        assert!(options(Size::Percent, 401).validate().is_err());
        assert!(options(Size::Height, 0).validate().is_err());
        assert!(options(Size::Width, 32769).validate().is_err());
        assert!(options(Size::Width, 10000).dimensions(500, 500).is_err());
        assert!(options(Size::Width, 100).dimensions(1, 30000).is_err());
        assert!(
            options(Size::Original, 1920)
                .dimensions(8001, 8001)
                .is_err()
        );
        assert!(
            options(Size::Original, 1920)
                .dimensions(32769, 100)
                .is_err()
        );
        assert!(options(Size::Percent, 100).dimensions(8001, 8001).is_err());
        assert!(options(Size::Percent, 100).dimensions(32769, 100).is_err());
        assert_eq!(
            options(Size::Original, 1920)
                .dimensions(8000, 8000)
                .unwrap(),
            (8000, 8000)
        );
        assert!(longest.dimensions(0, 100).is_err());
    }

    #[test]
    fn transparent_neighbors_do_not_bleed_color_on_resize() {
        let result = resize(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0], 1, 1).unwrap();
        assert_eq!(result, [255, 0, 0, 128]);
        assert_eq!(resize(1, 1, vec![10, 20, 30, 0], 1, 2).unwrap(), [0; 8]);
    }

    #[test]
    fn copies_round_trip_all_formats_and_keep_existing_files() {
        let dir = std::env::temp_dir().join(format!("lv-export-formats-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("风景.png");
        let first = dir.join("风景_export.png");
        fs::write(&src, b"original").unwrap();
        fs::write(&first, b"existing").unwrap();
        for fmt in [Format::Png, Format::Jpeg, Format::Bmp, Format::Webp] {
            let opt = Options {
                format: fmt,
                ..options(Size::Percent, 50)
            };
            let (file, len) = opt
                .write_copy(&src, &dir, 8, 4, vec![0; 8 * 4 * 4])
                .unwrap();
            assert_eq!(fs::metadata(&file).unwrap().len(), len);
            if fmt == Format::Png {
                assert_eq!(file, dir.join("风景_export_2.png"));
            }
            let image = image::open(&file).unwrap().into_rgba8();
            assert_eq!(image.dimensions(), (4, 2));
            if fmt == Format::Jpeg {
                assert!(image.as_raw().iter().all(|v| *v >= 250));
            }
            fs::remove_file(file).unwrap();
        }
        assert_eq!(fs::read(&src).unwrap(), b"original");
        assert_eq!(fs::read(&first).unwrap(), b"existing");
        fs::remove_file(src).unwrap();
        fs::remove_file(first).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
