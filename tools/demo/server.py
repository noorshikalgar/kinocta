"""A small pretend Jellyfin server with an invented library, for the public
pictures. Listens on this computer only and signs everybody in.

    python tools/demo/art.py target/demo
    python tools/demo/server.py target/demo 8098

`<folder>/film.mkv`, if it is there, is what every film and episode plays.
"""
import io, json, os, pathlib, re, subprocess, sys, threading, time, urllib.parse
PLACE = os.environ.get("PLACE", "Living room")
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE, PORT = pathlib.Path(sys.argv[1]), int(sys.argv[2])
MIN = 600_000_000
# LIKED=none: an empty watchlist.
liked, wishes = set() if os.environ.get("LIKED") == "none" else {"copper", "maps", "under", "s-nine-18", "canyon"}, {}

FILMS = [  # id, name, year, minutes, rating, for whom, genres, added, story
    ("salt", "The Salt Road", 2019, 128, 7.8, "PG-13", "Adventure Drama", 3, "A salt caravan loses its guide on the second day. The only one who knows the way back is eleven years old and has told no one."),
    ("orbit", "Low Orbit Blues", 2023, 104, 7.1, "PG", "Science Fiction,Comedy", 11, "The last repair crew above Earth has one satellite left to fix and forty years of stories to finish first."),
    ("ferry", "Last Ferry to Aldermoor", 2024, 112, 8.2, "PG-13", "Mystery,Drama", 12, "The keeper of a closed lighthouse sees a ferry arrive every night at ten past two. It was taken out of service in 1974. Tonight someone gets off."),
    ("lantern", "Twelve Lanterns", 2021, 97, 7.6, "G", "Family,Fantasy", 6, "Each winter a village lets twelve lanterns go. This year thirteen come back."),
    ("signal", "The Quiet Frequency", 2022, 118, 7.9, "PG-13", "Thriller,Science Fiction", 10, "A night operator at a mountain radio station answers a call from her own station, dated tomorrow."),
    ("floors", "Nine Floors Down", 2018, 91, 6.9, "R", "Thriller", 2, "A power cut, a stuck lift and a neighbour who knows too much."),
    ("winter", "Winter Keeps Its Word", 2020, 109, 7.4, "PG", "Drama", 5, "Two brothers who have not spoken in ten years are snowed in at the cabin they both want to sell."),
    ("canyon", "Red Canyon Line", 2017, 121, 7.3, "PG-13", "Western,Adventure", 4, "The night train carries mail, a judge and one passenger who is not on the list."),
    ("glass", "The Glass Pier", 2025, 106, 7.7, "PG-13", "Crime,Mystery", 9, "A diver finds a door under the old pier. It is locked from the inside."),
    ("under", "Understorey", 2022, 88, 8.0, "G", "Documentary", 7, "One year on one square kilometre of forest floor."),
    ("storm", "A Field Guide to Thunder", 2016, 99, 7.0, "PG", "Drama,Family", 1, "A retired weatherman teaches a boy who is afraid of storms how to read the sky."),
    ("copper", "Copper Moon", 2024, 134, 8.1, "PG-13", "Fantasy,Adventure", 8, "When the moon turns copper, the river runs backwards for one night. Isa has waited nine years for it."),
]
SHOWS = [
    ("nine", "Harbour Nine", 2004, 8.4, "TV-14", "Drama,Crime", 20, 1112, 44, "The night shift of a port that never closes: customs, crane drivers, smugglers and the people who love them. On air since 2004."),
    ("maps", "The Map Makers", 2021, 8.6, "TV-PG", "Adventure,Drama", 3, 26, 52, "Four surveyors draw the last empty part of the map. Someone has been there before them."),
    ("orrery", "Night Shift at the Orrery", 2023, 7.9, "TV-14", "Science Fiction,Mystery", 2, 18, 48, "A museum guard notices that the planets in the old machine no longer match the sky."),
    ("tin", "Tin Valley", 2019, 7.5, "TV-G", "Comedy,Family", 4, 40, 28, "Seven houses, one river, no secrets."),
]
NAMES = ["Low Water", "The Customs Man", "Container 4471", "Everybody Out", "A Berth for the Night", "Static", "The Long Crane", "Two Bells", "Ice on the Ropes",
         "What the Tide Left", "The Late Train In", "Nothing to Declare", "Fog, Then Voices", "The Second Manifest", "Slack Tide", "A Good Coat", "The Pilot's Daughter",
         "Double Shift", "Salt in the Lock", "Harbour Lights", "The Wrong Buoy", "Paid in Oranges", "Gate C", "One More Crate", "Morning, Finally"]
