"""Build Path's Windows resources from the native-rs/design application SVG.

Run with Python, Pillow and PyMuPDF. assets/path.svg comes from
https://github.com/native-rs/design/blob/4526aedc4c9da1eddc0073969e30737147d6f9d1/export_apps.py
The dark window variant uses the colors of brand/icons/path-dark.svg.
"""
import io
from pathlib import Path
import xml.etree.ElementTree as ET

import fitz
from PIL import Image

ASSETS = Path(__file__).resolve().parents[1] / "assets"
SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)


def render(svg):
    with fitz.open(stream=svg.encode("utf-8"), filetype="svg") as document:
        pixmap = document[0].get_pixmap(matrix=fitz.Matrix(24, 24), alpha=True)
        return Image.open(io.BytesIO(pixmap.tobytes("png"))).convert("RGBA")


def main():
    source = (ASSETS / "path.svg").read_text(encoding="utf-8")
    light = render(source)
    light.save(ASSETS / "path.ico", sizes=[(size, size) for size in SIZES])
    light.resize((256, 256), Image.Resampling.LANCZOS).save(ASSETS / "path.png")
    dark = ET.fromstring(source)
    interior, outline = dark
    interior.set("fill", "#202020")
    outline.set("fill", "#f0f0f0")
    ET.register_namespace("", "http://www.w3.org/2000/svg")
    render(ET.tostring(dark, encoding="unicode")).save(ASSETS / "path-dark.ico", sizes=[(size, size) for size in SIZES])


if __name__ == "__main__":
    main()
