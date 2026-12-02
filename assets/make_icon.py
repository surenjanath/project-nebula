# Draws the Project Nebula app icon (1024 px): coloured gas clouds, linked stars and one bright star.
import numpy as np, math, random
from PIL import Image, ImageDraw, ImageFilter
S = 1024; rng = np.random.default_rng(7); random.seed(7)
y, x = np.mgrid[0:S, 0:S] / S
def noise(oct=6, seed=0):
    r = np.random.default_rng(seed); out = np.zeros((S, S))
    for o in range(oct):
        n = 4 * 2**o; g = r.random((n + 1, n + 1))
        im = Image.fromarray((g * 255).astype(np.uint8)).resize((S, S), Image.BICUBIC)
        out += np.asarray(im, float) / 255 / 2**o
    return out / out.max()
img = np.zeros((S, S, 3)); img[:] = [0.012, 0.012, 0.05]
for (cx, cy, rad, col, sd) in [(.42, .45, .34, (0.20, .80, .85), 1), (.62, .58, .30, (1, .35, .45), 2), (.5, .38, .22, (1, .75, .35), 3),
                               (.35, .66, .22, (.55, .40, 1), 4), (.68, .34, .18, (.3, .5, 1), 5)]:
    d = np.sqrt((x - cx)**2 + (y - cy)**2) / rad; n = noise(6, sd)
    a = np.clip(1 - d, 0, 1)**1.4 * np.clip(n * 1.6 - .45, 0, 1)**1.3
    img += a[..., None] * np.array(col) * 1.7
dust = noise(6, 9); d = np.sqrt((x - .52)**2 + (y - .52)**2)
img *= (1 - .55 * np.clip(dust * 1.8 - 1.0, 0, 1) * (d < .45))[..., None]
im = Image.fromarray((np.clip(img, 0, 1)**.85 * 255).astype(np.uint8))
dr = ImageDraw.Draw(im, "RGBA")
pts = [(random.gauss(.5, .17) * S, random.gauss(.5, .17) * S) for _ in range(26)]
for i, p in enumerate(pts):
    for q in sorted(pts, key=lambda q: (q[0]-p[0])**2 + (q[1]-p[1])**2)[1:3]:
        dr.line([p, q], fill=(200, 215, 255, 45), width=2)
for _ in range(900):
    px, py = random.random() * S, random.random() * S; r = random.choice([1, 1, 1.5, 2]); c = random.randint(170, 255)
    dr.ellipse([px - r, py - r, px + r, py + r], fill=(c, c, 255, random.randint(90, 230)))
for p in pts:
    r = random.uniform(4, 9); dr.ellipse([p[0] - r, p[1] - r, p[0] + r, p[1] + r], fill=(255, 250, 240, 255))
glow = Image.new("RGBA", (S, S)); gd = ImageDraw.Draw(glow)
cx, cy = .53 * S, .47 * S
for r, a in [(170, 30), (110, 55), (60, 120), (30, 220)]: gd.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(255, 236, 205, a))
glow = glow.filter(ImageFilter.GaussianBlur(30)); im = Image.alpha_composite(im.convert("RGBA"), glow)
spk = Image.new("RGBA", (S, S)); sp = ImageDraw.Draw(spk)
for L, w, dirs in [(300, 7, [(1, 0), (0, 1)]), (150, 4, [(.707, .707), (.707, -.707)])]:
    for (dx, dy) in dirs:
        for k in range(24):
            f = k / 24; sp.line([(cx - dx*L*(1-f)**1.5, cy - dy*L*(1-f)**1.5), (cx + dx*L*(1-f)**1.5, cy + dy*L*(1-f)**1.5)], fill=(255, 240, 220, 11), width=max(1, int(w*(1-f))+1))
spk = spk.filter(ImageFilter.GaussianBlur(2.2)); im = Image.alpha_composite(im, spk)
ImageDraw.Draw(im, "RGBA").ellipse([cx - 16, cy - 16, cx + 16, cy + 16], fill=(255, 255, 255, 255))
im = im.filter(ImageFilter.GaussianBlur(.6))
# macOS rounded square (824 px body on a 1024 canvas)
B = 824; body = im.resize((B, B), Image.LANCZOS); mask = Image.new("L", (B, B), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, B - 1, B - 1], radius=185, fill=255)
out = Image.new("RGBA", (S, S), (0, 0, 0, 0)); sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
ImageDraw.Draw(sh).rounded_rectangle([100, 112, 100 + B, 112 + B], radius=185, fill=(0, 0, 0, 120))
out = Image.alpha_composite(out, sh.filter(ImageFilter.GaussianBlur(16)))
out.paste(body, (100, 100), mask)
ImageDraw.Draw(out).rounded_rectangle([100, 100, 100 + B - 1, 100 + B - 1], radius=185, outline=(150, 160, 255, 60), width=3)
out.save("assets/icon-1024.png")
