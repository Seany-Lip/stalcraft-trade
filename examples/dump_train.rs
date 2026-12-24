//! Dump digit / row / name training crops from the golden set.

use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use stalcraft_trade::geom::{self, RgbImage};
use stalcraft_trade::qty;
use stalcraft_trade::row_det;

#[derive(Deserialize)]
struct Labels {
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
struct Frame {
    file: String,
    split: String,
    #[serde(default)]
    give: Vec<Row>,
    #[serde(default)]
    recv: Vec<Row>,
    clone_of: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Row {
    name: String,
    qty: u32,
}

fn main() {
    let root = PathBuf::from("testdata/golden");
    let out = PathBuf::from("target/train_crops");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(out.join("digits")).ok();
    fs::create_dir_all(out.join("names")).ok();
    fs::create_dir_all(out.join("eval_names")).ok();
    fs::create_dir_all(out.join("rows")).ok();
    let labels: Labels =
        serde_json::from_str(&fs::read_to_string(root.join("labels.json")).unwrap()).unwrap();
    let mut digit_n = 0u32;
    let mut name_n = 0u32;
    for frame in &labels.frames {
        let train = frame.split == "train";
        let parent = frame
            .clone_of
            .as_ref()
            .and_then(|c| labels.frames.iter().find(|f| &f.file == c));
        let _ = parent;
        let give = if frame.give.is_empty() {
            parent.map(|p| p.give.clone()).unwrap_or_default()
        } else {
            frame.give.clone()
        };
        let recv = if frame.recv.is_empty() {
            parent.map(|p| p.recv.clone()).unwrap_or_default()
        } else {
            frame.recv.clone()
        };
        let expect: Vec<Row> = give.into_iter().chain(recv).collect();
        let path = root.join("frames").join(&frame.file);
        let Ok(image) = image::open(&path) else { continue };
        let image = image.to_rgb8();
        let img = RgbImage {
            w: image.width(),
            h: image.height(),
            data: image.as_raw(),
        };
        let Some(layout) = geom::find_trade(img) else { continue };
        let mut lines = item_rows(img, layout.lists, expect.len());
        if lines.len() > expect.len() {
            lines.truncate(expect.len());
        }
        for (i, (rect, row)) in lines.iter().zip(expect.iter()).enumerate() {
            if train {
                if let Some(patches) = qty::digit_patches(img, *rect) {
                    let digits: String = row.qty.to_string();
                    if row.qty != 1 && patches.len() == digits.len() + 1 {
                        for (k, pix) in patches.iter().enumerate() {
                            let ch = if k == 0 {
                                'x'
                            } else {
                                digits.as_bytes()[k - 1] as char
                            };
                            let p = out.join("digits").join(format!(
                                "{}_{}_{}_{}.png",
                                frame.file.replace(".png", ""),
                                i,
                                k,
                                ch
                            ));
                            image::save_buffer(
                                &p,
                                pix.1.as_slice(),
                                32,
                                32,
                                image::ExtendedColorType::L8,
                            )
                            .ok();
                            digit_n += 1;
                        }
                    }
                }
            }
            let name_w = match qty::read_mark_scored(img, *rect) {
                Some((_, mark_x, x_score)) if x_score >= 0.45 && mark_x - rect.x >= 16 => {
                    (mark_x - rect.x - 4).max(16)
                }
                _ => (rect.w - 8).max(24),
            };
            let name_rect = geom::Rect {
                x: rect.x,
                y: rect.y,
                w: name_w,
                h: rect.h,
            };
            let plate = geom::rgb_plate(img, name_rect, 48);
            let folder = if train { "names" } else { "eval_names" };
            let p = out.join(folder).join(format!(
                "{}_{}.png",
                frame.file.replace(".png", ""),
                i
            ));
            image::save_buffer(
                &p,
                &plate.rgba,
                plate.width,
                plate.height,
                image::ExtendedColorType::Rgba8,
            )
            .ok();
            fs::write(p.with_extension("txt"), &row.name).ok();
            name_n += 1;
        }
        if !train {
            continue;
        }
        let strip = layout.lists;
        let mut strip_img = image::RgbImage::new(strip.w.max(1) as u32, strip.h.max(1) as u32);
        for y in 0..strip.h {
            for x in 0..strip.w {
                let p = img.pixel(strip.x + x, strip.y + y);
                strip_img.put_pixel(x as u32, y as u32, image::Rgb(p));
            }
        }
        let sp = out.join("rows").join(frame.file.replace(".png", "_strip.png"));
        strip_img.save(&sp).ok();
        let boxes: Vec<String> = row_det::detect_rows(img, layout.lists)
            .iter()
            .map(|r| format!("{} {} {} {}", r.x - strip.x, r.y - strip.y, r.w, r.h))
            .collect();
        fs::write(sp.with_extension("txt"), boxes.join("\n")).ok();
    }
    println!("dumped digits={digit_n} names={name_n}");
}

fn item_rows(img: RgbImage<'_>, lists: geom::Rect, expect: usize) -> Vec<geom::Rect> {
    let lines = row_det::detect_rows(img, lists);
    let blocks = geom::split_blocks(&lines);
    let mut item_rects = Vec::new();
    for block in blocks {
        let mut rows = block;
        if !rows.is_empty() && (geom::starts_with_box(img, rows[0]) || looks_like_header(img, rows[0]))
        {
            rows.remove(0);
        }
        if !rows.is_empty() && looks_like_header(img, rows[0]) {
            rows.remove(0);
        }
        item_rects.extend(rows);
    }
    while item_rects.len() > expect {
        let last = *item_rects.last().unwrap();
        if qty::read(img, last).is_none() {
            item_rects.pop();
        } else {
            item_rects.remove(0);
        }
    }
    item_rects
}

fn looks_like_header(img: RgbImage<'_>, rect: geom::Rect) -> bool {
    qty::read(img, rect).is_none() && rect.w > 80 && rect.w < 220
}
