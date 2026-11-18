"""Verify actual rendered sheet boundaries, not just the width formula.

Usage: python scripts/diagnostics/check_mitm_sheet_previews.py PREVIEW_DIRECTORY
Reads only fixed synthetic offscreen frames; requires Pillow; changes no files.
"""
import json
import sys
from pathlib import Path

from PIL import Image


def main():
    directory = Path(sys.argv[1])
    checks = []
    for width, sheet_width in [(700, 360), (1280, 512), (1920, 560), (1000, 400)]:
        path = directory / f"mitm-sheet-width-{width}.png"
        if not path.exists():
            path = path.with_suffix(".bmp")
        with Image.open(path) as source:
            frame = source.convert("RGB")
            assert frame.size == (width, 800), (path.name, frame.size)
            left = width - sheet_width
            # Bottom padding of the base page is also page-colored; an absent
            # or short modal cannot satisfy the darkened-left assertion.
            for y in [frame.height // 2, frame.height - 8]:
                assert frame.getpixel((left + 6, y)) == (240, 237, 242), (path.name, "panel", y)
                assert frame.getpixel((left - 6, y)) != (240, 237, 242), (path.name, "scrim", y)
            checks.append({"window_width": width, "sheet_width": sheet_width, "full_height": True})
    print(json.dumps({"passed": len(checks), "checks": checks}))


if __name__ == "__main__":
    main()
