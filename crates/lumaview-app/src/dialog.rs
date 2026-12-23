use crate::{dialog_ui::FieldLayout, studio::text_selection, ui::UiAction, window::ViewerWindow};
use lumaview_editor::TextEdit;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

/// Resume precisely the operation that requested permission to discard edits.
pub enum Leave {
    ExitEditor,
    CloseWindow,
    OpenDropped(Vec<PathBuf>),
}

pub enum Prompt {
    Export(Box<crate::export::Panel>),
    Rename(NameField),
    Replace {
        dest: PathBuf,
        original: bool,
        expected: lumaview_image::loader::FileVersion,
    },
    Discard(Leave),
    Recycle(PathBuf),
}

pub struct Dialog {
    pub prompt: Prompt,
    pub focus: UiAction,
}

impl Dialog {
    pub fn new(prompt: Prompt) -> Self {
        let focus = if let Prompt::Export(p) = &prompt {
            UiAction::Export(if p.current.is_some() {
                crate::export::Action::Start
            } else {
                crate::export::Action::Files
            })
        } else if matches!(prompt, Prompt::Rename(_)) {
            UiAction::DialogInput
        } else {
            UiAction::DialogConfirm
        };
        Self { prompt, focus }
    }

    pub fn tab(&mut self, reverse: bool) {
        use UiAction::*;
        self.end_selection();
        let order = [DialogInput, DialogCancel, DialogConfirm];
        let start = usize::from(!matches!(self.prompt, Prompt::Rename(_)));
        let choices = &order[start..];
        let i = choices.iter().position(|&a| a == self.focus).unwrap_or(0);
        let step = if reverse { choices.len() - 1 } else { 1 };
        self.focus = choices[(i + step) % choices.len()];
    }

    pub fn input(&mut self) -> Option<&mut NameField> {
        match &mut self.prompt {
            Prompt::Rename(field) if self.focus == UiAction::DialogInput => Some(field),
            _ => None,
        }
    }

    pub fn end_selection(&mut self) {
        if let Prompt::Rename(field) = &mut self.prompt
            && std::mem::take(&mut field.selecting)
        {
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            }
        }
    }
}

impl ViewerWindow {
    pub fn show_dialog(&mut self, prompt: Prompt) {
        self.context_menu = None;
        self.pixel_probe = None;
        self.hovered = UiAction::None;
        self.pending_surrogate = None;
        self.toast = None;
        self.dialog = Some(Dialog::new(prompt));
    }

    pub fn take_dialog(&mut self) -> Option<Dialog> {
        self.hovered = UiAction::None;
        self.pending_surrogate = None;
        let mut dialog = self.dialog.take()?;
        dialog.end_selection();
        Some(dialog)
    }
}

pub struct NameField {
    pub source: PathBuf,
    pub text: String,
    pub suffix: String,
    pub selection: TextEdit,
    pub error: Option<&'static str>,
    pub layout: RefCell<Option<FieldLayout>>,
    pub selecting: bool,
}

impl NameField {
    pub fn new(source: &Path) -> Option<Self> {
        let text = source.file_stem()?.to_str()?.to_owned();
        let suffix = source.file_name()?.to_str()?[text.len()..].to_owned();
        Some(Self {
            source: source.to_owned(),
            selection: TextEdit {
                anchor: 0,
                cursor: text.len(),
            },
            text,
            suffix,
            error: None,
            layout: RefCell::default(),
            selecting: false,
        })
    }

    pub fn insert(&mut self, value: &str) {
        let range = self.selection.range();
        if value.chars().any(char::is_control) {
            self.error = Some("文件名不能包含换行或控制字符");
            return;
        }
        if self.text.len() - range.len() + value.len() > 1024 {
            self.error = Some("文件名过长，请缩短后重试");
            return;
        }
        self.error = None;
        let cursor = range.start + value.len();
        self.text.replace_range(range, value);
        self.selection = TextEdit {
            anchor: cursor,
            cursor,
        };
    }

    pub fn navigate(&mut self, vk: u16, shift: bool, ctrl: bool) {
        if let Some(next) = text_selection(&self.text, &self.selection, vk, shift, ctrl) {
            self.selection = next;
            if matches!(vk, 8 | 46) {
                self.insert("");
            }
        }
    }

