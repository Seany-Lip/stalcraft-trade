use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use stalcraft_trade::geom::{self, Rect, RgbImage};
use stalcraft_trade::parse::{self, ParsedLine};
use stalcraft_trade::render::ScreenMode;
use stalcraft_trade::trade;

use super::auction::Auction;
use super::capture;
use super::msg::{Ev, Shared};
use super::nn_ocr::{self, NnOcrError};
use super::ocr;

pub fn spawn(tx: Sender<Ev>, shared: Arc<Shared>, icon_tx: Sender<(String, String)>) {
    std::thread::Builder::new()
        .name("scan".into())
        .spawn(move || {
            nn_ocr::init();
            if let Some(m) = nn_ocr::model_label() {
                let _ = tx.send(Ev::Status(format!("OCR loaded: {m}")));
            }
            let mut mem = Memory::new();
            loop {
                if shared.quit.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                let forced = shared.scan.swap(false, std::sync::atomic::Ordering::SeqCst);
                let calib = shared.calib.swap(false, std::sync::atomic::Ordering::SeqCst);
                let quiet = shared.quiet.load(std::sync::atomic::Ordering::SeqCst);
                // Only Ctrl+Shift+E / calib grab the game. Auto-scan is gone.
                if quiet && !forced && !calib {
                    // status is set once by the hotkey handler; do not spam.
                } else if !forced && !calib {
                    // Still finish price lookups queued by the last scan.
                    if !mem.later.is_empty() {
                        let cfg = shared.cfg.lock().map(|c| c.clone()).unwrap_or_default();
                        pump_prices(&tx, &mut mem, &cfg);
                    }
                } else if forced || calib {
                    if let Err(err) = pass(&tx, &shared, &icon_tx, forced, calib, &mut mem) {
                        let status = if capture::game_minimized() {
                            "игра свёрнута — открой обмен или скрин с обменом".into()
                        } else {
                            err
                        };
                        let _ = tx.send(Ev::Mode {
                            mode: ScreenMode::NoGame,
                            status,
                        });
                    }
                }
                let guard = shared.wake_mu.lock().unwrap_or_else(|e| e.into_inner());
                // Quiet: sleep long; a hotkey poke (Ctrl+N / E / quit) wakes us at once.
                let nap = if quiet && !forced { 2000 } else { 220 };
                let _ = shared.wake.wait_timeout(guard, Duration::from_millis(nap)).unwrap_or_else(|e| e.into_inner());
            }
        })
        .ok();
}

struct Memory {
    hash: u64,
    since: Instant,
    ocr_hash: u64,
    confirmed: bool,
    confirm_at: Instant,
    auction: Auction,
    asked: HashSet<String>,
    later: VecDeque<String>,
    watch: Vec<String>,
    region: String,
    missing_sent: bool,
    alt_at: Instant,
}

impl Memory {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            hash: 0,
            since: now,
            ocr_hash: 1,
            confirmed: false,
            confirm_at: now,
            auction: Auction::open(),
            asked: HashSet::new(),
            later: VecDeque::new(),
            watch: Vec::new(),
            region: String::new(),
            missing_sent: false,
            alt_at: now - Duration::from_secs(10),
        }
    }
}

