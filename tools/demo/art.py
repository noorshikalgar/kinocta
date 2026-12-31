"""Draws the artwork of the invented library in the public pictures.

    python tools/demo/art.py <folder>

Everything here is made up and drawn by this file: no studio's artwork, no
real people. Needs Edge (or Chrome on a Mac) and Pillow.
"""
import math, pathlib, random, subprocess, sys, tempfile

def ridge(r, w, base, rough, step, seed):
    """A line of hills across the picture."""
    rnd = random.Random(seed)
    a = [(rnd.uniform(.6, 1.6), rnd.uniform(0, 6.3), rnd.uniform(.5, 1)) for _ in range(5)]
    pts = []
    for i in range(int(w / step) + 2):
        x = i * step
        y = sum(math.sin(x / w * 6.3 * f * (k + 1) * .8 + p) * m / (k + 1) for k, (f, p, m) in enumerate(a))
        pts.append((x, base - y * rough + rnd.uniform(-1, 1) * r))
    return pts

def shape(pts, w, h, c, extra=""):
    d = f"M0 {h}" + "".join(f"L{x:.1f} {y:.1f}" for x, y in pts) + f"L{w} {h}Z"
    return f'<path d="{d}" fill="{c}" {extra}/>'

def mix(a, b, t):
    p = lambda c: [int(c[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x + (y - x) * t):02x}" for x, y in zip(p(a), p(b)))

class S:
    """One scene, any shape of picture. u is a unit that fits both."""
    n = 0
    def __init__(s, w, h, seed, sky):
        s.w, s.h, s.seed, s.r, s.u = w, h, seed, random.Random(seed), min(w, h * .9) / 100
        S.n += 1
        s.id = f"g{S.n}"
        stops = "".join(f'<stop offset="{i / (len(sky) - 1)}" stop-color="{c}"/>' for i, c in enumerate(sky))
        s.o = [f'<defs><linearGradient id="{s.id}" x1="0" y1="0" x2="0" y2="1">{stops}</linearGradient></defs>'
               f'<rect width="{w}" height="{h}" fill="url(#{s.id})"/>']
    def add(s, *x): s.o += x; return s
    def disc(s, x, y, r, c, o=1): return s.add(f'<circle cx="{x*s.w:.0f}" cy="{y*s.h:.0f}" r="{r*s.u:.1f}" fill="{c}" opacity="{o}"/>')
    def halo(s, x, y, r, c):
        for k, o in ((2.1, .07), (1.6, .1), (1.25, .14)): s.disc(x, y, r * k, c, o)
        return s.disc(x, y, r, c)
    def stars(s, n, low=.6):
        for _ in range(n):
            s.add(f'<circle cx="{s.r.random()*s.w:.0f}" cy="{s.r.random()*s.h*low:.0f}" r="{s.r.uniform(.12,.42)*s.u:.1f}" fill="#fff" opacity="{s.r.uniform(.3,.95):.2f}"/>')
        return s
    def hills(s, top, bottom, a, b, n, rough=6, jag=0):
        for i in range(n):
            t = i / max(1, n - 1)
            s.add(shape(ridge(jag * s.u, s.w, (top + (bottom - top) * t) * s.h, rough * s.u * (1 - t * .3), 3 * s.u if jag else 1.5 * s.u, s.seed * 9 + i), s.w, s.h, mix(a, b, t)))
        return s
    def pines(s, y, c, size, n, seed=0):
        r = random.Random(s.seed + seed)
        for _ in range(n):
            x, k = r.random() * s.w, size * s.u * r.uniform(.6, 1.3)
            b = (y + r.uniform(-.015, .03)) * s.h
            d = "".join(f"M{x-k*.32*q:.0f} {b-k*(1-q)*.95:.0f}L{x:.0f} {b-k*(1.42-q)*.95:.0f}L{x+k*.32*q:.0f} {b-k*(1-q)*.95:.0f}Z" for q in (.45, .7, 1))
            s.add(f'<path d="{d}M{x-k*.03:.0f} {b:.0f}h{k*.06:.0f}v{k*.1:.0f}h-{k*.06:.0f}Z" fill="{c}"/>')
        return s
    def sea(s, y, a, b, shine=None, x=.5):
        s.add(f'<rect y="{y*s.h:.0f}" width="{s.w}" height="{s.h*(1-y)+2:.0f}" fill="{a}"/>')
        for i in range(26):
            t = (i / 26) ** 1.5
            yy, ww = (y + (1 - y) * t) * s.h, s.u * (4 + 40 * t) * s.r.uniform(.5, 1.4)
            s.add(f'<rect x="{s.r.random()*s.w:.0f}" y="{yy:.0f}" width="{ww:.0f}" height="{max(1,s.u*.5*(t+.2)):.1f}" rx="2" fill="{b}" opacity=".5"/>')
            if shine:
                ww = s.u * (5 + 22 * t) * s.r.uniform(.4, 1.2)
                s.add(f'<rect x="{x*s.w-ww/2+s.r.uniform(-3,3)*s.u:.0f}" y="{yy:.0f}" width="{ww:.0f}" height="{max(1.5,s.u*.8*(t+.25)):.1f}" rx="3" fill="{shine}" opacity=".75"/>')
        return s
    def city(s, y, c, light, n, tall, seed=0, lit=.35):
        r = random.Random(s.seed * 3 + seed); x = -4 * s.u
        while x < s.w:
            ww, hh = r.uniform(5, 13) * s.u, r.uniform(.35, 1) * tall * s.u
            s.add(f'<rect x="{x:.0f}" y="{y*s.h-hh:.0f}" width="{ww:.0f}" height="{hh+s.h:.0f}" fill="{c}"/>')
            for a in range(1, int(ww / s.u / 1.7)):
                for b in range(1, int(hh / s.u / 2.4)):
                    if r.random() < lit: s.add(f'<rect x="{x+a*1.7*s.u-.3*s.u:.1f}" y="{y*s.h-hh+b*2.4*s.u:.1f}" width="{.8*s.u:.1f}" height="{1.1*s.u:.1f}" fill="{light}" opacity="{r.uniform(.5,1):.2f}"/>')
            x += ww + r.uniform(0, 1.2) * s.u
        return s

def dunes(w, h, k):
    s = S(w, h, 11 + k, ["#f7b267", "#f4845f", "#c8553d"]).halo(.62, .33, 17, "#ffe8c2").hills(.5, .84, "#d96c47", "#4a1c26", 5, 7)
    for i in range(5):
        x, y = w * .3 + i * 7 * s.u, h * .735 - i * 1.0 * s.u
        s.add(f'<path d="M{x:.0f} {y:.0f}q{1.2*s.u:.1f} {-6*s.u:.1f} {2.2*s.u:.1f} 0Z" fill="#2a0f18"/><circle cx="{x+1.1*s.u:.1f}" cy="{y-4*s.u:.1f}" r="{.9*s.u:.1f}" fill="#2a0f18"/>')
    return s
def orbit(w, h, k):
    s = S(w, h, 21 + k, ["#05060f", "#0b1230", "#1a2350"]).stars(130, 1)
    s.add(f'<circle cx="{w*.5}" cy="{h*1.12:.0f}" r="{max(w,h)*.52:.0f}" fill="#8fd6ff" opacity=".16"/><circle cx="{w*.5}" cy="{h*1.14:.0f}" r="{max(w,h)*.51:.0f}" fill="#1f5f8b"/><circle cx="{w*.56}" cy="{h*1.2:.0f}" r="{max(w,h)*.51:.0f}" fill="#123a5c"/>')
    x, y, u = w * .5, h * .36, s.u
    return s.disc(.82, .47, 6, "#e9e4d4").disc(.845, .458, 5.5, "#0d1536").add(f'<g transform="rotate(-24 {x} {y})" fill="#e8edf5"><rect x="{x-5*u}" y="{y-3.4*u}" width="{10*u}" height="{6.8*u}" rx="{u}"/><rect x="{x-24*u}" y="{y-2.6*u}" width="{16*u}" height="{5.2*u}" fill="#f2a33a"/><rect x="{x+8*u}" y="{y-2.6*u}" width="{16*u}" height="{5.2*u}" fill="#f2a33a"/><rect x="{x-9*u}" y="{y-.4*u}" width="{18*u}" height="{.8*u}"/></g>')
def lighthouse(w, h, k):
    s = S(w, h, 31 + k, ["#0e1b33", "#27496d", "#e58f65"]).stars(50, .35)
    x, y, u = w * .68, h * .66, s.u
    s.add(f'<path d="M{x} {y-40*u}L{-.1*w} {y-62*u}L{-.1*w} {y-34*u}Z" fill="#ffe9b0" opacity=".28"/>').sea(.66, "#12304a", "#1f4a69", "#f3b17a", .3)
    s.add(f'<path d="M{x-17*u} {y+9*u}q{9*u} {-13*u} {17*u} {-10*u}q{13*u} {1*u} {20*u} {11*u}Z" fill="#0a1522"/>'
          f'<path d="M{x-4.4*u} {y}L{x-2.7*u} {y-36*u}H{x+2.7*u}L{x+4.4*u} {y}Z" fill="#f4efe4"/><path d="M{x-3.9*u} {y-10*u}L{x-3.45*u} {y-20*u}H{x+3.45*u}L{x+3.9*u} {y-10*u}Z" fill="#c8402f"/>'
          f'<rect x="{x-3.8*u}" y="{y-38*u}" width="{7.6*u}" height="{2*u}" fill="#0a1522"/><rect x="{x-2.2*u}" y="{y-42.4*u}" width="{4.4*u}" height="{4.6*u}" fill="#ffe9b0"/><path d="M{x-3*u} {y-42.4*u}L{x} {y-46*u}L{x+3*u} {y-42.4*u}Z" fill="#c8402f"/>')
    bx, by = w * .27, h * .755
    return s.add(f'<path d="M{bx-11*u} {by}H{bx+11*u}L{bx+8*u} {by+4*u}H{bx-8*u}Z" fill="#0a1522"/><rect x="{bx-6*u}" y="{by-4*u}" width="{11*u}" height="{4*u}" fill="#e9dfcc"/><rect x="{bx-1*u}" y="{by-8*u}" width="{3*u}" height="{4*u}" fill="#c8402f"/>')
def lanterns(w, h, k):
    s = S(w, h, 41 + k, ["#120b2e", "#3a1d5c", "#b1485f"]).stars(60, .5).hills(.7, .82, "#3b1b4e", "#170b26", 3, 5)
    for i in range(24):
        x, y, z = s.r.random() * w, s.r.random() * h * .74, s.u * s.r.uniform(1.4, 6.2) 
        s.add(f'<circle cx="{x:.0f}" cy="{y:.0f}" r="{z*1.7:.1f}" fill="#ffb347" opacity=".13"/><path d="M{x-z*.62:.1f} {y-z*.7:.1f}q{z*.62:.1f} {-z*.5:.1f} {z*1.24:.1f} 0l{-z*.2:.1f} {z*1.45:.1f}h{-z*.84:.1f}Z" fill="#ffc46b"/><rect x="{x-z*.42:.1f}" y="{y+z*.62:.1f}" width="{z*.84:.1f}" height="{z*.16:.1f}" fill="#fff1cf"/>')
    return s.sea(.86, "#1b0f2c", "#4a2450", "#ff9f5a", .5)
def tower(w, h, k):
    s = S(w, h, 51 + k, ["#04131f", "#0b3a47", "#3f8f86"]).stars(110, .6).hills(.6, .88, "#1d5d62", "#03141c", 5, 9, .7)
    x, b, u = w * .5, h * .7, s.u
    s.add(f'<path d="M{x-7*u} {b}L{x} {b-46*u}L{x+7*u} {b}" fill="none" stroke="#02090e" stroke-width="{1.1*u}"/>' + "".join(f'<path d="M{x-7*u*(1-t)} {b-46*u*t}L{x+7*u*(1-t-.12)} {b-46*u*(t+.12)}M{x+7*u*(1-t)} {b-46*u*t}L{x-7*u*(1-t-.12)} {b-46*u*(t+.12)}" stroke="#02090e" stroke-width="{.5*u}"/>' for t in (0, .12, .24, .36, .48, .6, .72, .84)))
    for r in (7, 13, 20): s.add(f'<path d="M{x-r*u*.8} {b-46*u-r*u*.6}A{r*u} {r*u} 0 0 1 {x+r*u*.8} {b-46*u-r*u*.6}" fill="none" stroke="#f2c14e" stroke-width="{.9*u}" opacity="{1.1-r/24:.2f}" stroke-linecap="round"/>')
    return s.disc(.5, (b - 46 * u) / h, 1.5, "#f2c14e").pines(.93, "#020c12", 13, 26)
def windows(w, h, k):
    s = S(w, h, 61 + k, ["#1a1c24", "#101117"]); r = s.r
    cw, ch = 13 * s.u, 15 * s.u
    for a in range(int(w / cw) + 1):
        for b in range(int(h / ch) + 1):
            c = r.choice(["#23262f"] * 7 + ["#e9b44c", "#2f4858", "#2f4858", "#8c3b3b"])
            x, y = a * cw + 2.4 * s.u, b * ch + 2.4 * s.u
            s.add(f'<rect x="{x:.0f}" y="{y:.0f}" width="{8.4*s.u:.0f}" height="{10.4*s.u:.0f}" fill="{c}"/><rect x="{x+3.9*s.u:.0f}" y="{y:.0f}" width="{.6*s.u:.1f}" height="{10.4*s.u:.0f}" fill="#15171d"/>')
    x, y = int(w / cw * .55) * cw + 2.4 * s.u, int(h / ch * .64) * ch + 2.4 * s.u; u = s.u
    return s.add(f'<rect x="{x}" y="{y}" width="{8.4*u}" height="{10.4*u}" fill="#ffd27a"/><circle cx="{x+4.4*u}" cy="{y+4.4*u}" r="{1.5*u}" fill="#15171d"/><path d="M{x+1.8*u} {y+10.4*u}q0 {-4.6*u} {2.6*u} {-4.6*u}t{2.6*u} {4.6*u}Z" fill="#15171d"/>')
def winter(w, h, k):
    s = S(w, h, 71 + k, ["#5b7c99", "#a9c0cf", "#f1e3d3"]).disc(.3, .3, 8, "#fff6e6").hills(.5, .7, "#8fa9bb", "#dfe8ee", 3, 9, .5).pines(.72, "#3c5a6b", 13, 34).hills(.76, .9, "#e8eff3", "#ffffff", 2, 3)
    x, y, u = w * .6, h * .8, s.u
    s.add(f'<rect x="{x-8*u}" y="{y-8*u}" width="{16*u}" height="{9*u}" fill="#4a2c22"/><path d="M{x-10.5*u} {y-7*u}L{x} {y-16*u}L{x+10.5*u} {y-7*u}Z" fill="#fff"/><rect x="{x-4.6*u}" y="{y-5.6*u}" width="{3.6*u}" height="{3.4*u}" fill="#ffc861"/><rect x="{x+1.6*u}" y="{y-5.8*u}" width="{3.2*u}" height="{6.8*u}" fill="#2b1812"/>')
    s.pines(.93, "#1d3442", 24, 9, 5)
    for _ in range(90): s.add(f'<circle cx="{s.r.random()*w:.0f}" cy="{s.r.random()*h:.0f}" r="{s.r.uniform(.2,.7)*u:.1f}" fill="#fff" opacity=".8"/>')
    return s
def train(w, h, k):
    s = S(w, h, 81 + k, ["#ffd6a5", "#ff8c61", "#8c2f39"]).disc(.26, .28, 11, "#fff0cf").hills(.45, .62, "#c4513f", "#7b2431", 3, 11, 1.4)
    y, u = h * .6, s.u
    s.add(f'<rect y="{y:.0f}" width="{w}" height="{3*u:.1f}" fill="#2c0d18"/>')
    for i in range(int(w / (16 * u)) + 2):
        x = i * 16 * u
        s.add(f'<path d="M{x-3*u} {y+2*u}H{x+19*u}V{y+9*u}H{x+16*u}A{6.5*u} {8*u} 0 0 0 {x+3*u} {y+9*u}V{h}H{x-3*u}Z" fill="#2c0d18"/>')
    for i in range(5):
        x = w * .18 + i * 13.4 * u
        s.add(f'<rect x="{x}" y="{y-6*u}" width="{12.6*u}" height="{5.4*u}" rx="{u*.8}" fill="#1c0911"/>' + "".join(f'<rect x="{x+(1.2+j*2.8)*u}" y="{y-4.8*u}" width="{1.8*u}" height="{1.8*u}" fill="#ffd27a"/>' for j in range(4)))
    return s.hills(.9, .97, "#3a101e", "#1c0911", 2, 4)
def harbour(w, h, k):
    s = S(w, h, 91 + k, ["#0b1026", "#26326b", "#d06a8c"]).stars(40, .3).halo(.72, .33, 7, "#ffe6d0").city(.62, "#2b2f63", "#ffd58a", 0, 34, 1, .12).city(.64, "#12142e", "#ffcf7a", 0, 24, 2, .3).sea(.64, "#10132c", "#2a3170", "#ff9fb0", .72)
    x, y, u = w * .3, h * .76, s.u
    return s.add(f'<path d="M{x-15*u} {y}H{x+16*u}L{x+12*u} {y+5*u}H{x-12*u}Z" fill="#070816"/><rect x="{x+4*u}" y="{y-6*u}" width="{7*u}" height="{6*u}" fill="#e7e2d6"/><path d="M{x-8*u} {y}V{y-15*u}L{x+3*u} {y-2*u}M{x-8*u} {y-15*u}L{x-13*u} {y}" stroke="#070816" stroke-width="{.8*u}" fill="none"/>')
def docks(w, h, k):
    s = S(w, h, 95 + k, ["#0c3b47", "#2f7f86", "#f3c98b"]).halo(.24, .43, 9, "#fff1cf").city(.62, "#3a7078", "#ffe2a0", 0, 26, 1, .1).sea(.64, "#0d3540", "#2b6d75", "#ffe0a3", .24); u = s.u
    for x, z in ((.62, 1), (.84, 1.25)):
        x, y = x * w, h * .68
        s.add(f'<g stroke="#082029" stroke-width="{1.5*u*z:.1f}" fill="none"><path d="M{x-5*u*z} {y}V{y-30*u*z}M{x+5*u*z} {y}V{y-30*u*z}M{x-24*u*z} {y-30*u*z}H{x+13*u*z}M{x} {y-41*u*z}L{x-22*u*z} {y-30*u*z}M{x} {y-41*u*z}V{y-30*u*z}M{x} {y-41*u*z}L{x+12*u*z} {y-30*u*z}M{x-5*u*z} {y-14*u*z}H{x+5*u*z}"/><path d="M{x-17*u*z} {y-30*u*z}V{y-18*u*z}" stroke-width="{.6*u}"/></g><rect x="{x-20*u*z}" y="{y-18*u*z}" width="{6*u*z}" height="{4*u*z}" fill="#d6573c"/>')
    s.add(f'<path d="M{.42*w} {.68*h}H{w}V{h}H{.36*w}Z" fill="#082029"/>')
    for i in range(16):
        x, y = w * .5 + (i % 6) * 9 * u, h * .68 - (i // 6 + 1) * 4 * u
        if x < w: s.add(f'<rect x="{x:.0f}" y="{y:.0f}" width="{8.5*u:.0f}" height="{3.6*u:.0f}" fill="{["#d6573c","#e2b04a","#3f8f86","#c9d6cf"][(i*5+i//6)%4]}"/>')
    return s
def forest(w, h, k):
    s = S(w, h, 101 + k, ["#dfe8b8", "#8fbf8a", "#2f6b56"]).disc(.5, .34, 14, "#fbfbe0", .9)
    for i, (c, n, ww) in enumerate((("#7fb08a", 16, 1.6), ("#4b8a70", 11, 2.6), ("#23564b", 7, 4.4), ("#0d2b29", 4, 8))):
        r = random.Random(s.seed + i)
        for j in range(n):
            x = (j + r.uniform(.1, .9)) / n * w
            s.add(f'<path d="M{x-ww*.5*s.u:.0f} 0h{ww*s.u:.0f}l{ww*.25*s.u:.0f} {h}h{-ww*1.5*s.u:.0f}Z" fill="{c}"/>')
        s.add(shape(ridge(0, w, h * (.74 + i * .06), 2.5 * s.u, 2 * s.u, s.seed + 40 + i), w, h, c))
    x, y, u = w * .5, h * .8, s.u
    return s.add(f'<g fill="#0a1f1e"><path d="M{x-7*u} {y-9*u}q{5*u} {-3*u} {11*u} {-1*u}l{3*u} {-7*u}l{4*u} {-1*u}l{1.6*u} {2.4*u}l{-3*u} {1.4*u}l{-1.6*u} {8*u}l{-1*u} {8*u}h{-1.4*u}l{-.6*u} {-7*u}h{-7*u}l{-1*u} {7*u}h{-1.4*u}l{-.6*u} {-8*u}Z"/></g><path d="M{x+8*u} {y-17*u}q{-3*u} {-3*u} {-2*u} {-8*u}M{x+6.6*u} {y-21*u}l{-3*u} {-2*u}M{x+9*u} {y-17*u}q{3*u} {-3*u} {3*u} {-8*u}M{x+11.4*u} {y-21*u}l{3*u} {-2*u}" stroke="#0a1f1e" stroke-width="{.8*u}" fill="none"/>')
def storm(w, h, k):
    s = S(w, h, 111 + k, ["#1d2733", "#3f5468", "#d9b36c"]); u = s.u
    for i in range(34):
        y = s.r.uniform(-.02, .3) * h
        s.add(f'<ellipse cx="{s.r.random()*w:.0f}" cy="{y:.0f}" rx="{s.r.uniform(10,26)*u:.0f}" ry="{s.r.uniform(5,10)*u:.0f}" fill="{mix("#141b24","#50657a",max(0,min(1,y/h/.32)))}"/>')
    x, y = w * .66, h * .33
    s.add(f'<path d="M{x} {y}l{-7*u} {17*u}h{5*u}l{-6*u} {19*u}l{15*u} {-23*u}h{-6*u}l{6*u} {-13*u}Z" fill="#fff3c4"/>').hills(.72, .9, "#b98a3e", "#4c3617", 4, 3)
    x, y = w * .3, h * .76
    return s.add(f'<rect x="{x-6*u}" y="{y-9*u}" width="{12*u}" height="{10*u}" fill="#7d2b22"/><path d="M{x-7.4*u} {y-8.6*u}L{x-4*u} {y-14*u}H{x+4*u}L{x+7.4*u} {y-8.6*u}Z" fill="#221510"/><rect x="{x-2*u}" y="{y-5*u}" width="{4*u}" height="{6*u}" fill="#221510"/>')
def moon(w, h, k):
    s = S(w, h, 121 + k, ["#1a0f14", "#4b1f22", "#a34a2a"]).stars(60, .4).halo(.5, .4, 27, "#f0a05a")
    for a, b, r in ((-9, -8, 5), (8, 3, 7), (-4, 10, 4), (12, -11, 3)): s.add(f'<circle cx="{w*.5+a*s.u}" cy="{h*.4+b*s.u}" r="{r*s.u}" fill="#d98645"/>')
    s.hills(.68, .9, "#5c2320", "#12070a", 4, 6)
    x, y, u = w * .5, h * .7, s.u
    return s.add(f'<path d="M{x} {y+4*u}V{y-9*u}M{x} {y-4*u}q{-6*u} {-1*u} {-8*u} {-9*u}M{x} {y-6*u}q{6*u} {-1*u} {7*u} {-9*u}M{x-4*u} {y-7*u}l{1*u} {-7*u}" stroke="#12070a" stroke-width="{1.2*u}" fill="none" stroke-linecap="round"/>')
def map_(w, h, k):
    s = S(w, h, 131 + k, ["#e9dcc0", "#d8c39a"]); u = s.u
    for i in range(13):
        r = random.Random(s.seed + i // 7); cx, cy = (.36, .4) if i < 7 else (.74, .72); z = (i % 7 + 1) * 6.2 * u
        p = [r.uniform(.8, 1.25) for _ in range(12)]
        q = [(cx * w + math.cos(a / 12 * 6.283) * z * p[a], cy * h + math.sin(a / 12 * 6.283) * z * p[a] * .85) for a in range(12)]
        d = f"M{(q[-1][0]+q[0][0])/2:.0f} {(q[-1][1]+q[0][1])/2:.0f}" + "".join(f"Q{q[a][0]:.0f} {q[a][1]:.0f} {(q[a][0]+q[(a+1)%12][0])/2:.0f} {(q[a][1]+q[(a+1)%12][1])/2:.0f}" for a in range(12))
        s.add(f'<path d="{d}Z" fill="none" stroke="#7a5b3a" stroke-width="{.5*u}" opacity=".8"/>')
    s.add(f'<path d="M{.05*w} {.9*h}Q{.3*w} {.6*h} {.4*w} {.62*h}T{.9*w} {.2*h}" fill="none" stroke="#b5352a" stroke-width="{1.2*u}" stroke-dasharray="{3*u} {2.4*u}"/>')
    x, y = .9 * w, .2 * h
    return s.add(f'<path d="M{x-3*u} {y-3*u}l{6*u} {6*u}m0 {-6*u}l{-6*u} {6*u}" stroke="#b5352a" stroke-width="{1.7*u}"/>')
def orrery(w, h, k):
    s = S(w, h, 141 + k, ["#0d1420", "#182742"]).stars(70, 1); x, y, u = w * .5, h * .42, s.u
    for i, (r, c, a, z) in enumerate(((14, "#d8b26a", 40, 2.4), (23, "#7fb7be", 160, 3.4), (33, "#c96f53", 285, 2.8), (44, "#e8e2d0", 20, 4.4))):
        a = math.radians(a + k * 47)
        s.add(f'<circle cx="{x}" cy="{y}" r="{r*u}" fill="none" stroke="#c9a45c" stroke-width="{.5*u}" opacity=".7"/><circle cx="{x+math.cos(a)*r*u:.0f}" cy="{y+math.sin(a)*r*u:.0f}" r="{z*u}" fill="{c}"/>')
    return s.disc(.5, .42, 6.5, "#f3c969").add(f'<path d="M{x} {y+6*u}V{h}" stroke="#c9a45c" stroke-width="{1.4*u}"/>')
def valley(w, h, k):
    s = S(w, h, 151 + k, ["#9ad1d4", "#cfe8d5", "#f7edc3"]).disc(.76, .22, 8, "#fffbe6").hills(.42, .7, "#7fb3a6", "#3f7d6e", 4, 9)
    x, u = w * .5, s.u
    s.add(f'<path d="M{x-2*u} {.66*h}Q{x+22*u} {.75*h} {x-6*u} {.82*h}T{x+4*u} {h}H{x+34*u}Q{x+26*u} {.88*h} {x+16*u} {.83*h}T{x+3*u} {.66*h}Z" fill="#bfe6ea"/>')
    for i in range(7):
        a, b = w * (.1 + .11 * i) + s.r.uniform(-3, 3) * u, h * s.r.uniform(.7, .8)
        if abs(a - x) > 12 * u: s.add(f'<rect x="{a-3*u:.0f}" y="{b-4*u:.0f}" width="{6*u:.0f}" height="{4.4*u:.0f}" fill="#f6efe0"/><path d="M{a-4*u:.0f} {b-3.8*u:.0f}l{4*u:.0f} {-4*u:.0f}l{4*u:.0f} {4*u:.0f}Z" fill="#c2543c"/>')
    return s.pines(.97, "#1d4a42", 16, 16)

# id: scene, title on the poster, typeface, colour, where the title stands
ART = {
    "salt": (dunes, "THE SALT\nROAD", "Bahnschrift", "#ffe0b8", .93), "orbit": (orbit, "LOW ORBIT\nBLUES", "Bahnschrift", "#ffffff", .1),
    "ferry": (lighthouse, "Last Ferry to\nAldermoor", "Georgia", "#fdf3df", .12), "lantern": (lanterns, "TWELVE\nLANTERNS", "Constantia", "#fff0d0", .93),
    "signal": (tower, "THE QUIET\nFREQUENCY", "Bahnschrift", "#f2c14e", .93), "floors": (windows, "NINE\nFLOORS\nDOWN", "Impact", "#f4f1e8", .1),
    "winter": (winter, "Winter Keeps\nIts Word", "Georgia", "#22394a", .1), "canyon": (train, "RED CANYON\nLINE", "Impact", "#fff0cf", .84),
    "glass": (harbour, "The Glass\nPier", "Constantia", "#ffffff", .07), "under": (forest, "UNDERSTOREY", "Bahnschrift", "#e9f2c8", .94),
    "storm": (storm, "A FIELD GUIDE\nTO THUNDER", "Impact", "#fff3c4", .93), "copper": (moon, "COPPER\nMOON", "Constantia", "#ffd9ad", .93),
    "nine": (docks, "HARBOUR\nNINE", "Impact", "#fff1cf", .09), "maps": (map_, "THE MAP\nMAKERS", "Constantia", "#5a2018", .92),
    "orrery": (orrery, "Night Shift at\nthe Orrery", "Georgia", "#f3e6c4", .91), "tin": (valley, "TIN VALLEY", "Bahnschrift", "#1d4a42", .1),
}
STILLS = [docks, harbour, windows, storm, docks, tower, moon, lighthouse, winter, lanterns, train, harbour]

def poster(key):
    f, words, face, c, at = ART[key]; w, h = 480, 720
    lines = words.split("\n"); size = min(82, 760 / max(map(len, lines)) * (1.12 if face == "Impact" else .92))
    y = h * at + size * .8 if at < .5 else h * at - (len(lines) - 1) * size
    t = "".join(f'<text x="{w/2}" y="{y+i*size:.0f}" text-anchor="middle" font-family="{face}" font-weight="{400 if face == "Impact" else 700}" font-size="{size:.0f}" fill="{c}">{l}</text>' for i, l in enumerate(lines))
    return w, h, "".join(f(w, h, 0).o) + t
def face(i):
    r = random.Random(i * 7 + 3); w, h = 240, 320
    skin = ["#f0c8a0", "#8d5a3b", "#d9a374", "#5e3a28", "#f3d3b5", "#b97a52", "#e2b08a", "#704630"][i]
    hair = ["#2a1c17", "#120d0c", "#8a4b22", "#1a1413", "#d9b26a", "#3a2620", "#777", "#0f0c0c"][i]
    bg, coat = ["#d06a4c", "#2f6b66", "#e0b04e", "#4b5b8c", "#8fae8b", "#7a3b52", "#34495e", "#c98f5a"][i], ["#26303f", "#e9dfcc", "#7a2e2e", "#e8b44c", "#2f4858", "#cfd8dc", "#a23e48", "#223"][i]
    long = i % 2 == 0
    return w, h, (f'<rect width="{w}" height="{h}" fill="{bg}"/>' + (f'<path d="M58 140Q58 52 120 52T182 140V236H58Z" fill="{hair}"/>' if long else "") +
        f'<path d="M22 320Q26 240 96 226H144Q214 240 218 320Z" fill="{coat}"/><path d="M99 188H141V232Q120 250 99 232Z" fill="{mix(skin,"#000000",.14)}"/><ellipse cx="120" cy="146" rx="46" ry="57" fill="{skin}"/>'
        f'<path d="M72 138Q70 {78 if i%3 else 70} 120 76T168 138Q{150 if i%2 else 156} 104 {118 if i%4 else 96} 106T72 138Z" fill="{hair}"/>' + (f'<path d="M80 160Q120 232 160 160Q150 212 120 212T80 160Z" fill="{hair}"/>' if i in (3, 6) else ""))

def main(out):
    from PIL import Image
    out.mkdir(parents=True, exist_ok=True)
    jobs = {f"{k}-poster": poster(k) for k in ART}
    jobs |= {f"{k}-wide": (1280, 720, "".join(ART[k][0](1280, 720, 0).o)) for k in ART}
    jobs |= {f"still-{i}": (560, 315, "".join(f(560, 315, i + 1).o)) for i, f in enumerate(STILLS)}
    jobs |= {f"face-{i}": face(i) for i in range(8)}
    # All pictures on a few big sheets: starting Edge for each takes long.
    sheets, x, y, row = [[]], 0, 0, 0
    for name, (w, h, art) in jobs.items():
        if x + w > 5200: x, y, row = 0, y + row, 0
        if y + h > 4400: sheets.append([]); x = y = row = 0
        sheets[-1].append((name, x, y, w, h, art)); x += w; row = max(row, h)
    edge = next(p for p in (r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
                             "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome") if pathlib.Path(p).exists())
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        for i, s in enumerate(sheets):
            t = pathlib.Path(t); page, png = t / f"{i}.html", t / f"{i}.png"
            page.write_text("<meta charset=utf-8><style>*{margin:0}svg{position:absolute;overflow:hidden}</style>" + "".join(f'<svg style="left:{x}px;top:{y}px" width="{w}" height="{h}">{a}</svg>' for _, x, y, w, h, a in s), encoding="utf8")
            subprocess.run([edge, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1", "--window-size=5200,4400", f"--user-data-dir={t/'edge'}", f"--screenshot={png}", page.as_uri()], check=True, capture_output=True, timeout=60)
            sheet = Image.open(png).convert("RGB")
            for name, x, y, w, h, _ in s: sheet.crop((x, y, x + w, y + h)).save(out / f"{name}.jpg", quality=93)
    print(len(jobs), "pictures in", out)

if __name__ == "__main__": main(pathlib.Path(sys.argv[1]))
