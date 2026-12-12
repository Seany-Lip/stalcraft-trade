//! Local Cyrillic PP-OCR recognition (ONNX). Recognition-only — line boxes
//! come from `strip_lines`. Models + `onnxruntime.dll` ship next to the exe.
//!
//! Loads **PP-OCRv6 medium** and/or **v5 mobile** (same 850-char dict). Every
//! plate is scored on all loaded engines; the highest-confidence hit wins.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use stalcraft_trade::geom::Plate;

const REC_H: u32 = 48;
const MAX_W: u32 = 3200;
const EMBEDDED_KEYS: &str = include_str!("../../models/ocr/ppocr_keys.txt");

const MODEL_CANDIDATES: &[&str] = &[
    "cyrillic_PP-OCRv6_medium_rec.onnx",
    "cyrillic_PP-OCRv5_mobile_rec.onnx",
];

struct ModelSlot {
    session: Mutex<Session>,
    input_name: String,
    label: String,
}

struct Engine {
    _env: Environment,
    models: Vec<ModelSlot>,
    /// Index 0 = CTC blank; 1.. = dict chars (+ trailing space).
    charset: Vec<char>,
}

static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

#[derive(Debug)]
pub enum NnOcrError {
    MissingModel(String),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct NnHit {
    pub text: String,
    /// Mean peak CTC softmax over non-blank steps (0..1-ish).
    pub conf: f32,
}

pub fn init() {
    let _ = engine();
}

pub fn available() -> bool {
    engine().is_ok()
}

pub fn model_label() -> Option<String> {
    engine().ok().map(|e| {
        e.models
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>()
            .join("+")
    })
}

/// Soft plate → Cyrillic text. Empty string on failure (not missing-engine).
pub fn recognize_plate(plate: &Plate) -> Result<String, NnOcrError> {
    Ok(recognize_plate_scored(plate)?.text)
}

pub fn recognize_plate_scored(plate: &Plate) -> Result<NnHit, NnOcrError> {
    let eng = match engine() {
        Ok(e) => e,
        Err(s) => {
            return Err(if s.contains("model") || s.contains("словарь") || s.contains("onnxruntime") {
                NnOcrError::MissingModel(s.clone())
            } else {
                NnOcrError::Failed(s.clone())
            });
        }
    };
    let (shape_and_data, _w) = preprocess(plate);
    let mut best = NnHit {
        text: String::new(),
        conf: -1.0,
    };
    for slot in &eng.models {
        let mut session = slot
            .session
            .lock()
            .map_err(|_| NnOcrError::Failed("ocr session lock".into()))?;
        let input =
            Tensor::from_array(shape_and_data.clone()).map_err(|e| NnOcrError::Failed(e.to_string()))?;
        let outputs = match session.run(ort::inputs![slot.input_name.as_str() => input]) {
            Ok(o) => o,
            Err(e) => {
                // One bad engine shouldn't kill the other.
                let _ = e;
                continue;
            }
        };
        let (shape, data) = match outputs[0].try_extract_tensor::<f32>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let dims: Vec<i64> = shape.iter().copied().collect();
        let hit = ctc_decode(data, &dims, &eng.charset);
        if hit.text.trim().is_empty() {
            continue;
        }
        // Prefer higher confidence; on a tie prefer the longer Cyrillic run.
        let better = hit.conf > best.conf + 0.02
            || ((hit.conf - best.conf).abs() <= 0.02
                && cyr_count(&hit.text) > cyr_count(&best.text));
        if better {
            best = hit;
        }
    }
    if best.conf < 0.0 {
        best.conf = 0.0;
    }
    Ok(best)
}

fn cyr_count(s: &str) -> usize {
    s.chars()
        .filter(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
        .count()
}

fn engine() -> Result<&'static Engine, &'static String> {
    ENGINE.get_or_init(build_engine).as_ref().map_err(|e| e)
}

fn build_engine() -> Result<Engine, String> {
    let dll = find_ort_dll().ok_or_else(|| {
        "нет onnxruntime.dll рядом с exe (папка runtime/)".to_string()
    })?;
    let charset = load_charset();
    if charset.len() < 100 {
        return Err(format!("словарь OCR слишком короткий ({})", charset.len()));
    }

    let env = ort::init_from(&dll)
        .map_err(|e| format!("не загрузился onnxruntime: {e}"))?
        .with_name("stalcraft-trade-ocr")
        .build()
        .map_err(|e| format!("ort env: {e}"))?;

    let mut models = Vec::new();
    for name in MODEL_CANDIDATES {
        let Some(path) = search_asset(name) else {
            continue;
        };
        let mut builder = Session::builder(&env)
            .map_err(|e| format!("ort session: {e}"))?
            .with_intra_threads(4)
            .map_err(|e| format!("ort intra threads: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("ort inter threads: {e}"))?;
        let session = match builder.commit_from_file(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ocr skip {}: {e}", path.display());
                continue;
            }
        };
        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .unwrap_or_else(|| "x".into());
        models.push(ModelSlot {
            session: Mutex::new(session),
            input_name,
            label: (*name).to_string(),
        });
    }
    if models.is_empty() {
        return Err(
            "нет модели OCR: models/cyrillic_PP-OCRv6_medium_rec.onnx (или v5 mobile)".into(),
        );
    }

    Ok(Engine {
        _env: env,
        models,
        charset,
    })
}

fn load_charset() -> Vec<char> {
    let text = find_keys()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_else(|| EMBEDDED_KEYS.to_string());
    let mut out = Vec::with_capacity(1024);
    out.push('\0'); // CTC blank at index 0
    for line in text.lines() {
        if line == "\\n" {
            out.push('\n');
        } else if line.is_empty() {
            continue;
        } else if let Some(c) = line.chars().next() {
            out.push(c);
        }
    }
    // PP-OCR CTCLabelDecode with use_space_char → trailing space class (852 total).
    out.push(' ');
    out
}

fn find_ort_dll() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ORT_DYLIB_PATH") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for cand in [
        dir.join("runtime").join("onnxruntime.dll"),
        dir.join("onnxruntime.dll"),
    ] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn find_keys() -> Option<PathBuf> {
    search_asset("ppocr_keys.txt")
}

fn search_asset(name: &str) -> Option<PathBuf> {
    if let Ok(root) = std::env::var("STALCRAFT_TRADE_MODELS") {
        let p = PathBuf::from(&root).join(name);
        if p.is_file() {
            return Some(p);
        }
        let p = PathBuf::from(&root).join("ocr").join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for cand in [
        dir.join("models").join(name),
        dir.join("models").join("ocr").join(name),
        dir.join(name),
    ] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    let mut walk = dir.to_path_buf();
    for _ in 0..6 {
        let cand = walk.join("models").join("ocr").join(name);
        if cand.is_file() {
            return Some(cand);
        }
        if !walk.pop() {
            break;
        }
    }
    let _ = Path::new(name);
    None
}

/// Resize to height 48, pad width, BGR NCHW, normalize to [-1, 1].
fn preprocess(plate: &Plate) -> (([usize; 4], Vec<f32>), u32) {
    let src_w = plate.width.max(1);
    let src_h = plate.height.max(1);
    let scale = REC_H as f32 / src_h as f32;
    let content_w = ((src_w as f32 * scale).round() as u32).clamp(8, MAX_W);
    let mut tw = ((content_w + 7) / 8) * 8;
    tw = tw.clamp(8, MAX_W);
    let th = REC_H;
    let plane = (th * tw) as usize;

    let mut bgr = vec![0f32; 3 * plane];
    // White pad → normalized +1.0
    for i in 0..plane {
        bgr[i] = 1.0;
        bgr[plane + i] = 1.0;
        bgr[2 * plane + i] = 1.0;
    }

    for y in 0..th {
        let sy = ((y as f32 + 0.5) * src_h as f32 / th as f32) as u32;
        let sy = sy.min(src_h - 1);
        for x in 0..content_w.min(tw) {
            let sx = ((x as f32 + 0.5) * src_w as f32 / content_w as f32) as u32;
            let sx = sx.min(src_w - 1);
            let pi = ((sy * src_w + sx) * 4) as usize;
            let r = plate.rgba[pi] as f32;
            let g = plate.rgba[pi + 1] as f32;
            let b = plate.rgba[pi + 2] as f32;
            let i = (y * tw + x) as usize;
            // Paddle RecResizeImg: BGR, (v/255 - 0.5) / 0.5
            bgr[i] = (b / 255.0 - 0.5) / 0.5;
            bgr[plane + i] = (g / 255.0 - 0.5) / 0.5;
            bgr[2 * plane + i] = (r / 255.0 - 0.5) / 0.5;
        }
    }
    (([1, 3, th as usize, tw as usize], bgr), tw)
}

fn ctc_decode(data: &[f32], shape: &[i64], charset: &[char]) -> NnHit {
    let (t, c, classes_last) = match shape {
        [1, t, c] | [t, c] => (*t as usize, *c as usize, true),
        [b, t, c] if *b == 1 => (*t as usize, *c as usize, true),
        _ if !data.is_empty() && !charset.is_empty() => {
            let c = charset.len();
            let t = data.len() / c.max(1);
            (t, c, true)
        }
        _ => {
            return NnHit {
                text: String::new(),
                conf: 0.0,
            };
        }
    };
    if t == 0 || c == 0 {
        return NnHit {
            text: String::new(),
            conf: 0.0,
        };
    }
    let mut prev = usize::MAX;
    let mut out = String::new();
    let mut conf_sum = 0f32;
    let mut conf_n = 0u32;
    for ti in 0..t {
        let mut best_i = 0usize;
        let mut best_v = f32::NEG_INFINITY;
        for ci in 0..c {
            let v = if classes_last {
                data[ti * c + ci]
            } else {
                data[ci * t + ti]
            };
            if v > best_v {
                best_v = v;
                best_i = ci;
            }
        }
        let peak = if best_v >= 0.0 && best_v <= 1.0 + 1e-3 {
            best_v
        } else {
            1.0 / (1.0 + (-best_v).exp())
        };
        if best_i != 0 && best_i != prev {
            if let Some(ch) = charset.get(best_i).copied() {
                if ch != '\0' {
                    out.push(ch);
                    conf_sum += peak;
                    conf_n += 1;
                }
            }
        }
        prev = best_i;
    }
    let conf = if conf_n == 0 {
        0.0
    } else {
        conf_sum / conf_n as f32
    };
    NnHit { text: out, conf }
}
