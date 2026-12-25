"""Writes ui/icons/*.svg from upstream's glyph and shape definitions.

Glyphs come from lib/ui/icons/app_glyphs.dart and prism_ui's glyphs.dart
(24 px box, 1.8 px stroke, corners as quadratic curves), shapes from prism_ui's
material_shapes.dart (androidx RoundedPolygon with circular corners).

Usage: python -X utf8 scripts/make-glyphs.py
"""
import math
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "ui" / "icons"
# The checkouts under .dev stand at other versions; these are read as tagged.
SOURCES = [
    (ROOT / ".dev/flclash-reference", "v0.9.7:lib/ui/icons/app_glyphs.dart"),
    (ROOT / ".dev/prism-reference", "c661c80:lib/icons/glyphs.dart"),
]
# Upstream's name to ours. Ones drawn filled somewhere get a "-filled" twin.
GLYPHS = {
    "account": "account", "add": "plus", "addCircle": "add", "arrowBack": "arrow-back",
    "arrowDown": "arrow-down", "arrowUp": "arrow-up", "autoCheckUpdate": "auto-check-update",
    "backupRestore": "backup-restore", "block": "block", "bolt": "bolt", "broom": "broom",
    "certificate": "certificate", "check": "check", "chevronBack": "chevron-left",
    "chevronDown": "chevron-down", "chevronForward": "chevron-right", "chevronUp": "chevron-up",
    "clock": "clock", "close": "close", "code": "code", "computer": "computer",
    "connections": "connections", "copy": "copy", "cpu": "cpu", "dashboard": "dashboard",
    "dataUsage": "data-usage", "delete": "delete", "devices": "devices", "dns": "dns", "dragHandle": "drag-handle",
    "edit": "edit", "error": "error", "export": "export", "eye": "eye", "eyedropper": "eyedropper",
    "filter": "filter", "gavel": "gavel", "info": "info", "key": "key", "keyboard": "keyboard",
    "language": "language", "layers": "layers", "link": "link", "lockOpen": "lock-open",
    "logs": "logs", "memory": "memory", "more": "ellipsis", "openExternal": "open-external",
    "paintbrush": "paintbrush", "photos": "photos", "picker": "picker", "pin": "pin",
    "power": "power", "profiles": "profiles", "proxies": "proxies", "puzzle": "puzzle", "refresh": "reload",
    "radar": "radar", "remove": "minus", "requests": "requests", "reset": "reset",
    "resourceBox": "resource-box", "resources": "resources", "rules": "rules", "search": "search",
    "settings": "settings", "shuffle": "shuffle", "sliders": "sliders", "sort": "sort",
    "sortDone": "sort-done", "speed": "speed", "split": "split", "status": "status", "swap": "swap",
    "sync": "sync", "target": "target", "textSize": "text-size", "tools": "tools",
    "updateChannel": "update-channel", "upload": "upload", "vpn": "vpn", "wifi": "wifi",
    "wifiOff": "wifi-off", "selectAll": "select-all",
}
# Kept to what the program names, so the program carries no spare pictures.
USED = "".join(
    p.read_text(encoding="utf-8") for p in [*(ROOT / "ui").glob("*.slint"), *(ROOT / "src").rglob("*.rs")]
)
FILLED = {file for file in GLYPHS.values() if f"icons/{file}-filled.svg" in USED}


def n(value):
    return f"{value:.3f}".rstrip("0").rstrip(".").replace("-0", "0", 1) if abs(value) < 5e-4 else f"{value:.3f}".rstrip("0").rstrip(".")


def number(text):
    return float(eval(text.replace("math.pi", str(math.pi)), {"__builtins__": {}}))


def split_args(text):
    parts, depth, start = [], 0, 0
    for i, c in enumerate(text):
        depth += c in "([{"
        depth -= c in ")]}"
        if c == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
    parts.append(text[start:])
    return [p.strip() for p in parts if p.strip()]


