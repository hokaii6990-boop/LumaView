//! Read a standard Windows CF_DIB without creating a temporary image on disk.
use crate::loader::{DecodedImage, ImageMeta};
use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::{HGLOBAL, HWND},
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_DIB,
    },
};

pub fn read_image(hwnd: HWND) -> Result<DecodedImage> {
    let bytes = unsafe {
        OpenClipboard(Some(hwnd)).context("剪贴板正在使用")?;
        let result = (|| -> Result<Vec<u8>> {
            let data = GetClipboardData(CF_DIB.0 as u32).context("剪贴板里没有位图")?;
            let h = HGLOBAL(data.0);
            let len = GlobalSize(h);
            ensure!(
                (40..=512 * 1024 * 1024).contains(&len),
                "剪贴板图片大小不支持"
            );
            let ptr = GlobalLock(h).cast::<u8>();
            ensure!(!ptr.is_null(), "读取剪贴板失败");
            let copy = std::slice::from_raw_parts(ptr, len).to_vec();
            let _ = GlobalUnlock(h);
            Ok(copy)
        })();
        let _ = CloseClipboard();
        result?
    };
    decode_dib(&bytes)
}

fn decode_dib(data: &[u8]) -> Result<DecodedImage> {
    ensure!(data.len() >= 40, "位图头不完整");
    let word = |n: usize| u32::from_le_bytes(data[n..n + 4].try_into().unwrap());
    let header = word(0) as usize;
    let width = word(4) as i32;
    let height = word(8) as i32;
    let bits = word(12) >> 16;
    let compression = word(16);
    ensure!(
        matches!(header, 40 | 52 | 56 | 108 | 124)
            && width > 0
            && height != 0
            && word(12) & 65535 == 1
            && matches!(bits, 24 | 32)
            && word(32) == 0,
        "不支持该剪贴板位图"
    );
    let mut offset = header;
    if compression == 3 {
        ensure!(
            data.len() >= 52
                && bits == 32
                && word(40) == 0xff0000
                && word(44) == 0xff00
                && word(48) == 255,
            "不支持此位图通道"
        );
        offset = offset.max(52);
    } else {
        ensure!(compression == 0, "仅支持未压缩位图");
    }
    let w = width as usize;
    let h = height.unsigned_abs() as usize;
    let step = bits as usize / 8;
    ensure!(
        w <= 65536 && h <= 65536 && w * h <= 128 * 1024 * 1024,
        "图片尺寸过大"
    );
    let stride = (w * step).next_multiple_of(4);
    ensure!(offset + stride * h <= data.len(), "位图数据不完整");
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = offset + stride * if height < 0 { y } else { h - 1 - y };
        for p in data[row..row + w * step].chunks_exact(step) {
            pixels.extend_from_slice(&[p[0], p[1], p[2], p.get(3).copied().unwrap_or(255)]);
        }
    }
    let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    let mut alpha = false;
    for p in pixels.as_chunks_mut::<4>().0 {
        if opaque {
            p[3] = 255;
        }
        let a = u16::from(p[3]);
        alpha |= a < 255;
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    Ok(DecodedImage {
        meta: ImageMeta {
            path: Default::default(),
            file_name: "剪贴板图片".into(),
            width: w as u32,
            height: h as u32,
            format_name: "DIB".into(),
            file_size: data.len() as u64,
            has_alpha: alpha,
            frame_count: 1,
            exif: Default::default(),
        },
        bgra_premul: pixels,
        frames: vec![],
        stream: None,
        version: None,
        icc: false,
    })
}

#[test]
fn clipboard_rows_padding_and_bounds() {
    let mut b = [0u8; 48];
    b[0] = 40;
    b[4] = 1;
    b[8] = 2;
    b[12] = 1;
    b[14] = 24;
    b[40] = 12;
    b[44] = 34;
    assert_eq!(
        decode_dib(&b).unwrap().pixels(),
        &[34, 0, 0, 255, 12, 0, 0, 255]
    );
    assert!(decode_dib(&b[..47]).is_err());
}