fn pass(tx: &Sender<Ev>, shared: &Shared, icon_tx: &Sender<(String, String)>, forced: bool, calib: bool, state: &mut Memory) -> Result<(), String> {
    let prefer = shared.cfg.lock().map(|c| c.monitor).unwrap_or(-1);
    let mut frame = capture::grab_game(prefer)?;
    if state.region != region_of(shared) {
        state.region = region_of(shared);
        state.auction.clear();
        state.asked.clear();
        state.later.clear();
        state.watch.clear();
    }
    if frame.dark {
        let _ = tx.send(Ev::Status("кадр почти чёрный — игра в окне или без рамки".into()));
    }
    let mut found = locate(RgbImage { w: frame.w, h: frame.h, data: &frame.rgb });
    // Live game shows no trade (e.g. it is in front of a trade screenshot):
    // look at the other candidate windows, but not on every 220 ms tick.
    if found.is_none() && (forced || calib || state.alt_at.elapsed() > Duration::from_millis(2500)) {
        state.alt_at = Instant::now();
        for alt in capture::grab_alts(frame.hwnd, prefer) {
            let p = locate(RgbImage { w: alt.w, h: alt.h, data: &alt.rgb });
            if p.is_some() {
                frame = alt;
                found = p;
                break;
            }
        }
    }
    let img = RgbImage { w: frame.w, h: frame.h, data: &frame.rgb };
    let Some((panel, layout)) = found else {
        state.confirmed = false;
        dump_frame(img);
        let status = if calib {
            "не вижу окно обмена — рамку ставить некуда".into()
        } else if frame.dark {
            "кадр чёрный: переключите игру в окно или без рамки".into()
        } else {
            "окно обмена не найдено".into()
        };
        let _ = tx.send(Ev::Mode { mode: ScreenMode::NoTrade, status });
        return Ok(());
    };
    let _ = shared.game.store(frame.hwnd, std::sync::atomic::Ordering::SeqCst);
    let _ = tx.send(Ev::Place { origin: (frame.origin_x, frame.origin_y), panel });
    if calib {
        let _ = tx.send(Ev::Shot {
            rgb: frame.rgb.clone(),
            w: frame.w,
            h: frame.h,
            panel,
        });
    }
    let cfg = shared.cfg.lock().map(|c| c.clone()).unwrap_or_default();
    let (top_rects, bot_rects) = lists(img, panel, layout, &cfg);
    let now = Instant::now();
    if !state.confirmed || now.duration_since(state.confirm_at) > Duration::from_secs(4) || forced {
        let title = read_plate(img, title_rect(panel, layout.is_some()));
        let trade = parse::looks_like_trade(&title) || !top_rects.is_empty() || !bot_rects.is_empty();
        if !trade {
            state.confirmed = false;
            let _ = tx.send(Ev::Mode {
                mode: ScreenMode::NoTrade,
                status: "откройте обмен между игроками".into(),
            });
            return Ok(());
        }
        state.confirmed = true;
        state.confirm_at = now;
    }
    let hash = hash_lists(img, panel, layout, &cfg);
    if hash != state.hash {
        state.hash = hash;
        state.since = now;
        if !forced {
            return Ok(());
        }
    }
    if !forced && now.duration_since(state.since) < Duration::from_millis(280) {
        return Ok(());
    }
    if !forced && hash == state.ocr_hash {
        let cfg = shared.cfg.lock().map(|c| c.clone()).unwrap_or_default();
        pump_prices(tx, state, &cfg);
        return Ok(());
    }
    let _ = tx.send(Ev::Lines {
        top: Vec::new(),
        bottom: Vec::new(),
        origin: (frame.origin_x, frame.origin_y),
        panel,
        reading: true,
    });
    let _ = std::fs::write(stalcraft_trade::config::app_dir().join("ocr-last.txt"), "");
    dump_frame(img);
    let catalog = shared.catalog.lock().ok().and_then(|g| g.clone());
    let read_started = Instant::now();
    let total_lines = top_rects.len().min(40) + bot_rects.len().min(40);
    let _ = tx.send(Ev::Progress(Some(0.0)));
    let top = read_lines_tagged(
        img,
        &top_rects,
        &mut state.missing_sent,
        tx,
        "top",
        catalog.as_deref(),
        (0, total_lines),
    );
    let bottom = read_lines_tagged(
        img,
        &bot_rects,
        &mut state.missing_sent,
        tx,
        "bot",
        catalog.as_deref(),
        (top_rects.len().min(40), total_lines),
    );
    let _ = tx.send(Ev::Progress(None));
    {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .open(stalcraft_trade::config::app_dir().join("ocr-last.txt"))
        {
            let _ = writeln!(f, "# read {} ms", read_started.elapsed().as_millis());
        }
    }
    state.ocr_hash = hash;
    let _ = tx.send(Ev::Lines {
        top: top.clone(),
        bottom: bottom.clone(),
        origin: (frame.origin_x, frame.origin_y),
        panel,
        reading: false,
    });
    let Some(catalog) = catalog else {
        return Ok(());
    };
    let mut ids = trade::ids_to_quote(&top, &catalog, &cfg.aliases);
    for id in trade::ids_to_quote(&bottom, &catalog, &cfg.aliases) {
        if !ids.iter().any(|e| e == &id) {
            ids.push(id);
        }
    }
    ids.truncate(24);
    for id in &ids {
        if state.asked.insert(id.clone()) {
            if let Some(item) = catalog.get(id) {
                let _ = icon_tx.send((id.clone(), item.icon.clone()));
            }
        }
    }
    let region = cfg.region_key();
    state.watch = ids.clone();
    state.later.clear();
    for id in ids {
        if cfg.overrides.contains_key(&id) {
            continue;
        }
        if state.auction.is_fresh(&region, &id) {
            if let Some(quote) = state.auction.kept(&region, &id) {
                let _ = tx.send(Ev::Quote { id, quote });
            }
            continue;
        }
        if let Some(quote) = state.auction.kept(&region, &id) {
            let _ = tx.send(Ev::Quote { id: id.clone(), quote });
        }
        state.later.push_back(id);
    }
    pump_prices(tx, state, &cfg);
    Ok(())
}

fn pump_prices(tx: &Sender<Ev>, state: &mut Memory, cfg: &stalcraft_trade::config::Config) {
    if state.later.is_empty() {
        let region = cfg.region_key();
        if let Some(id) = state
            .watch
            .iter()
            .find(|id| !cfg.overrides.contains_key(*id) && !state.auction.is_fresh(&region, id))
            .cloned()
        {
            state.later.push_back(id);
        }
    }
    if !state.auction.cooled() {
        return;
    }
    let Some(id) = state.later.pop_front() else {
        return;
    };
    let region = cfg.region_key();
    let quote = state.auction.quote(&region, &id, &cfg.client_id, &cfg.client_secret);
    if super::auction::is_limited(&quote) {
        state.later.push_front(id);
        let _ = tx.send(Ev::Status(format!(
            "аукцион ограничил запросы, следующая цена через {} с",
            state.auction.wait_secs()
        )));
        return;
    }
    let _ = tx.send(Ev::Quote { id, quote });
}

/// Trade window and, when its left border is found, the strip with both lists.
fn locate(img: RgbImage<'_>) -> Option<(Rect, Option<geom::TradeLayout>)> {
    if let Some(layout) = geom::find_trade(img) {
        return Some((layout.window, Some(layout)));
    }
    geom::find_panel(img).map(|p| (p, None))
}

