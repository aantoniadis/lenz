"""Builds assets/fonts/LenzIcons.ttf: a subset of VS Code's codicons (CC BY 4.0) with every glyph the desktop
windows draw, renamed, plus the chart kinds codicons has no glyph for, drawn in its style from U+E000 on. See assets/fonts/SOURCES.md.

    python3 scripts/lenz-icons.py codicon.ttf assets/fonts/LenzIcons.ttf   (needs fontTools)
"""
import math
import sys
from fontTools.ttLib import TTFont
from fontTools import subset
from fontTools.pens.ttGlyphPen import TTGlyphPen

CODEPOINTS = [
    # The Database panel (sql-core panel.rs) and a connection's Edit mark.
    0xeaf7, 0xea83, 0xeae9, 0xeace, 0xea8b, 0xebb7, 0xea70, 0xea90, 0xeb8d, 0xeab0, 0xea8f, 0xea91, 0xeae8, 0xeb5f, 0xea60,
    0xea73, 0xeacd,
    # The Database panel's filter button.
    0xea6d,
    # The results pane: Table | Chart, CSV, and the chart kinds (bar, line, scatter, pie, number).
    0xebb7, 0xeb03, 0xeb4b, 0xebe2, 0xebe3, 0xebe4, 0xea90,
    # Lenz SQL's toolbar, result tabs, dialogs, grid header and the panel's title buttons (sql-gui glyphs.rs).
    0xeb2c, 0xeb9e, 0xead7, 0xebac, 0xebf1, 0xeb94, 0xeba4, 0xea87, 0xeabd, 0xeb19, 0xeaf1, 0xeb4c, 0xeb4d, 0xeab2, 0xeae2,
    0xeb37, 0xeac5, 0xeb11, 0xeb15, 0xeb74, 0xeb2b, 0xeba0,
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
DRAWN = {0xe000: 'histogram', 0xe001: 'area', 0xe002: 'bar-line', 0xe003: 'donut', 0xe004: 'heatmap', 0xe005: 'horizontal-bar', 0xe006: 'pivot'}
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

# Drawn in codicons' stroke, filling its box.
STROKE, BOTTOM, LEFT, RIGHT = 18, 19, 19, 281
MIDDLE = (LEFT + RIGHT) / 2
def polygon(pen, points, clockwise=True):
    """`points` in clockwise order; the other way round cuts a hole."""
    points = [(round(x), round(y)) for x, y in points]
    if not clockwise: points.reverse()
    pen.moveTo(points[0])
    for p in points[1:]: pen.lineTo(p)
    pen.closePath()
def rect(pen, x0, y0, x1, y1, clockwise=True): polygon(pen, [(x0, y0), (x0, y1), (x1, y1), (x1, y0)], clockwise)
def box(pen, x0, y0, x1, y1):
    rect(pen, x0, y0, x1, y1)
    rect(pen, x0 + STROKE, y0 + STROKE, x1 - STROKE, y1 - STROKE, False)
def circle(pen, r, clockwise=True):
    polygon(pen, [(MIDDLE + r * math.sin(a * math.pi / 32), MIDDLE + r * math.cos(a * math.pi / 32)) for a in range(64)], clockwise)
def path(pen, points):
    """A line through `points`, left to right, as thick as the stroke."""
    half = [STROKE / 2 * math.hypot(b[0] - a[0], b[1] - a[1]) / (b[0] - a[0]) for a, b in zip(points, points[1:])]
    off = [half[0]] + [(a + b) / 2 for a, b in zip(half, half[1:])] + [half[-1]]
    polygon(pen, [(x, y + o) for (x, y), o in zip(points, off)] + [(x, y - o) for (x, y), o in reversed(list(zip(points, off)))])

def histogram(pen):
    """Five adjacent bars rising and falling on the baseline; neighbours share a stroke."""
    tops = [96, 176, 263, 176, 96]
    width = (RIGHT - LEFT + (len(tops) - 1) * STROKE) / len(tops)
    for i, top in enumerate(tops):
        x0 = round(LEFT + i * (width - STROKE))
        box(pen, x0, BOTTOM, round(x0 + width), top)
def horizontal_bar(pen):
    """Three bars from the left."""
    for y, end in [(BOTTOM, 150), (113, RIGHT), (207, 215)]: box(pen, LEFT, y, end, y + 74)
def area(pen):
    """A line and, under it, what it stands on, filled."""
    line = [(LEFT, 130), (106, 215), (180, 150), (RIGHT, 260)]
    path(pen, line)
    polygon(pen, [(LEFT, BOTTOM)] + [(x, y - 2.4 * STROKE) for x, y in line] + [(RIGHT, BOTTOM)])
def bar_line(pen):
    """Three bars with a line over them."""
    for x, top in [(LEFT, 100), (113, 70), (207, 140)]: box(pen, x, BOTTOM, x + 74, top)
    path(pen, [(LEFT, 170), (106, 235), (180, 180), (RIGHT, 262)])
def donut(pen):
    """A ring in three parts."""
    outer, inner = RIGHT - MIDDLE, 62
    for r in (outer, inner):
        circle(pen, r)
        circle(pen, r - STROKE, False)
    half = STROKE / 2
    rect(pen, MIDDLE - half, MIDDLE + inner - half, MIDDLE + half, MIDDLE + outer - half)
    rect(pen, MIDDLE + inner - half, MIDDLE - half, MIDDLE + outer - half, MIDDLE + half)
    d = math.sqrt(0.5)
    a, b, w = (inner - half) * d, (outer - half) * d, half * d
    polygon(pen, [(MIDDLE - a - w, MIDDLE - a + w), (MIDDLE - a + w, MIDDLE - a - w), (MIDDLE - b + w, MIDDLE - b - w), (MIDDLE - b - w, MIDDLE - b + w)])
def heatmap(pen):
    """Nine cells, some filled."""
    for row in range(3):
        for column in range(3):
            x, y = LEFT + column * 92, BOTTOM + row * 92
            (rect if (row, column) in {(0, 0), (1, 1), (1, 2), (2, 2)} else box)(pen, x, y, x + 78, y + 78)
def pivot(pen):
    """A table whose corner is missing: headings at the top and at the left, cells between them."""
    box(pen, 113, 207, RIGHT, 281)
    box(pen, LEFT, BOTTOM, 93, 187)
    box(pen, 113, BOTTOM, RIGHT, 187)
    rect(pen, 188, BOTTOM, 188 + STROKE, 187)
    rect(pen, 113, 94, RIGHT, 94 + STROKE)
shapes = {'histogram': histogram, 'area': area, 'bar-line': bar_line, 'donut': donut, 'heatmap': heatmap, 'horizontal-bar': horizontal_bar, 'pivot': pivot}
# GPUI's Linux text system takes a face as a primary font only when it maps 'm' (it measures the em with it); without
# one every icon comes from fallback, any installed font with the code point first. A blank 'm' and space make it one.
blank = TTGlyphPen(None).glyph()
order = font.getGlyphOrder() + [*shapes, 'blank']
font.setGlyphOrder(order)
font['glyf'].glyphOrder = order
for name, draw in shapes.items():
    pen = TTGlyphPen(None)
    draw(pen)
    font['glyf'][name] = pen.glyph()
    font['hmtx'][name] = (300, 0)
font['glyf']['blank'] = blank
font['hmtx']['blank'] = (300, 0)
for table in font['cmap'].tables:
    if table.isUnicode():
        table.cmap.update(DRAWN)
        for c in (0x20, 0x6d): table.cmap[c] = 'blank'
font['maxp'].numGlyphs = len(order)
if 'post' in font: font['post'].formatType = 3.0

for record in font['name'].names:
    if record.nameID in (1, 16): record.string = FAMILY
    elif record.nameID == 4: record.string = FAMILY
    elif record.nameID == 6: record.string = 'LenzIcons'
    elif record.nameID == 3: record.string = 'Lenz Icons, from codicons 0.0.46-24'
font['name'].names = [r for r in font['name'].names if r.nameID not in (16, 17)]
font['name'].setName('Subset of VS Code codicons 0.0.46-24 (CC BY 4.0, (c) Microsoft Corporation), renamed, with added chart glyphs.', 5, 3, 1, 0x409)
font.save(out)
check = TTFont(out)
cmap = check.getBestCmap()
missing = [hex(c) for c in sorted(set(CODEPOINTS)) + [*DRAWN, 0x6d] if c not in cmap]
assert not missing, missing
print(out, len(cmap), 'code points')
