use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::parse::{self, Rank};

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub norm: String,
    /// Name without a trailing rank in parentheses: «Набор компонентов брони (Мастер)».
    pub base: String,
    pub rank: Option<Rank>,
    pub color: String,
    pub icon: String,
}

impl Item {
    fn new(id: String, name: String, color: String, icon: String) -> Self {
        let (norm, base, rank) = classify(&name, &color);
        Self { id, name, norm, base, rank, color, icon }
    }
}

/// Rank written in the name beats the color tag. Several component kits are
/// colored DEFAULT and keep the rank only in parentheses.
fn classify(name: &str, color: &str) -> (String, String, Option<Rank>) {
    let norm = parse::normalize(name);
    let words: Vec<&str> = norm.split_whitespace().collect();
    if let Some((last, rest)) = words.split_last() {
        if let Some(rank) = Rank::from_word(last) {
            if name.contains('(') || name.contains('[') {
                let base = rest.join(" ");
                if !base.is_empty() {
                    return (norm, base, Some(rank));
                }
            }
        }
    }
    let base = norm.clone();
    (norm, base, parse::rank_of_color(color))
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub commit: String,
    pub partial: bool,
    items: Vec<Item>,
    by_id: HashMap<String, usize>,
    by_norm: HashMap<String, Vec<usize>>,
    by_base: HashMap<String, Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchKind {
    None,
    One { id: String, rank_ok: bool },
    Many { ids: Vec<String> },
}

impl Catalog {
    pub fn new() -> Self {
        Self {
            commit: String::new(),
            partial: true,
            items: Vec::new(),
            by_id: HashMap::new(),
            by_norm: HashMap::new(),
            by_base: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.by_id.get(id).map(|i| &self.items[*i])
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn from_listing_json(bytes: &[u8]) -> Result<Self, String> {
        let entries: Vec<Value> = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut cat = Self::new();
        for entry in entries {
            let data = entry.get("data").and_then(|v| v.as_str()).unwrap_or("");
            let id = entry
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| id_from_path(data));
            if id.is_empty() {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(name_from_value)
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let icon = entry
                .get("icon")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| icon_from_item_path(data));
            let color = entry
                .get("color")
                .and_then(|v| v.as_str())
                .unwrap_or("DEFAULT")
                .to_string();
            cat.insert(Item::new(id, name, color, icon));
        }
        cat.partial = true;
        cat.reindex();
        if cat.is_empty() {
            return Err("в listing.json нет предметов".into());
        }
        Ok(cat)
    }

    pub fn ingest_item_json(&mut self, json: &str, path_hint: &str) {
        let Ok(value) = serde_json::from_str::<Value>(json) else {
            return;
        };
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id_from_path(path_hint));
        if id.is_empty() {
            return;
        }
        let Some(name) = value.get("name").and_then(name_from_value) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let color = value
            .get("color")
            .and_then(|v| v.as_str())
            .unwrap_or("DEFAULT")
            .to_string();
        let icon = icon_from_item_path(path_hint);
        self.insert(Item::new(id, name, color, icon));
    }

    pub fn finish(&mut self, commit: &str, partial: bool) {
        self.commit = commit.to_string();
        self.partial = partial;
        self.reindex();
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        #[derive(serde::Serialize)]
        struct FileItem<'a> {
            id: &'a str,
            name: &'a str,
            color: &'a str,
            icon: &'a str,
        }
        #[derive(serde::Serialize)]
        struct File<'a> {
            commit: &'a str,
            partial: bool,
            items: Vec<FileItem<'a>>,
        }
        let file = File {
            commit: &self.commit,
            partial: self.partial,
            items: self
                .items
                .iter()
                .map(|it| FileItem {
                    id: &it.id,
                    name: &it.name,
                    color: &it.color,
                    icon: &it.icon,
                })
                .collect(),
        };
        let body = serde_json::to_string(&file).map_err(|e| e.to_string())?;
        fs::write(path, body).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        #[derive(Deserialize)]
        struct FileItem {
            id: String,
            name: String,
            color: String,
            icon: String,
        }
        #[derive(Deserialize)]
        struct File {
            commit: String,
            partial: bool,
            items: Vec<FileItem>,
        }
        let file: File = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut cat = Self::new();
        cat.commit = file.commit;
        cat.partial = file.partial;
        for it in file.items {
            cat.insert(Item::new(it.id, it.name, it.color, it.icon));
        }
        cat.reindex();
        Ok(cat)
    }

    pub fn resolve(
        &self,
        name: &str,
        qty: u32,
        rank: Option<Rank>,
        aliases: &std::collections::BTreeMap<String, String>,
    ) -> (String, u32, MatchKind) {
        self.resolve_priced(name, qty, rank, aliases, &std::collections::BTreeMap::new())
    }

    /// Same as [`resolve`], but items with a custom price win when the OCR
    /// line is a plausible match. A priced «Большой подарок» beats a crate.
    pub fn resolve_priced(
        &self,
        name: &str,
        qty: u32,
        rank: Option<Rank>,
        aliases: &std::collections::BTreeMap<String, String>,
        overrides: &std::collections::BTreeMap<String, i64>,
    ) -> (String, u32, MatchKind) {
        let key = parse::normalize(name);
        if let Some(id) = aliases.get(&key) {
            if self.by_id.contains_key(id) {
                return (name.to_string(), qty, MatchKind::One { id: id.clone(), rank_ok: true });
            }
        }
        let direct = self.prefer_priced(&key, self.match_name(&key, rank), overrides);
        if qty == 1 {
            if let Some((shorter, q)) = parse::split_trailing_qty(name) {
                let short_key = parse::normalize(&shorter);
                let shortened =
                    self.prefer_priced(&short_key, self.match_name(&short_key, rank), overrides);
                let short_exact = self.by_norm.contains_key(&short_key);
                let direct_exact = self.by_norm.contains_key(&key);
                if (short_exact && !direct_exact) || better(&shortened, &direct) {
                    return (shorter, q, shortened);
                }
            }
        }
        (name.to_string(), qty, direct)
    }

    fn prefer_priced(
        &self,
        key: &str,
        hit: MatchKind,
        overrides: &std::collections::BTreeMap<String, i64>,
    ) -> MatchKind {
        if overrides.is_empty() || key.is_empty() {
            return hit;
        }
        if let MatchKind::One { ref id, .. } = hit {
            if overrides.contains_key(id) {
                return hit;
            }
        }
        let mut best: Option<(String, f32)> = None;
        for id in overrides.keys() {
            let Some(item) = self.get(id) else { continue };
            if gift_container(&item.norm) && !gift_container(key) {
                continue;
            }
            let mut score = similarity(key, &item.norm);
            if !gift_container(key)
                && plain_gift(&item.norm)
                && gift_size_stem(key).is_some_and(|s| gift_stem_matches(&item.norm, s))
            {
                score = score.max(0.90);
            }
            if score < 0.80 {
                continue;
            }
            if best.as_ref().map(|(_, s)| score > *s + 0.01).unwrap_or(true) {
                best = Some((id.clone(), score));
            }
        }
        let Some((id, score)) = best else {
            return hit;
        };
        match &hit {
            MatchKind::One { id: cur, .. } => {
                let cur_score = self
                    .get(cur)
                    .map(|it| similarity(key, &it.norm))
                    .unwrap_or(0.0);
                let crate_instead_of_gift = self
                    .get(cur)
                    .is_some_and(|it| gift_container(&it.norm) && !gift_container(key));
                // A clear unpriced hit stays. Priced names win only ties / near-ties.
                let near_tie = score + 0.015 >= cur_score && cur_score < 0.97;
                if crate_instead_of_gift || (near_tie && score + 0.02 >= cur_score) {
                    MatchKind::One {
                        id,
                        rank_ok: true,
                    }
                } else {
                    hit
                }
            }
            MatchKind::Many { ids } if ids.iter().any(|x| x == &id) || score >= 0.86 => {
                MatchKind::One {
                    id,
                    rank_ok: true,
                }
            }
            MatchKind::None if score >= 0.86 => MatchKind::One {
                id,
                rank_ok: true,
            },
            _ => hit,
        }
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<usize> {
        let q = parse::normalize(query);
        if q.is_empty() {
            return Vec::new();
        }
        let mut pref = Vec::new();
        let mut rest = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if item.norm.starts_with(&q) || item.norm.split(' ').any(|w| w.starts_with(&q)) || item.id.eq_ignore_ascii_case(query.trim())
            {
                pref.push(i);
            } else if item.norm.contains(&q) {
                rest.push(i);
            }
            if pref.len() >= limit {
                break;
            }
        }
        pref.truncate(limit);
        for i in rest {
            if pref.len() >= limit {
                break;
            }
            pref.push(i);
        }
        pref
    }

    fn match_name(&self, key: &str, rank: Option<Rank>) -> MatchKind {
        if key.is_empty() {
            return MatchKind::None;
        }
        if let Some(idxs) = self.by_norm.get(key) {
            return decide_exact(self, idxs, rank);
        }
        if let Some(idxs) = self.by_base.get(key) {
            return narrow(self, idxs, rank, true);
        }
        let len = key.chars().count();
        if len < 3 {
            return MatchKind::None;
        }
        let threshold = if len >= 10 {
            0.84
        } else if len >= 6 {
            0.88
        } else {
            0.93
        };
        let mut scored = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let n = item.norm.chars().count();
            if n == 0 {
                continue;
            }
            let diff = (n as i32 - len as i32).unsigned_abs() as f32;
            if diff > (n.max(len) as f32) * 0.28 {
                continue;
            }
            let score = similarity(key, &item.norm);
            if score >= threshold {
                scored.push((i, score));
            }
        }
        if scored.is_empty() {
            // Gift size can still be recovered from a mangled adjective even when
            // whole-string fuzzy score never clears the threshold.
            if let Some(hit) = gift_size_pick(self, key, &[]) {
                return hit;
            }
            let prefix = self.unique_prefix(key, rank);
            if !matches!(prefix, MatchKind::None) {
                return prefix;
            }
            return self.snap_words(key, rank);
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(hit) = gift_size_pick(self, key, &scored) {
            return hit;
        }
        let top = scored[0].1;
        let close: Vec<usize> = scored
            .iter()
            .filter(|(_, s)| top - *s <= 0.035)
            .map(|(i, _)| *i)
            .take(6)
            .collect();
        narrow(self, &close, rank, false)
    }

    fn insert(&mut self, item: Item) {
        if let Some(&idx) = self.by_id.get(&item.id) {
            if self.items[idx].icon.is_empty() && !item.icon.is_empty() {
                self.items[idx].icon = item.icon;
            }
            if self.items[idx].name != item.name && !item.name.is_empty() {
                self.items[idx].name = item.name;
                self.items[idx].norm = item.norm;
                self.items[idx].base = item.base;
                self.items[idx].rank = item.rank;
                self.items[idx].color = item.color;
            }
            return;
        }
        let idx = self.items.len();
        self.by_id.insert(item.id.clone(), idx);
        self.items.push(item);
    }

    fn reindex(&mut self) {
        self.by_id.clear();
        self.by_norm.clear();
        self.by_base.clear();
        for (i, item) in self.items.iter().enumerate() {
            self.by_id.insert(item.id.clone(), i);
            self.by_norm.entry(item.norm.clone()).or_default().push(i);
            if item.base != item.norm {
                self.by_base.entry(item.base.clone()).or_default().push(i);
            }
        }
    }
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

