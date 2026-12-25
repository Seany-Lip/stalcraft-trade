//! Domain name recognizer for STALCRAFT list rows.
//! Raw RGB/gray crop, height 32, width 256. Catalog snap happens after this.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::geom::{Plate, Rect, RgbImage};

const MAGIC: &[u8; 4] = b"NMRC";
const H: usize = 32;
const W: usize = 256;

struct Layer {
    w: Vec<f32>,
    shape: Vec<usize>,
    b: Vec<f32>,
}

struct Model {
    layers: Vec<Layer>,
    charset: Vec<char>,
}

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

fn model() -> Option<&'static Model> {
    MODEL.get_or_init(load).as_ref()
}

pub fn available() -> bool {
    model().is_some()
}

#[derive(Clone, Debug)]
pub struct NameHit {
    pub text: String,
    pub conf: f32,
}

/// Recognize a list-row name crop. None if the model is missing or the crop is empty.
pub fn recognize_row(img: RgbImage<'_>, rect: Rect) -> Option<NameHit> {
    let plate = crate::geom::rgb_plate(img, rect, H as u32);
    recognize_plate(&plate)
}

pub fn recognize_plate(plate: &Plate) -> Option<NameHit> {
    let m = model()?;
    let x = plate_to_input(plate);
    let logits = forward(m, &x)?;
    let (text, conf) = ctc_decode(&logits, m);
    if text.is_empty() {
        None
    } else {
        Some(NameHit { text, conf })
    }
}

fn plate_to_input(plate: &Plate) -> Vec<f32> {
    let mut gray = vec![0f32; (plate.width * plate.height) as usize];
    for i in 0..gray.len() {
        let p = i * 4;
        gray[i] = (plate.rgba[p] as f32 * 3.0 + plate.rgba[p + 1] as f32 * 6.0 + plate.rgba[p + 2] as f32)
            / 10.0
            / 255.0;
    }
    let mut out = vec![0f32; H * W];
    for y in 0..H {
        let sy = ((y as f32 + 0.5) * plate.height as f32 / H as f32) as u32;
        let sy = sy.min(plate.height.saturating_sub(1));
        for x in 0..W {
            let sx = ((x as f32 + 0.5) * plate.width as f32 / W as f32) as u32;
            let sx = sx.min(plate.width.saturating_sub(1));
            out[y * W + x] = gray[(sy * plate.width + sx) as usize];
        }
    }
    out
}

fn forward(m: &Model, inp: &[f32]) -> Option<Vec<f32>> {
    // conv1 1->32, pool 2
    let mut a = conv2_relu(inp, 1, H, W, &m.layers[0])?;
    a = maxpool2(&a, 32, H, W);
    let h1 = H / 2;
    let w1 = W / 2;
    // conv2 32->64, pool 2
    a = conv2_relu(&a, 32, h1, w1, &m.layers[1])?;
    a = maxpool2(&a, 64, h1, w1);
    let h2 = h1 / 2;
    let w2 = w1 / 2;
    // conv3 64->128, pool (2,1)
    a = conv2_relu(&a, 64, h2, w2, &m.layers[2])?;
    a = maxpool_hw(&a, 128, h2, w2, 2, 1);
    let h3 = h2 / 2;
    let w3 = w2;
    // mean over height → 128 x T
    let mut seq = vec![0f32; 128 * w3];
    for c in 0..128 {
        for t in 0..w3 {
            let mut s = 0f32;
            for y in 0..h3 {
                s += a[c * h3 * w3 + y * w3 + t];
            }
            seq[c * w3 + t] = s / h3.max(1) as f32;
        }
    }
    seq = conv1_relu(&seq, 128, w3, &m.layers[3])?;
    seq = conv1_relu(&seq, 128, w3, &m.layers[4])?;
    // linear per timestep → T * nclass, stored as logits[t * nclass + c]
    let nclass = m.layers[5].shape[0];
    let ic = m.layers[5].shape[1];
    let mut logits = vec![0f32; w3 * nclass];
    for t in 0..w3 {
        let mut feat = vec![0f32; ic];
        for c in 0..ic {
            feat[c] = seq[c * w3 + t];
        }
        let out = linear(&feat, &m.layers[5])?;
        logits[t * nclass..(t + 1) * nclass].copy_from_slice(&out);
    }
    Some(logits)
}

