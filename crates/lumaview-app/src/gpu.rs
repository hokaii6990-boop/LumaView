use anyhow::{Context, Result};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_MATRIX_5X4_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1ColorMatrix, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_COLORMATRIX_PROP_COLOR_MATRIX, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_WRAP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_INTERPOLATION_MODE, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_LINE_JOIN_ROUND,
    D2D1_PROPERTY_TYPE_MATRIX_5X4, D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Bitmap1,
    ID2D1BitmapBrush1, ID2D1Device, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory, ID2D1Factory1,
    ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_SINGLETHREADED,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
    DXGI_ERROR_DRIVER_INTERNAL_ERROR, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{HRESULT, Interface, w};

pub fn is_device_lost_hr(hr: HRESULT) -> bool {
    matches!(
        hr,
        DXGI_ERROR_DEVICE_REMOVED
            | DXGI_ERROR_DEVICE_RESET
            | DXGI_ERROR_DEVICE_HUNG
            | DXGI_ERROR_DRIVER_INTERNAL_ERROR
            | D2DERR_RECREATE_TARGET
    )
}

/// Process-wide shared GPU & typography resources.
/// Created ONCE and shared across ALL open LumaView windows to crush multi-window RAM!
pub struct SharedGpu {
    pub d3d_device: ID3D11Device,
    pub d3d_context: ID3D11DeviceContext,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dwrite: IDWriteFactory,
    pub round_stroke: ID2D1StrokeStyle,
}

impl SharedGpu {
    pub fn new() -> Result<Self> {
        unsafe {
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut d3d_device: Option<ID3D11Device> = None;
            let mut d3d_context: Option<ID3D11DeviceContext> = None;

            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                Some(&mut d3d_context),
            );
            if hr.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    Some(&mut d3d_context),
                )
                .context("D3D11CreateDevice (Hardware & WARP) failed")?;
            }
            let d3d_device = d3d_device.context("missing ID3D11Device")?;
            let d3d_context = d3d_context.context("missing ID3D11DeviceContext")?;
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let dxgi_adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = dxgi_adapter.GetParent()?;

            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 4.0,
                ..Default::default()
            };
            let round_stroke = ID2D1Factory::CreateStrokeStyle(&d2d_factory, &stroke_props, None)?;

            Ok(Self {
                d3d_device,
                d3d_context,
                dxgi_factory,
                d2d_factory,
                d2d_device,
                dwrite,
                round_stroke,
            })
        }
    }

    pub fn recreate(&mut self) -> Result<()> {
        *self = Self::new()?;
        Ok(())
    }

    pub fn create_text_format(
        &self,
        size: f32,
        weight: FontWeight,
        centered: bool,
    ) -> Result<IDWriteTextFormat> {
        self.create_aligned_text_format(
            size,
            weight,
            if centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            },
        )
    }

    pub fn create_aligned_text_format(
        &self,
        size: f32,
        weight: FontWeight,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        let w_enum = match weight {
            FontWeight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
            FontWeight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            FontWeight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        unsafe {
            let fmt = self.dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                w_enum,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetTextAlignment(align)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(fmt)
        }
    }

    fn filename_format(&self, size: f32, weight: FontWeight) -> Result<IDWriteTextFormat> {
        let fmt = self.create_text_format(size, weight, false)?;
        unsafe {
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            fmt.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;
        }
        Ok(fmt)
    }

    pub fn create_top_text_format(
        &self,
        size: f32,
        weight: FontWeight,
    ) -> Result<IDWriteTextFormat> {
        let fmt = self.create_text_format(size, weight, false)?;
        unsafe {
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        }
        Ok(fmt)
    }

    pub fn create_wrapped_text_format(
        &self,
        size: f32,
        weight: FontWeight,
    ) -> Result<IDWriteTextFormat> {
        let fmt = self.create_text_format(size, weight, true)?;
        unsafe {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        Ok(fmt)
    }

    pub fn create_left_wrapped_text_format(
        &self,
        size: f32,
        weight: FontWeight,
    ) -> Result<IDWriteTextFormat> {
        let fmt = self.create_top_text_format(size, weight)?;
        unsafe {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        Ok(fmt)
    }

    pub fn measure_text_width(&self, fmt: &IDWriteTextFormat, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&wide, fmt, 8000.0, 400.0) {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return metrics.widthIncludingTrailingWhitespace.ceil();
                }
            }
        }
        (text.chars().count() as f32) * 10.0
    }
}

#[derive(Debug, Clone, Copy)]
pub enum FontWeight {
    Normal,
    Medium,
    SemiBold,
}