fn decide_exact(cat: &Catalog, idxs: &[usize], rank: Option<Rank>) -> MatchKind {
    narrow(cat, idxs, rank, true)
}

fn narrow(cat: &Catalog, idxs: &[usize], rank: Option<Rank>, exact: bool) -> MatchKind {
    if idxs.is_empty() {
        return MatchKind::None;
    }
    if let Some(rank) = rank {
        let filtered: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|i| cat.items[*i].rank == Some(rank))
            .collect();
        if filtered.len() == 1 {
            return MatchKind::One {
                id: cat.items[filtered[0]].id.clone(),
                rank_ok: true,
            };
        }
        if filtered.len() > 1 {
            return MatchKind::Many {
                ids: filtered.into_iter().take(6).map(|i| cat.items[i].id.clone()).collect(),
            };
        }
        if exact && idxs.len() == 1 {
            return MatchKind::One {
                id: cat.items[idxs[0]].id.clone(),
                rank_ok: false,
            };
        }
    }
    if idxs.len() == 1 {
        return MatchKind::One {
            id: cat.items[idxs[0]].id.clone(),
            rank_ok: true,
        };
    }
    MatchKind::Many {
        ids: idxs.iter().take(6).map(|i| cat.items[*i].id.clone()).collect(),
    }
}

