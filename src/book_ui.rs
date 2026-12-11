use tiny_skia::Pixmap;

use crate::catalog::Catalog;
use crate::config::Config;
use crate::money::{self, format_num};
use crate::paint::{self, point_in, swatch_for};
use crate::parse::{self, rank_of_color};
use crate::text::{Fonts, Weight};

#[derive(Clone, Debug, PartialEq)]
pub enum WidgetId {
    Close,
    Search,
    Price,
    Alias,
    ClientId,
    Secret,
    AuctionFee,
    OwnFee,
    SaveKeys,
    Sync,
    SetPrice,
    ClearPrice,
    Bind,
    Region,
    AutoScan,
    AutoLines,
    TopIsYours,
    ShowSecret,
    Calib,
    Results,
    Overrides,
    Pick(String),
    EditOverride(String),
    DelOverride(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Search,
    Price,
    Alias,
    ClientId,
    Secret,
    AuctionFee,
    OwnFee,
    None,
}

#[derive(Clone, Debug)]
pub struct BookUi {
    pub search: String,
    pub price: String,
    pub alias: String,
    pub auction_fee: String,
    pub own_fee: String,
    pub focus: Focus,
    pub cursor: usize,
    pub selected: Option<String>,
    pub result_scroll: i32,
    pub override_scroll: i32,
    pub status: String,
    pub show_secret: bool,
    pub widgets: Vec<(WidgetId, [f32; 4])>,
}

impl Default for BookUi {
    fn default() -> Self {
        Self {
            search: String::new(),
            price: String::new(),
            alias: String::new(),
            auction_fee: "5".into(),
            own_fee: "0".into(),
            focus: Focus::Search,
            cursor: 0,
            selected: None,
            result_scroll: 0,
            override_scroll: 0,
            status: String::new(),
            show_secret: false,
            widgets: Vec::new(),
        }
    }
}

impl BookUi {
    pub fn open_for(&mut self, alias: Option<String>, item_id: Option<String>) {
        if let Some(alias) = alias {
            self.alias = alias.clone();
            self.search = alias;
            self.cursor = self.search.chars().count();
            self.focus = Focus::Price;
        } else {
            self.focus = Focus::Search;
        }
        self.selected = item_id;
        self.result_scroll = 0;
    }

