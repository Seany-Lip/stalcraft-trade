use std::sync::atomic::{AtomicBool, AtomicIsize};
use std::sync::{Arc, Condvar, Mutex};

use stalcraft_trade::catalog::Catalog;
use stalcraft_trade::config::Config;
use stalcraft_trade::geom::Rect;
use stalcraft_trade::parse::ParsedLine;
use stalcraft_trade::render::ScreenMode;
use stalcraft_trade::trade::Quote;

pub struct Shared {
    pub cfg: Mutex<Config>,
    pub catalog: Mutex<Option<Arc<Catalog>>>,
    pub scan: AtomicBool,
    pub sync: AtomicBool,
    pub calib: AtomicBool,
    pub quit: AtomicBool,
    /// Ctrl+N: stop grabbing the monitor until toggled or a forced scan.
    pub quiet: AtomicBool,
    pub game: AtomicIsize,
    pub wake: Condvar,
    pub wake_mu: Mutex<()>,
}

impl Shared {
    pub fn new(cfg: Config, catalog: Option<Arc<Catalog>>) -> Self {
        Self {
            cfg: Mutex::new(cfg),
            catalog: Mutex::new(catalog),
            scan: AtomicBool::new(false),
            sync: AtomicBool::new(true),
            calib: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            game: AtomicIsize::new(0),
            wake: Condvar::new(),
            wake_mu: Mutex::new(()),
        }
    }

    pub fn poke(&self) {
        self.wake.notify_all();
    }
}

pub enum Ev {
    Status(String),
    Mode { mode: ScreenMode, status: String },
    Place { origin: (i32, i32), panel: Rect },
    Lines {
        top: Vec<ParsedLine>,
        bottom: Vec<ParsedLine>,
        origin: (i32, i32),
        panel: Rect,
        reading: bool,
    },
    Quote { id: String, quote: Quote },
    Catalog(Arc<Catalog>),
    Icon { id: String, rgba: Arc<[u8]> },
    Shot { rgb: Vec<u8>, w: u32, h: u32, panel: Rect },
    /// Scan progress 0..1 while lines are read; None hides the bar.
    Progress(Option<f32>),
    OcrMissing,
}