fn lists(
    img: RgbImage<'_>,
    panel: Rect,
    layout: Option<geom::TradeLayout>,
    cfg: &stalcraft_trade::config::Config,
) -> (Vec<Rect>, Vec<Rect>) {
    if !cfg.auto_lines {
        let top = cfg.manual_top.map(|r| geom::lines_in(img, r.to_abs(panel))).unwrap_or_default();
        let bottom = cfg.manual_bottom.map(|r| geom::lines_in(img, r.to_abs(panel))).unwrap_or_default();
        // Keep manual frames only when they actually find item rows; otherwise
        // auto-detect the left list (works on live game and Photos screenshots).
        if top.len() >= 2 || bottom.len() >= 2 {
            return (top, bottom);
        }
    }
    if let Some(layout) = layout {
        let lines = geom::strip_lines(img, layout.lists);
        return sort_blocks(img, layout.window, geom::split_blocks(&lines));
    }
    // The first line of each list is always the «Вы отдаёте / получаете … кг»
    // header (sometimes followed by «Группировать предметы»): never read it.
    let (mut top, mut bottom) = geom::auto_lists(img, panel, cfg.band_frac);
    if !top.is_empty() {
        top.remove(0);
    }
    if !bottom.is_empty() {
        bottom.remove(0);
    }
    (top, bottom)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Give,
    Get,
}

/// Each block of rows starts with chrome: an optional «Группировать предметы»
/// checkbox row, then always the «Вы отдадите / Вы получите (… кг)» header,
/// which tells the side. A side with nothing offered has no block at all, so
/// it simply stays empty.
fn sort_blocks(img: RgbImage<'_>, window: Rect, blocks: Vec<Vec<Rect>>) -> (Vec<Rect>, Vec<Rect>) {
    let mut sorted: Vec<(Option<Side>, Vec<Rect>)> = Vec::new();
    for block in blocks {
        let mut skip = 0;
        let mut side = None;
        if let Some(first) = block.first() {
            let text = parse::normalize(&read_chrome(img, *first));
            let checkbox = geom::starts_with_box(img, *first)
                || ["груп", "руппир", "пиров", "предм"].iter().any(|k| text.contains(k));
            let header_text = if checkbox {
                skip = 1;
                block.get(1).map(|r| parse::normalize(&read_chrome(img, *r))).unwrap_or_default()
            } else {
                text
            };
            if block.len() > skip {
                side = header_side(&header_text);
                skip += 1;
            }
        }
        let rows: Vec<Rect> = block.into_iter().skip(skip).collect();
        sorted.push((side, rows));
    }
    let unknown: Vec<usize> = (0..sorted.len()).filter(|&i| sorted[i].0.is_none()).collect();
    for i in unknown {
        let taken_give = sorted.iter().any(|(s, _)| *s == Some(Side::Give));
        let taken_get = sorted.iter().any(|(s, _)| *s == Some(Side::Get));
        let y = sorted[i].1.first().map(|r| r.y).unwrap_or(window.y);
        // Header unreadable: the give list sits in the upper part of the window.
        sorted[i].0 = Some(if taken_give && !taken_get {
            Side::Get
        } else if taken_get && !taken_give {
            Side::Give
        } else if y < window.y + window.h * 45 / 100 {
            Side::Give
        } else {
            Side::Get
        });
    }
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for (side, rows) in sorted {
        match side {
            Some(Side::Give) => top.extend(rows),
            _ => bottom.extend(rows),
        }
    }
    (top, bottom)
}