fn ctc_decode(logits: &[f32], m: &Model) -> (String, f32) {
    let nclass = m.charset.len() + 1;
    if nclass == 0 || logits.len() < nclass {
        return (String::new(), 0.0);
    }
    let t_len = logits.len() / nclass;
    let mut text = String::new();
    let mut prev = 0usize;
    let mut conf_acc = 0f32;
    let mut conf_n = 0f32;
    for t in 0..t_len {
        let row = &logits[t * nclass..(t + 1) * nclass];
        let (idx, p) = softmax_argmax(row);
        if idx != 0 && idx != prev {
            if idx - 1 < m.charset.len() {
                text.push(m.charset[idx - 1]);
                conf_acc += p;
                conf_n += 1.0;
            }
        }
        prev = idx;
    }
    let conf = if conf_n > 0.0 { conf_acc / conf_n } else { 0.0 };
    (text.trim().to_string(), conf)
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

fn conv2_relu(inp: &[f32], ic: usize, ih: usize, iw: usize, layer: &Layer) -> Option<Vec<f32>> {
    if layer.shape.len() != 4 {
        return None;
    }
    let oc = layer.shape[0];
    let kh = layer.shape[2];
    let kw = layer.shape[3];
    let pad_h = kh / 2;
    let pad_w = kw / 2;
    let mut out = vec![0f32; oc * ih * iw];
    for o in 0..oc {
        for y in 0..ih {
            for x in 0..iw {
                let mut s = layer.b[o];
                for c in 0..ic {
                    for ky in 0..kh {
                        let iy = y as i32 + ky as i32 - pad_h as i32;
                        if iy < 0 || iy >= ih as i32 {
                            continue;
                        }
                        for kx in 0..kw {
                            let ix = x as i32 + kx as i32 - pad_w as i32;
                            if ix < 0 || ix >= iw as i32 {
                                continue;
                            }
                            let wv = layer.w[((o * ic + c) * kh + ky) * kw + kx];
                            s += wv * inp[c * ih * iw + iy as usize * iw + ix as usize];
                        }
                    }
                }
                out[o * ih * iw + y * iw + x] = s.max(0.0);
            }
        }
    }
    Some(out)
}

fn conv1_relu(inp: &[f32], ic: usize, t: usize, layer: &Layer) -> Option<Vec<f32>> {
    if layer.shape.len() != 3 {
        return None;
    }
    let oc = layer.shape[0];
    let k = layer.shape[2];
    let pad = k / 2;
    let mut out = vec![0f32; oc * t];
    for o in 0..oc {
        for x in 0..t {
            let mut s = layer.b[o];
            for c in 0..ic {
                for kk in 0..k {
                    let ix = x as i32 + kk as i32 - pad as i32;
                    if ix < 0 || ix >= t as i32 {
                        continue;
                    }
                    let wv = layer.w[(o * ic + c) * k + kk];
                    s += wv * inp[c * t + ix as usize];
                }
            }
            out[o * t + x] = s.max(0.0);
        }
    }
    Some(out)
}

fn maxpool2(inp: &[f32], ch: usize, ih: usize, iw: usize) -> Vec<f32> {
    maxpool_hw(inp, ch, ih, iw, 2, 2)
}

fn maxpool_hw(inp: &[f32], ch: usize, ih: usize, iw: usize, ph: usize, pw: usize) -> Vec<f32> {
    let oh = ih / ph;
    let ow = iw / pw;
    let mut out = vec![0f32; ch * oh * ow];
    for c in 0..ch {
        for y in 0..oh {
            for x in 0..ow {
                let mut m = f32::NEG_INFINITY;
                for dy in 0..ph {
                    for dx in 0..pw {
                        let v = inp[c * ih * iw + (y * ph + dy) * iw + (x * pw + dx)];
                        if v > m {
                            m = v;
                        }
                    }
                }
                out[c * oh * ow + y * ow + x] = m;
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
    let bin = find_file("name_rec.bin")?;
    let bytes = std::fs::read(bin).ok()?;
    let layers = parse(&bytes)?;
    let charset = load_charset();
    if charset.len() < 20 {
        return None;
    }
    Some(Model { layers, charset })
}

fn load_charset() -> Vec<char> {
    if let Some(p) = find_file("name_rec_keys.txt") {
        if let Ok(s) = std::fs::read_to_string(p) {
            let chars: Vec<char> = s.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            if chars.len() >= 20 {
                return chars;
            }
        }
    }
    " 0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ\
абвгдеёжзийклмнопрстуфхцчшщъыьэюя\
АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ\
«»\"'()[]-+.,:/\\"
        .chars()
        .collect()
}

fn find_file(name: &str) -> Option<PathBuf> {
    if let Ok(root) = std::env::var("STALCRAFT_TRADE_MODELS") {
        let p = PathBuf::from(root).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut cands = vec![
        PathBuf::from("models").join(name),
        PathBuf::from("models/ocr").join(name),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            cands.push(dir.join("models").join(name));
            cands.push(dir.join(name));
        }
    }
    cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models").join(name));
    cands.into_iter().find(|p| p.is_file())
}

fn parse(bytes: &[u8]) -> Option<Vec<Layer>> {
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
    if layers.len() != 6 {
        return None;
    }
    Some(layers)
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
