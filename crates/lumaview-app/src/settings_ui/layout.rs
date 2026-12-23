//! The header stays fixed. All body coordinates are in unscrolled, device-independent units.
use super::{AboutUpdateStatus, SettingsTab};
use crate::ui::{
    HitButton,
    UiAction::{
        self, CloseSettingsBtn, OpenConfigDir, OpenDefaultApps, OpenRepo, ResetWindowBounds,
        SetDarkMode, SetWheelZoom, SettingsTabAbout, SettingsTabGeneral, ToggleAnimations,
        ToggleAutoUpdate, ToggleCheckerboard, ToggleFitSmall, ToggleIcc, ToggleRememberBounds,
    },
    rect_f,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

pub const GROUPS: [(&str, [UiAction; 3]); 2] = [
    ("图片显示", [ToggleCheckerboard, ToggleFitSmall, ToggleIcc]),
    (
        "应用行为",
        [ToggleAnimations, ToggleRememberBounds, ToggleAutoUpdate],
    ),
];

pub fn bounds(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    rect_f(x, y, x + w, y + h)
}

fn button(action: UiAction, rect: D2D_RECT_F) -> HitButton {
    HitButton {
        action,
        rect,
        is_bottom: false,
    }
}

pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub header: f32,
    pub pad: f32,
    gap: f32,
    col: f32,
    pub stacked: bool,
    pub narrow: bool,
    pub preview_y: f32,
    preview_h: f32,
    pub segment: f32,
    pub wheel_y: f32,
    group_y: f32,
    pub label_h: f32,
    pub row: f32,
    pub footer_y: f32,
    pub content_h: f32,
    pub max_scroll: f32,
}

impl Layout {
    pub fn new(w: f32, h: f32, scale: f32, tab: SettingsTab) -> Self {
        let width = (w / scale - 24.).clamp(1., 756.);
        let stacked = width < 600.;
        let narrow = width < 460.;
        let (pad, gap) = if stacked { (16., 12.) } else { (28., 20.) };
        let col = (width - 2. * pad - gap) * 0.5;
        // Tighten vertical gaps and row height together on short desktop windows.
        let available = (h / scale - 24.).max(1.);
        let space = if stacked {
            ((available - 236.) / 180.).clamp(0., 1.)
        } else {
            ((available - 466.) / 148.).clamp(0., 1.)
        };
        let header = if narrow { 50. } else { 50. + 12. * space };
        let preview_y = 34. + 16. * space;
        let preview_h = (col / 3.56).clamp(46., 68. + 28. * space) + 34. + 4. * space;
        let segment = if narrow { 75. } else { 100. };
        let wheel_y = preview_y + preview_h + 8. + 8. * space;
        let group_y = wheel_y + if stacked { 60. } else { 44. + 10. * space };
        let label_h = 24. + 6. * space;
        let row = if stacked {
            54. + 6. * space
        } else {
            48. + 12. * space
        };
        let group_h = label_h + 3. * row;
        let footer_y =
            group_y + group_h + 9. + 13. * space + if stacked { group_h + 18. } else { 0. };
        let general_h = footer_y + 44. + 14. * space;
        let content_h = if tab == SettingsTab::About && stacked {
            472.
        } else {
            general_h
        };
        let full_height = header + content_h + 6.;
        let height = available.min(full_height);
        let max_scroll = (full_height - height) * scale;
        Self {
            width,
            height,
            header,
            pad,
            gap,
            col,
            stacked,
            narrow,
            segment,
            preview_y,
            preview_h,
            wheel_y,
            group_y,
            label_h,
            row,
            footer_y,
            content_h,
            max_scroll,
        }
    }

    pub fn group(&self, index: usize) -> D2D_RECT_F {
        let i = index as f32;
        let group_h = self.label_h + 3. * self.row;
        if self.stacked {
            bounds(
                self.pad,
                self.group_y + i * (group_h + 18.),
                self.width - self.pad * 2.,
                group_h,
            )
        } else {
            bounds(
                self.pad + i * (self.col + self.gap),
                self.group_y,
                self.col,
                group_h,
            )
        }
    }

    pub fn update_panel(&self) -> D2D_RECT_F {
        let h = if self.narrow { 134. } else { 92. };
        bounds(
            self.pad,
            self.content_h - 156. - h,
            self.width - self.pad * 2.,
            h,
        )
    }

    pub fn tabs(&self) -> [HitButton; 3] {
        let mid = self.width * 0.5 + if self.narrow { 14. } else { 0. };
        let tab_width = if self.narrow { 66. } else { 86. };
        let cy = self.header * 0.5;
        [
            button(
                SettingsTabGeneral,
                bounds(mid - tab_width, cy - 17., tab_width - 2., 34.),
            ),
            button(
                SettingsTabAbout,
                bounds(mid + 2., cy - 17., tab_width - 2., 34.),
            ),
            button(
                CloseSettingsBtn,
                bounds(self.width - self.pad - 24., cy - 15., 30., 30.),
            ),
        ]
    }

