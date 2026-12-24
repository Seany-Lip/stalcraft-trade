use std::collections::{BTreeMap, HashMap};

use crate::catalog::{Catalog, MatchKind};
use crate::money::format_num;
use crate::parse::{ParsedLine, Rank};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Give,
    Recv,
}

#[derive(Clone, Debug)]
pub enum Quote {
    Live(i64),
    History(i64),
    Empty,
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSource {
    Live,
    History,
    Custom,
    Empty,
    Error,
    Unmatched,
    Ambiguous,
    Loading,
}

#[derive(Clone, Debug)]
pub struct RowVal {
    pub name: String,
    pub alias: String,
    pub qty: u32,
    pub item_id: Option<String>,
    pub color: String,
    pub unit: Option<i64>,
    pub sum: Option<i64>,
    pub source: RowSource,
    pub detail: String,
    pub warn: bool,
    pub rank: Option<Rank>,
    pub upgrade: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct SideValuation {
    pub rows: Vec<RowVal>,
    pub known_total: i64,
    pub missing: u32,
    pub pending: u32,
}

pub fn valuate(
    lines: &[ParsedLine],
    catalog: Option<&Catalog>,
    aliases: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, i64>,
    quotes: &HashMap<String, Quote>,
    api_ready: bool,
) -> SideValuation {
    let mut rows = Vec::new();
    let mut known_total = 0i64;
    let mut missing = 0u32;
    let mut pending = 0u32;
    for line in lines {
        if line.skip.is_some() {
            continue;
        }
        let row = price_line(line, catalog, aliases, overrides, quotes, api_ready);
        match row.source {
            RowSource::Loading => pending += 1,
            RowSource::Live | RowSource::History | RowSource::Custom => {
                if let Some(sum) = row.sum {
                    known_total = known_total.saturating_add(sum);
                }
            }
            _ => missing += 1,
        }
        rows.push(row);
    }
    SideValuation {
        rows,
        known_total,
        missing,
        pending,
    }
}

fn price_line(
    line: &ParsedLine,
    catalog: Option<&Catalog>,
    aliases: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, i64>,
    quotes: &HashMap<String, Quote>,
    api_ready: bool,
) -> RowVal {
    let Some(catalog) = catalog else {
        return bare(line, RowSource::Loading, "база ещё качается".into(), true);
    };
    let (name, qty, hit) = catalog.resolve_priced(&line.name, line.qty, line.rank, aliases, overrides);
    match hit {
        MatchKind::None => bare(line, RowSource::Unmatched, "нет в базе — привяжите в своих ценах".into(), true),
        MatchKind::Many { ids } => {
            let (low, high) = range_of(&ids, quotes);
            let mut row = bare(line, RowSource::Ambiguous, String::new(), true);
            row.name = name;
            row.qty = qty;
            row.detail = match (low, high) {
                (Some(a), Some(b)) if a != b => format!("несколько вариантов, от {} до {}", format_num(a), format_num(b)),
                (Some(a), Some(_)) => format!("несколько вариантов, около {}", format_num(a)),
                _ => "несколько предметов с таким именем".into(),
            };
            row.unit = None;
            let _ = ids;
            row
        }
        MatchKind::One { id, rank_ok } => {
            let item = catalog.get(&id);
            let display = item.map(|it| it.name.clone()).unwrap_or(name);
            let color = item.map(|it| it.color.clone()).unwrap_or_else(|| "DEFAULT".into());
            let mut detail_rank = String::new();
            if !rank_ok {
                detail_rank = "ранг в базе другой".into();
            }
            if let Some(unit) = overrides.get(&id).copied() {
                let mut row = priced(line, &display, qty, Some(id), &color, unit, RowSource::Custom, "своя цена".into());
                row.warn = !rank_ok;
                if !detail_rank.is_empty() {
                    row.detail = format!("своя цена · {detail_rank}");
                }
                return row;
            }
            let _ = api_ready;
            match quotes.get(&id) {
                None => {
                    let mut row = bare(line, RowSource::Loading, "считаю…".into(), false);
                    row.name = display;
                    row.qty = qty;
                    row.item_id = Some(id);
                    row.color = color;
                    row
                }
                Some(Quote::Live(unit)) => {
                    let note = if line.upgrade.is_some() {
                        "лот · без учёта заточки".into()
                    } else if detail_rank.is_empty() {
                        "мин. лот".into()
                    } else {
                        format!("мин. лот · {detail_rank}")
                    };
                    let mut row = priced(line, &display, qty, Some(id), &color, *unit, RowSource::Live, note);
                    row.warn = !rank_ok || line.upgrade.is_some();
                    row
                }
                Some(Quote::History(unit)) => {
                    let mut row = priced(line, &display, qty, Some(id), &color, *unit, RowSource::History, "медиана продаж, лотов нет".into());
                    row.warn = true;
                    row
                }
                Some(Quote::Empty) => {
                    let mut row = bare(line, RowSource::Empty, "на аукционе нет лотов".into(), true);
                    row.name = display;
                    row.qty = qty;
                    row.item_id = Some(id);
                    row.color = color;
                    row
                }
                Some(Quote::Error(msg)) => {
                    let mut row = bare(line, RowSource::Error, msg.clone(), true);
                    row.name = display;
                    row.qty = qty;
                    row.item_id = Some(id);
                    row.color = color;
                    row
                }
            }
        }
    }
}

fn range_of(ids: &[String], quotes: &HashMap<String, Quote>) -> (Option<i64>, Option<i64>) {
    let mut vals = Vec::new();
    for id in ids {
        if let Some(q) = quotes.get(id) {
            let unit = match q {
                Quote::Live(v) | Quote::History(v) => Some(*v),
                _ => None,
            };
            if let Some(v) = unit {
                vals.push(v);
            }
        }
    }
    if vals.is_empty() {
        return (None, None);
    }
    (vals.iter().copied().min(), vals.iter().copied().max())
}

fn priced(
    line: &ParsedLine,
    name: &str,
    qty: u32,
    id: Option<String>,
    color: &str,
    unit: i64,
    source: RowSource,
    detail: String,
) -> RowVal {
    RowVal {
        name: name.to_string(),
        alias: line.name.clone(),
        qty,
        item_id: id,
        color: color.to_string(),
        unit: Some(unit),
        sum: Some((qty as i64).saturating_mul(unit)),
        source,
        detail,
        warn: false,
        rank: line.rank,
        upgrade: line.upgrade,
    }
}

fn bare(line: &ParsedLine, source: RowSource, detail: String, warn: bool) -> RowVal {
    RowVal {
        name: line.name.clone(),
        alias: line.name.clone(),
        qty: line.qty,
        item_id: None,
        color: "DEFAULT".into(),
        unit: None,
        sum: None,
        source,
        detail,
        warn,
        rank: line.rank,
        upgrade: line.upgrade,
    }
}

pub fn ids_to_quote(
    lines: &[ParsedLine],
    catalog: &Catalog,
    aliases: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, i64>,
) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        if line.skip.is_some() {
            continue;
        }
        let (_n, _q, hit) = catalog.resolve_priced(&line.name, line.qty, line.rank, aliases, overrides);
        match hit {
            MatchKind::One { id, .. } => push_unique(&mut out, id),
            MatchKind::Many { ids } => {
                for id in ids.into_iter().take(5) {
                    push_unique(&mut out, id);
                }
            }
            MatchKind::None => {}
        }
    }
    out
}

