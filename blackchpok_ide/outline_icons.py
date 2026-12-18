# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-06 bound icon raster allocation and explicitly release supersampled raster.
"""Original outline icons on a normalized 24-unit grid.

Pillow rasterizes the paths at high resolution; no downloaded fonts or assets,
no dependence on emoji rendering or hard-coded panel backgrounds.
"""
from math import cos, pi, sin

from PIL import Image, ImageDraw

# Paths, ellipses, rounded rectangles and arcs use a shared coordinate system.
# Each command is (operation, coordinates...). All strokes are 1.7 units.
_BRAND_BLACK = "#090B0E"

ICONS = {
    "plus": [("l", 12, 5, 12, 19), ("l", 5, 12, 19, 12)],
    "file_plus": [("l", 13, 3, 5, 3, 5, 21, 19, 21, 19, 9, 13, 3, 13, 9, 19, 9), ("l", 12, 12, 12, 18), ("l", 9, 15, 15, 15)],
    "folder_open": [("l", 3, 19, 3, 5, 9, 5, 12, 8, 21, 8, 21, 10), ("l", 3, 19, 6, 11, 22, 11, 19, 19, 3, 19)],
    "save": [("l", 4, 3, 17, 3, 21, 7, 21, 21, 3, 21, 3, 3, 4, 3), ("l", 7, 3, 7, 9, 16, 9, 16, 3), ("r", 7, 13, 17, 21, 1)],
    "files": [("l", 8, 17, 3, 17, 3, 3, 14, 3, 14, 7), ("l", 8, 7, 16, 7, 21, 12, 21, 21, 8, 21, 8, 7), ("l", 16, 7, 16, 12, 21, 12)],
    "search": [("e", 3, 3, 16, 16), ("l", 15, 15, 21, 21)],
    "git": [("e", 4, 2, 8, 6), ("e", 4, 18, 8, 22), ("e", 16, 3, 20, 7), ("l", 6, 6, 6, 18), ("l", 6, 13, 12, 13, 18, 7)],
    "database": [("e", 4, 3, 20, 9), ("l", 4, 6, 4, 18), ("l", 20, 6, 20, 18), ("a", 4, 9, 20, 15, 0, 180), ("a", 4, 15, 20, 21, 0, 180)],
    "sparkles": [("l", 12, 3, 14, 9, 20, 12, 14, 14, 12, 21, 9, 14, 3, 12, 9, 9, 12, 3), ("l", 20, 2, 20, 6), ("l", 18, 4, 22, 4)],
    "wrench": [("l", 14, 3, 10, 5, 10, 9, 12, 11, 5, 18, 5, 20, 7, 21, 9, 20, 16, 13, 19, 13, 21, 9, 20, 5, 16, 9, 14, 7, 18, 3, 14, 3)],
    "list": [("l", 8, 5, 21, 5), ("l", 8, 12, 21, 12), ("l", 8, 19, 21, 19), ("l", 3, 5, 4, 5), ("l", 3, 12, 4, 12), ("l", 3, 19, 4, 19)],
    "tasks": [("r", 4, 3, 20, 21, 2), ("l", 7, 8, 9, 10, 12, 6), ("l", 14, 8, 17, 8), ("l", 7, 15, 9, 17, 12, 13), ("l", 14, 15, 17, 15)],
    "infinity": [("l", 12, 12, 8, 7, 5, 7, 3, 9, 3, 15, 5, 17, 8, 17, 16, 7, 19, 7, 21, 9, 21, 15, 19, 17, 16, 17, 12, 12)],
    "command": [("r", 8, 8, 16, 16, 1), ("r", 3, 3, 8, 8, 2), ("r", 16, 3, 21, 8, 2), ("r", 3, 16, 8, 21, 2), ("r", 16, 16, 21, 21, 2)],
    "settings": [("e", 8, 8, 16, 16), ("l", 10, 3, 14, 3, 15, 6, 18, 6, 21, 10, 19, 12, 21, 14, 18, 18, 15, 18, 14, 21, 10, 21, 9, 18, 6, 18, 3, 14, 5, 12, 3, 10, 6, 6, 9, 6, 10, 3)],
    "play": [("l", 7, 4, 20, 12, 7, 20, 7, 4)],
    "stop": [("r", 5, 5, 19, 19, 2)],
    "terminal": [("r", 3, 4, 21, 20, 2), ("l", 6, 8, 10, 12, 6, 16), ("l", 13, 16, 18, 16)],
    "globe": [("e", 3, 3, 21, 21), ("e", 8, 3, 16, 21), ("l", 3, 12, 21, 12)],
    "phone": [("r", 7, 2, 17, 22, 2), ("l", 11, 19, 13, 19)],
    "tablet": [("r", 5, 2, 19, 22, 2), ("l", 11, 19, 13, 19)],
    "desktop": [("r", 3, 3, 21, 16, 2), ("l", 12, 16, 12, 21), ("l", 7, 21, 17, 21)],
    "refresh": [("a", 4, 4, 20, 20, 35, 325), ("l", 20, 3, 20, 9, 14, 9)],
    "external": [("l", 13, 3, 21, 3, 21, 11), ("l", 21, 3, 11, 13), ("l", 10, 5, 4, 5, 4, 20, 19, 20, 19, 14)],
    "inspect": [("e", 5, 5, 19, 19), ("l", 12, 2, 12, 8), ("l", 12, 16, 12, 22), ("l", 2, 12, 8, 12), ("l", 16, 12, 22, 12)],
    "alert": [("l", 12, 3, 22, 20, 2, 20, 12, 3), ("l", 12, 9, 12, 14), ("l", 12, 17, 12, 17.2)],
    "camera": [("l", 3, 7, 7, 7, 9, 4, 15, 4, 17, 7, 21, 7, 21, 20, 3, 20, 3, 7), ("e", 8, 9, 16, 17)],
    "maximize": [("l", 3, 9, 3, 3, 9, 3), ("l", 15, 3, 21, 3, 21, 9), ("l", 21, 15, 21, 21, 15, 21), ("l", 9, 21, 3, 21, 3, 15)],
    "close": [("l", 6, 6, 18, 18), ("l", 18, 6, 6, 18)],
    "brand": [
        ("l", 9.7, 8.7, 12.4, 8.7, 14.4, 10.35, 12.4, 12, 9.7, 12),
        ("l", 12.4, 12, 14.4, 13.65, 12.4, 15.3, 9.7, 15.3, 9.7, 8.7),
    ],
    "send": [("l", 12, 21, 12, 3), ("l", 5, 10, 12, 3, 19, 10)],
    "copy": [("r", 8, 8, 21, 21, 2), ("l", 5, 16, 3, 16, 3, 3, 16, 3, 16, 5)],
    "edit": [("l", 4, 20, 5, 15, 17, 3, 21, 7, 9, 19, 4, 20), ("l", 14, 6, 18, 10)],
    "clear": [("l", 9, 4, 21, 4, 21, 20, 9, 20, 2, 12, 9, 4), ("l", 12, 9, 18, 15), ("l", 18, 9, 12, 15)],
    "bug": [("r", 7, 7, 17, 21, 5), ("l", 9, 7, 6, 3), ("l", 15, 7, 18, 3), ("l", 12, 8, 12, 20), ("l", 3, 10, 7, 12), ("l", 3, 17, 7, 16), ("l", 17, 12, 21, 10), ("l", 17, 16, 21, 17)],
    "trash": [("l", 3, 6, 21, 6), ("l", 9, 6, 9, 3, 15, 3, 15, 6), ("l", 6, 6, 7, 21, 17, 21, 18, 6), ("l", 10, 10, 10, 17), ("l", 14, 10, 14, 17)],
    "paperclip": [("l", 8, 12, 8, 7, 10, 4, 15, 4, 18, 7, 18, 17, 15, 21, 8, 21, 5, 17, 5, 8), ("l", 11, 8, 11, 16, 14, 16, 14, 8)],
    "mic": [("r", 9, 2, 15, 14, 3), ("a", 5, 7, 19, 19, 0, 180), ("l", 12, 19, 12, 22), ("l", 8, 22, 16, 22)],
    "image": [("r", 3, 4, 21, 20, 2), ("e", 6, 7, 10, 11), ("l", 3, 17, 10, 12, 14, 16, 18, 11, 21, 14)],
    "check": [("l", 4, 12, 9, 17, 20, 6)],
    "archive": [("r", 3, 3, 21, 8, 1), ("l", 5, 8, 5, 21, 19, 21, 19, 8), ("l", 9, 12, 15, 12)],
    "chat": [("l", 4, 4, 20, 4, 20, 17, 10, 17, 4, 21, 4, 4), ("l", 8, 9, 16, 9), ("l", 8, 13, 14, 13)],
    "sidebar": [("r", 3, 3, 21, 21, 2), ("l", 9, 3, 9, 21)],
    "panel_right": [("r", 3, 3, 21, 21, 2), ("l", 15, 3, 15, 21)],
    "panel_bottom": [("r", 3, 3, 21, 21, 2), ("l", 3, 15, 21, 15)],
    "split": [("r", 3, 3, 21, 21, 2), ("l", 12, 3, 12, 21)],
    "spinner": [("a", 3, 3, 21, 21, 25, 295)],
    "back": [("l", 15, 5, 8, 12, 15, 19)],
    "forward": [("l", 9, 5, 16, 12, 9, 19)],
    "undo": [("l", 10, 4, 4, 10, 10, 16), ("a", 4, 9, 21, 22, 180, 360), ("l", 21, 15, 21, 19)],
    "redo": [("l", 14, 4, 20, 10, 14, 16), ("a", 3, 9, 20, 22, 180, 360), ("l", 3, 15, 3, 19)],
    "cpu": [("r", 5, 5, 19, 19, 2), ("r", 9, 9, 15, 15, 1)] + [("l", k, 2, k, 5) for k in (8, 12, 16)] + [("l", k, 19, k, 22) for k in (8, 12, 16)] + [("l", 2, k, 5, k) for k in (8, 12, 16)] + [("l", 19, k, 22, k) for k in (8, 12, 16)],
    "models": [("l", 12, 2, 21, 7, 12, 12, 3, 7, 12, 2), ("l", 3, 11, 12, 16, 21, 11), ("l", 3, 15, 12, 20, 21, 15)],
    "network": [("e", 9, 2, 15, 8), ("e", 2, 16, 8, 22), ("e", 16, 16, 22, 22), ("l", 12, 8, 5, 16), ("l", 12, 8, 19, 16), ("l", 8, 19, 16, 19)],
    "wallet": [("r", 3, 5, 21, 20, 2), ("l", 3, 5, 17, 2, 18, 5), ("r", 14, 10, 22, 15, 1), ("l", 17, 12.5, 17.5, 12.5)],
    "mcp": [("l", 3, 8, 21, 8, 17, 4), ("l", 21, 16, 3, 16, 7, 20)],
    "code": [("l", 8, 6, 2, 12, 8, 18), ("l", 16, 6, 22, 12, 16, 18), ("l", 14, 3, 10, 21)],
    "agent": [("r", 4, 7, 20, 20, 3), ("l", 12, 3, 12, 7), ("e", 8, 11, 10, 13), ("e", 14, 11, 16, 13), ("l", 9, 17, 15, 17)],
    "more": [("e", 3, 11, 5, 13), ("e", 11, 11, 13, 13), ("e", 19, 11, 21, 13)],
    "pause": [("l", 8, 5, 8, 19), ("l", 16, 5, 16, 19)],
    "chevron_down": [("l", 5, 9, 12, 16, 19, 9)],
    "chevron_right": [("l", 9, 5, 16, 12, 9, 19)],
}


