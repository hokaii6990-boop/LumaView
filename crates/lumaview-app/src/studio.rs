use crate::{edit_render::Cache, ui::UiAction as Action};
use lumaview_editor::{EditTool::*, *};
use std::cell::{Cell, RefCell};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Tools,
    More,
    Objects,
    Color(bool),
    Number(Field),
    Pick(bool),
    Adjust,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Size,
    Number,
    Width,
    Height,
    Alpha,
    FillAlpha,
    Red,
    Green,
    Blue,
    Brightness,
    Contrast,
    Saturation,
    Warmth,
}
#[derive(Debug, Clone, Copy)]
pub struct SliderRect {
    pub kind: Field,
    pub track: D2D_RECT_F,
}

pub const TOOLS: [(EditTool, Action); 13] = [
    (Select, Action::EditSelect),
    (Arrow, Action::EditToolArrow),
    (Line, Action::EditToolLine),
    (Rect, Action::EditToolRect),
    (Ellipse, Action::EditToolEllipse),
    (Pen, Action::EditToolPen),
    (Highlighter, Action::EditToolHighlighter),
    (Text, Action::EditToolText),
    (Step, Action::EditToolStep),
    (Mosaic, Action::EditToolMosaic),
    (Blur, Action::EditToolBlur),
    (Crop, Action::EditToolCrop),
    (Adjust, Action::EditToolAdjust),
];
pub const ASPECTS: [CropAspect; 5] = [
    CropAspect::Free,
    CropAspect::Ratio1x1,
    CropAspect::Ratio4x3,
    CropAspect::Ratio16x9,
    CropAspect::Ratio3x2,
];
pub const PRESETS: [ColorPreset; 5] = [
    ColorPreset::Original,
    ColorPreset::Mono,
    ColorPreset::Vivid,
    ColorPreset::Warm,
    ColorPreset::Film,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasHover {
    #[default]
    None,
    TextBody,
    Handle(usize),
    Object(u64),
    Crop(CropHandle),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    Cross,
    IBeam,
    Move,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
}

pub fn crop_handle_cursor(handle: CropHandle) -> CursorKind {
    match handle {
        CropHandle::TopLeft | CropHandle::BottomRight => CursorKind::SizeNWSE,
        CropHandle::TopRight | CropHandle::BottomLeft => CursorKind::SizeNESW,
        CropHandle::Top | CropHandle::Bottom => CursorKind::SizeNS,
        CropHandle::Left | CropHandle::Right => CursorKind::SizeWE,
        CropHandle::Move => CursorKind::Move,
    }
}

pub fn resize_handle_cursor(tool: EditTool, handle: usize) -> CursorKind {
    if tool.line() {
        CursorKind::Move
    } else if handle.is_multiple_of(2) {
        CursorKind::SizeNWSE
    } else {
        CursorKind::SizeNESW
    }
}

/// Visual and hit-test bounds for an active text box in image coordinates.
/// Guarantees a readable minimum box even when the draft is still empty.
pub fn text_edit_box(a: &Annotation, unit: f32) -> CropRect {
    let r = a.rect.bounds();
    let pad_x = (a.style.size * 0.24).max(7. * unit);
    let pad_y = (a.style.size * 0.16).max(5. * unit);
    let min_w = if a.text.is_empty() {
        (a.style.size * 4.6).max(76. * unit)
    } else {
        a.style.size * 0.6
    };
    let w = r.width().max(min_w);
    let h = r.height().max(a.style.size * 1.15);
    CropRect {
        x0: r.x0 - pad_x,
        y0: r.y0 - pad_y,
        x1: r.x0 + w + pad_x,
        y1: r.y0 + h + pad_y,
    }
}

pub struct Studio {
    pub session: EditorSession,
    pub cache: RefCell<Cache>,
    pub pick_at: Cell<Option<(i32, i32)>>,
    pub picked: Cell<Option<[u8; 3]>>,
    pub panel: Option<Panel>,
    pub first_object: usize,
    object_rows: usize,
    follow_selection: bool,
    scroll_remainder: f32,
    pub input: Option<String>,
    pub prefs_changed: bool,
    pub active_slider: Option<Field>,
    pub dragging: Option<(EditorPreferences, ToolStyle)>,
    pub saved_prefs: Option<EditorPreferences>,
    pub hover: CanvasHover,
    pub caret_visible: bool,
}
impl std::ops::Deref for Studio {
    type Target = EditorSession;
    fn deref(&self) -> &EditorSession {
        &self.session
    }
}
impl std::ops::DerefMut for Studio {
    fn deref_mut(&mut self) -> &mut EditorSession {
        &mut self.session
    }
}
impl Studio {
    pub fn new(session: EditorSession) -> Self {
        Self {
            session,
            pick_at: Default::default(),
            picked: Default::default(),
            panel: None,
            first_object: 0,
            object_rows: 1,
            follow_selection: true,
            scroll_remainder: 0.,
            input: None,
            prefs_changed: false,
            active_slider: None,
            dragging: None,
            saved_prefs: None,
            hover: CanvasHover::None,
            caret_visible: true,
            cache: Default::default(),
        }
    }

    pub fn probe_canvas(&self, p: Point, tol: f32, force_draw: bool) -> CanvasHover {
        if matches!(self.panel, Some(Panel::Pick(_))) {
            return CanvasHover::None;
        }
        let unit = (tol / 5.).max(0.01);
        if self.typing.is_some()
            && let Some(a) = self.object()
        {
            let b = text_edit_box(a, unit);
            if p.0 >= b.x0 && p.0 <= b.x1 && p.1 >= b.y0 && p.1 <= b.y1 {
                return CanvasHover::TextBody;
            }
        }
        if self.tool == Crop {
            if let Some(r) = self.crop_draft
                && let Some(h) = r.hit_handle(p.0, p.1, tol * 2.)
            {
                return CanvasHover::Crop(h);
            }
            return CanvasHover::None;
        }
        if !force_draw && self.typing.is_none() {
            if let Some(handle) = self.hit_handle(p, tol) {
                return CanvasHover::Handle(handle);
            }
            if let Some(id) = self.pointer_target(p, tol) {
                return CanvasHover::Object(id);
            }
        }
        CanvasHover::None
    }

    pub fn canvas_cursor(
        &self,
        p: Option<Point>,
        tol: f32,
        force_draw: bool,
        panning: bool,
    ) -> CursorKind {
        if panning {
            return CursorKind::Move;
        }
        if matches!(self.panel, Some(Panel::Pick(_))) {
            return CursorKind::Cross;
        }
        if let Some(drag) = &self.drag {
            return match drag {
                Drag::TextSelect => CursorKind::IBeam,
                Drag::Move(..) => CursorKind::Move,
                Drag::Resize(handle, orig) => resize_handle_cursor(orig.tool, *handle),
                Drag::CropHandle(h, ..) => crop_handle_cursor(*h),
                Drag::Crop(_) | Drag::Draw(_) => CursorKind::Cross,
            };
        }
        if let Some(pt) = p {
            match self.probe_canvas(pt, tol, force_draw) {
                CanvasHover::TextBody => return CursorKind::IBeam,
                CanvasHover::Handle(handle) => {
                    if let Some(o) = self.object() {
                        return resize_handle_cursor(o.tool, handle);
                    }
                }
                CanvasHover::Object(_) => return CursorKind::Move,
                CanvasHover::Crop(h) => return crop_handle_cursor(h),
                CanvasHover::None => {}
            }
        }
        match self.tool {
            Text => CursorKind::IBeam,
            Select | Adjust => CursorKind::Arrow,
            _ => CursorKind::Cross,
        }
    }
    pub fn layout_objects(&mut self, rows: usize) {
        if self.object_rows != rows {
            self.follow_selection = true;
        }
        self.object_rows = rows;
        let max = self.annotations.len().saturating_sub(rows);
        self.first_object = self.first_object.min(max);
        if self.follow_selection {
            let selected = self.stack().position(|a| Some(a.id) == self.selected);
            if let Some(index) = selected {
                self.first_object = self
                    .first_object
                    .clamp((index + 1).saturating_sub(rows), index);
            }
            self.follow_selection = false;
        }
    }

    pub fn can_page(&self, next: bool) -> bool {
        if next {
            self.first_object + self.object_rows < self.annotations.len()
        } else {
            self.first_object > 0
        }
    }
    pub fn scroll_objects(&mut self, delta: f32) {
        if self.scroll_remainder.signum() != delta.signum() {
            self.scroll_remainder = 0.;
        }
        self.scroll_remainder += delta;
        let step = self.scroll_remainder.trunc() as isize;
        self.scroll_remainder -= step as f32;
        self.first_object = self
            .first_object
            .saturating_add_signed(step)
            .min(self.annotations.len().saturating_sub(self.object_rows));
        self.follow_selection = false;
    }

    pub fn can_pan_canvas(&self) -> bool {
        self.typing.is_none()
            && self.input.is_none()
            && matches!(self.panel, None | Some(Panel::Objects))
            && self.drag.is_none()
            && self.dragging.is_none()
    }

    pub fn fill(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Color(true) | Panel::Pick(true) | Panel::Number(Field::FillAlpha))
        )
    }
    pub fn rgb(&self) -> [u8; 3] {
        if self.fill() {
            self.style().fill
        } else {
            self.style().color
        }
    }
    pub fn remember(&mut self) {
        let rgb = self.rgb();
        self.prefs.recent.retain(|c| *c != rgb);
        self.prefs.recent.insert(0, rgb);
        self.prefs.recent.truncate(8);
        self.prefs_changed = true;
    }
    pub fn change_color(&mut self, rgb: [u8; 3]) {
        let mut s = self.style();
        if self.fill() {
            s.fill = rgb;
            if s.fill_alpha == 0 {
                s.fill_alpha = 100
            }
        } else {
            s.color = rgb;
            if s.alpha == 0 {
                s.alpha = 100
            }
        }
        self.set_style(s);
        self.prefs_changed = true;
    }
    pub fn range(&self, f: Field) -> (f32, f32) {
        use Field::*;
        match f {
            Size => self.active().range(),
            Number => (1., 999.),
            Width => (1., self.width.max(1) as f32),
            Height => (1., self.height.max(1) as f32),
            Red | Green | Blue => (0., 255.),
            Alpha | FillAlpha => (0., 100.),
            _ => (-100., 100.),
        }
    }
    pub fn value(&self, f: Field) -> f32 {
        use Field::*;
        let s = self.style();
        match f {
            Size => s.size,
            Number => self.object().map_or(s.start, |a| a.number) as f32,
            Width => self.object().map_or(0., |a| a.rect.width()),
            Height => self.object().map_or(0., |a| a.rect.height()),
            Alpha => s.alpha as f32,
            FillAlpha => s.fill_alpha as f32,
            Red => self.rgb()[0] as f32,
            Green => self.rgb()[1] as f32,
            Blue => self.rgb()[2] as f32,
            Brightness => self.adjust.brightness * 100.,
            Contrast => self.adjust.contrast * 100.,
            Saturation => self.adjust.saturation * 100.,
            Warmth => self.adjust.warmth * 100.,
        }
    }
    pub fn update(&mut self, f: Field, value: f32) {
        use Field::*;
        let (lo, hi) = self.range(f);
        let v = value.round().clamp(lo, hi);
        let mut s = self.style();
        match f {
            Red | Green | Blue => {
                let mut c = self.rgb();
                c[match f {
                    Red => 0,
                    Green => 1,
                    _ => 2,
                }] = v as u8;
                self.change_color(c);
            }
            Brightness | Contrast | Saturation | Warmth => {
                self.begin_adjust();
                let a = &mut self.session.doc.adjust;
                a.preset = ColorPreset::Original;
                match f {
                    Brightness => a.brightness = v / 100.,
                    Contrast => a.contrast = v / 100.,
                    Saturation => a.saturation = v / 100.,
                    _ => a.warmth = v / 100.,
                }
            }
            Width | Height => {
                self.session.begin_object();
                if let Some(a) = self.object_mut() {
                    if f == Width {
                        a.rect.x1 = a.rect.x0 + v
                    } else {
                        a.rect.y1 = a.rect.y0 + v
                    }
                }
            }
            Number if self.object().is_some() => {
                self.session.begin_object();
                if let Some(a) = self.object_mut() {
                    a.number = v as u32;
                }
            }
            _ => {
                match f {
                    Size => s.size = v,
                    Number => s.start = v as u32,
                    FillAlpha => s.fill_alpha = v as u8,
                    Alpha => s.alpha = v as u8,
                    _ => {}
                }
                self.set_style(s);
                self.prefs_changed = true;
            }
        }
    }
    pub fn confirm_input(&mut self) -> bool {
        let Some(raw) = self.input.as_ref() else {
            return true;
        };
        let v = raw.trim();
        if v.is_empty() {
            self.input = None;
            return true;
        }
        match self.panel {
            Some(Panel::Number(f)) => {
                let Ok(n) = v.parse::<u32>() else {
                    return false;
                };
                self.update(f, n as f32);
            }
            Some(Panel::Color(_)) => {
                let code = v.trim_start_matches('#');
                if code.len() != 6 {
                    return false;
                }
                let Ok(n) = u32::from_str_radix(code, 16) else {
                    return false;
                };
                self.change_color([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
                self.remember();
            }
            _ => {}
        }
        self.finish();
        self.input = None;
        true
    }
    pub fn toggle(&mut self, p: Panel) {
        self.panel = if self.panel == Some(p) { None } else { Some(p) };
        self.input = None;
    }
    pub fn action(&mut self, cmd: Action) {
        use Action::*;
        use std::option::Option::None;
        if !matches!(cmd, EditFieldInput) && !self.confirm_input() {
            return;
        }
        if let Some(&(t, _)) = TOOLS.iter().find(|(_, a)| *a == cmd) {
            self.commit_typing();
            self.set_tool(t);
            self.panel = (t == Adjust).then_some(Panel::Adjust);
            return;
        }
        if cmd == EditListClose {
            self.panel = None;
            return;
        }
        if let EditListPage(next) = cmd {
            self.scroll_objects(if next { 1. } else { -1. } * self.object_rows as f32);
            return;
        }
        if matches!(
            cmd,
            EditLayer(_)
                | EditCycle(_)
                | EditReorder(_)
                | EditDuplicate
                | EditPanel(Panel::Objects)
        ) {
            if self.drag.is_some() || self.dragging.is_some() || self.crop_draft.is_some() {
                return;
            }
            self.commit_typing();
            self.follow_selection = true;
            if cmd == EditPanel(Panel::Objects) {
                self.toggle(Panel::Objects);
                self.scroll_remainder = 0.;
                return;
            }
            if self.panel != Some(Panel::Objects) {
                self.panel = None;
            }
            match cmd {
                EditLayer(id) => self.select_annotation(id),
                EditCycle(reverse) => self.cycle_annotation(reverse),
                EditReorder(up) => self.reorder(up),
                EditDuplicate => self.duplicate(),
                _ => unreachable!(),
            }
            return;
        }
        let mut s = self.style();
        match cmd {
            EditPanel(p) => {
                let edit = matches!(p, Panel::Number(Field::Alpha | Field::FillAlpha));
                self.toggle(p);
                if edit && self.panel.is_some() {
                    self.input = Some(String::new())
                }
            }
            EditFieldInput => {
                self.input.get_or_insert_with(String::new);
            }
            EditSet(f, v) => {
                self.update(f, v as f32);
                self.finish();
                self.panel = None
            }
            EditSwatch(c) => {
                self.change_color(c);
                self.remember();
                self.finish();
                self.panel = None
            }
            EditTransparent => {
                self.update(
                    if self.fill() {
                        Field::FillAlpha
                    } else {
                        Field::Alpha
                    },
                    0.,
                );
                self.finish();
                self.panel = None
            }
            EditBold | EditAlign => {
                if cmd == EditBold {
                    s.bold = !s.bold
                } else {
                    s.align = (s.align + 1) % 3
                }
                self.set_style(s);
                self.finish();
                self.prefs_changed = true;
                self.panel = None;
            }
            EditReset => {
                self.reset_style();
                self.finish();
                self.prefs_changed = true;
                self.panel = None
            }
            EditDelete => {
                self.delete();
                self.saved_prefs = None;
                if self.panel != Some(Panel::Objects) {
                    self.panel = None;
                }
            }
            EditPreset(idx) => {
                self.begin_adjust();
                self.adjust.apply_preset(PRESETS[idx as usize]);
                self.finish();
            }
            EditCropAspect(idx) => {
                let aspect = ASPECTS[idx as usize];
                self.crop_aspect = aspect;
                let (w, h) = (self.width as f32, self.height as f32);
                if let Some(c) = self.crop_draft.as_mut() {
                    c.snap_to_aspect(aspect, w, h)
                }
            }
            _ => {
                self.commit_typing();
                if self.panel != Some(Panel::Objects) || !matches!(cmd, EditUndo | EditRedo) {
                    self.panel = None;
                }
                match cmd {
                    EditUndo => self.undo(),
                    EditRedo => self.redo(),
                    EditRotateLeft | EditRotateRight => self.rotate_90(cmd == EditRotateRight),
                    EditFlipH => self.flip_horizontal(),
                    EditCropApply => {
                        self.apply_crop();
                    }
                    EditCropCancel => self.crop_draft = None,
                    _ => {}
                }
            }
        }
    }
    pub fn commit_typing(&mut self) {
        self.saved_prefs = None;
        self.commit_text_draft()
    }
    pub fn cancel_input(&mut self) -> bool {
        if self.input.take().is_some() {
            return true;
        }
        if let Some((prefs, st)) = self.dragging.take() {
            self.session.prefs = prefs;
            if self.typing.is_some() {
                if let Some(a) = self.object_mut() {
                    a.style = st
                }
            } else {
                self.cancel()
            }
        } else if self.panel.take().is_some() {
            return true;
        } else if self.drag.is_some() || self.typing.is_some() {
            if let Some(old) = self.saved_prefs.take() {
                self.session.prefs = old
            }
            self.cancel();
        } else {
            return self.crop_draft.take().is_some() || self.selected.take().is_some();
        }
        true
    }
    pub fn pointer(&mut self, p: Point, tol: f32, force: bool) {
        let unit = (tol / 5.).max(0.01);
        if self.typing.is_some()
            && let Some(a) = self.object()
        {
            let b = text_edit_box(a, unit);
            if p.0 >= b.x0 && p.0 <= b.x1 && p.1 >= b.y0 && p.1 <= b.y1 {
                let i = self.cache.borrow().hit_text(a, p);
                self.start_text(i);
                self.caret_visible = true;
                self.drag = Some(Drag::TextSelect);
                return;
            }
        }
        self.commit_typing();
        self.pointer_down(p, tol, force);
        self.follow_selection = true;
        if self.typing.is_some() {
            self.caret_visible = true;
            self.saved_prefs = Some(self.prefs.clone())
        }
    }
    pub fn move_pointer(&mut self, p: Point, shift: bool) {
        if matches!(self.drag, Some(Drag::TextSelect)) {
            if let Some(a) = self.object() {
                let i = self.cache.borrow().hit_text(a, p);
                if let Some(e) = &mut self.typing {
                    e.cursor = i
                }
            }
        } else {
            self.pointer_move(p, shift)
        }
    }
    pub fn edit_selected_text(&mut self) -> bool {
        let Some(a) = self.object().filter(|a| a.tool == Text) else {
            return false;
        };
        let end = a.text.len();
        self.panel = None;
        self.start_text(end);
        self.caret_visible = true;
        self.saved_prefs = Some(self.prefs.clone());
        true
    }
    pub fn double_click(&mut self, p: Point, tol: f32) {
        if self.typing.is_some() {
            return;
        }
        if let Some(id) = self.pointer_target(p, tol)
            && self
                .annotations
                .iter()
                .any(|a| a.id == id && a.tool == Text)
        {
            self.selected = Some(id);
            let Some(obj) = self.object() else {
                return;
            };
            let i = self.cache.borrow().hit_text(obj, p);
            self.start_text(i);
            self.caret_visible = true;
            self.saved_prefs = Some(self.prefs.clone());
        }
    }
    pub fn text_nav(&mut self, vk: u16, shift: bool, ctrl: bool) {
        let Some(edit) = self.typing.clone() else {
            return;
        };
        let Some(a) = self.object() else { return };
        if matches!(vk, 38 | 40) {
            let cache = self.cache.borrow();
            let Some((x, y, h)) = cache.caret(a, edit.cursor) else {
                return;
            };
            let dest = cache.hit_text(a, (x, y + if vk == 38 { -h / 2. } else { h * 1.5 }));
            drop(cache);
            self.typing = Some(TextEdit {
                anchor: if shift { edit.anchor } else { dest },
                cursor: dest,
            });
            self.caret_visible = true;
        } else if let Some(next) = text_selection(&a.text, &edit, vk, shift, ctrl) {
            self.typing = Some(next);
            if matches!(vk, 8 | 46) {
                self.insert_text("");
            }
            self.caret_visible = true;
        }
    }
}

/// UTF-8 selection shared by annotation editing and the file name field.
/// Backspace and Delete select the range the caller should erase.
pub fn text_selection(
    text: &str,
    edit: &TextEdit,
    vk: u16,
    shift: bool,
    ctrl: bool,
) -> Option<TextEdit> {
    let i = edit.cursor;
    let prev = text[..i].char_indices().next_back().map_or(0, |(j, _)| j);
    let next = i + text[i..].chars().next().map_or(0, char::len_utf8);
    let dest = match vk {
        8 | 46 => {
            let mut range = edit.clone();
            if range.range().is_empty() {
                range.anchor = if vk == 8 { prev } else { next };
            }
            return Some(range);
        }
        37 if !shift && !edit.range().is_empty() => edit.range().start,
        39 if !shift && !edit.range().is_empty() => edit.range().end,
        37 => prev,
        39 => next,
        36 if ctrl => 0,
        35 if ctrl => text.len(),
        36 => text[..i].rfind('\n').map_or(0, |j| j + 1),
        35 => text[i..].find('\n').map_or(text.len(), |j| i + j),
        65 if ctrl => {
            return Some(TextEdit {
                anchor: 0,
                cursor: text.len(),
            });
        }
        _ => return None,
    };
    Some(TextEdit {
        anchor: if shift { edit.anchor } else { dest },
        cursor: dest,
    })
}