impl Catalog {
    /// «Янтарная» → unique «Янтарная полынь» when only one catalog name fits.
    fn unique_prefix(&self, key: &str, rank: Option<Rank>) -> MatchKind {
        let len = key.chars().count();
        if len < 5 {
            return MatchKind::None;
        }
        let mut hits = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if item.norm == key || item.norm.starts_with(&format!("{key} ")) {
                hits.push(i);
                continue;
            }
            if let Some(first) = item.norm.split_whitespace().next() {
                if first == key || (first.starts_with(key) && key.chars().count() >= 6) {
                    hits.push(i);
                }
            }
        }
        hits.sort_unstable();
        hits.dedup();
        if hits.is_empty() {
            return MatchKind::None;
        }
        narrow(self, &hits, rank, false)
    }

    /// OCR is a few letters off. Pick the catalog name whose words line up,
    /// and only when that name is clearly closer than the next one.
    fn snap_words(&self, key: &str, rank: Option<Rank>) -> MatchKind {
        let words = snap_words_of(key);
        if words.len() < 1 || words.iter().map(|w| w.chars().count()).sum::<usize>() < 4 {
            return MatchKind::None;
        }
        let query = words.join(" ");
        let mut scored = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let score = word_agreement(&query, &item.norm);
            if score >= 0.74 {
                scored.push((i, score));
            }
        }
        if scored.is_empty() {
            return MatchKind::None;
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(hit) = gift_size_pick(self, key, &scored) {
            return hit;
        }
        let top = scored[0].1;
        let second = scored.get(1).map(|row| row.1).unwrap_or(0.0);
        if top - second < 0.06 {
            let close: Vec<usize> = scored
                .iter()
                .filter(|(_, score)| top - *score <= 0.05)
                .map(|(i, _)| *i)
                .take(6)
                .collect();
            return narrow(self, &close, rank, false);
        }
        narrow(self, &[scored[0].0], rank, false)
    }
}

