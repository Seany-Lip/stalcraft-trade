#!/usr/bin/env python3
"""Fine-tune a compact name recognizer on STALCRAFT catalog synth + real crops."""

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
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from torch.utils.data import DataLoader, Dataset

ROOT = Path(__file__).resolve().parents[1]
GOLDEN = ROOT / "testdata" / "golden"
CROPS = ROOT / "target" / "train_crops"
MODELS = ROOT / "models"
MODELS.mkdir(exist_ok=True)
RNG = random.Random(30)

CHARS = (
    " 0123456789"
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
    "абвгдеёжзийклмнопрстуфхцчшщъыьэюя"
    "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ"
    "«»\"'()[]-+.,:/\\"
)
CHAR2I = {c: i + 1 for i, c in enumerate(CHARS)}  # 0 = CTC blank
H, W = 32, 256


def load_font(size: int) -> ImageFont.ImageFont:
    for p in (
        "/System/Library/Fonts/Supplemental/Tahoma.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial Unicode.ttf",
        "/Library/Fonts/Arial.ttf",
    ):
        if os.path.exists(p):
            return ImageFont.truetype(p, size=size)
    return ImageFont.load_default()


class NameCTC(nn.Module):
    def __init__(self, nclass: int) -> None:
        super().__init__()
        self.c1 = nn.Conv2d(1, 32, 3, padding=1)
        self.c2 = nn.Conv2d(32, 64, 3, padding=1)
        self.c3 = nn.Conv2d(64, 128, 3, padding=1)
        self.c4 = nn.Conv1d(128, 128, 3, padding=1)
        self.c5 = nn.Conv1d(128, 128, 3, padding=1)
        self.fc = nn.Linear(128, nclass)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = F.max_pool2d(F.relu(self.c1(x)), 2)
        x = F.max_pool2d(F.relu(self.c2(x)), 2)
        x = F.max_pool2d(F.relu(self.c3(x)), (2, 1))
        x = x.mean(dim=2)  # B,128,T
        x = F.relu(self.c4(x))
        x = F.relu(self.c5(x))
        x = x.permute(0, 2, 1)
        return self.fc(x)


def catalog_names() -> list[str]:
    names: list[str] = []
    listing = ROOT / "_remote" / "listing.json"
    if listing.exists():
        data = json.loads(listing.read_text())
        if isinstance(data, list):
            for it in data:
                n = it.get("name")
                if isinstance(n, dict):
                    lines = n.get("lines") or {}
                    n = lines.get("ru") or lines.get("en") or n.get("ru")
                if isinstance(n, str) and n.strip():
                    names.append(n.strip())
    catalog = ROOT / "_remote" / "catalog.json"
    if catalog.exists():
        data = json.loads(catalog.read_text())
        items = data.get("items") if isinstance(data, dict) else data
        if isinstance(items, list):
            for it in items:
                n = it.get("name") if isinstance(it, dict) else None
                if isinstance(n, str) and n.strip():
                    names.append(n.strip())
    labels = json.loads((GOLDEN / "labels.json").read_text())
    for fr in labels["frames"]:
        if fr.get("split") != "train":
            continue
        for side in ("give", "recv"):
            for row in fr.get(side, []):
                names.append(row["name"])
    seen = set()
    out = []
    for n in names:
        if n not in seen:
            seen.add(n)
            out.append(n)
    return out or ["Огромный подарок", "Кисель"]


def render_name(text: str) -> np.ndarray:
    light = RNG.random() < 0.35
    bg = RNG.randint(188, 220) if light else RNG.randint(22, 48)
    im = Image.new("L", (W, H), bg)
    draw = ImageDraw.Draw(im)
    font = load_font(RNG.randint(13, 18))
    fill = RNG.randint(28, 55) if light else RNG.randint(175, 230)
    # drop shadow
    shadow = 18 if not light else 150
    x = 3 + RNG.randint(0, 4)
    y = 6 + RNG.randint(-2, 2)
    draw.text((x + 1, y + 1), text[:42], font=font, fill=shadow)
    draw.text((x, y), text[:42], font=font, fill=fill)
    if RNG.random() < 0.55:
        im = im.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.15, 1.05)))
    arr = np.asarray(im, dtype=np.float32)
    arr += np.random.normal(0, RNG.uniform(0, 7), arr.shape)
    return np.clip(arr, 0, 255) / 255.0


def load_real(folder: Path) -> list[tuple[np.ndarray, str]]:
    items = []
    if not folder.exists():
        return items
    for p in sorted(folder.glob("*.png")):
        t = p.with_suffix(".txt")
        if not t.exists():
            continue
        im = Image.open(p).convert("L").resize((W, H), Image.BILINEAR)
        arr = np.asarray(im, dtype=np.float32) / 255.0
        items.append((arr, t.read_text(encoding="utf-8").strip()))
    return items


