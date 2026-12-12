use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use stalcraft_trade::book_ui::{self, BookCmd, BookKey, BookUi, BookView};
use stalcraft_trade::catalog::Catalog;
use stalcraft_trade::config::{self, Config};
use stalcraft_trade::geom::{Rect, RelRect};
use stalcraft_trade::money;
use stalcraft_trade::paint::{self, point_in};
use stalcraft_trade::parse::ParsedLine;
use stalcraft_trade::render::{self, Hit, Rendered, ScreenMode, ViewModel};
use stalcraft_trade::text::{Fonts, Weight};
use stalcraft_trade::trade::{self, Quote, Section, SideValuation};
use tiny_skia::{Color, Pixmap, PremultipliedColorU8};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_BACK, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, SetWindowLongPtrW, GetWindowRect, LoadCursorW, MessageBoxW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, MB_ICONERROR, MB_OK, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_RBUTTONDOWN, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::capture;
use super::gdi;
use super::http;
use super::msg::{Ev, Shared};
use super::{scan, sync};

static APP: OnceLock<usize> = OnceLock::new();

struct Drag {
    mx: i32,
    my: i32,
    wx: i32,
    wy: i32,
    moved: bool,
}

struct Calib {
    bgra: Vec<u8>,
    w: u32,
    h: u32,
    panel: Rect,
    view_w: i32,
    view_h: i32,
    top: Option<Rect>,
    bottom: Option<Rect>,
    drag: Option<Rect>,
    anchor: Option<(i32, i32)>,
    step: u8,
}

struct App {
    hwnd: HWND,
    book: HWND,
    calib_hwnd: HWND,
    fonts: Fonts,
    cfg: Config,
    cfg_path: PathBuf,
    dir: PathBuf,
    ui: BookUi,
    scale: f32,
    book_scale: f32,
    hidden: bool,
    book_open: bool,
    caret: bool,
    tick: u32,
    scroll: i32,
    view: ViewModel,
    progress: Option<f32>,
    rendered: Option<Rendered>,
    book_view: Option<BookView>,
    quotes: HashMap<String, Quote>,
    icons: HashMap<String, Arc<[u8]>>,
    icon_asked: HashSet<String>,
    catalog: Option<Arc<Catalog>>,
    lines_top: Vec<ParsedLine>,
    lines_bottom: Vec<ParsedLine>,
    mode: ScreenMode,
    status: String,
    clock: String,
    selected: Option<(Section, usize)>,
    game_origin: (i32, i32),
    panel: Option<Rect>,
    drag: Option<Drag>,
    screen_pos: (i32, i32),
    rx: Receiver<Ev>,
    shared: Arc<Shared>,
    icon_tx: Sender<(String, String)>,
    calib: Option<Calib>,
    dirty: bool,
    book_dirty: bool,
    ocr_missing: bool,
    region_applied: String,
}

pub fn run() -> Result<(), String> {
    let dir = config::app_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let log_dir = dir.clone();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(&log_dir);
        let _ = std::fs::write(log_dir.join("crash.txt"), format!("{info}"));
    }));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    log(&dir, "start");
    let cfg_path = dir.join("config.json");
    let cfg = Config::load(&cfg_path);
    let cached = Catalog::load(&dir.join("catalog.json")).ok().map(Arc::new);
    let shared = Arc::new(Shared::new(cfg.clone(), cached.clone()));
    let (tx, rx) = mpsc::channel();
    let (icon_tx, icon_rx) = mpsc::channel();
    scan::spawn(tx.clone(), shared.clone(), icon_tx.clone());
    spawn_sync(tx.clone(), shared.clone(), dir.clone());
    spawn_icons(icon_rx, tx, dir.clone());

    let fonts = load_fonts()?;
    let cut = cfg.cut();
    let mut app = App {
        hwnd: HWND::default(),
        book: HWND::default(),
        calib_hwnd: HWND::default(),
        fonts,
        region_applied: cfg.region_key(),
        cfg,
        cfg_path,
        dir,
        ui: BookUi::default(),
        scale: 1.0,
        book_scale: 1.0,
        hidden: false,
        book_open: false,
        caret: true,
        tick: 0,
        scroll: 0,
        view: ViewModel {
            mode: ScreenMode::NoGame,
            region: String::new(),
            clock: String::new(),
            status: String::new(),
            banner: None,
            give: render::present("", "", "", None, ScreenMode::NoGame, &empty_side(), &empty_side(), None, &HashMap::new(), cut).give,
            recv: render::present("", "", "", None, ScreenMode::NoGame, &empty_side(), &empty_side(), None, &HashMap::new(), cut).recv,
            verdict: stalcraft_trade::render::Verdict::Empty,
            selected: None,
            progress: None,
        },
        progress: None,
        rendered: None,
        book_view: None,
        quotes: HashMap::new(),
        icons: HashMap::new(),
        icon_asked: HashSet::new(),
        catalog: cached,
        lines_top: Vec::new(),
        lines_bottom: Vec::new(),
        mode: ScreenMode::NoGame,
        status: "Ищу окно STALCRAFT".into(),
        clock: clock_now(),
        selected: None,
        game_origin: (0, 0),
        panel: None,
        drag: None,
        screen_pos: (80, 80),
        rx,
        shared,
        icon_tx,
        calib: None,
        dirty: true,
        book_dirty: true,
        ocr_missing: false,
    };
    app.rebuild();
    let app = Box::leak(Box::new(app));
    let _ = APP.set(app as *mut App as usize);
    unsafe {
        app.hwnd = create_window(w!("StalcraftTradeOverlay"), Some(overlay_proc), WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, 80, 80, 420, 220)?;
        app.book = create_window(w!("StalcraftTradeBook"), Some(book_proc), WS_EX_TOPMOST | WS_EX_TOOLWINDOW, 120, 80, 640, 760)?;
        app.calib_hwnd = create_window(w!("StalcraftTradeCalib"), Some(calib_proc), WS_EX_TOPMOST | WS_EX_TOOLWINDOW, 160, 80, 800, 520)?;
        let dpi = GetDpiForWindow(app.hwnd);
        if dpi > 0 {
            app.scale = dpi as f32 / 96.0;
            app.book_scale = app.scale;
        }
        let _ = SetTimer(Some(app.hwnd), 1, 33, None);
        register_hotkeys(app.hwnd);
        let _ = ShowWindow(app.hwnd, SW_SHOWNOACTIVATE);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    app.shared.quit.store(true, Ordering::SeqCst);
    app.shared.poke();
    Ok(())
}