/// Canonical gift-size stems, longest / most distinctive first.
const GIFT_SIZES: &[&str] = &["огромн", "маленьк", "маленк", "скромн", "обычн", "больш"];

/// «Огромный / Большой / Скромный / … подарок» share most letters; OCR noise
/// otherwise collapses them into each other. Prefer the adjective that matches.
fn gift_size_pick(cat: &Catalog, key: &str, scored: &[(usize, f32)]) -> Option<MatchKind> {
    if !key.contains("подар") {
        return None;
    }
    let Some(want) = gift_size_stem(key) else {
        return None;
    };
    let want_container = gift_container(key);
    let mut hits = Vec::new();
    for (i, score) in scored {
        let name = &cat.items[*i].norm;
        if !gift_name_ok(name, want_container) {
            continue;
        }
        if gift_stem_matches(name, want) {
            let bias = if plain_gift(name) { 0.08 } else { 0.02 };
            hits.push((*i, *score + bias));
        }
    }
    if hits.is_empty() {
        // Adjective in the OCR string → only keep catalog gifts with it,
        // even if fuzzy score preferred a sibling size.
        for (i, item) in cat.items.iter().enumerate() {
            if gift_name_ok(&item.norm, want_container) && gift_stem_matches(&item.norm, want) {
                let score = if plain_gift(&item.norm) { 1.1 } else { 1.0 };
                hits.push((i, score));
            }
        }
    }
    if hits.is_empty() {
        return None;
    }
    hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    Some(narrow(cat, &[hits[0].0], None, false))
}

fn gift_container(name: &str) -> bool {
    name.contains("ящик")
        || name.contains("ящн")
        || name.contains("яшик")
        || name.contains("мешок")
        || name.contains("мешк")
}

fn plain_gift(name: &str) -> bool {
    name.contains("подар") && !gift_container(name) && !name.contains("набор") && !name.contains("скин")
        && !name.contains("стикер") && !name.contains("паттерн")
}

fn gift_name_ok(name: &str, want_container: bool) -> bool {
    if !name.contains("подар") {
        return false;
    }
    if want_container {
        gift_container(name)
    } else {
        plain_gift(name)
    }
}

fn gift_stem_matches(name: &str, want: &str) -> bool {
    if name.contains(want) {
        return true;
    }
    // «маленьк» / «маленк» are the same size.
    if want.starts_with("мален") {
        return name.contains("маленьк") || name.contains("маленк");
    }
    false
}

