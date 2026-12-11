use std::collections::HashMap;
use std::sync::Arc;

use tiny_skia::Pixmap;

use crate::money::{self, format_num, format_rub, Cut};
use crate::paint::{self, swatch_for};
use crate::text::{Fonts, Weight};
use crate::trade::{RowSource, RowVal, Section, SideValuation};

/// Shown next to the overlay title so releases are recognizable on-screen.
const VERSION_LABEL: &str = concat!("v", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenMode {
    Trade,
    NoGame,
    NoTrade,
}

#[derive(Clone, Debug)]
pub struct ViewModel {
    pub mode: ScreenMode,
    pub region: String,
    pub clock: String,
    pub status: String,
    pub banner: Option<String>,
    pub give: SideView,
    pub recv: SideView,
    pub verdict: Verdict,
    pub selected: Option<(Section, usize)>,
    /// Scan progress 0..1; drawn as a thin bar under the status line.
    pub progress: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct SideView {
    pub title: String,
    pub rows: Vec<RowView>,
    pub total: String,
    pub payout_caption: Option<String>,
    pub payout: Option<String>,
    pub offer_caption: Option<String>,
    pub offer: Option<String>,
    pub dim_total: bool,
}

#[derive(Clone, Debug)]
pub struct RowView {
    pub name: String,
    pub alias: String,
    pub qty: u32,
    pub item_id: Option<String>,
    pub meta: String,
    pub sum: String,
    pub net: Option<String>,
    pub swatch: [u8; 4],
    pub warn: bool,
    pub icon: Option<Arc<[u8]>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Good(String),
    Bad(String),
    Even(String),
    Partial(String),
    Pending(String),
    Empty,
}

#[derive(Clone, Debug)]
pub enum Hit {
    Drag,
    Row {
        section: Section,
        index: usize,
        rect: [f32; 4],
    },
}

pub struct Rendered {
    pub pixmap: Pixmap,
    pub panel_x: f32,
    pub panel_y: f32,
    pub panel_w: f32,
    pub panel_h: f32,
    pub hits: Vec<Hit>,
}

pub fn present(
    region: &str,
    clock: &str,
    status: &str,
    banner: Option<String>,
    mode: ScreenMode,
    give_src: &SideValuation,
    recv_src: &SideValuation,
    selected: Option<(Section, usize)>,
    icons: &HashMap<String, Arc<[u8]>>,
    cut: Cut,
) -> ViewModel {
    let give = side_view("Вы отдаёте", give_src, icons, cut, false);
    let recv = side_view("Вы получаете", recv_src, icons, cut, true);
    let verdict = verdict_of(mode, give_src, recv_src, &give, &recv, cut);
    ViewModel {
        mode,
        region: region.to_ascii_uppercase(),
        clock: clock.to_string(),
        status: status.to_string(),
        banner,
        give,
        recv,
        verdict,
        selected,
        progress: None,
    }
}

fn verdict_of(
    mode: ScreenMode,
    give_src: &SideValuation,
    recv_src: &SideValuation,
    give: &SideView,
    recv: &SideView,
    cut: Cut,
) -> Verdict {
    if mode != ScreenMode::Trade {
        return Verdict::Empty;
    }
    if give.rows.is_empty() && recv.rows.is_empty() {
        return Verdict::Empty;
    }
    if give_src.pending + recv_src.pending > 0 {
        return Verdict::Pending("Считаю цены…".into());
    }
    let (_, give_payout, _) = fold_money(give_src, cut);
    let (_, _, recv_offer) = fold_money(recv_src, cut);
    let missing = give_src.missing + recv_src.missing;
    if !cut.active() {
        let diff = recv_src.known_total - give_src.known_total;
        return plain_verdict(missing, diff);
    }
    if give.rows.is_empty() {
        return Verdict::Good(format!("За его предметы можно дать {}", format_rub(recv_offer)));
    }
    let diff = recv_offer - give_payout;
    if missing > 0 {
        return Verdict::Partial(format!("Без цены: {missing}  ·  после комиссий {}", signed(diff)));
    }
    if cut.own_bps > 0 {
        if diff > 0 {
            Verdict::Good(format!("С вашей комиссией можно дать ещё {}", format_rub(diff)))
        } else if diff < 0 {
            Verdict::Bad(format!("С вашей комиссией переплата {}", format_rub(-diff)))
        } else {
            Verdict::Even("С вашей комиссией сошлось".into())
        }
    } else if diff > 0 {
        Verdict::Good(format!("После аукциона вам останется на {} больше", format_rub(diff)))
    } else if diff < 0 {
        Verdict::Bad(format!("После аукциона вы отдаёте на {} больше", format_rub(-diff)))
    } else {
        Verdict::Even("После комиссии аукциона сошлось".into())
    }
}

fn plain_verdict(missing: u32, diff: i64) -> Verdict {
    if missing > 0 {
        Verdict::Partial(format!("Без цены: {missing}  ·  по известным {}", signed(diff)))
    } else if diff > 0 {
        Verdict::Good(format!("Вам выгоднее на {}", format_rub(diff)))
    } else if diff < 0 {
        Verdict::Bad(format!("Вы отдаёте на {} больше", format_rub(-diff)))
    } else {
        Verdict::Even("Оценки сошлись".into())
    }
}

fn fold_money(side: &SideValuation, cut: Cut) -> (i64, i64, i64) {
    let mut gross = 0i64;
    let mut payout = 0i64;
    let mut offer = 0i64;
    for row in &side.rows {
        let Some(sum) = row.sum else { continue };
        if !matches!(row.source, RowSource::Live | RowSource::History | RowSource::Custom) {
            continue;
        }
        gross = gross.saturating_add(sum);
        payout = payout.saturating_add(cut.payout(sum));
        offer = offer.saturating_add(cut.offer(sum));
    }
    (gross, payout, offer)
}

/// Rubles for Ctrl+Shift+R: selected row unit price, else «можно дать» for their side.
pub fn clipboard_price_rub(
    give: &SideValuation,
    recv: &SideValuation,
    selected: Option<(Section, usize)>,
    cut: Cut,
) -> Option<i64> {
    if let Some((section, index)) = selected {
        let side = match section {
            Section::Give => give,
            Section::Recv => recv,
        };
        if let Some(row) = side.rows.get(index) {
            if let Some(unit) = row.unit.filter(|&u| u > 0) {
                return Some(unit);
            }
            if let Some(sum) = row.sum.filter(|&u| u > 0) {
                return Some(sum);
            }
        }
    }
    let (_, _, offer) = fold_money(recv, cut);
    if offer > 0 {
        return Some(offer);
    }
    if recv.known_total > 0 {
        return Some(recv.known_total);
    }
    let (_, _, give_offer) = fold_money(give, cut);
    if give_offer > 0 {
        return Some(give_offer);
    }
    (give.known_total > 0).then_some(give.known_total)
}

fn side_view(
    title: &str,
    side: &SideValuation,
    icons: &HashMap<String, Arc<[u8]>>,
    cut: Cut,
    payable: bool,
) -> SideView {
    let rows = side
        .rows
        .iter()
        .map(|row| row_view(row, icons, cut, payable))
        .collect::<Vec<_>>();
    let dim = side.missing > 0 || side.pending > 0 || rows.is_empty();
    let total = if rows.is_empty() {
        "пусто".into()
    } else if side.pending > 0 && side.known_total == 0 {
        "считаю…".into()
    } else if dim {
        format!("от {}", format_rub(side.known_total))
    } else {
        format_rub(side.known_total)
    };
    let (_, payout, offer) = fold_money(side, cut);
    let show = payout > 0 || offer > 0;
    let (payout_caption, payout_text) = if show && cut.auction_bps > 0 {
        let caption = if payable && cut.own_bps == 0 {
            format!("можно дать · после {}%", money::format_percent(cut.auction_bps as f64 / 100.0))
        } else {
            format!("на руки · после {}%", money::format_percent(cut.auction_bps as f64 / 100.0))
        };
        (Some(caption), Some(money_text(dim, if payable && cut.own_bps == 0 { offer } else { payout })))
    } else {
        (None, None)
    };
    let (offer_caption, offer_text) = if show && payable && cut.own_bps > 0 {
        (
            Some(format!(
                "можно дать · ваша {}%",
                money::format_percent(cut.own_bps as f64 / 100.0)
            )),
            Some(money_text(dim, offer)),
        )
    } else {
        (None, None)
    };
    SideView {
        title: title.into(),
        rows,
        total,
        payout_caption,
        payout: payout_text,
        offer_caption,
        offer: offer_text,
        dim_total: dim,
    }
}

fn money_text(dim: bool, value: i64) -> String {
    if dim {
        format!("от {}", format_rub(value))
    } else {
        format_rub(value)
    }
}

fn row_view(row: &RowVal, icons: &HashMap<String, Arc<[u8]>>, cut: Cut, payable: bool) -> RowView {
    let rank = row
        .rank
        .map(|r| r.label())
        .or_else(|| crate::parse::rank_of_color(&row.color).map(|r| r.label()))
        .unwrap_or("");
    let plus = row
        .upgrade
        .map(|n| format!("+{n}"))
        .unwrap_or_default();
    let price = match row.unit {
        Some(v) => format!("{} / шт", format_num(v)),
        None => String::new(),
    };
    let mut meta_parts = Vec::new();
    if !rank.is_empty() {
        meta_parts.push(rank.to_string());
    }
    if !plus.is_empty() {
        meta_parts.push(plus);
    }
    if !row.detail.is_empty() {
        meta_parts.push(row.detail.clone());
    }
    if !price.is_empty() {
        meta_parts.push(price);
    }
    let sum = match row.sum {
        Some(v) => format_num(v),
        None => "—".into(),
    };
    let net = row.sum.and_then(|value| {
        if !matches!(row.source, RowSource::Live | RowSource::History | RowSource::Custom) {
            return None;
        }
        if payable && cut.active() {
            Some(format!("дать {}", format_num(cut.offer(value))))
        } else if cut.auction_bps > 0 {
            Some(format!("на руки {}", format_num(cut.payout(value))))
        } else {
            None
        }
    });
    let icon = row.item_id.as_ref().and_then(|id| icons.get(id).cloned());
    RowView {
        name: row.name.clone(),
        alias: row.alias.clone(),
        qty: row.qty,
        item_id: row.item_id.clone(),
        meta: meta_parts.join("  ·  "),
        sum,
        net,
        swatch: swatch_for(&row.color),
        warn: row.warn || matches!(row.source, RowSource::Unmatched | RowSource::Empty | RowSource::Error | RowSource::Ambiguous),
        icon,
    }
}

fn signed(value: i64) -> String {
    if value > 0 {
        format!("+{}", format_rub(value))
    } else if value < 0 {
        format_rub(value)
    } else {
        format_rub(0)
    }
}

pub fn render_overlay(fonts: &mut Fonts, vm: &ViewModel, scale: f32, scroll: i32, max_h: f32) -> Rendered {
    if vm.mode != ScreenMode::Trade {
        return render_note(fonts, vm, scale);
    }
    let s = scale.max(1.0);
    let margin = 18.0 * s;
    let width = 460.0 * s;
    let pad = 16.0 * s;
    let row_h = 64.0 * s;
    let natural = measure(vm, s, pad, row_h);
    let height = natural.min(max_h.max(220.0 * s));
    let mut pixmap = Pixmap::new((width + margin * 2.0) as u32, (height + margin * 2.0) as u32)
        .expect("pixmap");
    let x = margin;
    let y = margin;
    paint::fill_round(&mut pixmap, x + 5.0 * s, y + 8.0 * s, width, height, 16.0 * s, [0, 0, 0, 90]);
    paint::fill_round(&mut pixmap, x, y, width, height, 14.0 * s, paint::BG);
    paint::stroke_round(&mut pixmap, x, y, width, height, 14.0 * s, s.max(1.0), paint::LINE);

    let mut hits = Vec::new();
    hits.push(Hit::Drag);

    let mut cy = y + 16.0 * s;
    fonts.draw(
        &mut pixmap,
        Weight::Semibold,
        12.0 * s,
        paint::GOLD,
        x + pad,
        cy + 12.0 * s,
        "ОЦЕНКА ОБМЕНА",
    );
    let ver = VERSION_LABEL;
    let title_w = fonts.width(Weight::Semibold, 12.0 * s, "ОЦЕНКА ОБМЕНА");
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        11.0 * s,
        paint::MUTED,
        x + pad + title_w + 8.0 * s,
        cy + 12.0 * s,
        ver,
    );
    let region = format!("{}  ·  {}", vm.region, vm.clock);
    let rw = fonts.width(Weight::Regular, 12.5 * s, &region);
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        12.5 * s,
        paint::MUTED,
        x + width - pad - rw,
        cy + 12.0 * s,
        &region,
    );
    cy += 28.0 * s;
    paint::fill_round(&mut pixmap, x + pad, cy, width - pad * 2.0, 2.0 * s, 1.0, paint::GOLD);
    cy += 12.0 * s;

    if let Some(banner) = &vm.banner {
        let bh = 28.0 * s;
        paint::fill_round(&mut pixmap, x + pad, cy, width - pad * 2.0, bh, 8.0 * s, [240, 168, 96, 28]);
        let text = fonts.ellipsize(Weight::Regular, 12.5 * s, banner, width - pad * 2.0 - 16.0 * s);
        fonts.draw(
            &mut pixmap,
            Weight::Regular,
            12.5 * s,
            paint::WARN,
            x + pad + 8.0 * s,
            cy + 18.0 * s,
            &text,
        );
        cy += bh + 8.0 * s;
    }

    let footer_h = 72.0 * s;
    let verdict_h = if matches!(vm.verdict, Verdict::Empty) { 0.0 } else { 44.0 * s };
    let bottom_reserve = footer_h + verdict_h + 8.0 * s;
    let list_top = cy;
    let list_bottom = y + height - bottom_reserve;
    let mut draw_y = list_top - scroll as f32;

    draw_y = draw_side(
        fonts,
        &mut pixmap,
        &mut hits,
        vm,
        Section::Give,
        &vm.give,
        x,
        width,
        pad,
        row_h,
        s,
        draw_y,
        list_top,
        list_bottom,
    );
    draw_y += 6.0 * s;
    draw_y = draw_side(
        fonts,
        &mut pixmap,
        &mut hits,
        vm,
        Section::Recv,
        &vm.recv,
        x,
        width,
        pad,
        row_h,
        s,
        draw_y,
        list_top,
        list_bottom,
    );
    let _ = draw_y;

    let mut fy = y + height - bottom_reserve + 4.0 * s;
    if verdict_h > 0.0 {
        let (fill, ink, text) = match &vm.verdict {
            Verdict::Good(t) => ([72, 214, 156, 28], paint::GOOD, t.clone()),
            Verdict::Bad(t) => ([255, 107, 118, 28], paint::BAD, t.clone()),
            Verdict::Even(t) => ([130, 170, 255, 24], paint::ACCENT, t.clone()),
            Verdict::Partial(t) => ([240, 168, 96, 28], paint::WARN, t.clone()),
            Verdict::Pending(t) => ([130, 170, 255, 18], paint::MUTED, t.clone()),
            Verdict::Empty => ([0, 0, 0, 0], paint::MUTED, String::new()),
        };
        paint::fill_round(&mut pixmap, x + pad, fy, width - pad * 2.0, verdict_h - 6.0 * s, 10.0 * s, fill);
        let label = fonts.ellipsize(Weight::Semibold, 14.0 * s, &text, width - pad * 2.0 - 20.0 * s);
        let lw = fonts.width(Weight::Semibold, 14.0 * s, &label);
        fonts.draw(
            &mut pixmap,
            Weight::Semibold,
            14.0 * s,
            ink,
            x + (width - lw) / 2.0,
            fy + 22.0 * s,
            &label,
        );
        fy += verdict_h;
    }
    let hint = "Ctrl+Shift+E скан   R цена   P цены";
    let hw = fonts.width(Weight::Regular, 11.5 * s, hint);
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        11.5 * s,
        paint::MUTED,
        x + (width - hw) / 2.0,
        fy + 12.0 * s,
        hint,
    );
    let hint2 = "Ctrl+Shift+H скрыть/тишина   Ctrl+Shift+Q выход";
    let hw2 = fonts.width(Weight::Regular, 11.5 * s, hint2);
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        11.5 * s,
        paint::MUTED,
        x + (width - hw2) / 2.0,
        fy + 28.0 * s,
        hint2,
    );
    if !vm.status.is_empty() {
        let st = fonts.ellipsize(Weight::Regular, 11.0 * s, &vm.status, width - pad * 2.0);
        let sw = fonts.width(Weight::Regular, 11.0 * s, &st);
        fonts.draw(
            &mut pixmap,
            Weight::Regular,
            11.0 * s,
            paint::MUTED,
            x + (width - sw) / 2.0,
            fy + 46.0 * s,
            &st,
        );
    }
    if let Some(p) = vm.progress {
        let bw = width - pad * 2.0;
        let by = fy + 58.0 * s;
        paint::fill_round(&mut pixmap, x + pad, by, bw, 4.0 * s, 2.0 * s, paint::LINE);
        let fw = (bw * p.clamp(0.0, 1.0)).max(4.0 * s);
        paint::fill_round(&mut pixmap, x + pad, by, fw, 4.0 * s, 2.0 * s, paint::GOLD);
    }

    Rendered {
        pixmap,
        panel_x: x,
        panel_y: y,
        panel_w: width,
        panel_h: height,
        hits,
    }
}

