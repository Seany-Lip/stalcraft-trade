use stalcraft_trade::geom::{self, RgbImage};
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let x: i32 = std::env::args().nth(2).unwrap().parse().unwrap();
    let y: i32 = std::env::args().nth(3).unwrap().parse().unwrap();
    let w: i32 = std::env::args().nth(4).unwrap().parse().unwrap();
    let h: i32 = std::env::args().nth(5).unwrap().parse().unwrap();
    let img = image::open(&path).unwrap().to_rgb8();
    let rgb = RgbImage { w: img.width(), h: img.height(), data: img.as_raw() };
    let r = geom::Rect { x, y, w, h };
    for (name, bin, th) in [("b96", true, 96u32), ("b136", true, 136), ("c160", false, 160), ("c220", false, 220)] {
        let p = geom::crop_ink(&geom::scaled_plate(rgb, r, th, bin)).unwrap_or_else(|| geom::scaled_plate(rgb, r, th, bin));
        image::save_buffer(format!("_remote/dbg/hk_{name}.png"), &p.rgba, p.width, p.height, image::ExtendedColorType::Rgba8).unwrap();
        println!("{name} {}x{}", p.width, p.height);
    }
}