    pub fn select_at(&mut self, x: f32, extend: bool) {
        if let Some(layout) = self.layout.get_mut() {
            let i = layout.hit(&self.text, x);
            self.selection.cursor = i;
            if !extend {
                self.selection.anchor = i;
            }
        }
    }

    pub fn destination(&self) -> Result<PathBuf, &'static str> {
        let stem = &self.text;
        if stem.trim().is_empty() {
            return Err("请输入文件名");
        }
        if stem.ends_with(['.', ' ']) {
            return Err("文件名不能以空格或句点结尾");
        }
        if stem
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        {
            return Err(r#"文件名不能包含 \ / : * ? " < > |"#);
        }
        let base = stem
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        }) {
            return Err("这是 Windows 保留名称，请换一个文件名");
        }
        let name = format!("{stem}{}", self.suffix);
        if name.encode_utf16().count() > 255 {
            return Err("文件名过长，请缩短后重试");
        }
        Ok(self.source.with_file_name(name))
    }

    pub fn rename(&self) -> Result<PathBuf, &'static str> {
        let dest = self.destination()?;
        if dest != self.source {
            if !self.source.is_file() {
                return Err("找不到原文件，请刷新文件夹");
            }
            lumaview_core::paths::move_without_replace(&self.source, &dest).map_err(|e| match e
                .kind()
            {
                std::io::ErrorKind::AlreadyExists => "已存在同名文件，请换一个文件名",
                std::io::ErrorKind::NotFound => "找不到原文件，请刷新文件夹",
                _ => "重命名失败，请检查文件占用和写入权限",
            })?;
        }
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_extension_and_unicode_cursor_boundaries() {
        let mut f = NameField::new(Path::new("照片/旧图.副本.JpG")).unwrap();
        assert_eq!(&f.text[f.selection.range()], "旧图.副本");
        f.insert("月🌙光");
        f.navigate(37, false, false);
        f.navigate(37, true, false);
        f.insert("下");
        assert_eq!(f.destination().unwrap(), Path::new("照片/月下光.JpG"));
        f.navigate(8, false, false);
        f.navigate(46, false, false);
        assert_eq!(f.text, "月");
        f.navigate(65, false, true);
        f.insert("新图.2026");
        assert_eq!(f.destination().unwrap(), Path::new("照片/新图.2026.JpG"));
    }

    #[test]
    fn blocks_invalid_names_and_path_traversal() {
        let mut f = NameField::new(Path::new("a.png")).unwrap();
        for bad in [
            "", "  ", ".", "..", "a.", "a ", "a/b", r"..\b", "a:s", "a|b", "?", "*", "NUL",
            "aux.jpg", "CON .tmp", "Com1", "lpt²", "a\nb",
        ] {
            f.text = bad.into();
            assert!(f.destination().is_err(), "{bad:?}");
        }
        f.text = "🌙".repeat(126);
        assert!(f.destination().is_err());
        f.text = "COM10".into();
        assert!(f.destination().is_ok());
    }

    #[test]
    fn rename_and_new_export_do_not_replace_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("lumaview-rename-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let src = dir.join("source.png");
        let taken = dir.join("taken.png");
        std::fs::write(&src, b"source").unwrap();
        std::fs::write(&taken, b"keep").unwrap();
        let mut f = NameField::new(&src).unwrap();
        assert_eq!(f.rename().unwrap(), src);
        f.insert("taken");
        assert!(f.rename().is_err());
        let snap = lumaview_editor::EditorSession::new(src.clone(), 1, 1, vec![0; 4]).snapshot();
        assert!(lumaview_editor::pipeline::export_to(&snap, vec![0; 4], &taken, false).is_err());
        assert_eq!(std::fs::read(&taken).unwrap(), b"keep");
        f.navigate(65, false, true);
        f.insert("SOURCE");
        let renamed = f.rename().unwrap();
        assert!(
            dir.read_dir()
                .unwrap()
                .flatten()
                .any(|e| e.path() == renamed)
        );
        assert_eq!(std::fs::read(&renamed).unwrap(), b"source");
        std::fs::remove_file(renamed).unwrap();
        std::fs::remove_file(taken).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
