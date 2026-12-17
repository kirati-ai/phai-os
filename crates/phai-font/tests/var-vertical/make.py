"""Makes the variable fonts of tests/var-vertical with fontTools (run once; the fonts are kept):
two masters (wght 400, 700) of a few box glyphs whose widths, heights, advances across and down and
vertical origins all change with the weight. VarVert-CFF2.otf: CFF2 with VORG, HVAR and VVAR (its
vertical origin mapping); VarVert-glyf.ttf: glyf with gvar, vmtx, HVAR and VVAR (origins from the
top phantom point). Each has a GPOS with one kerning pair. Python: python make.py"""
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.designspaceLib import DesignSpaceDocument, SourceDescriptor, AxisDescriptor
from fontTools import varLib
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString

ORDER = [".notdef", "space", "A", "B", "C", "comma", "uni4E00", "uni3042"]
CMAP = {0x20: "space", 0x41: "A", 0x42: "B", 0x43: "C", 0x2C: "comma", 0x4E00: "uni4E00", 0x3042: "uni3042"}

def boxes(bold):
    w = 60 if bold else 0
    # name: (x0, y0, x1, y1), advance, vertical advance, vertical origin
    return {
        ".notdef": ((50, 0, 450 + w, 700), 500 + w, 1000, 880),
        "space": (None, 250 + w // 2, 1000, 880),
        "A": ((40, 0, 560 + w, 720 + w), 600 + w, 1000 + w, 880 + w // 3),
        "B": ((60, -10, 540 + w, 700), 600 + w, 900, 850),
        "C": ((30, 100, 470 + w, 500 + w * 2), 520 + w, 1100 + w, 900 + w),
        "comma": ((60, -150, 180 + w // 2, 90), 240 + w // 2, 600, 300 + w // 2),
        "uni4E00": ((50, 360, 950, 440 + w), 1000, 1000, 880),
        "uni3042": ((80, -60, 920 + w // 2, 820 + w), 1000 + w, 1000 + w, 880 + w // 2),
    }

def master(bold, cff):
    fb = FontBuilder(1000, isTTF=not cff)
    fb.setupGlyphOrder(ORDER)
    fb.setupCharacterMap(CMAP)
    b = boxes(bold)
    if cff:
        cs = {}
        for n, (box, adv, _, _) in b.items():
            p = T2CharStringPen(adv, None)
            if box:
                x0, y0, x1, y1 = box
                p.moveTo((x0, y0)); p.lineTo((x1, y0)); p.lineTo((x1, y1)); p.lineTo((x0, y1)); p.closePath()
            cs[n] = p.getCharString()
        fb.setupCFF("VarVert", {"FullName": "VarVert"}, cs, {})
    else:
        gl = {}
        for n, (box, adv, _, _) in b.items():
            p = TTGlyphPen(None)
            if box:
                x0, y0, x1, y1 = box
                p.moveTo((x0, y0)); p.lineTo((x0, y1)); p.lineTo((x1, y1)); p.lineTo((x1, y0)); p.closePath()
            gl[n] = p.glyph()
        fb.setupGlyf(gl)
    fb.setupHorizontalMetrics({n: (adv, box[0] if box else 0) for n, (box, adv, _, _) in b.items()})
    fb.setupHorizontalHeader(ascent=880, descent=-120)
    fb.setupVerticalMetrics({n: (vadv, (vo - box[3]) if box else 0) for n, (box, _, vadv, vo) in b.items()})
    fb.setupVerticalHeader(ascent=500, descent=-500)
    if cff:
        fb.setupVerticalOrigins({n: vo for n, (_, _, _, vo) in b.items()}, 880)
    fb.setupNameTable({"familyName": "VarVert", "styleName": "Bold" if bold else "Regular"})
    fb.setupOS2(sTypoAscender=880, sTypoDescender=-120, usWinAscent=880, usWinDescent=120)
    fb.setupPost()
    return fb.font

for cff, out in [(True, "VarVert-CFF2.otf"), (False, "VarVert-glyf.ttf")]:
    ds = DesignSpaceDocument()
    ax = AxisDescriptor(); ax.tag, ax.name, ax.minimum, ax.default, ax.maximum = "wght", "Weight", 400, 400, 700
    ds.addAxis(ax)
    for bold in (False, True):
        s = SourceDescriptor(); s.font = master(bold, cff); s.location = {"Weight": 700 if bold else 400}
        s.name = "bold" if bold else "regular"
        ds.addSource(s)
    vf, _, _ = varLib.build(ds, exclude=["MVAR"])
    # a GPOS (one kerning pair), so marks are not placed by their boxes
    addOpenTypeFeaturesFromString(vf, "languagesystem DFLT dflt; feature kern { pos A B -50; } kern;")
    vf.save(out)
    print(out, sorted(vf.keys()))
