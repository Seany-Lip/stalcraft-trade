//! List-row detector for the trade strip.
//! Primary path is a polarity-free contrast projection (dark, light, gray,
//! blurred). `ink_mask`/`strip_lines` remain the geometric fallback.

use crate::geom::{self, InkMask, Rect, RgbImage};

/// Detect item/chrome rows in the left list strip.
pub fn detect_rows(img: RgbImage<'_>, strip: Rect) -> Vec<Rect> {
    let strip = clamp(img, strip);
    let peak = peak_lines(img, strip);
    let contrast = contrast_lines(img, strip);
    let classic = geom::strip_lines(img, strip);
    let proj = projection_lines(img, strip);
    let mut alt = Vec::new();
    let mut alt_score = 0;
    for cand in [peak, contrast, proj] {
        let filtered = filter_list_rows(strip, cand);
        let sc = score_lines(strip, &filtered);
        if sc > alt_score {
            alt_score = sc;
            alt = filtered;
        }
    }
    let classic_tight = classic.iter().filter(|r| r.w * 4 <= strip.w * 3).count();
    // Native / light lists: classic already returns tight right-aligned boxes.
    let mut chosen = if classic_tight >= 2 && classic.len() >= alt.len() && classic.len() >= 6 {
        classic
    } else if classic_tight >= 2 && alt.iter().all(|r| r.w * 4 > strip.w * 3) && classic.len() >= 6 {
        classic
    } else if !alt.is_empty() && alt.len() > classic.len() {
        alt
    } else if !classic.is_empty() {
        classic
    } else {
        alt
    };
    if chosen.len() < 6 {
        // Blur / fog: classic ink thins out. Retry on an unsharp strip.
        let (w, h, data) = geom::unsharp_crop(img, strip);
        let view = RgbImage {
            w,
            h,
            data: &data,
        };
        let local = Rect {
            x: 0,
            y: 0,
            w: w as i32,
            h: h as i32,
        };
        let sharp: Vec<Rect> = geom::strip_lines(view, local)
            .into_iter()
            .map(|r| Rect {
                x: r.x + strip.x,
                y: r.y + strip.y,
                w: r.w,
                h: r.h,
            })
            .collect();
        if sharp.len() > chosen.len() {
            chosen = sharp;
        }
    }
    fill_pitch_gaps(chosen)
}

/// Trade lists have a nearly constant row pitch. If fog drops one line,
/// put the missing slot back so later quantities stay aligned.
fn fill_pitch_gaps(mut lines: Vec<Rect>) -> Vec<Rect> {
    if lines.len() < 3 {
        return lines;
    }
    lines.sort_by_key(|r| r.y);
    let mut pitches: Vec<i32> = lines.windows(2).map(|w| w[1].y - w[0].y).collect();
    pitches.sort_unstable();
    let pitch = pitches[pitches.len() / 2].max(12);
    let mut out = Vec::new();
    for (i, r) in lines.iter().enumerate() {
        if i > 0 {
            let prev = out.last().copied().unwrap_or(lines[i - 1]);
            let gap = r.y - prev.y;
            if gap >= pitch * 2 - 2 && gap <= pitch * 2 + pitch / 2 {
                out.push(Rect {
                    x: r.x.min(prev.x),
                    y: prev.y + pitch,
                    w: r.w.max(prev.w),
                    h: r.h.max(prev.h),
                });
            }
        }
        out.push(*r);
    }
    out
}

fn score_lines(strip: Rect, lines: &[Rect]) -> i32 {
    if lines.is_empty() {
        return 0;
    }
    let mut score = (lines.len() as i32) * 12;
    let mut heights: Vec<i32> = lines.iter().map(|r| r.h).collect();
    heights.sort_unstable();
    let med_h = heights[heights.len() / 2];
    if (12..=36).contains(&med_h) {
        score += 20;
    }
    for r in lines {
        if strip.right() - r.right() <= 36 {
            score += 4;
        }
        if r.w >= 48 {
            score += 2;
        }
        if !(10..=44).contains(&r.h) {
            score -= 8;
        }
    }
    score
}

fn filter_list_rows(strip: Rect, lines: Vec<Rect>) -> Vec<Rect> {
    let mut out: Vec<Rect> = lines
        .into_iter()
        .filter(|r| {
            r.w >= 24
                && r.w * 5 <= strip.w * 4
                && (10..=48).contains(&r.h)
                && strip.right() - r.right() <= 56
                && r.y >= strip.y - 2
                && r.bottom() <= strip.bottom() + 2
        })
        .collect();
    out.sort_by_key(|r| r.y);
    // Drop near-duplicates from stacked detectors.
    let mut dedup: Vec<Rect> = Vec::new();
    for r in out {
        if let Some(prev) = dedup.last() {
            if (r.y - prev.y).abs() <= 4 {
                if r.w > prev.w {
                    *dedup.last_mut().unwrap() = r;
                }
                continue;
            }
        }
        dedup.push(r);
    }
    dedup
}