STORIES = ["A ship nobody ordered asks for a berth, and Mara signs for it.", "Tomas finds his own name on a list from 1998.", "The crane stops with a full load above the pier. Nobody will say who pressed the button.",
           "The strike is one hour old when the first boat arrives.", "Fog closes the port. Somebody uses it.", "A radio left on in an empty office starts to answer.",
           "Ines has one night to return what her brother took.", "The new inspector counts the containers twice and gets two numbers."]
CAST = [("Mirela Okonjo", "Ada Vance"), ("Teodor Aske", "Captain Rusk"), ("Junia Harrow", "Wren"), ("Caspian Dray", "The Passenger"), ("Liv Santorre", "Dr. Moll"), ("Oren Castellane", "Harbour Master"), ("Hale Brannock", "Old Pell"), ("Idris Fennimore", "Tobias")]

def user(id, at=0, played=False, left=None):
    return {"PlaybackPositionTicks": int(at * MIN), "Played": played, "Likes": id in liked, **({"UnplayedItemCount": left} if left is not None else {})}
def genres(g): return g.split(",") if "," in g or g in ("Thriller", "Drama", "Documentary") else g.split()

def film(f, at={"ferry": 47, "copper": 22}, seen=("storm", "floors", "winter")):
    id, name, year, mins, stars, rated, g, added, story = f
    return {"Id": id, "Name": name, "Type": "Movie", "ProductionYear": year, "RunTimeTicks": mins * MIN, "CommunityRating": stars, "OfficialRating": rated, "Genres": genres(g),
            "DateCreated": f"2026-{added:02}-01T00:00:00Z", "Overview": story, "ImageTags": {"Primary": "1"}, "BackdropImageTags": ["b"], "UserData": user(id, at.get(id, 0), id in seen)}
def show(s):
    id, name, year, stars, rated, g, _, n, _, story = s
    return {"Id": id, "Name": name, "Type": "Series", "ProductionYear": year, "CommunityRating": stars, "OfficialRating": rated, "Genres": genres(g), "DateCreated": f"2026-0{4+SHOWS.index(s)}-01T00:00:00Z",
            "Overview": story, "ImageTags": {"Primary": "1"}, "BackdropImageTags": ["b"], "UserData": user(id, left=sum(not e["UserData"]["Played"] for e in episodes(s)))}
