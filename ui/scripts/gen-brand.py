#!/usr/bin/env python3
"""Generate the Xgrass (小草) brand mark from ONE geometry definition.

Mark = flat grass-green squircle + white sprout.
  * STEM:  round-bottomed stem; its top ends INSIDE the leaf bases, so nothing
           sticks out above the junction.
  * RIGHT / LEFT: two leaves at the top, one on each side, about the same size,
           each tilted slightly outward (the left one a touch lower / flatter so
           the pair feels natural rather than mirrored).

Each shape is emitted as its own <path> (never merged into one 'd'), so
overlaps can't cancel out under the nonzero fill rule.

Outputs
  ui/src/brand/mark.svg        source SVG
  ui/src/brand/markPath.ts     path constants consumed by BrandMark.tsx
  ui/public/favicon.svg        web favicon (same SVG)
  src-tauri/icons/icon.png     1024x1024 app icon (Apple 100pt inset)
  src-tauri/icons/icon.ico     16..256 multi-size app icon
  src-tauri/icons/32x32.png    Linux .deb
  src-tauri/icons/128x128.png  Linux .deb
  src-tauri/icons/128x128@2x.png  Linux .deb (256px)
  src-tauri/icons/tray.png     32x32 tray icon
  src-tauri/icons/tray.ico     16..48 multi-size tray icon
  src-tauri/icons/icon.icns    macOS (iconutil; same inset as icon.png)
  android/app/src/main/res/drawable/ic_launcher_foreground.xml
  android/app/src/main/res/drawable/ic_stat_brand.xml

Run:  python ui/scripts/gen-brand.py               (needs Pillow; no SVG renderer required)
      python ui/scripts/gen-brand.py --vectors-only  (no Pillow needed)
"""
import argparse
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# ---- geometry (viewBox 0 0 32 32) -------------------------------------------
GREEN = "#07C160"          # WeChat-like bright green
GREEN_RGB = (0x07, 0xC1, 0x60)
VIEW = 32.0
HALF = 16.0                # full-bleed superellipse, no inner margin
N = 5.0                    # superellipse exponent (iOS / Xiaomi-like squircle)
# Apple macOS 11+ app-icon grid: 1024 canvas, 824pt squircle, 100pt inset.
# A 3% inset made Dock / Cmd+Tab icons read a size larger than Safari/Finder.
MACOS_ICON_MARGIN = 100 / 1024

# Path ops: ("M", p) ("L", p) ("C", c1, c2, end) ("Z",)
# The stem is a constant-width ribbon around a centre line that bows to the
# RIGHT: it leaves the leaf junction (16, 18), swings out to about x=17.2 and
# comes back to the lower left. Left / right edges are the centre line offset
# along its NORMAL by +/- HALF_W, and the foot is closed by a half circle of
# radius HALF_W that follows the tangent - so the outline stays smooth and
# nothing bulges out at the bottom.
HALF_W = 1.1
STEM_P = [(16.0, 18.0), (17.6, 20.2), (17.4, 23.0), (15.6, 24.4)]
STEM_STEPS = 20
CAP_STEPS = 12


def _bez(t):
    p0, p1, p2, p3 = STEM_P
    u = 1 - t
    x = u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0]
    y = u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1]
    dx = 3 * u * u * (p1[0] - p0[0]) + 6 * u * t * (p2[0] - p1[0]) + 3 * t * t * (p3[0] - p2[0])
    dy = 3 * u * u * (p1[1] - p0[1]) + 6 * u * t * (p2[1] - p1[1]) + 3 * t * t * (p3[1] - p2[1])
    n = math.hypot(dx, dy)
    return (x, y), (dx / n, dy / n)


