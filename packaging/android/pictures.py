"""The app's icon and its banner on a TV's home screen, from brand/out.

python3 packaging/android/pictures.py <res/drawable folder>   (needs Pillow)
"""

import sys
from pathlib import Path

from PIL import Image

out = Path(sys.argv[1])
brand = Path(__file__).resolve().parents[2] / "brand" / "out"

icon = Image.open(brand / "icons" / "StepStream-icon-1024.png").convert("RGBA")
icon.resize((512, 512), Image.LANCZOS).save(out / "icon.png")

# 16:9, as Android TV wants it; Fire TV shows it the same way.
banner = Image.new("RGBA", (640, 360), (10, 6, 24, 255))
logo = Image.open(brand / "StepStream-logo.png").convert("RGBA")
logo = logo.crop(logo.getbbox())
logo.thumbnail((560, 280), Image.LANCZOS)
banner.alpha_composite(logo, ((640 - logo.width) // 2, (360 - logo.height) // 2))
banner.convert("RGB").save(out / "banner.png")