def call(text, start):
    depth = 0
    for i in range(start, len(text)):
        depth += text[i] in "([{"
        depth -= text[i] in ")]}"
        if depth == 0:
            return text[start + 1 : i], i + 1
    raise ValueError("unbalanced")


def polyline(vertices, closed):
    count = len(vertices)

    def corner(i):
        x, y, r = vertices[i % count]
        ends = []
        for px, py, _ in (vertices[(i - 1) % count], vertices[(i + 1) % count]):
            d = math.hypot(px - x, py - y)
            k = min(r, d / 2) / d
            ends.append((x + (px - x) * k, y + (py - y) * k))
        return ends

    first = corner(0)[1] if closed else vertices[0][:2]
    path = f"M{n(first[0])} {n(first[1])}"
    for i in range(1, count + 1 if closed else count):
        x, y, r = vertices[i % count]
        if r == 0 or (not closed and i == count - 1):
            path += f"L{n(x)} {n(y)}"
            continue
        enter, leave = corner(i)
        path += f"L{n(enter[0])} {n(enter[1])}Q{n(x)} {n(y)} {n(leave[0])} {n(leave[1])}"
    return path + ("Z" if closed else "")


def shapes_of(source, name):
    """Each shape as its role, whether it is solid, and its element."""
    at = re.search(rf"static const {name} = Glyph\(", source)
    if not at:
        # An alias, or a const list: AppGlyphs hands some on to Glyphs.
        raise SystemExit(f"{name}: not a plain glyph")
    body, _ = call(source, at.end() - 1)
    shapes = []
    for match in re.finditer(r"Glyph(Box|Circle|Arc|Oval|Path|Polyline|Link)\(", body):
        args, _ = call(body, match.end() - 1)
        parts = split_args(args)
        named = {p.split(":")[0]: p.split(":")[1].strip() for p in parts if re.match(r"^\w+:", p)}
        plain = [p for p in parts if not re.match(r"^\w+:", p)]
        solid = named.get("solid") == "true"
        role = named.get("role", "GlyphRole.body").split(".")[-1]
        kind = match.group(1)
        if kind == "Path":
            d = "".join(re.findall(r"'([^']*)'", plain[0]))
            element = f'<path d="{d}"/>'
        elif kind == "Polyline":
            vertices = []
            for v in re.finditer(r"GlyphVertex\(([^)]*)\)", plain[0]):
                values = [number(p) for p in split_args(v.group(1))]
                vertices.append((values + [0.0])[:3])
            element = f'<path d="{polyline(vertices, named.get("closed") == "true")}"/>'
        elif kind == "Link":
            role = "line"
            (ax, ay), (bx, by) = ([number(v) for v in split_args(re.fullmatch(r"Offset\((.*)\)", p).group(1))] for p in plain[:2])
            inset = (number(plain[2]) + 1.8) / math.hypot(bx - ax, by - ay)
            dx, dy = (bx - ax) * inset, (by - ay) * inset
            element = f'<path d="M{n(ax + dx)} {n(ay + dy)}L{n(bx - dx)} {n(by - dy)}"/>'
        else:
            v = [number(p) for p in plain]
            if kind == "Box":
                element = f'<rect x="{n(v[0])}" y="{n(v[1])}" width="{n(v[2]-v[0])}" height="{n(v[3]-v[1])}" rx="{n(v[4])}"/>'
            elif kind == "Circle":
                element = f'<circle cx="{n(v[0])}" cy="{n(v[1])}" r="{n(v[2])}"/>'
            elif kind == "Oval":
                element = f'<ellipse cx="{n((v[0]+v[2])/2)}" cy="{n((v[1]+v[3])/2)}" rx="{n((v[2]-v[0])/2)}" ry="{n((v[3]-v[1])/2)}"/>'
            else:
                x, y, r, start, sweep = v
                a, b = (x + r * math.cos(start), y + r * math.sin(start)), (x + r * math.cos(start + sweep), y + r * math.sin(start + sweep))
                element = f'<path d="M{n(a[0])} {n(a[1])}A{n(r)} {n(r)} 0 {int(abs(sweep) > math.pi)} {int(sweep > 0)} {n(b[0])} {n(b[1])}"/>'
        shapes.append((role, solid, element))
    return shapes