pub fn alert(text: &str) {
    let text = wide(text);
    unsafe {
        let _ = MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Stalcraft Trade"), MB_OK | MB_ICONERROR);
    }
}

fn spawn_sync(tx: Sender<Ev>, shared: Arc<Shared>, dir: PathBuf) {
    std::thread::Builder::new()
        .name("sync".into())
        .spawn(move || loop {
            if shared.quit.load(Ordering::SeqCst) {
                break;
            }
            if shared.sync.swap(false, Ordering::SeqCst) {
                match sync::update(
                    &dir,
                    &|msg| {
                        let _ = tx.send(Ev::Status(msg.to_string()));
                    },
                    &|cat| {
                        if let Ok(mut slot) = shared.catalog.lock() {
                            *slot = Some(cat.clone());
                        }
                        let _ = tx.send(Ev::Catalog(cat));
                    },
                ) {
                    Ok(cat) => {
                        if let Ok(mut slot) = shared.catalog.lock() {
                            *slot = Some(cat.clone());
                        }
                        let _ = tx.send(Ev::Catalog(cat));
                    }
                    Err(err) => {
                        let _ = tx.send(Ev::Status(err));
                    }
                }
            }
            let guard = shared.wake_mu.lock().unwrap_or_else(|e| e.into_inner());
            let _ = shared.wake.wait_timeout(guard, std::time::Duration::from_millis(400));
        })
        .ok();
}

fn spawn_icons(rx: Receiver<(String, String)>, tx: Sender<Ev>, dir: PathBuf) {
    std::thread::Builder::new()
        .name("icons".into())
        .spawn(move || {
            let mut seen = HashSet::new();
            while let Ok((id, icon)) = rx.recv() {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let path = dir.join("icons").join(format!("{id}.png"));
                let bytes = if let Ok(buf) = std::fs::read(&path) {
                    buf
                } else if let Some(buf) = download_icon(&id, &icon) {
                    let _ = std::fs::create_dir_all(dir.join("icons"));
                    let _ = std::fs::write(&path, &buf);
                    buf
                } else {
                    continue;
                };
                if let Some(rgba) = decode_icon(&bytes) {
                    let _ = tx.send(Ev::Icon { id, rgba });
                }
            }
        })
        .ok();
}

fn download_icon(id: &str, icon: &str) -> Option<Vec<u8>> {
    let rel = if icon.is_empty() {
        format!("/icons/{id}.png")
    } else if icon.starts_with('/') {
        icon.to_string()
    } else {
        format!("/{icon}")
    };
    let url = format!("https://raw.githubusercontent.com/EXBO-Studio/stalcraft-database/main/ru{rel}");
    let resp = http::get(&url, &[("User-Agent", "stalcraft-trade")]).ok()?;
    if resp.status == 200 && resp.body.len() > 32 {
        Some(resp.body)
    } else {
        None
    }
}

fn decode_icon(bytes: &[u8]) -> Option<Arc<[u8]>> {
    let img = image::load_from_memory(bytes).ok()?.resize_exact(32, 32, image::imageops::FilterType::Triangle);
    Some(img.to_rgba8().into_raw().into())
}

impl App {
    fn on_timer(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let clock = clock_now();
        if clock != self.clock {
            self.clock = clock;
            self.dirty = true;
        }
        while let Ok(ev) = self.rx.try_recv() {
            self.on_event(ev);
        }
        if self.dirty {
            self.rebuild();
            if self.hidden {
                self.dirty = false;
            } else {
                self.paint_overlay();
            }
        }
        if self.book_open && self.tick % 16 == 0 {
            self.caret = !self.caret;
            self.book_dirty = true;
        }
        if self.book_open && self.book_dirty {
            unsafe {
                let _ = InvalidateRect(Some(self.book), None, false);
            }
        }
        // HWND_TOPMOST on a window that is already topmost does not move it.
        // A focused game stays above that window until we leave the band and
        // re-enter at the top, without taking focus.
        // Quiet (Ctrl+N): no z-order fiddling, no process snapshots, slow timer.
        if !self.shared.quiet.load(Ordering::SeqCst) {
            self.keep_above_game();
        }
        if !self.hidden {
            self.update_click_through();
        }
    }

