use stalcraft_trade::book_ui::{render_book, BookUi};
use stalcraft_trade::config::Config;
use stalcraft_trade::render::{self, ScreenMode, ViewModel};
use stalcraft_trade::text::Fonts;
use stalcraft_trade::trade::{RowSource, RowVal, SideValuation};
use std::collections::HashMap;

fn main() {
    let regular = std::fs::read("/System/Library/Fonts/Supplemental/Tahoma.ttf").expect("Tahoma");
    let bold = std::fs::read("/System/Library/Fonts/Supplemental/Tahoma Bold.ttf").expect("Tahoma Bold");
    let mut fonts = Fonts::from_bytes(&regular, &bold).expect("fonts");
    let vm = sample_view();
    let rendered = render::render_overlay(&mut fonts, &vm, 2.0, 0, 2200.0);
    std::fs::create_dir_all("target").ok();
    save_png(&rendered.pixmap, "target/preview-overlay.png");

    let mut ui = BookUi::default();
    ui.search = "набор компон".into();
    ui.alias = "Небор комповнтв брони".into();
    ui.price = "1650".into();
    ui.selected = Some("jRe3XTrk".into());
    ui.own_fee = "10".into();
    ui.status = "Аукцион 5%, своя доля 10% — от остатка".into();
    let mut cfg = Config::default();
    cfg.overrides.insert("jRe3XTrk".into(), 1650);
    let catalog = stalcraft_trade::catalog::Catalog::from_listing_json(
        r#"[{"id":"jRe3XTrk","name":{"ru":"Набор компонентов брони (Мастер)"},"color":"RANK_MASTER"},{"id":"iUV5K3Nk","name":{"ru":"Набор компонентов брони (Ветеран)"},"color":"DEFAULT"},{"id":"2w5jGvy7","name":{"ru":"Компонент оружия (Мастер)"},"color":"DEFAULT"},{"id":"zyv9","name":{"ru":"Кисель"},"color":"DEFAULT"}]"#.as_bytes(),
    )
    .unwrap();
    let book = render_book(&mut fonts, &mut ui, &cfg, Some(&catalog), 2.0, true, "Монитор: авто");
    save_png(&book.pixmap, "target/preview-book.png");
    println!("preview written");
}

fn save_png(pixmap: &tiny_skia::Pixmap, path: &str) {
    let src = pixmap.data();
    let mut rgba = vec![0u8; src.len()];
    let mut i = 0;
    while i + 3 < src.len() {
        let a = src[i + 3] as u32;
        if a == 0 {
            i += 4;
            continue;
        }
        rgba[i] = (src[i] as u32 * 255 / a).min(255) as u8;
        rgba[i + 1] = (src[i + 1] as u32 * 255 / a).min(255) as u8;
        rgba[i + 2] = (src[i + 2] as u32 * 255 / a).min(255) as u8;
        rgba[i + 3] = a as u8;
        i += 4;
    }
    image::save_buffer(path, &rgba, pixmap.width(), pixmap.height(), image::ColorType::Rgba8).expect("png");
}

fn sample_view() -> ViewModel {
    let give_rows = vec![
        row("Продвинутые запчасти", "y3nmw", 1, "RANK_MASTER", RowSource::Live, 45_998, "мин. лот", false),
        row("Хронопыль", "96z2z", 7, "RANK_VETERAN", RowSource::Live, 66_666, "мин. лот", false),
        row("Набор компонентов брони (Мастер)", "jRe3XTrk", 6, "RANK_MASTER", RowSource::Live, 1_650, "мин. лот", false),
        row("Компонент оружия (Мастер)", "2w5jGvy7", 6, "DEFAULT", RowSource::Live, 3_000, "мин. лот", false),
        row("Компонент брони (Мастер)", "nVcwpSEJ", 8, "DEFAULT", RowSource::Live, 100, "мин. лот", false),
    ];
    let recv_rows = vec![
        row("Набор компонентов брони (Мастер)", "jRe3XTrk", 200, "RANK_MASTER", RowSource::Live, 1_650, "мин. лот", false),
        row("Кисель", "zyv9", 1, "DEFAULT", RowSource::Live, 6_000, "мин. лот", false),
    ];
    let give = SideValuation {
        known_total: give_rows.iter().map(|r| r.sum.unwrap_or(0)).sum(),
        rows: give_rows,
        missing: 0,
        pending: 0,
    };
    let recv = SideValuation {
        known_total: recv_rows.iter().map(|r| r.sum.unwrap_or(0)).sum(),
        rows: recv_rows,
        missing: 0,
        pending: 0,
    };
    render::present(
        "ru",
        "16:41",
        "аукцион обновлён",
        None,
        ScreenMode::Trade,
        &give,
        &recv,
        None,
        &HashMap::new(),
        stalcraft_trade::money::Cut::new(5.0, 10.0),
    )
}

fn row(name: &str, id: &str, qty: u32, color: &str, source: RowSource, unit: i64, detail: &str, warn: bool) -> RowVal {
    RowVal {
        name: name.into(),
        alias: name.into(),
        qty,
        item_id: Some(id.into()),
        color: color.into(),
        unit: Some(unit),
        sum: Some(qty as i64 * unit),
        source,
        detail: detail.into(),
        warn,
        rank: stalcraft_trade::parse::rank_of_color(color),
        upgrade: None,
    }
}