def _stem_ops():
    left, right = [], []
    for i in range(STEM_STEPS + 1):
        (x, y), (tx, ty) = _bez(i / STEM_STEPS)
        nx, ny = -ty, tx
        left.append((x + nx * HALF_W, y + ny * HALF_W))
        right.append((x - nx * HALF_W, y - ny * HALF_W))
    (fx, fy), (tx, ty) = _bez(1.0)
    nx, ny = -ty, tx
    cap = []
    for j in range(1, CAP_STEPS):
        a = math.pi * j / CAP_STEPS
        cap.append((fx + HALF_W * (math.cos(a) * nx + math.sin(a) * tx),
                    fy + HALF_W * (math.cos(a) * ny + math.sin(a) * ty)))
    pts = left[1:] + cap + right[::-1]
    ops = [("M", left[0])]
    ops += [("L", q) for q in pts]
    ops.append(("Z",))
    return ops


STEM = _stem_ops()

# Both leaves start at the same base point (16, 19) on the stem. The upper edge
# leaves the base almost vertically and then bends outward, so the stem reads
# as curving into the leaf.
RIGHT = [
    ("M", (16.0, 19.0)),
    ("C", (15.8, 13.4), (19.6, 8.6), (25.6, 7.8)),     # upper edge -> tip
    ("C", (25.8, 13.8), (21.8, 18.6), (16.0, 19.0)),   # lower edge -> base
    ("Z",),
]
LEFT = [
    ("M", (16.0, 19.0)),
    ("C", (16.2, 13.8), (12.6, 9.8), (6.6, 9.2)),      # upper edge -> tip
    ("C", (6.2, 15.0), (10.4, 18.8), (16.0, 19.0)),    # lower edge -> base
    ("Z",),
]
SHAPES = [STEM, RIGHT, LEFT]


def squircle_points(steps=288):
    pts = []
    for i in range(steps):
        th = 2 * math.pi * i / steps
        c, s = math.cos(th), math.sin(th)
        r = 1.0 / (abs(c) ** N + abs(s) ** N) ** (1.0 / N)
        pts.append((16 + HALF * r * c, 16 + HALF * r * s))
    return pts


def cubic(p0, p1, p2, p3, n=48):
    out = []
    for i in range(n + 1):
        t = i / n
        u = 1 - t
        x = u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0]
        y = u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1]
        out.append((x, y))
    return out


def flatten(ops):
    pts = []
    cur = None
    for op in ops:
        k = op[0]
        if k in ("M", "L"):
            cur = op[1]
            pts.append(cur)
        elif k == "C":
            pts.extend(cubic(cur, op[1], op[2], op[3])[1:])
            cur = op[3]
    return pts


def fmt(v):
    t = f"{v:.2f}".rstrip("0").rstrip(".")
    return t or "0"


def pt(p):
    return f"{fmt(p[0])} {fmt(p[1])}"


def path_d(ops):
    out = ""
    for op in ops:
        k = op[0]
        if k == "Z":
            out += "Z"
        else:
            out += k + " ".join(pt(p) for p in op[1:])
    return out


PTS = squircle_points()
SQUIRCLE_D = "M" + "L".join(pt(p) for p in PTS) + "Z"
SPROUT_DS = [path_d(s) for s in SHAPES]

# ---- Android vectors ---------------------------------------------------------
# Adaptive foreground: place the 32-unit mark into the central 72dp of the
# 108dp adaptive canvas (~67%), keeping the sprout inside the safe zone.
ADAPTIVE_VIEW = 108.0
ADAPTIVE_SCALE = 72.0 / VIEW
ADAPTIVE_OFFSET = (ADAPTIVE_VIEW - VIEW * ADAPTIVE_SCALE) / 2.0
# Status bar icon: 24dp canvas, content fitted into the standard 20dp area.
STAT_SIZE = 24.0
STAT_CONTENT = 20.0


def _transform_ops(ops, scale, dx, dy):
    def move(p):
        return (p[0] * scale + dx, p[1] * scale + dy)

    out = []
    for op in ops:
        k = op[0]
        if k == "Z":
            out.append(("Z",))
        elif k in ("M", "L"):
            out.append((k, move(op[1])))
        elif k == "C":
            out.append((k, move(op[1]), move(op[2]), move(op[3])))
    return out