/// Lightweight per-window swapchain + Direct2D DeviceContext bound to the shared GPU device.
pub struct WindowSurface {
    pub hwnd: HWND,
    pub swapchain: IDXGISwapChain1,
    pub dc: ID2D1DeviceContext,
    pub target_bmp: Option<ID2D1Bitmap1>,
    pub brush: ID2D1SolidColorBrush,
    pub color_matrix_effect: Option<ID2D1Effect>,
    pub checker_light: ID2D1BitmapBrush1,
    pub checker_dark: ID2D1BitmapBrush1,
    pub settings_art: std::cell::OnceCell<crate::settings_ui::SettingsArt>,
    pub image_bmp: Option<ID2D1Bitmap1>,
    pub image_bmp_size: (u32, u32),
    pub width: u32,
    pub height: u32,
    pub dpi_scale: f32,
    pub font_title: IDWriteTextFormat,
    pub font_heading: IDWriteTextFormat,
    pub font_section: IDWriteTextFormat,
    pub font_body: IDWriteTextFormat,
    pub font_filename: IDWriteTextFormat,
    pub font_body_right: IDWriteTextFormat,
    pub font_body_wrap: IDWriteTextFormat,
    pub font_badge: IDWriteTextFormat,
    pub font_small: IDWriteTextFormat,
    pub font_hint: IDWriteTextFormat,
    pub font_error: IDWriteTextFormat,
}

unsafe fn create_checker_brush(
    dc: &ID2D1DeviceContext,
    a: [u8; 4],
    b: [u8; 4],
) -> Result<ID2D1BitmapBrush1> {
    let pixels: [u8; 16] = [
        a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], b[0], b[1], b[2], b[3], a[0], a[1], a[2],
        a[3],
    ];
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        ..Default::default()
    };
    let size = D2D_SIZE_U {
        width: 2,
        height: 2,
    };
    unsafe {
        let bmp = dc.CreateBitmap(
            size,
            Some(pixels.as_ptr() as *const std::ffi::c_void),
            8,
            &props,
        )?;
        let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        Ok(dc.CreateBitmapBrush(&bmp, Some(&brush_props), None)?)
    }
}

