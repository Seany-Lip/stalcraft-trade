#!/usr/bin/env python3
"""Rebuild light / gray / blur golden frames without destroying the trade UI."""

from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
FRAMES = ROOT / "testdata" / "golden" / "frames"


def luma(rgb: np.ndarray) -> np.ndarray:
    r = rgb[..., 0].astype(np.float32)
    g = rgb[..., 1].astype(np.float32)
    b = rgb[..., 2].astype(np.float32)
    return (r * 3.0 + g * 6.0 + b) / 10.0


def chroma(rgb: np.ndarray) -> np.ndarray:
    return rgb.max(axis=-1).astype(np.int16) - rgb.min(axis=-1).astype(np.int16)


def ui_mask(rgb: np.ndarray) -> np.ndarray:
    lu = luma(rgb)
    ch = chroma(rgb)
    return (ch <= 16) & (lu >= 14.0) & (lu <= 90.0)


def panel_edge(rgb: np.ndarray) -> int:
    """Left border of the trade window, same rule as geom::find_trade."""
    h, w, _ = rgb.shape
    y0, y1 = h // 5, h * 4 // 5
    max_x = int(w * 0.40) + 16
    gray = []
    for x in range(min(max_x, w)):
        g = n = 0
        for y in range(y0, y1, 2):
            p = rgb[y, x]
            if not ui_mask(p):
                n += 1
                continue
            r = rgb[y, min(x + 3, w - 1)]
            d = rgb[min(y + 3, h - 1), x]
            lp = float(luma(p))
            flat = abs(lp - float(luma(r))) < 10.0 and abs(lp - float(luma(d))) < 10.0
            if flat:
                g += 1
            n += 1
        gray.append(g / max(n, 1))
    run = 12
    for x in range(max(run, 24), min(max_x - run, w - run)):
        if all(v >= 0.90 for v in gray[x : x + run]) and (
            sum(gray[x - run : x]) / run
        ) < 0.82:
            return x
    return int(w * 0.22)


def glyph_mask(rgb: np.ndarray) -> np.ndarray:
    """List text sits above the local world, including dim Discord gifts."""
    lu = luma(rgb)
    ch = chroma(rgb)
    # 9x9 mean via integral image
    pad = np.pad(lu, 4, mode="edge")
    integ = np.pad(pad, ((1, 0), (1, 0)), mode="constant").cumsum(0).cumsum(1)
    h, w = lu.shape
    y0 = np.arange(h)[:, None]
    x0 = np.arange(w)[None, :]
    y1 = y0 + 9
    x1 = x0 + 9
    local = (integ[y1, x1] - integ[y0, x1] - integ[y1, x0] + integ[y0, x0]) / 81.0
    brighter = lu >= local + 16.0
    tinted = (ch >= 36) & (lu >= local + 10.0)
    return brighter | tinted


def make_light(src: Image.Image) -> Image.Image:
    """Flip world polarity: light backdrop, dark list ink. UI panel stays put."""
    rgb = np.array(src.convert("RGB"))
    edge = panel_edge(rgb)
    out = rgb.copy()
    cut = max(edge - 2, 1)
    out[:, :cut] = 255 - rgb[:, :cut]
    return Image.fromarray(out)


def make_gray(src: Image.Image) -> Image.Image:
    rgb = np.array(src.convert("RGB"))
    edge = panel_edge(rgb)
    world = np.zeros(rgb.shape[:2], dtype=bool)
    world[:, : max(edge - 2, 1)] = True
    lu = luma(rgb)
    fog = np.clip(88.0 + lu * 0.45, 70, 170).astype(np.uint8)
    out = rgb.copy()
    for c in range(3):
        mixed = ((rgb[..., c].astype(np.int16) * 3 + fog.astype(np.int16)) // 4).astype(np.uint8)
        out[..., c] = np.where(world, mixed, rgb[..., c])
    return Image.fromarray(out)


def make_blur(src: Image.Image) -> Image.Image:
    return src.convert("RGB").filter(ImageFilter.GaussianBlur(radius=0.95))


def main() -> None:
    jobs = [
        ("native-1920-last.png", "native-1920-last-light.png", make_light),
        ("ultrawide-111.png", "ultrawide-111-light.png", make_light),
        ("discord-t1.png", "discord-t1-light.png", make_light),
        ("native-1080-old05.png", "native-1080-old05-gray.png", make_gray),
        ("native-1920-last.png", "native-1920-last-blur.png", make_blur),
        ("ultrawide-111.png", "ultrawide-111-blur.png", make_blur),
        ("discord-t1.png", "discord-t1-blur.png", make_blur),
    ]
    for src_name, dst_name, fn in jobs:
        src = Image.open(FRAMES / src_name)
        out = fn(src)
        out.save(FRAMES / dst_name)
        print("wrote", dst_name, out.size)


if __name__ == "__main__":
    main()