fn measure(vm: &ViewModel, s: f32, pad: f32, row_h: f32) -> f32 {
    let mut h = 16.0 * s + 28.0 * s + 12.0 * s;
    if vm.banner.is_some() {
        h += 36.0 * s;
    }
    h += side_height(&vm.give, s, row_h);
    h += 6.0 * s;
    h += side_height(&vm.recv, s, row_h);
    h += if matches!(vm.verdict, Verdict::Empty) { 0.0 } else { 44.0 * s };
    h += 72.0 * s;
    h += pad;
    h
}

fn side_height(side: &SideView, s: f32, row_h: f32) -> f32 {
    let rows = if side.rows.is_empty() {
        row_h
    } else {
        side.rows.len() as f32 * (row_h + 6.0 * s)
    };
    let lines = 1 + usize::from(side.payout.is_some()) + usize::from(side.offer.is_some());
    20.0 * s + rows + lines as f32 * 18.0 * s + 6.0 * s
}

fn draw_side(
    fonts: &mut Fonts,
    pixmap: &mut Pixmap,
    hits: &mut Vec<Hit>,
    vm: &ViewModel,
    section: Section,
    side: &SideView,
    x: f32,
    width: f32,
    pad: f32,
    row_h: f32,
    s: f32,
    mut y: f32,
    clip_top: f32,
    clip_bottom: f32,
) -> f32 {
    if y + 18.0 * s > clip_top && y < clip_bottom {
        fonts.draw(pixmap, Weight::Semibold, 12.0 * s, paint::MUTED, x + pad, y + 12.0 * s, &side.title);
    }
    y += 20.0 * s;
    if side.rows.is_empty() {
        if y + row_h > clip_top && y < clip_bottom {
            fonts.draw(pixmap, Weight::Regular, 13.0 * s, paint::MUTED, x + pad, y + 22.0 * s, "пусто");
        }
        y += row_h;
    }
    for (index, row) in side.rows.iter().enumerate() {
        let visible = y + row_h > clip_top && y + row_h <= clip_bottom;
        if visible {
            let on = vm.selected == Some((section, index));
            let bg = if on { paint::BG_ROW_ON } else { paint::BG_ROW };
            paint::fill_round(pixmap, x + pad - 6.0 * s, y, width - pad * 2.0 + 12.0 * s, row_h, 8.0 * s, bg);
            let sw = 22.0 * s;
            paint::fill_round(pixmap, x + pad, y + 16.0 * s, sw, sw, 6.0 * s, row.swatch);
            if let Some(icon) = &row.icon {
                blit_icon(pixmap, icon, x + pad, y + 16.0 * s, sw);
            } else if let Some(ch) = row.name.chars().find(|c| c.is_alphabetic()) {
                let letter = ch.to_uppercase().to_string();
                let lw = fonts.width(Weight::Semibold, 11.0 * s, &letter);
                fonts.draw(
                    pixmap,
                    Weight::Semibold,
                    11.0 * s,
                    [16, 18, 22, 255],
                    x + pad + (sw - lw) / 2.0,
                    y + 16.0 * s + 15.0 * s,
                    &letter,
                );
            }
            let text_x = x + pad + sw + 8.0 * s;
            let qty = format!("× {}", row.qty);
            let qw = fonts.width(Weight::Semibold, 13.0 * s, &qty);
            let name_max = width - pad - (text_x - x) - qw - 12.0 * s;
            let name = fonts.ellipsize(Weight::Semibold, 14.5 * s, &row.name, name_max.max(40.0));
            let name_color = if row.warn { paint::WARN } else { paint::TEXT };
            fonts.draw(pixmap, Weight::Semibold, 14.5 * s, name_color, text_x, y + 16.0 * s, &name);
            fonts.draw(
                pixmap,
                Weight::Semibold,
                13.0 * s,
                paint::TEXT,
                x + width - pad - qw,
                y + 16.0 * s,
                &qty,
            );
            let sum_w = fonts.width(Weight::Semibold, 13.0 * s, &row.sum);
            let meta_max = width - pad - (text_x - x) - sum_w - 12.0 * s;
            let meta = fonts.ellipsize(Weight::Regular, 11.5 * s, &row.meta, meta_max.max(40.0));
            fonts.draw(pixmap, Weight::Regular, 11.5 * s, paint::MUTED, text_x, y + 34.0 * s, &meta);
            fonts.draw(
                pixmap,
                Weight::Semibold,
                13.0 * s,
                paint::GOLD,
                x + width - pad - sum_w,
                y + 34.0 * s,
                &row.sum,
            );
            if let Some(net) = &row.net {
                let nw = fonts.width(Weight::Regular, 11.0 * s, net);
                fonts.draw(
                    pixmap,
                    Weight::Regular,
                    11.0 * s,
                    paint::GOOD,
                    x + width - pad - nw,
                    y + 50.0 * s,
                    net,
                );
            }
            hits.push(Hit::Row {
                section,
                index,
                rect: [x + pad - 6.0 * s, y, width - pad * 2.0 + 12.0 * s, row_h],
            });
        }
        y += row_h + 6.0 * s;
    }
    let mut line_y = y;
    draw_money_line(fonts, pixmap, x, width, pad, s, line_y, clip_top, clip_bottom, "итого", &side.total, if side.dim_total { paint::MUTED } else { paint::GOLD });
    line_y += 18.0 * s;
    if let (Some(caption), Some(value)) = (&side.payout_caption, &side.payout) {
        draw_money_line(fonts, pixmap, x, width, pad, s, line_y, clip_top, clip_bottom, caption, value, if side.dim_total { paint::MUTED } else { paint::TEXT });
        line_y += 18.0 * s;
    }
    if let (Some(caption), Some(value)) = (&side.offer_caption, &side.offer) {
        draw_money_line(fonts, pixmap, x, width, pad, s, line_y, clip_top, clip_bottom, caption, value, if side.dim_total { paint::MUTED } else { paint::GOOD });
        line_y += 18.0 * s;
    }
    line_y + 6.0 * s
}