/// Bilinear downsampler for oversized images exceeding GPU `GetMaximumBitmapSize()`.
fn resample_bgra_bilinear(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let sx_scale = src_w as f32 / dst_w as f32;
    let sy_scale = src_h as f32 / dst_h as f32;
    let sw_max = (src_w - 1) as f32;
    let sh_max = (src_h - 1) as f32;
    let stride = src_w as usize * 4;

    for dy in 0..dst_h {
        let fy = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, sh_max);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(src_h as usize - 1);
        let wy = fy - y0 as f32;
        let row0 = &src[y0 * stride..];
        let row1 = &src[y1 * stride..];
        let dst_row = &mut out[(dy as usize) * (dst_w as usize) * 4..];

        for dx in 0..dst_w {
            let fx = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, sw_max);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(src_w as usize - 1);
            let wx = fx - x0 as f32;

            let w00 = (1.0 - wx) * (1.0 - wy);
            let w10 = wx * (1.0 - wy);
            let w01 = (1.0 - wx) * wy;
            let w11 = wx * wy;

            let p00 = x0 * 4;
            let p10 = x1 * 4;
            let d4 = dx as usize * 4;
            for c in 0..4 {
                let v = row0[p00 + c] as f32 * w00
                    + row0[p10 + c] as f32 * w10
                    + row1[p00 + c] as f32 * w01
                    + row1[p10 + c] as f32 * w11;
                dst_row[d4 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

impl WindowSurface {
    pub fn new(
        gpu: &SharedGpu,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<Self> {
        let w = width.max(1);
        let h = height.max(1);

        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };

            let swapchain = gpu.dxgi_factory.CreateSwapChainForHwnd(
                &gpu.d3d_device,
                hwnd,
                &desc,
                None,
                None,
            )?;

            let dc: ID2D1DeviceContext = gpu
                .d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
                .cast()?;
            dc.SetDpi(96.0, 96.0);

            let brush = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;

            let color_matrix_effect = dc.CreateEffect(&CLSID_D2D1ColorMatrix).ok();

            let font_title = gpu.filename_format(13.5 * dpi_scale, FontWeight::SemiBold)?;
            let font_heading =
                gpu.create_text_format(17.0 * dpi_scale, FontWeight::SemiBold, false)?;
            let font_section =
                gpu.create_text_format(11.5 * dpi_scale, FontWeight::SemiBold, false)?;
            let font_body = gpu.create_text_format(12.5 * dpi_scale, FontWeight::Normal, false)?;
            let font_body_right = gpu.create_aligned_text_format(
                12.0 * dpi_scale,
                FontWeight::Normal,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?;
            let font_body_wrap =
                gpu.create_left_wrapped_text_format(11.5 * dpi_scale, FontWeight::Normal)?;
            let font_badge = gpu.create_text_format(11.5 * dpi_scale, FontWeight::Medium, true)?;
            let font_small = gpu.create_text_format(10.5 * dpi_scale, FontWeight::Medium, true)?;
            let font_hint = gpu.create_text_format(14.5 * dpi_scale, FontWeight::SemiBold, true)?;
            let font_error =
                gpu.create_wrapped_text_format(13.0 * dpi_scale, FontWeight::Normal)?;
            let checker_light =
                create_checker_brush(&dc, [236, 233, 230, 255], [250, 249, 248, 255])?;
            let checker_dark = create_checker_brush(&dc, [38, 34, 30, 255], [52, 47, 42, 255])?;

            let mut surface = Self {
                hwnd,
                swapchain,
                dc,
                target_bmp: None,
                brush,
                color_matrix_effect,
                checker_light,
                checker_dark,
                settings_art: Default::default(),
                image_bmp: None,
                image_bmp_size: (0, 0),
                width: w,
                height: h,
                dpi_scale,
                font_title,
                font_heading,
                font_section,
                font_body,
                font_filename: gpu.filename_format(11.5 * dpi_scale, FontWeight::Normal)?,
                font_body_right,
                font_body_wrap,
                font_badge,
                font_small,
                font_hint,
                font_error,
            };
            surface.bind_backbuffer()?;
            Ok(surface)
        }
    }

    pub fn rebuild(&mut self, gpu: &SharedGpu) -> Result<()> {
        let rebuilt = Self::new(gpu, self.hwnd, self.width, self.height, self.dpi_scale)?;
        *self = rebuilt;
        Ok(())
    }

    fn bind_backbuffer(&mut self) -> Result<()> {
        unsafe {
            let backbuffer: IDXGISurface = self.swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = self
                .dc
                .CreateBitmapFromDxgiSurface(&backbuffer, Some(&props))?;
            self.dc.SetTarget(&bmp);
            self.target_bmp = Some(bmp);
            Ok(())
        }
    }

    pub fn resize(
        &mut self,
        gpu: &SharedGpu,
        width: u32,
        height: u32,
        dpi_scale: f32,
    ) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if (dpi_scale - self.dpi_scale).abs() > 0.01 {
            self.dpi_scale = dpi_scale;
            self.font_title = gpu.filename_format(13.5 * dpi_scale, FontWeight::SemiBold)?;
            self.font_heading =
                gpu.create_text_format(17.0 * dpi_scale, FontWeight::SemiBold, false)?;
            self.font_section =
                gpu.create_text_format(11.5 * dpi_scale, FontWeight::SemiBold, false)?;
            self.font_filename = gpu.filename_format(11.5 * dpi_scale, FontWeight::Normal)?;
            self.font_body = gpu.create_text_format(12.5 * dpi_scale, FontWeight::Normal, false)?;
            self.font_body_right = gpu.create_aligned_text_format(
                12.0 * dpi_scale,
                FontWeight::Normal,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?;
            self.font_body_wrap =
                gpu.create_left_wrapped_text_format(11.5 * dpi_scale, FontWeight::Normal)?;
            self.font_badge = gpu.create_text_format(11.5 * dpi_scale, FontWeight::Medium, true)?;
            self.font_small = gpu.create_text_format(10.5 * dpi_scale, FontWeight::Medium, true)?;
            self.font_hint =
                gpu.create_text_format(14.5 * dpi_scale, FontWeight::SemiBold, true)?;
            self.font_error =
                gpu.create_wrapped_text_format(13.0 * dpi_scale, FontWeight::Normal)?;
        }
        if w == self.width && h == self.height {
            return Ok(());
        }
        unsafe {
            self.dc.SetTarget(None);
            self.target_bmp = None;
            self.swapchain
                .ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.width = w;
            self.height = h;
            self.bind_backbuffer()?;
        }
        Ok(())
    }

    pub fn create_gpu_bitmap(
        &self,
        width: u32,
        height: u32,
        bgra_premul: &[u8],
    ) -> Result<(ID2D1Bitmap1, (u32, u32))> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        let max_dim = unsafe { self.dc.GetMaximumBitmapSize() }.max(4096);
        let (up_w, up_h, scaled_buf) = if width > max_dim || height > max_dim {
            let scale = (max_dim as f64 / width as f64).min(max_dim as f64 / height as f64);
            let nw = ((width as f64 * scale).round() as u32).max(1).min(max_dim);
            let nh = ((height as f64 * scale).round() as u32).max(1).min(max_dim);
            let out = resample_bgra_bilinear(bgra_premul, width, height, nw, nh);
            (nw, nh, Some(out))
        } else {
            (width, height, None)
        };
        let upload_slice = scaled_buf.as_deref().unwrap_or(bgra_premul);
        let size = D2D_SIZE_U {
            width: up_w,
            height: up_h,
        };
        let bmp = unsafe {
            self.dc.CreateBitmap(
                size,
                Some(upload_slice.as_ptr() as *const std::ffi::c_void),
                up_w * 4,
                &props,
            )?
        };
        Ok((bmp, (up_w, up_h)))
    }

    /// Uploads premultiplied BGRA8 pixels to the main GPU-resident `ID2D1Bitmap1`.
    pub fn upload_image(&mut self, width: u32, height: u32, bgra_premul: &[u8]) -> Result<()> {
        let (bmp, sz) = self.create_gpu_bitmap(width, height, bgra_premul)?;
        self.image_bmp = Some(bmp);
        self.image_bmp_size = sz;
        Ok(())
    }

    /// Draws `bmp`, optionally routing through the zero-copy `CLSID_D2D1ColorMatrix` GPU effect!
    pub unsafe fn draw_bitmap_filtered(
        &self,
        bmp: &ID2D1Bitmap1,
        matrix_5x4: Option<&[f32; 20]>,
        interp: D2D1_INTERPOLATION_MODE,
    ) {
        unsafe {
            if let (Some(m), Some(eff)) = (matrix_5x4, &self.color_matrix_effect) {
                let mut d2d_mat = D2D_MATRIX_5X4_F::default();
                d2d_mat.Anonymous.m = *m;
                let bytes = std::slice::from_raw_parts(
                    (&d2d_mat as *const D2D_MATRIX_5X4_F).cast::<u8>(),
                    std::mem::size_of::<D2D_MATRIX_5X4_F>(),
                );
                eff.SetInput(0, bmp, true);
                if eff
                    .SetValue(
                        D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                        D2D1_PROPERTY_TYPE_MATRIX_5X4,
                        bytes,
                    )
                    .is_ok()
                    && let Ok(out_img) = eff.GetOutput()
                {
                    self.dc.DrawImage(
                        &out_img,
                        None,
                        None,
                        interp,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                    return;
                }
            }
            self.dc
                .DrawImage(bmp, None, None, interp, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        }
    }

    /// Samples a single pixel `(x, y)` directly from the GPU swapchain backbuffer (0 persistent RAM!).
    pub fn sample_backbuffer_pixel(&self, gpu: &SharedGpu, x: i32, y: i32) -> Option<[u8; 3]> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        unsafe {
            let back: ID3D11Texture2D = self.swapchain.GetBuffer(0).ok()?;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            gpu.d3d_device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .ok()?;
            let staging = staging?;
            let src_box = windows::Win32::Graphics::Direct3D11::D3D11_BOX {
                left: x as u32,
                top: y as u32,
                front: 0,
                right: x as u32 + 1,
                bottom: y as u32 + 1,
                back: 1,
            };
            gpu.d3d_context
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, &back, 0, Some(&src_box));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.d3d_context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;
            let px = std::slice::from_raw_parts(mapped.pData as *const u8, 4);
            let rgb = [px[2], px[1], px[0]];
            gpu.d3d_context.Unmap(&staging, 0);
            Some(rgb)
        }
    }

    pub fn clear_image(&mut self) {
        self.image_bmp = None;
        self.image_bmp_size = (0, 0);
    }

    /// Presents the backbuffer. Returns `false` if GPU device loss was reported and needs recovery.
    pub fn present(&self, end_draw_hr: HRESULT) -> bool {
        if is_device_lost_hr(end_draw_hr) {
            return false;
        }
        unsafe {
            let hr = self.swapchain.Present(0, DXGI_PRESENT(0));
            !is_device_lost_hr(hr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_lost_detection_matches_dxgi_and_d2d_codes() {
        assert!(is_device_lost_hr(DXGI_ERROR_DEVICE_REMOVED));
        assert!(is_device_lost_hr(DXGI_ERROR_DEVICE_RESET));
        assert!(is_device_lost_hr(D2DERR_RECREATE_TARGET));
        assert!(!is_device_lost_hr(HRESULT(0)));
    }

    #[test]
    fn bilinear_downsampler_averages_2x2_quadrant() {
        let src = vec![
            0, 0, 0, 255, 100, 100, 100, 255, // row 0
            0, 0, 0, 255, 100, 100, 100, 255, // row 1
        ];
        let out = resample_bgra_bilinear(&src, 2, 2, 1, 1);
        assert_eq!(out, vec![50, 50, 50, 255]);
    }
}