SIZES = {}
def episodes(s):
    id, name, _, _, _, _, seasons, n, mins, _ = s
    if id in SIZES: return SIZES[id]
    out, each = [], -(-n // seasons)
    now = {"nine": (18, 5), "maps": (2, 4), "orrery": (1, 3), "tin": (1, 1)}[id]
    for i in range(n):
        se, e = i // each + 1, i % each + 1
        eid = f"e-{id}-{se}-{e}"
        out.append({"Id": eid, "Name": NAMES[(i * 7 + se) % len(NAMES)], "Type": "Episode", "SeriesId": id, "SeriesName": name, "SeasonId": f"s-{id}-{se}", "SeasonName": f"Season {se}",
                    "ParentIndexNumber": se, "IndexNumber": e, "RunTimeTicks": int((mins + i * 7 % 5 - 2) * MIN), "Overview": STORIES[(i * 3 + se) % len(STORIES)], "ImageTags": {"Primary": "1"},
                    "SeriesPrimaryImageTag": "1", "ParentBackdropItemId": id, "ParentBackdropImageTags": ["b"], "UserData": user(eid, 19 if (se, e) == now and id == "nine" else 0, (se, e) < now)})
    SIZES[id] = out
    return out
def season(s, n):
    sid = f"s-{s[0]}-{n}"
    return {"Id": sid, "Name": f"Season {n}", "Type": "Season", "SeriesId": s[0], "SeriesName": s[1], "IndexNumber": n, "ImageTags": {"Primary": "1"}, "ParentBackdropItemId": s[0], "ParentBackdropImageTags": ["b"], "UserData": user(sid)}
def next_of(s): return next(e for e in episodes(s) if not e["UserData"]["Played"])
def everything(): return [film(f) for f in FILMS] + [show(s) for s in SHOWS]
SETS = [("c-ferry", "Tales of the Coast", ["ferry", "glass"]), ("c-orbit", "Night Sky", ["orbit", "copper", "storm"])]
def box(c): return {"Id": c[0], "Name": c[1], "Type": "BoxSet", "Overview": "Films that belong together.", "ImageTags": {"Primary": "1"}, "UserData": user(c[0], left=len(c[2]))}
def by_id(id):
    if id.startswith("c-"): return box(next(c for c in SETS if c[0] == id))
    if re.fullmatch(r"p\d", id): return {"Id": id, "Name": CAST[int(id[1:])][0], "Type": "Person", "Overview": "Born in a harbour town and on stage since the age of nine. Known for quiet parts in loud films."}
    if id.startswith("e-"): return next(e for e in episodes(next(s for s in SHOWS if s[0] == id.split("-")[1])) if e["Id"] == id)
    if id.startswith("s-"): _, a, n = id.split("-"); return season(next(s for s in SHOWS if s[0] == a), int(n))
    return next((i for i in everything() if i["Id"] == id), None)
def full(i):
    i = dict(i)
    if i["Type"] in ("Movie", "Episode"): i["Trickplay"] = {i["Id"]: {"320": {"Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": i["RunTimeTicks"] // (10 * 10_000_000), "Interval": 10000}}}
    lang = lambda k, n, l, t, c: {"Type": k, "Index": n, "Language": l, "DisplayTitle": t, "Codec": c, "IsTextSubtitleStream": k == "Subtitle", "IsDefault": n in (1, 4), **({"Channels": 6 if n == 1 else 2, "SampleRate": 48000, "BitRate": 640_000 if n == 1 else 192_000} if k == "Audio" else {})}
    i["Chapters"] = [{"StartPositionTicks": n * MIN, "Name": w} for n, w in [(0, "The Lamp"), (14, "Ten Past Two"), (33, "The Passenger"), (58, "Low Water"), (81, "A Light Goes Out"), (101, "Morning")]]
    i["People"] = [{"Id": f"p{n}", "Name": a, "Role": r, "Type": "Actor", "PrimaryImageTag": "1"} for n, (a, r) in enumerate(CAST)]
    i["MediaSources"] = [{"Id": i["Id"], "Name": i["Name"].replace(" ", ".") + ".1080p", "Container": "mkv", "Size": 6_400_000_000, "Bitrate": 8_300_000, "MediaStreams": [{"Type": "Video", "Index": 0, "Codec": "hevc", "Profile": "Main 10", "BitDepth": 10, "Width": 1920, "Height": 1080, "VideoRange": "SDR", "RealFrameRate": 24.0, "BitRate": 7_600_000}, lang("Audio", 1, "eng", "English", "eac3"), lang("Audio", 2, "deu", "German", "aac"), lang("Audio", 3, "jpn", "Japanese", "aac"),
                          lang("Subtitle", 4, "eng", "English", "subrip"), lang("Subtitle", 5, "deu", "German", "subrip"), lang("Subtitle", 6, "spa", "Spanish", "subrip")]}]
    return i

SHEETS = {}
def sheet(n):
    """100 small pictures, ten seconds apart. LABELS=1 writes the time on each."""
    from PIL import Image, ImageDraw
    if n not in SHEETS:
        big = Image.new("RGB", (3200, 1800)); draw = ImageDraw.Draw(big)
        for k in range(100):
            i, x, y = n * 100 + k, k % 10 * 320, k // 10 * 180
            big.paste(Image.open(HERE / f"still-{i // 6 * 5 % 12}.jpg").resize((320, 180)), (x, y))
            if os.environ.get("LABELS"): draw.text((x + 12, y + 12), f"{i // 360}:{i // 6 % 60:02}:{i % 6 * 10:02}", fill="white", stroke_fill="black", stroke_width=3, font_size=44)
        out = io.BytesIO(); big.save(out, "JPEG", quality=85); SHEETS[n] = out.getvalue()
    return SHEETS[n]

# Smaller copies, made with ffmpeg in parts of six seconds, like Jellyfin does.
# SMALLER=no says no, like a server where this is switched off. SMALLER=slow
# loses the Spanish subtitles after three seconds.
PART = 6
def length():
    out = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(HERE / "film.mkv")], capture_output=True, text=True).stdout
    return float(out)
def part(n, wide, rate, sound):
    return subprocess.run(["ffmpeg", "-v", "error", "-ss", str(n * PART), "-t", str(PART), "-i", str(HERE / "film.mkv"), "-map", "0:v:0", "-map", f"0:{sound}?",
        "-vf", f"scale='min({wide},iw)':-2", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-b:v", str(rate - 128000), "-maxrate", str(rate), "-bufsize", str(rate),
        "-c:a", "aac", "-ac", "2", "-b:a", "128k", "-output_ts_offset", str(n * PART), "-muxdelay", "0", "-f", "mpegts", "-"], capture_output=True).stdout

class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def send(self, body, kind="application/json", code=200):
        if not isinstance(body, bytes): body = json.dumps(body).encode()
        self.send_response(code); self.send_header("Content-Type", kind); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def file(self, path):
        size = path.stat().st_size; m = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        a, b = (int(m[1]), int(m[2] or size - 1)) if m else (0, size - 1)
        self.send_response(206 if m else 200); self.send_header("Content-Type", "video/x-matroska"); self.send_header("Accept-Ranges", "bytes"); self.send_header("Content-Length", str(b - a + 1))
        if m: self.send_header("Content-Range", f"bytes {a}-{b}/{size}")
        self.end_headers()
        with path.open("rb") as f:
            f.seek(a); left = b - a + 1
            while left > 0 and (d := f.read(min(left, 1 << 18))): self.wfile.write(d); left -= len(d)
    def do_DELETE(self): self.do_GET()
    def do_POST(self): self.do_GET()
    def do_GET(self):
        try: self.answer()
        except (ConnectionError, OSError): pass
    def answer(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        u = urllib.parse.urlsplit(self.path); p, q = u.path, {k.lower(): v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        items = lambda l: self.send({"Items": l})
        me = {"Id": "u1", "Name": os.environ.get("PERSON", "Sam")}
        if m := re.match(r"/Items/([^/]+)/Images/(\w+)", p):
            id, kind = m[1], m[2]; key = id.split("-")[1] if "-" in id else id
            if id.startswith("p"): name = f"face-{id[1:]}"
            elif id.startswith("e-") and kind == "Primary": _, a, se, e = id.split("-"); name = f"still-{(int(se) * 5 + int(e)) % 12}"
            else: name = f"{key}-{'poster' if kind == 'Primary' else 'wide'}"
            return self.send((HERE / f"{name}.jpg").read_bytes(), "image/jpeg")
        if m := re.match(r"/Videos/[^/]+/Trickplay/320/(\d+)\.jpg", p): return self.send(sheet(int(m[1])), "image/jpeg")
        if p == "/Videos/ActiveEncodings": return self.send({})
        if m := re.match(r"/Videos/[^/]+/[^/]+/Subtitles/(\d+)/", p):
            print("subtitles", m[1], flush=True)
            if m[1] == "6" and os.environ.get("SMALLER") == "slow": time.sleep(3); return self.send({}, code=500)
            return self.send((HERE / ("deu.srt" if m[1] == "5" else "eng.srt")).read_bytes(), "text/plain")
        if m := re.match(r"/Items/([^/]+)/PlaybackInfo", p):
            b = json.loads(body); wide = b["DeviceProfile"]["CodecProfiles"][0]["Conditions"][0]["Value"]
            url = f"/videos/{m[1]}/master.m3u8?wide={wide}&rate={b['MaxStreamingBitrate']}&sound={b.get('AudioStreamIndex', 1)}"
            return self.send({"PlaySessionId": "demo", "MediaSources": [{"Id": m[1], **({} if os.environ.get("SMALLER") == "no" else {"TranscodingUrl": url})}]})
        if p.endswith("/master.m3u8"): return self.send(f"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH={q['rate']},RESOLUTION={q['wide']}x{int(q['wide']) * 9 // 16}\nmain.m3u8?{u.query}\n".encode(), "application/x-mpegURL")
        if p.endswith("/main.m3u8"):
            long = length(); n = int(-(-long // PART)); each = "".join(f"#EXTINF:{min(PART, long - i * PART):.3f},\nhls1/main/{i}.ts?{u.query}\n" for i in range(n))
            return self.send(f"#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{PART}\n#EXT-X-MEDIA-SEQUENCE:0\n{each}#EXT-X-ENDLIST\n".encode(), "application/x-mpegURL")
        if m := re.search(r"/hls1/main/(\d+)\.ts", p): return self.send(part(int(m[1]), int(q["wide"]), int(q["rate"]), int(q["sound"])), "video/mp2t")
        if p.startswith("/Videos/"): return self.file(HERE / "film.mkv")
        if p == "/System/Info/Public": return self.send({"ServerName": PLACE, "Version": "10.11.0", "Id": "demo " + PLACE, "StartupWizardCompleted": True})
        if p == "/QuickConnect/Enabled": return self.send(True)
        if p.startswith("/QuickConnect/"): return self.send({"Authenticated": p.endswith("Connect") and os.environ.get("CODE") != "wait", "Secret": "x", "Code": "482917"})
        if p.startswith("/Users/Authenticate"): return self.send({"AccessToken": "demo", "User": me})
        if p == "/Sessions":
            return self.send([{"Id": "s", "TranscodingInfo": {"VideoCodec": "h264", "AudioCodec": "aac", "Container": "ts", "IsVideoDirect": False, "IsAudioDirect": False, "Bitrate": 4_000_000, "Framerate": 212.0,
                               "CompletionPercentage": 38.0, "Width": 1280, "Height": 720, "AudioChannels": 2, "HardwareAccelerationType": "nvenc", "TranscodeReasons": ["ContainerBitrateExceedsLimit"]}}])
        if p == "/Users/Me": return self.send(me)
        if p.startswith("/DisplayPreferences/"):
            if body: wishes[p] = json.loads(body)
            return self.send(wishes.get(p, {"CustomPrefs": {}}))
        if p == "/UserItems/Resume": return items([by_id("ferry"), next_of(SHOWS[0]), by_id("copper")])
        if p == "/Shows/NextUp":
            if "seriesid" in q: return items([next_of(s) for s in SHOWS if s[0] == q["seriesid"]])
            return items([next_of(s) for s in SHOWS[1:3]])
        if p == "/Items/Latest":
            if "Episode" in q["includeitemtypes"]: return self.send([show(s) for s in SHOWS])
            return self.send(sorted(map(film, FILMS), key=lambda f: f["DateCreated"], reverse=True))
        if m := re.match(r"/Shows/(\w+)/(\w+)", p):
            s = next(s for s in SHOWS if s[0] == m[1])
            return items(episodes(s) if m[2] == "Episodes" else [season(s, n + 1) for n in range(s[6])])
        if m := re.match(r"/(?:UserItems|UserPlayedItems)/([^/]+)", p):
            if p.endswith("/Rating"): (liked.add if q.get("likes") == "true" else liked.discard)(m[1])
            return self.send({})
        if p == "/Items":
            if q.get("includeitemtypes") == "BoxSet": return items([] if os.environ.get("SETS") == "none" else [box(c) for c in SETS])
            if any(s[0] == q.get("parentid") for s in SHOWS): return items([full(e) for e in episodes(next(s for s in SHOWS if s[0] == q["parentid"]))[-12:]])
            if q.get("parentid", "").startswith("c-"): return items([by_id(i) for i in next(c for c in SETS if c[0] == q["parentid"])[2]])
            if "personids" in q: return items(episodes(SHOWS[3])[:3] if q["includeitemtypes"] == "Episode" else sorted(map(film, FILMS[int(q["personids"][1:])::2]), key=lambda f: -f["ProductionYear"]))
            if q.get("filters") == "Likes": return items([by_id(i) for i in sorted(liked)])
            if q.get("sortby", "").startswith("CommunityRating"): return items(sorted(everything(), key=lambda i: -(i.get("CommunityRating") or 0)))
            if "searchterm" in q:
                w = q["searchterm"].lower(); return items([i for i in everything() + [e for s in SHOWS[1:] for e in episodes(s)] if w in i["Name"].lower()][:60])
            return items(sorted((i for i in everything() if i["Type"] in q["includeitemtypes"]), key=lambda i: re.sub("^(the|a) ", "", i["Name"].lower())))
        if m := re.match(r"/Items/([^/]+)/Similar", p): return items([film(f) for f in FILMS if f[0] != m[1]][3:11])
        if m := re.match(r"/Items/([^/]+)$", p): i = by_id(m[1]); return self.send(full(i) if i["Type"] in ("Movie", "Series", "Episode") else i)
        if p.startswith("/Sessions/Playing"): print(p, body.decode(), flush=True)
        if p.startswith("/MediaSegments/"):
            # INTRO=9: every episode has one, from second 9 to second 60, after a recap. INTRO=fail: the answer is an error.
            if os.environ.get("INTRO") == "fail": return self.send_error(500)
            return items([{"Type": "Recap", "StartTicks": 0, "EndTicks": int(os.environ["INTRO"]) * 10_000_000}, {"Type": "Intro", "StartTicks": int(os.environ["INTRO"]) * 10_000_000, "EndTicks": 600_000_000}] if os.environ.get("INTRO") and "/e-" in p else [])
        if p == "/releases/latest": return self.send({"tag_name": os.environ.get("RELEASE", "v0.1.0")})
        self.send({})

threading.stack_size(1 << 20)
ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
