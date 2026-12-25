//! Golden-set eval for list recall and quantity.
//! `cargo run --example golden_eval -- testdata/golden`

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use stalcraft_trade::catalog::{Catalog, MatchKind};
use stalcraft_trade::geom::{self, Rect, RgbImage};
use stalcraft_trade::name_rec;
use stalcraft_trade::qty;

#[derive(Deserialize)]
struct Labels {
    frames: Vec<Frame>,
}

#[derive(Clone, Deserialize)]
struct Frame {
    file: String,
    split: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    give: Vec<Row>,
    #[serde(default)]
    recv: Vec<Row>,
    clone_of: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Row {
    #[allow(dead_code)]
    name: String,
    qty: u32,
}

struct Stats {
    frames: u32,
    panel_ok: u32,
    expect_rows: u32,
    found_rows: u32,
    qty_rows: u32,
    qty_exact: u32,
    qty_miss: u32,
    qty_wrong: u32,
    name_rows: u32,
    name_exact: u32,
}

impl Stats {
    fn new() -> Self {
        Self {
            frames: 0,
            panel_ok: 0,
            expect_rows: 0,
            found_rows: 0,
            qty_rows: 0,
            qty_exact: 0,
            qty_miss: 0,
            qty_wrong: 0,
            name_rows: 0,
            name_exact: 0,
        }
    }
}

fn main() {
    let root = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("testdata/golden"));
    let labels: Labels =
        serde_json::from_str(&fs::read_to_string(root.join("labels.json")).expect("labels.json"))
            .expect("parse labels");
    let catalog = load_catalog();
    let by_file: BTreeMap<String, Frame> = labels
        .frames
        .iter()
        .cloned()
        .map(|f| (f.file.clone(), f))
        .collect();

    let split_filter = env::args().nth(2);
    let mut all = Stats::new();
    let mut by_tag: BTreeMap<String, Stats> = BTreeMap::new();

    println!(
        "{:<28} {:>5} {:>5} {:>8} {:>8} {:>8} {:>7}  notes",
        "frame", "exp", "got", "qty_ok", "qty_miss", "qty_bad", "name_ok"
    );

    for frame in &labels.frames {
        if let Some(want) = &split_filter {
            if &frame.split != want && want != "all" {
                continue;
            }
        }
        let resolved = resolve_frame(frame, &by_file);
        let path = root.join("frames").join(&frame.file);
        let report = eval_frame(&path, &resolved, catalog.as_ref());
        print_row(&frame.file, &report);
        accumulate(&mut all, &report);
        for tag in &frame.tags {
            accumulate(by_tag.entry(tag.clone()).or_insert_with(Stats::new), &report);
        }
        accumulate(
            by_tag
                .entry(format!("split:{}", frame.split))
                .or_insert_with(Stats::new),
            &report,
        );
    }

    println!();
    print_stats("ALL", &all);
    for (tag, st) in &by_tag {
        print_stats(tag, st);
    }
}

fn resolve_frame(frame: &Frame, by_file: &BTreeMap<String, Frame>) -> Frame {
    let mut out = frame.clone();
    if let Some(src) = &frame.clone_of {
        if let Some(parent) = by_file.get(src) {
            out.give = parent.give.clone();
            out.recv = parent.recv.clone();
        }
    }
    out
}

struct Report {
    panel: bool,
    expect: usize,
    found: usize,
    qty_ok: usize,
    qty_miss: usize,
    qty_bad: usize,
    name_ok: usize,
    name_n: usize,
    detail: String,
}

fn load_catalog() -> Option<Catalog> {
    for p in ["_remote/catalog.json", "catalog.json", "_remote/listing.json"] {
        let path = Path::new(p);
        if let Ok(cat) = Catalog::load(path) {
            if !cat.is_empty() {
                return Some(cat);
            }
        }
        if let Ok(bytes) = fs::read(path) {
            if let Ok(cat) = Catalog::from_listing_json(&bytes) {
                return Some(cat);
            }
        }
    }
    None
}