    fn update_click_through(&self) {
        let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000 != 0;
        let (cx, cy) = cursor_pos();
        let over = unsafe {
            let mut r = std::mem::zeroed();
            GetWindowRect(self.hwnd, &mut r).is_ok() && cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom
        };
        let grab = self.drag.is_some() || (ctrl && over);
        set_click_through(self.hwnd, !grab);
    }

    fn keep_above_game(&self) {
        if self.hidden {
            return;
        }
        // ~10 Hz climb-back over Discord / GeForce / other topmost apps.
        if self.tick % 3 != 0 {
            return;
        }
        let game = capture::find_game(self.cfg.monitor);
        raise_over_game(self.hwnd, game);
        if self.book_open {
            raise_over_game(self.book, game);
        }
    }

    fn on_event(&mut self, ev: Ev) {
        match ev {
            Ev::Status(text) => {
                self.status = text;
                self.dirty = true;
                if self.book_open {
                    self.ui.status = self.status.clone();
                    self.book_dirty = true;
                }
            }
            Ev::Mode { mode, status } => {
                self.mode = mode;
                self.status = status;
                if mode != ScreenMode::Trade {
                    self.lines_top.clear();
                    self.lines_bottom.clear();
                    self.panel = None;
                }
                self.dirty = true;
            }
            Ev::Place { origin, panel } => {
                if self.game_origin != origin || self.panel != Some(panel) {
                    self.game_origin = origin;
                    self.panel = Some(panel);
                    self.dirty = true;
                }
            }
            Ev::Lines { top, bottom, origin, panel, reading, .. } => {
                self.mode = ScreenMode::Trade;
                self.game_origin = origin;
                self.panel = Some(panel);
                if reading && top.is_empty() && bottom.is_empty() {
                    self.status = "Читаю строки".into();
                } else {
                    self.lines_top = top;
                    self.lines_bottom = bottom;
                    self.scroll = 0;
                    self.status = "Считаю цены".into();
                }
                self.dirty = true;
            }
            Ev::Quote { id, quote } => {
                if matches!(quote, Quote::Error(_)) {
                    if let Quote::Error(ref msg) = quote {
                        self.status = msg.clone();
                    }
                }
                self.quotes.insert(id, quote);
                self.dirty = true;
            }
            Ev::Catalog(cat) => {
                self.catalog = Some(cat);
                self.icon_asked.clear();
                self.status = "База предметов обновлена".into();
                self.shared.scan.store(true, Ordering::SeqCst);
                self.shared.poke();
                self.dirty = true;
                self.book_dirty = true;
            }
            Ev::Progress(p) => {
                if self.progress != p {
                    self.progress = p;
                    self.dirty = true;
                }
            }
            Ev::Icon { id, rgba } => {
                self.icons.insert(id, rgba);
                self.dirty = true;
            }
            Ev::Shot { rgb, w, h, panel } => self.open_calib(rgb, w, h, panel),
            Ev::OcrMissing => {
                self.ocr_missing = true;
                self.status = "Нет модели OCR (models/ + runtime/onnxruntime.dll)".into();
                self.dirty = true;
            }
        }
    }

    fn rebuild(&mut self) {
        if self.mode == ScreenMode::Trade {
            let pending_before = self.view.give.rows.len() + self.view.recv.rows.len();
            let _ = pending_before;
        }
        let api = self.cfg.api_ready();
        let cat = self.catalog.as_deref();
        let top = trade::valuate(&self.lines_top, cat, &self.cfg.aliases, &self.cfg.overrides, &self.quotes, api);
        let bottom = trade::valuate(&self.lines_bottom, cat, &self.cfg.aliases, &self.cfg.overrides, &self.quotes, api);
        let (give, recv) = if self.cfg.top_is_yours { (top, bottom) } else { (bottom, top) };
        if self.mode == ScreenMode::Trade && give.pending + recv.pending == 0 && (self.status == "Считаю цены" || self.status == "Читаю строки") {
            self.status = "Аукцион обновлён".into();
        }
        self.view = render::present(
            &self.cfg.region_key(),
            &self.clock,
            &self.status,
            self.banner(),
            self.mode,
            &give,
            &recv,
            self.selected,
            &self.icons,
            self.cfg.cut(),
        );
        self.view.progress = self.progress;
        self.queue_icons();
    }

    fn banner(&self) -> Option<String> {
        if self.ocr_missing {
            return Some("Нет модели OCR: рядом с exe нужны папки models/ и runtime/onnxruntime.dll".into());
        }
        if self.catalog.as_ref().map(|c| c.partial).unwrap_or(false) {
            return Some("База предметов ещё неполная, докачивается".into());
        }
        None
    }

    fn queue_icons(&mut self) {
        let Some(cat) = self.catalog.clone() else {
            return;
        };
        let ids: Vec<(String, String)> = self
            .view
            .give
            .rows
            .iter()
            .chain(self.view.recv.rows.iter())
            .filter_map(|row| {
                let id = row.item_id.clone()?;
                if self.icons.contains_key(&id) || !self.icon_asked.insert(id.clone()) {
                    return None;
                }
                let icon = cat.get(&id).map(|it| it.icon.clone()).unwrap_or_default();
                Some((id, icon))
            })
            .collect();
        for (id, icon) in ids {
            let _ = self.icon_tx.send((id, icon));
        }
    }

