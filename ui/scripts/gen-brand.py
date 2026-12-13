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
  src-tauri/icons/icon.png     512x512 app icon
  src-tauri/icons/icon.ico     16..256 multi-size app icon
  src-tauri/icons/32x32.png    Linux .deb
  src-tauri/icons/128x128.png  Linux .deb
  src-tauri/icons/128x128@2x.png  Linux .deb (256px)
  src-tauri/icons/tray.png     32x32 tray icon
  src-tauri/icons/tray.ico     16..48 multi-size tray icon
  icon.icns                    generate with `npx tauri icon src-tauri/icons/icon.png`

Run:  python ui/scripts/gen-brand.py   (needs Pillow; no SVG renderer required)
"""
import math
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]

# ---- geometry (viewBox 0 0 32 32) -------------------------------------------
GREEN = "#16A34A"          # unchanged brand colour
GREEN_RGB = (0x16, 0xA3, 0x4A)
VIEW = 32.0
HALF = 16.0                # full-bleed superellipse, no inner margin
N = 5.0                    # superellipse exponent (iOS / Xiaomi-like squircle)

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


def save_ico(path, sizes):
    frames = {s: render(s) for s in sizes}
    base = frames[max(sizes)]
    base.save(
        path,
        format="ICO",
        sizes=[(s, s) for s in sizes],
        append_images=[frames[s] for s in sizes if s != max(sizes)],
    )


def main():
    brand = ROOT / "ui" / "src" / "brand"
    public = ROOT / "ui" / "public"
    icons = ROOT / "src-tauri" / "icons"
    for d in (brand, public, icons):
        d.mkdir(parents=True, exist_ok=True)

    (brand / "mark.svg").write_text(SVG, encoding="utf-8")
    (brand / "markPath.ts").write_text(TS, encoding="utf-8")
    (public / "favicon.svg").write_text(SVG, encoding="utf-8")

    render(512, margin=0.03).save(icons / "icon.png")
    save_ico(icons / "icon.ico", [16, 24, 32, 48, 64, 128, 256])
    # Sizes required by the Linux .deb bundle. `npx tauri icon` writes these
    # too, but keeping them here means re-running the brand script alone does
    # not leave stale small icons behind. icon.icns still comes from
    # `npx tauri icon` (it needs the full macOS iconset).
    render(32, margin=0.03).save(icons / "32x32.png")
    render(128, margin=0.03).save(icons / "128x128.png")
    render(256, margin=0.03).save(icons / "128x128@2x.png")
    render(32).save(icons / "tray.png")
    save_ico(icons / "tray.ico", [16, 20, 24, 32, 48])
    print("brand assets written")


if __name__ == "__main__":
    main()
