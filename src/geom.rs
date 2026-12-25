/// A tight RGB image. Coordinates grow right and down.
#[derive(Clone, Copy)]
pub struct RgbImage<'a> {
    pub w: u32,
    pub h: u32,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

/// Rectangle relative to the detected trade panel.
/// `x` is negative when the list sits to the left of the panel.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RelRect {
    pub fn to_abs(self, panel: Rect) -> Rect {
        Rect {
            x: panel.x + (self.x * panel.w as f32).round() as i32,
            y: panel.y + (self.y * panel.h as f32).round() as i32,
            w: (self.w * panel.w as f32).round().max(1.0) as i32,
            h: (self.h * panel.h as f32).round().max(1.0) as i32,
        }
    }

    pub fn from_abs(panel: Rect, abs: Rect) -> Self {
        let pw = panel.w.max(1) as f32;
        let ph = panel.h.max(1) as f32;
        Self {
            x: (abs.x - panel.x) as f32 / pw,
            y: (abs.y - panel.y) as f32 / ph,
            w: abs.w as f32 / pw,
            h: abs.h as f32 / ph,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Plate {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbImage<'_> {
    pub fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return [0, 0, 0];
        }
        let i = ((y as u32 * self.w + x as u32) * 3) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }
}

/// Find the trade window: the large neutral-gray panel.
/// The game world is brown or green, the interface is flat gray, so this
/// stays put when the resolution or the interface scale changes.
/// Panel left edge may sit at most this far (fraction of frame width) from the left.
pub const LEFT_ONLY: f32 = 0.40;

pub fn find_panel(img: RgbImage<'_>) -> Option<Rect> {
    let tw = 480u32;
    let th = ((img.h as u64 * tw as u64) / img.w.max(1) as u64).max(1) as u32;
    // Classify source pixels, then mark a cell. Averaging the cell first
    // turns the dimmed brown background of an open trade into flat gray,
    // so the whole client looks like one panel and gets rejected.
    let mut mask = vec![0u8; (tw * th) as usize];
    for dy in 0..th {
        let y0 = dy * img.h / th;
        let y1 = ((dy + 1) * img.h / th).max(y0 + 1).min(img.h);
        let y_step = if y1 - y0 <= 3 { 1 } else { 2 };
        for dx in 0..tw {
            let x0 = dx * img.w / tw;
            let x1 = ((dx + 1) * img.w / tw).max(x0 + 1).min(img.w);
            let x_step = if x1 - x0 <= 3 { 1 } else { 2 };
            let mut gray = 0u32;
            let mut n = 0u32;
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let p = img.pixel(x as i32, y as i32);
                    if is_ui_gray(p[0], p[1], p[2]) {
                        gray += 1;
                    }
                    n += 1;
                    x += x_step;
                }
                y += y_step;
            }
            if n > 0 && gray * 5 >= n * 4 {
                mask[(dy * tw + dx) as usize] = 1;
            }
        }
    }
    let mut col = vec![0u32; tw as usize];
    for dx in 0..tw {
        let mut sum = 0u32;
        for dy in 0..th {
            sum += mask[(dy * tw + dx) as usize] as u32;
        }
        col[dx as usize] = sum;
    }
    let (sx, ex) = widest_run(&col, 0.70, 12, (tw as f32 * LEFT_ONLY) as usize)?;
    // Rows are counted only inside that column span. A full-width count
    // treats the bottom hotkey bar as the panel and drops the trade itself.
    let mut row = vec![0u32; th as usize];
    for dy in 0..th {
        let mut sum = 0u32;
        for dx in sx..=ex {
            sum += mask[(dy * tw + dx as u32) as usize] as u32;
        }
        row[dy as usize] = sum;
    }
    let (sy, ey) = widest_run(&row, 0.55, 12, usize::MAX)?;
    let x = (sx as u32 * img.w / tw) as i32;
    let right = ((ex as u32 + 1) * img.w / tw) as i32;
    let y = (sy as u32 * img.h / th) as i32;
    let bottom = ((ey as u32 + 1) * img.h / th) as i32;
    let rect = Rect {
        x,
        y,
        w: (right - x).max(1),
        h: (bottom - y).max(1),
    };
    // The trade window always hugs the left side of the screen. Anything that
    // starts in the middle (inventory, chat, desktop windows) is not it.
    if rect.x as f32 > img.w as f32 * LEFT_ONLY {
        return None;
    }
    let fw = rect.w as f32 / img.w as f32;
    let fh = rect.h as f32 / img.h as f32;
    if fw < 0.20 || fh < 0.22 || fw > 0.98 || fh > 0.98 {
        return None;
    }
    let aspect = rect.w as f32 / rect.h as f32;
    // Screenshots / Photos captures often crop to the tall trade column only
    // (~0.65). Live fullscreen clients stay wider.
    if !(0.55..=3.6).contains(&aspect) {
        return None;
    }
    Some(rect)
}

pub fn band_rect(panel: Rect, frac: f32) -> Rect {
    let frac = frac.clamp(0.12, 0.60);
    let bw = (panel.w as f32 * frac).round().max(24.0) as i32;
    Rect {
        x: panel.x - bw,
        y: panel.y,
        w: bw.max(1),
        h: panel.h.max(1),
    }
}