/// Pick gift size from OCR, tolerant to missing soft signs and 1–2 letter slips.
fn gift_size_stem(key: &str) -> Option<&'static str> {
    for stem in GIFT_SIZES {
        if key.contains(stem) {
            return Some(stem);
        }
    }
    // OCR often drops soft sign / swaps a letter: «огроиный», «скроиный», «обычныи».
    let mut best: Option<(&'static str, usize)> = None;
    for word in key.split_whitespace() {
        // Strip trailing junk WinOCR sticks on («огролныйг», «подароке»).
        let cleaned: String = word
            .chars()
            .filter(|c| c.is_alphabetic())
            .take(10)
            .collect();
        if cleaned.chars().count() < 4 {
            continue;
        }
        for stem in GIFT_SIZES {
            let wchars: Vec<char> = cleaned.chars().take(stem.chars().count() + 2).collect();
            let schars: Vec<char> = stem.chars().collect();
            let d = levenshtein(&wchars, &schars);
            let max_d = if stem.chars().count() >= 6 { 2 } else { 1 };
            if d <= max_d {
                match best {
                    Some((_, bd)) if d >= bd => {}
                    _ => best = Some((*stem, d)),
                }
            }
            // Prefix hit when OCR truncates the adjective («огро», «скро», «обыч»).
            let prefix_n = stem.chars().count().min(4);
            let stem_pref: String = stem.chars().take(prefix_n).collect();
            let word_pref: String = cleaned.chars().take(prefix_n).collect();
            if prefix_n >= 4 && word_pref == stem_pref {
                match best {
                    Some((_, bd)) if bd == 0 => {}
                    _ => best = Some((*stem, 1)),
                }
            }
        }
    }
    best.map(|(s, _)| s)
}

fn snap_words_of(key: &str) -> Vec<String> {
    key.split_whitespace()
        .filter(|word| word.chars().count() >= 3)
        .filter(|word| Rank::from_word(word).is_none() && Rank::from_garbled(word).is_none())
        .map(|word| word.to_string())
        .collect()
}

fn word_agreement(ocr: &str, item: &str) -> f32 {
    let ow = snap_words_of(ocr);
    let iw = snap_words_of(item);
    if ow.is_empty() || iw.is_empty() {
        return 0.0;
    }
    let mut used = vec![false; iw.len()];
    let mut sum = 0.0f32;
    let mut hits = 0usize;
    for word in &ow {
        let mut best = 0.0f32;
        let mut at = None;
        for (i, cand) in iw.iter().enumerate() {
            if used[i] {
                continue;
            }
            let score = parse::ocr_similarity(word, cand);
            if score > best {
                best = score;
                at = Some(i);
            }
        }
        if best >= 0.70 {
            if let Some(i) = at {
                used[i] = true;
            }
            sum += best;
            hits += 1;
        }
    }
    if hits == 0 {
        return 0.0;
    }
    let cover_ocr = hits as f32 / ow.len() as f32;
    let cover_item = used.iter().filter(|flag| **flag).count() as f32 / iw.len() as f32;
    if cover_ocr < 0.66 || cover_item < 0.66 {
        return 0.0;
    }
    sum / ow.len() as f32
}

fn better(candidate: &MatchKind, current: &MatchKind) -> bool {
    match (candidate, current) {
        (MatchKind::One { .. }, MatchKind::None) => true,
        (MatchKind::One { .. }, MatchKind::Many { .. }) => true,
        (MatchKind::Many { .. }, MatchKind::None) => true,
        _ => false,
    }
}

