"""Writes the deploy status icons shown on the taskbar input indicator while a redeploy runs.

One geometry, on the 64-unit canvas of zh.ico, becomes both the SVG source and the .ico:
  deploy-spin-0..7  a spinner turned 45 degrees per frame
  deploy-done       a check mark
  deploy-failed     a cross
Run from anywhere: python rust/assets/render-deploy-icons.py
"""
import math
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
FRAME, PAPER = "#454545", "#FFFFFF"
TRACK, SPIN, DONE, FAILED = "#D6D6D6", "#005FB8", "#107C10", "#C42B1C"
SIZES = [16, 24, 32, 48, 64, 256]
SCALE = 16  # draw at 1024 px, then downsample for smooth edges


def shapes(name):
    """The icon as (kind, color, data, width) in 64-unit coordinates."""
    out = [("paper", PAPER, (0, 0, 64, 64), 0), ("rect", FRAME, (7, 7, 57, 57), 6)]
    if name.startswith("deploy-spin-"):
        start = int(name.rsplit("-", 1)[1]) * 45 - 90
        out += [("circle", TRACK, (32, 32, 12), 7), ("arc", SPIN, (32, 32, 12, start, start + 120), 7)]
    elif name == "deploy-done":
        out.append(("line", DONE, [(20, 32), (28, 40), (44, 24)], 8))
    else:
        out += [("line", FAILED, [(22, 22), (42, 42)], 8), ("line", FAILED, [(42, 22), (22, 42)], 8)]
    return out


def polar(cx, cy, r, degrees):
    a = math.radians(degrees)
    return cx + r * math.cos(a), cy + r * math.sin(a)


def svg(name):
    body = []
    for kind, color, data, width in shapes(name):
        stroke = f'stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"'
        if kind == "paper":
            body.append(f'<rect width="64" height="64" fill="{color}"/>')
        elif kind == "rect":
            x0, y0, x1, y1 = data
            body.append(f'<rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" fill="{PAPER}" '
                        f'stroke="{color}" stroke-width="{width}"/>')
        elif kind == "circle":
            cx, cy, r = data
            body.append(f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" {stroke}/>')
        elif kind == "arc":
            cx, cy, r, a0, a1 = data
            (x0, y0), (x1, y1) = polar(cx, cy, r, a0), polar(cx, cy, r, a1)
            body.append(f'<path d="M{x0:.2f} {y0:.2f} A{r} {r} 0 0 1 {x1:.2f} {y1:.2f}" fill="none" {stroke}/>')
        else:
            points = " ".join(f"{x},{y}" for x, y in data)
            body.append(f'<polyline points="{points}" fill="none" {stroke}/>')
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">\n  '
            + "\n  ".join(body) + "\n</svg>\n")


def raster(name):
    s = SCALE
    image = Image.new("RGBA", (64 * s, 64 * s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)

    def dot(x, y, width, color):
        r = width * s / 2
        draw.ellipse((x * s - r, y * s - r, x * s + r, y * s + r), fill=color)

    for kind, color, data, width in shapes(name):
        if kind == "paper":
            draw.rectangle((0, 0, 64 * s, 64 * s), fill=color)
        elif kind == "rect":
            x0, y0, x1, y1 = data
            half = width / 2
            draw.rectangle(((x0 - half) * s, (y0 - half) * s, (x1 + half) * s, (y1 + half) * s), fill=color)
            draw.rectangle(((x0 + half) * s, (y0 + half) * s, (x1 - half) * s, (y1 - half) * s), fill=PAPER)
        elif kind in ("circle", "arc"):
            cx, cy, r = data[:3]
            a0, a1 = data[3:] if kind == "arc" else (0, 360)
            box = ((cx - r - width / 2) * s, (cy - r - width / 2) * s, (cx + r + width / 2) * s, (cy + r + width / 2) * s)
            draw.arc(box, a0, a1, fill=color, width=width * s)
            if kind == "arc":
                for angle in (a0, a1):
                    dot(*polar(cx, cy, r, angle), width, color)
        else:
            draw.line([(x * s, y * s) for x, y in data], fill=color, width=width * s)
            for x, y in data:
                dot(x, y, width, color)
    return image


names = [f"deploy-spin-{i}" for i in range(8)] + ["deploy-done", "deploy-failed"]
for name in names:
    (HERE / f"{name}.svg").write_text(svg(name), encoding="utf-8")
    big = raster(name)
    big.resize((256, 256), Image.LANCZOS).save(HERE / f"{name}.ico", sizes=[(n, n) for n in SIZES])
print("wrote", len(names), "icons to", HERE)