def with_paint(element, paint):
    return element.replace("/>", f" {paint}/>")


def glyph(shapes):
    """GlyphPainter at fill 0."""
    body = "".join(with_paint(e, 'fill="#000" stroke="none"') if solid else e for _, solid, e in shapes)
    return svg(1.8, body)


def filled(shapes):
    """GlyphPainter at fill 1: bodies filled, details cut out of them, and
    lines at _filledLineWidth, all but the details' cuts drawn over again."""
    bodies = "".join(e for role, _, e in shapes if role == "body")
    details = "".join(
        with_paint(e, 'fill="#000" stroke="none"') if solid else e for role, solid, e in shapes if role == "detail"
    )
    fill = f'<g fill="#000" stroke="none">{bodies}</g>' if bodies else ""
    if fill and details:
        fill = (
            '<mask id="cut" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24">'
            f'<rect width="24" height="24" fill="#fff" stroke="none"/>{details}</mask><g mask="url(#cut)">{fill}</g>'
        )
    over = ""
    for role, solid, element in shapes:
        if role == "detail":
            continue
        if solid:
            # A dot grows with the lines beside it.
            if role == "line":
                element = re.sub(r'r="([\d.]+)"', lambda m: f'r="{n(float(m.group(1)) * 2.2 / 1.8)}"', element)
            over += with_paint(element, 'fill="#000" stroke="none"')
        else:
            over += with_paint(element, 'stroke-width="2.2"') if role == "line" else element
    return svg(1.8, fill + over)


def svg(width, body):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000"'
        f' stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round">{body}</svg>\n'
    )


def rounded(vertices):
    """RoundedPolygon with smoothing 0: each corner an arc, its radius cut
    down where two corners share an edge too short for both."""
    count = len(vertices)
    cuts = []
    for i in range(count):
        (x, y, r), (ax, ay, _), (bx, by, _) = vertices[i], vertices[i - 1], vertices[(i + 1) % count]
        u = (ax - x, ay - y)
        v = (bx - x, by - y)
        lu, lv = math.hypot(*u), math.hypot(*v)
        cos = (u[0] * v[0] + u[1] * v[1]) / lu / lv
        sin = math.sqrt(max(0, 1 - cos * cos))
        cuts.append((r * (cos + 1) / sin if sin > 1e-3 else 0, r))
    path = []
    for i in range(count):
        x, y, _ = vertices[i]
        need, radius = cuts[i]
        allowed, ends = need, []
        for j in (i - 1, (i + 1) % count):
            ox, oy, _ = vertices[j]
            side = math.hypot(ox - x, oy - y)
            total = need + cuts[j][0]
            allowed = min(allowed, need * min(1, side / total) if total else 0)
        for j in (i - 1, (i + 1) % count):
            ox, oy, _ = vertices[j]
            side = math.hypot(ox - x, oy - y)
            ends.append((x + (ox - x) / side * allowed, y + (oy - y) / side * allowed))
        radius = radius * allowed / need if need else 0
        path.append((ends[0], ends[1], radius, (x, y)))
    # Points along each arc, to find the box the shape is normalized to.
    points = []
    for enter, leave, radius, tip in path:
        if radius == 0:
            points.append(tip)
            continue
        mx, my = (enter[0] + leave[0]) / 2 - tip[0], (enter[1] + leave[1]) / 2 - tip[1]
        half = math.hypot(mx, my)
        cut = math.hypot(enter[0] - tip[0], enter[1] - tip[1])
        away = math.hypot(cut, radius)
        center = (tip[0] + mx / half * away, tip[1] + my / half * away)
        a = math.atan2(enter[1] - center[1], enter[0] - center[0])
        b = math.atan2(leave[1] - center[1], leave[0] - center[0])
        sweep = (b - a + math.pi) % (2 * math.pi) - math.pi
        points += [(center[0] + radius * math.cos(a + sweep * t / 8), center[1] + radius * math.sin(a + sweep * t / 8)) for t in range(9)]
    return points


