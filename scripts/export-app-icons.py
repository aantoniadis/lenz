#!/usr/bin/env python3
"""Development-only export of each desktop app's icon: assets/lenz-icon.png with a badge in its lower right corner
(needs Pillow, and rsvg-convert for the badges, which are drawn here).
For each app: a 512x512 PNG for Linux's desktop entries and an .icns for its macOS bundle. lenz-dock.png is Lenz Diff's
256x256 Dock icon outside a bundle (crates/app/src/dock_icon.rs). About shows the logo without a badge.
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

logo = Image.open(ASSETS / 'lenz-icon.png').convert('RGBA')
for app, glyph in GLYPHS.items():
    badge = subprocess.run(['rsvg-convert'], input=BADGE.replace('GLYPH', glyph).encode(), capture_output=True, check=True).stdout
    icon = Image.alpha_composite(logo, Image.open(io.BytesIO(badge)).convert('RGBA'))
    sizes = {size: icon.resize((size, size), Image.Resampling.LANCZOS) for size in (16, 32, 64, 128, 256, 512)}
    sizes[512].save(ASSETS / f'{app}.png', optimize=True)
    icon.save(ASSETS / f'{app}.icns', append_images=list(sizes.values()))
    if app == 'lenz-diff':
        sizes[256].save(ASSETS / 'lenz-dock.png', optimize=True)
