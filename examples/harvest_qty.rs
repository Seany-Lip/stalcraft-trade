//! Print 6×9 bank rows for glyphs in qty tails (to paste into qty::BANK).
use stalcraft_trade::geom::{self, Rect, RgbImage};

fn main() {
    for path in std::env::args().skip(1) {
        let img = image::open(&path).unwrap().to_rgb8();
        let rgb = RgbImage {
            w: img.width(),
            h: img.height(),
            data: img.as_raw(),
        };
        let Some(lay) = geom::find_trade(rgb) else {
            println!("{path}: no layout");
            continue;
        };
        let lines = geom::strip_lines(rgb, lay.lists);
        println!("// {path}");
        for (i, r) in lines.iter().enumerate() {
            let Some((_q, _mx)) = stalcraft_trade::qty::read_mark(rgb, *r) else {
                // still dump segmented digits even if reject
                if let Some(dump) = stalcraft_trade::qty::dump_tail(rgb, *r) {
                    println!("// line {i} REJECTED but glyphs:");
                    for (j, (ch, cells)) in dump.iter().enumerate() {
                        print_bank(*ch, cells, &format!("{path} L{i}g{j}"));
                    }
                }
                continue;
            };
            if let Some(dump) = stalcraft_trade::qty::dump_tail(rgb, *r) {
                println!("// line {i} read_mark={_q:?}");
                for (j, (ch, cells)) in dump.iter().enumerate() {
                    print_bank(*ch, cells, &format!("{path} L{i}g{j}"));
                }
            }
        }
        let _ = Rect { x: 0, y: 0, w: 1, h: 1 };
    }
}

fn print_bank(ch: char, cells: &[u8; 54], note: &str) {
    print!("    ('{ch}', [");
    for (i, v) in cells.iter().enumerate() {
        if i > 0 {
            print!(", ");
        }
        print!("{v}");
    }
    println!("]), // {note}");
}
