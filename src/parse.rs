#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    Newbie,
    Stalker,
    Veteran,
    Master,
    Legend,
}

impl Rank {
    pub fn label(self) -> &'static str {
        match self {
            Self::Newbie => "Новичок",
            Self::Stalker => "Сталкер",
            Self::Veteran => "Ветеран",
            Self::Master => "Мастер",
            Self::Legend => "Легенда",
        }
    }

    pub fn color_key(self) -> &'static str {
        match self {
            Self::Newbie => "RANK_NEWBIE",
            Self::Stalker => "RANK_STALKER",
            Self::Veteran => "RANK_VETERAN",
            Self::Master => "RANK_MASTER",
            Self::Legend => "RANK_LEGEND",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        let w = normalize(word);
        match w.as_str() {
            "новичок" => Some(Self::Newbie),
            "сталкер" => Some(Self::Stalker),
            "ветеран" => Some(Self::Veteran),
            "мастер" => Some(Self::Master),
            "легенда" | "легендарный" => Some(Self::Legend),
            _ => None,
        }
    }

    /// OCR often mangles the rank in brackets: «Мэстдр» is still «Мастер».
    pub fn from_garbled(word: &str) -> Option<Self> {
        let w = normalize(word);
        if w.chars().count() < 4 {
            return None;
        }
        let table = [
            ("новичок", Self::Newbie),
            ("сталкер", Self::Stalker),
            ("ветеран", Self::Veteran),
            ("мастер", Self::Master),
            ("легенда", Self::Legend),
            ("легендарный", Self::Legend),
        ];
        let mut best: Option<(Self, f32)> = None;
        for (name, rank) in table {
            let score = ocr_similarity(&w, name);
            if best.map(|(_, prev)| score > prev).unwrap_or(true) {
                best = Some((rank, score));
            }
        }
        best.and_then(|(rank, score)| if score >= 0.68 { Some(rank) } else { None })
    }
}

/// How close two strings look after typical OCR swaps (а/о/е, и/н, д/е).
pub(crate) fn ocr_similarity(a: &str, b: &str) -> f32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len().max(bc.len());
    if m == 0 {
        return 1.0;
    }
    let cost = weighted_levenshtein(&ac, &bc);
    (1.0 - (cost as f32 / 2.0) / m as f32).clamp(0.0, 1.0)
}