    fn paint_overlay(&mut self) {
        let max_h = self.work_height() * 0.86;
        let overflow = render::content_overflow(&self.view, self.scale, max_h);
        self.scroll = self.scroll.clamp(0, overflow.max(0));
        let rendered = render::render_overlay(&mut self.fonts, &self.view, self.scale, self.scroll, max_h);
        let w = rendered.pixmap.width();
        let h = rendered.pixmap.height();
        let (x, y) = if self.drag.is_some() {
            self.screen_pos
        } else {
            self.desired_origin(w as i32)
        };
        self.screen_pos = (x, y);
        unsafe {
            gdi::present_layered(self.hwnd, x, y, rendered.pixmap.data(), w, h);
        }
        self.rendered = Some(rendered);
        self.dirty = false;
    }

    /// Magnetised to the right edge of the game's monitor with small margins.
    /// A dragged position only keeps its vertical offset.
    fn desired_origin(&self, card_w: i32) -> (i32, i32) {
        let (ml, mt, mr, mb) = self.game_monitor_work();
        let x = (mr - card_w - 12).max(ml + 8);
        let mut y = mt + 12;
        if self.cfg.user_placed && self.panel.is_some() {
            if let Some((_, ay)) = self.cfg.anchor {
                y = (self.game_origin.1 + ay).clamp(mt + 4, (mb - 80).max(mt + 4));
            }
        }
        (x, y)
    }