/// «вы отдадите (30 г):» vs «вы получите (79,72 кг):», tolerant to OCR noise.
fn header_side(text: &str) -> Option<Side> {
    if text.contains("отда") {
        return Some(Side::Give);
    }
    if text.contains("получ") {
        return Some(Side::Get);
    }
    let word: String = text
        .split(['(', '['])
        .next()
        .unwrap_or("")
        .split_whitespace()
        .filter(|w| w.chars().count() >= 4)
        .collect();
    if word.is_empty() {
        return None;
    }
    let give = edit_distance(&word, "отдадите");
    let get = edit_distance(&word, "получите");
    if give + 2 <= get {
        Some(Side::Give)
    } else if get + 2 <= give {
        Some(Side::Get)
    } else {
        None
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// One quick OCR pass, enough to tell header/checkbox rows apart.
fn read_chrome(img: RgbImage<'_>, rect: Rect) -> String {
    let plate = geom::scaled_plate(img, rect, 110, true);
    let plate = geom::crop_ink(&plate).unwrap_or(plate);
    match recognize_plate_scored(&plate) {
        PlateRead::Hit(hit) => hit.text,
        PlateRead::Missing => String::new(),
    }
}

fn hash_lists(
    img: RgbImage<'_>,
    panel: Rect,
    layout: Option<geom::TradeLayout>,
    cfg: &stalcraft_trade::config::Config,
) -> u64 {
    let mut hash = match layout {
        Some(layout) => geom::hash_region(img, layout.lists),
        None => geom::hash_region(img, geom::band_rect(panel, cfg.band_frac)),
    };
    if let Some(r) = cfg.manual_top {
        hash ^= geom::hash_region(img, r.to_abs(panel));
    }
    if let Some(r) = cfg.manual_bottom {
        hash ^= geom::hash_region(img, r.to_abs(panel)).wrapping_mul(3);
    }
    hash
}

/// «Обмен между игроками» sits just above the gray body found by its border.
fn title_rect(panel: Rect, from_border: bool) -> Rect {
    if from_border {
        return Rect {
            x: panel.x,
            y: panel.y - panel.h * 6 / 100,
            w: panel.w,
            h: (panel.h * 8 / 100).max(16),
        };
    }
    Rect {
        x: panel.x,
        y: panel.y,
        w: panel.w,
        h: ((panel.h as f32) * 0.12).round().max(16.0) as i32,
    }
}

fn read_lines(
    img: RgbImage<'_>,
    rects: &[Rect],
    missing_sent: &mut bool,
    tx: &Sender<Ev>,
) -> Vec<ParsedLine> {
    read_lines_tagged(img, rects, missing_sent, tx, "lines", None, (0, 1))
}

fn read_lines_tagged(
    img: RgbImage<'_>,
    rects: &[Rect],
    missing_sent: &mut bool,
    tx: &Sender<Ev>,
    tag: &str,
    catalog: Option<&stalcraft_trade::catalog::Catalog>,
    progress: (usize, usize),
) -> Vec<ParsedLine> {
    let mut out = Vec::new();
    let mut raw_log = format!("# {tag}\n");
    let dir = stalcraft_trade::config::app_dir().join("plates");
    let _ = std::fs::create_dir_all(&dir);
    let rects: Vec<Rect> = rects.iter().take(40).copied().collect();
    let n = rects.len();
    // Lines are independent: read them on a few threads (WinOCR engines are per call).
    let texts: std::sync::Mutex<Vec<(String, String)>> =
        std::sync::Mutex::new(vec![(String::new(), String::new()); n]);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map(|c| c.get())
        .unwrap_or(2)
        .clamp(1, 4)
        .min(n.max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let txc = tx.clone();
            let (rects, texts, next, done) = (&rects, &texts, &next, &done);
            scope.spawn(move || {
                nn_ocr::init();
                loop {
                    let idx = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if idx >= n {
                        break;
                    }
                    let started = Instant::now();
                    PLATE_NOTE.with(|n| n.borrow_mut().clear());
                    let text = read_plate_with(img, rects[idx], catalog);
                    let note = PLATE_NOTE.with(|n| n.borrow().clone());
                    let note = format!("{} ms{note}", started.elapsed().as_millis());
                    if let Ok(mut g) = texts.lock() {
                        g[idx] = (text, note);
                    }
                    let d = done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    let _ = txc.send(Ev::Progress(Some(
                        (progress.0 + d) as f32 / progress.1.max(1) as f32,
                    )));
                }
            });
        }
    });
    let texts = texts.into_inner().unwrap_or_default();
    if ocr_missing() && !*missing_sent {
        *missing_sent = true;
        let _ = tx.send(Ev::OcrMissing);
    }
    for (idx, rect) in rects.iter().enumerate() {
        let plate = geom::contrast_plate(img, *rect);
        let _ = image::save_buffer(
            dir.join(format!("{tag}-{idx}.png")),
            &plate.rgba,
            plate.width,
            plate.height,
            image::ExtendedColorType::Rgba8,
        );
        let (text, note) = texts[idx].clone();
        let qty = stalcraft_trade::qty::read(img, *rect);
        raw_log.push_str(&format!(
            "[{},{} {}x{}] qty={:?} {}\n    ({note})\n",
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            qty,
            text.replace('\n', " | ")
        ));
        for part in text.split(['\n', '\r']) {
            let part = part.trim();
            if part.is_empty() || parse::looks_like_junk(part) {
                continue;
            }
            push_ocr_line(&mut out, parse::parse_line(part));
        }
    }
    let path = stalcraft_trade::config::app_dir().join("ocr-last.txt");
    let prev = std::fs::read_to_string(&path).unwrap_or_default();
    let merged = if tag == "top" {
        raw_log
    } else {
        format!("{prev}{raw_log}")
    };
    let _ = std::fs::write(path, merged);
    out
}

/// A quantity that OCR split onto its own line («x 100») belongs to the item above it.
fn push_ocr_line(out: &mut Vec<stalcraft_trade::parse::ParsedLine>, line: stalcraft_trade::parse::ParsedLine) {
    if line.skip.is_some() {
        if let Some(qty) = lone_qty(&line.raw) {
            if let Some(prev) = out.iter_mut().rev().find(|item| item.skip.is_none()) {
                if prev.qty == 1 {
                    prev.qty = qty;
                }
            }
        }
        return;
    }
    out.push(line);
}

fn lone_qty(raw: &str) -> Option<u32> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let mut chars = compact.chars();
    let mark = chars.next()?;
    if !matches!(mark, 'x' | 'X' | 'х' | 'Х' | '×' | '*' | '✕') {
        return None;
    }
    let rest: String = chars.collect();
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let qty: u32 = rest.parse().ok()?;
    (1..=1_000_000).contains(&qty).then_some(qty)
}

