"""Builds assets/fonts/LenzIcons.ttf: a subset of VS Code's codicons (CC BY 4.0) with every glyph the desktop
windows draw, renamed, plus one drawn histogram glyph at U+E000 in codicons' style. See assets/fonts/SOURCES.md.

    python3 scripts/lenz-icons.py codicon.ttf assets/fonts/LenzIcons.ttf   (needs fontTools)
"""
import sys
from fontTools.ttLib import TTFont
from fontTools import subset
from fontTools.pens.ttGlyphPen import TTGlyphPen

CODEPOINTS = [
    # The Database panel (sql-core panel.rs) and a connection's Edit mark.
    0xeaf7, 0xea83, 0xeae9, 0xeace, 0xea8b, 0xebb7, 0xea70, 0xea90, 0xeb8d, 0xeab0, 0xea8f, 0xea91, 0xeae8, 0xeb5f, 0xea60,
    0xea73,
    # The Database panel's filter button.
    0xea6d,
    # The results pane: Table | Chart, CSV, and the chart kinds (bar, line, scatter).
    0xebb7, 0xeb03, 0xeb4b, 0xebe2, 0xebe3,
    # Lenz SQL's toolbar, result tabs, dialogs, grid header and the panel's title buttons (sql-gui glyphs.rs).
    0xeb2c, 0xeb9e, 0xead7, 0xebac, 0xebf1, 0xeb94, 0xeba4, 0xea87, 0xeabd, 0xeb19, 0xeaf1, 0xeb4c, 0xeb4d, 0xeab2, 0xeae2,
    0xeb37, 0xeac5, 0xeb11, 0xeb15, 0xeb74,
    # The find widget (gpui find.rs).
    0xeab4, 0xeab6, 0xeab1, 0xeb7e, 0xeb38, 0xeaa1, 0xea9a, 0xeb85, 0xea76, 0xeb2e, 0xeb3d, 0xeb3c,
    # The frame every window shares: its top bar, panel headers and status bar (gpui icons.rs).
    0xea9b, 0xea9c, 0xeb52, 0xeb51, 0xeb32, 0xec6f, 0xea82, 0xeaf0, 0xea7b, 0xebb0, 0xea6c, 0xea75, 0xea85, 0xebf8, 0xea7c,
    0xeab7, 0xeab5, 0xec10, 0xeb53, 0xeb9d, 0xeafc, 0xea64, 0xea66, 0xeae1, 0xebaa, 0xeb50, 0xea6b,
    0xeb56,
    # The menus (gpui icons.rs).
    0xeaa4, 0xeaaf, 0xeac0, 0xebcc, 0xeaf5, 0xea94, 0xea74, 0xea65, 0xeb14, 0xea7f, 0xea80, 0xeb28, 0xeb36, 0xec61, 0xea6e,
    0xeb57, 0xeb5c, 0xebb7, 0xea81, 0xebb9,
    # The debugger's toolbar (code-gui debug_panel.rs): rerun, resume, pause, step over, into and out, evaluate, the
    # breakpoints (stop and mute are above).
    0xead2, 0xeacf, 0xead1, 0xead6, 0xead4, 0xead5, 0xeb64, 0xebb4,
]
HISTOGRAM = 0xe000
FAMILY = 'Lenz Icons'

src, out = sys.argv[1], sys.argv[2]
font = TTFont(src, recalcTimestamp=False)  # keeps upstream's date, so a rebuild is byte-identical
opts = subset.Options()
opts.name_IDs = ['*']
opts.notdef_outline = True
opts.drop_tables += ['DSIG']
sub = subset.Subsetter(opts)
sub.populate(unicodes=sorted(set(CODEPOINTS)))
sub.subset(font)

# Five adjacent bars rising and falling on the baseline, each outlined in codicons' stroke; neighbours share a stroke.
STROKE, BOTTOM, LEFT, RIGHT = 18, 19, 19, 281
tops = [96, 176, 263, 176, 96]
width = (RIGHT - LEFT + (len(tops) - 1) * STROKE) / len(tops)
pen = TTGlyphPen(None)
def rect(x0, y0, x1, y1, clockwise):
    pts = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)]
    if not clockwise: pts.reverse()
    pen.moveTo(pts[0])
    for p in pts[1:]: pen.lineTo(p)
    pen.closePath()
for i, top in enumerate(tops):
    x0 = round(LEFT + i * (width - STROKE)); x1 = round(x0 + width)
    rect(x0, BOTTOM, x1, top, True)
    rect(x0 + STROKE, BOTTOM + STROKE, x1 - STROKE, top - STROKE, False)
glyph = pen.glyph()
# GPUI's Linux text system takes a face as a primary font only when it maps 'm' (it measures the em with it); without
# one every icon comes from fallback, any installed font with the code point first. A blank 'm' and space make it one.
blank = TTGlyphPen(None).glyph()
order = font.getGlyphOrder() + ['histogram', 'blank']
font.setGlyphOrder(order)
font['glyf'].glyphOrder = order
font['glyf']['histogram'] = glyph
font['glyf']['blank'] = blank
font['hmtx']['histogram'] = (300, 0)
font['hmtx']['blank'] = (300, 0)
for table in font['cmap'].tables:
    if table.isUnicode():
        table.cmap[HISTOGRAM] = 'histogram'
        for c in (0x20, 0x6d): table.cmap[c] = 'blank'
font['maxp'].numGlyphs = len(order)
if 'post' in font: font['post'].formatType = 3.0

for record in font['name'].names:
    if record.nameID in (1, 16): record.string = FAMILY
    elif record.nameID == 4: record.string = FAMILY
    elif record.nameID == 6: record.string = 'LenzIcons'
    elif record.nameID == 3: record.string = 'Lenz Icons, from codicons 0.0.46-24'
font['name'].names = [r for r in font['name'].names if r.nameID not in (16, 17)]
font['name'].setName('Subset of VS Code codicons 0.0.46-24 (CC BY 4.0, (c) Microsoft Corporation), renamed, with an added histogram glyph.', 5, 3, 1, 0x409)
font.save(out)
check = TTFont(out)
cmap = check.getBestCmap()
missing = [hex(c) for c in sorted(set(CODEPOINTS)) + [HISTOGRAM, 0x6d] if c not in cmap]
assert not missing, missing
print(out, len(cmap), 'code points')
