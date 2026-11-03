"""Draw the setup wizard's bitmaps (the PI Desktop installer look, shared by UbotCAD and UbotBIM).

    python packaging/windows/installer/art.py cad <logo.png> [out-dir]
    python packaging/windows/installer/art.py bim <logo.png> [out-dir]

<logo.png> is the approved product logo (UbotCAD: the transparent "tach nen" master; UbotBIM:
assets/app-icon/bimcraft-1024.png). The outputs are committed next to this script, so packaging
never needs Python or Pillow; rerun it only when the logo or the look changes.

Windows Installer stretches a bitmap to its control, and a dialog unit is 4/3 px at 100% scaling,
so each bitmap is drawn at exactly its control's size at 100% (ubot-ui.wxi gives the sizes):
  panel.bmp  420x270 DU  the dialog background: the brand panel on the left, white on the right
  check.bmp   12x12 DU   a feature bullet
  done.bmp    30x30 DU   success
  warn.bmp    30x30 DU   failure or cancel
  warn.ico               the error dialog's icon
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

SS = 4  # supersampling: draw at 4x, then downsample, for smooth edges
FONTS = Path("C:/Windows/Fonts")

PRODUCTS = {
    "cad": {"word": ("Ubot", "CAD"), "ink": (3, 37, 74), "accent": (213, 35, 40),
            "top": (255, 255, 255), "bottom": (236, 242, 249), "art": "plan"},
    "bim": {"word": ("Ubot", "BIM"), "ink": (1, 29, 76), "accent": (14, 107, 234),
            "top": (255, 255, 255), "bottom": (230, 240, 253), "art": "building"},
}

W, H = 560, 360          # 420x270 DU
PANEL = 220              # 165 DU
LOGO_X, LOGO_Y, LOGO = 27, 34, 64
WORD_Y, WORD_SIZE = 106, 31


def px(v):
    return int(round(v * SS))


def font(name, size):
    return ImageFont.truetype(str(FONTS / name), px(size))


def mix(a, b, t):
    return tuple(int(round(a[i] + (b[i] - a[i]) * t)) for i in range(3))


def plan(d, p):
    """A floor plan in drafting lines, with a red dimension line: UbotCAD's drawing board."""
    ink = mix(p["bottom"], p["ink"], 0.22)
    red = mix(p["bottom"], p["accent"], 0.55)
    x0, y0, x1, y1 = 28, 232, 196, 334
    lw = px(1.4)
    d.rectangle([px(x0), px(y0), px(x1), px(y1)], outline=ink, width=px(2.2))
    d.line([px(98), px(y0), px(98), px(286)], fill=ink, width=lw)
    d.line([px(98), px(304), px(98), px(y1)], fill=ink, width=lw)
    d.line([px(98), px(270), px(x1), px(270)], fill=ink, width=lw)
    d.line([px(x0), px(296), px(70), px(296)], fill=ink, width=lw)
    # door swings
    d.arc([px(98 - 18), px(286 - 18), px(98 + 18), px(286 + 18)], 270, 360, fill=ink, width=lw)
    d.arc([px(70 - 26), px(296 - 26), px(70 + 26), px(296 + 26)], 180, 270, fill=ink, width=lw)
    # windows
    for wx in (128, 160):
        d.rectangle([px(wx), px(y0 - 2), px(wx + 22), px(y0 + 2)], fill=p["bottom"], outline=ink, width=px(1))
    # dimension line under the plan
    dy = 346
    d.line([px(x0), px(dy), px(x1), px(dy)], fill=red, width=lw)
    for x in (x0, 98, x1):
        d.line([px(x), px(dy - 5), px(x), px(dy + 5)], fill=red, width=lw)
        d.line([px(x - 3), px(dy + 3), px(x + 3), px(dy - 3)], fill=red, width=lw)


def building(d, p):
    """An isometric building in wire lines with light faces: UbotBIM's model."""
    ink = mix(p["bottom"], p["ink"], 0.28)
    blue = mix(p["bottom"], p["accent"], 0.5)
    left = mix(p["bottom"], p["accent"], 0.10)
    right = mix(p["bottom"], p["accent"], 0.18)
    top = mix(p["bottom"], (255, 255, 255), 0.6)

    def box(cx, cy, w, dpt, h, floors):
        # cx, cy: the front-bottom corner; w goes right-up, dpt goes left-up (30 degrees)
        k = 0.5
        a = (cx, cy)
        b = (cx + w, cy - w * k)
        c = (cx - dpt, cy - dpt * k)
        e = (cx + w - dpt, cy - w * k - dpt * k)
        up = lambda q: (q[0], q[1] - h)
        pts = lambda *qs: [(px(x), px(y)) for x, y in qs]
        d.polygon(pts(a, b, up(b), up(a)), fill=right, outline=ink, width=px(1.2))
        d.polygon(pts(a, c, up(c), up(a)), fill=left, outline=ink, width=px(1.2))
        d.polygon(pts(up(a), up(b), up(e), up(c)), fill=top, outline=ink, width=px(1.2))
        for f in range(1, floors):
            y = h * f / floors
            d.line(pts((a[0], a[1] - y), (b[0], b[1] - y)), fill=ink, width=px(0.9))
            d.line(pts((a[0], a[1] - y), (c[0], c[1] - y)), fill=ink, width=px(0.9))

    box(70, 344, 70, 40, 56, 4)
    box(140, 309, 46, 34, 84, 6)
    # a grid axis in the accent colour
    d.line([(px(22), px(352)), (px(204), px(352))], fill=blue, width=px(1.4))
    d.ellipse([px(18), px(348), px(26), px(356)], outline=blue, width=px(1.4))


