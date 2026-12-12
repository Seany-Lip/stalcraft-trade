//! Local Cyrillic PP-OCR recognition (ONNX). Recognition-only — line boxes
//! come from `strip_lines`. Models + `onnxruntime.dll` ship next to the exe.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use stalcraft_trade::geom::Plate;

const REC_H: u32 = 48;
const MAX_W: u32 = 3200;
const EMBEDDED_KEYS: &str = include_str!("../../models/ocr/ppocr_keys.txt");

struct Engine {
    _env: Environment,
    session: Mutex<Session>,
    /// Index 0 = CTC blank; 1.. = dict chars (+ trailing space).
    charset: Vec<char>,
    input_name: String,
}

static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

#[derive(Debug)]
pub enum NnOcrError {
    MissingModel(String),
    Failed(String),
}

pub fn init() {
    let _ = engine();
}

pub fn available() -> bool {
    engine().is_ok()
}

/// Soft plate → Cyrillic text. Empty string on failure (not missing-engine).
pub fn recognize_plate(plate: &Plate) -> Result<String, NnOcrError> {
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
    let mut session = eng
        .session
        .lock()
        .map_err(|_| NnOcrError::Failed("ocr session lock".into()))?;
    let input = Tensor::from_array(shape_and_data).map_err(|e| NnOcrError::Failed(e.to_string()))?;
    let outputs = session
        .run(ort::inputs![eng.input_name.as_str() => input])
        .map_err(|e| NnOcrError::Failed(e.to_string()))?;
    let (shape, data) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| NnOcrError::Failed(e.to_string()))?;
    let dims: Vec<i64> = shape.iter().copied().collect();
    Ok(ctc_decode(data, &dims, &eng.charset))
}

fn engine() -> Result<&'static Engine, &'static String> {
    ENGINE.get_or_init(build_engine).as_ref().map_err(|e| e)
}

fn build_engine() -> Result<Engine, String> {
    let dll = find_ort_dll().ok_or_else(|| {
        "нет onnxruntime.dll рядом с exe (папка runtime/)".to_string()
    })?;
    let model = find_model().ok_or_else(|| {
        "нет модели OCR: models/cyrillic_PP-OCRv5_mobile_rec.onnx".to_string()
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

    let mut builder = Session::builder(&env).map_err(|e| format!("ort session: {e}"))?;
    let session = builder
        .commit_from_file(&model)
        .map_err(|e| format!("ort model {}: {e}", model.display()))?;

    let input_name = session
        .inputs()
        .first()
        .map(|i| i.name().to_string())
        .unwrap_or_else(|| "x".into());

    Ok(Engine {
        _env: env,
        session: Mutex::new(session),
        charset,
        input_name,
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

fn find_model() -> Option<PathBuf> {
    search_asset("cyrillic_PP-OCRv5_mobile_rec.onnx")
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

fn ctc_decode(data: &[f32], shape: &[i64], charset: &[char]) -> String {
    // Model emits [1, T, C] with C=852 (softmax).
    let (t, c, classes_last) = match shape {
        [1, t, c] | [t, c] => (*t as usize, *c as usize, true),
        [1, c, t] if (*c as usize) >= charset.len().saturating_sub(2) => {
            (*t as usize, *c as usize, false)
        }
        [b, t, c] if *b == 1 => (*t as usize, *c as usize, true),
        _ if !data.is_empty() && !charset.is_empty() => {
            let c = charset.len();
            let t = data.len() / c.max(1);
            (t, c, true)
        }
        _ => return String::new(),
    };
    if t == 0 || c == 0 {
        return String::new();
    }
    let mut prev = usize::MAX;
    let mut out = String::new();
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
        if best_i != 0 && best_i != prev {
            if let Some(ch) = charset.get(best_i).copied() {
                if ch != '\0' {
                    out.push(ch);
                }
            }
        }
        prev = best_i;
    }
    out
}
