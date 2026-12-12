use stalcraft_trade::geom::{self, RgbImage};
fn main() {
    for path in std::env::args().skip(1) {
        let img = image::open(&path).unwrap().to_rgb8();
        let rgb = RgbImage { w: img.width(), h: img.height(), data: img.as_raw() };
        let Some(lay) = geom::find_trade(rgb) else { println!("{path}: no layout"); continue; };
        let lines = geom::strip_lines(rgb, lay.lists);
        println!("== {path} ({} lines)", lines.len());
        for (i, r) in lines.iter().enumerate() {
            let q = stalcraft_trade::qty::read(rgb, *r);
            let m = stalcraft_trade::qty::read_mark(rgb, *r);
            if q.is_some() || m.is_some() {
                println!("  L{i}: read={q:?} mark={m:?}");
            }
        }
    }
}
