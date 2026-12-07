use std::fs;
use std::path::Path;
use std::sync::Arc;

use stalcraft_trade::catalog::Catalog;

use super::http;

const EXTENDED: &str = "https://cdn.stalcraft.wiki/exbo_item_parser/listing.json";
const LISTING: &str = "https://raw.githubusercontent.com/EXBO-Studio/stalcraft-database/main/ru/listing.json";

pub fn update(dir: &Path, progress: &dyn Fn(&str), ready: &dyn Fn(Arc<Catalog>)) -> Result<Arc<Catalog>, String> {
    let cache_path = dir.join("catalog.json");
    let cached = Catalog::load(&cache_path).ok();
    if let Some(cat) = &cached {
        if cat.len() >= 5_000 {
            ready(Arc::new(cat.clone()));
        }
    }

    progress("качаю базу предметов");
    match fetch_extended() {
        Ok(cat) => {
            save_atomic(&cat, &cache_path)?;
            progress(&format!("база предметов: {}", cat.len()));
            return Ok(Arc::new(cat));
        }
        Err(err) => {
            if let Some(cat) = cached.clone().filter(|cat| cat.len() >= 5_000) {
                progress(&format!("полная база не обновилась ({err})"));
                return Ok(Arc::new(cat));
            }
            progress(&format!("полный список не скачался ({err}), беру официальный"));
        }
    }

    match fetch_listing() {
        Ok(cat) => {
            let cat = Arc::new(cat);
            let _ = save_atomic(&cat, &cache_path);
            ready(cat.clone());
            progress(&format!("краткий список: {} предметов", cat.len()));
            Ok(cat)
        }
        Err(err) => {
            if let Some(cat) = cached {
                progress(&format!("база не скачалась ({err}), беру сохранённую"));
                Ok(Arc::new(cat))
            } else {
                Err(err)
            }
        }
    }
}

fn fetch_extended() -> Result<Catalog, String> {
    let resp = http::get(EXTENDED, &[("User-Agent", "stalcraft-trade")])?;
    if resp.status != 200 {
        return Err(format!("список предметов {}", resp.status));
    }
    let mut cat = Catalog::from_listing_json(&resp.body)?;
    if cat.len() < 5_000 || cat.get("jRe3XTrk").is_none() {
        return Err(format!("в списке {} предметов и нет наборов компонентов", cat.len()));
    }
    cat.finish("extended", false);
    Ok(cat)
}

fn fetch_listing() -> Result<Catalog, String> {
    let resp = http::get(LISTING, &[("User-Agent", "stalcraft-trade")])?;
    if resp.status != 200 {
        return Err(format!("listing.json {}", resp.status));
    }
    let mut cat = Catalog::from_listing_json(&resp.body)?;
    cat.finish("listing", true);
    Ok(cat)
}

fn save_atomic(cat: &Catalog, path: &Path) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    cat.save(&tmp)?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}