def _sprout_bounds():
    pts = [p for shape in SHAPES for p in flatten(shape)]
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    return min(xs), min(ys), max(xs), max(ys)


_st_min_x, _st_min_y, _st_max_x, _st_max_y = _sprout_bounds()
STAT_SCALE = STAT_CONTENT / max(_st_max_x - _st_min_x, _st_max_y - _st_min_y)
STAT_DX = STAT_SIZE / 2 - STAT_SCALE * (_st_min_x + _st_max_x) / 2
STAT_DY = STAT_SIZE / 2 - STAT_SCALE * (_st_min_y + _st_max_y) / 2

ADAPTIVE_SPROUT_DS = [
    path_d(_transform_ops(s, ADAPTIVE_SCALE, ADAPTIVE_OFFSET, ADAPTIVE_OFFSET))
    for s in SHAPES
]
STAT_BRAND_DS = [
    path_d(_transform_ops(s, STAT_SCALE, STAT_DX, STAT_DY))
    for s in SHAPES
]


def android_vector_xml(size, viewport, paths, note):
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        f"<!-- Generated by ui/scripts/gen-brand.py - do not edit by hand. {note} -->",
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"',
        f'    android:width="{fmt(size)}dp"',
        f'    android:height="{fmt(size)}dp"',
        f'    android:viewportWidth="{fmt(viewport)}"',
        f'    android:viewportHeight="{fmt(viewport)}">',
    ]
    for d in paths:
        lines += [
            "    <path",
            '        android:fillColor="#FFFFFF"',
            f'        android:pathData="{d}" />',
        ]
    lines.append("</vector>")
    return "\n".join(lines) + "\n"


ANDROID_FOREGROUND_XML = android_vector_xml(
    ADAPTIVE_VIEW,
    ADAPTIVE_VIEW,
    ADAPTIVE_SPROUT_DS,
    "Adaptive foreground: white sprout on the #07C160 background; safe-zone inset.",
)
ANDROID_STAT_XML = android_vector_xml(
    STAT_SIZE,
    STAT_SIZE,
    STAT_BRAND_DS,
    "Notification small icon: white alpha silhouette, no green background.",
)

SVG = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="32" height="32">'
    f'<path fill="{GREEN}" d="{SQUIRCLE_D}"/>'
    + "".join(f'<path fill="#fff" d="{d}"/>' for d in SPROUT_DS)
    + "</svg>\n"
)

TS = (
    "// Generated by ui/scripts/gen-brand.py - do not edit by hand.\n"
    f'export const BRAND_GREEN = "{GREEN}";\n'
    f'export const MARK_SQUIRCLE_D = "{SQUIRCLE_D}";\n'
    "// Stem + right leaf + left leaf; drawn as separate paths.\n"
    "export const MARK_SPROUT_PATHS: readonly string[] = [\n"
    + "".join(f'  "{d}",\n' for d in SPROUT_DS)
    + "];\n"
)


# ---- raster ------------------------------------------------------------------
def render(size, margin=0.0):
    """Supersampled render; masks are box-downsampled then composited so the
    edge pixels keep pure brand RGB with partial alpha (no dark fringe)."""
    from PIL import Image, ImageDraw

    ss = 8 if size <= 128 else 4
    big = size * ss
    scale = big / VIEW * (1 - 2 * margin)
    off = big * margin

    def p(xy):
        return (off + xy[0] * scale, off + xy[1] * scale)

    shape = Image.new("L", (big, big), 0)
    ImageDraw.Draw(shape).polygon([p(q) for q in PTS], fill=255)

    sm = Image.new("L", (big, big), 0)
    d = ImageDraw.Draw(sm)
    for ops in SHAPES:
        d.polygon([p(q) for q in flatten(ops)], fill=255)

    shape = shape.resize((size, size), Image.BOX)
    sm = sm.resize((size, size), Image.BOX)

    out = Image.new("RGBA", (size, size), GREEN_RGB + (0,))
    out.paste(Image.new("RGBA", (size, size), GREEN_RGB + (255,)), mask=shape)
    out.paste(Image.new("RGBA", (size, size), (255, 255, 255, 255)), mask=sm)
    return out


