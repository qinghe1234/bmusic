from PIL import Image, ImageDraw, ImageFilter
import math, os, sys

S = 1024
root = os.path.abspath(os.path.join(os.path.dirname(__file__), '..'))

# ---------- base gradient, clipped to rounded square ----------
mask = Image.new('L', (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle((26, 26, S-27, S-27), radius=224, fill=255)

bg = Image.new('RGBA', (S, S), (0, 0, 0, 0))
px = bg.load()
for y in range(S):
    fy = y / (S - 1)
    for x in range(S):
        fx = x / (S - 1)
        t = min(1.0, max(0.0, 0.38 * fx + 0.62 * fy))
        # deep violet -> near black
        r = int(31 + (12 - 31) * t)
        g = int(20 + (8 - 20) * t)
        b = int(63 + (28 - 63) * t)
        # diagonal purple light
        glow = max(0.0, 1.0 - math.hypot(fx - 0.80, fy - 0.18) / 0.62)
        glow = glow ** 2.1
        r = min(255, int(r + 95 * glow))
        g = min(255, int(g + 52 * glow))
        b = min(255, int(b + 148 * glow))
        # lower warm hint
        warm = max(0.0, 1.0 - math.hypot(fx - 0.18, fy - 0.95) / 0.55) ** 2.4
        r = min(255, int(r + 58 * warm))
        g = min(255, int(g + 22 * warm))
        b = min(255, int(b + 72 * warm))
        px[x, y] = (r, g, b, 255)

# ---------- vinyl / soundwaves decoration ----------
deco = Image.new('RGBA', (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(deco)
cx, cy = 795, 705
for i, rad in enumerate(range(120, 660, 62)):
    alpha = max(8, 48 - i * 5)
    d.ellipse((cx-rad, cy-rad, cx+rad, cy+rad), outline=(196, 176, 255, alpha), width=3)
# grooves highlight arc
d.arc((cx-400, cy-400, cx+400, cy+400), 195, 305, fill=(223, 210, 255, 70), width=4)
deco = deco.filter(ImageFilter.GaussianBlur(0.8))
bg = Image.alpha_composite(bg, deco)

# clip decoration to rounded square
base = Image.new('RGBA', (S, S), (0, 0, 0, 0))
base.paste(bg, (0, 0), mask)

# ---------- equalizer mark (5 rounded bars) ----------
bars = [(298, 395, 468), (420, 320, 690), (542, 238, 788), (664, 352, 650), (786, 398, 585)]
bar_w = 72
glow = Image.new('RGBA', (S, S), (0, 0, 0, 0))
gd = ImageDraw.Draw(glow)
for x, y0, y1 in bars:
    gd.rounded_rectangle((x-12, y0-12, x+bar_w+12, y1+12), radius=48, fill=(166, 136, 255, 170))
glow = glow.filter(ImageFilter.GaussianBlur(26))
base = Image.alpha_composite(base, glow)

mark = Image.new('RGBA', (S, S), (0, 0, 0, 0))
md = ImageDraw.Draw(mark)
for x, y0, y1 in bars:
    # vertical gradient per bar
    h = y1 - y0
    for yy in range(h + 1):
        t = yy / max(1, h)
        r = int(240 + (196 - 240) * t)
        g = int(228 + (168 - 228) * t)
        b = int(255 + (250 - 255) * t)
        md.line((x, y0 + yy, x + bar_w, y0 + yy), fill=(r, g, b, 255))
    # rounded caps
    rr = bar_w / 2
    md.ellipse((x, y0, x+bar_w, y0+bar_w), fill=(242, 232, 255, 255))
    md.ellipse((x, y1-bar_w, x+bar_w, y1), fill=(198, 170, 252, 255))
mark = mark.filter(ImageFilter.GaussianBlur(0.45))
base = Image.alpha_composite(base, mark)

# thin glass border
border = Image.new('RGBA', (S, S), (0, 0, 0, 0))
bd = ImageDraw.Draw(border)
bd.rounded_rectangle((26, 26, S-27, S-27), radius=224, outline=(222, 208, 255, 95), width=5)
base = Image.alpha_composite(base, border)

# subtle inner highlight at top
hl = Image.new('RGBA', (S, S), (0, 0, 0, 0))
hd = ImageDraw.Draw(hl)
hd.rounded_rectangle((40, 40, S-41, 400), radius=210, fill=(255, 255, 255, 0))
hl = hl.filter(ImageFilter.GaussianBlur(1))
base = Image.alpha_composite(base, hl)

for name, size in [('ICON_256.PNG', 256), ('ICON.PNG', 64)]:
    out = base.resize((size, size), Image.Resampling.LANCZOS)
    out.save(os.path.join(root, name), 'PNG', optimize=True)

os.makedirs(os.path.join(root, 'app/ui/images'), exist_ok=True)
for name, size in [('icon_256.png', 256), ('icon_64.png', 64)]:
    out = base.resize((size, size), Image.Resampling.LANCZOS)
    out.save(os.path.join(root, 'app/ui/images', name), 'PNG', optimize=True)

# optional preview
base.resize((512, 512), Image.Resampling.LANCZOS).save('/tmp/bmusic-fnos-icon-preview.png')
print('icons written to', root)
