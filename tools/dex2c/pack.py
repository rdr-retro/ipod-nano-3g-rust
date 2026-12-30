#!/usr/bin/env python3
"""Packs the resources of an app decompiled with jadx for android.c.

usage: pack.py JADX_DIR IMAGE_TABLE.java R.java FONT.ttf OUT.pak [sizes...]
Pictures are halved. Sounds become 22050 Hz mono: long ones MP3, short ones mu-law.
"""
import os, re, struct, subprocess, sys
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from PIL import Image, ImageDraw, ImageFont
src, table, rjava, font, out = sys.argv[1:6]
sizes = [int(x) for x in sys.argv[6:]] or list(range(8, 24))
res = src + "/resources/res/"
R, cur = {}, None
for l in open(rjava):
    m = re.search(r"class (\w+) \{", l)
    if m: cur = m[1]
    m = re.search(r"int (\w+) = (0x[0-9a-f]+|\d+);", l)
    if m: R[cur, m[1]] = int(m[2], 0)
blob = bytearray(b"\0" * 64)
def add(b, align=4):
    while len(blob) % align: blob.append(0)
    o = len(blob); blob.extend(b); return o
sections = []

# Arrays of numbers
arrays = {}
rows = []
for a in ET.parse(res + "values/arrays.xml").getroot():
    v = [{"true": 1, "false": 0}.get(i.text) if i.text in ("true", "false") else int(i.text, 0) for i in a]
    arrays[a.get("name")] = v
    if ("array", a.get("name")) in R: rows.append((R["array", a.get("name")], add(struct.pack("<%di" % len(v), *v)), len(v)))
sections.append(b"".join(struct.pack("<3I", *r) for r in sorted(rows)))

# Pictures: the variant that the game picks for a 4:3 landscape screen (set 4)
names = {v: k[1] for k, v in R.items() if k[0] == "drawable"}
rows, total = {}, 0
files = {}
for d in ("drawable-es-nodpi-v4", "drawable-nodpi-v4"):
    for f in os.listdir(res + d): files.setdefault(f.split(".")[0], res + d + "/" + f)
BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
for d, a in re.findall(r"R\.drawable\.(\w+)\), Integer\.valueOf\(R\.array\.(\w+)\)", open(table).read()):
    info = arrays[a]; i = R["drawable", d] + info[2 + 3 * 4]
    if i in rows: continue
    name = names[i]
    alias = name
    while alias not in files:  # an entry that points to another one
        t = open(res + "values-nodpi-v4/drawables.xml").read()
        m = re.search(r'name="%s"[^>]*>@drawable/(\w+)' % alias, t)
        if not m: break
        alias = m[1]
    if alias not in files: print("missing", name); continue
    im = Image.open(files[alias]).convert("RGBA"); w, h = im.size
    nw, nh = max(1, int(w * .5 + .5)), max(1, int(h * .5 + .5))
    if info[0] == 0: im.putalpha(255)
    small = im.convert("RGBa").resize((nw, nh), Image.BOX).convert("RGBA")
    px = small.load(); dither = nw >= 150 and info[0] == 0
    p, al = bytearray(), bytearray()
    for y in range(nh):
        for x in range(nw):
            r, g, b, q = px[x, y]
            if dither:
                t = BAYER[(y & 3) * 4 + (x & 3)]; r = min(255, r + t // 2); g = min(255, g + t // 4); b = min(255, b + t // 2)
            p += struct.pack("<H", r >> 3 << 11 | g >> 2 << 5 | b >> 3); al.append(q)
    has = min(al) < 255
    rows[i] = (nw, nh, add(p), add(al) if has else 0); total += len(p) + (len(al) if has else 0)
sections.append(b"".join(struct.pack("<IHHII", i, *rows[i]) for i in sorted(rows)))
print("pictures", len(rows), total)

# Texts in every language
def unescape(t):
    t = re.sub(r"\s*\n\s*", " ", t or "").strip()
    if t[:1] == '"' and t[-1:] == '"': t = t[1:-1]
    t = re.sub(r"\\u([0-9a-fA-F]{4})", lambda m: chr(int(m[1], 16)), t)
    return t.replace("\\n", "\n").replace("\\'", "'").replace('\\"', '"').replace("\\@", "@").replace("\\?", "?").replace("\\t", "\t").replace("\\\\", "\\")
rows, used = [], set()
base = {}
for lang, d in (("en", "values"), ("es", "values-es"), ("fr", "values-fr"), ("de", "values-de"), ("it", "values-it"), ("pt", "values-pt")):
    t = {s.get("name"): unescape("".join(s.itertext())) for s in ET.parse(res + d + "/strings.xml").getroot() if s.tag == "string"}
    if lang == "en": base = t
    for n, i in sorted((k[1], v) for k, v in R.items() if k[0] == "string"):
        s = t.get(n, base.get(n, "")); used |= set(s); u = s.encode("utf-16-le")
        rows.append((lang.encode().ljust(4, b"\0"), i, add(struct.pack("<H", len(u) // 2) + u)))
sections.append(b"".join(struct.pack("<4sII", *r) for r in sorted(rows)))

# Letters
chars = sorted(used | set(map(chr, range(32, 127))) | set("áéíóúüñÁÉÍÓÚÜÑ¡¿çãõâêôàèìòùäöß€·…")- {"\n", "\t"})
co = add(b"".join(struct.pack("<H", ord(c)) for c in chars)); rows = []
for size in sizes:
    f = ImageFont.truetype(font, size)
    for italic in (0, 1):
        glyphs = []
        for c in chars:
            adv = f.getlength(c); W, H = int(adv) + size + 8, 2 * size + 8
            im = Image.new("L", (W, H)); ImageDraw.Draw(im).text((size // 2 + 2, int(1.3 * size) + 2), c, font=f, fill=255, anchor="ls")
            if italic: im = im.transform(im.size, Image.AFFINE, (1, .22, -.22 * (int(1.3 * size) + 2), 0, 1, 0), Image.BILINEAR)
            box = im.getbbox() or (0, 0, 0, 0); g = im.crop(box)
            glyphs.append(struct.pack("<IhbbBB2x", add(g.tobytes(), 1) if box[2] else 0, round(adv * 64), max(-128, box[0] - (size // 2 + 2)), box[1] - (int(1.3 * size) + 2), box[2] - box[0], box[3] - box[1]))
        rows.append(struct.pack("<BBHII", size, italic, len(chars), co, add(b"".join(glyphs))))
sections.append(b"".join(rows))

# Sounds
raw = res + "raw/"
def sound(f):
    p = raw + f; ms = float(subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", p]))
    long_ = ms > 3 and os.path.getsize(p) > 30000
    fmt = ["-c:a", "libmp3lame", "-b:a", "48k", "-write_xing", "0", "-id3v2_version", "0", "-f", "mp3"] if long_ else ["-c:a", "pcm_mulaw", "-f", "mulaw"]
    return R["raw", f.split(".")[0]], int(long_), subprocess.check_output(["ffmpeg", "-v", "error", "-i", p, "-ac", "1", "-ar", "22050", *fmt, "-"])
with ThreadPoolExecutor(4) as ex: snd = sorted(ex.map(sound, os.listdir(raw)))
sections.append(b"".join(struct.pack("<IIII", i, k, add(b + b"\0" * 8), len(b)) for i, k, b in snd))
print("sounds", len(snd), sum(len(b) for _, _, b in snd))

head = struct.pack("<4s", b"PAK1")
rowsize = (12, 16, 12, 12, 16)
for s, n in zip(sections, rowsize): head += struct.pack("<II", add(s), len(s) // n)
blob[:len(head)] = head
open(out, "wb").write(blob)
print("total", len(blob))