    fn game_monitor_work(&self) -> (i32, i32, i32, i32) {
        if let Some(work) = capture::preferred_monitor_work(self.cfg.monitor) {
            return work;
        }
        if let Some(work) = capture::monitor_work_at(self.game_origin.0 + 32, self.game_origin.1 + 32) {
            return work;
        }
        unsafe {
            let pt = POINT {
                x: self.game_origin.0 + 32,
                y: self.game_origin.1 + 32,
            };
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut info).as_bool() {
                return (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom);
            }
        }
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        (0, 0, w, h)
    }

    fn monitor_label(&self) -> String {
        self.cfg.monitor_label(capture::list_monitors().len().max(1))
    }

    fn work_height(&self) -> f32 {
        unsafe {
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut info).as_bool() {
                return (info.rcWork.bottom - info.rcWork.top) as f32;
            }
        }
        900.0
    }

    fn on_hotkey(&mut self, id: usize) {
        match id {
            1 => {
                if self.shared.quiet.load(Ordering::SeqCst) {
                    self.set_quiet(false);
                }
                self.hidden = false;
                unsafe { let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE); }
                self.shared.scan.store(true, Ordering::SeqCst);
                self.shared.poke();
                self.status = "Сканирую".into();
                self.dirty = true;
            }
            2 => {
                if self.book_open {
                    self.close_book();
                } else {
                    let (alias, id) = self.selected_target();
                    self.open_book(alias, id);
                }
            }
            3 => self.toggle_quiet(), // H: hide overlay + sleep scan / cut load
            4 => self.begin_calib(),
            5 => self.quit(),
            6 => self.copy_price_to_clipboard(), // R: copy price digits
            _ => {}
        }
    }

    /// Ctrl+Shift+R — selected unit/sum, else «можно дать» for their items. Digits only.
    fn copy_price_to_clipboard(&mut self) {
        if self.shared.quiet.load(Ordering::SeqCst) {
            self.set_quiet(false);
        }
        self.hidden = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        let api = self.cfg.api_ready();
        let cat = self.catalog.as_deref();
        let top = trade::valuate(
            &self.lines_top,
            cat,
            &self.cfg.aliases,
            &self.cfg.overrides,
            &self.quotes,
            api,
        );
        let bottom = trade::valuate(
            &self.lines_bottom,
            cat,
            &self.cfg.aliases,
            &self.cfg.overrides,
            &self.quotes,
            api,
        );
        let (give, recv) = if self.cfg.top_is_yours {
            (top, bottom)
        } else {
            (bottom, top)
        };
        let Some(rub) = render::clipboard_price_rub(&give, &recv, self.selected, self.cfg.cut()) else {
            self.status = "нечего копировать — сначала Ctrl+Shift+E".into();
            self.dirty = true;
            return;
        };
        let text = rub.to_string();
        if set_clipboard_text(self.hwnd, &text) {
            self.status = format!("в буфере {} руб.", money::format_num(rub));
        } else {
            self.status = "не удалось записать буфер обмена".into();
        }
        self.dirty = true;
    }

    fn toggle_quiet(&mut self) {
        let next = !self.shared.quiet.load(Ordering::SeqCst);
        self.set_quiet(next);
    }

    /// Quiet = overlay hidden + scan thread asleep + slow timer, nothing touches the game.
    fn set_quiet(&mut self, next: bool) {
        self.shared.quiet.store(next, Ordering::SeqCst);
        self.progress = None;
        self.hidden = next;
        unsafe {
            let _ = SetTimer(Some(self.hwnd), 1, if next { 250 } else { 33 }, None);
            let _ = ShowWindow(self.hwnd, if next { SW_HIDE } else { SW_SHOWNOACTIVATE });
            if next {
                let _ = ShowWindow(self.book, SW_HIDE);
            }
        }
        if next {
            self.book_open = false;
            self.status = "скрыто — скан усыплён (Ctrl+Shift+H)".into();
        } else {
            self.status = "оверлей снова на экране".into();
            self.shared.scan.store(true, Ordering::SeqCst);
        }
        self.dirty = true;
        self.shared.poke();
    }

    fn quit(&mut self) {
        self.shared.quit.store(true, Ordering::SeqCst);
        self.shared.poke();
        unsafe {
            for id in 1..=7i32 {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
            PostQuitMessage(0);
        }
    }

    fn selected_target(&self) -> (Option<String>, Option<String>) {
        let Some((section, index)) = self.selected else {
            return (None, None);
        };
        let rows = match section {
            Section::Give => &self.view.give.rows,
            Section::Recv => &self.view.recv.rows,
        };
        rows.get(index).map(|row| (Some(row.alias.clone()), row.item_id.clone())).unwrap_or((None, None))
    }

    fn open_book(&mut self, alias: Option<String>, id: Option<String>) {
        self.ui.open_for(alias, id);
        self.ui.load_fees(&self.cfg);
        if self.ui.status.is_empty() && !self.cfg.api_ready() {
            self.ui.status = "Цены идут с открытого аукциона. Свой ключ EXBO необязателен.".into();
        }
        self.book_open = true;
        self.book_dirty = true;
        self.caret = true;
        let mon_label = self.monitor_label();
        let view = book_ui::render_book(
            &mut self.fonts,
            &mut self.ui,
            &self.cfg,
            self.catalog.as_deref(),
            self.book_scale,
            true,
            &mon_label,
        );
        let w = view.width as i32;
        let h = view.height as i32;
        self.book_view = Some(view);
        let (ml, mt, mr, mb) = self.game_monitor_work();
        let x = ml + ((mr - ml) - w).max(0) / 2;
        let y = mt + ((mb - mt) - h).max(0) / 2;
        unsafe {
            let _ = SetWindowPos(self.book, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW);
            let _ = ShowWindow(self.book, SW_SHOW);
            let _ = SetForegroundWindow(self.book);
            let _ = SetFocus(Some(self.book));
        }
    }

    fn close_book(&mut self) {
        self.book_open = false;
        unsafe {
            let _ = ShowWindow(self.book, SW_HIDE);
            let bits = self.shared.game.load(Ordering::SeqCst);
            if bits != 0 {
                let _ = SetForegroundWindow(capture::hwnd_from(bits));
            }
        }
    }

    fn begin_calib(&mut self) {
        self.status = "Снимаю кадр для рамки".into();
        self.dirty = true;
        self.shared.calib.store(true, Ordering::SeqCst);
        self.shared.scan.store(true, Ordering::SeqCst);
        self.shared.poke();
    }

    fn apply_book(&mut self, cmd: BookCmd) {
        match cmd {
            BookCmd::None => self.book_dirty = true,
            BookCmd::Close => self.close_book(),
            BookCmd::Save => {
                if self.cfg.region_key() != self.region_applied {
                    self.quotes.clear();
                    self.region_applied = self.cfg.region_key();
                }
                self.persist();
                self.dirty = true;
                self.book_dirty = true;
                self.shared.scan.store(true, Ordering::SeqCst);
                self.shared.poke();
            }
            BookCmd::Sync => {
                self.ui.status = "Качаю базу предметов…".into();
                self.book_dirty = true;
                self.shared.sync.store(true, Ordering::SeqCst);
                self.shared.poke();
            }
            BookCmd::Calib => self.begin_calib(),
            BookCmd::CycleMonitor => {
                let n = capture::list_monitors().len().max(1);
                self.cfg.cycle_monitor(n);
                self.ui.status = self.monitor_label();
                self.persist();
                self.dirty = true;
                self.book_dirty = true;
            }
        }
    }

    fn persist(&mut self) {
        if let Err(err) = self.cfg.save(&self.cfg_path) {
            self.ui.status = format!("не сохранилось: {err}");
            log(&self.dir, &self.ui.status);
        }
        if let Ok(mut cfg) = self.shared.cfg.lock() {
            *cfg = self.cfg.clone();
        }
    }

    fn on_overlay_down(&mut self) {
        let (mx, my) = cursor_pos();
        let (wx, wy) = self.screen_pos;
        self.drag = Some(Drag { mx, my, wx, wy, moved: false });
        unsafe { let _ = SetCapture(self.hwnd); }
    }

    fn on_overlay_move(&mut self) {
        let (ml, _mt, mr, _mb) = self.game_monitor_work();
        let cw = self.rendered.as_ref().map(|r| r.pixmap.width() as i32).unwrap_or(420);
        let dock = (mr - cw - 12).max(ml + 8);
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let (mx, my) = cursor_pos();
        let dx = mx - drag.mx;
        let dy = my - drag.my;
        if dx.abs() + dy.abs() < 4 {
            return;
        }
        drag.moved = true;
        let mut x = drag.wx + dx;
        if (x - dock).abs() < 120 {
            x = dock;
        }
        let y = drag.wy + dy;
        self.screen_pos = (x, y);
        if let Some(rendered) = &self.rendered {
            unsafe {
                gdi::present_layered(self.hwnd, x, y, rendered.pixmap.data(), rendered.pixmap.width(), rendered.pixmap.height());
            }
        }
    }

    fn on_overlay_up(&mut self, x: f32, y: f32) {
        unsafe { let _ = ReleaseCapture(); }
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.moved {
            if self.panel.is_some() {
                self.cfg.user_placed = true;
                self.cfg.anchor = Some((self.screen_pos.0 - self.game_origin.0, self.screen_pos.1 - self.game_origin.1));
                self.persist();
            }
            return;
        }
        if let Some((section, index)) = self.row_at(x, y) {
            self.selected = Some((section, index));
            self.dirty = true;
        }
    }

    fn row_at(&self, x: f32, y: f32) -> Option<(Section, usize)> {
        let rendered = self.rendered.as_ref()?;
        for hit in rendered.hits.iter().rev() {
            if let Hit::Row { section, index, rect } = hit {
                if point_in(x, y, *rect) {
                    return Some((*section, *index));
                }
            }
        }
        None
    }

    fn on_wheel(&mut self, delta: i32) {
        self.scroll = (self.scroll - delta).max(0);
        self.dirty = true;
    }

    fn hit_overlay(&self, x: f32, y: f32) -> bool {
        let Some(rendered) = &self.rendered else {
            return true;
        };
        point_in(x, y, [rendered.panel_x, rendered.panel_y, rendered.panel_w, rendered.panel_h])
    }

    fn open_calib(&mut self, rgb: Vec<u8>, w: u32, h: u32, panel: Rect) {
        let max_w = 1040.0f32;
        let max_h = 680.0f32;
        let fit = (max_w / w as f32).min(max_h / h as f32).min(1.0);
        let view_w = ((w as f32) * fit).round().max(1.0) as i32;
        let view_h = ((h as f32) * fit).round().max(1.0) as i32;
        self.calib = Some(Calib {
            bgra: rgb_to_bgra(&rgb),
            w,
            h,
            panel,
            view_w,
            view_h,
            top: None,
            bottom: None,
            drag: None,
            anchor: None,
            step: 0,
        });
        unsafe {
            let _ = SetWindowPos(self.calib_hwnd, Some(HWND_TOPMOST), 40, 40, view_w, view_h + 56, SWP_SHOWWINDOW);
            let _ = ShowWindow(self.calib_hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.calib_hwnd);
            let _ = InvalidateRect(Some(self.calib_hwnd), None, false);
        }
    }

    fn paint_calib(&mut self) {
        let Some(calib) = &self.calib else {
            unsafe { gdi::paint_pixmap(self.calib_hwnd, &[], 0, 0); }
            return;
        };
        let pixmap = calib_pixmap(&mut self.fonts, calib);
        unsafe {
            gdi::paint_pixmap(self.calib_hwnd, pixmap.data(), pixmap.width(), pixmap.height());
        }
    }

    fn calib_down(&mut self, x: f32, y: f32) {
        let Some(calib) = self.calib.as_mut() else {
            return;
        };
        if let Some((ix, iy)) = calib_point(calib, x, y) {
            calib.anchor = Some((ix, iy));
            calib.drag = Some(Rect { x: ix, y: iy, w: 1, h: 1 });
        }
    }

    fn calib_move(&mut self, x: f32, y: f32) {
        let Some(calib) = self.calib.as_mut() else {
            return;
        };
        let Some((ax, ay)) = calib.anchor else {
            return;
        };
        let Some((ix, iy)) = calib_point(calib, x, y) else {
            return;
        };
        calib.drag = Some(norm_rect(ax, ay, ix, iy));
    }

    fn calib_up(&mut self) {
        let Some(calib) = self.calib.as_mut() else {
            return;
        };
        let Some(rect) = calib.drag.take() else {
            return;
        };
        calib.anchor = None;
        if rect.w < 8 || rect.h < 8 {
            return;
        }
        if calib.step == 0 {
            calib.top = Some(rect);
            calib.step = 1;
            return;
        }
        calib.bottom = Some(rect);
        let panel = calib.panel;
        let top = calib.top;
        let bottom = Some(rect);
        self.finish_calib(panel, top, bottom);
    }

    fn finish_calib(&mut self, panel: Rect, top: Option<Rect>, bottom: Option<Rect>) {
        if let Some(top) = top {
            self.cfg.manual_top = Some(RelRect::from_abs(panel, top));
        }
        if let Some(bottom) = bottom {
            self.cfg.manual_bottom = Some(RelRect::from_abs(panel, bottom));
        }
        self.cfg.auto_lines = false;
        self.persist();
        self.calib = None;
        unsafe { let _ = ShowWindow(self.calib_hwnd, SW_HIDE); }
        self.status = "Рамки списков сохранены".into();
        self.dirty = true;
        self.shared.scan.store(true, Ordering::SeqCst);
        self.shared.poke();
        if self.book_open {
            self.ui.status = self.status.clone();
            self.book_dirty = true;
        }
    }

    fn calib_reset(&mut self) {
        if let Some(calib) = self.calib.as_mut() {
            calib.drag = None;
            calib.anchor = None;
            if calib.step == 1 && calib.bottom.is_none() {
                calib.top = None;
                calib.step = 0;
            } else {
                calib.bottom = None;
            }
        }
    }

    fn close_calib(&mut self) {
        self.calib = None;
        unsafe { let _ = ShowWindow(self.calib_hwnd, SW_HIDE); }
    }

    fn book_char(&mut self, ch: char) {
        let cmd = book_ui::on_key(&mut self.ui, BookKey::Char(ch), &mut self.cfg, self.catalog.as_deref());
        self.apply_book(cmd);
    }

    fn book_key(&mut self, key: BookKey) {
        let cmd = book_ui::on_key(&mut self.ui, key, &mut self.cfg, self.catalog.as_deref());
        self.apply_book(cmd);
    }

    fn book_click(&mut self, x: f32, y: f32) {
        let cmd = book_ui::on_click(&mut self.ui, x, y, &mut self.cfg, self.catalog.as_deref());
        self.apply_book(cmd);
    }

    fn book_wheel(&mut self, x: f32, y: f32, delta: i32) {
        book_ui::on_wheel(&mut self.ui, x, y, delta);
        self.book_dirty = true;
    }

    fn paint_book(&mut self) {
        let label = self.monitor_label();
        let view = book_ui::render_book(
            &mut self.fonts,
            &mut self.ui,
            &self.cfg,
            self.catalog.as_deref(),
            self.book_scale,
            self.caret,
            &label,
        );
        unsafe {
            gdi::paint_pixmap(self.book, view.pixmap.data(), view.pixmap.width(), view.pixmap.height());
        }
        self.book_view = Some(view);
        self.book_dirty = false;
    }
}

