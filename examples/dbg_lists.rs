use stalcraft_trade::geom::{self, RgbImage};
fn main() {
    for path in std::env::args().skip(1) {
        let img = image::open(&path).unwrap().to_rgb8();
        let (w, h) = img.dimensions();
        let rgb = RgbImage { w, h, data: img.as_raw() };
        let lay = geom::find_trade(rgb);
        println!("{path}: {w}x{h} layout={lay:?}");
        let Some(lay) = lay else { continue };
        let lines = geom::strip_lines(rgb, lay.lists);
        let stem = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().to_string();
        for (bi, block) in geom::split_blocks(&lines).iter().enumerate() {
            for (i, r) in block.iter().enumerate() {
                let plate = geom::contrast_plate(rgb, *r);
                println!("  b{bi}.{i} {r:?} qty={:?} box={}", stalcraft_trade::qty::read(rgb, *r), geom::starts_with_box(rgb, *r));
                image::save_buffer(format!("_remote/dbg/{stem}_b{bi}_{i}.png"), &plate.rgba, plate.width, plate.height, image::ExtendedColorType::Rgba8).unwrap();
            }
        }
    }
}
