//! Tiny digit CNN (0-9 + reject) trained on the trade-list font.
//! Weights live in `models/digit_cnn.bin` (and ONNX next to it for the pack).

use std::path::PathBuf;
use std::sync::OnceLock;

const MAGIC: &[u8; 4] = b"DGCN";

struct Layer {
    w: Vec<f32>,
    shape: Vec<usize>,
    b: Vec<f32>,
}

struct Model {
    layers: Vec<Layer>,
}

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

fn model() -> Option<&'static Model> {
    MODEL.get_or_init(load).as_ref()
}

pub fn available() -> bool {
    model().is_some()
}

/// Classify a 32×32 luma patch. Returns (digit 0-9, confidence).
pub fn classify32(pix: &[u8; 32 * 32]) -> Option<(u8, f32)> {
    let m = model()?;
    let mut x = vec![0f32; 32 * 32];
    for i in 0..32 * 32 {
        x[i] = pix[i] as f32 / 255.0;
    }
    // conv1 1->16
    let mut a = conv_relu(&x, 1, 32, 32, &m.layers[0])?;
    a = maxpool2(&a, 16, 32, 32);
    // conv2 16->32
    a = conv_relu(&a, 16, 16, 16, &m.layers[1])?;
    a = maxpool2(&a, 32, 16, 16);
    // conv3 32->64
    a = conv_relu(&a, 32, 8, 8, &m.layers[2])?;
    // global avg pool
    let mut gap = vec![0f32; 64];
    for c in 0..64 {
        let mut s = 0f32;
        for i in 0..64 {
            s += a[c * 64 + i];
        }
        gap[c] = s / 64.0;
    }
    let logits = linear(&gap, &m.layers[3])?;
    let (cls, conf) = softmax_argmax(&logits);
    Some((cls as u8, conf))
}

fn softmax_argmax(logits: &[f32]) -> (usize, f32) {
    let m = logits.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let mut exp: Vec<f32> = logits.iter().map(|v| (v - m).exp()).collect();
    let s: f32 = exp.iter().sum::<f32>().max(1e-9);
    for v in &mut exp {
        *v /= s;
    }
    let mut best = 0usize;
    for i in 1..exp.len() {
        if exp[i] > exp[best] {
            best = i;
        }
    }
    (best, exp[best])
}

fn conv_relu(inp: &[f32], ic: usize, ih: usize, iw: usize, layer: &Layer) -> Option<Vec<f32>> {
    if layer.shape.len() != 4 {
        return None;
    }
    let oc = layer.shape[0];
    let kh = layer.shape[2];
    let kw = layer.shape[3];
    if layer.shape[1] != ic || kh != 3 || kw != 3 {
        return None;
    }
    let mut out = vec![0f32; oc * ih * iw];
    for o in 0..oc {
        for y in 0..ih {
            for x in 0..iw {
                let mut s = layer.b[o];
                for c in 0..ic {
                    for ky in 0..3 {
                        for kx in 0..3 {
                            let iy = y as i32 + ky as i32 - 1;
                            let ix = x as i32 + kx as i32 - 1;
                            if iy < 0 || ix < 0 || iy >= ih as i32 || ix >= iw as i32 {
                                continue;
                            }
                            let iv = inp[c * ih * iw + iy as usize * iw + ix as usize];
                            let wi = ((o * ic + c) * 3 + ky) * 3 + kx;
                            s += iv * layer.w[wi];
                        }
                    }
                }
                out[o * ih * iw + y * iw + x] = s.max(0.0);
            }
        }
    }
    Some(out)
}

fn maxpool2(inp: &[f32], c: usize, ih: usize, iw: usize) -> Vec<f32> {
    let oh = ih / 2;
    let ow = iw / 2;
    let mut out = vec![0f32; c * oh * ow];
    for ch in 0..c {
        for y in 0..oh {
            for x in 0..ow {
                let mut m = f32::NEG_INFINITY;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let v = inp[ch * ih * iw + (y * 2 + dy) * iw + (x * 2 + dx)];
                        if v > m {
                            m = v;
                        }
                    }
                }
                out[ch * oh * ow + y * ow + x] = m;
            }
        }
    }
    out
}

fn linear(inp: &[f32], layer: &Layer) -> Option<Vec<f32>> {
    if layer.shape.len() != 2 {
        return None;
    }
    let oc = layer.shape[0];
    let ic = layer.shape[1];
    if inp.len() != ic {
        return None;
    }
    let mut out = vec![0f32; oc];
    for o in 0..oc {
        let mut s = layer.b[o];
        for i in 0..ic {
            s += inp[i] * layer.w[o * ic + i];
        }
        out[o] = s;
    }
    Some(out)
}

fn load() -> Option<Model> {
    let path = find_bin()?;
    let bytes = std::fs::read(path).ok()?;
    parse(&bytes)
}

fn find_bin() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("STALCRAFT_TRADE_MODELS") {
        let p = PathBuf::from(root).join("digit_cnn.bin");
        if p.is_file() {
            return Some(p);
        }
    }
    let mut cands = vec![
        PathBuf::from("models/digit_cnn.bin"),
        PathBuf::from("models/ocr/digit_cnn.bin"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            cands.push(dir.join("models").join("digit_cnn.bin"));
            cands.push(dir.join("digit_cnn.bin"));
        }
    }
    // cargo run from crate root / examples
    cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models/digit_cnn.bin"));
    cands.into_iter().find(|p| p.is_file())
}

fn parse(bytes: &[u8]) -> Option<Model> {
    if bytes.len() < 8 || &bytes[0..4] != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    let mut off = 8usize;
    let mut layers = Vec::new();
    for _ in 0..n {
        let ndim = read_u32(bytes, &mut off)? as usize;
        let mut shape = Vec::new();
        let mut count = 1usize;
        for _ in 0..ndim {
            let d = read_u32(bytes, &mut off)? as usize;
            count *= d;
            shape.push(d);
        }
        let w = read_f32s(bytes, &mut off, count)?;
        let bn = read_u32(bytes, &mut off)? as usize;
        let b = read_f32s(bytes, &mut off, bn)?;
        layers.push(Layer { w, shape, b });
    }
    if layers.len() != 4 {
        return None;
    }
    Some(Model { layers })
}

fn read_u32(bytes: &[u8], off: &mut usize) -> Option<u32> {
    let s = bytes.get(*off..*off + 4)?;
    *off += 4;
    Some(u32::from_le_bytes(s.try_into().ok()?))
}

fn read_f32s(bytes: &[u8], off: &mut usize, n: usize) -> Option<Vec<f32>> {
    let nbytes = n * 4;
    let s = bytes.get(*off..*off + nbytes)?;
    *off += nbytes;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let b = s[i * 4..i * 4 + 4].try_into().ok()?;
        out.push(f32::from_le_bytes(b));
    }
    Some(out)
}
