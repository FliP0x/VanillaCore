"""Draws the logo and everything made of it: python tools/logo.py. Needs Pillow; the banner also needs Windows' font Bahnschrift."""
import base64, io, pathlib
from PIL import Image, ImageDraw, ImageFont
ROOT = pathlib.Path(__file__).resolve().parent.parent
OBSIDIAN, DEEP, VIOLET, PURPLE, LAVENDER, SILVER, WHITE = '#171421', '#35245C', '#5B3C9E', '#8055D6', '#B9A1F0', '#C5C6D0', '#F3F1F8'

def both(colour, points):
    return [(colour, points), (colour, [(64 - x, y) for x, y in points])]

# A cut crystal, the same on both sides, on a field of 64 x 64.
CRYSTAL = (both(PURPLE, [(32, 1), (13, 25), (23, 29)]) + both(VIOLET, [(13, 25), (23, 29), (23, 41), (13, 43)]) + both(DEEP, [(13, 43), (23, 41), (32, 63)])
           + [(WHITE, [(32, 1), (23, 29), (32, 33), (41, 29)]), (LAVENDER, [(23, 29), (32, 33), (41, 29), (41, 41), (32, 45), (23, 41)]), (PURPLE, [(23, 41), (32, 45), (41, 41), (32, 63)])])

def draw(size):
    big = Image.new('RGBA', (size * 8, size * 8))
    for colour, points in CRYSTAL:
        ImageDraw.Draw(big).polygon([(x * size / 8, y * size / 8) for x, y in points], fill=colour)
    return big.resize((size, size), Image.LANCZOS)

def save(image, path, **how):
    path = ROOT / path
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, optimize=True, **how)

(ROOT / 'release/logo/logo.svg').write_text('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">' + ''.join(
    f'<path fill="{c}" d="M{"L".join(f"{x} {y}" for x, y in p)}Z"/>' for c, p in CRYSTAL) + '</svg>\n', 'utf8', newline='\n')
save(draw(1024), 'release/logo/logo.png')
save(draw(512), 'release/pictures/logo.png')
save(draw(128), 'client/suite/resources/assets/voxspire/icon.png')
sizes = [16, 24, 32, 48, 64, 256]
draw(256).save(ROOT / 'crates/vs-server/voxspire.ico', sizes=[(n, n) for n in sizes], append_images=[draw(n) for n in sizes[:-1]])
small = io.BytesIO()
draw(64).save(small, 'PNG', optimize=True)
(ROOT / 'crates/vs-server/icon.txt').write_text('data:image/png;base64,' + base64.b64encode(small.getvalue()).decode(), 'ascii')

def font(size, axes=None):
    f = ImageFont.truetype('C:/Windows/Fonts/bahnschrift.ttf', size)
    if axes:
        f.set_variation_by_axes(axes)
    return f
banner = Image.new('RGBA', (1280, 640), OBSIDIAN)
banner.alpha_composite(draw(420), (60, 110))
pen, x = ImageDraw.Draw(banner), 480
for i, c in enumerate('VOXSPIRE'):
    pen.text((x, 215), c, font=font(124, [700, 100]), fill=SILVER if i < 3 else WHITE)
    x += pen.textlength(c, font=font(124, [700, 100])) + 13
pen.text((484, 372), 'Built to rise.', font=font(42), fill=LAVENDER)
save(banner.convert('RGB'), 'release/logo/banner.png')
save(banner.convert('RGB'), 'release/pictures/banner.png')
