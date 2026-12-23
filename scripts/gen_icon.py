#!/usr/bin/env python3
"""Generate LumaView app icon (光彩棱镜) and 14 per-format Windows file-type icons."""

from __future__ import annotations

import math
import struct
import sys
from dataclasses import dataclass
from io import BytesIO
from pathlib import Path
from typing import Iterable

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT_DIR = Path(__file__).resolve().parent.parent
ASSETS_DIR = ROOT_DIR / "assets"
ICONS_DIR = ASSETS_DIR / "icons"
ASSETS_DIR.mkdir(parents=True, exist_ok=True)
ICONS_DIR.mkdir(parents=True, exist_ok=True)

ICO_SIZES = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
RENDER_SIZE = 512  # 8x supersampled over 64x64 unit grid -> crisp Lanczos downsampling


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * max(0.0, min(1.0, t))


def lerp_rgb(c0: tuple[int, int, int], c1: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return (
        int(round(lerp(c0[0], c1[0], t))),
        int(round(lerp(c0[1], c1[1], t))),
        int(round(lerp(c0[2], c1[2], t))),
    )


def sample_cubic(
    p0: tuple[float, float],
    p1: tuple[float, float],
    p2: tuple[float, float],
    p3: tuple[float, float],
    steps: int = 24,
) -> list[tuple[float, float]]:
    pts = []
    for i in range(steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = (
            mt**3 * p0[0]
            + 3 * mt**2 * t * p1[0]
            + 3 * mt * t**2 * p2[0]
            + t**3 * p3[0]
        )
        y = (
            mt**3 * p0[1]
            + 3 * mt**2 * t * p1[1]
            + 3 * mt * t**2 * p2[1]
            + t**3 * p3[1]
        )
        pts.append((x, y))
    return pts


def sample_quad(
    p0: tuple[float, float],
    p1: tuple[float, float],
    p2: tuple[float, float],
    steps: int = 16,
) -> list[tuple[float, float]]:
    pts = []
    for i in range(steps + 1):
        t = i / steps
        mt = 1.0 - t
        x = mt**2 * p0[0] + 2 * mt * t * p1[0] + t**2 * p2[0]
        y = mt**2 * p0[1] + 2 * mt * t * p1[1] + t**2 * p2[1]
        pts.append((x, y))
    return pts


def scale_pts(pts: Iterable[tuple[float, float]], s: float) -> list[tuple[float, float]]:
    return [(x * s, y * s) for x, y in pts]


def make_linear_gradient(
    size: int,
    p0: tuple[float, float],
    p1: tuple[float, float],
    stops: list[tuple[float, tuple[int, int, int, int]]],
) -> Image.Image:
    """Create a smooth directional linear gradient RGBA image."""
    img = Image.new("RGBA", (size, size))
    px = img.load()
    dx = p1[0] - p0[0]
    dy = p1[1] - p0[1]
    denom = dx * dx + dy * dy or 1.0
    for y in range(size):
        vy = y - p0[1]
        for x in range(size):
            t = ((x - p0[0]) * dx + vy * dy) / denom
            t = max(0.0, min(1.0, t))
            c = stops[-1][1]
            for idx in range(len(stops) - 1):
                t0, c0 = stops[idx]
                t1, c1 = stops[idx + 1]
                if t <= t1:
                    u = (t - t0) / (t1 - t0) if t1 > t0 else 0.0
                    c = (
                        int(round(lerp(c0[0], c1[0], u))),
                        int(round(lerp(c0[1], c1[1], u))),
                        int(round(lerp(c0[2], c1[2], u))),
                        int(round(lerp(c0[3], c1[3], u))),
                    )
                    break
            px[x, y] = c
    return img


def make_radial_gradient(
    size: int,
    center: tuple[float, float],
    radius: float,
    stops: list[tuple[float, tuple[int, int, int, int]]],
) -> Image.Image:
    img = Image.new("RGBA", (size, size))
    px = img.load()
    cx, cy = center
    r_inv = 1.0 / max(radius, 1e-6)
    for y in range(size):
        dy = y - cy
        for x in range(size):
            t = min(1.0, math.hypot(x - cx, dy) * r_inv)
            c = stops[-1][1]
            for idx in range(len(stops) - 1):
                t0, c0 = stops[idx]
                t1, c1 = stops[idx + 1]
                if t <= t1:
                    u = (t - t0) / (t1 - t0) if t1 > t0 else 0.0
                    c = (
                        int(round(lerp(c0[0], c1[0], u))),
                        int(round(lerp(c0[1], c1[1], u))),
                        int(round(lerp(c0[2], c1[2], u))),
                        int(round(lerp(c0[3], c1[3], u))),
                    )
                    break
            px[x, y] = c
    return img


def apply_mask_composite(base: Image.Image, layer: Image.Image, mask: Image.Image) -> Image.Image:
    clipped = Image.new("RGBA", base.size, (0, 0, 0, 0))
    clipped.paste(layer, (0, 0), mask)
    return Image.alpha_composite(base, clipped)


def load_semibold_font(px_size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for path in [
        Path(r"C:\Windows\Fonts\seguisb.ttf"),
        Path(r"C:\Windows\Fonts\segoeuib.ttf"),
        Path(r"C:\Windows\Fonts\arialbd.ttf"),
    ]:
        if path.is_file():
            return ImageFont.truetype(str(path), px_size)
    return ImageFont.load_default()


def save_multi_size_ico(path: Path, frames: dict[int, Image.Image]) -> None:
    """Write a Windows ICO containing PNG-encoded 32-bpp frames in ascending size order."""
    ordered = sorted(frames.items(), key=lambda kv: kv[0])
    payloads: list[tuple[int, bytes]] = []
    for sz, im in ordered:
        buf = BytesIO()
        im.save(buf, format="PNG", optimize=True)
        payloads.append((sz, buf.getvalue()))

    header = struct.pack("<HHH", 0, 1, len(payloads))
    entries = bytearray()
    body = bytearray()
    offset = 6 + 16 * len(payloads)
    for sz, data in payloads:
        dim = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset))
        body.extend(data)
        offset += len(data)
    path.write_bytes(header + bytes(entries) + bytes(body))


# ---------------------------------------------------------------------------
# 1. App Icon: 光彩棱镜 (Frost Pearl Chromatic Prism)
# ---------------------------------------------------------------------------

APP_SVG = """<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 64 64" fill="none">
  <defs>
    <linearGradient id="pearlBase" x1="6" y1="4" x2="58" y2="60" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#FFFFFF"/>
      <stop offset="55%" stop-color="#F1F5F9"/>
      <stop offset="100%" stop-color="#E2E8F0"/>
    </linearGradient>
    <linearGradient id="cyanIndigo" x1="12" y1="12" x2="40" y2="42" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#38BDF8"/>
      <stop offset="55%" stop-color="#3B82F6"/>
      <stop offset="100%" stop-color="#6366F1"/>
    </linearGradient>
    <linearGradient id="amberCoral" x1="26" y1="22" x2="52" y2="50" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#FBBF24"/>
      <stop offset="50%" stop-color="#FB7185"/>
      <stop offset="100%" stop-color="#E11D48"/>
    </linearGradient>
    <radialGradient id="refractiveGlow" cx="0.45" cy="0.45" r="0.55">
      <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.95"/>
      <stop offset="55%" stop-color="#E0F2FE" stop-opacity="0.45"/>
      <stop offset="100%" stop-color="#FFFFFF" stop-opacity="0"/>
    </radialGradient>
    <clipPath id="sqMain"><rect x="4" y="4" width="56" height="56" rx="15.5"/></clipPath>
    <clipPath id="c1Clip"><circle cx="26.5" cy="26.5" r="14.5"/></clipPath>
  </defs>
  <g clip-path="url(#sqMain)">
    <rect x="4" y="4" width="56" height="56" fill="url(#pearlBase)"/>
    <circle cx="26.5" cy="26.5" r="14.5" fill="url(#cyanIndigo)" opacity="0.92"/>
    <circle cx="38.5" cy="37.5" r="12.5" fill="url(#amberCoral)" opacity="0.88"/>
    <g clip-path="url(#c1Clip)">
      <circle cx="38.5" cy="37.5" r="12.5" fill="url(#refractiveGlow)"/>
    </g>
  </g>
</svg>
"""


def render_app_icon(size: int = RENDER_SIZE) -> Image.Image:
    s = size / 64.0
    aa = 2  # draw masks at 2x for ultra-smooth circular edges
    hi = size * aa
    sh = hi / 64.0

    # Soft shadow under squircle so white pearl separates cleanly on light taskbars
    shadow = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    sd.rounded_rectangle(
        [4 * s, 5.2 * s, 60 * s, 61.2 * s],
        radius=15.5 * s,
        fill=(15, 23, 42, 34),
    )
    shadow = shadow.filter(ImageFilter.GaussianBlur(radius=1.8 * s))

    # Squircle mask (2x SSAA -> downsampled)
    sq_mask_hi = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(sq_mask_hi).rounded_rectangle(
        [4 * sh, 4 * sh, 60 * sh, 60 * sh],
        radius=15.5 * sh,
        fill=255,
    )
    sq_mask = sq_mask_hi.resize((size, size), Image.Resampling.LANCZOS)

    pearl_grad = make_linear_gradient(
        size,
        (6 * s, 4 * s),
        (58 * s, 60 * s),
        [
            (0.0, (255, 255, 255, 255)),
            (0.55, (241, 245, 249, 255)),
            (1.0, (226, 232, 240, 255)),
        ],
    )
    canvas = apply_mask_composite(shadow, pearl_grad, sq_mask)

    # Back optical lens: sky -> blue -> indigo
    c1_mask_hi = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(c1_mask_hi).ellipse(
        [(26.5 - 14.5) * sh, (26.5 - 14.5) * sh, (26.5 + 14.5) * sh, (26.5 + 14.5) * sh],
        fill=int(round(255 * 0.92)),
    )
    c1_mask = c1_mask_hi.resize((size, size), Image.Resampling.LANCZOS)
    c1_grad = make_linear_gradient(
        size,
        (12 * s, 12 * s),
        (40 * s, 42 * s),
        [
            (0.0, (56, 189, 248, 255)),
            (0.55, (59, 130, 246, 255)),
            (1.0, (99, 102, 241, 255)),
        ],
    )
    canvas = apply_mask_composite(canvas, c1_grad, c1_mask)

    # Front optical lens: amber -> coral -> crimson
    c2_mask_hi = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(c2_mask_hi).ellipse(
        [(38.5 - 12.5) * sh, (37.5 - 12.5) * sh, (38.5 + 12.5) * sh, (37.5 + 12.5) * sh],
        fill=int(round(255 * 0.88)),
    )
    c2_mask = c2_mask_hi.resize((size, size), Image.Resampling.LANCZOS)
    c2_grad = make_linear_gradient(
        size,
        (26 * s, 22 * s),
        (52 * s, 50 * s),
        [
            (0.0, (251, 191, 36, 255)),
            (0.50, (251, 113, 133, 255)),
            (1.0, (225, 29, 72, 255)),
        ],
    )
    canvas = apply_mask_composite(canvas, c2_grad, c2_mask)

    # Refractive overlap highlight inside intersection of C1 and C2
    c1_full_hi = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(c1_full_hi).ellipse(
        [(26.5 - 14.5) * sh, (26.5 - 14.5) * sh, (26.5 + 14.5) * sh, (26.5 + 14.5) * sh],
        fill=255,
    )
    c2_full_hi = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(c2_full_hi).ellipse(
        [(38.5 - 12.5) * sh, (37.5 - 12.5) * sh, (38.5 + 12.5) * sh, (37.5 + 12.5) * sh],
        fill=255,
    )
    c1_full = c1_full_hi.resize((size, size), Image.Resampling.LANCZOS)
    c2_full = c2_full_hi.resize((size, size), Image.Resampling.LANCZOS)
    inter_mask = Image.eval(
        Image.composite(c2_full, Image.new("L", (size, size), 0), c1_full),
        lambda v: v,
    )
    glow_grad = make_radial_gradient(
        size,
        (37.25 * s, 36.25 * s),
        13.75 * s,
        [
            (0.0, (255, 255, 255, 242)),
            (0.55, (224, 242, 254, 115)),
            (1.0, (255, 255, 255, 0)),
        ],
    )
    canvas = apply_mask_composite(canvas, glow_grad, inter_mask)

    # Whisper-soft edge rim so white pearl reads cleanly on light backgrounds without looking bordered
    rim = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(rim).rounded_rectangle(
        [4 * s, 4 * s, 60 * s, 60 * s],
        radius=15.5 * s,
        outline=(15, 23, 42, 20),
        width=max(1, int(round(0.65 * s))),
    )
    return Image.alpha_composite(canvas, rim)


# ---------------------------------------------------------------------------
# 2. File-Type Icons (14 formats, minimalist chamfered card + 4 category glyphs)
# ---------------------------------------------------------------------------

CATEGORY_PALETTE: dict[str, tuple[tuple[int, int, int, int], tuple[int, int, int, int]]] = {
    "photo": ((45, 92, 108, 255), (103, 144, 156, 255)),    # muted fjord slate-teal
    "gif":   ((98, 76, 134, 255), (146, 128, 178, 255)),   # muted iris plum
    "svg":   ((46, 102, 156, 255), (106, 150, 194, 255)),  # muted blueprint blue
    "raw":   ((60, 66, 76, 255), (115, 122, 134, 255)),    # charcoal titanium
}

CARD_RIM_TOP = (204, 210, 219, 255)
CARD_RIM_BOT = (182, 190, 202, 255)
CARD_FACE_TOP = (255, 255, 255, 255)
CARD_FACE_BOT = (244, 246, 250, 255)
LABEL_COLOR = (52, 64, 84, 255)
SMALL_TEXTLESS_MAX_PX = 24  # hide extension label at 16px & 24px, enlarge centered glyph


@dataclass(frozen=True)
class FormatSpec:
    slug: str
    label: str
    category: str
    font_units: float = 11.8
    tracking: float = 0.45


FORMATS: list[FormatSpec] = [
    FormatSpec("png", "PNG", "photo"),
    FormatSpec("jpg", "JPG", "photo"),
    FormatSpec("webp", "WEBP", "photo", font_units=9.9, tracking=0.20),
    FormatSpec("gif", "GIF", "gif"),
    FormatSpec("svg", "SVG", "svg"),
    FormatSpec("bmp", "BMP", "photo"),
    FormatSpec("ico", "ICO", "photo"),
    FormatSpec("tiff", "TIFF", "photo", font_units=10.6, tracking=0.35),
    FormatSpec("heic", "HEIC", "photo", font_units=10.3, tracking=0.30),
    FormatSpec("avif", "AVIF", "photo", font_units=10.4, tracking=0.30),
    FormatSpec("dng", "DNG", "raw"),
    FormatSpec("tga", "TGA", "photo"),
    FormatSpec("qoi", "QOI", "photo"),
    FormatSpec("jxr", "JXR", "photo"),
]


def chamfer_card_units(
    x0: float = 9.0,
    y0: float = 4.0,
    x1: float = 55.0,
    y1: float = 60.0,
    r: float = 6.2,
    cut: float = 13.5,
    cr: float = 4.2,
) -> list[tuple[float, float]]:
    """46x56 vertical card with smooth rounded corners and 45-degree chamfered top-right corner."""
    d_flat = cr * 0.41421356
    d_diag = cr * 0.70710678
    pts: list[tuple[float, float]] = [(x0 + r, y0), (x1 - cut - d_flat, y0)]
    pts.extend(sample_quad((x1 - cut - d_flat, y0), (x1 - cut, y0), (x1 - cut + d_diag, y0 + d_diag)))
    pts.append((x1 - d_diag, y0 + cut - d_diag))
    pts.extend(sample_quad((x1 - d_diag, y0 + cut - d_diag), (x1, y0 + cut), (x1, y0 + cut + d_flat)))
    pts.append((x1, y1 - r))
    pts.extend(sample_quad((x1, y1 - r), (x1, y1), (x1 - r, y1)))
    pts.append((x0 + r, y1))
    pts.extend(sample_quad((x0 + r, y1), (x0, y1), (x0, y1 - r)))
    pts.append((x0, y0 + r))
    pts.extend(sample_quad((x0, y0 + r), (x0, y0), (x0 + r, y0)))
    return pts


def chamfer_card_svg_path(
    x0: float = 9.0,
    y0: float = 4.0,
    x1: float = 55.0,
    y1: float = 60.0,
    r: float = 6.2,
    cut: float = 13.5,
    cr: float = 4.2,
) -> str:
    d_flat = cr * 0.41421356
    d_diag = cr * 0.70710678
    return (
        f"M{x0+r:.2f} {y0:.2f} "
        f"H{x1-cut-d_flat:.2f} "
        f"Q{x1-cut:.2f} {y0:.2f} {x1-cut+d_diag:.2f} {y0+d_diag:.2f} "
        f"L{x1-d_diag:.2f} {y0+cut-d_diag:.2f} "
        f"Q{x1:.2f} {y0+cut:.2f} {x1:.2f} {y0+cut+d_flat:.2f} "
        f"V{y1-r:.2f} "
        f"Q{x1:.2f} {y1:.2f} {x1-r:.2f} {y1:.2f} "
        f"H{x0+r:.2f} "
        f"Q{x0:.2f} {y1:.2f} {x0:.2f} {y1-r:.2f} "
        f"V{y0+r:.2f} "
        f"Q{x0:.2f} {y0:.2f} {x0+r:.2f} {y0:.2f} Z"
    )


def draw_tracked_text(
    layer: Image.Image,
    text: str,
    cx: float,
    cy: float,
    font: ImageFont.FreeTypeFont | ImageFont.ImageFont,
    fill: tuple[int, int, int, int],
    tracking: float = 0.0,
) -> None:
    d = ImageDraw.Draw(layer)
    if tracking == 0.0 or len(text) <= 1:
        d.text((cx, cy), text, font=font, fill=fill, anchor="mm")
        return
    widths = [d.textlength(ch, font=font) for ch in text]
    total = sum(widths) + tracking * (len(text) - 1)
    x = cx - total / 2.0
    for ch, w in zip(text, widths):
        d.text((x + w / 2.0, cy), ch, font=font, fill=fill, anchor="mm")
        x += w + tracking


def draw_category_glyph(
    layer: Image.Image,
    category: str,
    cx: float,
    cy: float,
    gscale: float,
) -> None:
    """Draw a crisp category glyph centered at (cx, cy) on ~[-12..12] local units."""
    c_main, c_sec = CATEGORY_PALETTE[category]
    d = ImageDraw.Draw(layer)

    def pt(x: float, y: float) -> tuple[float, float]:
        return (cx + x * gscale, cy + y * gscale)

    if category == "photo":
        # Back mountain peak (right, muted secondary shade)
        m_back: list[tuple[float, float]] = [pt(-1.5, 8.2)]
        m_back.extend(pt(*p) for p in sample_quad((-1.5, 8.2), (3.8, -2.5), (6.0, -1.5), 20)[1:])
        m_back.append(pt(11.2, 6.2))
        m_back.extend(pt(*p) for p in sample_quad((11.2, 6.2), (12.1, 8.2), (9.8, 8.2), 12))
        d.polygon(m_back, fill=c_sec)

        # Front mountain peak (left-center, primary shade)
        m_front: list[tuple[float, float]] = [pt(-9.6, 8.2), pt(4.6, 8.2)]
        m_front.extend(pt(*p) for p in sample_quad((4.6, 8.2), (6.5, 8.2), (5.5, 6.5), 12))
        m_front.append(pt(-1.1, -3.5))
        m_front.extend(pt(*p) for p in sample_quad((-1.1, -3.5), (-2.6, -5.7), (-4.1, -3.5), 16))
        m_front.append(pt(-10.6, 6.5))
        m_front.extend(pt(*p) for p in sample_quad((-10.6, 6.5), (-11.6, 8.2), (-9.6, 8.2), 12))
        d.polygon(m_front, fill=c_main)

        # Sun disc nestled cleanly upper-right
        sx, sy, sr = 6.2, -5.8, 3.1
        d.ellipse([pt(sx - sr, sy - sr), pt(sx + sr, sy + sr)], fill=c_main)

    elif category == "gif":
        tmp = Image.new("RGBA", layer.size, (0, 0, 0, 0))
        td = ImageDraw.Draw(tmp)
        r = 9.5
        td.ellipse([pt(-r, -r), pt(r, r)], fill=c_main)
        tri = [pt(-2.8, -4.6), pt(5.1, 0.0), pt(-2.8, 4.6)]
        td.polygon(tri, fill=(0, 0, 0, 0))
        td.line(
            [tri[0], tri[1], tri[2], tri[0]],
            fill=(0, 0, 0, 0),
            width=max(1, int(round(1.0 * gscale))),
            joint="curve",
        )
        layer.alpha_composite(tmp)

    elif category == "svg":
        # Thickened cubic Bezier curve + tangent bar + 3 punched hollow anchor nodes
        tmp = Image.new("RGBA", layer.size, (0, 0, 0, 0))
        td = ImageDraw.Draw(tmp)
        c_pts = sample_cubic((-8.8, 5.2), (-8.5, -3.5), (-3.8, -4.8), (0.0, -4.8), 28)
        c_pts.extend(sample_cubic((0.0, -4.8), (3.8, -4.8), (8.5, -3.5), (8.8, 5.2), 28)[1:])
        td.line(
            [pt(x, y) for x, y in c_pts],
            fill=c_main,
            width=max(2, int(round(2.55 * gscale))),
            joint="curve",
        )
        td.line(
            [pt(-8.6, -4.8), pt(8.6, -4.8)],
            fill=c_sec,
            width=max(2, int(round(2.0 * gscale))),
        )
        for tx, ty in [(-8.6, -4.8), (8.6, -4.8)]:
            td.ellipse([pt(tx - 1.55, ty - 1.55), pt(tx + 1.55, ty + 1.55)], fill=c_sec)
        nr_out = 2.85
        nr_in = 1.25
        for nx, ny in [(0.0, -4.8), (-8.8, 5.4), (8.8, 5.4)]:
            td.ellipse([pt(nx - nr_out, ny - nr_out), pt(nx + nr_out, ny + nr_out)], fill=c_main)
            td.ellipse([pt(nx - nr_in, ny - nr_in), pt(nx + nr_in, ny + nr_in)], fill=(0, 0, 0, 0))
        layer.alpha_composite(tmp)

    elif category == "raw":
        # 6-blade camera aperture iris with clean hexagonal opening & radial blade gaps
        tmp = Image.new("RGBA", layer.size, (0, 0, 0, 0))
        td = ImageDraw.Draw(tmp)
        r_out = 9.5
        r_in = 3.6
        td.ellipse([pt(-r_out, -r_out), pt(r_out, r_out)], fill=c_main)
        hex_pts = [
            pt(r_in * math.cos(math.radians(i * 60 + 15)), r_in * math.sin(math.radians(i * 60 + 15)))
            for i in range(6)
        ]
        td.polygon(hex_pts, fill=(0, 0, 0, 0))
        gw = max(2, int(round(1.6 * gscale)))
        for i in range(6):
            ang = math.radians(i * 60 + 15)
            prev_ang = math.radians((i - 1) * 60 + 15)
            x0, y0 = r_in * math.cos(ang), r_in * math.sin(ang)
            vx, vy = x0 - r_in * math.cos(prev_ang), y0 - r_in * math.sin(prev_ang)
            ln = math.hypot(vx, vy) or 1.0
            vx, vy = vx / ln, vy / ln
            td.line(
                [pt(x0 - vx * 0.5, y0 - vy * 0.5), pt(x0 + vx * 11.5, y0 + vy * 11.5)],
                fill=(0, 0, 0, 0),
                width=gw,
            )
        layer.alpha_composite(tmp)


def render_file_icon_size(spec: FormatSpec, out_size: int) -> Image.Image:
    """Render one crisp target size of a file-type icon (textless enlarged glyph for <=24px)."""
    small_mode = out_size <= SMALL_TEXTLESS_MAX_PX
    hi = max(512, out_size * 8) if out_size <= 64 else max(512, out_size * 4)
    sh = hi / 64.0

    outer_units = chamfer_card_units(9.0, 4.0, 55.0, 60.0, r=6.2, cut=13.5, cr=4.2)
    outer_pts = scale_pts(outer_units, sh)

    canvas = Image.new("RGBA", (hi, hi), (0, 0, 0, 0))

    # Subtle elevation shadow on >= 24px (skip at 16px so edge pixels stay crisp)
    if out_size > 16:
        shadow = Image.new("RGBA", (hi, hi), (0, 0, 0, 0))
        ImageDraw.Draw(shadow).polygon([(x, y + 1.0 * sh) for x, y in outer_pts], fill=(15, 23, 42, 26))
        shadow = shadow.filter(ImageFilter.GaussianBlur(radius=1.3 * sh))
        canvas = Image.alpha_composite(canvas, shadow)

    # Outer cool-gray bevel rim (crisp definition on both light & dark Explorer)
    outer_mask = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(outer_mask).polygon(outer_pts, fill=255)
    rim_grad = make_linear_gradient(
        hi, (32 * sh, 4 * sh), (32 * sh, 60 * sh), [(0.0, CARD_RIM_TOP), (1.0, CARD_RIM_BOT)]
    )
    canvas = apply_mask_composite(canvas, rim_grad, outer_mask)

    # Inner bright pearl-white card face
    inset = 3.8 if out_size <= 16 else (3.1 if small_mode else 2.6)
    inner_r = 3.4 if out_size <= 16 else (3.8 if small_mode else 4.1)
    inner_cut = 11.4 if out_size <= 16 else (12.0 if small_mode else 12.4)
    inner_units = chamfer_card_units(
        9.0 + inset,
        4.0 + inset,
        55.0 - inset,
        60.0 - inset,
        r=inner_r,
        cut=inner_cut,
        cr=3.6,
    )
    inner_mask = Image.new("L", (hi, hi), 0)
    ImageDraw.Draw(inner_mask).polygon(scale_pts(inner_units, sh), fill=255)
    face_grad = make_linear_gradient(
        hi,
        (32 * sh, (4 + inset) * sh),
        (32 * sh, (60 - inset) * sh),
        [(0.0, CARD_FACE_TOP), (1.0, CARD_FACE_BOT)],
    )
    canvas = apply_mask_composite(canvas, face_grad, inner_mask)

    # Category glyph + optional tracked extension label
    glayer = Image.new("RGBA", (hi, hi), (0, 0, 0, 0))
    if small_mode:
        gscale = 1.30 if out_size <= 16 else 1.34
        draw_category_glyph(glayer, spec.category, 32.0 * sh, 33.2 * sh, gscale * sh)
    else:
        draw_category_glyph(glayer, spec.category, 32.0 * sh, 26.8 * sh, 1.12 * sh)
        font = load_semibold_font(int(round(spec.font_units * sh)))
        draw_tracked_text(
            glayer,
            spec.label,
            32.0 * sh,
            46.8 * sh,
            font,
            LABEL_COLOR,
            tracking=spec.tracking * sh,
        )
    canvas = Image.alpha_composite(canvas, glayer)
    return canvas.resize((out_size, out_size), Image.Resampling.LANCZOS)


def render_file_icon_frames(spec: FormatSpec) -> dict[int, Image.Image]:
    return {w: render_file_icon_size(spec, w) for w, _ in ICO_SIZES}


def _hex(c: tuple[int, int, int, int]) -> str:
    return f"#{c[0]:02X}{c[1]:02X}{c[2]:02X}"


def format_svg(spec: FormatSpec) -> str:
    c_main_rgba, c_sec_rgba = CATEGORY_PALETTE[spec.category]
    cm = _hex(c_main_rgba)
    cs = _hex(c_sec_rgba)
    outer_d = chamfer_card_svg_path(9.0, 4.0, 55.0, 60.0, r=6.2, cut=13.5, cr=4.2)
    inner_d = chamfer_card_svg_path(11.6, 6.6, 52.4, 57.4, r=4.1, cut=12.4, cr=3.6)

    defs_extra = ""
    if spec.category == "photo":
        # Positioned around center (32, 26.8) with scale 1.12
        glyph = (
            f'<g transform="translate(32 26.8) scale(1.12)">'
            f'<path d="M-1.5 8.2 Q3.8 -2.5 6.0 -1.5 L11.2 6.2 Q12.1 8.2 9.8 8.2 Z" fill="{cs}"/>'
            f'<path d="M-9.6 8.2 H4.6 Q6.5 8.2 5.5 6.5 L-1.1 -3.5 Q-2.6 -5.7 -4.1 -3.5 L-10.6 6.5 Q-11.6 8.2 -9.6 8.2 Z" fill="{cm}"/>'
            f'<circle cx="6.2" cy="-5.8" r="3.1" fill="{cm}"/>'
            f"</g>"
        )
    elif spec.category == "gif":
        defs_extra = (
            '<mask id="gifCut" maskUnits="userSpaceOnUse" x="-12" y="-12" width="24" height="24">'
            '<rect x="-12" y="-12" width="24" height="24" fill="#FFFFFF"/>'
            '<polygon points="-2.8,-4.6 5.1,0 -2.8,4.6" fill="#000000" stroke="#000000" stroke-width="1" stroke-linejoin="round"/>'
            "</mask>"
        )
        glyph = (
            f'<g transform="translate(32 26.8) scale(1.12)">'
            f'<circle cx="0" cy="0" r="9.5" fill="{cm}" mask="url(#gifCut)"/>'
            f"</g>"
        )
    elif spec.category == "svg":
        defs_extra = (
            '<mask id="svgCut" maskUnits="userSpaceOnUse" x="-14" y="-10" width="28" height="20">'
            '<rect x="-14" y="-10" width="28" height="20" fill="#FFFFFF"/>'
            '<circle cx="0" cy="-4.8" r="1.25" fill="#000000"/>'
            '<circle cx="-8.8" cy="5.4" r="1.25" fill="#000000"/>'
            '<circle cx="8.8" cy="5.4" r="1.25" fill="#000000"/>'
            "</mask>"
        )
        glyph = (
            f'<g transform="translate(32 26.8) scale(1.12)" mask="url(#svgCut)">'
            f'<path d="M-8.8 5.2 C-8.5 -3.5 -3.8 -4.8 0 -4.8 C3.8 -4.8 8.5 -3.5 8.8 5.2" '
            f'stroke="{cm}" stroke-width="2.55" stroke-linecap="round" fill="none"/>'
            f'<line x1="-8.6" y1="-4.8" x2="8.6" y2="-4.8" stroke="{cs}" stroke-width="2.0" stroke-linecap="round"/>'
            f'<circle cx="-8.6" cy="-4.8" r="1.55" fill="{cs}"/>'
            f'<circle cx="8.6" cy="-4.8" r="1.55" fill="{cs}"/>'
            f'<circle cx="0" cy="-4.8" r="2.85" fill="{cm}"/>'
            f'<circle cx="-8.8" cy="5.4" r="2.85" fill="{cm}"/>'
            f'<circle cx="8.8" cy="5.4" r="2.85" fill="{cm}"/>'
            f"</g>"
        )
    else:  # raw / aperture
        r_in = 3.6
        hex_coords = [
            (r_in * math.cos(math.radians(i * 60 + 15)), r_in * math.sin(math.radians(i * 60 + 15)))
            for i in range(6)
        ]
        hex_str = " ".join(f"{x:.2f},{y:.2f}" for x, y in hex_coords)
        gap_lines = []
        for i in range(6):
            ang = math.radians(i * 60 + 15)
            prev_ang = math.radians((i - 1) * 60 + 15)
            x0, y0 = r_in * math.cos(ang), r_in * math.sin(ang)
            vx, vy = x0 - r_in * math.cos(prev_ang), y0 - r_in * math.sin(prev_ang)
            ln = math.hypot(vx, vy) or 1.0
            vx, vy = vx / ln, vy / ln
            gap_lines.append(
                f'<line x1="{x0 - vx*0.5:.2f}" y1="{y0 - vy*0.5:.2f}" '
                f'x2="{x0 + vx*11.5:.2f}" y2="{y0 + vy*11.5:.2f}" '
                f'stroke="#000000" stroke-width="1.6"/>'
            )
        defs_extra = (
            '<mask id="rawCut" maskUnits="userSpaceOnUse" x="-12" y="-12" width="24" height="24">'
            '<rect x="-12" y="-12" width="24" height="24" fill="#FFFFFF"/>'
            f'<polygon points="{hex_str}" fill="#000000"/>'
            f'{"".join(gap_lines)}'
            "</mask>"
        )
        glyph = (
            f'<g transform="translate(32 26.8) scale(1.12)">'
            f'<circle cx="0" cy="0" r="9.5" fill="{cm}" mask="url(#rawCut)"/>'
            f"</g>"
        )

    ls_attr = f' letter-spacing="{spec.tracking:.2f}"' if spec.tracking > 0 else ""
    fg = _hex(LABEL_COLOR)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 64 64" fill="none">
  <defs>
    <linearGradient id="rim" x1="32" y1="4" x2="32" y2="60" gradientUnits="userSpaceOnUse"><stop offset="0%" stop-color="{_hex(CARD_RIM_TOP)}"/><stop offset="100%" stop-color="{_hex(CARD_RIM_BOT)}"/></linearGradient>
    <linearGradient id="face" x1="32" y1="6.6" x2="32" y2="57.4" gradientUnits="userSpaceOnUse"><stop offset="0%" stop-color="{_hex(CARD_FACE_TOP)}"/><stop offset="100%" stop-color="{_hex(CARD_FACE_BOT)}"/></linearGradient>
    {defs_extra}
  </defs>
  <path d="{outer_d}" fill="url(#rim)"/>
  <path d="{inner_d}" fill="url(#face)"/>
  {glyph}
  <text x="32" y="50.8" text-anchor="middle" fill="{fg}" font-family="Segoe UI,sans-serif" font-size="{spec.font_units}" font-weight="600"{ls_attr}>{spec.label}</text>
</svg>
"""


def main() -> None:
    file_icons_only = "--file-icons-only" in sys.argv[1:]
    if not file_icons_only:
        # App icon
        (ASSETS_DIR / "lumaview.svg").write_text(APP_SVG, encoding="utf-8")
        app_img = render_app_icon(RENDER_SIZE)
        app_img.resize((256, 256), Image.Resampling.LANCZOS).save(ASSETS_DIR / "logo-256.png")
        app_img.resize((128, 128), Image.Resampling.LANCZOS).save(ASSETS_DIR / "logo-128.png")
        app_img.save(ASSETS_DIR / "lumaview.ico", format="ICO", sizes=ICO_SIZES)

    # 14 per-format file icons (custom per-size ICO frames for crisp 16px/24px textless rendering)
    for spec in FORMATS:
        (ICONS_DIR / f"{spec.slug}.svg").write_text(format_svg(spec), encoding="utf-8")
        frames = render_file_icon_frames(spec)
        save_multi_size_ico(ICONS_DIR / f"{spec.slug}.ico", frames)

    scope = "14 file-type ICOs/SVGs" if file_icons_only else f"app icon + {len(FORMATS)} file-type ICOs/SVGs"
    print(f"Generated {scope} in {ASSETS_DIR}")


if __name__ == "__main__":
    main()