fn eval_frame(path: &Path, frame: &Frame, catalog: Option<&Catalog>) -> Report {
    let image = match image::open(path) {
        Ok(im) => im.to_rgb8(),
        Err(err) => {
            return Report {
                panel: false,
                expect: frame.give.len() + frame.recv.len(),
                found: 0,
                qty_ok: 0,
                qty_miss: 0,
                qty_bad: 0,
                name_ok: 0,
                name_n: 0,
                detail: format!("open fail: {err}"),
            };
        }
    };
    let (w, h) = image.dimensions();
    let img = RgbImage {
        w,
        h,
        data: image.as_raw(),
    };
    let expect_rows: Vec<&Row> = frame.give.iter().chain(frame.recv.iter()).collect();
    let Some(layout) = geom::find_trade(img) else {
        return Report {
            panel: false,
            expect: expect_rows.len(),
            found: 0,
            qty_ok: 0,
            qty_miss: expect_rows.iter().filter(|r| r.qty != 1).count(),
            qty_bad: 0,
            name_ok: 0,
            name_n: expect_rows.len(),
            detail: "find_trade miss".into(),
        };
    };
    let lines = stalcraft_trade::row_det::detect_rows(img, layout.lists);
    let blocks = geom::split_blocks(&lines);
    let mut item_rects: Vec<Rect> = Vec::new();
    for block in blocks {
        let mut rows = block;
        // Drop chrome only when the row looks like chrome. Blur can hide the
        // grouping/header line; blindly dropping the first row then eats items.
        if !rows.is_empty() && (geom::starts_with_box(img, rows[0]) || looks_like_header(img, rows[0]))
        {
            rows.remove(0);
        }
        if !rows.is_empty() && looks_like_header(img, rows[0]) {
            rows.remove(0);
        }
        item_rects.extend(rows);
    }

    let mut got_qty: Vec<Option<u32>> = item_rects.iter().map(|r| qty::read(img, *r)).collect();
    // Align greedily by expected qty presence: extra header leftovers dropped from the front.
    while got_qty.len() > expect_rows.len() {
        // Drop leftover chrome from the front; if the tail is chrome, drop that.
        if got_qty.last().copied().flatten().is_none() {
            got_qty.pop();
            item_rects.pop();
        } else {
            got_qty.remove(0);
            if !item_rects.is_empty() {
                item_rects.remove(0);
            }
        }
    }

    let mut qty_ok = 0usize;
    let mut qty_miss = 0usize;
    let mut qty_bad = 0usize;
    let mut name_ok = 0usize;
    let mut notes = Vec::new();
    let aliases = std::collections::BTreeMap::new();
    for (i, exp) in expect_rows.iter().enumerate() {
        let got = got_qty.get(i).copied().flatten();
        if let (Some(cat), Some(rect)) = (catalog, item_rects.get(i)) {
            let name_rect = name_crop(img, *rect);
            let mut raw = name_rec::recognize_row(img, name_rect)
                .map(|h| h.text)
                .unwrap_or_default();
            let want = catalog_id(cat, &exp.name, &aliases);
            let mut got_id = catalog_id(cat, &raw, &aliases);
            if got_id.is_none() {
                let plate = geom::rgb_plate(img, name_rect, 48);
                let clahe = geom::clahe_plate(&plate);
                if let Some(hit) = name_rec::recognize_plate(&clahe) {
                    if catalog_id(cat, &hit.text, &aliases).is_some() {
                        raw = hit.text;
                        got_id = catalog_id(cat, &raw, &aliases);
                    }
                }
            }
            if want.is_some() && want == got_id {
                name_ok += 1;
            } else {
                notes.push(format!(
                    "name{i} expect {:?} got {:?} id {:?}",
                    exp.name, raw, got_id
                ));
            }
        }
        if exp.qty == 1 {
            // qty 1 may legally have no «x N»
            if got.is_none() || got == Some(1) {
                qty_ok += 1;
            } else {
                qty_bad += 1;
                notes.push(format!("row{i} expect 1 got {:?}", got));
            }
            continue;
        }
        match got {
            Some(q) if q == exp.qty => qty_ok += 1,
            Some(q) => {
                qty_bad += 1;
                notes.push(format!("row{i} expect {} got {q}", exp.qty));
            }
            None => {
                qty_miss += 1;
                notes.push(format!("row{i} expect {} unread", exp.qty));
            }
        }
    }
    if item_rects.len() != expect_rows.len() {
        notes.push(format!(
            "rows expect {} got {}",
            expect_rows.len(),
            item_rects.len()
        ));
    }

    Report {
        panel: true,
        expect: expect_rows.len(),
        found: item_rects.len().min(expect_rows.len()),
        qty_ok,
        qty_miss,
        qty_bad,
        name_ok,
        name_n: expect_rows.len(),
        detail: notes.join("; "),
    }
}

