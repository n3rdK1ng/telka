# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools==4.63.0", "pillow==12.2.0", "resvg-py==0.2.3"]
# ///
"""Draws every logo and icon file from the mark below: uv run scripts/brand.py

The mark is a lowercase t that holds a 4:3 screen, on a grid of 16 by 14: strokes of 3, gaps of 2.
ui/chrome.slint, src/remote/web/index.html and android/res/drawable/icon_mark.xml hold copies of MARK.
"""
import io
from pathlib import Path

import resvg_py
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
WEB = ROOT / "src/remote/web"
BRAND = ROOT / "docs/brand"

MARK = "M3 0h3v11h10v3H3V6H0V3h3zM8 3h8v6H8z"
# The same with whole pixels at 32 px, where the grid does not fit.
MARK_32 = "M8 6h4v16h15v4H8v-12H4v-4h4zM15 10h12v9H15z"

BLACK, WHITE = "#0a0a0a", "#fafafa"

# The crossbar of the mark continues the x-height of the word, and both stand on one baseline.
X_HEIGHT = 534
EM = 1000 * 11 / X_HEIGHT
TRACKING = -0.02
WORD_X = 21


def word():
    """The outlines of "telka" in Geist 600, in the mark's units, and where they end."""
    font = instancer.instantiateVariableFont(TTFont(ROOT / "ui/fonts/Geist.ttf"), {"wght": 600})
    glyphs, scale = font.getGlyphSet(), EM / 1000
    pen, x = SVGPathPen(glyphs, ntos=lambda n: f"{n:.2f}".rstrip("0").rstrip(".")), float(WORD_X)
    for letter in "telka":
        glyphs[letter].draw(TransformPen(pen, (scale, 0, 0, -scale, x, 14)))
        x += glyphs[letter].width * scale + TRACKING * EM
    return pen.getCommands(), x


WORD, LOCKUP_WIDTH = word()
LOCKUP = MARK + WORD


def svg(width, height, body, view=None):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="{view or f"0 0 {width} {height}"}">{body}</svg>\n'
    )


def render(source):
    return Image.open(io.BytesIO(bytes(resvg_py.svg_to_bytes(svg_string=source))))


def drawn(path, fill, x, y, unit):
    return f'<path fill="{fill}" transform="translate({x:g} {y:g}) scale({unit:g})" d="{path}"/>'


def centred(size, unit, fill=WHITE):
    # Half a unit up and to the left, because the screen and the foot weigh more.
    return drawn(MARK, fill, size / 2 - 8.5 * unit, size / 2 - 7.5 * unit, unit)


def icon(size, unit, radius=0):
    tile = f'<rect width="{size}" height="{size}" rx="{radius:g}" fill="{BLACK}"/>'
    return svg(size, size, tile + centred(size, unit))


def png(source, path, alpha=False):
    # Everything is gray, so one channel is enough.
    render(source).convert("LA" if alpha else "L").save(path, optimize=True)


def web():
    style = f"<style>path{{fill:{BLACK}}}@media(prefers-color-scheme:dark){{path{{fill:{WHITE}}}}}</style>"
    (WEB / "favicon.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -1 16 16">{style}<path d="{MARK}"/></svg>\n'
    )
    # A tile, because this one cannot follow the colour scheme.
    small = svg(32, 32, f'<rect width="32" height="32" rx="6" fill="{BLACK}"/>' + drawn(MARK_32, WHITE, 0, 0, 1))
    render(small).save(WEB / "favicon.ico", sizes=[(32, 32)])
    png(icon(180, 6), WEB / "apple-touch-icon.png")
    for size, unit in [(192, 7), (512, 18)]:
        png(icon(size, unit, size * 0.22), WEB / f"icon-{size}.png", alpha=True)
    # Launchers may cut these to the circle with 80% of the width.
    for size, unit in [(192, 5), (512, 14)]:
        png(icon(size, unit), WEB / f"icon-maskable-{size}.png")


def banner():
    unit = 3
    left = (320 - LOCKUP_WIDTH * unit) / 2
    body = f'<rect width="320" height="180" fill="{BLACK}"/>' + drawn(LOCKUP, WHITE, round(left), 69, unit)
    png(svg(320, 180, body), ROOT / "android/res/drawable-xhdpi/banner.png")


def brand():
    width = round(LOCKUP_WIDTH + 0.5)
    (BRAND / "mark.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 14"><path d="{MARK}"/></svg>\n'
    )
    for name, fill in [("light", BLACK), ("dark", WHITE)]:
        (BRAND / f"logo-{name}.svg").write_text(
            svg(width * 4, 60, f'<path fill="{fill}" d="{LOCKUP}"/>', f"0 -.5 {width} 15")
        )


# The sheets.


def cell(path, size, fill, x, y, box=16, top=0):
    """A mark scaled to `size` pixels, from a grid of `box` units."""
    return drawn(path, fill, x, y - top * size / box, size / box)


def label(text, x, y, fill="#808080", size=20):
    font = f'font-family="Geist" font-size="{size}" fill="{fill}"'
    return f'<text x="{x}" y="{y}" {font}>{text}</text>'