fn draw_money_line(
    fonts: &mut Fonts,
    pixmap: &mut Pixmap,
    x: f32,
    width: f32,
    pad: f32,
    s: f32,
    y: f32,
    clip_top: f32,
    clip_bottom: f32,
    caption: &str,
    value: &str,
    value_color: [u8; 4],
) {
    if y + 16.0 * s <= clip_top || y + 16.0 * s > clip_bottom {
        return;
    }
    let vw = fonts.width(Weight::Semibold, 13.0 * s, value);
    let caption = fonts.ellipsize(Weight::Regular, 12.0 * s, caption, (width - pad * 2.0 - vw - 12.0 * s).max(40.0));
    fonts.draw(pixmap, Weight::Regular, 12.0 * s, paint::MUTED, x + pad, y + 4.0 * s, &caption);
    fonts.draw(pixmap, Weight::Semibold, 13.0 * s, value_color, x + width - pad - vw, y + 4.0 * s, value);
}

fn blit_icon(pixmap: &mut Pixmap, rgba: &[u8], x: f32, y: f32, size: f32) {
    if rgba.len() < 32 * 32 * 4 {
        return;
    }
    let pw = pixmap.width();
    let ph = pixmap.height();
    let pixels = pixmap.pixels_mut();
    let n = size.round().max(1.0) as i32;
    for py in 0..n {
        for px in 0..n {
            let dx = x as i32 + px;
            let dy = y as i32 + py;
            if dx < 0 || dy < 0 || dx as u32 >= pw || dy as u32 >= ph {
                continue;
            }
            let sx = (px as u32 * 32 / n as u32).min(31);
            let sy = (py as u32 * 32 / n as u32).min(31);
            let i = ((sy * 32 + sx) * 4) as usize;
            let a = rgba[i + 3];
            if a < 8 {
                continue;
            }
            let idx = (dy as u32 * pw + dx as u32) as usize;
            // Reuse the text blender by drawing through a 1-pixel coverage via public path.
            // Local blend matches text::blend.
            blend_icon(&mut pixels[idx], rgba[i], rgba[i + 1], rgba[i + 2], a);
        }
    }
}