def _draw_brand_orbits(draw, point, scale, color):
    """Trace three tilted ellipses around a clear centre for the monogram."""
    draw.ellipse((*point(1, 1), *point(23, 23)), fill=_BRAND_BLACK)
    for angle in (pi / 2, pi / 6, 5 * pi / 6):
        orbit = []
        for step in range(65):
            phase = step * pi / 32
            x, y = 10.6 * cos(phase), 3.25 * sin(phase)
            orbit.append(point(12 + x * cos(angle) - y * sin(angle),
                               12 + x * sin(angle) + y * cos(angle)))
        draw.line(orbit, fill=color, width=max(1, round(1.05 * scale)), joint="curve")
    draw.ellipse((*point(7.7, 7.7), *point(16.3, 16.3)), fill=_BRAND_BLACK)
    for cx, cy in ((12, 22.6), (21.2, 6.7), (2.8, 6.7)):
        draw.ellipse((*point(cx - 1.05, cy - 1.05), *point(cx + 1.05, cy + 1.05)),
                     fill=color)


def render_icon(name: str, color: str, size: int) -> Image.Image:
    """Render a transparent, antialiased icon at any supported display size."""
    if type(size) is not int or not 1<=size<=256:
        raise ValueError("Icon size outside supported range")
    size=max(8,size)
    side = size * 4
    factor = side / 24
    stroke = max(1, round(1.7 * factor))
    image = Image.new("RGBA", (side, side))
    draw = ImageDraw.Draw(image)
    def point(x, y):
        return (round(x * factor), round(y * factor))
    if name == "brand" or name not in ICONS:
        _draw_brand_orbits(draw, point, factor, color)
        stroke = max(1, round(1.4 * factor))
    for op, *coords in ICONS.get(name, ICONS["brand"]):
        if op == "l":
            points = [point(x, y) for x, y in zip(coords[::2], coords[1::2])]
            draw.line(points, fill=color, width=stroke, joint="curve")
            # Rounded endpoints keep the optical weight consistent.
            radius = stroke / 2
            for x, y in (points[0], points[-1]):
                draw.ellipse((x-radius, y-radius, x+radius, y+radius), fill=color)
        else:
            box = (*point(*coords[:2]), *point(*coords[2:4]))
            if op == "e":
                draw.ellipse(box, outline=color, width=stroke)
            elif op == "r":
                draw.rounded_rectangle(box, radius=round(coords[4]*factor),
                                       outline=color, width=stroke)
            elif op == "a":
                draw.arc(box, coords[4], coords[5], fill=color, width=stroke)
    try:
        return image.resize((size,size),Image.Resampling.LANCZOS)
    finally:
        image.close()
