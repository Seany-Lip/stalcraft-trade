use std::collections::HashMap;

use fontdue::{Font, FontSettings};
use tiny_skia::{Pixmap, PremultipliedColorU8};

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Weight {
    Regular = 0,
    Semibold = 1,
}

struct Glyph {
    xmin: i32,
    ymin: i32,
    width: usize,
    height: usize,
    advance: f32,
    bitmap: Vec<u8>,
}

pub struct Fonts {
    regular: Font,
    semibold: Font,
    cache: HashMap<(u8, u32, char), Glyph>,
}

impl Fonts {
    pub fn from_bytes(regular: &[u8], semibold: &[u8]) -> Result<Self, String> {
        let settings = FontSettings::default();
        let regular = Font::from_bytes(regular, settings).map_err(|e| e.to_string())?;
        let semibold = Font::from_bytes(semibold, settings).map_err(|e| e.to_string())?;
        Ok(Self {
            regular,
            semibold,
            cache: HashMap::new(),
        })
    }

    pub fn width(&mut self, weight: Weight, size: f32, text: &str) -> f32 {
        text.chars().map(|ch| self.glyph(weight, size, ch).advance).sum()
    }

    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        weight: Weight,
        size: f32,
        color: [u8; 4],
        mut x: f32,
        baseline: f32,
        text: &str,
    ) -> f32 {
        for ch in text.chars() {
            let glyph = self.glyph(weight, size, ch);
            blit(pixmap, &glyph, x, baseline, color);
            x += glyph.advance;
        }
        x
    }

    pub fn ellipsize(&mut self, weight: Weight, size: f32, text: &str, max_width: f32) -> String {
        if self.width(weight, size, text) <= max_width {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let mut trial: String = chars.iter().collect();
            trial.push('…');
            if self.width(weight, size, &trial) <= max_width {
                return trial;
            }
        }
        "…".into()
    }

    fn glyph(&mut self, weight: Weight, size: f32, ch: char) -> Glyph {
        let key = (weight as u8, size.to_bits(), ch);
        if let Some(glyph) = self.cache.get(&key) {
            return clone_glyph(glyph);
        }
        let font = match weight {
            Weight::Regular => &self.regular,
            Weight::Semibold => &self.semibold,
        };
        let (metrics, bitmap) = font.rasterize(ch, size);
        let glyph = Glyph {
            xmin: metrics.xmin,
            ymin: metrics.ymin,
            width: metrics.width,
            height: metrics.height,
            advance: metrics.advance_width,
            bitmap,
        };
        self.cache.insert(key, clone_glyph(&glyph));
        glyph
    }
}

fn clone_glyph(glyph: &Glyph) -> Glyph {
    Glyph {
        xmin: glyph.xmin,
        ymin: glyph.ymin,
        width: glyph.width,
        height: glyph.height,
        advance: glyph.advance,
        bitmap: glyph.bitmap.clone(),
    }
}

fn blit(pixmap: &mut Pixmap, glyph: &Glyph, x: f32, baseline: f32, color: [u8; 4]) {
    if glyph.width == 0 || glyph.height == 0 {
        return;
    }
    let origin_x = x as i32 + glyph.xmin;
    // fontdue's ymin is the bitmap's top, measured upward from the baseline.
    let origin_y = baseline as i32 - glyph.ymin - glyph.height as i32;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pitch = pixmap.width();
    let pixels = pixmap.pixels_mut();
    for row in 0..glyph.height {
        let y = origin_y + row as i32;
        if y < 0 || y >= ph {
            continue;
        }
        for col in 0..glyph.width {
            let x = origin_x + col as i32;
            if x < 0 || x >= pw {
                continue;
            }
            let cov = glyph.bitmap[row * glyph.width + col];
            if cov == 0 {
                continue;
            }
            let a = ((color[3] as u16 * cov as u16) / 255) as u8;
            let idx = (y as u32 * pitch + x as u32) as usize;
            blend(&mut pixels[idx], color[0], color[1], color[2], a);
        }
    }
}

fn blend(dst: &mut PremultipliedColorU8, sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 0 {
        return;
    }
    let sa_u = sa as u32;
    let da = dst.alpha() as u32;
    let inv = 255 - sa_u;
    let oa = sa_u + da * inv / 255;
    if oa == 0 {
        return;
    }
    let dr = unpremul(dst.red(), dst.alpha()) as u32;
    let dg = unpremul(dst.green(), dst.alpha()) as u32;
    let db = unpremul(dst.blue(), dst.alpha()) as u32;
    let or = ((sr as u32 * sa_u + dr * da * inv / 255) / oa).min(255) as u8;
    let og = ((sg as u32 * sa_u + dg * da * inv / 255) / oa).min(255) as u8;
    let ob = ((sb as u32 * sa_u + db * da * inv / 255) / oa).min(255) as u8;
    if let Some(color) = PremultipliedColorU8::from_rgba(or, og, ob, oa as u8) {
        *dst = color;
    }
}

fn unpremul(channel: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        0
    } else {
        ((channel as u16 * 255) / alpha as u16).min(255) as u8
    }
}
