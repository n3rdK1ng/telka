"""Makes the fonts in this folder from the variable originals in github.com/google/fonts (ofl/geist
and ofl/geistmono): uv run --with fonttools subset.py Geist[wght].ttf GeistMono[wght].ttf

Geist keeps Latin letters and gets digits of equal width by default, with a 1 that has no foot.
Geist Mono is only used for upper-case labels.
"""
import copy
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

DIGITS = range(0x30, 0x3A)
LATIN = [*range(0x20, 0x7F), *range(0xA0, 0x180), *range(0x2010, 0x2027), 0x20AC, 0x2122, 0x2212]
LATIN += [0x2190, 0x2191, 0x2192, 0x2193]


def tabular_digits(font):
    # The tabular 1 has a foot, so it gets the outline of the proportional one, centred.
    glyphs, variations, widths = font["glyf"], font["gvar"].variations, font["hmtx"]
    shift = (widths["one.tf"][0] - widths["one"][0]) // 2
    one = copy.deepcopy(glyphs["one"])
    one.coordinates.translate((shift, 0))
    one.recalcBounds(glyphs)
    glyphs["one.tf"] = one
    variations["one.tf"] = copy.deepcopy(variations["one"])
    for variation in variations["one.tf"]:
        # The last four points hold the width, which stays the same.
        variation.coordinates[-4:] = [(0, 0)] * 4
    widths["one.tf"] = (widths["one.tf"][0], widths["one"][1] + shift)
    names = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"]
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap.update({code: f"{name}.tf" for code, name in zip(DIGITS, names)})


def save(font, codes, name):
    options = subset.Options(hinting=False, name_IDs=["*"])
    options.layout_features = ["kern", "ccmp", "locl", "mark", "mkmk"]
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=codes)
    subsetter.subset(font)
    font.save(name)


sans = TTFont(sys.argv[1])
tabular_digits(sans)
save(instancer.instantiateVariableFont(sans, {"wght": (400, 700)}), LATIN, "Geist.ttf")
mono = instancer.instantiateVariableFont(TTFont(sys.argv[2]), {"wght": 500})
save(mono, [c for c in LATIN if not chr(c).islower()], "GeistMono.ttf")