def panel(p, logo_path, out):
    img = Image.new("RGB", (px(W), px(H)), (255, 255, 255))
    d = ImageDraw.Draw(img)
    for y in range(px(H)):
        d.line([(0, y), (px(PANEL), y)], fill=mix(p["top"], p["bottom"], y / px(H)))
    # faint drafting grid over the lower part of the panel, fading in from the top
    for gy in range(192, H, 12):
        d.line([(0, px(gy)), (px(PANEL), px(gy))], fill=mix(p["bottom"], p["ink"], 0.05 * (gy - 180) / (H - 180)), width=px(0.6))
    for gx in range(0, PANEL, 12):
        for gy in range(180, H, 4):
            d.line([(px(gx), px(gy)), (px(gx), px(gy + 4))], fill=mix(p["bottom"], p["ink"], 0.05 * (gy - 180) / (H - 180)), width=px(0.6))
    {"plan": plan, "building": building}[p["art"]](d, p)
    d.rectangle([px(PANEL), 0, px(W), px(H)], fill=(255, 255, 255))
    d.line([(px(PANEL) - 1, 0), (px(PANEL) - 1, px(H))], fill=(226, 231, 238), width=px(1))

    logo = Image.open(logo_path).convert("RGBA")
    bbox = logo.getchannel("A").point(lambda v: 255 if v > 24 else 0).getbbox()
    logo = logo.crop(bbox)
    s = px(LOGO) / max(logo.size)
    logo = logo.resize((max(1, round(logo.width * s)), max(1, round(logo.height * s))), Image.LANCZOS)
    img.paste(logo, (px(LOGO_X), px(LOGO_Y) + (px(LOGO) - logo.height) // 2), logo)

    f = font("segoeuib.ttf", WORD_SIZE)
    a, b = p["word"]
    x, y = px(LOGO_X) - px(1.5), px(WORD_Y)
    d.text((x, y), a, font=f, fill=p["ink"])
    d.text((x + d.textlength(a, font=f), y), b, font=f, fill=p["accent"])

    img.resize((W, H), Image.LANCZOS).save(out / "panel.bmp")


def badge(size_du, colour, mark, out_name, out, ring=False):
    n = round(size_du * 4 / 3)
    img = Image.new("RGB", (px(n), px(n)), (255, 255, 255))
    d = ImageDraw.Draw(img)
    m = px(0.5)
    if ring:
        d.ellipse([m, m, px(n) - m, px(n) - m], outline=colour, width=px(n * 0.09))
        fg = colour
    else:
        d.ellipse([m, m, px(n) - m, px(n) - m], fill=colour)
        fg = (255, 255, 255)
    w = px(n * (0.11 if ring else 0.1))
    if mark == "check":
        pts = [(0.28, 0.52), (0.44, 0.67), (0.73, 0.36)]
        d.line([(px(n * a), px(n * b)) for a, b in pts], fill=fg, width=w, joint="curve")
    else:  # "!"
        d.line([(px(n / 2), px(n * 0.26)), (px(n / 2), px(n * 0.6))], fill=fg, width=w)
        r = w * 0.65
        d.ellipse([px(n / 2) - r, px(n * 0.73) - r, px(n / 2) + r, px(n * 0.73) + r], fill=fg)
    img = img.resize((n, n), Image.LANCZOS)
    img.save(out / out_name)
    return img


def warn_icon(out):
    frames = []
    for n in (16, 24, 32, 48):
        img = Image.new("RGBA", (px(n), px(n)), (0, 0, 0, 0))
        d = ImageDraw.Draw(img)
        d.ellipse([0, 0, px(n) - 1, px(n) - 1], fill=(217, 119, 6, 255))
        w = px(n * 0.12)
        d.line([(px(n / 2), px(n * 0.24)), (px(n / 2), px(n * 0.6))], fill="white", width=w)
        r = w * 0.65
        d.ellipse([px(n / 2) - r, px(n * 0.74) - r, px(n / 2) + r, px(n * 0.74) + r], fill="white")
        frames.append(img.resize((n, n), Image.LANCZOS))
    frames[-1].save(out / "warn.ico", sizes=[f.size for f in frames], append_images=frames[:-1])


def main():
    product, logo = sys.argv[1], sys.argv[2]
    out = Path(sys.argv[3]) if len(sys.argv) > 3 else Path(__file__).parent
    out.mkdir(parents=True, exist_ok=True)
    p = PRODUCTS[product]
    panel(p, logo, out)
    badge(12, p["accent"], "check", "check.bmp", out, ring=True)
    badge(30, (22, 163, 74), "check", "done.bmp", out)
    badge(30, (217, 119, 6), "!", "warn.bmp", out)
    warn_icon(out)
    print(f"installer art written to {out}")


if __name__ == "__main__":
    main()