thread_local! {
    /// What the last plate read tried, for ocr-last.txt.
    static PLATE_NOTE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn note(s: &str) {
    PLATE_NOTE.with(|n| {
        let mut n = n.borrow_mut();
        n.push_str("; ");
        n.push_str(s);
    });
}

fn read_plate(img: RgbImage<'_>, rect: Rect) -> String {
    read_plate_with(img, rect, None)
}

fn read_plate_with(
    img: RgbImage<'_>,
    rect: Rect,
    catalog: Option<&stalcraft_trade::catalog::Catalog>,
) -> String {
    // Digits: glyph templates are primary. Neural OCR is for names.
    let mark = stalcraft_trade::qty::read_mark_scored(img, rect);
    let fused_qty = stalcraft_trade::qty::read(img, rect);
    let mut qty = fused_qty.or_else(|| mark.map(|(q, _, _)| q));
    // Weak «x» must not crop the name — OCR the full row instead.
    let name_rect = match mark {
        Some((_, mark_x, x_score)) if x_score >= 0.45 && mark_x - rect.x >= 16 => Rect {
            w: mark_x - rect.x - 2,
            ..rect
        },
        _ => rect,
    };
    // Names already read (and verified against the catalog) are recognised by
    // their pixels; then only the glyph quantity is left to read.
    let fp_plate = geom::crop_ink(&geom::scaled_plate(img, name_rect, 96, true));
    let fp = fp_plate.as_ref().and_then(name_fingerprint);
    if let (Some(fp), Some(_)) = (&fp, catalog) {
        if let Some(hit) = cache_lookup(fp) {
            note(&format!("cache {hit:?}"));
            match hit {
                None => return String::new(),
                Some(name) => {
                    if let Some(q) = qty {
                        return format!("{name} x {q}");
                    }
                    // Glyph qty missed — keep going; neural may recover digits as soft backup.
                }
            }
        }
    }
    let mut cands: Vec<(String, f32)> = Vec::new();
    // Prefer name crop (no «x N») so neural cannot invent 5↔6 / 1↔4 digits.
    // Soft multi-scale first; hard binary contrast only as rescue.
    let soft_heights: &[u32] = if rect.w < 100 {
        &[48, 64, 80, 96, 120, 144]
    } else if rect.w < 180 {
        &[48, 64, 80, 96, 120]
    } else {
        &[48, 64, 80, 96, 112]
    };
    let hard_heights: &[u32] = &[64, 96, 120];

    /// `true` = engine missing (abort). `false` = keep going.
    fn nn_pass(
        img: RgbImage<'_>,
        src: Rect,
        target_h: u32,
        contrast: bool,
        qty: Option<u32>,
        cands: &mut Vec<(String, f32)>,
    ) -> bool {
        if src.w < 24 {
            return false;
        }
        // Soft path: no fat white pad — PP-OCR v6 blanked on over-padded plates.
        // Hard path: crop_ink + light pad for binary ink.
        let plate = if contrast {
            let hard = geom::scaled_plate(img, src, target_h, true);
            let hard = geom::crop_ink(&hard).unwrap_or(hard);
            light_pad_plate(&hard)
        } else {
            geom::ocr_plate(img, src, target_h)
        };
        match recognize_plate_scored(&plate) {
            PlateRead::Missing => true,
            PlateRead::Hit(hit) if !hit.text.trim().is_empty() => {
                let tag = if contrast { "nnC" } else { "nn" };
                note(&format!(
                    "{tag}{target_h} conf={:.2} {:?}",
                    hit.conf,
                    hit.text.trim()
                ));
                let text = if qty.is_some() {
                    strip_trailing_qty_mark(&hit.text)
                } else {
                    hit.text
                };
                if !text.trim().is_empty() {
                    cands.push((text, hit.conf));
                }
                false
            }
            PlateRead::Hit(_) => {
                note(&format!(
                    "nn{target_h} empty {}x{}",
                    plate.width, plate.height
                ));
                false
            }
        }
    }
    let strong_hit = |cands: &[(String, f32)]| -> bool {
        catalog.is_some_and(|cat| {
            cands.iter().any(|(t, c)| {
                *c >= 0.55 && catalog_hit(t, cat) && name_richness(t, Some(cat)) >= 8_000
            })
        })
    };

    let mut missing = false;
    'soft: {
        for &h in soft_heights {
            if name_rect != rect && nn_pass(img, name_rect, h, false, qty, &mut cands) {
                missing = true;
                break 'soft;
            }
            if nn_pass(img, rect, h, false, qty, &mut cands) {
                missing = true;
                break 'soft;
            }
            if strong_hit(&cands) {
                break 'soft;
            }
        }
    }
    if !missing && !strong_hit(&cands) {
        'hard: {
            for &h in hard_heights {
                if name_rect != rect && nn_pass(img, name_rect, h, true, qty, &mut cands) {
                    missing = true;
                    break 'hard;
                }
                if nn_pass(img, rect, h, true, qty, &mut cands) {
                    missing = true;
                    break 'hard;
                }
                if strong_hit(&cands) {
                    break 'hard;
                }
            }
        }
    }
    if missing {
        return String::new();
    }
    if cands.is_empty() {
        return if let Some(qty) = qty {
            format!("x {qty}")
        } else {
            String::new()
        };
    }
    let mut best = cands
        .iter()
        .max_by(|(a, ca), (b, cb)| {
            name_richness(a, catalog)
                .cmp(&name_richness(b, catalog))
                .then_with(|| ca.partial_cmp(cb).unwrap_or(std::cmp::Ordering::Equal))
        })
        .map(|(t, _)| t.clone())
        .unwrap_or_default();
    let cand_texts: Vec<String> = cands.iter().map(|(t, _)| t.clone()).collect();
    // Optional WinOCR English splice for Latin codes when the catalog misses.
    if let Some(cat) = catalog {
        let latin_like = best.chars().any(|c| c.is_ascii_alphanumeric())
            || best.split_whitespace().count() <= 2
            || rect.w < 100;
        if !catalog_hit(&best, cat) && latin_like {
            let mut en: Vec<String> = Vec::new();
            for (src, target_h) in [(name_rect, 96u32), (rect, 110u32)] {
                if src.w < 24 {
                    continue;
                }
                let plate = geom::crop_ink(&geom::scaled_plate(img, src, target_h, true))
                    .unwrap_or_else(|| geom::scaled_plate(img, src, target_h, true));
                if let Some(png) = encode_png(&pad_plate(&plate)) {
                    if let Some(text) = ocr::recognize_en(&png) {
                        if !text.trim().is_empty() {
                            note(&format!("en{target_h} {:?}", text.trim()));
                            en.push(text);
                        }
                    }
                }
            }
            let mut pool: Vec<String> = Vec::new();
            for e in &en {
                pool.push(e.clone());
                for r in cand_texts.iter().take(2) {
                    pool.extend(splice_words(r, e));
                }
            }
            pool.sort();
            pool.dedup();
            pool.truncate(64);
            if let Some(alt) = pool.into_iter().max_by_key(|s| name_richness(s, catalog)) {
                if name_richness(&alt, catalog) > name_richness(&best, catalog) {
                    best = alt;
                }
            }
        }
    }
    if let Some(cat) = catalog {
        if !catalog_hit(&best, cat) && rect.w < 100 {
            if let Some(code) = recover_short_code(&cand_texts, cat) {
                note(&format!("code {code:?}"));
                best = code;
            }
        }
    }
    // Neural digits only fill gaps — never override same-length glyph qty.
    if qty.is_none() {
        if let Some(ocr_q) = cand_texts.iter().filter_map(|c| trailing_qty_digits(c)).max() {
            note(&format!("nn-qty {ocr_q}"));
            qty = Some(ocr_q);
        }
    }
    if parse::looks_like_junk(&best) {
        note(&format!("junk {best:?}"));
        return if let Some(qty) = qty {
            format!("x {qty}")
        } else {
            String::new()
        };
    }
    let line = finalize_line(&best, qty);
    if let (Some(fp), Some(cat)) = (fp, catalog) {
        let parsed = parse::parse_line(&best);
        if parsed.skip == Some("служебная строка") {
            cache_store(fp, None);
        } else if parsed.skip.is_none() && catalog_hit(&best, cat) {
            cache_store(fp, Some(name_with_rank(&best)));
        }
    }
    line
}

