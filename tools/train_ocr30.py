#!/usr/bin/env python3
"""Train digit CNN, row occupancy net, and a tiny name CRNN for STALCRAFT Trade 3.0."""

from __future__ import annotations

import json
import os
import random
import struct
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps
from torch.utils.data import DataLoader, Dataset

ROOT = Path(__file__).resolve().parents[1]
GOLDEN = ROOT / "testdata" / "golden"
CROPS = ROOT / "target" / "train_crops"
MODELS = ROOT / "models"
MODELS.mkdir(exist_ok=True)

DEVICE = torch.device("cpu")
RNG = random.Random(30)


def load_font(size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for p in (
        "/System/Library/Fonts/Supplemental/Tahoma.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ):
        if os.path.exists(p):
            return ImageFont.truetype(p, size=size)
    return ImageFont.load_default()


# --- digits -----------------------------------------------------------------


class DigitCNN(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.c1 = nn.Conv2d(1, 16, 3, padding=1)
        self.c2 = nn.Conv2d(16, 32, 3, padding=1)
        self.c3 = nn.Conv2d(32, 64, 3, padding=1)
        self.fc = nn.Linear(64, 11)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = F.max_pool2d(F.relu(self.c1(x)), 2)
        x = F.max_pool2d(F.relu(self.c2(x)), 2)
        x = F.relu(self.c3(x))
        x = F.adaptive_avg_pool2d(x, 1).flatten(1)
        return self.fc(x)


def synth_digit(ch: str, light: bool) -> np.ndarray:
    h = RNG.randint(14, 28)
    canvas = Image.new("L", (32, 32), 210 if light else 36)
    draw = ImageDraw.Draw(canvas)
    font = load_font(h)
    fill = 40 if light else 210
    bbox = draw.textbbox((0, 0), ch, font=font)
    tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
    x = (32 - tw) // 2 + RNG.randint(-2, 2)
    y = (32 - th) // 2 + RNG.randint(-2, 2)
    # drop shadow
    draw.text((x + 1, y + 1), ch, font=font, fill=20 if not light else 160)
    draw.text((x, y), ch, font=font, fill=fill)
    if RNG.random() < 0.5:
        canvas = canvas.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.2, 1.1)))
    arr = np.asarray(canvas, dtype=np.float32)
    arr += np.random.normal(0, RNG.uniform(0, 8), arr.shape)
    return np.clip(arr, 0, 255)


def load_real_digits() -> list[tuple[np.ndarray, int]]:
    out = []
    d = CROPS / "digits"
    if not d.exists():
        return out
    for p in d.glob("*.png"):
        ch = p.stem.split("_")[-1]
        if ch == "x":
            label = 10
        elif ch.isdigit():
            label = int(ch)
        else:
            continue
        im = Image.open(p).convert("L").resize((32, 32))
        out.append((np.asarray(im, dtype=np.float32), label))
    return out