fn calib_pixmap(fonts: &mut Fonts, calib: &Calib) -> Pixmap {
    let w = calib.view_w.max(1) as u32;
    let h = (calib.view_h + 56).max(1) as u32;
    let mut pixmap = Pixmap::new(w, h).unwrap_or_else(|| Pixmap::new(8, 8).expect("pixmap"));
    pixmap.fill(Color::from_rgba8(14, 17, 22, 255));
    if calib.w > 0 && calib.h > 0 && calib.bgra.len() >= (calib.w * calib.h * 4) as usize {
        let pixels = pixmap.pixels_mut();
        for y in 0..calib.view_h {
            let sy = (y as u32 * calib.h) / calib.view_h.max(1) as u32;
            for x in 0..calib.view_w {
                let sx = (x as u32 * calib.w) / calib.view_w.max(1) as u32;
                let i = ((sy * calib.w + sx) * 4) as usize;
                if let Some(color) = PremultipliedColorU8::from_rgba(calib.bgra[i + 2], calib.bgra[i + 1], calib.bgra[i], 255) {
                    pixels[(y as u32 * w + x as u32) as usize] = color;
                }
            }
        }
    }
    if let Some(rect) = calib.top {
        stroke_mapped(&mut pixmap, calib, rect, paint::GOOD);
    }
    if let Some(rect) = calib.bottom {
        stroke_mapped(&mut pixmap, calib, rect, paint::GOLD);
    }
    if let Some(rect) = calib.drag {
        stroke_mapped(&mut pixmap, calib, rect, paint::TEXT);
    }
    let text = if calib.step == 0 {
        "Выделите верхний список слева. Esc — отмена"
    } else {
        "Выделите нижний список. ПКМ — заново, Esc — отмена"
    };
    fonts.draw(&mut pixmap, Weight::Semibold, 16.0, paint::TEXT, 16.0, calib.view_h as f32 + 34.0, text);
    pixmap
}