fn name_with_rank(raw: &str) -> String {
    finalize_line(raw, None)
        .split(" x ")
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

const FP_W: usize = 120;
const FP_H: usize = 12;

struct NameFp {
    aspect: u32,
    bits: Vec<u8>,
}

struct CacheEntry {
    fp: NameFp,
    /// None = known non-item line (header / weight).
    name: Option<String>,
}

static NAME_CACHE: std::sync::Mutex<Vec<CacheEntry>> = std::sync::Mutex::new(Vec::new());

/// Coarse ink map of the ink-trimmed binary name plate. Stable against the
/// moving background because only black glyph pixels count.
fn name_fingerprint(plate: &geom::Plate) -> Option<NameFp> {
    let w = plate.width as usize;
    let h = plate.height as usize;
    if w < 16 || h < 8 {
        return None;
    }
    let mut bits = vec![0u8; FP_W * FP_H];
    for gy in 0..FP_H {
        let y0 = gy * h / FP_H;
        let y1 = ((gy + 1) * h / FP_H).max(y0 + 1).min(h);
        for gx in 0..FP_W {
            let x0 = gx * w / FP_W;
            let x1 = ((gx + 1) * w / FP_W).max(x0 + 1).min(w);
            let mut ink = 0usize;
            let mut n = 0usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    n += 1;
                    if plate.rgba[(y * w + x) * 4] < 100 {
                        ink += 1;
                    }
                }
            }
            if n > 0 && ink * 100 >= n * 35 {
                bits[gy * FP_W + gx] = 1;
            }
        }
    }
    let on: usize = bits.iter().map(|b| *b as usize).sum();
    if on < 12 {
        return None;
    }
    Some(NameFp { aspect: (w * 100 / h) as u32, bits })
}

/// Some(Some(name)) = known item, Some(None) = known chrome, None = unknown.
fn cache_lookup(fp: &NameFp) -> Option<Option<String>> {
    let cache = NAME_CACHE.lock().ok()?;
    let max_diff = FP_W * FP_H * 2 / 100;
    for e in cache.iter() {
        let a = e.fp.aspect as i64;
        let b = fp.aspect as i64;
        if (a - b).abs() * 100 > a.max(1) * 3 {
            continue;
        }
        let diff = e.fp.bits.iter().zip(&fp.bits).filter(|(x, y)| x != y).count();
        if diff <= max_diff {
            return Some(e.name.clone());
        }
    }
    None
}

fn cache_store(fp: NameFp, name: Option<String>) {
    let Ok(mut cache) = NAME_CACHE.lock() else {
        return;
    };
    if cache.len() >= 300 {
        cache.remove(0);
    }
    cache.push(CacheEntry { fp, name });
}

