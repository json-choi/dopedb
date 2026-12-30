#!/usr/bin/env python3
"""Draw every icon and share card from `assets/brand/dopedb-icon.svg`.

    python3 scripts/icons.py

Needs macOS (`iconutil`), Pillow, and the site's packages (`pnpm --dir site install`),
which bring the SVG renderer and the typeface of the cards.
"""

import io
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
BRAND = ROOT / "assets/brand"
PUBLIC = ROOT / "site/public"
TYPEFACE = ROOT / "site/node_modules/pretendard/dist/public/static"
SMOOTH = Image.Resampling.LANCZOS

# Sharp is a dependency of Wrangler's local runtime, which the site installs.
RENDER = """
const { createRequire } = require("node:module");
const site = createRequire(process.argv[1]);
const wrangler = createRequire(site.resolve("wrangler/package.json"));
const sharp = createRequire(wrangler.resolve("miniflare"))("sharp");
sharp(process.argv[2], { density: 2304 }).resize(1024).png().toBuffer().then((png) => process.stdout.write(png));
"""

# The first lines of the site. A pair is an environment on its color, as in the app.
PRODUCTION, DEVELOPMENT = ("#c13c43", "#ffffff"), ("#17342f", "#7fd6ca")
CARDS = {
    "ko": (
        [[("운영", PRODUCTION), "DB를"], [("개발", DEVELOPMENT), "DB로"], ["착각하지 않도록"]],
        "프로젝트와 환경으로 나눈 DB 앱. 내 AI도 그 안에서 일합니다",
    ),
    "en": (
        [["Never mistake"], [("Production", PRODUCTION), "for"], [("Development", DEVELOPMENT)]],
        "Databases by project and environment, for you and your own AI",
    ),
}


def mac_icon(icon: Image.Image, file: Path) -> None:
    """Icons on macOS fill 824 of 1024 pixels and leave the rest empty."""
    with tempfile.TemporaryDirectory(suffix=".iconset") as folder:
        for points in (16, 32, 128, 256, 512):
            for scale, ending in ((1, ""), (2, "@2x")):
                size = points * scale
                inner = round(size * 824 / 1024)
                canvas = Image.new("RGBA", (size, size))
                canvas.paste(icon.resize((inner, inner), SMOOTH), ((size - inner) // 2,) * 2)
                canvas.save(Path(folder) / f"icon_{points}x{points}{ending}.png")
        subprocess.run(["iconutil", "-c", "icns", folder, "-o", file], check=True)


def card(icon: Image.Image, lines: list, below: str, file: Path) -> None:
    def font(weight: str, size: int) -> ImageFont.FreeTypeFont:
        return ImageFont.truetype(TYPEFACE / f"Pretendard-{weight}.otf", size)

    # Drawn at twice the size, which leaves smooth corners when it shrinks.
    picture = Image.new("RGB", (2400, 1260), "#121613")
    draw = ImageDraw.Draw(picture)
    mark = icon.resize((112, 112), SMOOTH)
    picture.paste(mark, (144, 128), mark)
    draw.text((288, 184), "DopeDB", "#e6eae4", font("SemiBold", 72), "lm")
    big, middle = font("SemiBold", 176), 444
    for line in lines:
        left = 144
        for part in line:
            if isinstance(part, tuple):
                part, (fill, ink) = part
                right = left + draw.textlength(part, big) + 96
                draw.rounded_rectangle((left, middle - 104, right, middle + 104), 36, fill)
                draw.text((left + 48, middle), part, ink, big, "lm")
                left = right + 40
            else:
                draw.text((left, middle), part, "#e6eae4", big, "lm")
                left += draw.textlength(part, big) + 40
        middle += 232
    draw.text((144, 1108), below, "#98a299", font("Medium", 60), "lm")
    picture.resize((1200, 630), SMOOTH).save(file, optimize=True)


def main() -> None:
    source = BRAND / "dopedb-icon.svg"
    command = ["node", "-e", RENDER, ROOT / "site/package.json", source]
    drawn = subprocess.run(command, stdout=subprocess.PIPE, check=True).stdout
    icon = Image.open(io.BytesIO(drawn)).convert("RGBA")
    mac_icon(icon, BRAND / "icon.icns")
    icon.save(BRAND / "icon.ico", sizes=[(size, size) for size in (16, 32, 48, 64, 128, 256)])
    (PUBLIC / "favicon.svg").write_bytes(source.read_bytes())
    icon.save(PUBLIC / "favicon.ico", sizes=[(size, size) for size in (16, 32, 48)])
    # iOS puts its own corners on the picture, so the empty ones get the tile's color.
    square = Image.new("RGB", icon.size, "#151a16")
    square.paste(icon, (0, 0), icon)
    square.resize((180, 180), SMOOTH).save(PUBLIC / "apple-touch-icon.png", optimize=True)
    for language, (lines, below) in CARDS.items():
        card(icon, lines, below, PUBLIC / f"share-{language}.png")


if __name__ == "__main__":
    main()