fn stroke_mapped(pixmap: &mut Pixmap, calib: &Calib, rect: Rect, color: [u8; 4]) {
    let x = rect.x as f32 * calib.view_w as f32 / calib.w.max(1) as f32;
    let y = rect.y as f32 * calib.view_h as f32 / calib.h.max(1) as f32;
    let w = rect.w as f32 * calib.view_w as f32 / calib.w.max(1) as f32;
    let h = rect.h as f32 * calib.view_h as f32 / calib.h.max(1) as f32;
    paint::stroke_round(pixmap, x, y, w.max(1.0), h.max(1.0), 2.0, 2.0, color);
}

fn calib_point(calib: &Calib, x: f32, y: f32) -> Option<(i32, i32)> {
    if x < 0.0 || y < 0.0 || x >= calib.view_w as f32 || y >= calib.view_h as f32 {
        return None;
    }
    let ix = (x * calib.w as f32 / calib.view_w.max(1) as f32) as i32;
    let iy = (y * calib.h as f32 / calib.view_h.max(1) as f32) as i32;
    Some((ix.clamp(0, calib.w as i32 - 1), iy.clamp(0, calib.h as i32 - 1)))
}

fn norm_rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    let x = x0.min(x1);
    let y = y0.min(y1);
    Rect { x, y, w: (x0 - x1).abs().max(1), h: (y0 - y1).abs().max(1) }
}

fn rgb_to_bgra(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for px in rgb.chunks_exact(3) {
        out.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    out
}

fn empty_side() -> SideValuation {
    SideValuation { rows: Vec::new(), known_total: 0, missing: 0, pending: 0 }
}

fn app() -> &'static mut App {
    unsafe { &mut *(APP.get().copied().unwrap_or(0) as *mut App) }
}

