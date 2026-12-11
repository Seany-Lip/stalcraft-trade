use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::geom::RelRect;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub region: String,
    pub client_id: String,
    pub client_secret: String,
    /// Kept for old config.json only — scanning is manual (Ctrl+Shift+E).
    #[serde(default)]
    pub auto_scan: bool,
    pub auto_lines: bool,
    pub top_is_yours: bool,
    /// Preferred display for capture/overlay: `-1` = auto (follow game window),
    /// `0` = first monitor, `1` = second, …
    #[serde(default = "default_monitor")]
    pub monitor: i32,
    /// Seller commission on a successful auction sale, in percent. The game takes 5.
    #[serde(default = "default_auction_fee")]
    pub auction_fee: f64,
    /// Extra percent kept after the auction fee, before paying the other player.
    #[serde(default)]
    pub own_fee: f64,
    pub band_frac: f32,
    pub overrides: BTreeMap<String, i64>,
    pub aliases: BTreeMap<String, String>,
    pub manual_top: Option<RelRect>,
    pub manual_bottom: Option<RelRect>,
    pub anchor: Option<(i32, i32)>,
    pub user_placed: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            region: "ru".into(),
            client_id: String::new(),
            client_secret: String::new(),
            auto_scan: false,
            auto_lines: true,
            top_is_yours: true,
            monitor: -1,
            auction_fee: 5.0,
            own_fee: 0.0,
            band_frac: 0.38,
            overrides: BTreeMap::new(),
            aliases: BTreeMap::new(),
            manual_top: None,
            manual_bottom: None,
            anchor: None,
            user_placed: false,
        }
    }
}

fn default_monitor() -> i32 {
    -1
}

impl Config {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, body).map_err(|e| e.to_string())
    }

    pub fn region_key(&self) -> String {
        match self.region.to_ascii_lowercase().as_str() {
            "eu" | "na" | "sea" | "nea" | "ru" => self.region.to_ascii_lowercase(),
            _ => "ru".into(),
        }
    }

    pub fn cycle_region(&mut self) {
        self.region = match self.region_key().as_str() {
            "ru" => "eu",
            "eu" => "na",
            "na" => "sea",
            "sea" => "nea",
            _ => "ru",
        }
        .into();
    }

    /// Cycle `-1 (авто) → 0 → 1 → … → last → авто`.
    pub fn cycle_monitor(&mut self, count: usize) {
        let n = count.max(1) as i32;
        if self.monitor < 0 {
            self.monitor = 0;
        } else if self.monitor + 1 >= n {
            self.monitor = -1;
        } else {
            self.monitor += 1;
        }
    }

    pub fn monitor_label(&self, count: usize) -> String {
        if self.monitor < 0 {
            "Монитор: авто".into()
        } else {
            let n = count.max(1);
            let idx = (self.monitor as usize).min(n - 1) + 1;
            format!("Монитор {idx}/{n}")
        }
    }

    pub fn api_ready(&self) -> bool {
        !self.client_id.trim().is_empty() && !self.client_secret.trim().is_empty()
    }

    pub fn cut(&self) -> crate::money::Cut {
        crate::money::Cut::new(self.auction_fee, self.own_fee)
    }
}

fn default_auction_fee() -> f64 {
    5.0
}

pub fn app_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("STALCRAFT_TRADE_HOME") {
        return PathBuf::from(dir);
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("StalcraftTrade");
    }
    PathBuf::from(".").join("StalcraftTrade")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_cycles_and_rejects_junk() {
        let mut cfg = Config::default();
        assert_eq!(cfg.region_key(), "ru");
        cfg.cycle_region();
        assert_eq!(cfg.region_key(), "eu");
        cfg.region = "nope".into();
        assert_eq!(cfg.region_key(), "ru");
    }

    #[test]
    fn monitor_cycles_auto_then_indices() {
        let mut cfg = Config::default();
        assert_eq!(cfg.monitor, -1);
        cfg.cycle_monitor(2);
        assert_eq!(cfg.monitor, 0);
        cfg.cycle_monitor(2);
        assert_eq!(cfg.monitor, 1);
        cfg.cycle_monitor(2);
        assert_eq!(cfg.monitor, -1);
        assert!(cfg.monitor_label(2).contains("авто"));
    }

    #[test]
    fn old_config_keeps_its_prices_and_gains_the_auction_fee() {
        let cfg: Config = serde_json::from_str(r#"{"region":"eu","overrides":{"abc":1500}}"#).unwrap();
        assert_eq!(cfg.region, "eu");
        assert_eq!(cfg.overrides.get("abc"), Some(&1500));
        assert_eq!(cfg.auction_fee, 5.0);
        assert_eq!(cfg.own_fee, 0.0);
        assert_eq!(cfg.cut().payout(100_000), 95_000);
    }
}
