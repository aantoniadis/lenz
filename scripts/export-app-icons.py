#!/usr/bin/env python3
"""Development-only export of each desktop app's icon: assets/lenz-icon.png with a badge in its lower right corner
(needs Pillow, and rsvg-convert for the badges, which are drawn here).
For each app: a 512x512 PNG for Linux's desktop entries and an .icns for its macOS bundle. lenz-dock.png is Lenz Diff's
256x256 Dock icon outside a bundle (crates/app/src/dock_icon.rs). About shows the logo without a badge.
The macOS icons fill Apple's shape exactly, an opaque 824x824 rounded square in the middle of 1024x1024, with the badge
inside it: macOS 26 shrinks any other shape onto a light plate, which looks like a white border.
"""
import io
from pathlib import Path
import subprocess

from PIL import Image

ASSETS = Path(__file__).resolve().parent.parent / 'assets'
WHITE, GREEN, RED, DARK = '#EAF2FF', '#6FE3A0', '#FF8A8A', '#1b2029'
LINE = 'fill="none" stroke-width="13" stroke-linecap="round" stroke-linejoin="round"'
# Drawn in a 100x100 box in the middle of the badge.
GLYPHS = {
    # A terminal's prompt.
    'lenz-code': f'<path d="M20 28 L44 50 L20 72 M54 74 H82" {LINE} stroke="{WHITE}"/>',
    # A line added and one removed.
    'lenz-diff': f'<path d="M50 14 V56 M29 35 H71" {LINE} stroke="{GREEN}"/><path d="M29 81 H71" {LINE} stroke="{RED}"/>',
    # A database, centred, with a run button on its corner.
    'lenz-sql': f'''<path d="M19 23.16 V76.84 A31 11.16 0 0 0 81 76.84 V23.16 Z" fill="{WHITE}"/>
<path d="M19 41.05 A31 11.16 0 0 0 81 41.05 M19 58.95 A31 11.16 0 0 0 81 58.95" fill="none" stroke="{DARK}" stroke-width="5"/>
<ellipse cx="50" cy="23.16" rx="31" ry="11.16" fill="#fff"/>
<circle cx="80" cy="80" r="26" fill="#1d232d"/><circle cx="80" cy="80" r="20" fill="{GREEN}"/>
<path d="M73.8 70.5 L91.2 80 L73.8 89.5 Z" fill="{DARK}" stroke="{DARK}" stroke-width="3.2" stroke-linejoin="round"/>''',
}
BADGE = '''<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><defs>
<linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#353d4a"/><stop offset="1" stop-color="#151a22"/></linearGradient>
<filter id="shadow" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="16"/></filter></defs>
<rect x="566" y="580" width="410" height="410" rx="106.6" opacity=".55" filter="url(#shadow)"/>
<rect x="566" y="566" width="410" height="410" rx="106.6" fill="url(#tile)" stroke="#5A6677" stroke-width="7"/>
<g transform="translate(623.4 623.4) scale(2.952)">GLYPH</g></svg>'''


def render(svg):
    data = subprocess.run(['rsvg-convert'], input=svg.encode(), capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(data)).convert('RGBA')


def apple_shape():
    """Apple's rounded square as a mask: corners of radius 185.4 whose curvature grows gradually from the straight side."""
    a, b, c, d, e, f, g = (185.4 * k for k in (1.528665, 1.08849296, 0.86840694, 0.63149379, 0.37282383, 0.16905956, 0.07491139))
    corner = f'M412 0 H{824 - a} C{824 - b} 0 {824 - c} 0 {824 - d} {g} C{824 - e} {f} {824 - f} {e} {824 - g} {d} C824 {c} 824 {b} 824 {a} V412 H412 Z'
    turns = ''.join(f'<path d="{corner}" transform="rotate({turn} 412 412)"/>' for turn in (0, 90, 180, 270))
    return render(f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><g transform="translate(100 100)">{turns}</g></svg>').getchannel('A')


def macos_tile(logo):
    """The logo's tile scaled to just cover Apple's shape, over its own colours, so that no pixel inside is see-through."""
    left, top, right, bottom = logo.getchannel('A').point(lambda alpha: 255 * (alpha > 128)).getbbox()
    column = logo.crop((left + 30, top + 8, left + 31, bottom - 8)).convert('RGB')
    tile = column.resize((1024, 824), Image.Resampling.BILINEAR)
    base = Image.new('RGBA', (1024, 1024))
    base.paste(tile, (0, 100))
    scale = 838 / (bottom - top)
    art = logo.resize((round(1024 * scale),) * 2, Image.Resampling.LANCZOS)
    layer = Image.new('RGBA', (1024, 1024))
    layer.paste(art, (round(512 - (left + right) / 2 * scale), round(512 - (top + bottom) / 2 * scale)))
    base.alpha_composite(layer)
    return base


logo = Image.open(ASSETS / 'lenz-icon.png').convert('RGBA')
tile, shape = macos_tile(logo), apple_shape()
SIZES = (16, 32, 64, 128, 256, 512)
for app, glyph in GLYPHS.items():
    badge = render(BADGE.replace('GLYPH', glyph))
    Image.alpha_composite(logo, badge).resize((512, 512), Image.Resampling.LANCZOS).save(ASSETS / f'{app}.png', optimize=True)
    # The badge, 410 wide up to 976 on Linux, is 340 wide up to 888 here: 36 inside the shape's edge.
    scale = 340 / 410
    small = badge.resize((round(1024 * scale),) * 2, Image.Resampling.LANCZOS)
    layer = Image.new('RGBA', (1024, 1024))
    layer.paste(small, (round(888 - 976 * scale),) * 2)
    icon = Image.alpha_composite(tile, layer)
    icon.putalpha(shape)
    sizes = {size: icon.resize((size, size), Image.Resampling.LANCZOS) for size in SIZES}
    icon.save(ASSETS / f'{app}.icns', append_images=list(sizes.values()))
    if app == 'lenz-diff':
        sizes[256].save(ASSETS / 'lenz-dock.png', optimize=True)