def sheet(rows, height, width=2000):
    body = ""
    half = width // 2
    for side, (ink, paper) in enumerate([(WHITE, BLACK), (BLACK, "#ffffff")]):
        body += f'<g transform="translate({side * half} 0)"><rect width="{half}" height="{height * len(rows)}" fill="{paper}"/>'
        for index, row in enumerate(rows):
            body += f'<g transform="translate(0 {index * height})">{row(ink)}</g>'
        body += "</g>"
    return svg(width, height * len(rows), body)


def save_sheet(source, name):
    data = resvg_py.svg_to_bytes(
        svg_string=source, font_files=[str(ROOT / "ui/fonts/Geist.ttf")], skip_system_fonts=True
    )
    picture = Image.open(io.BytesIO(bytes(data))).convert("RGB")
    picture.quantize(64, dither=Image.Dither.NONE).save(BRAND / name, optimize=True)


# On 16 by 16, with the x-height and the baseline that the lockup lines up with.
CANDIDATES = [
    ("Focused tile and its crosshair", "M4 1h2v3h10v9H4V6H0V4h4z", 4, 13),
    ("Screen outline, crossed corner", "M3 2h2v3h11v9H3V7H0V5h3zM5 7v5h9V7z", 5, 14),
    ("t cut out of a screen", "M0 2h16v12H0zM7 4v2H5v2h2v4h4v-2H9V8h2V6H9V4z", 2, 14),
    ("t with a screen for a crossbar", "M3 1h3v3h10v6H6v2h7v3H3V7H0V4h3z", 4, 15),
    ("Open t", "M3 1h3v3h10v3H6v5h10v3H3V7H0V4h3z", 4, 15),
    ("t holding a wide screen, thin", "M3 2h2v10h11v2H3V7H0V5h3zM7 5h9v5H7z", 5, 14),
    ("t holding a screen, tight", "M3 1h3v11h10v3H3V7H0V4h3zM7 4h9v7H7z", 4, 15),
    ("t holding a 4:3 screen, even gaps (chosen)", "M3 1h3v11h10v3H3V7H0V4h3zM8 4h8v6H8z", 4, 15),
]


def candidate(name, path, top, base):
    def row(ink):
        body = label(name, 40, 44)
        x = 40
        for size in (16, 32, 64, 256):
            body += f'<g fill-rule="evenodd">{cell(path, size, ink, x, 72)}</g>'
            x += size + 40
        unit = 3
        # The word starts 21 units after the mark and is drawn for a baseline at 14.
        body += f'<g fill-rule="evenodd">{drawn(path, ink, 580, 150, unit)}</g>'
        body += drawn(WORD, ink, 580, 150 + (base - 14) * unit, unit)
        return body

    return row


def chosen():
    grid = "".join(f"M{x} 0v14" for x in range(17)) + "".join(f"M0 {y}h16" for y in range(15))

    def construction(ink):
        lines = f'<path transform="translate(60 80) scale(24)" d="{grid}" fill="none" stroke="#808080" stroke-width=".03"/>'
        body = label("16 by 14 grid, strokes of 3, gaps of 2, a 4:3 screen", 60, 50)
        body += drawn(MARK, ink, 60, 80, 24) + lines
        x = 520
        for size in (16, 32, 64, 128, 256):
            body += cell(MARK, size, ink, x if size < 256 else 520, 80 if size < 256 else 230)
            x += size + 40
        return body

    def lockup(ink):
        guides = f'<path d="M0 {110 + 3 * 11}h1000M0 {110 + 14 * 11}h1000" stroke="#808080" stroke-width="1" stroke-dasharray="4 4"/>'
        body = label("The crossbar is on the x-height of Geist, the foot on its baseline", 60, 50)
        return body + guides + drawn(LOCKUP, ink, 60, 110, 11) + drawn(LOCKUP, ink, 60, 330, 3) + drawn(LOCKUP, ink, 320, 340, 2) + drawn(LOCKUP, ink, 500, 350, 1)

    def icons(ink):
        body = label("Favicon at 16 and 32, iPhone, installed, Android masks, TV banner", 60, 50)
        body += cell(MARK, 16, ink, 60, 90) + cell(MARK, 32, ink, 100, 90)
        body += f'<rect x="60" y="150" width="32" height="32" rx="6" fill="{BLACK}"/>' + drawn(MARK_32, WHITE, 60, 150, 1)
        edge = 'stroke="#808080" stroke-opacity=".4"'

        def tile(x, size, unit, radius):
            shape = f'<rect width="{size}" height="{size}" rx="{radius}" fill="{BLACK}" {edge}/>'
            return f'<g transform="translate({x} 90)">{shape}{centred(size, unit)}</g>'

        body += tile(170, 180, 6, 40) + tile(380, 192, 7, 42) + tile(602, 192, 5, 96)
        left = round((320 - LOCKUP_WIDTH * 3) / 2)
        body += f'<g transform="translate(602 300) scale(.6)"><rect width="320" height="180" fill="{BLACK}" {edge}/>{drawn(LOCKUP, WHITE, left, 69, 3)}</g>'
        return body

    return sheet([construction, lockup, icons], 520)


web()
banner()
brand()
save_sheet(sheet([candidate(*c) for c in CANDIDATES], 350), "candidates.png")
save_sheet(chosen(), "logo.png")