fn name_crop(img: RgbImage<'_>, rect: Rect) -> Rect {
    match qty::read_mark_scored(img, rect) {
        Some((_, mark_x, x_score)) if x_score >= 0.45 && mark_x - rect.x >= 16 => Rect {
            w: (mark_x - rect.x - 4).max(16),
            ..rect
        },
        _ => rect,
    }
}

fn catalog_id(
    cat: &Catalog,
    name: &str,
    aliases: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    if name.trim().is_empty() {
        return None;
    }
    let parsed = stalcraft_trade::parse::parse_line(name);
    let (n, qty, rank) = if parsed.skip.is_some() {
        (name, 1, None)
    } else {
        (parsed.name.as_str(), parsed.qty, parsed.rank)
    };
    match cat.resolve(n, qty, rank, aliases).2 {
        MatchKind::One { id, .. } => Some(id),
        _ => None,
    }
}

fn looks_like_header(img: RgbImage<'_>, rect: Rect) -> bool {
    // «Вы отдадите / получите (… кг)» has no «x N» and is a short gray label.
    qty::read(img, rect).is_none() && rect.w > 80 && rect.w < 220
}

fn print_row(name: &str, r: &Report) {
    println!(
        "{:<28} {:>5} {:>5} {:>8} {:>8} {:>8} {:>7}  {}",
        name,
        r.expect,
        r.found,
        r.qty_ok,
        r.qty_miss,
        r.qty_bad,
        r.name_ok,
        if r.panel { r.detail.as_str() } else { "NO PANEL" }
    );
}

fn accumulate(st: &mut Stats, r: &Report) {
    st.frames += 1;
    if r.panel {
        st.panel_ok += 1;
    }
    st.expect_rows += r.expect as u32;
    st.found_rows += r.found as u32;
    st.qty_rows += (r.qty_ok + r.qty_miss + r.qty_bad) as u32;
    st.qty_exact += r.qty_ok as u32;
    st.qty_miss += r.qty_miss as u32;
    st.qty_wrong += r.qty_bad as u32;
    st.name_rows += r.name_n as u32;
    st.name_exact += r.name_ok as u32;
}

fn print_stats(name: &str, st: &Stats) {
    let rec = if st.expect_rows == 0 {
        1.0
    } else {
        st.found_rows as f32 / st.expect_rows as f32
    };
    let qacc = if st.qty_rows == 0 {
        1.0
    } else {
        st.qty_exact as f32 / st.qty_rows as f32
    };
    println!(
        "{name}: frames {} panel {}/{} row-recall {:.1}% qty-exact {:.1}% miss {} wrong {} name-id {:.1}%",
        st.frames,
        st.panel_ok,
        st.frames,
        rec * 100.0,
        qacc * 100.0,
        st.qty_miss,
        st.qty_wrong,
        if st.name_rows == 0 {
            100.0
        } else {
            st.name_exact as f32 / st.name_rows as f32 * 100.0
        }
    );
}