    pub fn controls(&self, tab: SettingsTab, status: &AboutUpdateStatus) -> Vec<HitButton> {
        let mut items = Vec::with_capacity(13);
        let right = self.width - self.pad;
        let inner = right - self.pad;
        if tab == SettingsTab::About {
            if let Some((action, _)) = status.action() {
                let panel = self.update_panel();
                let rect = if self.narrow {
                    bounds(self.pad + 16., panel.bottom - 46., inner - 32., 32.)
                } else {
                    bounds(right - 116., panel.top + 29., 96., 34.)
                };
                items.push(button(action, rect));
            }
            items.push(button(
                OpenRepo,
                bounds(self.width * 0.5 - 68., self.content_h - 54., 136., 36.),
            ));
            return items;
        }

        for (i, dark) in [false, true].into_iter().enumerate() {
            let x = self.pad + i as f32 * (self.col + self.gap);
            items.push(button(
                SetDarkMode(dark),
                bounds(x, self.preview_y, self.col, self.preview_h),
            ));
        }
        let segment = self.segment;
        for (i, zoom) in [true, false].into_iter().enumerate() {
            let x = right - 3. - (2. - i as f32) * segment;
            items.push(button(
                SetWheelZoom(zoom),
                bounds(x, self.wheel_y + 3., segment, 30.),
            ));
        }
        for (i, (_, rows)) in GROUPS.into_iter().enumerate() {
            let group = self.group(i);
            for (row, action) in rows.into_iter().enumerate() {
                items.push(button(
                    action,
                    bounds(
                        group.left + 4.,
                        group.top + self.label_h + row as f32 * self.row + 2.,
                        group.right - group.left - 8.,
                        self.row - 4.,
                    ),
                ));
            }
        }
        let step = inner / 3.;
        for (i, action) in [OpenDefaultApps, OpenConfigDir, ResetWindowBounds]
            .into_iter()
            .enumerate()
        {
            items.push(button(
                action,
                bounds(
                    self.pad + step * i as f32 + 2.,
                    (self.footer_y + self.content_h) * 0.5 - 17.,
                    step - 4.,
                    36.,
                ),
            ));
        }
        items
    }

    /// Tab through all controls, including those currently outside the scroll clip.
    pub fn step_focus(
        &self,
        tab: SettingsTab,
        status: &AboutUpdateStatus,
        focus: UiAction,
        reverse: bool,
        scale: f32,
        scroll: &mut f32,
    ) -> UiAction {
        let mut items = self.tabs().to_vec();
        items.extend(self.controls(tab, status));
        let len = items.len();
        let index = match items.iter().position(|item| item.action == focus) {
            Some(i) => {
                if reverse {
                    (i + len - 1) % len
                } else {
                    (i + 1) % len
                }
            }
            None => {
                if reverse {
                    len - 1
                } else {
                    0
                }
            }
        };
        let item = items[index];
        if index >= self.tabs().len() {
            let visible = self.height - self.header - 6.;
            let top = (item.rect.top - 5.) * scale;
            let bottom = (item.rect.bottom + 5. - visible) * scale;
            *scroll = scroll.max(bottom).min(top).clamp(0., self.max_scroll);
        }
        item.action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SettingsTab::{About, General};

    #[test]
    fn regular_pages_fit_and_minimum_window_scrolls_at_all_scales() {
        for scale in [1., 1.25, 1.5, 2., 3.] {
            for tab in [General, About] {
                let min = Layout::new(360. * scale, 260. * scale, scale, tab);
                assert!(min.stacked && min.max_scroll > 0.);
                assert!(min.width <= 336. && min.height <= 236.);
                for (w, h) in [(1200., 900.), (624., 490.)] {
                    let l = Layout::new(w * scale, h * scale, scale, tab);
                    assert!(!l.stacked);
                    assert_eq!(l.max_scroll, 0.);
                }
            }
        }
    }

    #[test]
    fn tab_order_reveals_every_control_and_wraps() {
        let status = AboutUpdateStatus::UpToDate;
        for scale in [1., 1.25, 1.5, 2., 3.] {
            for (w, h) in [(360., 260.), (480., 490.), (624., 260.), (960., 700.)] {
                for tab in [General, About] {
                    let l = Layout::new(w * scale, h * scale, scale, tab);
                    let buttons = l.controls(tab, &status);
                    let mut order = l.tabs().to_vec();
                    order.extend(&buttons);
                    for reverse in [false, true] {
                        let mut focus = UiAction::None;
                        let mut scroll = 0.;
                        if reverse {
                            order.reverse();
                        }
                        for b in order.iter().chain(order.first()) {
                            focus = l.step_focus(tab, &status, focus, reverse, scale, &mut scroll);
                            assert_eq!(focus, b.action);
                            if buttons.iter().any(|c| c.action == focus) {
                                assert!(b.rect.top * scale >= scroll - 0.1);
                                assert!(
                                    b.rect.bottom * scale - scroll
                                        <= (l.height - l.header - 6.) * scale + 0.1
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_available_update_exposes_install_action() {
        use AboutUpdateStatus::*;
        let layout = Layout::new(720., 520., 2., About);
        for (status, expected) in [
            (Checking, None),
            (Updating("50%".into()), None),
            (Unavailable, None),
            (Error("offline".into()), Some(UiAction::CheckUpdates)),
            (UpToDate, Some(UiAction::CheckUpdates)),
            (
                Available {
                    version: "1.0".into(),
                    notes: None,
                },
                Some(UiAction::InstallUpdate),
            ),
        ] {
            let buttons = layout.controls(About, &status);
            assert_eq!(buttons.last().unwrap().action, OpenRepo);
            assert_eq!(
                buttons
                    .iter()
                    .find(|b| b.action != OpenRepo)
                    .map(|b| b.action),
                expected
            );
        }
    }
}
