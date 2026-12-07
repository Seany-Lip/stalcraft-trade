#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LotQuote {
    pub buyout: i64,
    pub amount: i64,
}

/// Cheapest unit price among lots that actually have a buyout.
/// A zero buyout is an auction without a buy-now price and is ignored.
pub fn cheapest_unit(lots: &[LotQuote]) -> Option<i64> {
    lots.iter()
        .filter(|lot| lot.buyout > 0 && lot.amount > 0)
        .map(|lot| lot.buyout / lot.amount)
        .min()
}

/// Upper median of recent unit prices. A 1-ruble sale is dropped when any
/// other sale exists, because those listings are placeholders, not a market.
pub fn median_unit(sales: &[(i64, i64)]) -> Option<i64> {
    let units: Vec<i64> = sales
        .iter()
        .filter(|(price, amount)| *price > 0 && *amount > 0)
        .map(|(price, amount)| price / amount)
        .filter(|unit| *unit > 0)
        .collect();
    if units.is_empty() {
        return None;
    }
    let mut priced: Vec<i64> = units.iter().copied().filter(|unit| *unit > 1).collect();
    if priced.is_empty() {
        priced = units;
    }
    priced.sort_unstable();
    Some(priced[priced.len() / 2])
}

pub fn format_num(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    let mut out: String = out.chars().rev().collect();
    if negative {
        out.insert(0, '−');
    }
    out
}

pub fn format_rub(value: i64) -> String {
    format!("{} руб.", format_num(value))
}

/// How a pile of items turns into money you can actually hand over.
/// Auction commission comes off the sale first. Your own cut comes off what remains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub auction_bps: i64,
    pub own_bps: i64,
}

impl Cut {
    pub fn new(auction_percent: f64, own_percent: f64) -> Self {
        Self {
            auction_bps: percent_bps(auction_percent),
            own_bps: percent_bps(own_percent),
        }
    }

    pub fn active(self) -> bool {
        self.auction_bps > 0 || self.own_bps > 0
    }

    /// What the seller receives if the lot sells at `gross`.
    pub fn payout(self, gross: i64) -> i64 {
        keep_after(gross, self.auction_bps)
    }

    /// What you can pay somebody for items you will resell, after both cuts.
    pub fn offer(self, gross: i64) -> i64 {
        keep_after(self.payout(gross), self.own_bps)
    }
}

/// Hundredths of a percent. 5% is 500, 5.25% is 525. Values outside 0..=100 clamp.
pub fn percent_bps(percent: f64) -> i64 {
    if !percent.is_finite() {
        return 0;
    }
    (percent.clamp(0.0, 100.0) * 100.0).round() as i64
}

pub fn format_percent(percent: f64) -> String {
    let bps = percent_bps(percent);
    let whole = bps / 100;
    let frac = bps % 100;
    if frac == 0 {
        whole.to_string()
    } else if frac % 10 == 0 {
        format!("{whole},{}", frac / 10)
    } else {
        format!("{whole},{frac:02}")
    }
}

/// Empty text is 0. A trailing separator is ignored, so "5," is 5 while the field is still being typed.
pub fn parse_percent(text: &str) -> Option<f64> {
    let trimmed = text.trim().trim_end_matches(['%', ' ']);
    if trimmed.is_empty() {
        return Some(0.0);
    }
    let normalized = trimmed.replace(',', ".");
    let normalized = normalized.trim_end_matches('.');
    if normalized.is_empty() {
        return Some(0.0);
    }
    let value: f64 = normalized.parse().ok()?;
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(percent_bps(value) as f64 / 100.0)
}

fn keep_after(amount: i64, bps: i64) -> i64 {
    if amount <= 0 || bps <= 0 {
        return amount.max(0);
    }
    let bps = bps.min(10_000) as i128;
    let fee = amount as i128 * bps / 10_000;
    (amount as i128 - fee) as i64
}

pub fn parse_lots_json(body: &str) -> Vec<LotQuote> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(lots) = value.get("lots").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    lots.iter()
        .filter_map(|lot| {
            Some(LotQuote {
                buyout: json_i64(lot.get("buyoutPrice")?)?,
                amount: json_i64(lot.get("amount")?).unwrap_or(1),
            })
        })
        .collect()
}

pub fn parse_history_json(body: &str) -> Vec<(i64, i64)> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(prices) = value.get("prices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    prices
        .iter()
        .filter_map(|row| {
            Some((
                json_i64(row.get("price")?)?,
                json_i64(row.get("amount")?).unwrap_or(1),
            ))
        })
        .collect()
}

fn json_i64(value: &serde_json::Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().map(|v| v as i64))
        .or_else(|| value.as_f64().map(|v| v as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cheapest_ignores_zero_buyout_and_divides_stacks() {
        let lots = [
            LotQuote { buyout: 0, amount: 1 },
            LotQuote { buyout: 10_000, amount: 5 },
            LotQuote { buyout: 3_000, amount: 1 },
        ];
        assert_eq!(cheapest_unit(&lots), Some(2_000));
    }

    #[test]
    fn median_skips_a_one_ruble_sale() {
        let sales = [(1, 1), (100, 1), (120, 1), (300, 2), (90, 1)];
        assert_eq!(median_unit(&sales), Some(120));
    }

    #[test]
    fn auction_five_percent_then_own_ten() {
        let cut = Cut::new(5.0, 10.0);
        assert_eq!(cut.payout(100_000), 95_000);
        assert_eq!(cut.offer(100_000), 85_500);
        assert_eq!(cut.payout(45_998), 43_699);
        assert_eq!(Cut::new(0.0, 0.0).offer(100_000), 100_000);
        assert_eq!(Cut::new(100.0, 0.0).payout(100_000), 0);
    }

    #[test]
    fn percent_text_roundtrip() {
        assert_eq!(parse_percent("5"), Some(5.0));
        assert_eq!(parse_percent("5,"), Some(5.0));
        assert_eq!(parse_percent("2,5"), Some(2.5));
        assert_eq!(parse_percent(""), Some(0.0));
        assert_eq!(parse_percent("101"), None);
        assert_eq!(format_percent(5.0), "5");
        assert_eq!(format_percent(2.5), "2,5");
        assert_eq!(format_percent(2.25), "2,25");
    }

    #[test]
    fn formats_groups_of_three() {
        assert_eq!(format_num(1_285_100), "1 285 100");
        assert_eq!(format_rub(-1200), "−1 200 руб.");
        assert_eq!(format_num(0), "0");
    }

    #[test]
    fn parses_auction_payloads() {
        let lots = parse_lots_json(
            r#"{"total":2,"lots":[{"buyoutPrice":5000,"amount":2},{"buyoutPrice":0,"amount":1}]}"#,
        );
        assert_eq!(cheapest_unit(&lots), Some(2500));
        let hist = parse_history_json(r#"{"prices":[{"price":900,"amount":3},{"price":100,"amount":1}]}"#);
        assert_eq!(median_unit(&hist), Some(300));
    }
}