pub fn lines_in(img: RgbImage<'_>, region: Rect) -> Vec<Rect> {
    let region = clamp_rect(img, region);
    if region.w < 8 || region.h < 8 {
        return Vec::new();
    }
    let h = region.h as usize;
    let mut ink = vec![0i32; h];
    let mut min_x = vec![region.w; h];
    let mut max_x = vec![-1i32; h];
    for ly in 0..region.h {
        for lx in 0..region.w {
            let x = region.x + lx;
            let y = region.y + ly;
            if pixel_is_text(img, x, y) || pixel_is_glyph(img, x, y) {
                let i = ly as usize;
                ink[i] += 1;
                min_x[i] = min_x[i].min(lx);
                max_x[i] = max_x[i].max(lx);
            }
        }
    }

    let mut groups: Vec<(i32, i32)> = Vec::new();
    let mut start: Option<i32> = None;
    let mut last = 0i32;
    for ly in 0..region.h {
        if ink[ly as usize] >= 4 {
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

    let min_w = (region.w as f32 * 0.07).max(14.0) as i32;
    let mut lines = Vec::new();
    for (y0, y1) in groups {
        emit_line(img, region, &ink, &min_x, &max_x, y0, y1, min_w, &mut lines);
    }
    for line in &mut lines {
        *line = grow_line(img, *line);
    }
    lines
}

/// The quantity sits just past the gray panel edge, so the left band clips "x 6".
/// Follow glyph pixels a short way to the right and stop at the empty gap before the slots.
fn grow_line(img: RgbImage<'_>, rect: Rect) -> Rect {
    let h = rect.h.max(1);
    // The multiply mark is gray and sits past the panel edge, with a wide gap after "]".
    let max_gap = (h * 3).max(10);
    let limit = (rect.right() + h * 12).min(img.w as i32);
    let mut x = rect.right();
    let mut gap = 0i32;
    let mut last = rect.right();
    let y0 = rect.y.max(0);
    let y1 = rect.bottom().min(img.h as i32);
    while x < limit {
        let mut ink = false;
        for y in y0..y1 {
            if pixel_is_glyph(img, x, y) {
                ink = true;
                break;
            }
        }
        if ink {
            gap = 0;
            last = x + 1;
        } else {
            gap += 1;
            if gap > max_gap {
                break;
            }
        }
        x += 1;
    }
    Rect {
        w: (last - rect.x).max(rect.w),
        ..rect
    }
}

fn emit_line(img: RgbImage<'_>, region: Rect, ink: &[i32], min_x: &[i32], max_x: &[i32], y0: i32, y1: i32, min_w: i32, out: &mut Vec<Rect>) {
    if y1 - y0 + 1 > 12 {
        if let Some(mid) = valley(ink, y0, y1) {
            if mid > y0 + 1 && mid < y1 - 1 {
                emit_line(img, region, ink, min_x, max_x, y0, mid - 1, min_w, out);
                emit_line(img, region, ink, min_x, max_x, mid + 1, y1, min_w, out);
                return;
            }
        }
    }
    push_line(img, region, ink, min_x, max_x, y0, y1, min_w, out);
}

pub fn auto_lists(img: RgbImage<'_>, panel: Rect, band_frac: f32) -> (Vec<Rect>, Vec<Rect>) {
    let mut lines = lines_in(img, band_rect(panel, band_frac));
    // Drop taskbar / chrome. On a full-monitor Photos capture the panel can
    // stretch nearly to the bottom, so also reject the last strip of the frame.
    let top = panel.y - 8;
    let bot = panel.bottom().min(img.h as i32 - 48) + 8;
    let max_x = (img.w as f32 * 0.55) as i32;
    lines.retain(|line| {
        line.y >= top && line.bottom() <= bot && line.h >= 8 && line.w >= 40 && line.x < max_x
    });
    split_lists(panel, lines)
}

pub fn split_lists(panel: Rect, lines: Vec<Rect>) -> (Vec<Rect>, Vec<Rect>) {
    if lines.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if lines.len() == 1 {
        let mid = panel.y + panel.h / 2;
        let center = lines[0].y + lines[0].h / 2;
        if center < mid {
            return (lines, Vec::new());
        }
        return (Vec::new(), lines);
    }
    let mut best_gap = i32::MIN;
    let mut best_i = 0usize;
    for i in 0..lines.len() - 1 {
        let gap = lines[i + 1].y - lines[i].bottom();
        if gap > best_gap {
            best_gap = gap;
            best_i = i;
        }
    }
    let min_gap = (panel.h as f32 * 0.08) as i32;
    if best_gap >= min_gap {
        let mut lines = lines;
        let bottom = lines.split_off(best_i + 1);
        return (lines, bottom);
    }
    let mid = panel.y + panel.h / 2;
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for line in lines {
        if line.y + line.h / 2 < mid {
            top.push(line);
        } else {
            bottom.push(line);
        }
    }
    (top, bottom)
}

pub fn hash_region(img: RgbImage<'_>, rect: Rect) -> u64 {
    let rect = clamp_rect(img, rect);
    let mut hash = 0xcbf29ce484222325u64;
    let mut y = rect.y;
    while y < rect.bottom() {
        let mut x = rect.x;
        while x < rect.right() {
            let p = img.pixel(x, y);
            let lum = luma(p[0], p[1], p[2]) as u64;
            hash ^= lum;
            hash = hash.wrapping_mul(0x100000001b3);
            x += 2;
        }
        y += 2;
    }
    hash
}

/// Black glyphs on white, tall enough for the Windows OCR.
pub fn contrast_plate(img: RgbImage<'_>, rect: Rect) -> Plate {
    let rect = clamp_rect(img, rect.inflate(2));
    plate_from(img, rect, 160.0, true)
}

pub fn color_plate(img: RgbImage<'_>, rect: Rect) -> Plate {
    let rect = clamp_rect(img, rect.inflate(2));
    plate_from(img, rect, 160.0, false)
}

pub fn scaled_plate(img: RgbImage<'_>, rect: Rect, target_h: u32, binary: bool) -> Plate {
    let rect = clamp_rect(img, rect.inflate(2));
    plate_from(img, rect, target_h as f32, binary)
}

/// Trim empty margins so WinOCR sees a tight line instead of a sparse banner.
pub fn crop_ink(plate: &Plate) -> Option<Plate> {
    // Soft thresholds first catch faint gray glyphs that hard binary ink misses.
    crop_ink_at(plate, 80)
        .or_else(|| crop_ink_at(plate, 140))
        .or_else(|| crop_ink_at(plate, 190))
}

fn crop_ink_at(plate: &Plate, dark_lt: u8) -> Option<Plate> {
    let w = plate.width as i32;
    let h = plate.height as i32;
    if w < 8 || h < 8 {
        return None;
    }
    let dark = |x: i32, y: i32| {
        let i = ((y * w + x) * 4) as usize;
        plate.rgba[i] < dark_lt
    };
    let mut x0 = w;
    let mut x1 = -1;
    let mut y0 = h;
    let mut y1 = -1;
    for y in 0..h {
        for x in 0..w {
            if dark(x, y) {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < 0 || y1 < 0 {
        return None;
    }
    // 6px: tight 4px was clipping top of gray qty digits / Cyrillic breve («й»).
    let pad = 6;
    let left = (x0 - pad).max(0);
    let top = (y0 - pad).max(0);
    let right = (x1 + pad + 1).min(w);
    let bottom = (y1 + pad + 1).min(h);
    let tw = (right - left) as u32;
    let th = (bottom - top) as u32;
    if tw < 8 || th < 8 {
        return None;
    }
    let mut rgba = vec![255u8; (tw * th * 4) as usize];
    for y in 0..th as i32 {
        for x in 0..tw as i32 {
            let si = (((top + y) * w + (left + x)) * 4) as usize;
            let di = ((y * tw as i32 + x) * 4) as usize;
            rgba[di] = plate.rgba[si];
            rgba[di + 1] = plate.rgba[si + 1];
            rgba[di + 2] = plate.rgba[si + 2];
            rgba[di + 3] = 255;
        }
    }
    Some(Plate {
        width: tw,
        height: th,
        rgba,
    })
}

/// Soft plate for neural OCR: wider pad, percentile stretch, polarity-adaptive.
/// Dark backdrops invert to black-on-white; light backdrops stay dark-on-light.
pub fn ocr_plate(img: RgbImage<'_>, rect: Rect, target_h: u32) -> Plate {
    // 8px: keep digit tops / descenders («д», «р», «й») off the plate edge.
    let rect = clamp_rect(img, rect.inflate(8));
    stretch_plate_inner(img, rect, target_h, dark_backdrop(img, rect))
}

/// Natural RGB crop for domain-tuned recognizers. No stretch, invert, or binary mask.
pub fn rgb_plate(img: RgbImage<'_>, rect: Rect, target_h: u32) -> Plate {
    let rect = clamp_rect(img, rect.inflate(6));
    plate_from(img, rect, target_h as f32, false)
}

/// Local unsharp mask of a crop. Used as a rescue on blur / gray fog.
pub fn unsharp_crop(img: RgbImage<'_>, rect: Rect) -> (u32, u32, Vec<u8>) {
    let rect = clamp_rect(img, rect);
    let w = rect.w.max(1) as u32;
    let h = rect.h.max(1) as u32;
    let mut data = vec![0u8; (w * h * 3) as usize];
    for y in 0..rect.h {
        for x in 0..rect.w {
            let p = img.pixel(rect.x + x, rect.y + y);
            let mut acc = [0f32; 3];
            let mut n = 0f32;
            for oy in -2..=2 {
                for ox in -2..=2 {
                    let q = img.pixel(rect.x + x + ox, rect.y + y + oy);
                    acc[0] += q[0] as f32;
                    acc[1] += q[1] as f32;
                    acc[2] += q[2] as f32;
                    n += 1.0;
                }
            }
            let i = ((y as u32 * w + x as u32) * 3) as usize;
            for c in 0..3 {
                let sharp = p[c] as f32 + 1.35 * (p[c] as f32 - acc[c] / n);
                data[i + c] = sharp.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (w, h, data)
}

/// Mild CLAHE-style contrast stretch on a natural RGB plate, second name pass.
pub fn clahe_plate(plate: &Plate) -> Plate {
    let mut gray = vec![0u8; (plate.width * plate.height) as usize];
    for i in 0..gray.len() {
        let p = i * 4;
        gray[i] = ((plate.rgba[p] as u16 * 3 + plate.rgba[p + 1] as u16 * 6 + plate.rgba[p + 2] as u16) / 10)
            as u8;
    }
    let mut sorted = gray.clone();
    sorted.sort_unstable();
    let n = sorted.len().max(1);
    let lo = sorted[n * 4 / 100];
    let hi = sorted[n * 96 / 100].max(lo.saturating_add(8));
    let span = (hi - lo) as f32;
    let mut rgba = plate.rgba.clone();
    for i in 0..gray.len() {
        let v = (((gray[i].saturating_sub(lo) as f32) / span) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        let p = i * 4;
        rgba[p] = v;
        rgba[p + 1] = v;
        rgba[p + 2] = v;
        rgba[p + 3] = 255;
    }
    Plate {
        width: plate.width,
        height: plate.height,
        rgba,
    }
}

pub fn dark_backdrop(img: RgbImage<'_>, rect: Rect) -> bool {
    if rect.w < 2 || rect.h < 2 {
        return true;
    }
    let mut sum = 0f32;
    let mut n = 0f32;
    let y0 = rect.y;
    let y1 = rect.bottom();
    let x0 = rect.x;
    let x1 = rect.right();
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = img.pixel(x, y);
            sum += luma(p[0], p[1], p[2]);
            n += 1.0;
            x += 2;
        }
        y += 2;
    }
    (sum / n.max(1.0)) < 118.0
}

/// Grayscale + percentile stretch + upscale. Rescue path when hard binary ink
/// plates come back blank from WinOCR (dim gift names / TV captures).
pub fn stretch_plate(img: RgbImage<'_>, rect: Rect, target_h: u32) -> Plate {
    let rect = clamp_rect(img, rect.inflate(3));
    stretch_plate_inner(img, rect, target_h, true)
}

fn stretch_plate_inner(img: RgbImage<'_>, rect: Rect, target_h: u32, invert: bool) -> Plate {
    if rect.w < 2 || rect.h < 2 {
        return Plate {
            width: 8,
            height: 8,
            rgba: vec![255u8; 8 * 8 * 4],
        };
    }
    let scale = (target_h as f32 / rect.h as f32).clamp(1.0, 14.0);
    let tw = ((rect.w as f32 * scale).round() as u32).clamp(8, 2400);
    let th = ((rect.h as f32 * scale).round() as u32).clamp(8, 600);
    let mut gray = vec![0u8; (tw * th) as usize];
    for y in 0..th {
        let sy = rect.y + ((y as f32 + 0.5) * rect.h as f32 / th as f32) as i32;
        let sy = sy.clamp(rect.y, rect.bottom() - 1);
        for x in 0..tw {
            let sx = rect.x + ((x as f32 + 0.5) * rect.w as f32 / tw as f32) as i32;
            let sx = sx.clamp(rect.x, rect.right() - 1);
            let p = img.pixel(sx, sy);
            gray[(y * tw + x) as usize] = luma(p[0], p[1], p[2]).round().clamp(0.0, 255.0) as u8;
        }
    }
    let mut sorted = gray.clone();
    sorted.sort_unstable();
    let n = sorted.len().max(1);
    let lo = sorted[n * 2 / 100];
    let hi = sorted[n * 98 / 100].max(lo.saturating_add(12));
    let span = (hi - lo) as f32;
    let mut rgba = vec![255u8; (tw * th * 4) as usize];
    for i in 0..gray.len() {
        let v = ((gray[i].saturating_sub(lo) as f32 / span) * 255.0).round().clamp(0.0, 255.0) as u8;
        // Invert dark-backdrop plates to black ink on white. Light backdrops stay as-is.
        let ink = if invert { 255u8.saturating_sub(v) } else { v };
        let o = i * 4;
        rgba[o] = ink;
        rgba[o + 1] = ink;
        rgba[o + 2] = ink;
        rgba[o + 3] = 255;
    }
    Plate {
        width: tw,
        height: th,
        rgba,
    }
}

impl Rect {
    pub fn inflate(self, pad: i32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + pad * 2,
            h: self.h + pad * 2,
        }
    }
}

fn plate_from(img: RgbImage<'_>, rect: Rect, target_h: f32, binary: bool) -> Plate {
    if rect.w < 2 || rect.h < 2 {
        return Plate {
            width: 8,
            height: 8,
            rgba: vec![255u8; 8 * 8 * 4],
        };
    }
    // Windows.Media.Ocr is neural; we try several target heights from the caller.
    let scale = (target_h / rect.h as f32).clamp(1.0, 12.0);
    let tw = ((rect.w as f32 * scale).round() as u32).clamp(8, 2400);
    let th = ((rect.h as f32 * scale).round() as u32).clamp(8, 600);
    let mut rgba = vec![255u8; (tw * th * 4) as usize];
    let mask = binary.then(|| ink_mask(img, rect));
    for y in 0..th {
        let sy = rect.y + ((y as f32 + 0.5) * rect.h as f32 / th as f32) as i32;
        let sy = sy.clamp(rect.y, rect.bottom() - 1);
        for x in 0..tw {
            let sx = rect.x + ((x as f32 + 0.5) * rect.w as f32 / tw as f32) as i32;
            let sx = sx.clamp(rect.x, rect.right() - 1);
            let p = img.pixel(sx, sy);
            let i = ((y * tw + x) * 4) as usize;
            if let Some(mask) = &mask {
                if mask.at(sx, sy) {
                    rgba[i] = 12;
                    rgba[i + 1] = 12;
                    rgba[i + 2] = 12;
                }
            } else {
                rgba[i] = p[0];
                rgba[i + 1] = p[1];
                rgba[i + 2] = p[2];
            }
            rgba[i + 3] = 255;
        }
    }
    Plate {
        width: tw,
        height: th,
        rgba,
    }
}

fn push_line(
    img: RgbImage<'_>,
    region: Rect,
    ink: &[i32],
    min_x: &[i32],
    max_x: &[i32],
    y0: i32,
    y1: i32,
    min_w: i32,
    out: &mut Vec<Rect>,
) {
    if y1 < y0 {
        return;
    }
    let mut xa = region.w;
    let mut xb = -1;
    let mut total = 0i32;
    for y in y0..=y1 {
        let i = y as usize;
        if max_x[i] >= min_x[i] {
            xa = xa.min(min_x[i]);
            xb = xb.max(max_x[i]);
            total += ink[i];
        }
    }
    let lh = y1 - y0 + 1;
    let lw = xb - xa + 1;
    if lw < min_w || total < lh * 3 {
        return;
    }
    let pad_x = 2;
    let rect = Rect {
        x: region.x + xa - pad_x,
        // ±1 here; strip_lines adds up to ±2 more from the gap to the next row.
        y: region.y + y0 - 1,
        w: lw + pad_x * 2,
        h: lh + 2,
    };
    out.push(clamp_rect(img, rect));
}

fn valley(ink: &[i32], y0: i32, y1: i32) -> Option<i32> {
    let h = y1 - y0 + 1;
    if h < 14 {
        return None;
    }
    let mut peak = 1i32;
    for y in y0..=y1 {
        peak = peak.max(ink[y as usize]);
    }
    let from = y0 + h / 5;
    let to = y1 - h / 5;
    let mut best_y = from;
    let mut best = i32::MAX;
    for y in from..=to {
        let v = ink[y as usize];
        if v < best {
            best = v;
            best_y = y;
        }
    }
    if best * 100 < peak * 45 {
        Some(best_y)
    } else {
        None
    }
}

fn pixel_is_text(img: RgbImage<'_>, x: i32, y: i32) -> bool {
    if pixel_is_glyph(img, x, y) {
        return true;
    }
    let p = img.pixel(x, y);
    let n = img.pixel((x + 3).min(img.w as i32 - 1), y);
    let lu = luma(p[0], p[1], p[2]);
    let lu2 = luma(n[0], n[1], n[2]);
    (lu - lu2).abs() > 48.0
}

/// Glyphs for the OCR plate. Redness keeps the stroke and drops the brown halo,
/// so letters stay separate. Dual polarity: gray qty is light on dark worlds
/// and dark on white/gray worlds.
fn pixel_is_glyph(img: RgbImage<'_>, x: i32, y: i32) -> bool {
    let p = img.pixel(x, y);
    let ch = p[0].max(p[1]).max(p[2]) as i16 - p[0].min(p[1]).min(p[2]) as i16;
    let lu = luma(p[0], p[1], p[2]);
    let redness = p[0] as i16 - ((p[1] as i16 + p[2] as i16) / 2);
    let red = p[0] > 85 && redness > 38;
    // "x 100" / gift quantities are gray. On ultrawide / TV captures the stroke
    // can sit near luma 96–120; keep a soft floor so we don't drop the mark.
    let light = lu > 96.0 && ch < 52 && redness < 34;
    if red || light {
        return true;
    }
    // Dark gray qty on a bright world: only when the neighbour is clearly lighter.
    let n = img.pixel((x + 3).min(img.w as i32 - 1), y);
    let lu2 = luma(n[0], n[1], n[2]);
    let dark_on_light = lu < 110.0 && lu2 > lu + 18.0 && ch < 52 && redness < 34;
    dark_on_light
}

fn is_ui_gray(r: u8, g: u8, b: u8) -> bool {
    let ch = r.max(g).max(b) as i16 - r.min(g).min(b) as i16;
    let lu = luma(r, g, b);
    ch <= 14 && (14.0..=86.0).contains(&lu)
}

fn luma(r: u8, g: u8, b: u8) -> f32 {
    (r as f32 * 3.0 + g as f32 * 6.0 + b as f32) / 10.0
}

fn widest_run(values: &[u32], frac: f32, max_gap: usize, max_start: usize) -> Option<(usize, usize)> {
    let peak = values.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return None;
    }
    let thr = (peak as f32 * frac) as u32;
    let idx: Vec<usize> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| **v >= thr)
        .map(|(i, _)| i)
        .collect();
    if idx.is_empty() {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    let mut start = idx[0];
    let mut prev = idx[0];
    for i in idx.iter().skip(1).copied().chain(std::iter::once(usize::MAX)) {
        if i == usize::MAX || i - prev > max_gap {
            let cand = (start, prev);
            if start <= max_start && best.map(|b| cand.1 - cand.0 > b.1 - b.0).unwrap_or(true) {
                best = Some(cand);
            }
            start = i;
        }
        prev = i;
    }
    best
}


/// Exchange window found by its left border: the list of items is always
/// right-aligned in the strip between the screen's left edge and this border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeLayout {
    /// Trade window (left border, top, estimated width, height).
    pub window: Rect,
    /// Strip left of the window where both item lists live.
    pub lists: Rect,
}

/// Left border of the trade window: a column where the flat UI gray starts and
/// stays, after a stretch that is not flat gray (the dimmed world).
pub fn find_trade(img: RgbImage<'_>) -> Option<TradeLayout> {
    let w = img.w as i32;
    let h = img.h as i32;
    if w < 320 || h < 240 {
        return None;
    }
    let y0 = h / 5;
    let y1 = h * 4 / 5;
    let step = 2;
    let mut gray = vec![0f32; w as usize];
    let max_x = (w as f32 * LEFT_ONLY) as i32 + 16;
    for x in 0..max_x.min(w) {
        let mut g = 0u32;
        let mut n = 0u32;
        let mut y = y0;
        while y < y1 {
            let p = img.pixel(x, y);
            if is_ui_gray_wide(p[0], p[1], p[2]) && ui_flat(img, x, y) {
                g += 1;
            }
            n += 1;
            y += step;
        }
        gray[x as usize] = g as f32 / n.max(1) as f32;
    }
    let run = 12i32;
    let mut edge = None;
    for x in run.max(24)..(max_x - run).min(w - run) {
        let ahead = (x..x + run).all(|xx| gray[xx as usize] >= 0.90);
        if !ahead {
            continue;
        }
        let before: f32 = (x - run..x).map(|xx| gray[xx as usize]).sum::<f32>() / run as f32;
        if before < 0.82 {
            edge = Some(x);
            break;
        }
    }
    let edge = edge?;
    // Vertical extent: longest gray run in a column just inside the border.
    let cx = (edge + 6).min(w - 1);
    let (mut best_a, mut best_b, mut a) = (0i32, -1i32, -1i32);
    let mut miss = 0;
    for y in 0..h {
        let p = img.pixel(cx, y);
        if is_ui_gray_wide(p[0], p[1], p[2]) && ui_flat(img, cx, y) {
            if a < 0 {
                a = y;
            }
            miss = 0;
            if y - a > best_b - best_a {
                best_a = a;
                best_b = y;
            }
        } else {
            miss += 1;
            if miss > 6 {
                a = -1;
            }
        }
    }
    let wh = best_b - best_a + 1;
    if wh < h / 4 {
        return None;
    }
    let window = Rect {
        x: edge,
        y: best_a,
        w: ((wh as f32) * 0.73) as i32,
        h: wh,
    };
    let lists = Rect {
        x: 0,
        y: best_a,
        w: (edge - 3).max(1),
        h: wh,
    };
    // Real list strips are a few hundred px; a mid-screen gray edge (zoomed
    // screenshot, wrong window) makes a wide strip full of slot junk.
    let max_lists = ((w as f32) * 0.28) as i32;
    if lists.w < 80 || lists.w > max_lists {
        return None;
    }
    Some(TradeLayout { window, lists })
}

fn is_ui_gray_wide(r: u8, g: u8, b: u8) -> bool {
    let ch = r.max(g).max(b) as i16 - r.min(g).min(b) as i16;
    let lu = luma(r, g, b);
    // Keep the classic UI band. Expanding into 90–210 made light worlds look
    // like the trade panel and destroyed find_trade.
    ch <= 16 && (14.0..=90.0).contains(&lu)
}

/// Trade chrome is a flat fill. A gray world (fog, concrete, snow) still has texture.
fn ui_flat(img: RgbImage<'_>, x: i32, y: i32) -> bool {
    let p = img.pixel(x, y);
    let r = img.pixel((x + 3).min(img.w as i32 - 1), y);
    let d = img.pixel(x, (y + 3).min(img.h as i32 - 1));
    let lp = luma(p[0], p[1], p[2]);
    (lp - luma(r[0], r[1], r[2])).abs() < 10.0 && (lp - luma(d[0], d[1], d[2])).abs() < 10.0
}

/// Local-contrast text mask: a pixel is ink when its color stands out from the
/// blurred surroundings. Dual polarity — light glyphs on a dark world and dark
/// glyphs on a white/gray world both count. Rank colors stay in via chroma.
pub struct InkMask {
    pub rect: Rect,
    pub ink: Vec<bool>,
}

impl InkMask {
    pub fn at(&self, x: i32, y: i32) -> bool {
        let lx = x - self.rect.x;
        let ly = y - self.rect.y;
        if lx < 0 || ly < 0 || lx >= self.rect.w || ly >= self.rect.h {
            return false;
        }
        self.ink[(ly * self.rect.w + lx) as usize]
    }
}

pub fn ink_mask(img: RgbImage<'_>, rect: Rect) -> InkMask {
    let rect = clamp_rect(img, rect);
    let r = 8i32;
    let outer = clamp_rect(
        img,
        Rect { x: rect.x - r, y: rect.y - r, w: rect.w + 2 * r, h: rect.h + 2 * r },
    );
    let ow = outer.w as usize;
    let oh = outer.h as usize;
    // Integral images of R, G, B over the outer box.
    let mut sum = vec![[0i64; 3]; (ow + 1) * (oh + 1)];
    for y in 0..oh {
        let mut row = [0i64; 3];
        for x in 0..ow {
            let p = img.pixel(outer.x + x as i32, outer.y + y as i32);
            for c in 0..3 {
                row[c] += p[c] as i64;
                sum[(y + 1) * (ow + 1) + x + 1][c] = sum[y * (ow + 1) + x + 1][c] + row[c];
            }
        }
    }
    let mut ink = vec![false; (rect.w.max(0) * rect.h.max(0)) as usize];
    for ly in 0..rect.h {
        for lx in 0..rect.w {
            let x = rect.x + lx;
            let y = rect.y + ly;
            let ax = ((x - r) - outer.x).clamp(0, outer.w) as usize;
            let bx = ((x + r + 1) - outer.x).clamp(0, outer.w) as usize;
            let ay = ((y - r) - outer.y).clamp(0, outer.h) as usize;
            let by = ((y + r + 1) - outer.y).clamp(0, outer.h) as usize;
            let n = ((bx - ax) * (by - ay)).max(1) as i64;
            let mut m = [0f32; 3];
            for c in 0..3 {
                let s = sum[by * (ow + 1) + bx][c] - sum[ay * (ow + 1) + bx][c] - sum[by * (ow + 1) + ax][c]
                    + sum[ay * (ow + 1) + ax][c];
                m[c] = s as f32 / n as f32;
            }
            let p = img.pixel(x, y);
            let d = ((p[0] as f32 - m[0]).powi(2) + (p[1] as f32 - m[1]).powi(2) + (p[2] as f32 - m[2]).powi(2)).sqrt();
            let lp = luma(p[0], p[1], p[2]);
            let lm = luma(m[0] as u8, m[1] as u8, m[2] as u8);
            let pc = p[0].max(p[1]).max(p[2]) as i16 - p[0].min(p[1]).min(p[2]) as i16;
            let brighter = lp >= lm - 10.0;
            let darker = lp <= lm + 10.0;
            let tinted_on_light = lm > 100.0 && pc > 52 && d > 48.0;
            let ink_here = if lm >= 118.0 {
                // Light / gray / white world: glyphs are darker than the backdrop.
                d > 36.0 && (darker || tinted_on_light)
            } else {
                // Classic brown/gray trade list: glyphs are brighter than the backdrop.
                d > 44.0 && (brighter || tinted_on_light)
            };
            if ink_here {
                ink[(ly * rect.w + lx) as usize] = true;
            }
        }
    }
    InkMask { rect, ink }
}

/// Text lines inside the list strip, top to bottom.
pub fn strip_lines(img: RgbImage<'_>, strip: Rect) -> Vec<Rect> {
    let mask = ink_mask(img, strip);
    let region = mask.rect;
    if region.w < 8 || region.h < 8 {
        return Vec::new();
    }
    let h = region.h as usize;
    let mut ink = vec![0i32; h];
    let mut min_x = vec![region.w; h];
    let mut max_x = vec![-1i32; h];
    for ly in 0..region.h {
        for lx in 0..region.w {
            if mask.ink[(ly * region.w + lx) as usize] {
                let i = ly as usize;
                ink[i] += 1;
                min_x[i] = min_x[i].min(lx);
                max_x[i] = max_x[i].max(lx);
            }
        }
    }
    let mut groups: Vec<(i32, i32)> = Vec::new();
    let mut start: Option<i32> = None;
    let mut last = 0i32;
    for ly in 0..region.h {
        if ink[ly as usize] >= 3 {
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
        emit_line(img, region, &ink, &min_x, &max_x, y0, y1, 14, &mut lines);
    }
    // A row may pick up unrelated text further left; keep the part that touches
    // the right side, cut at a gap much wider than a word space.
    for line in lines.iter_mut() {
        let max_gap = (line.h * 5 / 2).max(24);
        let mut cols = Vec::with_capacity(line.w.max(0) as usize);
        for x in line.x..line.right() {
            cols.push((line.y..line.bottom()).any(|y| mask.at(x, y)));
        }
        let mut gap = 0;
        let mut cut = None;
        for i in (0..cols.len()).rev() {
            if cols[i] {
                if gap > max_gap {
                    cut = Some(i + 1);
                    break;
                }
                gap = 0;
            } else {
                gap += 1;
            }
        }
        if let Some(c) = cut {
            let first_ink = (c..cols.len()).find(|&i| cols[i]).unwrap_or(c);
            let nx = line.x + first_ink as i32 - 2;
            line.w -= nx - line.x;
            line.x = nx;
        }
    }
    // List rows are right-aligned against the trade window; drop stray specks
    // and anything that does not reach close to the right edge of the strip.
    let right = region.right();
    // Drop shadow crumbs (h≈8–10); real list rows are ≥12px even before padding.
    lines.retain(|l| l.h >= 12 && l.h <= 44 && l.w >= 24 && right - l.right() <= 40);
    // Grow a little up/down without swallowing the next row (TV fonts need air).
    pad_lines_vertically(&mut lines, region);
    lines
}

fn pad_lines_vertically(lines: &mut [Rect], region: Rect) {
    if lines.is_empty() {
        return;
    }
    let ys: Vec<(i32, i32)> = lines.iter().map(|l| (l.y, l.bottom())).collect();
    for (i, line) in lines.iter_mut().enumerate() {
        let prev_bot = if i == 0 { region.y } else { ys[i - 1].1 };
        let next_top = if i + 1 >= ys.len() {
            region.bottom()
        } else {
            ys[i + 1].0
        };
        let room_up = (line.y - prev_bot).max(0);
        let room_dn = (next_top - line.bottom()).max(0);
        // Leave a 1px gap so neighbours never touch after padding.
        let up = room_up.saturating_sub(1).min(3);
        let dn = room_dn.saturating_sub(1).min(3);
        line.y -= up;
        line.h += up + dn;
    }
}

/// «Группировать предметы» starts with a checkbox: a square of ink about as
/// wide as the row is tall, then a gap.
pub fn starts_with_box(img: RgbImage<'_>, line: Rect) -> bool {
    let mask = ink_mask(img, line);
    let r = mask.rect;
    let cols: Vec<usize> = (r.x..r.right())
        .map(|x| (r.y..r.bottom()).filter(|&y| mask.at(x, y)).count())
        .collect();
    let Some(a) = cols.iter().position(|&c| c > 0) else {
        return false;
    };
    let Some(len) = cols[a..].iter().position(|&c| c == 0) else {
        return false;
    };
    let gap = cols[a + len..].iter().take_while(|&&c| c == 0).count() as i32;
    let len = len as i32;
    let tall = cols[a].max(cols[a + len as usize - 1]) as i32;
    len >= r.h * 6 / 10 && len <= r.h * 3 / 2 && tall >= r.h * 6 / 10 && gap >= r.h / 3
}

/// Split list rows into blocks separated by a clearly larger vertical gap.
pub fn split_blocks(lines: &[Rect]) -> Vec<Vec<Rect>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let mut pitches: Vec<i32> = lines.windows(2).map(|w| w[1].y - w[0].y).collect();
    pitches.sort_unstable();
    let pitch = pitches.get(pitches.len() / 2).copied().unwrap_or(lines[0].h + 6).max(lines[0].h + 2);
    let mut blocks: Vec<Vec<Rect>> = vec![vec![lines[0]]];
    for w in lines.windows(2) {
        if w[1].y - w[0].y > pitch * 2 + pitch / 2 {
            blocks.push(Vec::new());
        }
        blocks.last_mut().unwrap().push(w[1]);
    }
    blocks
}

fn clamp_rect(img: RgbImage<'_>, rect: Rect) -> Rect {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_panel_and_both_lists_on_the_screenshot() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/trade.png");
        let image = image::open(path).expect("fixture").to_rgb8();
        let (w, h) = image.dimensions();
        let img = RgbImage {
            w,
            h,
            data: image.as_raw(),
        };
        let panel = find_panel(img).expect("panel");
        let fx0 = panel.x as f32 / w as f32;
        let fx1 = panel.right() as f32 / w as f32;
        let fy0 = panel.y as f32 / h as f32;
        let fy1 = panel.bottom() as f32 / h as f32;
        assert!(
            (0.12..=0.18).contains(&fx0) && (0.80..=0.90).contains(&fx1),
            "x {fx0:.3}-{fx1:.3} panel {panel:?}"
        );
        assert!(
            (0.05..=0.13).contains(&fy0) && (0.86..=0.96).contains(&fy1),
            "y {fy0:.3}-{fy1:.3} panel {panel:?}"
        );
        let (top, bottom) = auto_lists(img, panel, 0.30);
        assert!(top.len() >= 3, "top {} {top:?}", top.len());
        assert!(bottom.len() >= 1, "bottom {} {bottom:?}", bottom.len());
        assert!(top.iter().all(|r| r.y + r.h / 2 < panel.y + panel.h / 2));
    }

    #[test]
    fn rel_rect_roundtrips() {
        let panel = Rect { x: 100, y: 50, w: 400, h: 300 };
        let abs = Rect { x: 20, y: 80, w: 70, h: 40 };
        let rel = RelRect::from_abs(panel, abs);
        let back = rel.to_abs(panel);
        assert!((back.x - abs.x).abs() <= 1);
        assert!((back.y - abs.y).abs() <= 1);
        assert!((back.w - abs.w).abs() <= 1);
    }
}