class DigitSet(Dataset):
    def __init__(self, n_synth: int = 8000) -> None:
        self.items: list[tuple[np.ndarray, int]] = []
        real = load_real_digits()
        self.items.extend(real)
        # upsample real with flips of polarity / noise
        for arr, lab in real:
            for _ in range(12):
                a = arr.copy()
                if RNG.random() < 0.5:
                    a = 255 - a
                a += np.random.normal(0, 6, a.shape)
                self.items.append((np.clip(a, 0, 255), lab))
        chars = list("0123456789")
        for i in range(n_synth):
            ch = chars[i % 10]
            light = (i // 10) % 2 == 1
            self.items.append((synth_digit(ch, light), int(ch)))
        # reject class: empty / noise / letter crumbs
        for _ in range(n_synth // 8):
            noise = np.random.uniform(20, 80, (32, 32)).astype(np.float32)
            self.items.append((noise, 10))

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, idx: int):
        arr, lab = self.items[idx]
        x = torch.from_numpy(arr / 255.0).unsqueeze(0)
        return x, lab


def export_digit_bin(model: DigitCNN, path: Path) -> None:
    model.eval()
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


def train_digits() -> None:
    ds = DigitSet()
    loader = DataLoader(ds, batch_size=64, shuffle=True)
    model = DigitCNN().to(DEVICE)
    opt = torch.optim.Adam(model.parameters(), lr=1e-3)
    model.train()
    for epoch in range(8):
        total = 0.0
        n = 0
        correct = 0
        for x, y in loader:
            x, y = x.to(DEVICE), y.to(DEVICE)
            opt.zero_grad()
            logits = model(x)
            loss = F.cross_entropy(logits, y)
            loss.backward()
            opt.step()
            total += loss.item() * len(y)
            n += len(y)
            correct += (logits.argmax(1) == y).sum().item()
        print(f"digit epoch {epoch+1}: loss={total/n:.4f} acc={correct/n:.3f} n={n}")
    model.eval()
    dummy = torch.zeros(1, 1, 32, 32)
    onnx_path = MODELS / "digit_cnn.onnx"
    torch.onnx.export(
        model,
        dummy,
        onnx_path,
        input_names=["x"],
        output_names=["logits"],
        opset_version=17,
    )
    export_digit_bin(model, MODELS / "digit_cnn.bin")
    print("wrote", onnx_path)


# --- row occupancy ----------------------------------------------------------


class RowNet(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.c1 = nn.Conv2d(1, 8, 3, padding=1)
        self.c2 = nn.Conv2d(8, 16, 3, padding=1)
        self.head = nn.Conv2d(16, 1, 1)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = F.relu(self.c1(x))
        x = F.max_pool2d(x, 2)
        x = F.relu(self.c2(x))
        x = F.interpolate(x, size=(128, 64), mode="bilinear", align_corners=False)
        return self.head(x).squeeze(1)  # B x 128 x 64 occupancy logits


def strip_sample() -> list[tuple[np.ndarray, np.ndarray]]:
    items = []
    rows_dir = CROPS / "rows"
    if not rows_dir.exists():
        return items
    for img_path in rows_dir.glob("*_strip.png"):
        lab_path = img_path.with_suffix(".txt")
        im = Image.open(img_path).convert("L").resize((64, 128))
        arr = np.asarray(im, dtype=np.float32) / 255.0
        mask = np.zeros((128, 64), dtype=np.float32)
        if lab_path.exists():
            src = Image.open(img_path)
            sw, sh = src.size
            for line in lab_path.read_text().splitlines():
                parts = line.split()
                if len(parts) != 4:
                    continue
                x, y, w, h = map(int, parts)
                y0 = int(y * 128 / max(sh, 1))
                y1 = int((y + h) * 128 / max(sh, 1))
                x0 = int(x * 64 / max(sw, 1))
                x1 = int((x + w) * 64 / max(sw, 1))
                mask[max(0, y0) : min(128, y1 + 1), max(0, x0) : min(64, x1 + 1)] = 1.0
        items.append((arr, mask))
        items.append((1.0 - arr, mask))
    return items


def train_rows() -> None:
    samples = strip_sample()
    if not samples:
        print("no row strips; skip row net")
        return
    model = RowNet().to(DEVICE)
    opt = torch.optim.Adam(model.parameters(), lr=1e-3)
    model.train()
    for epoch in range(12):
        RNG.shuffle(samples)
        total = 0.0
        for arr, mask in samples:
            x = torch.from_numpy(arr).unsqueeze(0).unsqueeze(0)
            y = torch.from_numpy(mask).unsqueeze(0)
            opt.zero_grad()
            logits = model(x)
            loss = F.binary_cross_entropy_with_logits(logits, y)
            loss.backward()
            opt.step()
            total += loss.item()
        print(f"row epoch {epoch+1}: loss={total/len(samples):.4f}")
    model.eval()
    dummy = torch.zeros(1, 1, 128, 64)
    torch.onnx.export(
        model,
        dummy,
        MODELS / "row_det.onnx",
        input_names=["x"],
        output_names=["occ"],
        opset_version=17,
    )
    # compact bin: 3 convs
    with (MODELS / "row_det.bin").open("wb") as f:
        f.write(b"ROWN")
        layers = (model.c1, model.c2, model.head)
        f.write(struct.pack("<I", len(layers)))
        for layer in layers:
            w = layer.weight.detach().cpu().numpy().astype(np.float32)
            b = layer.bias.detach().cpu().numpy().astype(np.float32)
            f.write(struct.pack("<I", w.ndim))
            for d in w.shape:
                f.write(struct.pack("<I", d))
            f.write(w.tobytes())
            f.write(struct.pack("<I", b.shape[0]))
            f.write(b.tobytes())
    print("wrote row_det")


# --- name CRNN --------------------------------------------------------------

CHARS = (
    " 0123456789"
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
    "абвгдеёжзийклмнопрстуфхцчшщъыьэюя"
    "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ"
    "«»\"'()[]-+.,:/\\"
)
CHAR2I = {c: i + 1 for i, c in enumerate(CHARS)}  # 0 = CTC blank


class NameCRNN(nn.Module):
    def __init__(self, nclass: int) -> None:
        super().__init__()
        self.cnn = nn.Sequential(
            nn.Conv2d(1, 32, 3, padding=1),
            nn.ReLU(),
            nn.MaxPool2d(2, 2),
            nn.Conv2d(32, 64, 3, padding=1),
            nn.ReLU(),
            nn.MaxPool2d(2, 2),
            nn.Conv2d(64, 128, 3, padding=1),
            nn.ReLU(),
            nn.MaxPool2d((2, 1), (2, 1)),
        )
        self.rnn = nn.LSTM(128 * 4, 128, num_layers=2, bidirectional=True, batch_first=True)
        self.fc = nn.Linear(256, nclass)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        feat = self.cnn(x)  # B,128,H,W
        b, c, h, w = feat.shape
        feat = feat.permute(0, 3, 1, 2).contiguous().view(b, w, c * h)
        seq, _ = self.rnn(feat)
        return self.fc(seq)  # B,T,C


def render_name(text: str, light: bool) -> np.ndarray:
    h = 32
    w = 256
    im = Image.new("L", (w, h), 205 if light else 38)
    draw = ImageDraw.Draw(im)
    font = load_font(RNG.randint(13, 18))
    fill = 35 if light else 215
    draw.text((4, 6), text[:40], font=font, fill=fill)
    if RNG.random() < 0.4:
        im = im.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.2, 0.9)))
    arr = np.asarray(im, dtype=np.float32) / 255.0
    return arr


