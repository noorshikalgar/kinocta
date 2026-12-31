"""Writes dist/THIRD-PARTY.txt: the licences of everything inside the app.

    python tools/notices.py          (tools/pack.ps1 runs it)
    python3 tools/notices.py mac     (tools/pack-mac.sh runs it)
    python3 tools/notices.py linux   (tools/pack-linux.sh runs it)
"""
import json, pathlib, platform, subprocess, sys

mac, linux = sys.argv[1:] == ["mac"], sys.argv[1:] == ["linux"]
target = {"arm64": "aarch64", "x86_64": "x86_64"}.get(platform.machine(), "") + "-apple-darwin" if mac else "x86_64-pc-windows-msvc"
if linux: target = f"{platform.machine()}-unknown-linux-gnu"

root = pathlib.Path(__file__).parent.parent
data = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
                                 cwd=root, capture_output=True, check=True, encoding="utf8").stdout)
texts, rows = {}, []
for p in sorted(data["packages"], key=lambda p: p["name"]):
    if p["name"] == "kinocta": continue
    name = f'{p["name"]} {p["version"]}'
    rows.append(f'{name}: {p["license"] or "see its text below"}. {p["repository"] or ""}'.rstrip())
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.lower().startswith(("license", "licence", "copying", "notice", "unlicense", "copyright")):
            texts.setdefault(f.read_text(encoding="utf8", errors="replace").strip(), []).append(name)
engine = """The video engine, libmpv-2.dll, is a separate program library: mpv, build of 28 December 2026 (ec8b33a694),
built without GPL parts, with FFmpeg. It is used under the GNU Lesser General Public License,
version 3 or later. You may replace libmpv-2.dll with your own build.
Source: https://github.com/mpv-player/mpv/commit/ec8b33a694 and https://ffmpeg.org
Licence: https://www.gnu.org/licenses/lgpl-3.0.html (it adds to https://www.gnu.org/licenses/gpl-3.0.html;
both texts are at the end of this file).

The icons are from Lucide (https://lucide.dev), ISC licence."""
if linux:
    engine = """The video engine, mpv (https://mpv.io), is not in this package: it is the one of your system.

The icons are from Lucide (https://lucide.dev), ISC licence."""
if mac:
    # Everything in the app comes from Homebrew: what the libraries belong to.
    brew = lambda *a: subprocess.run(["brew", *a], capture_output=True, check=True, encoding="utf8").stdout
    cellar, inside = pathlib.Path(brew("--cellar").strip()), {f.name for f in (root / "dist/Kinocta.app/Contents/Frameworks").glob("*.dylib")}
    used = ["mpv", *sorted(set(brew("deps", "mpv").split()))]
    used = [n for n in used if inside & {f.name for f in (cellar / n).glob("*/lib/**/*.dylib")}]
    parts = []
    for f in json.loads(brew("info", "--json=v2", "--formula", *used))["formulae"]:
        version = f["installed"][-1]["version"]
        parts.append(f'{f["name"]} {version}: {f["license"]}. {f["urls"]["stable"]["url"]}')
        for t in sorted((cellar / f["name"] / version).iterdir()):
            if t.is_file() and t.name.lower().startswith(("license", "licence", "copying", "notice", "copyright")):
                texts.setdefault(t.read_text(encoding="utf8", errors="replace").strip(), []).append(f'{f["name"]} {version}')
    engine = """The video engine is mpv with FFmpeg and the libraries they need, in the folder Contents/Frameworks.
They are the unchanged builds of Homebrew (https://brew.sh). Together they are used under the
GNU General Public License, version 3. How each one is built: https://github.com/Homebrew/homebrew-core
Each with its licence and its source:

""" + "\n".join(parts) + """

The icons are from Lucide (https://lucide.dev), ISC licence."""
line = "\n\n" + "-" * 80 + "\n"
gnu = "".join(line + (root / "assets/licences" / f).read_text(encoding="utf8") for f in ("LGPL-3.0.txt", "GPL-3.0.txt"))
out = root / "dist/THIRD-PARTY.txt"
out.parent.mkdir(exist_ok=True)
out.write_text("Kinocta is free software under the GNU General Public License, version 3 (text at the end).\n"
               "Source: https://github.com/noorshikalgar/kinocta\n\nIt contains the work of others.\n\n" + engine + "\n\n" + "\n".join(rows)
               + "".join(f"{line}{', '.join(sorted(set(n)))}\n\n{t}" for t, n in texts.items()) + gnu + "\n", encoding="utf8")
print(f"{len(rows)} packages, {len(texts)} licence texts, {out.stat().st_size // 1024} KB")
