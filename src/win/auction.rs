use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use stalcraft_trade::config;
use stalcraft_trade::money::{self, cheapest_unit, median_unit};
use stalcraft_trade::trade::Quote;

use super::http;

// Public wiki auction is the only free source without EXBO keys — it throttles
// hard. Keep prices long, space requests, and back off aggressively on 429.
const FRESH_SECS: u64 = 55 * 60;
const KEEP_SECS: u64 = 12 * 60 * 60;
const PUBLIC_GAP: Duration = Duration::from_millis(3_200);
const OFFICIAL_GAP: Duration = Duration::from_millis(400);
const BACKOFF_START: Duration = Duration::from_secs(45);
const BACKOFF_CAP: Duration = Duration::from_secs(240);

pub const LIMITED: &str = "аукцион ограничил запросы";

struct Entry {
    quote: Quote,
    at: u64,
}

pub struct Auction {
    path: PathBuf,
    token: Option<(String, Instant)>,
    cache: HashMap<String, Entry>,
    backoff_until: Instant,
    backoff_step: Duration,
    last_fetch: Option<Instant>,
}

impl Auction {
    pub fn open() -> Self {
        let path = config::app_dir().join("quotes.json");
        let mut auction = Self {
            path,
            token: None,
            cache: HashMap::new(),
            backoff_until: Instant::now(),
            backoff_step: BACKOFF_START,
            last_fetch: None,
        };
        auction.cache = auction.load();
        auction
    }

    pub fn clear(&mut self) {
        self.token = None;
        self.cache = self.load();
    }

    pub fn cooled(&self) -> bool {
        Instant::now() >= self.backoff_until
    }

    pub fn wait_secs(&self) -> u64 {
        self.backoff_until.saturating_duration_since(Instant::now()).as_secs().max(1)
    }

    pub fn is_fresh(&self, region: &str, id: &str) -> bool {
        self.cache.get(&key(region, id)).is_some_and(|entry| fresh(entry.at))
    }

    /// Last good price, including one older than the refresh window.
    pub fn kept(&self, region: &str, id: &str) -> Option<Quote> {
        let entry = self.cache.get(&key(region, id))?;
        if unix_now().saturating_sub(entry.at) > KEEP_SECS {
            return None;
        }
        Some(entry.quote.clone())
    }

    /// One network request. Caller spaces these out and stops on a limit.
    pub fn quote(&mut self, region: &str, id: &str, client_id: &str, secret: &str) -> Quote {
        if !self.cooled() {
            if let Some(quote) = self.kept(region, id) {
                return quote;
            }
            return Quote::Error(format!("{LIMITED}, следующая через {} с", self.wait_secs()));
        }
        let quote = if client_id.trim().is_empty() || secret.trim().is_empty() {
            self.fetch_public(region, id)
        } else {
            match self.fetch(region, id, client_id, secret) {
                quote @ (Quote::Live(_) | Quote::History(_) | Quote::Empty) => quote,
                official if is_limited(&official) => official,
                _ => self.fetch_public(region, id),
            }
        };
        if !is_limited(&quote) {
            self.remember(region, id, &quote);
        } else if let Some(kept) = self.kept(region, id) {
            return kept;
        }
        quote
    }

    fn fetch(&mut self, region: &str, id: &str, client_id: &str, secret: &str) -> Quote {
        self.wait_slot(OFFICIAL_GAP);
        let token = match self.token(client_id, secret) {
            Ok(t) => t,
            Err(e) => return Quote::Error(e),
        };
        let lots_url = format!(
            "https://eapi.stalcraft.net/{}/auction/{}/lots?limit=50&sort=buyout_price&order=asc",
            region,
            http::form_encode(id)
        );
        match authed_get(&lots_url, &token) {
            Ok((200, body)) => {
                let lots = money::parse_lots_json(&body);
                if let Some(unit) = cheapest_unit(&lots) {
                    return Quote::Live(unit);
                }
                self.history(region, id, &token)
            }
            Ok((404, _)) => Quote::Empty,
            Ok((401, _)) => {
                self.token = None;
                Quote::Error("ключ API отклонён".into())
            }
            Ok((429, _)) => self.trip_limit(),
            Ok((status, _)) => Quote::Error(format!("аукцион ответил {status}")),
            Err(e) => Quote::Error(e),
        }
    }

    fn fetch_public(&mut self, region: &str, id: &str) -> Quote {
        let url = format!(
            "https://stalzone.wiki/donttouch/api/available-lots?region={}&id={}",
            http::form_encode(region),
            http::form_encode(id)
        );
        self.wait_slot(PUBLIC_GAP);
        match public_get(&url) {
            Ok((status, text)) if status == 200 || status == 429 => {
                if status == 429 || text.contains("throttled") {
                    return self.trip_limit();
                }
                let lots = money::parse_lots_json(&text);
                if let Some(unit) = cheapest_unit(&lots) {
                    return Quote::Live(unit);
                }
                if text.contains("\"lots\"") {
                    return Quote::Empty;
                }
                Quote::Error("открытый аукцион ответил пусто".into())
            }
            Ok((400, _)) => Quote::Empty,
            Ok((status, _)) => Quote::Error(format!("открытый аукцион {status}")),
            Err(_) => Quote::Error("аукцион недоступен".into()),
        }
    }

