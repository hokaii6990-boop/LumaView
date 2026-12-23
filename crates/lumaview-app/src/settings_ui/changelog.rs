//! Compile-time parser for the repository's git-cliff generated CHANGELOG.md.
use std::sync::OnceLock;

const RAW_CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Feat,
    Fix,
    Perf,
    Refactor,
    Docs,
    Chore,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogItem {
    pub scope: Option<String>,
    pub text: String,
    pub hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogGroup {
    pub kind: ChangeKind,
    pub label: String,
    pub items: Vec<ChangelogItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogRelease {
    pub version: String,
    pub date: String,
    pub groups: Vec<ChangelogGroup>,
}

pub fn releases() -> &'static [ChangelogRelease] {
    static CACHE: OnceLock<Vec<ChangelogRelease>> = OnceLock::new();
    CACHE.get_or_init(|| parse_changelog(RAW_CHANGELOG))
}

fn classify_group(raw: &str) -> (ChangeKind, String) {
    let cleaned = raw
        .trim_start_matches(|c: char| {
            !c.is_alphanumeric() && !('\u{4e00}'..='\u{9fff}').contains(&c)
        })
        .trim();
    let label = if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned.to_string()
    };
    let kind = if label.contains("新功能") || label.eq_ignore_ascii_case("feat") {
        ChangeKind::Feat
    } else if label.contains("修复") || label.eq_ignore_ascii_case("fix") {
        ChangeKind::Fix
    } else if label.contains("性能") || label.eq_ignore_ascii_case("perf") {
        ChangeKind::Perf
    } else if label.contains("重构") || label.eq_ignore_ascii_case("refactor") {
        ChangeKind::Refactor
    } else if label.contains("文档") || label.eq_ignore_ascii_case("docs") {
        ChangeKind::Docs
    } else if label.contains("工程") || label.contains("构建") {
        ChangeKind::Chore
    } else {
        ChangeKind::Other
    };
    (kind, label)
}

fn parse_release_heading(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim();
    let inner = rest.strip_prefix('[')?;
    let (ver, after) = inner.split_once(']')?;
    let version = ver.trim().trim_start_matches('v').to_string();
    if version.is_empty() {
        return None;
    }
    let date = after
        .trim()
        .strip_prefix('-')
        .map(|d| d.trim().to_string())
        .unwrap_or_default();
    Some((version, date))
}

fn parse_item(line: &str) -> ChangelogItem {
    let mut body = line.trim();
    let mut scope = None;

    if let Some(after_start) = body.strip_prefix("**")
        && let Some((sc, rest)) = after_start.split_once("**:")
    {
        let sc = sc.trim();
        if !sc.is_empty() {
            scope = Some(sc.to_string());
            body = rest.trim();
        }
    }

    let mut hash = None;
    if let Some(stripped) = body.strip_suffix(')')
        && let Some((text_part, candidate)) = stripped.rsplit_once('(')
    {
        let cand = candidate.trim();
        if (7..=12).contains(&cand.len()) && cand.bytes().all(|b| b.is_ascii_hexdigit()) {
            hash = Some(cand.to_ascii_lowercase());
            body = text_part.trim();
        }
    }

    ChangelogItem {
        scope,
        text: body.to_string(),
        hash,
    }
}

pub fn parse_changelog(md: &str) -> Vec<ChangelogRelease> {
    let mut out: Vec<ChangelogRelease> = Vec::new();
    for raw_line in md.lines() {
        let line = raw_line.trim();
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some((version, date)) = parse_release_heading(heading) {
                out.push(ChangelogRelease {
                    version,
                    date,
                    groups: Vec::new(),
                });
            }
            continue;
        }
        if let Some(group_raw) = line.strip_prefix("### ") {
            if let Some(rel) = out.last_mut() {
                let (kind, label) = classify_group(group_raw);
                rel.groups.push(ChangelogGroup {
                    kind,
                    label,
                    items: Vec::new(),
                });
            }
            continue;
        }
        if let Some(item_raw) = line.strip_prefix("- ")
            && let Some(rel) = out.last_mut()
        {
            if rel.groups.is_empty() {
                rel.groups.push(ChangelogGroup {
                    kind: ChangeKind::Other,
                    label: "变更".into(),
                    items: Vec::new(),
                });
            }
            rel.groups
                .last_mut()
                .unwrap()
                .items
                .push(parse_item(item_raw));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_embedded_repo_changelog() {
        let list = releases();
        assert!(!list.is_empty());
        assert_eq!(list[0].version, env!("CARGO_PKG_VERSION"));
        let v0111 = list.iter().find(|r| r.version == "0.11.1").unwrap();
        assert_eq!(v0111.date, "2026-12-23");
        assert_eq!(v0111.groups[0].kind, ChangeKind::Feat);
        assert_eq!(v0111.groups[0].label, "新功能");
        let item = &v0111.groups[0].items[0];
        assert_eq!(item.scope.as_deref(), Some("ui"));
        assert_eq!(item.hash.as_deref(), Some("79d9ad9"));
        assert!(item.text.contains("顶栏融合视觉"));
    }

    #[test]
    fn handles_varied_groups_and_items() {
        let sample = "\
# 更新日志
## [未发布]
### 🐛 问题修复
- **decode**: 修复大图解码 (abc1234)
- 无作用域修复
### ⚡ 性能优化
- **gpu**: 减少重绘 (deadbeef01)
## [v0.9.0] - 2026-01-01
- 直接条目 (1234567)
";
        let list = parse_changelog(sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version, "未发布");
        assert_eq!(list[0].date, "");
        assert_eq!(list[0].groups[0].kind, ChangeKind::Fix);
        assert_eq!(list[0].groups[0].items[0].scope.as_deref(), Some("decode"));
        assert_eq!(list[0].groups[0].items[0].hash.as_deref(), Some("abc1234"));
        assert_eq!(list[0].groups[0].items[1].scope, None);
        assert_eq!(list[0].groups[0].items[1].hash, None);
        assert_eq!(list[0].groups[1].kind, ChangeKind::Perf);
        assert_eq!(list[1].version, "0.9.0");
        assert_eq!(list[1].groups[0].kind, ChangeKind::Other);
    }
}