fn blend_icon(dst: &mut tiny_skia::PremultipliedColorU8, sr: u8, sg: u8, sb: u8, sa: u8) {
    let sa_u = sa as u32;
    let da = dst.alpha() as u32;
    let inv = 255 - sa_u;
    let oa = sa_u + da * inv / 255;
    if oa == 0 {
        return;
    }
    let un = |c: u8, a: u8| -> u32 {
        if a == 0 { 0 } else { (c as u32 * 255 / a as u32).min(255) }
    };
    let dr = un(dst.red(), dst.alpha());
    let dg = un(dst.green(), dst.alpha());
    let db = un(dst.blue(), dst.alpha());
    let or = ((sr as u32 * sa_u + dr * da * inv / 255) / oa).min(255) as u8;
    let og = ((sg as u32 * sa_u + dg * da * inv / 255) / oa).min(255) as u8;
    let ob = ((sb as u32 * sa_u + db * da * inv / 255) / oa).min(255) as u8;
    if let Some(color) = tiny_skia::PremultipliedColorU8::from_rgba(or, og, ob, oa as u8) {
        *dst = color;
    }
}

fn render_note(fonts: &mut Fonts, vm: &ViewModel, scale: f32) -> Rendered {
    let s = scale.max(1.0);
    let margin = 16.0 * s;
    let width = 340.0 * s;
    let height = 132.0 * s;
    let mut pixmap = Pixmap::new((width + margin * 2.0) as u32, (height + margin * 2.0) as u32).expect("pixmap");
    let x = margin;
    let y = margin;
    paint::fill_round(&mut pixmap, x + 4.0 * s, y + 6.0 * s, width, height, 16.0 * s, [0, 0, 0, 80]);
    paint::fill_round(&mut pixmap, x, y, width, height, 14.0 * s, paint::BG);
    paint::stroke_round(&mut pixmap, x, y, width, height, 14.0 * s, s.max(1.0), paint::LINE);
    let title = match vm.mode {
        ScreenMode::NoGame => "STALCRAFT не найден",
        _ => "Окно обмена не видно",
    };
    fonts.draw(&mut pixmap, Weight::Semibold, 16.0 * s, paint::TEXT, x + 16.0 * s, y + 32.0 * s, title);
    let tw = fonts.width(Weight::Semibold, 16.0 * s, title);
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        11.5 * s,
        paint::MUTED,
        x + 16.0 * s + tw + 8.0 * s,
        y + 32.0 * s,
        VERSION_LABEL,
    );
    let body = if vm.status.is_empty() {
        match vm.mode {
            ScreenMode::NoGame => "Запустите игру в окне или без рамки".to_string(),
            _ => "Откройте обмен — список слева прочитается сам".to_string(),
        }
    } else {
        vm.status.clone()
    };
    let body = fonts.ellipsize(Weight::Regular, 12.5 * s, &body, width - 32.0 * s);
    fonts.draw(&mut pixmap, Weight::Regular, 12.5 * s, paint::MUTED, x + 16.0 * s, y + 56.0 * s, &body);
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        12.0 * s,
        paint::GOLD,
        x + 16.0 * s,
        y + 86.0 * s,
        "Ctrl+Shift+E  сканировать",
    );
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        12.0 * s,
        paint::MUTED,
        x + 16.0 * s,
        y + 108.0 * s,
        "Ctrl+Shift+H скрыть · Ctrl+Shift+Q выход",
    );
    Rendered {
        pixmap,
        panel_x: x,
        panel_y: y,
        panel_w: width,
        panel_h: height,
        hits: vec![Hit::Drag],
    }
}