fn app_ready() -> bool {
    APP.get().is_some()
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if !app_ready() || msg == WM_DESTROY {
        if msg == WM_DESTROY && app_ready() {
            app().shared.quit.store(true, Ordering::SeqCst);
            app().shared.poke();
            PostQuitMessage(0);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = app();
    match msg {
        WM_TIMER => {
            app.on_timer();
            LRESULT(0)
        }
        WM_HOTKEY => {
            app.on_hotkey(wparam.0);
            LRESULT(0)
        }
        WM_CLOSE => {
            app.quit();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            app.on_overlay_down();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            app.on_overlay_move();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lparam);
            app.on_overlay_up(x, y);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = lp_xy(lparam);
            if let Some((section, index)) = app.row_at(x, y) {
                app.selected = Some((section, index));
                let (alias, id) = app.selected_target();
                app.open_book(alias, id);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
            app.on_wheel(delta);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let (sx, sy) = lp_xy(lparam);
            let mut pt = POINT { x: sx as i32, y: sy as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            if app.hit_overlay(pt.x as f32, pt.y as f32) {
                LRESULT(1)
            } else {
                LRESULT(-1)
            }
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xffff) as u32;
            if dpi > 0 {
                app.scale = dpi as f32 / 96.0;
                app.book_scale = app.scale;
                app.dirty = true;
                app.book_dirty = true;
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn book_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if !app_ready() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = app();
    match msg {
        WM_PAINT => {
            app.paint_book();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lparam);
            app.book_click(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let (sx, sy) = lp_xy(lparam);
            let mut pt = POINT { x: sx as i32, y: sy as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            let delta = ((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
            app.book_wheel(pt.x as f32, pt.y as f32, delta);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                app.close_book();
            } else if vk == VK_BACK.0 {
                app.book_key(BookKey::Backspace);
            } else if vk == VK_DELETE.0 {
                app.book_key(BookKey::Delete);
            } else if vk == VK_LEFT.0 {
                app.book_key(BookKey::Left);
            } else if vk == VK_RIGHT.0 {
                app.book_key(BookKey::Right);
            } else if vk == VK_TAB.0 {
                app.book_key(BookKey::Tab);
            } else if vk == VK_RETURN.0 {
                app.book_key(BookKey::Enter);
            } else if vk == VK_V.0 && control_down() {
                if let Some(text) = clipboard_text(hwnd) {
                    app.book_key(BookKey::Paste(text));
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    app.book_char(ch);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            app.close_book();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn calib_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if !app_ready() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = app();
    match msg {
        WM_PAINT => {
            app.paint_calib();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lparam);
            app.calib_down(x, y);
            let _ = SetCapture(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lparam);
            app.calib_move(x, y);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            app.calib_up();
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            app.calib_reset();
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if (wparam.0 as u16) == VK_ESCAPE.0 {
                app.close_calib();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            app.close_calib();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ex_topmost(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

fn raise_over_game(overlay: HWND, game: Option<HWND>) {
    // Never touch the game's z-order, focus or input queue: demoting it from
    // the topmost band or attaching thread input made the game drop focus the
    // moment it was clicked. Only re-enter the top of the topmost band.
    let _ = game;
    unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(overlay, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(overlay, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
}

/// Layered windows only pass clicks through (HTTRANSPARENT) inside their own
/// thread, so the game never got the mouse under the card. WS_EX_TRANSPARENT
/// makes it a real click-through; hold Ctrl over the card to grab it.
fn set_click_through(hwnd: HWND, through: bool) {
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let want = if through { cur | WS_EX_TRANSPARENT.0 } else { cur & !WS_EX_TRANSPARENT.0 };
        if want != cur {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want as isize);
        }
    }
}

unsafe fn create_window(class: PCWSTR, proc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32) -> Result<HWND, String> {
    let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
    let cursor = LoadCursorW(None, IDC_ARROW).map_err(|e| e.to_string())?;
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: proc,
        hInstance: instance.into(),
        hCursor: cursor,
        lpszClassName: class,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        log(&config::app_dir(), "класс окна уже есть или не зарегистрировался");
    }
    CreateWindowExW(ex, class, w!("Stalcraft Trade"), WS_POPUP, x, y, w, h, None, None, Some(instance.into()), None).map_err(|e| e.to_string())
}

fn register_hotkeys(hwnd: HWND) {
    let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    unsafe {
        let _ = RegisterHotKey(Some(hwnd), 1, mods, 0x45); // E scan
        let _ = RegisterHotKey(Some(hwnd), 2, mods, 0x50); // P prices
        // H: hide + quiet (no capture / low load).
        let _ = RegisterHotKey(Some(hwnd), 3, mods, 0x48);
        let _ = RegisterHotKey(Some(hwnd), 4, mods, 0x43); // C calib
        let _ = RegisterHotKey(Some(hwnd), 5, mods, 0x51); // Q quit
        let _ = RegisterHotKey(Some(hwnd), 6, mods, 0x52); // R copy price
    }
}

fn load_fonts() -> Result<Fonts, String> {
    let pairs = [
        (r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\segoeuib.ttf"),
        (r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisb.ttf"),
        (r"C:\Windows\Fonts\tahoma.ttf", r"C:\Windows\Fonts\tahomabd.ttf"),
        (r"C:\Windows\Fonts\arial.ttf", r"C:\Windows\Fonts\arialbd.ttf"),
    ];
    for (regular, bold) in pairs {
        if let (Ok(regular), Ok(bold)) = (std::fs::read(regular), std::fs::read(bold)) {
            if let Ok(fonts) = Fonts::from_bytes(&regular, &bold) {
                return Ok(fonts);
            }
        }
    }
    Err("Не нашёл шрифт Segoe UI, Tahoma или Arial".into())
}

fn clock_now() -> String {
    unsafe {
        let st = GetLocalTime();
        format!("{:02}:{:02}", st.wHour, st.wMinute)
    }
}

fn cursor_pos() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        (pt.x, pt.y)
    }
}

fn lp_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xffff) as u16 as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as f32;
    (x, y)
}

fn control_down() -> bool {
    unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 }
}

fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let handle = GetClipboardData(13).ok()?;
        let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return None;
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < 4000 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        let _ = GlobalUnlock(HGLOBAL(handle.0));
        let _ = CloseClipboard();
        Some(text)
    }
}

fn set_clipboard_text(hwnd: HWND, text: &str) -> bool {
    let wide = wide(text);
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(mem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(mem);
        let handle = HANDLE(mem.0);
        let ok = SetClipboardData(13, Some(handle)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn log(dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("app.log")) {
        let _ = writeln!(file, "{secs} {msg}");
    }
}

