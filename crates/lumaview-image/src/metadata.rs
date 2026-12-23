use exif::{In, Reader, Tag, Value};
use std::io::Cursor;

/// Compact EXIF & color metadata summary displayed in the viewer Info drawer (`I`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExifSummary {
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub exposure: Option<String>,
    pub taken_at: Option<String>,
    pub color_space: Option<String>,
    pub software: Option<String>,
    pub orientation: Option<u8>,
}

impl ExifSummary {
    pub fn is_empty(&self) -> bool {
        self.camera.is_none()
            && self.lens.is_none()
            && self.exposure.is_none()
            && self.taken_at.is_none()
            && self.color_space.is_none()
            && self.software.is_none()
    }
}

fn clean_ascii(raw: &str) -> Option<String> {
    let s = raw.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '"');
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn field_text(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let f = exif.get_field(tag, In::PRIMARY)?;
    clean_ascii(&f.display_value().to_string())
}

fn format_exposure(exif: &exif::Exif) -> Option<String> {
    let mut parts = Vec::new();

    if let Some(f) = exif.get_field(Tag::ExposureTime, In::PRIMARY) {
        if let Value::Rational(ref v) = f.value
            && let Some(r) = v.first()
            && r.denom > 0
            && r.num > 0
        {
            if r.num >= r.denom {
                let sec = r.num as f64 / r.denom as f64;
                if (sec - sec.round()).abs() < 0.05 {
                    parts.push(format!("{:.0}s", sec));
                } else {
                    parts.push(format!("{sec:.1}s"));
                }
            } else {
                let denom = (r.denom as f64 / r.num as f64).round() as u64;
                parts.push(format!("1/{denom}s"));
            }
        } else if let Some(s) = clean_ascii(&f.display_value().with_unit(exif).to_string()) {
            parts.push(s);
        }
    }

    if let Some(f) = exif.get_field(Tag::FNumber, In::PRIMARY)
        && let Value::Rational(ref v) = f.value
        && let Some(r) = v.first()
        && r.denom > 0
    {
        let fn_val = r.num as f64 / r.denom as f64;
        if (fn_val - fn_val.round()).abs() < 0.05 {
            parts.push(format!("f/{:.0}", fn_val));
        } else {
            parts.push(format!("f/{fn_val:.1}"));
        }
    }

    if let Some(f) = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY)
        && let Some(iso) = f.value.get_uint(0)
    {
        parts.push(format!("ISO {iso}"));
    }

    if let Some(f) = exif
        .get_field(Tag::FocalLength, In::PRIMARY)
        .or_else(|| exif.get_field(Tag::FocalLengthIn35mmFilm, In::PRIMARY))
    {
        if let Value::Rational(ref v) = f.value
            && let Some(r) = v.first()
            && r.denom > 0
        {
            let fl = r.num as f64 / r.denom as f64;
            if (fl - fl.round()).abs() < 0.05 {
                parts.push(format!("{:.0}mm", fl));
            } else {
                parts.push(format!("{fl:.1}mm"));
            }
        } else if let Some(mm) = f.value.get_uint(0) {
            parts.push(format!("{mm}mm"));
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// Read only EXIF metadata, without decoding pixels. DateTime is the file's
/// modification time in EXIF, so it is not a substitute for DateTimeOriginal.
pub fn capture_time(path: &std::path::Path) -> Option<[u16; 6]> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "jpe" | "dng" | "tif" | "tiff" | "png" | "webp" | "heic" | "heif" | "avif"
    ) {
        return None;
    }
    let mut file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let exif = Reader::new().read_from_container(&mut file).ok()?;
    let Value::Ascii(values) = &exif.get_field(Tag::DateTimeOriginal, In::PRIMARY)?.value else {
        return None;
    };
    let d = exif::DateTime::from_ascii(values.first()?).ok()?;
    (d.year > 0
        && (1..=12).contains(&d.month)
        && (1..=31).contains(&d.day)
        && d.hour < 24
        && d.minute < 60
        && d.second < 61)
        .then_some([
            d.year,
            d.month.into(),
            d.day.into(),
            d.hour.into(),
            d.minute.into(),
            d.second.into(),
        ])
}

/// Parses EXIF fields cleanly from already-loaded file bytes (zero extra disk I/O).
pub fn extract_exif_summary(raw_bytes: &[u8], icc_desc: Option<&str>) -> ExifSummary {
    let mut summary = ExifSummary {
        color_space: icc_desc.and_then(clean_ascii),
        ..Default::default()
    };

    let Ok(exif) = Reader::new().read_from_container(&mut Cursor::new(raw_bytes)) else {
        return summary;
    };

    let make = field_text(&exif, Tag::Make);
    let model = field_text(&exif, Tag::Model);
    summary.camera = match (make, model) {
        (Some(mk), Some(md)) => {
            if md
                .to_ascii_lowercase()
                .starts_with(&mk.to_ascii_lowercase())
            {
                Some(md)
            } else {
                Some(format!("{mk} {md}"))
            }
        }
        (Some(mk), None) => Some(mk),
        (None, Some(md)) => Some(md),
        (None, None) => None,
    };

    summary.lens = field_text(&exif, Tag::LensModel);
    summary.exposure = format_exposure(&exif);
    summary.taken_at =
        field_text(&exif, Tag::DateTimeOriginal).or_else(|| field_text(&exif, Tag::DateTime));
    summary.software = field_text(&exif, Tag::Software);

    if let Some(ori) = exif.get_field(Tag::Orientation, In::PRIMARY)
        && let Some(v) = ori.value.get_uint(0)
        && (1..=8).contains(&v)
    {
        summary.orientation = Some(v as u8);
    }

    if summary.color_space.is_none()
        && let Some(cs) = exif.get_field(Tag::ColorSpace, In::PRIMARY)
        && let Some(v) = cs.value.get_uint(0)
    {
        summary.color_space = match v {
            1 => Some("sRGB".to_string()),
            0xFFFF => Some("未校准 / 广色域".to_string()),
            _ => None,
        };
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_ascii_and_icc_fallback_work() {
        let s = extract_exif_summary(b"not-an-image", Some("  \"Display P3\" \0"));
        assert_eq!(s.color_space.as_deref(), Some("Display P3"));
        assert!(s.camera.is_none());
        assert!(!s.is_empty());

        let empty = extract_exif_summary(b"", None);
        assert!(empty.is_empty());
    }
}