def catalog_names() -> list[str]:
    names = []
    for p in (ROOT / "_remote" / "catalog.json", ROOT / "catalog.json"):
        if p.exists():
            try:
                data = json.loads(p.read_text())
            except Exception:
                continue
            if isinstance(data, list):
                for it in data:
                    n = it.get("name")
                    if isinstance(n, dict):
                        n = n.get("ru") or n.get("en")
                    if isinstance(n, str) and n:
                        names.append(n)
            break
    labels = json.loads((GOLDEN / "labels.json").read_text())
    for fr in labels["frames"]:
        for side in ("give", "recv"):
            for row in fr.get(side, []):
                names.append(row["name"])
    # unique
    seen = set()
    out = []
    for n in names:
        if n not in seen:
            seen.add(n)
            out.append(n)
    return out or ["Огромный подарок", "Кисель", "Протоартефакт"]


def encode_label(text: str) -> list[int]:
    ids = []
    for ch in text:
        ids.append(CHAR2I.get(ch, CHAR2I.get(ch.lower(), 1)))
    return ids or [1]


class NameSet(Dataset):
    def __init__(self) -> None:
        self.names = catalog_names()
        self.real = []
        nd = CROPS / "names"
        if nd.exists():
            for p in nd.glob("*.png"):
                t = p.with_suffix(".txt")
                if t.exists():
                    self.real.append((p, t.read_text().strip()))

    def __len__(self) -> int:
        return 2400 + len(self.real) * 4

    def __getitem__(self, idx: int):
        if idx < 2400:
            text = self.names[idx % len(self.names)]
            arr = render_name(text, light=(idx % 2 == 1))
        else:
            p, text = self.real[(idx - 2400) % len(self.real)]
            im = Image.open(p).convert("L").resize((256, 32))
            arr = np.asarray(im, dtype=np.float32) / 255.0
            if RNG.random() < 0.5:
                arr = 1.0 - arr
        x = torch.from_numpy(arr).unsqueeze(0)
        y = torch.tensor(encode_label(text), dtype=torch.long)
        return x, y, len(y)


def collate_name(batch):
    xs, ys, ls = zip(*batch)
    x = torch.stack(xs, 0)
    y = torch.cat(ys, 0)
    l = torch.tensor(ls, dtype=torch.long)
    return x, y, l


def train_names() -> None:
    nclass = len(CHARS) + 1
    ds = NameSet()
    loader = DataLoader(ds, batch_size=16, shuffle=True, collate_fn=collate_name)
    model = NameCRNN(nclass).to(DEVICE)
    opt = torch.optim.Adam(model.parameters(), lr=1e-3)
    ctc = nn.CTCLoss(blank=0, zero_infinity=True)
    model.train()
    for epoch in range(6):
        total = 0.0
        n = 0
        for x, y, lengths in loader:
            opt.zero_grad()
            logits = model(x)  # B,T,C
            logp = logits.log_softmax(2).permute(1, 0, 2)  # T,B,C
            inp_len = torch.full((x.size(0),), logits.size(1), dtype=torch.long)
            loss = ctc(logp, y, inp_len, lengths)
            loss.backward()
            opt.step()
            total += loss.item()
            n += 1
        print(f"name epoch {epoch+1}: loss={total/max(n,1):.4f}")
    model.eval()
    dummy = torch.zeros(1, 1, 32, 256)
    torch.onnx.export(
        model,
        dummy,
        MODELS / "name_rec.onnx",
        input_names=["x"],
        output_names=["logits"],
        dynamic_axes={"x": {0: "b"}, "logits": {0: "b"}},
        opset_version=17,
    )
    (MODELS / "name_rec_keys.txt").write_text("\n".join(CHARS), encoding="utf-8")
    print("wrote name_rec")


def main() -> None:
    torch.manual_seed(30)
    np.random.seed(30)
    train_digits()
    train_rows()
    train_names()


if __name__ == "__main__":
    main()