fn similarity(a: &str, b: &str) -> f32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len().max(bc.len());
    if m == 0 {
        return 1.0;
    }
    let d = levenshtein(&ac, &bc);
    1.0 - d as f32 / m as f32
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn name_from_value(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    if let Some(ru) = value.get("ru").and_then(|v| v.as_str()) {
        if !ru.is_empty() {
            return Some(ru.to_string());
        }
    }
    if let Some(lines) = value.get("lines").and_then(|v| v.as_object()) {
        if let Some(ru) = lines.get("ru").and_then(|v| v.as_str()) {
            return Some(ru.to_string());
        }
        if let Some(en) = lines.get("en").and_then(|v| v.as_str()) {
            return Some(en.to_string());
        }
    }
    value
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn id_from_path(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.trim_end_matches(".json").trim_end_matches(".png").to_string()
}

pub fn icon_from_item_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let Some(idx) = path.find("/items/") else {
        let id = id_from_path(&path);
        return if id.is_empty() { String::new() } else { format!("/icons/{id}.png") };
    };
    let rest = path[idx + "/items/".len()..].trim_end_matches(".json");
    format!("/icons/{rest}.png")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn sample() -> Catalog {
        let json = r#"[
            {"data":"/items/misc/g0vn.json","icon":"/icons/misc/g0vn.png","name":{"lines":{"ru":"Канистра с бензином"}},"color":"RANK_NEWBIE"},
            {"data":"/items/misc/z7lk.json","icon":"/icons/misc/z7lk.png","name":{"lines":{"ru":"Канистра с дизелем"}},"color":"RANK_STALKER"},
            {"data":"/items/weapon/a.json","icon":"/icons/weapon/a.png","name":{"lines":{"ru":"Магазин 5.56"}},"color":"RANK_NEWBIE"},
            {"data":"/items/weapon/b.json","icon":"/icons/weapon/b.png","name":{"lines":{"ru":"Магазин 5.56"}},"color":"RANK_MASTER"},
            {"data":"/items/misc/zyv9.json","icon":"/icons/misc/zyv9.png","name":{"lines":{"ru":"Кисель"}},"color":"DEFAULT"}
        ]"#;
        Catalog::from_listing_json(json.as_bytes()).unwrap()
    }

    #[test]
    fn exact_typo_and_rank() {
        let cat = sample();
        let aliases = BTreeMap::new();
        let (_n, q, hit) = cat.resolve("Канистра с бензином", 1, None, &aliases);
        assert_eq!(q, 1);
        assert_eq!(hit, MatchKind::One { id: "g0vn".into(), rank_ok: true });

        let (_n, _, hit) = cat.resolve("канистра с бензином", 1, Some(Rank::Master), &aliases);
        assert_eq!(hit, MatchKind::One { id: "g0vn".into(), rank_ok: false });

        let (_n, _, hit) = cat.resolve("Канистрa с бензином", 1, None, &aliases);
        match hit {
            MatchKind::One { id, .. } => assert_eq!(id, "g0vn"),
            other => panic!("{other:?}"),
        }

        let (_n, _, hit) = cat.resolve("Магазин 5.56", 1, Some(Rank::Master), &aliases);
        assert_eq!(hit, MatchKind::One { id: "b".into(), rank_ok: true });

        let (_n, _, hit) = cat.resolve("Магазин 5.56", 1, None, &aliases);
        assert!(matches!(hit, MatchKind::Many { .. }));
    }

    #[test]
    fn trailing_number_becomes_quantity_when_the_name_matches() {
        let cat = sample();
        let (name, qty, hit) = cat.resolve("Канистра с бензином 4", 1, None, &BTreeMap::new());
        assert_eq!(name, "Канистра с бензином");
        assert_eq!(qty, 4);
        assert!(matches!(hit, MatchKind::One { .. }));
    }

    #[test]
    fn alias_wins() {
        let cat = sample();
        let mut aliases = BTreeMap::new();
        aliases.insert(parse::normalize("кривая строка"), "zyv9".into());
        let (_n, _, hit) = cat.resolve("кривая строка", 2, None, &aliases);
        assert_eq!(hit, MatchKind::One { id: "zyv9".into(), rank_ok: true });
    }

    fn trade() -> Catalog {
        let json = r#"[
            {"id":"jRe3XTrk","category":"other/misc","name":{"ru":"Набор компонентов брони (Мастер)"},"color":"RANK_MASTER"},
            {"id":"iUV5K3Nk","name":{"ru":"Набор компонентов брони (Ветеран)"},"color":"DEFAULT"},
            {"id":"wfN0Phpp","name":{"ru":"Набор компонентов брони (Сталкер)"},"color":"RANK_STALKER"},
            {"id":"IGKhe6El","name":{"ru":"Набор компонентов брони (Новичок)"},"color":"RANK_NEWBIE"},
            {"id":"nVcwpSEJ","name":{"ru":"Компонент брони (Мастер)"},"color":"DEFAULT"},
            {"id":"sAkV9rtC","name":{"ru":"Компонент брони (Ветеран)"},"color":"DEFAULT"},
            {"id":"tDpjSLto","name":{"ru":"Компонент брони (Сталкер)"},"color":"DEFAULT"},
            {"id":"Ex5ioOif","name":{"ru":"Компонент брони (Новичок)"},"color":"RANK_NEWBIE"},
            {"id":"2w5jGvy7","name":{"ru":"Компонент оружия (Мастер)"},"color":"DEFAULT"},
            {"id":"uJj59xnV","name":{"ru":"Набор компонентов оружия (Мастер)"},"color":"DEFAULT"},
            {"id":"y3nmw","name":{"ru":"Продвинутые запчасти"},"color":"RANK_MASTER"},
            {"id":"96z2z","name":{"ru":"Хронопыль"},"color":"RANK_VETERAN"},
            {"id":"zyv9","name":{"ru":"Кисель"},"color":"DEFAULT"},
            {"id":"2d56","name":{"ru":"Набор болтов"},"color":"DEFAULT"},
            {"id":"0rn7d","name":{"ru":"Бронекостюм «Авангард»"},"color":"RANK_MASTER"},
            {"id":"Yfw241mn","name":{"ru":"Закрытый контейнер с реально важным компонентом для неповторимого оружия Эстакады"},"color":"DEFAULT"}
        ]"#;
        Catalog::from_listing_json(json.as_bytes()).unwrap()
    }

    #[test]
    fn gift_sizes_do_not_collapse() {
        let json = r#"[
            {"id":"AeEpXAZ4","name":{"ru":"Огромный подарок"},"color":"DEFAULT"},
            {"id":"5d61baiZ","name":{"ru":"Большой подарок"},"color":"DEFAULT"},
            {"id":"IdroEtY1","name":{"ru":"Обычный подарок"},"color":"DEFAULT"},
            {"id":"TiMWJOSf","name":{"ru":"Скромный подарок"},"color":"DEFAULT"},
            {"id":"X3cL3eHN","name":{"ru":"Маленький подарок"},"color":"DEFAULT"},
            {"id":"tzSwN10T","name":{"ru":"Большой ящик с подарками"},"color":"DEFAULT"},
            {"id":"Aeiim3hm","name":{"ru":"Огромный ящик с подарками"},"color":"DEFAULT"},
            {"id":"wzLB3Q3Z","name":{"ru":"Маленький ящик с подарками"},"color":"DEFAULT"}
        ]"#;
        let cat = Catalog::from_listing_json(json.as_bytes()).unwrap();
        let aliases = BTreeMap::new();
        let cases = [
            ("Огромный подарок", "AeEpXAZ4"),
            ("Большой подарок", "5d61baiZ"),
            ("Обычный подарок", "IdroEtY1"),
            ("Скромный подарок", "TiMWJOSf"),
            ("Маленький подарок", "X3cL3eHN"),
            ("Огромный псдарок", "AeEpXAZ4"),
            ("Большой псдарок", "5d61baiZ"),
            // Discord ewrpp failure: OCR mush must not snap to the wrong gift size.
            ("Огромный подарок x 380", "AeEpXAZ4"),
            ("Большой подарок x 482", "5d61baiZ"),
            ("Огромныи подарок", "AeEpXAZ4"),
            ("Обычныи подарок", "IdroEtY1"),
            ("Маленкий подарок", "X3cL3eHN"),
            ("Скроиный подарок", "TiMWJOSf"),
            ("Огроиный подарок x 215", "AeEpXAZ4"),
            ("Огромный подарок x 11", "AeEpXAZ4"),
            ("Большой подарок x 21", "5d61baiZ"),
            ("Обычный подарок x 5", "IdroEtY1"),
            ("Скромный подарок x 5", "TiMWJOSf"),
            // Truncated / sticky OCR adjectives still pick the right size.
            ("Огро подарок", "AeEpXAZ4"),
            ("Скро подарок x 5", "TiMWJOSf"),
            ("Обыч подарок", "IdroEtY1"),
            ("Большойподарок", "5d61baiZ"),
            ("Большой подарок", "5d61baiZ"),
            ("Огромный подарок", "AeEpXAZ4"),
        ];
        for (name, id) in cases {
            let (_n, _, hit) = cat.resolve(name, 1, None, &aliases);
            assert_eq!(hit, MatchKind::One { id: id.into(), rank_ok: true }, "{name} => {hit:?}");
        }
        let (_n, _, hit) = cat.resolve("Большой ящик с подарками", 1, None, &aliases);
        assert_eq!(hit, MatchKind::One { id: "tzSwN10T".into(), rank_ok: true });
        let mut overrides = BTreeMap::new();
        overrides.insert("5d61baiZ".into(), 1500);
        let (_n, _, hit) = cat.resolve_priced("Большой подарок", 1, None, &aliases, &overrides);
        assert_eq!(hit, MatchKind::One { id: "5d61baiZ".into(), rank_ok: true });
        let (_n, _, hit) = cat.resolve_priced("Большой псдарок", 1, None, &aliases, &overrides);
        assert_eq!(hit, MatchKind::One { id: "5d61baiZ".into(), rank_ok: true });
    }

    #[test]
    fn live_ocr_dump_snaps() {
        use std::collections::BTreeMap;
        let path = std::path::Path::new("_remote/catalog.json");
        if !path.exists() {
            return;
        }
        let cat = Catalog::load(path).expect("cat");
        let aliases = BTreeMap::new();
        let samples = [
            "Протоартефакт x 26",
            "Набор компонентов брони (Мастер) x 100",
            "Набор КОМПОНЕНТОВ оружия (Мастер)",
            "Янтарная полынь г x 2",
            "Компонент оружия (Мастер) x 8",
            "КОмпОнёнт брони (Мастер) x 8",
            "Ндбор КОМПОНЕНТОВ брони (Мастер) x 100",
        ];
        for raw in samples {
            let line = parse::parse_line(raw);
            assert!(line.skip.is_none(), "{raw} skipped {:?}", line.skip);
            let (name, qty, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
            println!("{raw} => parsed={:?} qty={qty} hit={hit:?} resolved={name}", line.name);
            assert!(matches!(hit, MatchKind::One { .. }), "{raw} => {hit:?}");
        }
        let cases = [
            ("Большой подарок", "5d61baiZ"),
            ("Огромный подарок", "AeEpXAZ4"),
            ("Маленький подарок", "X3cL3eHN"),
            ("Обычный подарок", "IdroEtY1"),
            ("Скромный подарок", "TiMWJOSf"),
            ("Большой ящик с подарками", "tzSwN10T"),
            ("Огромный ящик с подарками", "Aeiim3hm"),
        ];
        for (name, id) in cases {
            let (_, _, hit) = cat.resolve(name, 1, None, &aliases);
            assert_eq!(hit, MatchKind::One { id: id.into(), rank_ok: true }, "{name} => {hit:?}");
        }
        let mut overrides = BTreeMap::new();
        overrides.insert("5d61baiZ".into(), 2200);
        let (_, _, hit) = cat.resolve_priced("Большой псдарок", 1, None, &aliases, &overrides);
        assert_eq!(hit, MatchKind::One { id: "5d61baiZ".into(), rank_ok: true });
        // Priced gift must not steal a crate row.
        let (_, _, hit) = cat.resolve_priced("Большой ящик с подарками", 1, None, &aliases, &overrides);
        assert_eq!(hit, MatchKind::One { id: "tzSwN10T".into(), rank_ok: true });
        // A priced sibling must not steal a clear unpriced kit row.
        let mut kit_price = BTreeMap::new();
        kit_price.insert("uJj59xnV".into(), 9000);
        let (_, _, hit) = cat.resolve_priced(
            "Набор компонентов брони (Мастер)",
            1,
            None,
            &aliases,
            &kit_price,
        );
        assert_eq!(hit, MatchKind::One { id: "jRe3XTrk".into(), rank_ok: true });
        let (_, _, hit) = cat.resolve_priced(
            "Компонент брони (Мастер)",
            1,
            None,
            &aliases,
            &kit_price,
        );
        assert_eq!(hit, MatchKind::One { id: "nVcwpSEJ".into(), rank_ok: true });
    }

    #[test]
    fn ocr_slip_snaps_to_the_real_item() {
        let cat = trade();
        let aliases = BTreeMap::new();
        let line = parse::parse_line("Небор компьонтов брони [Мэстдр] x 6");
        let (_name, qty, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert_eq!(qty, 6);
        assert_eq!(line.rank, Some(Rank::Master));
        assert_eq!(hit, MatchKind::One { id: "jRe3XTrk".into(), rank_ok: true });
        assert_eq!(cat.get("jRe3XTrk").unwrap().name, "Набор компонентов брони (Мастер)");

        let line = parse::parse_line("Компонднт оружия");
        let (_name, _, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert_eq!(hit, MatchKind::One { id: "2w5jGvy7".into(), rank_ok: true });

        let line = parse::parse_line("Компонднт брони");
        let (_name, _, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert!(matches!(hit, MatchKind::Many { .. }), "{hit:?}");

        let line = parse::parse_line("Компонднт брони [Мастер]");
        let (_name, _, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert_eq!(hit, MatchKind::One { id: "nVcwpSEJ".into(), rank_ok: true });

        let line = parse::parse_line("Небор комповнтв брони [Мэстдр]");
        let (_name, _, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert_eq!(hit, MatchKind::One { id: "jRe3XTrk".into(), rank_ok: true });

        let line = parse::parse_line("Компонднт оружия [Мастер] 7");
        let (_name, _, hit) = cat.resolve(&line.name, line.qty, line.rank, &aliases);
        assert_eq!(hit, MatchKind::One { id: "2w5jGvy7".into(), rank_ok: true });

        let (_, _, hit) = cat.resolve("Хронопыль", 1, None, &aliases);
        assert_eq!(hit, MatchKind::One { id: "96z2z".into(), rank_ok: true });

        let (_, _, hit) = cat.resolve("Елы лолк", 1, None, &aliases);
        assert_eq!(hit, MatchKind::None);
    }
}