def turned(x, y, degrees):
    a = math.radians(degrees)
    return 0.5 + (x - 0.5) * math.cos(a) - (y - 0.5) * math.sin(a), 0.5 + (x - 0.5) * math.sin(a) + (y - 0.5) * math.cos(a)


def star(count):
    result = []
    for i in range(count * 2):
        radius, a = (1 if i % 2 == 0 else 0.8), math.pi * i / count - math.pi / 2
        result.append((radius * math.cos(a), radius * math.sin(a), 0.5))
    return result


def repeated(points, reps):
    return [(*turned(x, y, i * 360 / reps), r) for i in range(reps) for x, y, r in points]


def mirrored(points, reps):
    measures = [(math.atan2(y - 0.5, x - 0.5), math.hypot(x - 0.5, y - 0.5), r) for x, y, r in points]
    section, result = math.pi / reps, []
    for rep in range(reps * 2):
        even = rep % 2 == 0
        for index in range(len(points)):
            i = index if even else len(points) - 1 - index
            if i > 0 or even:
                a = section * rep + (measures[i][0] if even else section - measures[i][0] + 2 * measures[0][0])
                result.append((0.5 + math.cos(a) * measures[i][1], 0.5 + math.sin(a) * measures[i][1], measures[i][2]))
    return result


SHAPES = {
    "cookie6": repeated([(0.723, 0.884, 0.394), (0.5, 1.099, 0.398)], 6),
    "cookie9": star(9),
    "cookie12": star(12),
    "clover4": mirrored([(0.5, 0.074, 0), (0.725, -0.099, 0.476)], 4),
}


def shape(vertices):
    points = rounded(vertices)
    left, right = min(p[0] for p in points), max(p[0] for p in points)
    top, bottom = min(p[1] for p in points), max(p[1] for p in points)
    side = max(right - left, bottom - top)
    dx, dy = (side - right + left) / 2 - left, (side - bottom + top) / 2 - top
    d = "L".join(f"{n((x + dx) / side * 100)} {n((y + dy) / side * 100)}" for x, y in points)
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><path d="M{d}Z"/></svg>\n'


def main():
    sources = [
        subprocess.run(["git", "-C", str(where), "show", what], check=True, capture_output=True).stdout.decode("utf-8")
        for where, what in SOURCES
    ]
    for name, file in GLYPHS.items():
        source = next(s for s in sources if re.search(rf"static const {name} = Glyph\(", s))
        shapes = shapes_of(source, name)
        if f"icons/{file}.svg" in USED:
            (OUT / f"{file}.svg").write_text(glyph(shapes), encoding="utf-8", newline="\n")
        twin = OUT / f"{file}-filled.svg"
        if file in FILLED:
            twin.write_text(filled(shapes), encoding="utf-8", newline="\n")
    # playPause(0): the triangle as drawn and filled.
    (OUT / "play.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#000" stroke="#000"'
        ' stroke-width="1.8" stroke-linejoin="round"><path d="M8.3 5.6L18.8 12L8.3 18.4Z"/></svg>\n', encoding="utf-8", newline="\n")
    (OUT / "stop-bars.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#000" stroke="#000"'
        ' stroke-width="1.8" stroke-linejoin="round"><path d="M6.9 5.9H9.1V18.1H6.9ZM14.9 5.9H17.1V18.1H14.9Z"/></svg>\n', encoding="utf-8", newline="\n")
    for name, vertices in SHAPES.items():
        (OUT / f"shape-{name}.svg").write_text(shape(vertices), encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