/// Rebuild a clean «Name (Rank) x N» line. Glyph qty always wins over neural digits
/// (PP-OCR freely swaps 5↔6 / 1↔4 on the gray «x N» tail).
fn finalize_line(raw: &str, glyph_qty: Option<u32>) -> String {
    let parsed = parse::parse_line(raw);
    if parsed.skip.is_some() {
        return glyph_qty.map(|q| format!("x {q}")).unwrap_or_default();
    }
    let mut parts: Vec<&str> = parsed.name.split_whitespace().collect();
    // Drop lone OCR crumbs («г», «х») that sometimes stick after the name.
    while let Some(last) = parts.last() {
        let chars: Vec<char> = last.chars().collect();
        let crumb = chars.len() <= 1
            || (chars.len() <= 3
                && chars
                    .iter()
                    .all(|c| is_qty_mark_char(*c) || c.is_ascii_digit()));
        if crumb {
            parts.pop();
            continue;
        }
        break;
    }
    if parts.is_empty() {
        return glyph_qty.map(|q| format!("x {q}")).unwrap_or_default();
    }
    let mut out = parts.join(" ");
    if let Some(rank) = parsed.rank {
        out.push_str(" (");
        out.push_str(rank.label());
        out.push(')');
    }
    let qty = match (glyph_qty, parsed.qty) {
        (Some(g), _) => g,
        (None, o) => o,
    };
    if glyph_qty.is_some() || parsed.qty > 1 {
        out.push_str(&format!(" x {qty}"));
    }
    out
}

/// Cut a trailing «x N» / «×N» so neural digit mistakes never reach qty fusion.
fn strip_trailing_qty_mark(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut i = chars.len();
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    let end = i;
    while i > 0 && (chars[i - 1].is_ascii_digit() || ocr_digit(chars[i - 1]).is_some()) {
        i -= 1;
    }
    if i == end {
        return raw.to_string();
    }
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i == 0 || !is_qty_mark_char(chars[i - 1]) {
        return raw.to_string();
    }
    i -= 1;
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    // Also drop a dangling «х.» / «x.» the model sometimes emits.
    if i > 0 && chars[i - 1] == '.' {
        let mut j = i - 1;
        while j > 0 && chars[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && is_qty_mark_char(chars[j - 1]) {
            i = j - 1;
            while i > 0 && chars[i - 1].is_whitespace() {
                i -= 1;
            }
        }
    }
    chars[..i].iter().collect()
}

fn trailing_qty_digits(raw: &str) -> Option<u32> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let chars: Vec<char> = compact.chars().collect();
    let mut i = chars.len();
    while i > 0 && (chars[i - 1].is_ascii_digit() || ocr_digit(chars[i - 1]).is_some()) {
        i -= 1;
    }
    if i == chars.len() || i == 0 {
        return None;
    }
    if !is_qty_mark_char(chars[i - 1]) {
        return None;
    }
    let mut digits = String::new();
    for &ch in &chars[i..] {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if let Some(d) = ocr_digit(ch) {
            digits.push(d);
        } else {
            return None;
        }
    }
    let qty: u32 = digits.parse().ok()?;
    (1..=1_000_000).contains(&qty).then_some(qty)
}

/// WinOCR often paints Latin/Cyrillic lookalikes instead of gray digits («ЗВО» → 380).
fn ocr_digit(ch: char) -> Option<char> {
    match ch {
        'З' | 'з' | 'Э' | 'э' => Some('3'),
        'В' | 'в' | 'B' | 'b' => Some('8'),
        'О' | 'о' | 'O' | 'o' | 'D' | 'Q' => Some('0'),
        'Б' | 'б' | 'G' => Some('6'),
        'Ч' | 'ч' => Some('4'),
        'S' | 's' => Some('5'),
        'I' | 'l' | '|' => Some('1'),
        'Z' | 'z' => Some('2'),
        _ => None,
    }
}

fn is_qty_mark_char(c: char) -> bool {
    matches!(c, 'x' | 'X' | 'х' | 'Х' | '×' | '*' | '✕')
}

fn catalog_hit(raw: &str, cat: &stalcraft_trade::catalog::Catalog) -> bool {
    let parsed = parse::parse_line(raw);
    if parsed.skip.is_some() {
        return false;
    }
    let empty = std::collections::BTreeMap::new();
    matches!(
        cat.resolve(&parsed.name, parsed.qty, parsed.rank, &empty).2,
        stalcraft_trade::catalog::MatchKind::One { .. }
    )
}

/// Same word count in both reads: try every Russian/English choice per word.
/// Short Latin codes («HK417») are mangled by the Russian OCR; rebuild them
/// from a letter prefix plus a digit run found across the candidates.
fn recover_short_code(cands: &[String], cat: &stalcraft_trade::catalog::Catalog) -> Option<String> {
    let empty = std::collections::BTreeMap::new();
    let mut digits: Vec<String> = Vec::new();
    for c in cands {
        let mut run = String::new();
        for ch in c.chars() {
            if ch.is_ascii_digit() {
                run.push(ch);
            } else if !run.is_empty() {
                if run.len() >= 3 {
                    digits.push(std::mem::take(&mut run));
                } else {
                    run.clear();
                }
            }
        }
        if run.len() >= 3 {
            digits.push(run);
        }
    }
    digits.sort();
    digits.dedup();
    if digits.is_empty() {
        return None;
    }
    let mut prefixes: Vec<String> = Vec::new();
    for c in cands {
        let n = parse::normalize(c);
        let letters: String = n.chars().take_while(|ch| ch.is_alphabetic()).collect();
        let count = letters.chars().count();
        if count == 0 || count > 6 {
            continue;
        }
        for len in (1..=count.min(4)).rev() {
            prefixes.push(letters.chars().take(len).collect());
        }
    }
    prefixes.sort();
    prefixes.dedup();
    for pre in prefixes {
        for d in &digits {
            let guess = format!("{pre}{d}");
            if let stalcraft_trade::catalog::MatchKind::One { id, .. } =
                cat.resolve(&guess, 1, None, &empty).2
            {
                return Some(
                    cat.get(&id)
                        .map(|it| it.name.clone())
                        .unwrap_or(guess),
                );
            }
        }
    }
    None
}

