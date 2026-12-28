"""Writes dist/THIRD-PARTY.txt: the licences of everything inside the app.

    python tools/notices.py          (tools/pack.ps1 runs it)
"""
import json, pathlib, subprocess

root = pathlib.Path(__file__).parent.parent
data = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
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
line = "\n\n" + "-" * 80 + "\n"
gnu = "".join(line + (root / "assets/licences" / f).read_text(encoding="utf8") for f in ("LGPL-3.0.txt", "GPL-3.0.txt"))
out = root / "dist/THIRD-PARTY.txt"
out.parent.mkdir(exist_ok=True)
out.write_text("Kinocta is free software under the GNU General Public License, version 3 (text at the end).\n"
               "Source: https://github.com/noorshikalgar/kinocta\n\nIt contains the work of others.\n\n" + engine + "\n\n" + "\n".join(rows)
               + "".join(f"{line}{', '.join(sorted(set(n)))}\n\n{t}" for t, n in texts.items()) + gnu + "\n", encoding="utf8")
print(f"{len(rows)} packages, {len(texts)} licence texts, {out.stat().st_size // 1024} KB")