def encode_label(text: str) -> list[int]:
    ids = []
    for ch in text:
        ids.append(CHAR2I.get(ch, CHAR2I.get(ch.lower(), CHAR2I.get(" ", 1))))
    return ids or [1]


class NameSet(Dataset):
    def __init__(self) -> None:
        self.names = catalog_names()
        self.real = load_real(CROPS / "names")
        print("catalog names", len(self.names), "real train crops", len(self.real), flush=True)

    def __len__(self) -> int:
        synth = max(4800, len(self.names) * 2)
        return synth + max(len(self.real), 1) * 32

    def __getitem__(self, idx: int):
        synth = max(4800, len(self.names) * 2)
        if idx < synth or not self.real:
            text = self.names[idx % len(self.names)]
            arr = render_name(text)
        else:
            arr, text = self.real[(idx - synth) % len(self.real)]
            arr = arr.copy()
            if RNG.random() < 0.45:
                arr = 1.0 - arr
            if RNG.random() < 0.4:
                im = Image.fromarray((arr * 255).astype(np.uint8), mode="L")
                im = im.filter(ImageFilter.GaussianBlur(radius=RNG.uniform(0.1, 0.8)))
                arr = np.asarray(im, dtype=np.float32) / 255.0
        x = torch.from_numpy(arr.astype(np.float32)).unsqueeze(0)
        y = torch.tensor(encode_label(text), dtype=torch.long)
        return x, y, len(y), text


def collate(batch):
    xs, ys, ls, texts = zip(*batch)
    return torch.stack(xs, 0), torch.cat(ys, 0), torch.tensor(ls, dtype=torch.long), texts


def ctc_decode(logits: torch.Tensor) -> str:
    ids = logits.argmax(-1).tolist()
    out = []
    prev = 0
    for i in ids:
        if i != 0 and i != prev:
            if 1 <= i <= len(CHARS):
                out.append(CHARS[i - 1])
        prev = i
    return "".join(out).strip()


def eval_split(model: NameCTC, folder: Path) -> float:
    items = load_real(folder)
    if not items:
        return 0.0
    ok = 0
    model.eval()
    with torch.no_grad():
        for arr, text in items:
            x = torch.from_numpy(arr.astype(np.float32)).view(1, 1, H, W)
            pred = ctc_decode(model(x)[0])
            hit = pred == text
            ok += int(hit)
            if not hit:
                print("  miss", repr(text), "->", repr(pred))
    acc = ok / len(items)
    print(f"{folder.name} exact {ok}/{len(items)} = {acc:.3f}")
    return acc


def export_bin(model: NameCTC, path: Path) -> None:
    layers = (model.c1, model.c2, model.c3, model.c4, model.c5, model.fc)
    with path.open("wb") as f:
        f.write(b"NMRC")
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


def main() -> None:
    torch.manual_seed(30)
    np.random.seed(30)
    nclass = len(CHARS) + 1
    ds = NameSet()
    loader = DataLoader(ds, batch_size=24, shuffle=True, collate_fn=collate)
    model = NameCTC(nclass)
    opt = torch.optim.Adam(model.parameters(), lr=1e-3)
    ctc = nn.CTCLoss(blank=0, zero_infinity=True)
    for epoch in range(28):
        model.train()
        total = 0.0
        n = 0
        for x, y, lengths, _ in loader:
            opt.zero_grad()
            logits = model(x)
            logp = logits.log_softmax(2).permute(1, 0, 2)
            inp_len = torch.full((x.size(0),), logits.size(1), dtype=torch.long)
            loss = ctc(logp, y, inp_len, lengths)
            loss.backward()
            opt.step()
            total += loss.item()
            n += 1
        print(f"name epoch {epoch+1}: loss={total/max(n,1):.4f}", flush=True)
        if (epoch + 1) % 7 == 0:
            eval_split(model, CROPS / "names")
    eval_split(model, CROPS / "names")
    eval_split(model, CROPS / "eval_names")
    model.eval()
    dummy = torch.zeros(1, 1, H, W)
    torch.onnx.export(
        model,
        dummy,
        MODELS / "name_rec.onnx",
        input_names=["x"],
        output_names=["logits"],
        opset_version=17,
    )
    export_bin(model, MODELS / "name_rec.bin")
    (MODELS / "name_rec_keys.txt").write_text("\n".join(CHARS), encoding="utf-8")
    print("wrote name_rec")


if __name__ == "__main__":
    main()