def save_ico(path, sizes, margin=0.0):
    frames = {s: render(s, margin=margin) for s in sizes}
    base = frames[max(sizes)]
    base.save(
        path,
        format="ICO",
        sizes=[(s, s) for s in sizes],
        append_images=[frames[s] for s in sizes if s != max(sizes)],
    )


def save_icns(path, margin):
    """Write a macOS .icns via iconutil. No-op when iconutil is unavailable."""
    import shutil
    import subprocess
    import tempfile

    iconutil = shutil.which("iconutil")
    if not iconutil:
        print("iconutil not found; skipped icon.icns (install Xcode CLT or run on macOS)")
        return
    names = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]
    with tempfile.TemporaryDirectory() as td:
        iconset = Path(td) / "AppIcon.iconset"
        iconset.mkdir()
        for name, size in names:
            render(size, margin=margin).save(iconset / name)
        subprocess.check_call([iconutil, "-c", "icns", str(iconset), "-o", str(path)])


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--vectors-only",
        action="store_true",
        help="write SVG / TS / Android vector assets only; skip PNG/ICO raster icons",
    )
    args = parser.parse_args()

    brand = ROOT / "ui" / "src" / "brand"
    public = ROOT / "ui" / "public"
    icons = ROOT / "src-tauri" / "icons"
    drawable = ROOT / "android" / "app" / "src" / "main" / "res" / "drawable"
    for d in (brand, public, icons, drawable):
        d.mkdir(parents=True, exist_ok=True)

    (brand / "mark.svg").write_text(SVG, encoding="utf-8")
    (brand / "markPath.ts").write_text(TS, encoding="utf-8")
    (public / "favicon.svg").write_text(SVG, encoding="utf-8")
    (drawable / "ic_launcher_foreground.xml").write_text(ANDROID_FOREGROUND_XML, encoding="utf-8")
    (drawable / "ic_stat_brand.xml").write_text(ANDROID_STAT_XML, encoding="utf-8")

    if args.vectors_only:
        print("brand vector assets written")
        return

    render(1024, margin=MACOS_ICON_MARGIN).save(icons / "icon.png")
    save_ico(icons / "icon.ico", [16, 24, 32, 48, 64, 128, 256])
    save_icns(icons / "icon.icns", MACOS_ICON_MARGIN)
    # Sizes required by the Linux .deb bundle. Same Apple-grid inset as the
    # macOS icns so desktop launchers match Dock / Cmd+Tab scale.
    render(32, margin=MACOS_ICON_MARGIN).save(icons / "32x32.png")
    render(128, margin=MACOS_ICON_MARGIN).save(icons / "128x128.png")
    render(256, margin=MACOS_ICON_MARGIN).save(icons / "128x128@2x.png")
    render(32).save(icons / "tray.png")
    save_ico(icons / "tray.ico", [16, 20, 24, 32, 48])

    # iOS App Store icon: 1024 RGB, no alpha. Apple applies the mask, so the
    # canvas is a full brand-green square with the white sprout composited on top.
    ios_icon = (
        ROOT / "ios" / "XgrassChat" / "Resources" / "Assets.xcassets"
        / "AppIcon.appiconset" / "AppIcon.png"
    )
    ios_icon.parent.mkdir(parents=True, exist_ok=True)
    from PIL import Image
    rgba = render(1024, margin=0.0)
    rgb = Image.new("RGB", (1024, 1024), GREEN_RGB)
    rgb.paste(rgba.convert("RGB"), mask=rgba.split()[-1])
    rgb.save(ios_icon)

    print("brand assets written")


if __name__ == "__main__":
    main()