/// Peak picker on a contrast projection. Survives blur where a hard ink
/// threshold merges or drops rows.
fn peak_lines(img: RgbImage<'_>, strip: Rect) -> Vec<Rect> {
    if strip.w < 16 || strip.h < 16 {
        return Vec::new();
    }
    let x0 = strip.x + strip.w * 20 / 100;
    let mut score = vec![0f32; strip.h as usize];
    for ly in 0..strip.h {
        let y = strip.y + ly;
        let mut acc = 0f32;
        let mut n = 0f32;
        let mut x = x0;
        while x < strip.right() {
            let lu = luma(img.pixel(x, y));
            let lm = local_mean(img, x, y, 5);
            acc += (lu - lm).abs();
            n += 1.0;
            x += 1;
        }
        score[ly as usize] = acc / n.max(1.0);
    }
    // Smooth
    let mut sm = score.clone();
    for i in 1..score.len().saturating_sub(1) {
        sm[i] = (score[i - 1] + score[i] * 2.0 + score[i + 1]) / 4.0;
    }
    let mut sorted = sm.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p60 = sorted[sorted.len() * 60 / 100];
    let p90 = sorted[sorted.len() * 90 / 100];
    let thr = (p60 + (p90 - p60) * 0.35).max(1.6);
    let mut peaks = Vec::new();
    for i in 2..sm.len().saturating_sub(2) {
        if sm[i] >= thr && sm[i] >= sm[i - 1] && sm[i] >= sm[i + 1] && sm[i] >= sm[i - 2] {
            if peaks.last().map(|p: &usize| i - *p >= 10).unwrap_or(true) {
                peaks.push(i);
            } else if sm[i] > sm[*peaks.last().unwrap()] {
                *peaks.last_mut().unwrap() = i;
            }
        }
    }
    let mut lines = Vec::new();
    for p in peaks {
        let mut y0 = p;
        let mut y1 = p;
        while y0 > 0 && sm[y0] >= thr * 0.55 {
            y0 -= 1;
        }
        while y1 + 1 < sm.len() && sm[y1] >= thr * 0.55 {
            y1 += 1;
        }
        let hh = (y1 - y0 + 1) as i32;
        if !(9..=42).contains(&hh) {
            continue;
        }
        if let Some(rect) = ink_bounds(img, strip, y0 as i32, y1 as i32) {
            lines.push(rect);
        }
    }
    lines
}

fn projection_lines(img: RgbImage<'_>, strip: Rect) -> Vec<Rect> {
    let strip = clamp(img, strip);
    if strip.w < 16 || strip.h < 16 {
        return Vec::new();
    }
    let x0 = strip.x + strip.w * 25 / 100;
    let mut score = vec![0f32; strip.h as usize];
    for ly in 0..strip.h {
        let y = strip.y + ly;
        let mut vals = Vec::new();
        let mut x = x0;
        while x < strip.right() {
            vals.push(luma(img.pixel(x, y)));
            x += 1;
        }
        if vals.is_empty() {
            continue;
        }
        let mut sorted = vals.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let med = sorted[sorted.len() / 2];
        let mut acc = 0f32;
        for v in &vals {
            acc += (v - med).abs();
        }
        score[ly as usize] = acc / vals.len() as f32;
    }
    let mut sorted = score.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let med = sorted[sorted.len() / 2];
    let p80 = sorted[sorted.len() * 80 / 100];
    let thr = (med + (p80 - med) * 0.35).max(1.8);
    groups_to_lines(img, strip, &score, thr)
}

fn contrast_lines(img: RgbImage<'_>, strip: Rect) -> Vec<Rect> {
    let strip = clamp(img, strip);
    if strip.w < 8 || strip.h < 8 {
        return Vec::new();
    }
    let mask = contrast_mask(img, strip);
    let region = mask.rect;
    let h = region.h as usize;
    let mut ink = vec![0i32; h];
    for ly in 0..region.h {
        for lx in 0..region.w {
            if mask.ink[(ly * region.w + lx) as usize] {
                ink[ly as usize] += 1;
            }
        }
    }
    let score: Vec<f32> = ink.iter().map(|&v| v as f32).collect();
    groups_to_lines(img, strip, &score, 3.0)
}

