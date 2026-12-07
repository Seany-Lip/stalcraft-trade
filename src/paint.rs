use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub const BG: [u8; 4] = [14, 17, 22, 236];
pub const BG_RAISED: [u8; 4] = [24, 29, 38, 255];
pub const BG_ROW: [u8; 4] = [255, 255, 255, 14];
pub const BG_ROW_ON: [u8; 4] = [240, 193, 75, 28];
pub const LINE: [u8; 4] = [48, 58, 74, 255];
pub const TEXT: [u8; 4] = [234, 238, 244, 255];
pub const MUTED: [u8; 4] = [146, 158, 176, 255];
pub const GOLD: [u8; 4] = [240, 193, 75, 255];
pub const GOOD: [u8; 4] = [72, 214, 156, 255];
pub const BAD: [u8; 4] = [255, 107, 118, 255];
pub const WARN: [u8; 4] = [240, 168, 96, 255];
pub const ACCENT: [u8; 4] = [130, 170, 255, 255];

pub fn swatch_for(color: &str) -> [u8; 4] {
    match color {
        "RANK_NEWBIE" => [183, 192, 206, 255],
        "RANK_STALKER" => [93, 206, 122, 255],
        "RANK_VETERAN" => [90, 164, 255, 255],
        "RANK_MASTER" => [198, 120, 255, 255],
        "RANK_LEGEND" => [240, 193, 75, 255],
        "QUEST_ITEM" => [224, 161, 90, 255],
        _ => [154, 166, 184, 255],
    }
}

pub fn fill_round(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, color: [u8; 4]) {
    let Some(path) = round_path(x, y, w, h, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_round(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    width: f32,
    color: [u8; 4],
) {
    let Some(path) = round_path(x, y, w, h, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn round_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    if r < 0.5 {
        pb.push_rect(tiny_skia::Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = r * 0.55228475;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn point_in(x: f32, y: f32, rect: [f32; 4]) -> bool {
    x >= rect[0] && y >= rect[1] && x < rect[0] + rect[2] && y < rect[1] + rect[3]
}
