#!/usr/bin/env python3
"""Retrain the digit CNN on game-font templates + real golden crops."""

from __future__ import annotations

import ast
import random
import re
import struct
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from PIL import Image, ImageFilter
from torch.utils.data import DataLoader, Dataset

ROOT = Path(__file__).resolve().parents[1]
MODELS = ROOT / "models"
CROPS = ROOT / "target" / "train_crops" / "digits"
RNG = random.Random(7)


class DigitCNN(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.c1 = nn.Conv2d(1, 16, 3, padding=1)
        self.c2 = nn.Conv2d(16, 32, 3, padding=1)
        self.c3 = nn.Conv2d(32, 64, 3, padding=1)
        self.fc = nn.Linear(64, 10)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = F.max_pool2d(F.relu(self.c1(x)), 2)
        x = F.max_pool2d(F.relu(self.c2(x)), 2)
        x = F.relu(self.c3(x))
        x = F.adaptive_avg_pool2d(x, 1).flatten(1)
        return self.fc(x)


def parse_bank() -> list[tuple[str, np.ndarray]]:
    text = (ROOT / "src" / "qty.rs").read_text(encoding="utf-8")
    out = []
    for m in re.finditer(r"\('([0-9x])', \[([0-9, ]+)\]\)", text):
        ch = m.group(1)
        vals = [int(x) for x in m.group(2).split(",") if x.strip()]
        if len(vals) != 54:
            continue
        cell = np.array(vals, dtype=np.float32).reshape(9, 6) / 255.0
        out.append((ch, cell))
    return out


def render_cell(cell: np.ndarray, light: bool) -> np.ndarray:
    img = Image.fromarray((cell * 255).astype(np.uint8), mode="L").resize((18, 27), Image.BILINEAR)
    canvas = Image.new("L", (32, 32), 208 if light else 34)
    # paste centered with jitter
    x = 7 + RNG.randint(-2, 2)
    y = 2 + RNG.randint(-2, 2)
    glyph = img if not light else ImageOps_invert(img)
    canvas.paste(glyph, (x, y))
    if RNG.random() < 0.45:
        canvas = canvas.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.15, 0.9)))
    arr = np.asarray(canvas, dtype=np.float32)
    arr += np.random.normal(0, RNG.uniform(0, 7), arr.shape)
    return np.clip(arr, 0, 255)


def ImageOps_invert(im: Image.Image) -> Image.Image:
    arr = 255 - np.asarray(im, dtype=np.uint8)
    return Image.fromarray(arr, mode="L")


def load_real() -> list[tuple[np.ndarray, int]]:
    items = []
    if not CROPS.exists():
        return items
    for p in CROPS.glob("*.png"):
        ch = p.stem.split("_")[-1]
        if not ch.isdigit():
            continue
        im = Image.open(p).convert("L").resize((32, 32))
        items.append((np.asarray(im, dtype=np.float32), int(ch)))
    return items


class DS(Dataset):
    def __init__(self) -> None:
        self.items: list[tuple[np.ndarray, int]] = []
        real = load_real()
        for arr, lab in real:
            self.items.append((arr, lab))
            for _ in range(40):
                a = arr.copy()
                if RNG.random() < 0.5:
                    a = 255 - a
                if RNG.random() < 0.55:
                    im = Image.fromarray(a.astype(np.uint8), mode="L")
                    im = im.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.1, 1.15)))
                    a = np.asarray(im, dtype=np.float32)
                if RNG.random() < 0.25:
                    im = Image.fromarray(a.astype(np.uint8), mode="L")
                    im = im.resize((28, 28), Image.BILINEAR).resize((32, 32), Image.BILINEAR)
                    a = np.asarray(im, dtype=np.float32)
                a += np.random.normal(0, 5, a.shape)
                # 1px shift
                dy, dx = RNG.randint(-1, 1), RNG.randint(-1, 1)
                a = np.roll(np.roll(a, dy, 0), dx, 1)
                self.items.append((np.clip(a, 0, 255), lab))
        bank = parse_bank()
        digits = [(ch, cell) for ch, cell in bank if ch.isdigit()]
        for i in range(6000):
            ch, cell = digits[i % len(digits)]
            light = (i // len(digits)) % 2 == 1
            self.items.append((render_cell(cell, light), int(ch)))
        print("digit train items", len(self.items), "real", len(real), "bank", len(digits))

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, idx: int):
        arr, lab = self.items[idx]
        x = torch.from_numpy((arr / 255.0).astype(np.float32)).unsqueeze(0)
        return x, lab


def export_bin(model: DigitCNN, path: Path) -> None:
    blobs = []
    for layer in (model.c1, model.c2, model.c3, model.fc):
        w = layer.weight.detach().cpu().numpy().astype(np.float32)
        b = layer.bias.detach().cpu().numpy().astype(np.float32)
        blobs.append((w, b))
    with path.open("wb") as f:
        f.write(b"DGCN")
        f.write(struct.pack("<I", len(blobs)))
        for w, b in blobs:
            f.write(struct.pack("<I", w.ndim))
            for d in w.shape:
                f.write(struct.pack("<I", d))
            f.write(w.tobytes())
            f.write(struct.pack("<I", b.shape[0]))
            f.write(b.tobytes())


def eval_real(model: DigitCNN) -> None:
    real = load_real()
    if not real:
        return
    ok = 0
    model.eval()
    with torch.no_grad():
        for arr, lab in real:
            x = torch.from_numpy((arr / 255.0).astype(np.float32)).view(1, 1, 32, 32)
            pred = int(model(x).argmax(1))
            ok += int(pred == lab)
            if pred != lab:
                print(" miss", lab, "->", pred)
    print(f"real digit acc {ok}/{len(real)} = {ok/len(real):.3f}")


def main() -> None:
    ds = DS()
    loader = DataLoader(ds, batch_size=64, shuffle=True)
    model = DigitCNN()
    opt = torch.optim.Adam(model.parameters(), lr=1e-3)
    for epoch in range(32):
        model.train()
        total = 0.0
        n = 0
        correct = 0
        for x, y in loader:
            opt.zero_grad()
            logits = model(x)
            loss = F.cross_entropy(logits, y)
            loss.backward()
            opt.step()
            total += loss.item() * len(y)
            n += len(y)
            correct += (logits.argmax(1) == y).sum().item()
        print(f"epoch {epoch+1}: loss={total/n:.4f} acc={correct/n:.3f}")
    eval_real(model)
    model.eval()
    dummy = torch.zeros(1, 1, 32, 32)
    torch.onnx.export(model, dummy, MODELS / "digit_cnn.onnx", input_names=["x"], output_names=["logits"], opset_version=17)
    export_bin(model, MODELS / "digit_cnn.bin")
    print("wrote digit_cnn")


if __name__ == "__main__":
    main()
