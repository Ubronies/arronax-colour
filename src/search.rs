//! Поиск референсов по палитре через открытый API Openverse (без ключей и логинов).
//! Pinterest API без OAuth-токена недоступен, а веб-поиск запрещён robots.txt/ToS,
//! поэтому в приложении используются только легальные открытые источники.

use crate::color::Rgb;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

const OPENVERSE_SEARCH: &str = "https://api.openverse.org/v1/images/";
const USER_AGENT: &str = "ArronaxColour/0.12 (desktop palette reference search; https://github.com/Ubronies/arronax-colour)";
const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub author: String,
    pub license: String,
    pub license_url: String,
    pub source: String,
    pub landing_url: String,
    pub image_url: String,
    pub thumbnail_url: String,
    pub attribution: String,
    pub score: u8,
    pub palette: Vec<Rgb>,
}

#[derive(Deserialize)]
struct OpenverseResponse {
    #[serde(default)]
    result_count: Option<u64>,
    #[serde(default)]
    results: Vec<OpenverseItem>,
}

#[derive(Deserialize)]
struct OpenverseItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    creator: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    license_version: Option<String>,
    #[serde(default)]
    license_url: Option<String>,
    #[serde(default)]
    foreign_landing_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    attribution: Option<String>,
}

fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(false)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Короткое английское название оттенка для текстового запроса Openverse.
pub fn color_word(c: Rgb) -> &'static str {
    let (h, s, l) = c.to_hsl();
    if l < 0.10 {
        return "black";
    }
    if l > 0.92 && s < 0.15 {
        return "white";
    }
    if s < 0.12 {
        return if l > 0.55 { "white" } else { "gray" };
    }
    if l < 0.28 && s < 0.70 {
        return "brown";
    }
    match h {
        h if h < 15.0 || h >= 345.0 => {
            if l > 0.72 && s < 0.55 {
                "pink"
            } else {
                "red"
            }
        }
        h if h < 45.0 => "orange",
        h if h < 70.0 => "yellow",
        h if h < 160.0 => "green",
        h if h < 200.0 => "turquoise",
        h if h < 260.0 => "blue",
        h if h < 305.0 => "purple",
        _ => "pink",
    }
}

/// До трёх разных цветовых слов из палитры + пользовательские ключевые слова.
pub fn build_query(colors: &[Rgb], keywords: &str) -> String {
    let mut words: Vec<&str> = Vec::new();
    for &c in colors {
        let w = color_word(c);
        if !words.contains(&w) {
            words.push(w);
        }
        if words.len() == 3 {
            break;
        }
    }
    let kw = keywords.trim();
    if !kw.is_empty() {
        words.push(kw);
    }
    words.join(" ")
}

fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn search_url(colors: &[Rgb], keywords: &str, page_size: usize) -> String {
    format!(
        "{OPENVERSE_SEARCH}?q={}&page_size={}&mature=false&license_type=commercial,modification",
        encode_query(&build_query(colors, keywords)),
        page_size.clamp(1, 20)
    )
}

fn license_label(license: &str, version: &str) -> String {
    match license {
        "cc0" => "CC0".to_string(),
        "pdm" => "Public Domain Mark".to_string(),
        "by" => format!("CC BY {version}").trim().to_string(),
        "by-sa" => format!("CC BY-SA {version}").trim().to_string(),
        other => other.to_uppercase(),
    }
}

