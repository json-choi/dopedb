#!/usr/bin/env python3
"""Make every icon file from the pictures of `assets/brand/icon.py`.

    python3 scripts/icons.py

Needs macOS (`iconutil`) and Pillow.
"""

import subprocess
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
BRAND = ROOT / "assets/brand"
PUBLIC = ROOT / "site/public"
SMOOTH = Image.Resampling.LANCZOS


def fitting(size: int, large: Image.Image, small: Image.Image) -> Image.Image:
    """The icon at a size. Up to 32 pixels the one with the thicker ring is clearer."""
    return (small if size <= 32 else large).resize((size, size), SMOOTH)


def mac_icon(large: Image.Image, file: Path) -> None:
    """Icons on macOS fill 824 of 1024 pixels and leave the rest empty. macOS 27 puts a
    picture of 32 pixels or less on a gray plate, so it gets none and makes its own."""
    with tempfile.TemporaryDirectory(suffix=".iconset") as folder:
        for points, scale in ((32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)):
            size = points * scale
            inner = round(size * 824 / 1024)
            canvas = Image.new("RGBA", (size, size))
            canvas.paste(large.resize((inner, inner), SMOOTH), ((size - inner) // 2,) * 2)
            ending = "@2x" if scale == 2 else ""
            canvas.save(Path(folder) / f"icon_{points}x{points}{ending}.png")
        subprocess.run(["iconutil", "-c", "icns", folder, "-o", file], check=True)


def windows_icon(large: Image.Image, small: Image.Image, sizes: tuple, file: Path) -> None:
    pictures = [fitting(size, large, small) for size in sizes]
    pictures[-1].save(file, sizes=[(size, size) for size in sizes], append_images=pictures[:-1])


def main() -> None:
    large, small, square = (
        Image.open(BRAND / f"renders/{name}.png").convert("RGBA") for name in ("icon", "icon-small", "icon-square")
    )
    large.resize((512, 512), SMOOTH).save(BRAND / "icon.png", optimize=True)
    mac_icon(large, BRAND / "icon.icns")
    windows_icon(large, small, (16, 24, 32, 48, 64, 128, 256), BRAND / "icon.ico")
    windows_icon(small, small, (16, 32, 48), PUBLIC / "favicon.ico")
    small.resize((96, 96), SMOOTH).save(PUBLIC / "icon.webp", quality=90, method=6)
    # iOS cuts the corners itself.
    square.convert("RGB").resize((180, 180), SMOOTH).save(PUBLIC / "apple-touch-icon.png", optimize=True)


if __name__ == "__main__":
    main()
