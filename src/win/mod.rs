mod app;
mod auction;
mod capture;
mod gdi;
mod http;
mod msg;
mod nn_ocr;
mod ocr;
mod scan;
mod sync;

pub fn run() -> Result<(), String> {
    if let Err(err) = app::run() {
        app::alert(&err);
        return Err(err);
    }
    Ok(())
}