fn clean_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Обрезает слишком длинные подписи (например, Flickr-заголовки с хештегами).
fn shorten(s: &str, max_chars: usize) -> String {
    let clean = clean_text(s);
    if clean.chars().count() <= max_chars {
        return clean;
    }
    let cut: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

fn is_http_url(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://")
}

/// Разбирает ответ Openverse, оставляя только свободные лицензии, разрешающие
/// коммерческое использование и переработку (CC0, PDM, CC BY, CC BY-SA).
pub fn parse_openverse(body: &str) -> Result<(Vec<SearchHit>, u64)> {
    let r: OpenverseResponse =
        serde_json::from_str(body).context("Не удалось разобрать ответ Openverse")?;
    let mut hits = Vec::new();
    for item in r.results {
        let license = item.license.unwrap_or_default().to_ascii_lowercase();
        if !matches!(license.as_str(), "cc0" | "pdm" | "by" | "by-sa") {
            continue;
        }
        let (Some(thumb), Some(url), Some(landing)) = (
            item.thumbnail.filter(|u| is_http_url(u)),
            item.url.filter(|u| is_http_url(u)),
            item.foreign_landing_url.filter(|u| is_http_url(u)),
        ) else {
            continue;
        };
        let title = item
            .title
            .map(|t| shorten(&t, 64))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Без названия".to_string());
        let author = item
            .creator
            .map(|t| clean_text(&t))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Неизвестный автор".to_string());
        let version = item.license_version.unwrap_or_default();
        let license_text = license_label(&license, &version);
        let source = item
            .source
            .or(item.provider)
            .map(|s| clean_text(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Openverse".to_string());
        let attribution = item.attribution.unwrap_or_else(|| {
            format!("«{title}» — {author}, {license_text}, источник: {landing}")
        });
        hits.push(SearchHit {
            id: item.id,
            title,
            author,
            license: license_text,
            license_url: item.license_url.unwrap_or_default(),
            source,
            landing_url: landing,
            image_url: url,
            thumbnail_url: thumb,
            attribution: clean_text(&attribution),
            score: 0,
            palette: Vec::new(),
        });
    }
    Ok((hits, r.result_count.unwrap_or(0)))
}

pub fn fetch_openverse(colors: &[Rgb], keywords: &str) -> Result<(Vec<SearchHit>, u64)> {
    let url = search_url(colors, keywords, 12);
    let r = agent(25)
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| {
            anyhow::anyhow!("нет связи с Openverse. Проверьте подключение к интернету.")
        })?;
    let status = r.status().as_u16();
    if status == 429 {
        bail!("Openverse временно ограничил частоту запросов. Попробуйте через минуту.");
    }
    if status != 200 {
        bail!("Openverse вернул ошибку {status}");
    }
    let mut body = String::new();
    r.into_body()
        .into_reader()
        .take(MAX_RESPONSE)
        .read_to_string(&mut body)
        .context("Не удалось прочитать ответ Openverse")?;
    parse_openverse(&body)
}

/// Скачивает байты по http(s)-ссылке с ограничением размера.
pub fn download_bytes(url: &str, max_bytes: u64, timeout_secs: u64) -> Result<Vec<u8>> {
    if !is_http_url(url) {
        bail!("Недопустимая ссылка");
    }
    let r = agent(timeout_secs)
        .get(url)
        .header("Accept", "image/*,*/*;q=0.8")
        .call()
        .map_err(|_| anyhow::anyhow!("Не удалось скачать изображение (нет связи)"))?;
    let status = r.status().as_u16();
    if status != 200 {
        bail!("Сервер изображения вернул ошибку {status}");
    }
    let mut data = Vec::new();
    r.into_body()
        .into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut data)
        .context("Загрузка изображения прервалась")?;
    if data.is_empty() || data.len() as u64 > max_bytes {
        bail!("Недопустимый размер изображения");
    }
    Ok(data)
}

/// Скачивает и декодирует превью для карточки результата.
pub fn download_thumbnail(url: &str) -> Result<image::DynamicImage> {
    let data = download_bytes(url, 8 * 1024 * 1024, 15)?;
    image::load_from_memory(&data).context("Не удалось распознать превью")
}

fn lab(c: Rgb) -> [f32; 3] {
    c.oklab()
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Симметричное расстояние между палитрами в OKLab: среднее ближайших расстояний
/// от каждого цвета целевой палитры к палитре изображения и наоборот.
pub fn palette_distance(target: &[Rgb], candidate: &[Rgb]) -> f32 {
    if target.is_empty() || candidate.is_empty() {
        return 1.0;
    }
    let t: Vec<[f32; 3]> = target.iter().map(|&c| lab(c)).collect();
    let c: Vec<[f32; 3]> = candidate.iter().map(|&x| lab(x)).collect();
    let nearest = |from: &[[f32; 3]], to: &[[f32; 3]]| -> f32 {
        from.iter()
            .map(|&p| to.iter().map(|&q| dist(p, q)).fold(f32::INFINITY, f32::min))
            .sum::<f32>()
            / from.len() as f32
    };
    (nearest(&t, &c) + nearest(&c, &t)) / 2.0
}

/// Оценка совпадения палитры изображения с целевой, 1..100.
pub fn score_match(target: &[Rgb], candidate: &[Rgb]) -> u8 {
    if target.is_empty() || candidate.is_empty() {
        return 1;
    }
    let d = palette_distance(target, candidate);
    let score = (100.0 * (-d * 4.0).exp()).round();
    score.clamp(1.0, 100.0) as u8
}

/// URL поиска Pinterest для открытия в браузере (без скрапинга и API-ключей).
pub fn pinterest_search_url(colors: &[Rgb], keywords: &str) -> String {
    format!(
        "https://www.pinterest.com/search/pins/?q={}",
        encode_query(&build_query(colors, keywords))
    )
}

// ---------------------------------------------------------------------------
// Pinterest API v5 (только официальный API с OAuth-токеном владельца).
// Токен хранится локально в %APPDATA%\ArronaxColour\pinterest-token.txt и не попадает в git/логи.
// ---------------------------------------------------------------------------

pub fn pinterest_token_path() -> PathBuf {
    let base = std::env::var_os("ARRONAX_APPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("ArronaxColour");
    base.join("pinterest-token.txt")
}

pub fn load_pinterest_token() -> Option<String> {
    std::fs::read_to_string(pinterest_token_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn save_pinterest_token(token: &str) -> Result<()> {
    let token = token.trim();
    ensure!(!token.is_empty(), "Токен Pinterest пуст");
    ensure!(
        !token.chars().any(char::is_whitespace),
        "Токен Pinterest не должен содержать пробелы"
    );
    let path = pinterest_token_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("Не удалось создать папку настроек")?;
    }
    std::fs::write(&path, token).context("Не удалось сохранить токен Pinterest")?;
    Ok(())
}

pub fn clear_pinterest_token() {
    let _ = std::fs::remove_file(pinterest_token_path());
}

#[derive(Deserialize)]
struct PinterestResponse {
    #[serde(default)]
    items: Vec<PinItem>,
}

#[derive(Deserialize)]
struct PinItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    media: Option<PinMedia>,
}

#[derive(Deserialize)]
struct PinMedia {
    #[serde(default)]
    images: std::collections::HashMap<String, PinImage>,
}

#[derive(Deserialize)]
struct PinImage {
    #[serde(default)]
    url: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
}

/// Разбирает ответ `GET /v5/search/pins`: берёт изображение-оригинал и превью ~600 px,
/// ссылкой на источник считает страницу пина Pinterest.
pub fn parse_pinterest(body: &str) -> Result<(Vec<SearchHit>, u64)> {
    let r: PinterestResponse =
        serde_json::from_str(body).context("Не удалось разобрать ответ Pinterest")?;
    let mut hits = Vec::new();
    for item in r.items {
        let Some(media) = item.media else { continue };
        let mut images: Vec<(&String, &PinImage)> = media
            .images
            .iter()
            .filter(|(_, img)| is_http_url(&img.url))
            .collect();
        if images.is_empty() {
            continue;
        }
        images.sort_by_key(|(k, img)| {
            let area = img.width as u64 * img.height as u64;
            // «originals» обычно самый большой; при равной площади предпочитаем его.
            (area, k.as_str() == "originals")
        });
        let original = images.last().map(|(_, img)| *img).unwrap();
        let thumb = images
            .iter()
            .map(|(_, img)| *img)
            .filter(|img| img.width >= 200 || img.width == 0)
            .min_by_key(|img| (img.width as i64 - 600).abs())
            .unwrap_or(original);
        let id = item.id.trim().to_string();
        if id.is_empty() {
            continue;
        }
        let title = item
            .title
            .filter(|t| !t.trim().is_empty())
            .or_else(|| item.description.filter(|t| !t.trim().is_empty()))
            .map(|t| shorten(&t, 64))
            .unwrap_or_else(|| format!("Pinterest Pin {id}"));
        let landing = format!("https://www.pinterest.com/pin/{id}/");
        hits.push(SearchHit {
            id: id.clone(),
            title,
            author: "Автор Pinterest".to_string(),
            license: "Pinterest API".to_string(),
            license_url: String::new(),
            source: "Pinterest".to_string(),
            landing_url: landing.clone(),
            image_url: original.url.clone(),
            thumbnail_url: thumb.url.clone(),
            attribution: format!("Pinterest Pin {id}: {landing}"),
            score: 0,
            palette: Vec::new(),
        });
    }
    let count = hits.len() as u64;
    Ok((hits, count))
}

/// Официальный поиск Pinterest по ключевым словам/цветам палитры.
/// Требует OAuth-токен с правом `pins:read`; без токена вернёт понятную ошибку.
pub fn fetch_pinterest(
    token: &str,
    colors: &[Rgb],
    keywords: &str,
) -> Result<(Vec<SearchHit>, u64)> {
    let token = token.trim();
    if token.is_empty() {
        bail!("Не задан токен Pinterest API");
    }
    let url = format!(
        "https://api.pinterest.com/v5/search/pins?query={}&page_size=12",
        encode_query(&build_query(colors, keywords))
    );
    let r = agent(25)
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .call()
        .map_err(|_| anyhow::anyhow!("нет связи с API Pinterest. Проверьте интернет."))?;
    let status = r.status().as_u16();
    if status == 401 || status == 403 {
        bail!(
            "Pinterest отклонил токен (ошибка {status}). Проверьте токен и право pins:read в приложении Pinterest."
        );
    }
    if status == 429 {
        bail!("Pinterest временно ограничил частоту запросов. Попробуйте позже.");
    }
    if status != 200 {
        bail!("Pinterest API вернул ошибку {status}");
    }
    let mut body = String::new();
    r.into_body()
        .into_reader()
        .take(MAX_RESPONSE)
        .read_to_string(&mut body)
        .context("Не удалось прочитать ответ Pinterest")?;
    parse_pinterest(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_colors() -> Vec<Rgb> {
        vec![
            Rgb::new(230, 40, 40),
            Rgb::new(40, 200, 60),
            Rgb::new(40, 70, 230),
        ]
    }

    #[test]
    fn names_palette_colors_and_builds_query() {
        let cs = sample_colors();
        assert_eq!(color_word(cs[0]), "red");
        assert_eq!(color_word(cs[1]), "green");
        assert_eq!(color_word(cs[2]), "blue");
        let q = build_query(&cs, "лес туман");
        assert_eq!(q, "red green blue лес туман");
        let url = search_url(&cs, "лес", 12);
        assert!(url.contains("q=red+green+blue+%D0%BB%D0%B5%D1%81"));
        assert!(url.contains("license_type=commercial,modification"));
        let pin = pinterest_search_url(&cs, "");
        assert!(pin.starts_with("https://www.pinterest.com/search/pins/?q=red+green+blue"));
    }

    #[test]
    fn parses_openverse_and_filters_licenses() {
        let body = r#"{
            "result_count": 5,
            "results": [
                {"id":"1","title":"Red &amp; Blue  Forest","creator":"Ann","license":"by","license_version":"4.0","license_url":"https://creativecommons.org/licenses/by/4.0/","foreign_landing_url":"https://example.org/p/1","url":"https://cdn.example.org/1.jpg","thumbnail":"https://api.openverse.org/v1/images/1/thumb/","source":"flickr"},
                {"id":"2","title":"No commercial","creator":"Bob","license":"by-nc","license_version":"4.0","foreign_landing_url":"https://example.org/p/2","url":"https://cdn.example.org/2.jpg","thumbnail":"https://api.openverse.org/v1/images/2/thumb/"},
                {"id":"3","title":"Public domain","creator":"","license":"cc0","foreign_landing_url":"https://example.org/p/3","url":"https://cdn.example.org/3.jpg","thumbnail":"https://api.openverse.org/v1/images/3/thumb/"},
                {"id":"4","title":"No thumb","license":"by","foreign_landing_url":"https://example.org/p/4","url":"https://cdn.example.org/4.jpg"},
                {"id":"5","title":"Share alike","creator":"Cid","license":"by-sa","license_version":"3.0","foreign_landing_url":"https://example.org/p/5","url":"https://cdn.example.org/5.jpg","thumbnail":"https://api.openverse.org/v1/images/5/thumb/"}
            ]
        }"#;
        let (hits, total) = parse_openverse(body).unwrap();
        assert_eq!(total, 5);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].title, "Red &amp; Blue Forest");
        assert_eq!(hits[0].author, "Ann");
        assert_eq!(hits[0].license, "CC BY 4.0");
        assert_eq!(hits[0].source, "flickr");
        assert_eq!(hits[1].license, "CC0");
        assert_eq!(hits[1].author, "Неизвестный автор");
        assert!(hits[1].attribution.contains("CC0"));
        assert_eq!(hits[2].license, "CC BY-SA 3.0");
        let long = shorten(&"#sunset #sunrise ".repeat(20), 64);
        assert!(long.chars().count() <= 64);
        assert!(long.ends_with('…'));
        assert_eq!(shorten("Короткий заголовок", 64), "Короткий заголовок");
    }

    #[test]
    fn parses_pinterest_pins_and_picks_images() {
        let body = r#"{
            "items": [
                {
                    "id": "123456789",
                    "title": "Sunset palette #sunset",
                    "description": "warm sky",
                    "media": {
                        "images": {
                            "150x150": {"url":"https://i.pinimg.com/150.jpg","width":150,"height":150},
                            "600x": {"url":"https://i.pinimg.com/600.jpg","width":600,"height":400},
                            "originals": {"url":"https://i.pinimg.com/orig.jpg","width":1200,"height":800}
                        }
                    }
                },
                {"id": "no-media", "title": "skip me"},
                {"id": "video", "title": "skip video", "media": {"images": {}}}
            ]
        }"#;
        let (hits, count) = parse_pinterest(body).unwrap();
        assert_eq!(count, 1);
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.title, "Sunset palette #sunset");
        assert_eq!(hit.image_url, "https://i.pinimg.com/orig.jpg");
        assert_eq!(hit.thumbnail_url, "https://i.pinimg.com/600.jpg");
        assert_eq!(hit.landing_url, "https://www.pinterest.com/pin/123456789/");
        assert_eq!(hit.source, "Pinterest");
        assert_eq!(hit.license, "Pinterest API");
    }

    #[test]
    fn palette_distance_and_score_reflect_similarity() {
        let target = sample_colors();
        assert_eq!(score_match(&target, &target), 100);
        let close = vec![
            Rgb::new(235, 45, 45),
            Rgb::new(40, 195, 65),
            Rgb::new(45, 75, 225),
        ];
        let far = vec![
            Rgb::new(10, 10, 10),
            Rgb::new(245, 245, 245),
            Rgb::new(120, 120, 120),
        ];
        let s_close = score_match(&target, &close);
        let s_far = score_match(&target, &far);
        assert!(s_close >= 90, "close score {s_close}");
        assert!(s_far < 50, "far score {s_far}");
        assert!(s_close > s_far);
        assert_eq!(score_match(&target, &[]), 1);
        assert!(palette_distance(&target, &target) < 1e-6);
    }
}
