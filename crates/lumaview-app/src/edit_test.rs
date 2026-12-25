//! Native renderer tests use their own hidden HWND and never touch the user's instance.
use crate::{
    gpu::{SharedGpu, WindowSurface},
    settings_ui::AboutUpdateStatus,
    studio::{Field, Panel, Studio},
    ui::UiAction,
    window::ViewerWindow,
};
use lumaview_core::AppConfig;
use lumaview_editor::{EditTool::*, *};
use std::{cell::RefCell, time::Instant};
use windows::{
    Win32::{Graphics::Direct3D11::*, UI::WindowsAndMessaging::*},
    core::w,
};

thread_local! {static READBACK:RefCell<Option<Vec<u8>>>=const{RefCell::new(None)};}
thread_local! {static SHOT:RefCell<Option<String>>=const{RefCell::new(None)};}
pub fn request_shot(name: &str) {
    if let Ok(dir) = std::env::var("LUMAVIEW_TEST_SHOTS") {
        SHOT.set(Some(format!("{dir}/{name}.png")));
    }
}
pub fn capture(gpu: &SharedGpu, s: &WindowSurface) {
    if let Some(file) = SHOT.take() {
        unsafe {
            let tex: ID3D11Texture2D = s.swapchain.GetBuffer(0).unwrap();
            let mut d = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut d);
            d.Usage = D3D11_USAGE_STAGING;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            d.BindFlags = 0;
            d.MiscFlags = 0;
            let mut copy = None;
            gpu.d3d_device
                .CreateTexture2D(&d, None, Some(&mut copy))
                .unwrap();
            let copy = copy.unwrap();
            gpu.d3d_context.CopyResource(&copy, &tex);
            let mut pixels = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.d3d_context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut pixels))
                .unwrap();
            let mut data = Vec::new();
            for y in 0..d.Height {
                let row = std::slice::from_raw_parts(
                    pixels
                        .pData
                        .cast::<u8>()
                        .add((pixels.RowPitch * y) as usize),
                    d.Width as usize * 4,
                );
                for p in row.as_chunks::<4>().0 {
                    data.extend_from_slice(&[p[2], p[1], p[0], 255])
                }
            }
            gpu.d3d_context.Unmap(&copy, 0);
            if file.is_empty() {
                READBACK.set(Some(data));
                return;
            }
            let snap = EditorSession::new("test".into(), d.Width, d.Height, data).snapshot();
            pipeline::export_image(
                &snap,
                (*snap.base_rgba).clone(),
                std::path::Path::new(&file),
            )
            .unwrap();
        }
    }
}
fn session() -> Studio {
    Studio::new(EditorSession::new(
        "test".into(),
        320,
        200,
        vec![0; 320 * 200 * 4],
    ))
}
fn draw(ed: &mut EditorSession, t: EditTool, p: Point, q: Point) {
    ed.set_tool(t);
    ed.pointer_down(p, 1., true);
    ed.pointer_move(q, false);
    ed.pointer_up();
}
#[test]
fn native_text_and_alpha_export() {
    let mut e = session();
    draw(&mut e, Rect, (2., 2.), (60., 60.));
    e.panel = Some(Panel::Color(true));
    e.change_color([255, 0, 0]);
    e.update(Field::FillAlpha, 50.);
    e.finish();
    e.panel = None;
    e.update(Field::Alpha, 0.);
    e.finish();
    e.set_tool(Text);
    e.pointer_down((80., 25.), 1., false);
    e.insert_text("中文测试\nLumaView");
    e.text_nav(37, false, false);
    e.insert_text("!");
    e.commit_typing();
    assert_eq!(e.object().unwrap().text, "中文测试\nLumaVie!w");
    let snap = e.snapshot();
    let rgba = crate::edit_render::bake(&snap).unwrap();
    let i = (320 * 20 + 20) * 4;
    assert_eq!(&rgba[i..i + 3], &[255, 0, 0]);
    assert!((127..=128).contains(&rgba[i + 3]));
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .any(|(i, p)| i % 320 > 80 && p[3] != 0)
    );
    for ext in ["png", "webp", "jpg", "bmp"] {
        let file =
            std::env::temp_dir().join(format!("lumaview-export-test-{}.{ext}", std::process::id()));
        pipeline::export_image(&snap, rgba.clone(), &file).unwrap();
        let pixels = lumaview_image::decode_dynamic_image(&file)
            .unwrap()
            .0
            .into_rgba8();
        std::fs::remove_file(file).unwrap();
        assert_eq!(pixels.dimensions(), (320, 200));
        let p = pixels.get_pixel(20, 20).0;
        match ext {
            "png" | "webp" => assert_eq!(p, &rgba[i..i + 4]),
            "jpg" => {
                assert!(p[0] > 245 && (118..138).contains(&p[1]) && (118..138).contains(&p[2]))
            }
            _ => assert!(p[0] > 244),
        }
    }
}
#[test]
fn style_isolated_and_numbers_and_colors_persist() {
    let mut e = session();
    e.set_tool(Pen);
    e.update(Field::Size, 14.);
    e.finish();
    e.set_tool(Text);
    e.update(Field::Size, 200.);
    e.action(UiAction::EditBold);
    for i in 0..10 {
        e.action(UiAction::EditSwatch([i, 25, 255]))
    }
    assert_eq!(e.prefs.recent.len(), 8);
    let mut fresh = session();
    fresh.prefs = e.prefs.clone();
    assert_eq!(fresh.style_for(Pen).size, 14.);
    assert_eq!(fresh.style_for(Text).size, 200.);
    assert_eq!(fresh.style_for(Text).color, [9, 25, 255]);
    assert!(fresh.style_for(Text).bold);
    fresh.set_tool(Step);
    fresh.update(Field::Number, 20.);
    fresh.pointer_down((55., 55.), 1., false);
    assert_eq!(fresh.next_step_number(), 21);
    fresh.undo();
    assert_eq!(fresh.next_step_number(), 20);
}
#[test]
fn keyboard_selection_respects_unicode_and_escape() {
    let mut e = session();
    e.set_tool(Text);
    e.pointer_down((20., 20.), 1., false);
    e.insert_text("画🌕笔");
    e.text_nav(37, false, false);
    e.text_nav(37, true, false);
    e.insert_text("图");
    assert_eq!(e.object().unwrap().text, "画图笔");
    e.commit_typing();
    e.start_text(0);
    e.text_nav(65, false, true);
    e.insert_text("drop");
    e.cancel_input();
    assert_eq!(e.object().unwrap().text, "画图笔");
    e.undo();
    assert!(e.annotations.is_empty())
}
#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_settings_frames() {
    use crate::settings_ui::{SettingsTab, settings_max_scroll};
    let gpu = SharedGpu::new().unwrap();
    let dir = std::env::var("LUMAVIEW_TEST_SHOTS").ok();
    for (w, h, scale) in [
        (360, 260, 1.),
        (720, 520, 2.),
        (600, 790, 1.25),
        (624, 600, 1.),
        (960, 700, 1.),
        (1120, 740, 1.5),
        (1440, 1050, 1.5),
    ] {
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("Settings test"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let mut win = ViewerWindow::new(&gpu, hwnd, w as u32, h as u32, scale).unwrap();
        win.show_chrome = false;
        for (name, tab, dark, bottom) in [
            ("light", SettingsTab::General, false, false),
            ("dark", SettingsTab::General, true, false),
            ("end", SettingsTab::General, false, true),
            ("about", SettingsTab::About, false, false),
            ("update", SettingsTab::About, true, true),
            ("changelog", SettingsTab::Changelog, false, false),
            ("changelog-dark", SettingsTab::Changelog, true, true),
        ] {
            let cfg = AppConfig {
                dark_mode: dark,
                wheel_zoom: !dark,
                ..AppConfig::default()
            };
            let status = if name == "update" {
                AboutUpdateStatus::Available {
                    version: "1.0.0".into(),
                    notes: Some("修复图片显示问题".into()),
                }
            } else {
                AboutUpdateStatus::Idle
            };
            win.settings_tab = Some(tab);
            let max = settings_max_scroll(w as f32, h as f32, scale, tab);
            win.settings_scroll_y = if bottom { max } else { 0. };
            if let Some(dir) = &dir {
                SHOT.set(Some(format!("{dir}/{w}-{name}.png")));
            }
            assert!(win.render(&gpu, &cfg, None, &status));
            let has = |a| win.buttons.iter().any(|b| b.action == a);
            assert!(has(UiAction::CloseSettingsBtn) && has(UiAction::SettingsTabAbout));
            if tab != SettingsTab::Changelog {
                assert!(has(UiAction::SettingsTabGeneral));
            }
            assert!(!has(UiAction::OpenSettings));
            if tab == SettingsTab::General {
                if !bottom {
                    assert!(has(UiAction::SetDarkMode(false)) && has(UiAction::SetDarkMode(true)))
                }
                if bottom {
                    assert!(has(UiAction::ResetWindowBounds))
                }
                if max == 0. {
                    assert_eq!(win.buttons.len(), 18);
                }
            } else if tab == SettingsTab::About && bottom {
                assert!(has(UiAction::OpenRepo));
            } else if tab == SettingsTab::Changelog && bottom {
                assert!(has(UiAction::OpenChangelogWeb));
            }
            for b in win.buttons.iter().skip(2) {
                let r = b.rect;
                assert!(r.left >= 0. && r.right <= w as f32 && r.top >= 0. && r.bottom <= h as f32);
                assert_eq!(
                    win.hit_test_button((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5),
                    b.action
                );
            }
        }
        drop(win);
        unsafe { DestroyWindow(hwnd).unwrap() }
    }
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_editor_frames() {
    let gpu = SharedGpu::new().unwrap();
    let config = AppConfig::default();
    let paths = std::env::var("LUMAVIEW_TEST_SHOTS").ok();
    for (w, h, scale) in [
        (360, 260, 1.),
        (720, 520, 2.),
        (1080, 780, 3.),
        (960, 600, 1.5),
        (1280, 800, 1.),
    ] {
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("LumaView test"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let mut win = ViewerWindow::new(&gpu, hwnd, w as u32, h as u32, scale).unwrap();
        let (iw, ih) = (3840, 2160);
        let mut e = Studio::new(EditorSession::new(
            "test".into(),
            iw,
            ih,
            vec![255; (iw * ih * 4) as usize],
        ));
        win.meta = Some(lumaview_image::ImageMeta {
            path: "test".into(),
            file_name: "test".into(),
            width: iw,
            height: ih,
            format_name: "PNG".into(),
            file_size: 0,
            has_alpha: false,
            frame_count: 1,
            exif: Default::default(),
        });
        win.surface.upload_image(iw, ih, &e.base_rgba).unwrap();
        for i in 0..100 {
            let x = 200. + (i % 10) as f32 * 340.;
            let y = 120. + (i / 10) as f32 * 200.;
            draw(
                &mut e,
                [Arrow, Ellipse, Rect, Line][i % 4],
                (x, y),
                (x + 160., y + 90.),
            );
        }
        win.editor = Some(e);
        win.compute_fit_zoom(false);
        let render = |win: &mut ViewerWindow, c: &AppConfig| {
            assert!(win.render(&gpu, c, None, &AboutUpdateStatus::Idle))
        };
        render(&mut win, &config);
        if w == 1280 {
            for mode in ["drag", "stroke slider"] {
                let mut timings = vec![];
                if mode == "stroke slider" {
                    let ed = win.editor.as_mut().unwrap();
                    ed.panel = Some(Panel::Number(Field::Size));
                    render(&mut win, &config);
                }
                for i in 0..145 {
                    let start = Instant::now();
                    if mode == "drag" {
                        let ed = win.editor.as_mut().unwrap();
                        if i == 0 {
                            ed.pointer_down((3350., 1965.), 1., false);
                            assert!(matches!(ed.drag, Some(Drag::Move(..))))
                        }
                        ed.pointer_move((3350. + (i % 25) as f32, 1965. + (i % 10) as f32), false);
                    } else {
                        assert!(win.apply_slider_drag(Field::Size, 555. + (i % 35) as f32))
                    }
                    render(&mut win, &config);
                    if i >= 25 {
                        timings.push(start.elapsed().as_secs_f64() * 1000.)
                    }
                }
                win.editor.as_mut().unwrap().pointer_up();
                timings.sort_by(f64::total_cmp);
                println!(
                    "{mode}: 3840x2160, 100 annotations, 1280x800 window, 120 frames: mean {:.2} ms, median {:.2} ms, p95 {:.2} ms",
                    timings.iter().sum::<f64>() / 120.,
                    timings[60],
                    timings[113]
                );
            }
        }
        let mut cfg = config.clone();
        cfg.dark_mode = scale != 1.;
        {
            let ed = win.editor.as_mut().unwrap();
            ed.action(UiAction::EditPanel(Panel::Objects));
            ed.action(UiAction::EditCycle(false));
        }
        win.hovered = UiAction::EditLayer(win.editor.as_ref().unwrap().stack().next().unwrap().id);
        if let Some(dir) = &paths {
            SHOT.set(Some(format!("{dir}/{w}-long-list.png")));
        }
        render(&mut win, &cfg);
        let first = win
            .buttons
            .iter()
            .find(|b| matches!(b.action, UiAction::EditLayer(_)))
            .unwrap();
        let r = first.rect;
        assert_eq!(
            win.hit_test_button((r.left + r.right) / 2., (r.top + r.bottom) / 2.),
            first.action
        );
        assert!(
            win.buttons
                .iter()
                .any(|b| b.action == UiAction::EditListPage(true))
        );
        assert!(win.buttons.iter().all(|b| b.rect.left >= 0.
            && b.rect.right <= w as f32
            && b.rect.top >= 0.
            && b.rect.bottom <= h as f32));
        win.editor
            .as_mut()
            .unwrap()
            .action(UiAction::EditListPage(true));
        render(&mut win, &cfg);
        assert!(win.editor.as_ref().unwrap().first_object > 0);
        win.hovered = UiAction::None;
        win.editor.as_mut().unwrap().action(UiAction::EditListClose);
        render(&mut win, &cfg);
        let ed = win.editor.as_mut().unwrap();
        ed.doc.annotations.clear();
        draw(ed, Rect, (850., 520.), (2950., 1500.));
        ed.panel = Some(Panel::Color(true));
        ed.change_color([56, 189, 248]);
        ed.update(Field::FillAlpha, 25.);
        ed.finish();
        ed.panel = None;
        ed.set_tool(Text);
        ed.pointer_down((1180., 810.), 1., true);
        ed.insert_text("图片标注   LumaView");
        ed.update(Field::Size, 156.);
        ed.commit_typing();
        for (name, panel) in [
            ("text", None),
            ("objects", Some(Panel::Objects)),
            ("color", Some(Panel::Color(true))),
            ("more", Some(Panel::More)),
            ("size", Some(Panel::Number(Field::Size))),
            ("adjust", Some(Panel::Adjust)),
            ("tools", Some(Panel::Tools)),
            ("shape", None),
        ] {
            if name == "tools" && crate::layout::dock_count(w as f32 / scale) == 13 {
                continue;
            }
            if name == "shape" {
                let ed = win.editor.as_mut().unwrap();
                ed.selected = Some(ed.annotations[0].id);
                ed.tool = Rect;
            }
            win.editor.as_mut().unwrap().panel = panel;
            if let Some(dir) = &paths {
                SHOT.set(Some(format!("{dir}/{w}-{name}.png")))
            }
            render(&mut win, &cfg);
            if name == "color" && w == 360 {
                win.dragging_slider = Some(Field::Red);
                render(&mut win, &cfg);
                assert_eq!(win.sliders.len(), 1);
                assert!(win.sliders[0].track.top > h as f32 * 0.75);
                win.dragging_slider = None;
                render(&mut win, &cfg);
            }
            for button in &win.buttons {
                let b = button.rect;
                assert!(
                    b.left >= 0. && b.right <= w as f32 && b.top >= 0. && b.bottom <= h as f32,
                    "{name} {:?} outside {w}x{h}",
                    button.action
                );
            }
        }
        let ed = win.editor.as_mut().unwrap();
        ed.panel = Some(Panel::Pick(false));
        ed.pick_at
            .set(Some((w / 2, (h as f32 * 0.5 - scale * 26.) as i32)));
        render(&mut win, &cfg);
        let rgb = win.editor.as_ref().unwrap().picked.take().unwrap();
        assert_ne!(rgb, [0, 0, 0]);
        if w == 1280 {
            crate::edit_jobs::exercise_background_jobs(&mut win);
        }
        drop(win);
        unsafe { DestroyWindow(hwnd).unwrap() }
    }
}

#[test]
fn hex_and_opacity_follow_the_selected_channel() {
    let mut e = session();
    draw(&mut e, Ellipse, (24., 24.), (82., 120.));
    e.action(UiAction::EditPanel(Panel::Color(true)));
    e.input = Some("#12abFF".into());
    assert!(e.confirm_input());
    assert_eq!(e.style().fill, [18, 171, 255]);
    assert_eq!(e.style().fill_alpha, 100);
    e.action(UiAction::EditPanel(Panel::Number(Field::FillAlpha)));
    e.input = Some("54".into());
    assert!(e.confirm_input());
    assert_eq!(e.style().fill_alpha, 54);
    e.action(UiAction::EditPanel(Panel::Color(false)));
    e.action(UiAction::EditTransparent);
    assert_eq!((e.style().alpha, e.style().fill_alpha), (0, 54));
    e.undo();
    assert_eq!(e.annotations[0].style.alpha, 100);
    e.undo();
    assert_eq!(e.annotations[0].style.fill_alpha, 100);
}
#[test]
fn marker_joints_are_uniform_and_arrows_scale_in_image_space() {
    let mut e = session();
    e.set_tool(Highlighter);
    e.pointer_down((20., 20.), 1., true);
    for p in [(190., 20.), (20., 20.), (190., 20.)] {
        e.pointer_move(p, false)
    }
    e.pointer_up();
    let buf = crate::edit_render::bake(&e.snapshot()).unwrap();
    for x in 50..150 {
        assert!((90..=93).contains(&buf[4 * (320 * 20 + x) + 3]))
    }
    draw(&mut e, Arrow, (10., 50.), (280., 50.));
    let a = e.object().unwrap().arrow_head()[0];
    e.update(Field::Size, 20.);
    assert!(e.object().unwrap().arrow_head()[0].0 < a.0);
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_file_dialogs() {
    use crate::{
        app::{self, APP},
        dialog::{Leave, Prompt},
        dialog_input::{dialog_open, request_leave, save_to},
        input::{execute_action, handle_char, handle_key_down, handle_lbutton_down},
    };
    use std::fs;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    let dir = std::env::temp_dir().join(format!("lumaview-dialogs-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let original = dir.join("旅行照片.原图.png");
    let other = dir.join("照片2.png");
    let renamed = dir.join("夜景🌙.png");
    fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/logo-128.png"),
        &original,
    )
    .unwrap();
    fs::copy(&original, &other).unwrap();
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("LumaView dialog test"),
            WS_POPUP,
            0,
            0,
            920,
            580,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let second = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("LumaView second test"),
            WS_POPUP,
            0,
            0,
            360,
            260,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let second_key = second.0 as isize;
    let config = AppConfig {
        auto_check_updates: false,
        remember_window_bounds: false,
        ..Default::default()
    };
    app::init_state(
        Default::default(),
        hwnd,
        crossbeam_channel::unbounded().1,
        config,
    )
    .unwrap();
    let with_state = |f: &mut dyn FnMut(&mut app::AppState)| {
        APP.with(|cell| f(cell.borrow_mut().as_mut().unwrap()));
    };
    with_state(&mut |state| {
        let mut win = ViewerWindow::new(&state.gpu, hwnd, 920, 580, 1.).unwrap();
        win.apply_decoded(
            &lumaview_image::decode_image(&original).unwrap(),
            &state.config,
        );
        win.nav = lumaview_image::FolderNav::from_file(&original);
        win.zoom = 2.;
        let mut other_win = ViewerWindow::new(&state.gpu, second, 360, 260, 1.).unwrap();
        other_win.apply_decoded(
            &lumaview_image::decode_image(&original).unwrap(),
            &state.config,
        );
        other_win.nav = win.nav.clone();
        state.windows.insert(second_key, other_win);
        state.windows.insert(key, win);
        assert!(!state.restart_blocked());
        let w = state.windows.get_mut(&key).unwrap();
        w.paired = Some(second_key);
        w.fit_mode = false;
        w.pan_x = 12.;
        state.windows.get_mut(&second_key).unwrap().paired = Some(key);
        crate::review::sync(state, key);
        assert_eq!(state.windows[&second_key].zoom, 2.);
        assert_eq!(state.windows[&second_key].pan_x, 12.);
        crate::review::unpair(state, key);
        let w = state.windows.get_mut(&key).unwrap();
        w.meta.as_mut().unwrap().width = 30000;
        w.compute_fit_zoom(false);
        let fit = w.zoom;
        w.zoom_at(0.8, 460., 290.);
        assert!(w.zoom < fit);
        w.meta.as_mut().unwrap().width = 128;
        w.zoom = 2.;
        w.pan_x = 0.;
        w.pan_y = 0.;
        app::render_window(state, key);
    });
    let press = |vk| handle_key_down(hwnd, WPARAM(vk));
    let click = |action| {
        let point = APP.with(|cell| {
            let state = cell.borrow();
            let w = &state.as_ref().unwrap().windows[&key];
            let r = w.buttons.iter().find(|b| b.action == action).unwrap().rect;
            LPARAM((((r.top + r.bottom) as isize / 2) << 16) | ((r.left + r.right) as isize / 2))
        });
        handle_lbutton_down(hwnd, point);
    };
    let frame = |name: &str| {
        with_state(&mut |state| {
            if let Ok(dir) = std::env::var("LUMAVIEW_TEST_SHOTS") {
                SHOT.set(Some(format!("{dir}/{name}.png")));
            }
            app::render_window(state, key);
            let w = &state.windows[&key];
            for b in &w.buttons {
                let r = b.rect;
                assert!(
                    r.left >= 0.
                        && r.top >= 0.
                        && r.right <= w.surface.width as f32
                        && r.bottom <= w.surface.height as f32,
                    "{name} {:?}",
                    b.action
                );
                if w.dialog.is_some() {
                    assert!(matches!(
                        b.action,
                        UiAction::DialogInput
                            | UiAction::DialogCancel
                            | UiAction::DialogClose
                            | UiAction::DialogConfirm
                    ));
                }
            }
        })
    };
    press(0x71);
    assert!(dialog_open(hwnd));
    frame("rename");
    let point = |x: u16| LPARAM((267 << 16) | x as isize);
    handle_lbutton_down(hwnd, point(290));
    crate::input::handle_mouse_move(hwnd, point(319));
    crate::input::handle_lbutton_up(hwnd);
    with_state(&mut |state| {
        let field = state
            .windows
            .get_mut(&key)
            .unwrap()
            .dialog
            .as_mut()
            .unwrap()
            .input()
            .unwrap();
        assert_eq!(&field.text[field.selection.range()], "旅行");
        field.navigate(65, false, true);
        field.insert(&"旅途中的风景".repeat(14));
    });
    frame("long-name");
    press(36);
    with_state(&mut |state| {
        let field = state
            .windows
            .get_mut(&key)
            .unwrap()
            .dialog
            .as_mut()
            .unwrap()
            .input()
            .unwrap();
        assert_eq!(field.selection.cursor, 0);
        assert!(field.layout.borrow().as_ref().unwrap().caret.0 < 310);
    });
    execute_action(hwnd, UiAction::Next);
    execute_action(hwnd, UiAction::ZoomIn);
    press(27);
    assert!(!dialog_open(hwnd));
    with_state(&mut |state| {
        let win = state.windows.get_mut(&key).unwrap();
        assert_eq!(win.zoom, 2.);
        assert_eq!(win.nav.current(), Some(original.as_path()));
        win.surface.resize(&state.gpu, 720, 520, 2.).unwrap();
        state.config.dark_mode = true;
        win.context_menu = Some((700., 490.));
    });
    frame("context");
    click(UiAction::CtxRename);
    frame("rename-dark");
    for unit in "照片2".encode_utf16() {
        handle_char(hwnd, WPARAM(unit as usize));
    }
    press(13);
    assert!(dialog_open(hwnd) && original.is_file());
    frame("collision");
    crate::dialog_input::dialog_key(hwnd, 65, true, false);
    for unit in "夜景🌙".encode_utf16() {
        handle_char(hwnd, WPARAM(unit as usize));
    }
    press(13);
    assert!(!dialog_open(hwnd) && !original.exists() && renamed.is_file());
    with_state(&mut |state| {
        let mut peer = state.windows.remove(&second_key).unwrap();
        assert_eq!(peer.meta.take().unwrap().path, renamed);
        assert_eq!(peer.nav.current(), Some(renamed.as_path()));
    });
    unsafe { DestroyWindow(second).unwrap() };
    press(46);
    frame("recycle");
    click(UiAction::DialogCancel);
    assert!(renamed.is_file());
    with_state(&mut |state| {
        let win = state.windows.get_mut(&key).unwrap();
        assert_eq!(win.nav.current(), Some(renamed.as_path()));
        assert_eq!(win.meta.as_ref().unwrap().path, renamed);
        assert_eq!(win.zoom, 2.);
        win.surface.resize(&state.gpu, 960, 600, 1.5).unwrap();
        let mut ed = Studio::new(EditorSession::open(&renamed, 0, false, false).unwrap());
        draw(&mut ed, Rect, (5., 5.), (95., 95.));
        win.editor = Some(ed);
        assert!(state.restart_blocked());
    });
    press(0x71);
    assert!(!dialog_open(hwnd));
    execute_action(hwnd, UiAction::EditSaveOverwrite);
    frame("overwrite");
    click(UiAction::DialogClose);
    with_state(&mut |state| {
        let ed = state
            .windows
            .get_mut(&key)
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        ed.set_tool(Crop);
        ed.pointer_down((10., 10.), 1., false);
        ed.pointer_move((80., 80.), false);
        ed.pointer_up();
        assert!(ed.crop_draft.is_some());
    });
    for blocked in [
        UiAction::EditSaveOverwrite,
        UiAction::EditSave,
        UiAction::Copy,
        UiAction::CopyAndReturn,
    ] {
        execute_action(hwnd, blocked);
        with_state(&mut |state| {
            let w = &state.windows[&key];
            assert!(!w.output_busy());
            assert!(w.dialog.is_none());
            assert_eq!(w.toast.as_deref(), Some("请先完成标注或裁剪"));
        });
    }
    with_state(&mut |state| {
        state
            .windows
            .get_mut(&key)
            .unwrap()
            .editor
            .as_mut()
            .unwrap()
            .crop_draft = None;
    });
    save_to(hwnd, &renamed, other.clone());
    frame("replace");
    press(9);
    press(13);
    assert!(!dialog_open(hwnd));
    assert_eq!(fs::read(&other).unwrap(), fs::read(&renamed).unwrap());
    request_leave(hwnd, Leave::OpenDropped(vec![other.clone()]));
    press(27);
    request_leave(hwnd, Leave::CloseWindow);
    press(27);
    execute_action(hwnd, UiAction::EditExit);
    frame("discard");
    with_state(&mut |state| {
        let w = &state.windows[&key];
        assert!(matches!(
            w.dialog.as_ref().unwrap().prompt,
            Prompt::Discard(Leave::ExitEditor)
        ));
        assert!(w.editor.as_ref().unwrap().modified());
        state.config.dark_mode = false;
    });
    press(27);
    execute_action(hwnd, UiAction::EditSaveOverwrite);
    frame("overwrite-light");
    click(UiAction::DialogConfirm);
    let timeout = Instant::now() + std::time::Duration::from_secs(10);
    with_state(&mut |state| {
        assert!(state.restart_blocked());
        while state.windows[&key].output_busy() {
            assert!(Instant::now() < timeout);
            crate::edit_jobs::ready(state, key);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ed = state
            .windows
            .get_mut(&key)
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        assert!(!ed.modified());
        ed.undo();
    });
    assert_ne!(fs::read(&other).unwrap(), fs::read(&renamed).unwrap());
    execute_action(hwnd, UiAction::EditExit);
    press(13);
    with_state(&mut |state| assert!(state.windows[&key].editor.is_none()));
    APP.with(|cell| cell.take());
    unsafe { DestroyWindow(hwnd).unwrap() };
    fs::remove_file(other).unwrap();
    fs::remove_file(renamed).unwrap();
    fs::remove_dir(dir).unwrap();
}

pub(crate) fn two_frame_gif() -> Vec<u8> {
    let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    for c in [68, 76] {
        gif.extend_from_slice(&[
            33, 249, 4, 0, 10, 0, 0, 0, 44, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, c, 1, 0,
        ]);
    }
    gif.push(59);
    gif
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn viewer_matches_edit_and_export_for_all_orientations() {
    let gpu = SharedGpu::new().unwrap();
    let cfg = AppConfig {
        auto_check_updates: false,
        ..Default::default()
    };
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Transforms"),
            WS_POPUP,
            0,
            0,
            360,
            320,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let mut win = ViewerWindow::new(&gpu, hwnd, 360, 320, 1.).unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/logo-128.png");
    let decoded = lumaview_image::decode_image(&path).unwrap();
    win.apply_decoded(&decoded, &cfg);
    win.minimal = true;
    for angle in [0, 90, 180, 270] {
        for h in [false, true] {
            for v in [false, true] {
                win.rotation_deg = angle;
                win.flip_h = h;
                win.flip_v = v;
                SHOT.set(Some(String::new()));
                assert!(win.render(&gpu, &cfg, None, &AboutUpdateStatus::Idle));
                let screen = READBACK.take().unwrap();
                let ed = EditorSession::open(&path, angle, h, v).unwrap();
                let exported = crate::edit_render::bake(&ed.snapshot()).unwrap();
                for y in 1..127 {
                    for x in 1..127 {
                        let src = (y * 128 + x) * 4;
                        let dst = ((y + 96) * 360 + x + 116) * 4;
                        if exported[src + 3] == 255 {
                            for c in 0..3 {
                                assert!(
                                    screen[dst + c].abs_diff(exported[src + c]) <= 1,
                                    "{angle} {h} {v} x{x} y{y}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    drop(win);
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_manual_animation_and_minimal_mode() {
    use crate::app::{APP, init_state};
    use crate::input::execute_action;
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Animation"),
            WS_POPUP,
            0,
            0,
            600,
            360,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let key = hwnd.0 as isize;
    let config = AppConfig {
        play_animations: false,
        auto_check_updates: false,
        remember_window_bounds: false,
        ..Default::default()
    };
    init_state(
        Default::default(),
        hwnd,
        crossbeam_channel::unbounded().1,
        config,
    )
    .unwrap();
    let file = std::env::temp_dir().join(format!("lv-manual-{}.gif", std::process::id()));
    std::fs::write(&file, two_frame_gif()).unwrap();
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let s = b.as_mut().unwrap();
        let mut w = ViewerWindow::new(&s.gpu, hwnd, 600, 360, 1.).unwrap();
        w.apply_decoded(&lumaview_image::decode_image(&file).unwrap(), &s.config);
        assert!(!w.anim_playing && w.animated());
        s.windows.insert(key, w);
    });
    execute_action(hwnd, UiAction::ToggleAnimPlay);
    execute_action(hwnd, UiAction::Minimal);
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let w = b.as_mut().unwrap().windows.get_mut(&key).unwrap();
        assert!(w.anim_playing && w.minimal && w.buttons.is_empty());
        w.advance_anim_frame();
        assert_eq!(w.anim_index, 1);
    });
    execute_action(hwnd, UiAction::Minimal);
    execute_action(hwnd, UiAction::ToggleAnimPlay);
    APP.with(|cell| {
        let s = cell.take().unwrap();
        assert!(!s.windows[&key].anim_playing);
        assert!(
            s.windows[&key]
                .buttons
                .iter()
                .any(|b| b.action == UiAction::ToggleAnimPlay)
        );
    });
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
fn space_pan_respects_editor_inputs_and_tool_selection() {
    let mut ed = session();
    ed.action(UiAction::EditToolPen);
    assert!(ed.can_pan_canvas());
    assert_eq!(ed.tool, Pen);
    ed.input = Some("30".into());
    assert!(!ed.can_pan_canvas());
    ed.input = None;
    ed.pointer((3., 3.), 1., false);
    assert!(!ed.can_pan_canvas());
    ed.pointer_up();
    ed.action(UiAction::EditToolText);
    ed.pointer((20., 20.), 1., false);
    ed.pointer_up();
    assert!(ed.typing.is_some());
    assert!(!ed.can_pan_canvas());
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_preview_and_wheel_anchor() {
    use crate::decode_pool::PreviewEvent;
    let gpu = SharedGpu::new().unwrap();
    let cfg = AppConfig::default();
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Preview"),
            WS_POPUP,
            0,
            0,
            900,
            600,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let mut win = ViewerWindow::new(&gpu, hwnd, 900, 600, 1.).unwrap();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/theme-landscape.jpg");
    let full = lumaview_image::decode_image(&path).unwrap();
    let cfg = AppConfig {
        show_filmstrip: true,
        ..cfg
    };
    let mut photos: Vec<_> = (0..1010)
        .map(|i| path.with_file_name(format!("{i}.jpg")))
        .collect();
    photos[999] = path.clone();
    win.nav = lumaview_image::FolderNav::from_sorted_files(photos, &path);
    win.sync_layout(&cfg);
    let thumb = full.thumbnail(128).unwrap();
    let bitmap = win
        .surface
        .create_gpu_bitmap(thumb.meta.width, thumb.meta.height, thumb.pixels())
        .unwrap();
    for (_, photo) in win.visible_filmstrip_range() {
        win.thumb_bmps
            .insert(crate::decode_pool::path_cache_key(&photo), bitmap.clone());
    }
    win.apply_decoded(&full, &cfg);
    let mut ev = PreviewEvent {
        hwnd: hwnd.0 as isize,
        generation: 1,
        image: lumaview_image::loader::jpeg_preview(&std::fs::read(&path).unwrap(), true).unwrap(),
    };
    win.load_gen = 2;
    win.begin_load(&path);
    assert!(win.meta.is_none() && win.surface.image_bmp.is_none());
    assert!(!win.apply_preview(&ev));
    ev.generation = 2;
    assert!(win.apply_preview(&ev));
    assert!(win.meta.is_none());
    if let Ok(dir) = std::env::var("LUMAVIEW_TEST_SHOTS") {
        SHOT.set(Some(format!("{dir}/preview.png")));
    }
    assert!(win.render(&gpu, &cfg, None, &AboutUpdateStatus::Idle));
    assert!(
        win.buttons
            .iter()
            .any(|b| b.action == UiAction::SelectFilmstrip(999))
    );
    win.apply_decoded(&full, &cfg);
    assert!(!win.apply_preview(&ev));
    assert_eq!(
        win.surface.image_bmp_size,
        (full.meta.width, full.meta.height)
    );
    let point = (225., 384.);
    let before = win.screen_to_image(point.0, point.1).unwrap();
    let zoom = win.zoom;
    win.wheel_at(1., point);
    assert!(win.zoom > zoom && win.zoom < zoom * 1.18);
    win.wheel_at(1., point);
    let later = Instant::now() + std::time::Duration::from_secs(1);
    assert!(win.advance_wheel(later));
    assert!(!win.advance_wheel(later));
    assert!((win.zoom - zoom * 1.18 * 1.18).abs() < 0.00001);
    let after = win.screen_to_image(point.0, point.1).unwrap();
    assert!((before.0 - after.0).abs() < 0.001 && (before.1 - after.1).abs() < 0.001);
    win.wheel_at(-0.25, point);
    assert!(!win.advance_wheel(later));
    win.wheel_at(-1., point);
    win.compute_fit_zoom(false);
    assert!(!win.advance_wheel(later));
    assert_eq!(win.zoom, zoom);
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
}

#[test]
fn list_selection_copy_and_scroll_keep_history_intact() {
    let mut ed = session();
    for _ in 0..15 {
        draw(&mut ed, Rect, (10., 10.), (90., 90.));
    }
    let bottom = ed.annotations[0].id;
    let revision = ed.revision;
    ed.action(UiAction::EditPanel(Panel::Objects));
    ed.action(UiAction::EditLayer(bottom));
    ed.layout_objects(4);
    assert_eq!(ed.revision, revision);
    assert_eq!(ed.first_object, 11);
    assert_eq!(ed.tool, Select);
    assert_eq!(ed.selected, Some(bottom));
    ed.action(UiAction::EditListPage(false));
    assert_eq!(ed.first_object, 7);
    ed.scroll_objects(-1000.);
    assert_eq!(ed.first_object, 0);
    ed.action(UiAction::EditDuplicate);
    ed.layout_objects(4);
    assert_eq!(ed.first_object, 0);
    assert_eq!(ed.annotations.len(), 16);
    assert_eq!(ed.panel, Some(Panel::Objects));
    ed.action(UiAction::EditUndo);
    assert_eq!(ed.annotations.len(), 15);
    ed.action(UiAction::EditRedo);
    assert_eq!(ed.annotations.len(), 16);
    assert!(ed.cancel_input());
    assert_eq!(ed.panel, None);
    ed.set_tool(Crop);
    ed.pointer_down((20., 20.), 1., false);
    ed.pointer_move((100., 90.), false);
    ed.pointer_up();
    let draft = ed.crop_draft;
    ed.action(UiAction::EditCycle(false));
    assert!(draft.is_some());
    assert_eq!(ed.crop_draft, draft);
}

#[test]
fn visible_stack_matches_export_after_reorder_undo_and_redo() {
    let mut ed = session();
    for color in [[230, 30, 20], [10, 90, 210]] {
        draw(&mut ed, Rect, (20., 20.), (100., 100.));
        let mut style = ed.style();
        style.fill = color;
        style.fill_alpha = 100;
        ed.set_style(style);
        ed.finish();
    }
    let center = |ed: &Studio| {
        let bytes = crate::edit_render::bake(&ed.snapshot()).unwrap();
        let i = 4 * (320 * 50 + 50);
        bytes[i..i + 4].to_vec()
    };
    let bottom = ed.annotations[0].id;
    let top = ed.annotations[1].id;
    assert_eq!(center(&ed), [10, 90, 210, 255]);
    ed.action(UiAction::EditLayer(bottom));
    assert_eq!(ed.pointer_target((50., 50.), 1.), Some(bottom));
    ed.pointer((50., 50.), 1., false);
    ed.move_pointer((60., 50.), false);
    ed.pointer_up();
    assert_eq!(ed.annotations[0].rect.x0, 30.);
    assert_eq!(ed.annotations[1].rect.x0, 20.);
    ed.undo();
    ed.action(UiAction::EditLayer(bottom));
    ed.action(UiAction::EditReorder(true));
    assert_eq!(ed.hit((50., 50.), 1.), Some(bottom));
    assert_eq!(center(&ed), [230, 30, 20, 255]);
    ed.undo();
    assert_eq!(ed.hit((50., 50.), 1.), Some(top));
    assert_eq!(center(&ed), [10, 90, 210, 255]);
    ed.redo();
    assert_eq!(center(&ed), [230, 30, 20, 255]);
}

#[test]
fn editing_a_text_copy_preserves_the_original() {
    let mut ed = session();
    ed.set_tool(Text);
    ed.pointer((20., 20.), 1., false);
    ed.insert_text("说明 ✨");
    ed.commit_typing();
    ed.action(UiAction::EditDuplicate);
    assert!(ed.edit_selected_text());
    ed.insert_text(" 2");
    ed.commit_typing();
    assert_eq!(ed.annotations[0].text, "说明 ✨");
    assert_eq!(ed.annotations[1].text, "说明 ✨ 2");
    ed.undo();
    assert_eq!(ed.annotations[1].text, "说明 ✨");
    ed.undo();
    assert_eq!(ed.annotations.len(), 1);
}

#[test]
fn canvas_cursor_and_hover_track_tools_handles_crop_and_text() {
    use crate::studio::{CanvasHover, CursorKind, text_edit_box};
    use lumaview_editor::CropHandle;

    let mut ed = session();
    let tol = 5.0;

    // Text tool shows IBeam on blank canvas and keeps a readable minimum box when empty.
    ed.set_tool(Text);
    assert_eq!(
        ed.canvas_cursor(Some((30., 30.)), tol, false, false),
        CursorKind::IBeam
    );
    ed.pointer((30., 30.), tol, false);
    assert!(ed.typing.is_some());
    let text_box = text_edit_box(ed.object().unwrap(), 1.0);
    assert!(text_box.width() >= 76.0);
    let inside = (
        (text_box.x0 + text_box.x1) * 0.5,
        (text_box.y0 + text_box.y1) * 0.5,
    );
    assert_eq!(ed.probe_canvas(inside, tol, false), CanvasHover::TextBody);
    assert_eq!(
        ed.canvas_cursor(Some(inside), tol, false, false),
        CursorKind::IBeam
    );
    // Clicking inside the empty text box keeps it active instead of discarding it.
    ed.pointer(inside, tol, false);
    assert!(ed.typing.is_some());
    ed.pointer_up();
    ed.commit_typing();

    // Draw a rectangle and verify handle resize cursors + object hover + Alt force-draw override.
    ed.set_tool(Rect);
    assert_eq!(
        ed.canvas_cursor(Some((10., 10.)), tol, false, false),
        CursorKind::Cross
    );
    ed.pointer((10., 10.), tol, false);
    ed.move_pointer((60., 50.), false);
    ed.pointer_up();
    let rect_id = ed.selected.unwrap();

    assert_eq!(
        ed.probe_canvas((10., 10.), tol, false),
        CanvasHover::Handle(0)
    );
    assert_eq!(
        ed.canvas_cursor(Some((10., 10.)), tol, false, false),
        CursorKind::SizeNWSE
    );
    assert_eq!(
        ed.canvas_cursor(Some((60., 10.)), tol, false, false),
        CursorKind::SizeNESW
    );
    assert_eq!(
        ed.probe_canvas((10., 30.), tol, false),
        CanvasHover::Object(rect_id)
    );
    assert_eq!(
        ed.canvas_cursor(Some((10., 30.)), tol, false, false),
        CursorKind::Move
    );
    // Holding Alt forces new draw instead of grabbing the existing object.
    assert_eq!(ed.probe_canvas((10., 30.), tol, true), CanvasHover::None);
    assert_eq!(
        ed.canvas_cursor(Some((10., 30.)), tol, true, false),
        CursorKind::Cross
    );
    // Space pan overrides tool cursor.
    assert_eq!(
        ed.canvas_cursor(Some((5., 5.)), tol, false, true),
        CursorKind::Move
    );

    // Crop mode exposes directional cursors for all 8 handles and Move inside.
    ed.set_tool(Crop);
    ed.pointer((10., 10.), tol, false);
    ed.move_pointer((50., 50.), false);
    ed.pointer_up();
    assert_eq!(
        ed.probe_canvas((10., 10.), tol, false),
        CanvasHover::Crop(CropHandle::TopLeft)
    );
    assert_eq!(
        ed.canvas_cursor(Some((10., 10.)), tol, false, false),
        CursorKind::SizeNWSE
    );
    assert_eq!(
        ed.canvas_cursor(Some((30., 10.)), tol, false, false),
        CursorKind::SizeNS
    );
    assert_eq!(
        ed.canvas_cursor(Some((50., 30.)), tol, false, false),
        CursorKind::SizeWE
    );
    assert_eq!(
        ed.canvas_cursor(Some((50., 10.)), tol, false, false),
        CursorKind::SizeNESW
    );
    assert_eq!(
        ed.canvas_cursor(Some((30., 30.)), tol, false, false),
        CursorKind::Move
    );
}

#[test]
#[ignore = "requires a Windows desktop and Direct2D"]
fn native_export_dialog() {
    use crate::{
        app::{APP, init_state},
        dialog::Prompt,
        export::{Action, Current, Panel, dispatch, key, tick},
    };
    use lumaview_editor::export::{Format, Size};
    use std::fs;
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Export"),
            WS_POPUP,
            0,
            0,
            900,
            600,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let id = hwnd.0 as isize;
    init_state(
        Default::default(),
        hwnd,
        crossbeam_channel::unbounded().1,
        AppConfig {
            auto_check_updates: false,
            remember_window_bounds: false,
            ..Default::default()
        },
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("lv-export-ui-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("样片.png");
    let snap = session().snapshot();
    pipeline::export_image(&snap, (*snap.base_rgba).clone(), &path).unwrap();
    let original = fs::read(&path).unwrap();
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let s = b.as_mut().unwrap();
        for (w, h, scale, name) in [
            (360, 260, 1., "compact"),
            (960, 600, 1.5, "batch"),
            (900, 600, 1., "normal"),
            (360, 260, 1., "result"),
            (640, 480, 1., "empty"),
        ] {
            let mut win = ViewerWindow::new(&s.gpu, hwnd, w, h, scale).unwrap();
            let mut p = Panel::new((name != "empty").then(|| Current {
                path: "D:/Pictures/风景/山谷.png".into(),
                width: 3840,
                height: 2160,
                label: "含标注",
            }));
            if name != "empty" {
                p.options.format = Format::Jpeg;
                p.options.size = Size::Longest;
            }
            if name == "batch" || name == "result" {
                p.files = vec![path.clone(); 12];
            }
            if name == "result" {
                p.finished = true;
                p.report.successes = 10;
                p.report.bytes = 10240000;
                p.report.last = Some(path.clone());
                p.report.errors = vec![
                    ("一.gif".into(), "动图已跳过，请单独导出需要的帧".into());
                    2
                ];
            }
            win.show_dialog(Prompt::Export(Box::new(p)));
            if let Ok(shots) = std::env::var("LUMAVIEW_TEST_SHOTS") {
                SHOT.set(Some(format!("{shots}/export-{name}.png")));
            }
            assert!(win.render(&s.gpu, &s.config, None, &AboutUpdateStatus::Idle));
            assert!(!win.buttons.is_empty());
            for (i, button) in win.buttons.iter().enumerate() {
                assert!(matches!(button.action, UiAction::Export(_)));
                let r = button.rect;
                assert!(r.left >= 0. && r.top >= 0. && r.right <= w as f32 && r.bottom <= h as f32);
                for other in &win.buttons[..i] {
                    assert_ne!(button.action, other.action);
                    let q = other.rect;
                    assert!(
                        r.right <= q.left
                            || r.left >= q.right
                            || r.bottom <= q.top
                            || r.top >= q.bottom
                    );
                }
            }
        }
        let mut win = ViewerWindow::new(&s.gpu, hwnd, 900, 600, 1.).unwrap();
        win.apply_decoded(&lumaview_image::decode_image(&path).unwrap(), &s.config);
        let mut ed = Studio::new(EditorSession::open(&path, 0, false, false).unwrap());
        draw(&mut ed, Rect, (10., 10.), (300., 190.));
        ed.panel = Some(crate::studio::Panel::Color(true));
        ed.change_color([255, 0, 0]);
        ed.update(Field::FillAlpha, 100.);
        ed.finish();
        ed.panel = None;
        win.editor = Some(ed);
        s.windows.insert(id, win);
    });
    dispatch(hwnd, Action::Open);
    dispatch(hwnd, Action::Size(Size::Width));
    for k in [54, 52, 13] {
        assert!(key(hwnd, k, false, false));
    }
    let start = Instant::now();
    loop {
        if APP.with(|cell| {
            let mut b = cell.borrow_mut();
            let win = b.as_mut().unwrap().windows.get_mut(&id).unwrap();
            tick(win);
            let Prompt::Export(p) = &win.dialog.as_ref().unwrap().prompt else {
                panic!()
            };
            assert!(
                p.error.is_none() && p.report.errors.is_empty(),
                "{:?} {:?}",
                p.error,
                p.report.errors
            );
            assert!(win.editor.as_ref().unwrap().modified());
            p.finished
        }) {
            break;
        }
        assert!(start.elapsed().as_secs() < 10);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let folder = dir.join("LumaView 导出");
    let output = folder.join("样片_export.png");
    let ed = EditorSession::open(&output, 0, false, false).unwrap();
    assert_eq!((ed.width, ed.height), (64, 40));
    let center = (20 * 64 + 32) * 4;
    assert_eq!(&ed.base_rgba[center..center + 4], &[255, 0, 0, 255]);
    assert_eq!(fs::read(&path).unwrap(), original);
    dispatch(hwnd, Action::Close);
    APP.with(|cell| {
        assert!(cell.take().unwrap().windows[&id].dialog.is_none());
    });
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
    fs::remove_file(output).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_dir(folder).unwrap();
    fs::remove_dir(dir).unwrap();
}