fn weighted_levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).map(|n| n * 2).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = (i + 1) * 2;
        for (j, cb) in b.iter().enumerate() {
            let sub = if ca == cb {
                0
            } else if confusable(*ca, *cb) {
                1
            } else {
                2
            };
            cur[j + 1] = (prev[j + 1] + 2).min(cur[j] + 2).min(prev[j] + sub);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn confusable(a: char, b: char) -> bool {
    const PAIRS: &[[char; 2]] = &[
        ['а', 'о'],
        ['а', 'е'],
        ['а', 'я'],
        ['е', 'о'],
        ['е', 'э'],
        ['е', 'д'],
        ['и', 'й'],
        ['и', 'н'],
        ['н', 'п'],
        ['н', 'м'],
        ['м', 'т'],
        ['т', 'г'],
        ['д', 'л'],
        ['ь', 'ъ'],
        ['с', 'з'],
        ['в', 'б'],
        ['р', 'п'],
        ['у', 'ч'],
        ['к', 'н'],
        ['ј', 'р'], // Latin/Cyrillic je stuck on rank tails
    ];
    PAIRS.iter().any(|p| (p[0] == a && p[1] == b) || (p[0] == b && p[1] == a))
}

pub fn rank_of_color(color: &str) -> Option<Rank> {
    match color {
        "RANK_NEWBIE" => Some(Rank::Newbie),
        "RANK_STALKER" => Some(Rank::Stalker),
        "RANK_VETERAN" => Some(Rank::Veteran),
        "RANK_MASTER" => Some(Rank::Master),
        "RANK_LEGEND" => Some(Rank::Legend),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedLine {
    pub raw: String,
    pub name: String,
    pub qty: u32,
    pub rank: Option<Rank>,
    pub upgrade: Option<u8>,
    pub skip: Option<&'static str>,
}

pub fn parse_line(raw: &str) -> ParsedLine {
    let trimmed = raw.trim().trim_matches(|c: char| "•·-|–—☐□✓✔›>".contains(c));
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return skipped(raw, "пусто");
    }
    let folded = normalize(trimmed);
    if is_chrome(&folded) {
        return skipped(raw, "служебная строка");
    }

    let chars: Vec<char> = trimmed.chars().collect();
    let (rank, chars) = take_rank(&chars);
    let (qty, chars) = take_qty(&chars);
    let (upgrade, chars) = take_upgrade(&chars);
    let chars = strip_orphan_qty_tail(&chars);
    let name = cleanup_name(&chars);
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2 {
        return skipped(raw, "не название");
    }
    if Rank::from_word(&name).is_some() && name.split_whitespace().count() == 1 {
        return skipped(raw, "только ранг");
    }
    ParsedLine {
        raw: raw.trim().to_string(),
        name,
        qty,
        rank,
        upgrade,
        skip: None,
    }
}

pub fn looks_like_trade(text: &str) -> bool {
    let n = normalize(text);
    n.contains("обмен") || n.contains("предлож") || n.contains("отменить")
}

pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaced = false;
    for ch in text.chars() {
        let ch = if ch == 'ё' || ch == 'Ё' { 'е' } else { ch };
        for c in ch.to_lowercase() {
            // OCR sometimes glues Latin ј / j onto Cyrillic ranks («Мастарј»).
            if matches!(c, 'ј' | 'j') {
                spaced = true;
                continue;
            }
            // Latin look-alikes fold onto Cyrillic so «Kaнистра» / «PzB» compare
            // the same on both sides (catalog and OCR share this function).
            let c = match c {
                'a' => 'а',
                'e' => 'е',
                'o' => 'о',
                'p' => 'р',
                'c' => 'с',
                'x' => 'х',
                'y' => 'у',
                'k' => 'к',
                'm' => 'м',
                't' => 'т',
                'h' => 'н',
                'b' => 'в',
                other => other,
            };
            let c = match c {
                '«' | '»' | '"' | '“' | '”' | '\'' | '’' | '`' => ' ',
                c if c.is_alphanumeric() => c,
                _ => ' ',
            };
            if c == ' ' {
                spaced = true;
            } else {
                if spaced && !out.is_empty() {
                    out.push(' ');
                }
                spaced = false;
                out.push(c);
            }
        }
    }
    out
}

/// If OCR swallowed the multiply sign, `Канистра 5` still carries a quantity.
/// A real name that itself ends in a number (`АК 74`) is left alone when it
/// matches the catalogue better than the shortened form.
pub fn split_trailing_qty(name: &str) -> Option<(String, u32)> {
    let chars: Vec<char> = name.trim().chars().collect();
    if chars.len() < 3 {
        return None;
    }
    let mut i = chars.len();
    while i > 0 && chars[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == chars.len() || i == 0 {
        return None;
    }
    let sep = chars[i - 1];
    if !matches!(sep, ' ' | 'x' | 'X' | 'х' | 'Х' | '×' | '*') {
        return None;
    }
    let qty: u32 = chars[i..].iter().collect::<String>().parse().ok()?;
    if qty == 0 || qty > 1_000_000 {
        return None;
    }
    let base = cleanup_name(&chars[..i - 1]);
    if base.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return None;
    }
    Some((base, qty))
}

fn skipped(raw: &str, why: &'static str) -> ParsedLine {
    ParsedLine {
        raw: raw.trim().to_string(),
        name: String::new(),
        qty: 1,
        rank: None,
        upgrade: None,
        skip: Some(why),
    }
}

fn is_chrome(folded: &str) -> bool {
    const KEYS: &[&str] = &[
        "вы отда",
        "отдаете",
        "отдаешь",
        "вы получ",
        "получите",
        "получишь",
        "продолж",
        "сделк",
        "отменить",
        "нажмите",
        "использу",
        "езс",
        "выйти",
        "группир",
        "рубл",
    ];
    if KEYS.iter().any(|key| folded.contains(key)) {
        return true;
    }
    // Weight headers stay headers even when OCR mangles «получите» into «лплучите».
    // Item names in the trade lists do not carry «кг».
    if folded.contains("кг") && folded.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    // «Вы … 20,23 …» with a mangled verb still starts with вы + a number.
    let words: Vec<&str> = folded.split_whitespace().collect();
    if words.first() == Some(&"вы") && folded.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    false
}

/// OCR noise like «птд,--шл-г: гав.а.з к-» is not an item name.
pub fn looks_like_junk(raw: &str) -> bool {
    let letters = raw.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2 {
        return true;
    }
    let punct = raw
        .chars()
        .filter(|c| !c.is_alphanumeric() && !c.is_whitespace())
        .count();
    punct >= 3 && punct * 2 >= letters
}

fn take_rank(chars: &[char]) -> (Option<Rank>, Vec<char>) {
    let text: String = chars.iter().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    let mut rank = None;
    let mut drop = Vec::new();
    let mut i = 0;
    while i < lower.len() {
        let open = lower[i];
        let close = match open {
            '[' => Some(']'),
            '(' => Some(')'),
            '|' => Some('|'),
            _ => None,
        };
        if let Some(want) = close {
            // Prefer a matching closer; also accept the sibling bracket OCR swaps.
            let end = lower
                .iter()
                .enumerate()
                .skip(i + 1)
                .find(|(_, c)| **c == want || matches!(**c, ']' | ')'))
                .map(|(idx, _)| idx);
            if let Some(end) = end {
                let inner: String = lower[i + 1..end].iter().collect();
                if let Some(found) = Rank::from_word(inner.trim()).or_else(|| Rank::from_garbled(inner.trim())) {
                    rank = Some(found);
                    drop.push((i, end));
                    i = end + 1;
                    continue;
                }
            } else {
                // Unclosed «[Мастарј x 100» — take the next word as the rank.
                let start = i + 1;
                let mut end = start;
                while end < lower.len()
                    && !lower[end].is_whitespace()
                    && !is_qty_mark(lower[end])
                    && !matches!(lower[end], ']' | ')' | '(' | '[')
                {
                    end += 1;
                }
                if end > start {
                    let inner_raw: String = lower[start..end].iter().collect();
                    let inner = inner_raw.trim().trim_end_matches(|c: char| c.is_ascii_digit());
                    if let Some(found) =
                        Rank::from_word(inner).or_else(|| Rank::from_garbled(inner))
                    {
                        rank = Some(found);
                        drop.push((i, end - 1));
                        i = end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    let mut kept = Vec::new();
    for (idx, ch) in chars.iter().copied().enumerate() {
        if drop.iter().any(|(a, b)| idx >= *a && idx <= *b) {
            continue;
        }
        kept.push(ch);
    }
    if rank.is_none() {
        let (maybe, rest) = take_trailing_rank(&kept);
        if maybe.is_some() {
            return (maybe, rest);
        }
    }
    (rank, kept)
}

fn take_trailing_rank(chars: &[char]) -> (Option<Rank>, Vec<char>) {
    let text: String = chars.iter().collect();
    let mut parts = text.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 2 {
        return (None, chars.to_vec());
    }
    let last = parts[parts.len() - 1].trim_matches(|c: char| "[]()|,.;:".contains(c));
    // OCR sometimes glues a digit onto the rank («Мзстдр3»).
    let last_stripped = last.trim_end_matches(|c: char| c.is_ascii_digit());
    if let Some(rank) = Rank::from_word(last)
        .or_else(|| Rank::from_garbled(last))
        .or_else(|| Rank::from_word(last_stripped))
        .or_else(|| Rank::from_garbled(last_stripped))
    {
        parts.pop();
        let rebuilt: Vec<char> = parts.join(" ").chars().collect();
        return (Some(rank), rebuilt);
    }
    (None, chars.to_vec())
}

fn take_qty(chars: &[char]) -> (u32, Vec<char>) {
    if let Some(hit) = qty_at_end(chars) {
        return hit;
    }
    // OCR sometimes leaves junk after the quantity («… x 100 Г-ЛП»).
    if let Some(hit) = qty_last_mark(chars) {
        return hit;
    }
    (1, chars.to_vec())
}

fn qty_at_end(chars: &[char]) -> Option<(u32, Vec<char>)> {
    let mut end = chars.len();
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    let mut start_digits = end;
    while start_digits > 0 && chars[start_digits - 1].is_ascii_digit() {
        start_digits -= 1;
    }
    if start_digits == end || start_digits == 0 {
        return None;
    }
    let mut marker = start_digits;
    while marker > 0 && chars[marker - 1].is_whitespace() {
        marker -= 1;
    }
    if marker == 0 || !is_qty_mark(chars[marker - 1]) {
        return None;
    }
    Some(cut_qty(chars, marker - 1, start_digits, end))
}

fn qty_last_mark(chars: &[char]) -> Option<(u32, Vec<char>)> {
    let mut i = chars.len();
    while i > 0 {
        i -= 1;
        if !is_qty_mark(chars[i]) {
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let start_digits = j;
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
        if j == start_digits {
            continue;
        }
        // Prefer a mark that sits in the second half of the line — the quantity
        // lives after the name, not inside a word like «Экзоскелет».
        if i < chars.len() / 3 {
            continue;
        }
        return Some(cut_qty(chars, i, start_digits, j));
    }
    None
}

fn is_qty_mark(c: char) -> bool {
    matches!(c, 'x' | 'X' | 'х' | 'Х' | '×' | '*' | '✕')
}

fn cut_qty(chars: &[char], mark: usize, start_digits: usize, end_digits: usize) -> (u32, Vec<char>) {
    let qty: u32 = chars[start_digits..end_digits]
        .iter()
        .collect::<String>()
        .parse()
        .unwrap_or(1)
        .clamp(1, 1_000_000);
    let mut cut = mark;
    while cut > 0 && chars[cut - 1].is_whitespace() {
        cut -= 1;
    }
    (qty, chars[..cut].to_vec())
}

fn take_upgrade(chars: &[char]) -> (Option<u8>, Vec<char>) {
    let text: String = chars.iter().collect();
    let trimmed = text.trim_end();
    let bytes = trimmed.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == bytes.len() || i == 0 || bytes[i - 1] != b'+' {
        return (None, chars.to_vec());
    }
    let level: u8 = trimmed[i..].parse().unwrap_or(255);
    if level > 15 {
        return (None, chars.to_vec());
    }
    let mut cut = i - 1;
    while cut > 0 && trimmed.as_bytes()[cut - 1].is_ascii_whitespace() {
        cut -= 1;
    }
    (Some(level), trimmed[..cut].chars().collect())
}

fn cleanup_name(chars: &[char]) -> String {
    let mut s: String = chars.iter().collect();
    s = s.trim().trim_matches(|c: char| "[]()|,.;:".contains(c)).trim().to_string();
    let mut out = String::new();
    let mut space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(ch);
        }
    }
    out
}

/// WinOCR often leaves «х Е» / «х ЕБ» / bare «х» after the real quantity is cut off.
fn strip_orphan_qty_tail(chars: &[char]) -> Vec<char> {
    let mut text: String = chars.iter().collect();
    loop {
        let mut parts: Vec<&str> = text.split_whitespace().collect();
        if parts.is_empty() {
            break;
        }
        let last = parts[parts.len() - 1];
        let last_chars: Vec<char> = last.chars().collect();
        let mark_only = last_chars.len() == 1 && is_qty_mark(last_chars[0]);
        let lone_letter = last_chars.len() == 1 && last_chars[0].is_alphabetic();
        let short_junk = last_chars.len() <= 4
            && Rank::from_word(last).is_none()
            && Rank::from_garbled(last).is_none()
            && (last_chars.iter().all(|c| c.is_ascii_digit())
                || !last_chars
                    .iter()
                    .any(|c| c.is_alphabetic() && !matches!(c, 'x' | 'X' | 'х' | 'Х')));
        if mark_only || lone_letter || short_junk {
            parts.pop();
            text = parts.join(" ");
            continue;
        }
        if parts.len() >= 2 {
            let prev = parts[parts.len() - 2];
            let prev_chars: Vec<char> = prev.chars().collect();
            if prev_chars.len() == 1 && is_qty_mark(prev_chars[0]) && last_chars.len() <= 4 {
                parts.pop();
                parts.pop();
                text = parts.join(" ");
                continue;
            }
        }
        break;
    }
    text.chars().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbled_rank_in_brackets_is_master() {
        let line = parse_line("Небор компьонтов брони [Мэстдр] x 6");
        assert_eq!(line.rank, Some(Rank::Master));
        assert_eq!(line.qty, 6);
        assert_eq!(normalize(&line.name), "небор компьонтов брони");
    }

    #[test]
    fn unclosed_and_swapped_rank_brackets() {
        let line = parse_line("Набор КОМПОНЕНТОВ брони [Мастарј x 100");
        assert_eq!(line.rank, Some(Rank::Master));
        assert_eq!(line.qty, 100);
        assert!(line.skip.is_none());

        let line = parse_line("Компонент оружия [Маствр) х Е x 8");
        assert_eq!(line.rank, Some(Rank::Master));
        assert_eq!(line.qty, 8);

        let line = parse_line("Набор компонвнтов оружия [Мзстдрј");
        assert_eq!(line.rank, Some(Rank::Master));
        assert!(line.skip.is_none());
    }

    #[test]
    fn attach_rebuild_drops_lone_letter() {
        let line = parse_line("Янтарная полынь г x 2");
        let mut out = line.name.clone();
        if let Some(rank) = line.rank {
            out.push_str(" (");
            out.push_str(rank.label());
            out.push(')');
        }
        out.push_str(&format!(" x {}", 2));
        assert_eq!(out, "Янтарная полынь x 2", "{out}");
    }

    #[test]
    fn strips_lone_letter_before_qty() {
        let line = parse_line("Янтарная полынь г x 2");
        assert_eq!(line.name, "Янтарная полынь");
        assert_eq!(line.qty, 2);
    }

    #[test]
        fn rejects_punctuation_soup() {
        assert!(looks_like_junk("птд,--шл-г: гав.а.з к-"));
        assert!(!looks_like_junk("Янтарная полынь x 2"));
    }

    #[test]
    fn parses_rank_and_quantity() {
        let line = parse_line("Канистра с бензином [Мастер] × 5");
        assert!(line.skip.is_none());
        assert_eq!(line.name, "Канистра с бензином");
        assert_eq!(line.qty, 5);
        assert_eq!(line.rank, Some(Rank::Master));
    }

    #[test]
    fn parses_latin_x_and_cyrillic_ha() {
        assert_eq!(parse_line("Крышка x3").qty, 3);
        assert_eq!(parse_line("Крышка х12").qty, 12);
        assert_eq!(parse_line("Набор [Ветеран] * 100").qty, 100);
        assert_eq!(parse_line("Набор [Ветеран] * 100").rank, Some(Rank::Veteran));
    }

    #[test]
    fn skips_weight_and_buttons() {
        assert!(parse_line("Вы отдаете 60.07 кг").skip.is_some());
        assert!(parse_line("Вы получите 12 кг").skip.is_some());
        assert!(parse_line("Продолжить сделку").skip.is_some());
        assert!(parse_line("60.07 кг").skip.is_some());
        assert!(parse_line("Группировать предметы").skip.is_some());
        assert!(parse_line("Вы лплучите [21 E кг]").skip.is_some());
        assert!(parse_line("319 865 рублей").skip.is_some());
        assert!(parse_line("3 499 920 рублей").skip.is_some());
        assert_eq!(parse_line("Протоартефакт x 26").qty, 26);
        assert_eq!(parse_line("Янтарная полынь x 2").qty, 2);
        assert_eq!(parse_line("Набор компонентов брони (Мастер) x 100").qty, 100);
        assert_eq!(parse_line("Набор компонентов брони (Мастер) x 106").rank, Some(Rank::Master));
    }

    #[test]
    fn keeps_a_bare_item_name() {
        let line = parse_line("Кизель");
        assert!(line.skip.is_none());
        assert_eq!(line.name, "Кизель");
        assert_eq!(line.qty, 1);
    }

    #[test]
    fn reads_upgrade_separately_from_quantity() {
        let line = parse_line("«Гадюка» +5 x 1");
        assert_eq!(line.upgrade, Some(5));
        assert_eq!(line.qty, 1);
        assert_eq!(normalize(&line.name), "гадюка");
    }

    #[test]
    fn trade_title_words() {
        assert!(looks_like_trade("Обмен между игроками"));
        assert!(looks_like_trade("Предложить"));
        assert!(!looks_like_trade("Канистра с бензином"));
    }
}