pub fn content_overflow(vm: &ViewModel, scale: f32, max_h: f32) -> i32 {
    if vm.mode != ScreenMode::Trade {
        return 0;
    }
    let s = scale.max(1.0);
    let natural = measure(vm, s, 16.0 * s, 64.0 * s);
    let height = natural.min(max_h.max(220.0 * s));
    (natural - height).max(0.0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trade::{RowSource, RowVal, SideValuation};

    fn priced(sum: i64) -> SideValuation {
        SideValuation {
            rows: vec![RowVal {
                name: "Кисель".into(),
                alias: String::new(),
                qty: 1,
                item_id: None,
                color: "DEFAULT".into(),
                unit: Some(sum),
                sum: Some(sum),
                source: RowSource::Live,
                detail: String::new(),
                warn: false,
                rank: None,
                upgrade: None,
            }],
            known_total: sum,
            missing: 0,
            pending: 0,
        }
    }

    fn empty() -> SideValuation {
        SideValuation { rows: Vec::new(), known_total: 0, missing: 0, pending: 0 }
    }

    #[test]
    fn clipboard_copies_offer_or_selected_unit() {
        let cut = Cut::new(5.0, 10.0);
        let recv = priced(100_000);
        assert_eq!(
            clipboard_price_rub(&empty(), &recv, None, cut),
            Some(85_500)
        );
        assert_eq!(
            clipboard_price_rub(&empty(), &recv, Some((Section::Recv, 0)), cut),
            Some(100_000)
        );
    }

    #[test]
    fn empty_offer_is_what_you_can_pay_after_both_cuts() {
        let vm = present(
            "ru",
            "",
            "",
            None,
            ScreenMode::Trade,
            &empty(),
            &priced(100_000),
            None,
            &HashMap::new(),
            Cut::new(5.0, 10.0),
        );
        assert_eq!(
            vm.verdict,
            Verdict::Good("За его предметы можно дать 85 500 руб.".into())
        );
        assert_eq!(vm.recv.offer.as_deref(), Some("85 500 руб."));
        assert_eq!(vm.recv.payout.as_deref(), Some("95 000 руб."));
        assert_eq!(vm.recv.rows[0].net.as_deref(), Some("дать 85 500"));
    }

    #[test]
    fn zero_fees_keep_the_plain_comparison() {
        let vm = present(
            "ru",
            "",
            "",
            None,
            ScreenMode::Trade,
            &priced(40_000),
            &priced(100_000),
            None,
            &HashMap::new(),
            Cut::new(0.0, 0.0),
        );
        assert_eq!(vm.verdict, Verdict::Good("Вам выгоднее на 60 000 руб.".into()));
        assert!(vm.recv.payout.is_none());
        assert!(vm.recv.rows[0].net.is_none());
    }
}