    fn history(&mut self, region: &str, id: &str, token: &str) -> Quote {
        let url = format!(
            "https://eapi.stalcraft.net/{}/auction/{}/history?limit=20",
            region,
            http::form_encode(id)
        );
        match authed_get(&url, token) {
            Ok((200, body)) => match median_unit(&money::parse_history_json(&body)) {
                Some(unit) => Quote::History(unit),
                None => Quote::Empty,
            },
            Ok((404, _)) => Quote::Empty,
            Ok((429, _)) => self.trip_limit(),
            Ok((status, _)) => Quote::Error(format!("история аукциона {status}")),
            Err(e) => Quote::Error(e),
        }
    }

    fn token(&mut self, client_id: &str, secret: &str) -> Result<String, String> {
        if let Some((value, until)) = &self.token {
            if Instant::now() < *until {
                return Ok(value.clone());
            }
        }
        let body = format!(
            "grant_type=client_credentials&client_id={}&client_secret={}&scope=",
            http::form_encode(client_id),
            http::form_encode(secret)
        );
        let resp = http::post(
            "https://exbo.net/oauth/token",
            &[("Content-Type", "application/x-www-form-urlencoded"), ("User-Agent", "stalcraft-trade")],
            body.as_bytes(),
        )?;
        if resp.status != 200 {
            return Err(format!("авторизация {}", resp.status));
        }
        let value: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
        let access = value
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "в ответе авторизации нет токена".to_string())?
            .to_string();
        let exp = value.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(300);
        self.token = Some((access.clone(), Instant::now() + Duration::from_secs(exp.saturating_sub(30))));
        Ok(access)
    }
}

impl Auction {
    fn remember(&mut self, region: &str, id: &str, quote: &Quote) {
        let Some((kind, value)) = encode(quote) else {
            return;
        };
        let at = unix_now();
        self.cache.insert(key(region, id), Entry { quote: quote.clone(), at });
        self.backoff_step = BACKOFF_START;
        self.backoff_until = Instant::now();
        self.save_one(&key(region, id), kind, value, at);
    }

    fn trip_limit(&mut self) -> Quote {
        let step = if self.backoff_step < BACKOFF_START { BACKOFF_START } else { self.backoff_step };
        self.backoff_until = Instant::now() + step;
        self.backoff_step = (step * 2).min(BACKOFF_CAP);
        Quote::Error(format!("{LIMITED}, следующая через {} с", step.as_secs()))
    }

    fn wait_slot(&mut self, gap: Duration) {
        if let Some(last) = self.last_fetch {
            let elapsed = last.elapsed();
            if elapsed < gap {
                std::thread::sleep(gap - elapsed);
            }
        }
        self.last_fetch = Some(Instant::now());
    }

    fn load(&self) -> HashMap<String, Entry> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return HashMap::new();
        };
        let Ok(file) = serde_json::from_str::<DiskFile>(&text) else {
            return HashMap::new();
        };
        let now = unix_now();
        file.quotes
            .into_iter()
            .filter_map(|(k, row)| {
                if now.saturating_sub(row.at) > KEEP_SECS {
                    return None;
                }
                let quote = decode(&row.kind, row.value)?;
                Some((k, Entry { quote, at: row.at }))
            })
            .collect()
    }

    fn save_one(&self, key: &str, kind: &str, value: i64, at: u64) {
        let mut file = std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<DiskFile>(&text).ok())
            .unwrap_or_default();
        let now = unix_now();
        file.quotes.retain(|_, row| now.saturating_sub(row.at) <= KEEP_SECS);
        file.quotes.insert(key.to_string(), DiskQuote { kind: kind.to_string(), value, at });
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(body) = serde_json::to_string(&file) {
            let tmp = self.path.with_extension("json.tmp");
            if std::fs::write(&tmp, body).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }
}

pub fn is_limited(quote: &Quote) -> bool {
    matches!(quote, Quote::Error(msg) if msg.starts_with(LIMITED))
}

fn key(region: &str, id: &str) -> String {
    format!("{region}:{id}")
}

fn fresh(at: u64) -> bool {
    unix_now().saturating_sub(at) < FRESH_SECS
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn encode(quote: &Quote) -> Option<(&'static str, i64)> {
    match quote {
        Quote::Live(value) => Some(("live", *value)),
        Quote::History(value) => Some(("history", *value)),
        Quote::Empty => Some(("empty", 0)),
        Quote::Error(_) => None,
    }
}

fn decode(kind: &str, value: i64) -> Option<Quote> {
    match kind {
        "live" => Some(Quote::Live(value)),
        "history" => Some(Quote::History(value)),
        "empty" => Some(Quote::Empty),
        _ => None,
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct DiskFile {
    quotes: HashMap<String, DiskQuote>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct DiskQuote {
    kind: String,
    value: i64,
    at: u64,
}

fn public_get(url: &str) -> Result<(u32, String), String> {
    let response = ureq::get(url)
        .set("User-Agent", "stalcraft-trade")
        .set("X-Internal-Key", "cb2b4565-a129-4e9c-bbd1-88427f79468d")
        .timeout(std::time::Duration::from_secs(20))
        .call();
    match response {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.into_string().map_err(|e| e.to_string())?;
            Ok((status as u32, text))
        }
        Err(ureq::Error::Status(status, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            Ok((status as u32, text))
        }
        Err(err) => Err(err.to_string()),
    }
}

fn authed_get(url: &str, token: &str) -> Result<(u32, String), String> {
    let auth = format!("Bearer {token}");
    let resp = http::get(url, &[("Authorization", &auth), ("User-Agent", "stalcraft-trade")])?;
    std::thread::sleep(std::time::Duration::from_millis(40));
    let text = String::from_utf8_lossy(&resp.body).into_owned();
    Ok((resp.status, text))
}