fn push_unique(out: &mut Vec<String>, id: String) {
    if !out.iter().any(|e| e == &id) {
        out.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::parse;

    fn cat() -> Catalog {
        Catalog::from_listing_json(
            r#"[{"data":"/items/misc/g0vn.json","icon":"/icons/misc/g0vn.png","name":{"lines":{"ru":"Канистра с бензином"}},"color":"RANK_NEWBIE"}]"#.as_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn sums_live_price_and_prefers_override() {
        let catalog = cat();
        let line = parse::parse_line("Канистра с бензином × 4");
        let mut quotes = HashMap::new();
        quotes.insert("g0vn".into(), Quote::Live(6_200));
        let side = valuate(&[line.clone()], Some(&catalog), &BTreeMap::new(), &BTreeMap::new(), &quotes, true);
        assert_eq!(side.known_total, 24_800);
        assert_eq!(side.missing, 0);
        let mut over = BTreeMap::new();
        over.insert("g0vn".into(), 100);
        let side = valuate(&[line], Some(&catalog), &BTreeMap::new(), &over, &quotes, true);
        assert_eq!(side.known_total, 400);
        assert_eq!(side.rows[0].source, RowSource::Custom);
    }

    #[test]
    fn priced_gift_beats_crate_and_keeps_custom_price() {
        let catalog = Catalog::from_listing_json(
            r#"[
                {"id":"5d61baiZ","name":{"ru":"Большой подарок"},"color":"DEFAULT"},
                {"id":"tzSwN10T","name":{"ru":"Большой ящик с подарками"},"color":"DEFAULT"}
            ]"#
            .as_bytes(),
        )
        .unwrap();
        let mut over = BTreeMap::new();
        over.insert("5d61baiZ".into(), 1500);
        let line = parse::parse_line("Большой псдарок × 2");
        let side = valuate(&[line], Some(&catalog), &BTreeMap::new(), &over, &HashMap::new(), true);
        assert_eq!(side.rows[0].item_id.as_deref(), Some("5d61baiZ"));
        assert_eq!(side.rows[0].source, RowSource::Custom);
        assert_eq!(side.known_total, 3000);
        let crate_line = parse::parse_line("Большой ящик с подарками × 1");
        let side = valuate(
            &[crate_line],
            Some(&catalog),
            &BTreeMap::new(),
            &over,
            &HashMap::new(),
            true,
        );
        assert_eq!(side.rows[0].item_id.as_deref(), Some("tzSwN10T"));
    }

    #[test]
    fn unmatched_is_not_counted() {
        let catalog = cat();
        let line = parse::parse_line("Несуществующая деталь × 2");
        let side = valuate(&[line], Some(&catalog), &BTreeMap::new(), &BTreeMap::new(), &HashMap::new(), true);
        assert_eq!(side.known_total, 0);
        assert_eq!(side.missing, 1);
        assert_eq!(side.rows[0].source, RowSource::Unmatched);
    }
}
