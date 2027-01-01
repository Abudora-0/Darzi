"""Draws the installer pictures and unpacks the fonts it uses.

Needs Pillow, fonttools and brotli. Run it again only when the brand changes:
the results in src-tauri/installer are in git.
"""

import math
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).parent.parent
FONTS = ROOT / "public/fonts"
OUT = ROOT / "src-tauri/installer"

PEACOCK = "#0B6A60"
MARIGOLD = "#FFB938"
PAPER = "#F7FAF7"
SMOOTH = 2


def fonts():
    gloock = TTFont(FONTS / "gloock.woff2")
    gloock.flavor = None
    gloock.save(OUT / "gloock.ttf")
    grotesk = instantiateVariableFont(TTFont(FONTS / "familjen-grotesk.woff2"), {"wght": 400})
    grotesk.flavor = None
    grotesk.save(OUT / "familjen-grotesk.ttf")


def disc(draw, x, y, radius):
    """The two halves of the logo: a disc cut at 55 degrees, slipped along the cut."""
    angle = math.radians(-55)
    along = (math.cos(angle), math.sin(angle))
    across = (-along[1], along[0])
    slip, gap = radius * 7 / 29, radius * 3 / 29
    for side, color in ((-1, PAPER), (1, MARIGOLD)):
        cx = x + side * (along[0] * slip + across[0] * gap)
        cy = y + side * (along[1] * slip + across[1] * gap)
        box = (cx - radius, cy - radius, cx + radius, cy + radius)
        start = -55 if side == 1 else 125
        draw.pieslice(box, start, start + 180, fill=color)


def wordmark(image, x, y, size):
    """Darzi, cut at the same angle: the left half in paper, the right half in marigold."""
    font = ImageFont.truetype(str(OUT / "gloock.ttf"), size)
    left, top, right, bottom = font.getbbox("Darzi")
    middle, run = x + size * 1.17, size * 0.42
    high, low = y - size * 0.1, y + size * 1.3
    halves = (
        (PAPER, (-0.02, 0.018), [(0, high), (middle + run, high), (middle - run, low), (0, low)]),
        (MARIGOLD, (0.02, -0.018), [(middle + run, high), (image.width, high), (image.width, low), (middle - run, low)]),
    )
    for color, (dx, dy), shape in halves:
        mask = Image.new("L", image.size)
        ImageDraw.Draw(mask).polygon(shape, fill=255)
        text = Image.new("L", image.size)
        ImageDraw.Draw(text).text((x, y), "Darzi", font=font, fill=255)
        ink = Image.new("L", image.size)
        ink.paste(text, mask=mask)
        image.paste(color, (round(dx * size), round(dy * size)), ink)


def save(image, name, small):
    image = image.resize((image.width // SMOOTH, image.height // SMOOTH), Image.LANCZOS)
    image.save(OUT / f"{name}.png", optimize=True)
    image.resize(small, Image.LANCZOS).save(OUT / f"{name}.bmp")


def sidebar():
    width, height = 764 * SMOOTH, 1448 * SMOOTH
    image = Image.new("RGB", (width, height), PEACOCK)
    disc(ImageDraw.Draw(image), width * 0.4, height * 0.7, width * 0.62)
    wordmark(image, width * 0.105, height * 0.05, round(width * 0.315))
    save(image, "sidebar", (164, 314))


def header():
    width, height = 700 * SMOOTH, 264 * SMOOTH
    image = Image.new("RGB", (width, height), PEACOCK)
    disc(ImageDraw.Draw(image), width * 0.8, height * 0.62, height * 0.56)
    save(image, "header", (150, 57))


OUT.mkdir(exist_ok=True)
fonts()
sidebar()
header()
