"""Draws the app icon: one brush line, one amber half circle under it. Flat, solid colours.

    python assets/icon/make.py

icon.svg        40 px and bigger
icon-small.svg  32 px and smaller: thicker strokes, no dry-brush lines
icon.ico        both, each size drawn on its own (needs Edge and Pillow)
"""
import math, pathlib, random, subprocess, tempfile
here = pathlib.Path(__file__).parent
INK, PAPER, AMBER = "#15171c", "#f6f3ec", "#f5a623"

def smooth(ps):
    """Closed soft curve through the points."""
    n, d = len(ps), f"M{ps[0][0]:.1f} {ps[0][1]:.1f}"
    for i in range(n):
        a, b, c, e = ps[i-1], ps[i], ps[(i+1) % n], ps[(i+2) % n]
        d += "C" + " ".join(f"{v:.1f}" for v in (b[0]+(c[0]-a[0])/6, b[1]+(c[1]-a[1])/6,
                                                 c[0]-(e[0]-b[0])/6, c[1]-(e[1]-b[1])/6, *c))
    return d + "Z"

def width(t, keys):
    for (a, x), (b, y) in zip(keys, keys[1:]):
        if t <= b:
            u = (t - a) / (b - a); u = u * u * (3 - 2 * u)
            return x + (y - x) * u
    return keys[-1][1]

def stroke(at, keys, seed, n=16, rough=.55):
    """The outline of a brush moving along at(t), as wide as keys say."""
    rnd = random.Random(seed); left, right = [], []
    for i in range(n + 1):
        t = i / n; x, y = at(t)
        x0, y0 = at(max(0, t - .01)); x1, y1 = at(min(1, t + .01))
        l = math.hypot(x1 - x0, y1 - y0); nx, ny = -(y1 - y0) / l, (x1 - x0) / l
        w = width(t, keys) / 2
        a, b = w + rnd.uniform(-rough, rough) * min(1, w / 8), w + rnd.uniform(-rough, rough) * min(1, w / 8)
        left.append((x + nx * a, y + ny * a)); right.append((x - nx * b, y - ny * b))
    return smooth(left + right[::-1])

def dry(at, keys, seed, marks):
    """Thin gaps where the brush runs out of ink: (from, to, across -1..1, thick)."""
    out = ""
    for i, (a, b, side, thick) in enumerate(marks):
        def path(t, a=a, b=b, side=side):
            u = a + (b - a) * t; x, y = at(u)
            x0, y0 = at(max(0, u - .01)); x1, y1 = at(min(1, u + .01))
            l = math.hypot(x1 - x0, y1 - y0); w = width(u, keys) / 2 * side
            return x - (y1 - y0) / l * w, y + (x1 - x0) / l * w
        out += stroke(path, [(0, .4), (.5, thick), (1, thick * .8)], seed + i, 8, .2)
    return out

def arc(cx, cy, r, a, b, ry=None):
    ry = ry or r
    return lambda t: (cx + r * math.cos(math.radians(a + (b - a) * t)), cy + ry * math.sin(math.radians(a + (b - a) * t)))

def line(x0, y0, x1, y1, bow):
    return lambda t: (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t - bow * math.sin(math.pi * t))

def icon(top, line_width, bowl, bowl_width, rough, gaps=((), ())):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">'
            f'<rect width="256" height="256" rx="52" fill="{INK}"/>'
            f'<path d="{stroke(top, line_width, 3, 16, rough)}" fill="{PAPER}"/>'
            f'<path d="{stroke(bowl, bowl_width, 5, 20, rough)}" fill="{AMBER}"/>'
            + (f'<path d="{dry(top, line_width, 9, gaps[0])}{dry(bowl, bowl_width, 20, gaps[1])}" fill="{INK}"/>' if gaps[0] else "")
            + "</svg>")

BIG = icon(line(50, 68, 206, 58, 5), [(0, 12), (.1, 31), (.3, 25), (.6, 20), (.86, 28), (.95, 23), (1, 8)],
           arc(128, 122, 70, 180, 0, 76), [(0, 23), (.22, 35), (.42, 33), (1, 3)], .2,
           ([(.6, .93, .3, 1.8), (.68, .97, -.35, 1.5)], [(.55, .86, .35, 2), (.64, .92, -.3, 1.6)]))
SMALL = icon(line(42, 62, 214, 58, 2), [(0, 26), (.12, 38), (.5, 33), (.88, 37), (1, 24)],
             arc(128, 118, 74, 180, 0, 84), [(0, 28), (.12, 44), (.5, 42), (1, 18)], 0)

def draw(svg, size, folder):
    """One picture with see-through corners, drawn by Edge at exactly this size."""
    from PIL import Image
    page, out = folder / "p.html", folder / f"{size}.png"
    page.write_text(f"<style>*{{margin:0}}svg{{display:block;width:{size}px;height:{size}px}}</style>{svg}", encoding="utf8")
    edge = next(p for p in (r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe") if pathlib.Path(p).exists())
    subprocess.run([edge, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
                    "--default-background-color=00000000", "--window-size=600,600", f"--user-data-dir={folder / 'edge'}",
                    f"--screenshot={out}", page.as_uri()], check=True, capture_output=True, timeout=30)
    return Image.open(out).convert("RGBA").crop((0, 0, size, size))

if __name__ == "__main__":
    (here / "icon.svg").write_text(BIG, encoding="utf8")
    (here / "icon-small.svg").write_text(SMALL, encoding="utf8")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        shots = [draw(SMALL if s <= 32 else BIG, s, pathlib.Path(t)) for s in (16, 20, 24, 32, 40, 48, 64, 256)]
    shots[-1].save(here / "icon.ico", sizes=[i.size for i in shots], append_images=shots[:-1])