fn groups_to_lines(img: RgbImage<'_>, strip: Rect, score: &[f32], thr: f32) -> Vec<Rect> {
    let mut groups = Vec::new();
    let mut start: Option<i32> = None;
    let mut last = 0i32;
    for ly in 0..strip.h {
        if score.get(ly as usize).copied().unwrap_or(0.0) >= thr {
            if start.is_none() {
                start = Some(ly);
            }
            last = ly;
        } else if let Some(s) = start {
            if ly > last + 1 {
                groups.push((s, last));
                start = None;
            }
        }
    }
    if let Some(s) = start {
        groups.push((s, last));
    }
    let mut lines = Vec::new();
    for (y0, y1) in groups {
        let hh = y1 - y0 + 1;
        if !(9..=50).contains(&hh) {
            continue;
        }
        if let Some(rect) = ink_bounds(img, strip, y0, y1) {
            lines.push(rect);
        }
    }
    lines
}

fn ink_bounds(img: RgbImage<'_>, strip: Rect, y0: i32, y1: i32) -> Option<Rect> {
    let mut min_x = strip.w;
    let mut max_x = -1;
    for ly in y0..=y1 {
        let y = strip.y + ly;
        for lx in 0..strip.w {
            let x = strip.x + lx;
            let lu = luma(img.pixel(x, y));
            let lm = local_mean(img, x, y, 4);
            if (lu - lm).abs() > 10.0 {
                min_x = min_x.min(lx);
                max_x = max_x.max(lx);
            }
        }
    }
    if max_x < min_x || max_x - min_x < 20 {
        return None;
    }
    if strip.w - 1 - max_x > 56 {
        return None;
    }
    // Keep the right-aligned list body; drop world texture on the left.
    let mut cols = vec![false; (max_x - min_x + 1) as usize];
    for ly in y0..=y1 {
        let y = strip.y + ly;
        for lx in min_x..=max_x {
            let x = strip.x + lx;
            let lu = luma(img.pixel(x, y));
            let lm = local_mean(img, x, y, 4);
            if (lu - lm).abs() > 10.0 {
                cols[(lx - min_x) as usize] = true;
            }
        }
    }
    let max_gap = 24i32;
    let mut gap = 0;
    let mut cut = 0i32;
    for i in (0..cols.len()).rev() {
        if cols[i] {
            if gap > max_gap {
                cut = i as i32 + 1;
                break;
            }
            gap = 0;
        } else {
            gap += 1;
        }
    }
    let left = min_x + cut;
    let y = (strip.y + y0 - 1).max(strip.y);
    let h = (y1 - y0 + 3).min(strip.bottom() - y);
    let w = max_x - left + 1;
    if w < 24 {
        return None;
    }
    Some(Rect {
        x: strip.x + left,
        y,
        w,
        h,
    })
}

/// Ink = local contrast, independent of whether the stroke is lighter or darker.
fn contrast_mask(img: RgbImage<'_>, rect: Rect) -> InkMask {
    let r = 6i32;
    let mut ink = vec![false; (rect.w.max(0) * rect.h.max(0)) as usize];
    for ly in 0..rect.h {
        for lx in 0..rect.w {
            let x = rect.x + lx;
            let y = rect.y + ly;
            let p = img.pixel(x, y);
            let lp = luma(p);
            let lm = local_mean(img, x, y, r);
            let ch = p[0].max(p[1]).max(p[2]) as i16 - p[0].min(p[1]).min(p[2]) as i16;
            if (lp - lm).abs() > 7.0 || (ch > 36 && (lp - lm).abs() > 4.0) {
                ink[(ly * rect.w + lx) as usize] = true;
            }
        }
    }
    InkMask { rect, ink }
}

fn local_mean(img: RgbImage<'_>, x: i32, y: i32, r: i32) -> f32 {
    let mut acc = 0f32;
    let mut n = 0f32;
    for oy in [-r, 0, r] {
        for ox in [-r, 0, r] {
            if ox == 0 && oy == 0 {
                continue;
            }
            acc += luma(img.pixel(x + ox, y + oy));
            n += 1.0;
        }
    }
    acc / n.max(1.0)
}

fn luma(p: [u8; 3]) -> f32 {
    (p[0] as f32 * 3.0 + p[1] as f32 * 6.0 + p[2] as f32) / 10.0
}

fn clamp(img: RgbImage<'_>, rect: Rect) -> Rect {
    let x = rect.x.clamp(0, img.w as i32);
    let y = rect.y.clamp(0, img.h as i32);
    let r = rect.right().clamp(0, img.w as i32);
    let b = rect.bottom().clamp(0, img.h as i32);
    Rect {
        x,
        y,
        w: (r - x).max(0),
        h: (b - y).max(0),
    }
}
