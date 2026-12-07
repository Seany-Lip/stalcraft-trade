use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug)]
pub enum OcrError {
    MissingLanguage,
    Failed(#[allow(dead_code)] String),
}

pub fn init() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

pub fn recognize(png: &[u8]) -> Result<String, OcrError> {
    recognize_with(png, engine()?)
}

/// English engine for Latin names / model codes. None when the language pack is absent.
pub fn recognize_en(png: &[u8]) -> Option<String> {
    let lang = Language::CreateLanguage(&HSTRING::from("en-US")).ok()?;
    if !OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
        return None;
    }
    let engine = OcrEngine::TryCreateFromLanguage(&lang).ok()?;
    recognize_with(png, engine).ok()
}

fn recognize_with(png: &[u8], engine: OcrEngine) -> Result<String, OcrError> {
    let bitmap = decode_png(png)?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| OcrError::Failed(e.to_string()))?
        .get()
        .map_err(|e| OcrError::Failed(e.to_string()))?;
    result.Text().map(|t| t.to_string()).map_err(|e| OcrError::Failed(e.to_string()))
}

fn engine() -> Result<OcrEngine, OcrError> {
    let lang = Language::CreateLanguage(&HSTRING::from("ru-RU")).map_err(|e| OcrError::Failed(e.to_string()))?;
    let supported = OcrEngine::IsLanguageSupported(&lang).unwrap_or(false);
    if supported {
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
            return Ok(engine);
        }
    }
    match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(engine) => Ok(engine),
        Err(_) if !supported => Err(OcrError::MissingLanguage),
        Err(e) => Err(OcrError::Failed(e.to_string())),
    }
}

fn decode_png(png: &[u8]) -> Result<windows::Graphics::Imaging::SoftwareBitmap, OcrError> {
    let stream = InMemoryRandomAccessStream::new().map_err(|e| OcrError::Failed(e.to_string()))?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(|e| OcrError::Failed(e.to_string()))?;
    writer.WriteBytes(png).map_err(|e| OcrError::Failed(e.to_string()))?;
    writer
        .StoreAsync()
        .map_err(|e| OcrError::Failed(e.to_string()))?
        .get()
        .map_err(|e| OcrError::Failed(e.to_string()))?;
    writer.DetachStream().map_err(|e| OcrError::Failed(e.to_string()))?;
    stream.Seek(0).map_err(|e| OcrError::Failed(e.to_string()))?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| OcrError::Failed(e.to_string()))?
        .get()
        .map_err(|e| OcrError::Failed(e.to_string()))?;
    decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| OcrError::Failed(e.to_string()))?
        .get()
        .map_err(|e| OcrError::Failed(e.to_string()))
}

pub fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}
