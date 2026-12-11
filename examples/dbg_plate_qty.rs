use stalcraft_trade::geom::{self, RgbImage};
fn main() {
    for path in std::env::args().skip(1) {
        let img = image::open(&path).unwrap().to_rgb8();
        let rgb = RgbImage { w: img.width(), h: img.height(), data: img.as_raw() };
        let Some(lay) = geom::find_trade(rgb) else { continue };
        for (i, r) in geom::strip_lines(rgb, lay.lists).iter().enumerate() {
            let plate = geom::contrast_plate(rgb, *r);
            let q = stalcraft_trade::qty::read_plate(&plate);
            let n = stalcraft_trade::qty::read_mark(rgb, *r).map(|(q,_)| q);
            println!("{path} #{i} native={n:?} plate={q:?} plate={}x{}", path, plate.width, plate.height);
            let _ = image::save_buffer(format!("_remote/dbg/pq_{}_{i}.png"), &plate.rgba, plate.width, plate.height, image::ExtendedColorType::Rgba8);
        }
    }
}