fn splice_words(ru: &str, en: &str) -> Vec<String> {
    let a: Vec<&str> = ru.split_whitespace().collect();
    let b: Vec<&str> = en.split_whitespace().collect();
    let n = a.len();
    if n == 0 || n != b.len() || n > 4 {
        return Vec::new();
    }
    (1..(1u32 << n) - 1)
        .map(|mask| {
            (0..n)
                .map(|i| if mask >> i & 1 == 1 { b[i] } else { a[i] })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn name_richness(s: &str, catalog: Option<&stalcraft_trade::catalog::Catalog>) -> usize {
    if parse::looks_like_junk(s) {
        return 0;
    }
    let parsed = parse::parse_line(s);
    if parsed.skip.is_some() {
        return 0;
    }
    let letters = ocr::letters(s);
    let words = s
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphabetic()))
        .count();
    let cyr = s
        .chars()
        .filter(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
        .count();
    let mut score = letters * 10 + words * 40 + cyr * 3;
    if let Some(cat) = catalog {
        let empty = std::collections::BTreeMap::new();
        match cat.resolve(&parsed.name, parsed.qty, parsed.rank, &empty).2 {
            stalcraft_trade::catalog::MatchKind::One { .. } => score += 8_000,
            stalcraft_trade::catalog::MatchKind::Many { .. } => score += 2_000,
            stalcraft_trade::catalog::MatchKind::None => {}
        }
        if parsed.rank.is_some() {
            score += 400;
        }
    }
    score
}

fn attach_qty(raw: &str, qty: u32) -> String {
    finalize_line(raw, Some(qty))
}

fn pick_ocr<'a>(a: &'a str, b: &'a str) -> &'a str {
    let score = |s: &str| {
        let qty = if has_qty_mark(s) { 1_000 } else { 0 };
        qty + ocr::letters(s) * 10 + s.chars().count()
    };
    if score(b) > score(a) {
        b
    } else {
        a
    }
}

fn has_qty_mark(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        if !matches!(chars[i], 'x' | 'X' | 'х' | 'Х' | '×' | '*' | '✕') {
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if j < chars.len() && chars[j].is_ascii_digit() {
            return true;
        }
    }
    false
}

enum PlateRead {
    Hit(nn_ocr::NnHit),
    Missing,
}

fn recognize_plate_scored(plate: &geom::Plate) -> PlateRead {
    match nn_ocr::recognize_plate_scored(plate) {
        Ok(hit) => PlateRead::Hit(hit),
        Err(NnOcrError::MissingModel(e)) => {
            note(&format!("nn missing {e}"));
            mark_missing();
            PlateRead::Missing
        }
        Err(NnOcrError::Failed(e)) => {
            note(&format!("nn failed {e}"));
            PlateRead::Hit(nn_ocr::NnHit {
                text: String::new(),
                conf: 0.0,
            })
        }
    }
}

/// Thin white margin for binary plates / English WinOCR — keep tiny so PP-OCR
/// aspect ratio stays sane.
fn light_pad_plate(plate: &geom::Plate) -> geom::Plate {
    let m = (plate.height / 8).clamp(4, 12);
    pad_plate_m(plate, m)
}

/// WinOCR returns nothing for short words cropped tight to the ink; give it
/// a white margin. Short gift-name plates need a wider pad.
fn pad_plate(plate: &geom::Plate) -> geom::Plate {
    let m = if plate.width < 220 || plate.height < 40 {
        (plate.height / 2).max(14)
    } else {
        (plate.height / 3).max(10)
    };
    pad_plate_m(plate, m)
}

fn pad_plate_m(plate: &geom::Plate, m: u32) -> geom::Plate {
    let w = plate.width + m * 2;
    let h = plate.height + m * 2;
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 0..plate.height {
        let src = (y * plate.width * 4) as usize;
        let dst = (((y + m) * w + m) * 4) as usize;
        let len = (plate.width * 4) as usize;
        rgba[dst..dst + len].copy_from_slice(&plate.rgba[src..src + len]);
    }
    geom::Plate { width: w, height: h, rgba }
}

fn encode_png(plate: &geom::Plate) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let enc = image::codecs::png::PngEncoder::new(&mut out);
    use image::ImageEncoder;
    enc.write_image(&plate.rgba, plate.width, plate.height, image::ExtendedColorType::Rgba8).ok()?;
    Some(out)
}

fn ocr_missing() -> bool {
    MISSING.load(std::sync::atomic::Ordering::SeqCst)
}

fn mark_missing() {
    MISSING.store(true, std::sync::atomic::Ordering::SeqCst);
}

static MISSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn region_of(shared: &Shared) -> String {
    shared.cfg.lock().map(|c| c.region_key()).unwrap_or_else(|_| "ru".into())
}

fn dump_frame(img: RgbImage<'_>) {
    // Throttle disk writes while hunting for the trade window.
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    if let Ok(mut guard) = LAST.lock() {
        if guard.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        *guard = Some(Instant::now());
    }
    let _ = image::save_buffer(
        stalcraft_trade::config::app_dir().join("last-frame.png"),
        img.data,
        img.w,
        img.h,
        image::ExtendedColorType::Rgb8,
    );
}