    pub fn load_fees(&mut self, cfg: &Config) {
        self.auction_fee = money::format_percent(cfg.auction_fee);
        self.own_fee = money::format_percent(cfg.own_fee);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookCmd {
    None,
    Save,
    Sync,
    Calib,
    Close,
}

pub enum BookKey {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Tab,
    Enter,
    Paste(String),
}

pub struct BookView {
    pub pixmap: Pixmap,
    pub width: f32,
    pub height: f32,
}

pub fn render_book(
    fonts: &mut Fonts,
    ui: &mut BookUi,
    cfg: &Config,
    catalog: Option<&Catalog>,
    scale: f32,
    caret: bool,
) -> BookView {
    let s = scale.max(1.0);
    let w = 640.0 * s;
    let h = 856.0 * s;
    let mut pixmap = Pixmap::new(w as u32, h as u32).expect("book");
    pixmap.fill(tiny_skia::Color::from_rgba8(14, 17, 22, 255));
    ui.widgets.clear();
    let pad = 18.0 * s;
    let mut y = 16.0 * s;

    fonts.draw(&mut pixmap, Weight::Semibold, 18.0 * s, paint::TEXT, pad, y + 18.0 * s, "Свои цены");
    let close = [w - pad - 28.0 * s, y, 28.0 * s, 28.0 * s];
    paint::fill_round(&mut pixmap, close[0], close[1], close[2], close[3], 8.0 * s, paint::BG_RAISED);
    fonts.draw(&mut pixmap, Weight::Semibold, 14.0 * s, paint::MUTED, close[0] + 8.0 * s, close[1] + 19.0 * s, "×");
    ui.widgets.push((WidgetId::Close, close));
    y += 40.0 * s;

    if !ui.status.is_empty() {
        let st = fonts.ellipsize(Weight::Regular, 12.5 * s, &ui.status, w - pad * 2.0);
        fonts.draw(&mut pixmap, Weight::Regular, 12.5 * s, paint::GOLD, pad, y + 12.0 * s, &st);
        y += 22.0 * s;
    }

    label(fonts, &mut pixmap, pad, y, s, "Предмет");
    y += 18.0 * s;
    let shown = ui.search.clone();
    field(fonts, &mut pixmap, ui, pad, y, w - pad * 2.0, 34.0 * s, s, Focus::Search, &shown, "поиск по базе", caret, WidgetId::Search);
    y += 42.0 * s;

    let list_h = 168.0 * s;
    let list = [pad, y, w - pad * 2.0, list_h];
    paint::fill_round(&mut pixmap, list[0], list[1], list[2], list[3], 10.0 * s, paint::BG_RAISED);
    ui.widgets.push((WidgetId::Results, list));
    if let Some(catalog) = catalog {
        let hits = catalog.search(&ui.search, 40);
        let row_h = 28.0 * s;
        let max_scroll = ((hits.len() as f32 * row_h) - list_h).max(0.0) as i32;
        ui.result_scroll = ui.result_scroll.clamp(0, max_scroll);
        let mut ry = y + 4.0 * s - ui.result_scroll as f32;
        for idx in hits {
            let item = &catalog.items()[idx];
            if ry + row_h > y && ry < y + list_h {
                let rect = [pad + 4.0 * s, ry, w - pad * 2.0 - 8.0 * s, row_h - 2.0 * s];
                if ui.selected.as_deref() == Some(item.id.as_str()) {
                    paint::fill_round(&mut pixmap, rect[0], rect[1], rect[2], rect[3], 6.0 * s, paint::BG_ROW_ON);
                }
                paint::fill_round(&mut pixmap, rect[0] + 6.0 * s, rect[1] + 6.0 * s, 14.0 * s, 14.0 * s, 4.0 * s, swatch_for(&item.color));
                let rank = rank_of_color(&item.color).map(|r| r.label()).unwrap_or("");
                let name = fonts.ellipsize(Weight::Regular, 13.0 * s, &item.name, w - pad * 2.0 - 160.0 * s);
                fonts.draw(&mut pixmap, Weight::Regular, 13.0 * s, paint::TEXT, rect[0] + 28.0 * s, ry + 18.0 * s, &name);
                let right = if rank.is_empty() { item.id.clone() } else { format!("{rank}  {}", item.id) };
                let rw = fonts.width(Weight::Regular, 11.5 * s, &right);
                fonts.draw(&mut pixmap, Weight::Regular, 11.5 * s, paint::MUTED, rect[0] + rect[2] - rw - 8.0 * s, ry + 18.0 * s, &right);
                ui.widgets.push((WidgetId::Pick(item.id.clone()), rect));
            }
            ry += row_h;
        }
        if catalog.items().is_empty() {
            fonts.draw(&mut pixmap, Weight::Regular, 13.0 * s, paint::MUTED, pad + 12.0 * s, y + 28.0 * s, "База ещё пустая");
        }
    } else {
        fonts.draw(&mut pixmap, Weight::Regular, 13.0 * s, paint::MUTED, pad + 12.0 * s, y + 28.0 * s, "База качается…");
    }
    y += list_h + 12.0 * s;

    label(fonts, &mut pixmap, pad, y, s, "Цена за штуку, руб.");
    y += 18.0 * s;
    let price_w = w - pad * 2.0 - 230.0 * s;
    let shown = ui.price.clone();
    field(fonts, &mut pixmap, ui, pad, y, price_w, 34.0 * s, s, Focus::Price, &shown, "150000", caret, WidgetId::Price);
    button(fonts, &mut pixmap, ui, pad + price_w + 8.0 * s, y, 110.0 * s, 34.0 * s, s, "Поставить", WidgetId::SetPrice, true);
    button(fonts, &mut pixmap, ui, pad + price_w + 126.0 * s, y, 96.0 * s, 34.0 * s, s, "Убрать", WidgetId::ClearPrice, false);
    y += 44.0 * s;

    label(fonts, &mut pixmap, pad, y, s, "Как прочитал OCR — привязать к выбранному предмету");
    y += 18.0 * s;
    let alias_w = w - pad * 2.0 - 140.0 * s;
    let shown = ui.alias.clone();
    field(fonts, &mut pixmap, ui, pad, y, alias_w, 34.0 * s, s, Focus::Alias, &shown, "текст со строки", caret, WidgetId::Alias);
    button(fonts, &mut pixmap, ui, pad + alias_w + 8.0 * s, y, 132.0 * s, 34.0 * s, s, "Привязать", WidgetId::Bind, true);
    y += 46.0 * s;

    label(fonts, &mut pixmap, pad, y, s, "Уже заданные цены — клик правит, × убирает, колесо листает");
    y += 18.0 * s;
    let box_h = 128.0 * s;
    let ov_box = [pad, y, w - pad * 2.0, box_h];
    paint::fill_round(&mut pixmap, ov_box[0], ov_box[1], ov_box[2], ov_box[3], 10.0 * s, paint::BG_RAISED);
    ui.widgets.push((WidgetId::Overrides, ov_box));
    let row_h = 28.0 * s;
    let rows: Vec<(&String, &i64)> = cfg.overrides.iter().collect();
    let max_scroll = ((rows.len() as f32 * row_h) - (box_h - 10.0 * s)).max(0.0) as i32;
    ui.override_scroll = ui.override_scroll.clamp(0, max_scroll);
    if rows.is_empty() {
        fonts.draw(
            &mut pixmap,
            Weight::Regular,
            12.5 * s,
            paint::MUTED,
            pad + 10.0 * s,
            y + 22.0 * s,
            "Пока пусто. Аукционная цена подставится сама.",
        );
    } else {
        let mut oy = y + 6.0 * s - ui.override_scroll as f32;
        for (id, price) in rows {
            if oy + row_h > y && oy < y + box_h {
                let row = [pad + 4.0 * s, oy, w - pad * 2.0 - 8.0 * s, row_h - 2.0 * s];
                if ui.selected.as_deref() == Some(id.as_str()) {
                    paint::fill_round(&mut pixmap, row[0], row[1], row[2], row[3], 6.0 * s, paint::BG_ROW_ON);
                }
                let name = catalog.and_then(|c| c.get(id)).map(|it| it.name.as_str()).unwrap_or(id.as_str());
                let name = fonts.ellipsize(Weight::Regular, 12.5 * s, name, w - pad * 2.0 - 190.0 * s);
                fonts.draw(&mut pixmap, Weight::Regular, 12.5 * s, paint::TEXT, pad + 12.0 * s, oy + 18.0 * s, &name);
                let p = format_num(*price);
                let pw = fonts.width(Weight::Semibold, 12.5 * s, &p);
                let del = [w - pad - 30.0 * s, oy + 3.0 * s, 22.0 * s, 22.0 * s];
                let price_x = del[0] - pw - 10.0 * s;
                fonts.draw(&mut pixmap, Weight::Semibold, 12.5 * s, paint::GOLD, price_x, oy + 18.0 * s, &p);
                fonts.draw(&mut pixmap, Weight::Regular, 14.0 * s, paint::MUTED, del[0] + 5.0 * s, oy + 18.0 * s, "×");
                // Row body edits; × deletes. Keep hitboxes from overlapping the price text.
                let edit = [row[0], row[1], (del[0] - row[0] - 4.0 * s).max(40.0 * s), row[3]];
                ui.widgets.push((WidgetId::EditOverride(id.clone()), edit));
                ui.widgets.push((WidgetId::DelOverride(id.clone()), del));
            }
            oy += row_h;
        }
    }
    y += box_h + 14.0 * s;

    let col = (w - pad * 2.0 - 12.0 * s) / 2.0;
    label(fonts, &mut pixmap, pad, y, s, "Комиссия аукциона, %");
    label(fonts, &mut pixmap, pad + col + 12.0 * s, y, s, "Ваша комиссия, %");
    y += 18.0 * s;
    let auction = ui.auction_fee.clone();
    field(fonts, &mut pixmap, ui, pad, y, col, 34.0 * s, s, Focus::AuctionFee, &auction, "5", caret, WidgetId::AuctionFee);
    let own = ui.own_fee.clone();
    field(
        fonts,
        &mut pixmap,
        ui,
        pad + col + 12.0 * s,
        y,
        col,
        34.0 * s,
        s,
        Focus::OwnFee,
        &own,
        "0",
        caret,
        WidgetId::OwnFee,
    );
    y += 42.0 * s;
    let note = "С продажи аукцион забирает свою долю. Ваша считается от остатка — столько можно отдать человеку.";
    let note = fonts.ellipsize(Weight::Regular, 11.5 * s, note, w - pad * 2.0);
    fonts.draw(&mut pixmap, Weight::Regular, 11.5 * s, paint::MUTED, pad, y + 12.0 * s, &note);
    y += 24.0 * s;

    paint::fill_round(&mut pixmap, pad, y, w - pad * 2.0, 1.0, 0.0, paint::LINE);
    y += 12.0 * s;
    label(fonts, &mut pixmap, pad, y, s, "Свой ключ EXBO необязателен  ·  @stalzone_api_bot /newapp");
    y += 18.0 * s;
    let client_id = cfg.client_id.clone();
    field(fonts, &mut pixmap, ui, pad, y, (w - pad * 2.0 - 8.0 * s) / 2.0, 32.0 * s, s, Focus::ClientId, &client_id, "Client ID", caret, WidgetId::ClientId);
    let secret_shown = if ui.show_secret { cfg.client_secret.clone() } else { "•".repeat(cfg.client_secret.chars().count().min(18)) };
    field(
        fonts,
        &mut pixmap,
        ui,
        pad + (w - pad * 2.0 + 8.0 * s) / 2.0,
        y,
        (w - pad * 2.0 - 8.0 * s) / 2.0,
        32.0 * s,
        s,
        Focus::Secret,
        &secret_shown,
        "Client Secret",
        caret,
        WidgetId::Secret,
    );
    y += 40.0 * s;
    button(fonts, &mut pixmap, ui, pad, y, 150.0 * s, 32.0 * s, s, "Сохранить ключи", WidgetId::SaveKeys, true);
    button(fonts, &mut pixmap, ui, pad + 158.0 * s, y, 150.0 * s, 32.0 * s, s, if ui.show_secret { "Скрыть секрет" } else { "Показать секрет" }, WidgetId::ShowSecret, false);
    button(fonts, &mut pixmap, ui, pad + 316.0 * s, y, 120.0 * s, 32.0 * s, s, &format!("Регион {}", cfg.region_key().to_ascii_uppercase()), WidgetId::Region, false);
    y += 42.0 * s;

    toggle(fonts, &mut pixmap, ui, pad, y, s, "Автоскан", cfg.auto_scan, WidgetId::AutoScan);
    toggle(fonts, &mut pixmap, ui, pad + 150.0 * s, y, s, "Автостроки", cfg.auto_lines, WidgetId::AutoLines);
    toggle(fonts, &mut pixmap, ui, pad + 310.0 * s, y, s, "Верх — это я", cfg.top_is_yours, WidgetId::TopIsYours);
    y += 36.0 * s;
    button(fonts, &mut pixmap, ui, pad, y, 200.0 * s, 34.0 * s, s, "Обновить базу", WidgetId::Sync, true);
    button(fonts, &mut pixmap, ui, pad + 210.0 * s, y, 220.0 * s, 34.0 * s, s, "Обвести списки", WidgetId::Calib, false);
    y += 42.0 * s;
    fonts.draw(
        &mut pixmap,
        Weight::Regular,
        11.5 * s,
        paint::MUTED,
        pad,
        y + 12.0 * s,
        "Ctrl+Shift+H скрыть/тишина   Ctrl+Shift+Q выход",
    );

    BookView { pixmap, width: w, height: h }
}

pub fn on_click(ui: &mut BookUi, x: f32, y: f32, cfg: &mut Config, catalog: Option<&Catalog>) -> BookCmd {
    let widgets = ui.widgets.clone();
    let mut hit = None;
    for (id, rect) in widgets.iter().rev() {
        if point_in(x, y, *rect) {
            hit = Some(id.clone());
            break;
        }
    }
    let Some(id) = hit else {
        ui.focus = Focus::None;
        return BookCmd::None;
    };
    match id {
        WidgetId::Close => BookCmd::Close,
        WidgetId::Search => focus(ui, Focus::Search),
        WidgetId::Price => focus(ui, Focus::Price),
        WidgetId::Alias => focus(ui, Focus::Alias),
        WidgetId::ClientId => focus(ui, Focus::ClientId),
        WidgetId::Secret => focus(ui, Focus::Secret),
        WidgetId::AuctionFee => focus(ui, Focus::AuctionFee),
        WidgetId::OwnFee => focus(ui, Focus::OwnFee),
        WidgetId::SaveKeys => {
            ui.status = "Ключи сохранены".into();
            BookCmd::Save
        }
        WidgetId::Sync => {
            ui.status = "Качаю базу предметов…".into();
            BookCmd::Sync
        }
        WidgetId::SetPrice => {
            apply_price(ui, cfg);
            BookCmd::Save
        }
        WidgetId::ClearPrice => {
            clear_price(ui, cfg);
            BookCmd::Save
        }
        WidgetId::Bind => {
            bind_alias(ui, cfg, catalog);
            BookCmd::Save
        }
        WidgetId::Region => {
            cfg.cycle_region();
            ui.status = format!("Регион {}", cfg.region_key().to_ascii_uppercase());
            BookCmd::Save
        }
        WidgetId::AutoScan => {
            cfg.auto_scan = !cfg.auto_scan;
            BookCmd::Save
        }
        WidgetId::AutoLines => {
            cfg.auto_lines = !cfg.auto_lines;
            BookCmd::Save
        }
        WidgetId::TopIsYours => {
            cfg.top_is_yours = !cfg.top_is_yours;
            BookCmd::Save
        }
        WidgetId::ShowSecret => {
            ui.show_secret = !ui.show_secret;
            BookCmd::None
        }
        WidgetId::Calib => BookCmd::Calib,
        WidgetId::Pick(id) => {
            ui.selected = Some(id.clone());
            if let Some(cat) = catalog {
                if let Some(item) = cat.get(&id) {
                    if ui.alias.is_empty() {
                        ui.alias = item.name.clone();
                    }
                    if let Some(price) = cfg.overrides.get(&id) {
                        ui.price = price.to_string();
                    }
                }
            }
            ui.focus = Focus::Price;
            ui.cursor = ui.price.chars().count();
            BookCmd::None
        }
        WidgetId::EditOverride(id) => {
            ui.selected = Some(id.clone());
            if let Some(cat) = catalog {
                if let Some(item) = cat.get(&id) {
                    ui.search = item.name.clone();
                    if ui.alias.is_empty() {
                        ui.alias = item.name.clone();
                    }
                }
            }
            if let Some(price) = cfg.overrides.get(&id) {
                ui.price = price.to_string();
            }
            ui.focus = Focus::Price;
            ui.cursor = ui.price.chars().count();
            ui.status = "Правим цену — Enter или «Поставить»".into();
            BookCmd::None
        }
        WidgetId::DelOverride(id) => {
            cfg.overrides.remove(&id);
            ui.status = "Цена убрана".into();
            BookCmd::Save
        }
        WidgetId::Results | WidgetId::Overrides => BookCmd::None,
    }
}

pub fn on_key(ui: &mut BookUi, key: BookKey, cfg: &mut Config, catalog: Option<&Catalog>) -> BookCmd {
    match key {
        BookKey::Char(ch) => {
            if ch.is_control() {
                return BookCmd::None;
            }
            if ui.focus == Focus::Price && !ch.is_ascii_digit() && ch != ' ' {
                return BookCmd::None;
            }
            if fee_focus(ui.focus) && !fee_char_ok(&text_of(ui, cfg), ch) {
                return BookCmd::None;
            }
            insert(ui, cfg, ch);
            edited_fee(ui, cfg)
        }
        BookKey::Backspace => {
            backspace(ui, cfg);
            edited_fee(ui, cfg)
        }
        BookKey::Delete => {
            delete_forward(ui, cfg);
            edited_fee(ui, cfg)
        }
        BookKey::Left => {
            ui.cursor = ui.cursor.saturating_sub(1);
            BookCmd::None
        }
        BookKey::Right => {
            let n = text_of(ui, cfg).chars().count();
            ui.cursor = (ui.cursor + 1).min(n);
            BookCmd::None
        }
        BookKey::Paste(text) => {
            for ch in text.chars() {
                if ui.focus == Focus::Price && !ch.is_ascii_digit() {
                    continue;
                }
                if fee_focus(ui.focus) && !fee_char_ok(&text_of(ui, cfg), ch) {
                    continue;
                }
                if !ch.is_control() {
                    insert(ui, cfg, ch);
                }
            }
            edited_fee(ui, cfg)
        }
        BookKey::Tab => {
            ui.focus = match ui.focus {
                Focus::Search => Focus::Price,
                Focus::Price => Focus::Alias,
                Focus::Alias => Focus::AuctionFee,
                Focus::AuctionFee => Focus::OwnFee,
                Focus::OwnFee => Focus::ClientId,
                Focus::ClientId => Focus::Secret,
                Focus::Secret | Focus::None => Focus::Search,
            };
            ui.cursor = text_of(ui, cfg).chars().count();
            BookCmd::None
        }
        BookKey::Enter => match ui.focus {
            Focus::Price => {
                apply_price(ui, cfg);
                BookCmd::Save
            }
            Focus::Alias => {
                bind_alias(ui, cfg, catalog);
                BookCmd::Save
            }
            Focus::ClientId | Focus::Secret => {
                ui.status = "Ключи сохранены".into();
                BookCmd::Save
            }
            Focus::AuctionFee => {
                let status = commit_percent(&mut ui.auction_fee, &mut cfg.auction_fee);
                ui.cursor = ui.auction_fee.chars().count();
                ui.status = status;
                BookCmd::Save
            }
            Focus::OwnFee => {
                let status = commit_percent(&mut ui.own_fee, &mut cfg.own_fee);
                ui.cursor = ui.own_fee.chars().count();
                ui.status = status;
                BookCmd::Save
            }
            Focus::Search => {
                if let Some(cat) = catalog {
                    if let Some(&idx) = cat.search(&ui.search, 1).first() {
                        let id = cat.items()[idx].id.clone();
                        ui.selected = Some(id);
                        ui.focus = Focus::Price;
                    }
                }
                BookCmd::None
            }
            Focus::None => BookCmd::None,
        },
    }
}

pub fn on_wheel(ui: &mut BookUi, x: f32, y: f32, delta: i32) {
    if let Some((_, rect)) = ui.widgets.iter().find(|(id, _)| *id == WidgetId::Results) {
        if point_in(x, y, *rect) {
            ui.result_scroll = (ui.result_scroll - delta).max(0);
            return;
        }
    }
    if let Some((_, rect)) = ui.widgets.iter().find(|(id, _)| *id == WidgetId::Overrides) {
        if point_in(x, y, *rect) {
            ui.override_scroll = (ui.override_scroll - delta).max(0);
        }
    }
}

fn apply_price(ui: &mut BookUi, cfg: &mut Config) {
    let Some(id) = ui.selected.clone() else {
        ui.status = "Сначала выберите предмет".into();
        return;
    };
    let digits: String = ui.price.chars().filter(|c| c.is_ascii_digit()).collect();
    let Ok(price) = digits.parse::<i64>() else {
        ui.status = "Введите цену числом".into();
        return;
    };
    if price < 0 {
        ui.status = "Цена не может быть отрицательной".into();
        return;
    }
    cfg.overrides.insert(id, price);
    ui.status = format!("Своя цена: {}", format_num(price));
}

fn clear_price(ui: &mut BookUi, cfg: &mut Config) {
    let Some(id) = ui.selected.clone() else {
        ui.status = "Нечего убирать".into();
        return;
    };
    cfg.overrides.remove(&id);
    ui.price.clear();
    ui.status = "Своя цена убрана, снова возьму аукцион".into();
}

fn bind_alias(ui: &mut BookUi, cfg: &mut Config, catalog: Option<&Catalog>) {
    let Some(id) = ui.selected.clone() else {
        ui.status = "Выберите предмет из списка".into();
        return;
    };
    if catalog.is_some_and(|cat| cat.get(&id).is_none()) {
        ui.status = "Такого id нет в базе".into();
        return;
    }
    let key = parse::normalize(&ui.alias);
    if key.chars().count() < 2 {
        ui.status = "Слишком короткая строка".into();
        return;
    }
    cfg.aliases.insert(key, id);
    ui.status = "Строка привязана. В следующий скан подставится этот предмет.".into();
}

fn focus(ui: &mut BookUi, focus: Focus) -> BookCmd {
    ui.focus = focus;
    ui.cursor = match focus {
        Focus::Search => ui.search.chars().count(),
        Focus::Price => ui.price.chars().count(),
        Focus::Alias => ui.alias.chars().count(),
        Focus::AuctionFee => ui.auction_fee.chars().count(),
        Focus::OwnFee => ui.own_fee.chars().count(),
        _ => 10_000,
    };
    BookCmd::None
}

fn text_of(ui: &BookUi, cfg: &Config) -> String {
    match ui.focus {
        Focus::Search => ui.search.clone(),
        Focus::Price => ui.price.clone(),
        Focus::Alias => ui.alias.clone(),
        Focus::AuctionFee => ui.auction_fee.clone(),
        Focus::OwnFee => ui.own_fee.clone(),
        Focus::ClientId => cfg.client_id.clone(),
        Focus::Secret => cfg.client_secret.clone(),
        Focus::None => String::new(),
    }
}

fn set_text(ui: &mut BookUi, cfg: &mut Config, value: String) {
    match ui.focus {
        Focus::Search => ui.search = value,
        Focus::Price => ui.price = value,
        Focus::Alias => ui.alias = value,
        Focus::AuctionFee => ui.auction_fee = value,
        Focus::OwnFee => ui.own_fee = value,
        Focus::ClientId => cfg.client_id = value,
        Focus::Secret => cfg.client_secret = value,
        Focus::None => {}
    }
}

fn insert(ui: &mut BookUi, cfg: &mut Config, ch: char) {
    let mut text = text_of(ui, cfg);
    let n = text.chars().count();
    ui.cursor = ui.cursor.min(n);
    let byte = text.char_indices().nth(ui.cursor).map(|(i, _)| i).unwrap_or(text.len());
    text.insert(byte, ch);
    ui.cursor += 1;
    set_text(ui, cfg, text);
}

fn backspace(ui: &mut BookUi, cfg: &mut Config) {
    if ui.cursor == 0 {
        return;
    }
    let mut text = text_of(ui, cfg);
    let n = text.chars().count();
    ui.cursor = ui.cursor.min(n);
    if ui.cursor == 0 {
        return;
    }
    let start = text.char_indices().nth(ui.cursor - 1).map(|(i, _)| i).unwrap_or(0);
    let end = text.char_indices().nth(ui.cursor).map(|(i, _)| i).unwrap_or(text.len());
    text.replace_range(start..end, "");
    ui.cursor -= 1;
    set_text(ui, cfg, text);
}

fn delete_forward(ui: &mut BookUi, cfg: &mut Config) {
    let mut text = text_of(ui, cfg);
    let n = text.chars().count();
    if ui.cursor >= n {
        return;
    }
    let start = text.char_indices().nth(ui.cursor).map(|(i, _)| i).unwrap_or(text.len());
    let end = text.char_indices().nth(ui.cursor + 1).map(|(i, _)| i).unwrap_or(text.len());
    text.replace_range(start..end, "");
    set_text(ui, cfg, text);
}

fn fee_focus(focus: Focus) -> bool {
    matches!(focus, Focus::AuctionFee | Focus::OwnFee)
}

fn fee_char_ok(current: &str, ch: char) -> bool {
    if ch.is_ascii_digit() {
        if current.contains([',', '.']) {
            let frac = current.split([',', '.']).nth(1).map(|part| part.chars().count()).unwrap_or(0);
            return frac < 2;
        }
        return current.chars().filter(|c| c.is_ascii_digit()).count() < 3;
    }
    (ch == ',' || ch == '.') && !current.is_empty() && !current.contains([',', '.'])
}

fn edited_fee(ui: &mut BookUi, cfg: &mut Config) -> BookCmd {
    if !fee_focus(ui.focus) {
        return BookCmd::None;
    }
    let text = text_of(ui, cfg);
    let Some(value) = money::parse_percent(&text) else {
        return BookCmd::None;
    };
    let slot = match ui.focus {
        Focus::AuctionFee => &mut cfg.auction_fee,
        Focus::OwnFee => &mut cfg.own_fee,
        _ => return BookCmd::None,
    };
    if (*slot - value).abs() < 0.001 {
        return BookCmd::None;
    }
    *slot = value;
    BookCmd::Save
}

fn commit_percent(text: &mut String, slot: &mut f64) -> String {
    match money::parse_percent(text) {
        Some(value) => {
            *slot = value;
            *text = money::format_percent(value);
            format!("Комиссия {}", text)
        }
        None => "Комиссия от 0 до 100".into(),
    }
}

fn label(fonts: &mut Fonts, pixmap: &mut Pixmap, x: f32, y: f32, s: f32, text: &str) {
    fonts.draw(pixmap, Weight::Regular, 11.5 * s, paint::MUTED, x, y + 12.0 * s, text);
}

fn field(
    fonts: &mut Fonts,
    pixmap: &mut Pixmap,
    ui: &mut BookUi,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    s: f32,
    focus: Focus,
    shown: &str,
    placeholder: &str,
    caret: bool,
    id: WidgetId,
) {
    let on = ui.focus == focus;
    let border = if on { paint::GOLD } else { paint::LINE };
    paint::fill_round(pixmap, x, y, w, h, 8.0 * s, [12, 15, 20, 255]);
    paint::stroke_round(pixmap, x, y, w, h, 8.0 * s, if on { 1.4 * s } else { s }, border);
    let text = if shown.is_empty() { placeholder } else { shown };
    let color = if shown.is_empty() { paint::MUTED } else { paint::TEXT };
    let draw = fonts.ellipsize(Weight::Regular, 13.5 * s, text, w - 16.0 * s);
    fonts.draw(pixmap, Weight::Regular, 13.5 * s, color, x + 8.0 * s, y + h * 0.68, &draw);
    if on && caret {
        let prefix: String = shown.chars().take(ui.cursor).collect();
        let cx = x + 8.0 * s + fonts.width(Weight::Regular, 13.5 * s, &prefix);
        paint::fill_round(pixmap, cx, y + 7.0 * s, s.max(1.0), h - 14.0 * s, 0.0, paint::GOLD);
    }
    ui.widgets.push((id, [x, y, w, h]));
}

fn button(
    fonts: &mut Fonts,
    pixmap: &mut Pixmap,
    ui: &mut BookUi,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    s: f32,
    text: &str,
    id: WidgetId,
    primary: bool,
) {
    let bg = if primary { [240, 193, 75, 255] } else { paint::BG_RAISED };
    let ink = if primary { [20, 16, 8, 255] } else { paint::TEXT };
    paint::fill_round(pixmap, x, y, w, h, 8.0 * s, bg);
    if !primary {
        paint::stroke_round(pixmap, x, y, w, h, 8.0 * s, s, paint::LINE);
    }
    let label = fonts.ellipsize(Weight::Semibold, 12.5 * s, text, w - 12.0 * s);
    let lw = fonts.width(Weight::Semibold, 12.5 * s, &label);
    fonts.draw(pixmap, Weight::Semibold, 12.5 * s, ink, x + (w - lw) / 2.0, y + h * 0.68, &label);
    ui.widgets.push((id, [x, y, w, h]));
}

fn toggle(fonts: &mut Fonts, pixmap: &mut Pixmap, ui: &mut BookUi, x: f32, y: f32, s: f32, text: &str, on: bool, id: WidgetId) {
    let rect = [x, y, 140.0 * s, 26.0 * s];
    paint::fill_round(pixmap, x, y + 4.0 * s, 16.0 * s, 16.0 * s, 4.0 * s, if on { paint::GOLD } else { paint::BG_RAISED });
    if on {
        fonts.draw(pixmap, Weight::Semibold, 12.0 * s, [20, 16, 8, 255], x + 3.0 * s, y + 16.0 * s, "✓");
    } else {
        paint::stroke_round(pixmap, x, y + 4.0 * s, 16.0 * s, 16.0 * s, 4.0 * s, s, paint::LINE);
    }
    fonts.draw(pixmap, Weight::Regular, 12.5 * s, paint::TEXT, x + 22.0 * s, y + 16.0 * s, text);
    ui.widgets.push((id, rect));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_clears_a_custom_price() {
        let mut ui = BookUi::default();
        ui.selected = Some("g0vn".into());
        ui.price = "12 500".into();
        let mut cfg = Config::default();
        apply_price(&mut ui, &mut cfg);
        assert_eq!(cfg.overrides.get("g0vn"), Some(&12500));
        clear_price(&mut ui, &mut cfg);
        assert!(cfg.overrides.is_empty());
    }

    #[test]
    fn own_fee_is_applied_on_top_of_the_auction_fee() {
        let mut ui = BookUi::default();
        ui.focus = Focus::OwnFee;
        ui.own_fee.clear();
        ui.cursor = 0;
        let mut cfg = Config::default();
        assert_eq!(on_key(&mut ui, BookKey::Char('1'), &mut cfg, None), BookCmd::Save);
        assert_eq!(on_key(&mut ui, BookKey::Char('0'), &mut cfg, None), BookCmd::Save);
        assert_eq!(cfg.own_fee, 10.0);
        assert_eq!(cfg.cut().offer(100_000), 85_500);
    }
}
