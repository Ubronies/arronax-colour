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
const USER_AGENT: &str = "ArronaxColour/0.14 (desktop palette reference search; https://github.com/Ubronies/arronax-colour)";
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
    pub tags: Vec<String>,
    /// Название выбранной темы, оценка соответствия (0..100) и итоговая оценка (палитра + тема).
    pub theme: String,
    pub theme_score: u8,
    pub rank_score: u8,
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
    #[serde(default)]
    tags: Vec<OpenverseTag>,
}

#[derive(Deserialize)]
struct OpenverseTag {
    #[serde(default)]
    name: Option<String>,
}

/// Тематический пресет для поиска референсов окраса персонажа.
/// `query` — короткий английский запрос (Openverse ищет по тегам/описаниям),
/// `terms` — слова, по которым оценивается тематическая релевантность результата,
/// `exclude` — типичные нерелевантные общие сюжеты (закаты, пейзажи и т.п.).
pub struct ThemePreset {
    #[allow(dead_code)]
    pub id: &'static str,
    pub label: &'static str,
    pub query: &'static str,
    pub terms: &'static [&'static str],
    pub exclude: &'static [&'static str],
}

const LANDSCAPE_EXCLUDE: &[&str] = &[
    "sunset",
    "sunrise",
    "landscape",
    "skyscape",
    "cityscape",
    "horizon",
    "beach",
    "mountain",
    "mountains",
    "clouds",
    "sky",
    "building",
    "architecture",
    "street",
    "road",
    "field",
    "forest",
    "lake",
    "river",
    "nature",
];

const CHARACTER_EXCLUDE: &[&str] = &[
    "sunset",
    "sunrise",
    "landscape",
    "skyscape",
    "cityscape",
    "horizon",
    "beach",
    "mountain",
    "mountains",
    "clouds",
    "building",
    "architecture",
    "street",
    "road",
    "car",
    "flower",
    "flowers",
];

pub const THEMES: &[ThemePreset] = &[
    ThemePreset {
        id: "any",
        label: "Все",
        query: "",
        terms: &[],
        exclude: &[],
    },
    ThemePreset {
        id: "animals",
        label: "Животные",
        query: "animal art",
        terms: &[
            "animal",
            "animals",
            "wildlife",
            "creature",
            "fauna",
            "fox",
            "wolf",
            "cat",
            "cats",
            "dog",
            "dogs",
            "bird",
            "birds",
            "deer",
            "bear",
            "rabbit",
            "horse",
            "tiger",
            "lion",
            "pet",
            "pets",
            "feline",
            "canine",
            "mammal",
            "reptile",
            "amphibian",
            "zoo",
            "safari",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "characters",
        label: "Персонажи",
        query: "character design",
        terms: &[
            "character",
            "characters",
            "oc",
            "original",
            "persona",
            "illustration",
            "cartoon",
            "anime",
            "fantasy",
            "comic",
            "drawing",
            "creature",
            "human",
            "portrait",
            "elf",
            "fairy",
            "warrior",
            "hero",
            "villain",
            "person",
            "people",
            "figure",
            "costume",
            "concept",
        ],
        exclude: CHARACTER_EXCLUDE,
    },
    ThemePreset {
        id: "art",
        label: "Арты",
        query: "digital illustration",
        terms: &[
            "art",
            "arts",
            "illustration",
            "illustrations",
            "drawing",
            "painting",
            "sketch",
            "digital",
            "concept",
            "fanart",
            "artist",
            "comic",
            "cartoon",
            "anime",
            "fantasy",
            "creature",
            "character",
            "portrait",
            "watercolor",
            "ink",
        ],
        exclude: CHARACTER_EXCLUDE,
    },
    ThemePreset {
        id: "birds",
        label: "Птицы",
        query: "bird art",
        terms: &[
            "bird", "birds", "avian", "owl", "parrot", "eagle", "feather", "feathers", "wing",
            "wings", "crow", "raven", "sparrow", "penguin", "flamingo", "duck", "hen", "rooster",
            "hawk", "falcon", "peacock", "swan",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "cats",
        label: "Кошки",
        query: "cat art",
        terms: &[
            "cat", "cats", "kitten", "kittens", "feline", "meow", "tabby", "tomcat", "kitty",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "dogs",
        label: "Собаки",
        query: "dog art",
        terms: &[
            "dog",
            "dogs",
            "puppy",
            "puppies",
            "canine",
            "hound",
            "retriever",
            "bulldog",
            "husky",
            "corgi",
            "shepherd",
            "terrier",
            "spaniel",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "dragons",
        label: "Драконы",
        query: "dragon art",
        terms: &[
            "dragon", "dragons", "wyvern", "drake", "wyrm", "serpent", "reptile", "fantasy",
            "creature", "monster",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "furry",
        label: "Фурри",
        query: "furry art",
        terms: &[
            "furry",
            "anthro",
            "anthropomorphic",
            "fursona",
            "kemono",
            "werewolf",
            "creature",
            "character",
            "animal",
            "costume",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "insects",
        label: "Насекомые",
        query: "insect art",
        terms: &[
            "insect",
            "insects",
            "bug",
            "bugs",
            "beetle",
            "butterfly",
            "moth",
            "bee",
            "spider",
            "mantis",
            "ant",
            "dragonfly",
            "wing",
            "wings",
            "caterpillar",
            "ladybug",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "sea",
        label: "Морские",
        query: "sea creature art",
        terms: &[
            "sea",
            "ocean",
            "marine",
            "fish",
            "shark",
            "whale",
            "octopus",
            "squid",
            "jellyfish",
            "coral",
            "turtle",
            "dolphin",
            "seal",
            "crab",
            "aquatic",
            "underwater",
            "mermaid",
            "seahorse",
            "ray",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "nature",
        label: "Природа",
        query: "botanical illustration",
        terms: &[
            "plant",
            "plants",
            "botanical",
            "flower",
            "flowers",
            "leaf",
            "leaves",
            "mushroom",
            "tree",
            "floral",
            "garden",
            "fern",
            "herb",
            "nature",
            "blossom",
            "petal",
            "branch",
        ],
        exclude: &[
            "cityscape",
            "building",
            "architecture",
            "street",
            "car",
            "portrait",
            "people",
            "animal",
            "animals",
            "bird",
            "cat",
            "dog",
        ],
    },
];

pub fn theme_count() -> usize {
    THEMES.len()
}

pub fn theme_by_index(index: usize) -> &'static ThemePreset {
    THEMES.get(index).unwrap_or(&THEMES[0])
}

/// Перевод частых русских слов окраса/тематики в английские термины для Openverse.
fn translate_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "рыжий" | "рыжая" | "рыжее" | "рыжие" | "рыжего" | "рыжей" | "рыжим" | "рыжих" | "рыж" => {
            "ginger"
        }
        "красный" | "красная" | "красное" | "красные" | "красного" | "красной" => {
            "red"
        }
        "оранжевый" | "оранжевая" | "оранжевое" | "оранжевые" | "оранжевого" => {
            "orange"
        }
        "жёлтый" | "желтый" | "жёлтая" | "желтая" | "жёлтое" | "желтое" | "жёлтые" | "желтые" => {
            "yellow"
        }
        "зелёный" | "зеленый" | "зелёная" | "зеленая" | "зелёное" | "зеленое" | "зелёные"
        | "зеленые" => "green",
        "голубой" | "голубая" | "голубое" | "голубые" | "бирюзовый" | "бирюзовая" | "бирюзовое"
        | "бирюзовые" => "turquoise",
        "синий" | "синяя" | "синее" | "синие" | "синего" => "blue",
        "фиолетовый" | "фиолетовая" | "фиолетовое" | "фиолетовые" | "фиолетового" => {
            "purple"
        }
        "розовый" | "розовая" | "розовое" | "розовые" | "розового" => {
            "pink"
        }
        "коричневый" | "коричневая" | "коричневое" | "коричневые" | "коричневого" => {
            "brown"
        }
        "чёрный" | "черный" | "чёрная" | "черная" | "чёрное" | "черное" | "чёрные" | "черные" => {
            "black"
        }
        "белый" | "белая" | "белое" | "белые" | "белого" => "white",
        "серый" | "серая" | "серое" | "серые" | "серого" => "gray",
        "бежевый" | "бежевая" | "бежевое" | "бежевые" => "beige",
        "золотой" | "золотая" | "золотое" | "золотые" | "золотистый" | "золотистая" => {
            "golden"
        }
        "серебряный" | "серебряная" | "серебристая" | "серебристый" => {
            "silver"
        }
        "шерсть" | "шерсти" | "шерстью" | "мех" | "меха" | "мехом" | "меховой" | "пушистый"
        | "пушистая" => "fur",
        "оперение" | "оперения" | "перья" | "перо" | "перьев" | "крылья" | "крыло" => {
            "feathers"
        }
        "окрас" | "расцветка" | "расцветки" | "цвет" | "цвета" | "цветной" => {
            "color"
        }
        "кошка" | "кошки" | "кошек" | "кошкам" | "кот" | "коты" | "кота" | "котов" | "котик"
        | "котики" => "cat",
        "собака" | "собаки" | "собак" | "пёс" | "пес" | "псы" | "щенок" | "щенки" => {
            "dog"
        }
        "лиса" | "лисы" | "лис" | "лисий" | "лисица" | "лисицы" => {
            "fox"
        }
        "волк" | "волка" | "волки" | "волков" | "волчица" => "wolf",
        "дракон" | "драконы" | "драконов" | "дракончик" => "dragon",
        "птица" | "птицы" | "птиц" | "птичка" | "птички" | "птенец" | "птенцы" => {
            "bird"
        }
        "персонаж" | "персонажи" | "персонажей" | "герой" | "герои" | "героиня" => {
            "character"
        }
        "арт"
        | "арты"
        | "арта"
        | "артов"
        | "иллюстрация"
        | "иллюстрации"
        | "рисунок"
        | "рисунки" => "art",
        "фурри" | "антропоморф" | "антропоморфы" | "антро" => {
            "furry"
        }
        "насекомое" | "насекомые" | "жук" | "жуки" | "бабочка" | "бабочки" => {
            "insect"
        }
        "морской" | "морские" | "морская" | "океан" | "океана" | "подводный" | "подводные" => {
            "sea"
        }
        "природа" | "растение" | "растения" | "цветок" | "цветы" | "цветов" | "лист" | "листья" => {
            "botanical"
        }
        "лес" | "леса" | "лесной" | "туман" | "тумана" | "ночь" | "ночной" | "ночная" => {
            "forest"
        }
        "огонь" | "огня" | "пламя" | "вода" | "воды" | "снег" | "снега" | "лёд" | "лед" => {
            "fire"
        }
        "небо" | "неба" | "закат" | "заката" | "рассвет" | "рассвета" => {
            "sky"
        }
        _ => return None,
    })
}

/// Нормализует ключевые слова: переводит известные русские слова в английские,
/// латиницу оставляет как есть, лишние знаки препинания убирает.
pub fn normalize_keywords(keywords: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for raw in keywords.split(|c: char| c.is_whitespace() || c == ',') {
        let w = raw
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '-')
            .to_lowercase();
        if w.is_empty() {
            continue;
        }
        let word = translate_word(&w).map(str::to_string).unwrap_or(w);
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out.join(" ")
}

fn palette_color_words(colors: &[Rgb], limit: usize) -> Vec<&'static str> {
    let mut words: Vec<&str> = Vec::new();
    for &c in colors {
        let w = color_word(c);
        if !words.contains(&w) {
            words.push(w);
        }
        if words.len() == limit {
            break;
        }
    }
    words
}

/// Итоговый текстовый запрос для выбранной темы и источника.
/// Для темы «Все» сохраняется прежняя логика (цвета палитры + ключевые слова).
/// Для тематических пресетов цвет передаётся через ранжирование по палитре,
/// а запрос строится из тематических слов + ключевых слов пользователя,
/// чтобы не сужать выдачу до «sunset» и подобных общих сюжетов.
pub fn build_search_query(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    pinterest: bool,
) -> String {
    fn push_unique(parts: &mut Vec<String>, text: &str) {
        for w in text.split_whitespace() {
            if !w.is_empty() && !parts.iter().any(|p| p == w) {
                parts.push(w.to_string());
            }
        }
    }
    let kw = normalize_keywords(keywords);
    let mut parts: Vec<String> = Vec::new();
    if theme_index == 0 {
        for w in palette_color_words(colors, 3) {
            push_unique(&mut parts, w);
        }
    } else {
        let theme = theme_by_index(theme_index);
        push_unique(&mut parts, theme.query);
        if pinterest {
            for w in palette_color_words(colors, 2) {
                push_unique(&mut parts, w);
            }
        }
    }
    push_unique(&mut parts, &kw);
    parts.join(" ")
}

/// Оценка соответствия результата теме по названию, тегам и источнику.
/// Возвращает (0..100, показанные теги). Отрицательные слова (закат/пейзаж/город)
/// снижают оценку, поэтому общие пейзажи не вытесняют референсы окраса.
pub fn theme_match(
    theme_index: usize,
    title: &str,
    tags: &[String],
    author: &str,
) -> (u8, Vec<String>) {
    let theme = theme_by_index(theme_index);
    if theme_index == 0 {
        return (0, tags.iter().take(4).cloned().collect());
    }
    let hay_title = title.to_lowercase();
    let hay_tags: Vec<String> = tags.iter().map(|t| t.to_lowercase()).collect();
    let hay_all = format!(
        "{} {} {}",
        hay_title,
        hay_tags.join(" "),
        author.to_lowercase()
    );
    let count_hits = |words: &[&str], hay: &str| -> usize {
        words
            .iter()
            .filter(|term| {
                let term = term.to_lowercase();
                hay.split(|c: char| !c.is_alphanumeric() && c != '-')
                    .any(|w| w == term)
            })
            .count()
    };
    let pos = count_hits(theme.terms, &hay_all);
    let neg = count_hits(theme.exclude, &hay_all);
    let pos_score = (pos.min(3) as f32 / 3.0 * 100.0) as i32;
    let penalty = (neg.min(2) * 25) as i32;
    let relevance = (pos_score - penalty).clamp(0, 100) as u8;
    let mut shown: Vec<String> = Vec::new();
    for (orig, low) in tags.iter().zip(hay_tags.iter()) {
        if theme.terms.iter().any(|t| {
            low.split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|w| w == t.to_lowercase())
        }) {
            shown.push(orig.clone());
        }
        if shown.len() == 4 {
            break;
        }
    }
    if shown.is_empty() {
        shown = tags.iter().take(3).cloned().collect();
    }
    (relevance, shown)
}

/// Проставляет тематическую оценку и отбрасывает результаты без тематических совпадений.
pub fn prepare_themed_hits(hits: &mut Vec<SearchHit>, theme_index: usize) -> usize {
    let mut matched = 0;
    for hit in hits.iter_mut() {
        let (score, tags) = theme_match(theme_index, &hit.title, &hit.tags, &hit.author);
        hit.theme = theme_by_index(theme_index).label.to_string();
        hit.theme_score = score;
        if theme_index != 0 {
            // Показываем именно совпавшие с темой теги, а не первые попавшиеся.
            hit.tags = tags;
        }
        if score > 0 {
            matched += 1;
        }
    }
    if theme_index != 0 {
        hits.retain(|h| h.theme_score > 0);
    } else {
        matched = hits.len();
    }
    matched
}

/// Итоговая оценка: для темы 65% палитра + 35% тема, для «Все» — только палитра.
pub fn combined_rank(palette_score: u8, theme_score: u8, theme_index: usize) -> u8 {
    let rank = if theme_index == 0 {
        palette_score as f32
    } else {
        palette_score as f32 * 0.65 + theme_score as f32 * 0.35
    };
    rank.round().clamp(1.0, 100.0) as u8
}

/// Итоговое ранжирование списка результатов (используется в тестах и как эталон).
#[cfg(test)]
pub fn apply_final_ranking(hits: &mut [SearchHit], theme_index: usize) {
    for hit in hits.iter_mut() {
        hit.rank_score = combined_rank(hit.score, hit.theme_score, theme_index);
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.rank_score));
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

pub fn search_url(colors: &[Rgb], keywords: &str, theme_index: usize, page_size: usize) -> String {
    format!(
        "{OPENVERSE_SEARCH}?q={}&page_size={}&mature=false&license_type=commercial,modification",
        encode_query(&build_search_query(colors, keywords, theme_index, false)),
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
        let tags: Vec<String> = item
            .tags
            .into_iter()
            .filter_map(|t| t.name)
            .map(|t| clean_text(&t))
            .filter(|t| !t.is_empty())
            .take(12)
            .collect();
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
            tags,
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        });
    }
    Ok((hits, r.result_count.unwrap_or(0)))
}

pub fn fetch_openverse(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
) -> Result<(Vec<SearchHit>, u64)> {
    let fetch = |query_url: String| -> Result<(Vec<SearchHit>, u64)> {
        let r = agent(25)
            .get(&query_url)
            .header("Accept", "application/json")
            .call()
            .map_err(|_| {
                anyhow::anyhow!("нет связи с Openverse. Проверьте подключение к интернету.")
            })?;
        let status = r.status().as_u16();
        if status == 429 {
            bail!(
                "Openverse ограничил частоту запросов (анонимный лимит — 10 поисков в день). Попробуйте позже или выберите другую тему/ключевые слова."
            );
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
    };
    let mut result = fetch(search_url(colors, keywords, theme_index, 16))?;
    // Если тематический запрос с пользовательскими словами не дал ничего,
    // пробуем один раз более широкий запрос только по теме (без лишних слов).
    if result.0.is_empty() && theme_index != 0 && !normalize_keywords(keywords).is_empty() {
        let theme = theme_by_index(theme_index);
        result = fetch(search_url(colors, theme.query, theme_index, 16))?;
    }
    Ok(result)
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
            tags: Vec::new(),
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        });
    }
    let count = hits.len() as u64;
    Ok((hits, count))
}

// ---------------------------------------------------------------------------
// Резервный источник: Wikimedia Commons API (без ключей; свободные лицензии).
// Используется, когда Openverse исчерпал анонимный дневной лимит поиска (10/день)
// или не дал результатов; результаты так же ранжируются по теме и палитре.
// ---------------------------------------------------------------------------

const COMMONS_API: &str = "https://commons.wikimedia.org/w/api.php";

#[derive(Debug)]
pub struct FetchOutcome {
    pub hits: Vec<SearchHit>,
    pub total: u64,
    /// Название фактически использованного источника для интерфейса.
    pub provider: String,
    /// Пояснение, если сработал резервный источник.
    pub note: Option<String>,
}

#[derive(Deserialize)]
struct CommonsResponse {
    #[serde(default)]
    query: Option<CommonsQuery>,
    #[serde(default)]
    error: Option<CommonsError>,
}

#[derive(Deserialize)]
struct CommonsError {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    info: Option<String>,
}

#[derive(Deserialize)]
struct CommonsQuery {
    #[serde(default)]
    pages: std::collections::HashMap<String, CommonsPage>,
}

#[derive(Deserialize)]
struct CommonsPage {
    #[serde(default)]
    index: i32,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    imageinfo: Vec<CommonsImageInfo>,
}

#[derive(Deserialize)]
struct CommonsImageInfo {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    thumburl: Option<String>,
    #[serde(default)]
    descriptionurl: Option<String>,
    #[serde(default)]
    mime: Option<String>,
    #[serde(default)]
    extmetadata: Option<std::collections::HashMap<String, serde_json::Value>>,
}

fn meta_value(
    ext: &Option<std::collections::HashMap<String, serde_json::Value>>,
    key: &str,
) -> String {
    ext.as_ref()
        .and_then(|m| m.get(key))
        .and_then(|v| v.get("value"))
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    clean_text(
        &out.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&nbsp;", " "),
    )
}

fn parse_wikimedia(body: &str) -> Result<(Vec<SearchHit>, u64)> {
    let r: CommonsResponse =
        serde_json::from_str(body).context("Не удалось разобрать ответ Wikimedia Commons")?;
    let Some(q) = r.query else {
        if let Some(err) = r.error {
            let code = err.code.unwrap_or_default();
            let info = err.info.unwrap_or_default();
            if code.contains("too-busy") || info.to_lowercase().contains("too busy") {
                bail!("поиск временно перегружен, повторите позже или выберите другую тему");
            }
            bail!("ошибка API: {}", if info.is_empty() { code } else { info });
        }
        return Ok((Vec::new(), 0));
    };
    let mut pages: Vec<CommonsPage> = q.pages.into_values().collect();
    pages.sort_by_key(|p| p.index);
    let total = pages.len() as u64;
    let mut hits = Vec::new();
    for page in pages {
        let Some(info) = page.imageinfo.into_iter().next() else {
            continue;
        };
        let mime = info.mime.unwrap_or_default().to_ascii_lowercase();
        if !matches!(
            mime.as_str(),
            "image/jpeg" | "image/png" | "image/gif" | "image/webp"
        ) {
            continue;
        }
        let license = strip_html(&meta_value(&info.extmetadata, "LicenseShortName"));
        let lic_low = license.to_lowercase();
        if lic_low.contains("nc")
            || lic_low.contains("nd")
            || lic_low.contains("noncommercial")
            || lic_low.contains("noderiv")
        {
            continue;
        }
        let image_url = info.url.filter(|u| is_http_url(u));
        let (Some(image_url), Some(thumb_url), Some(landing)) = (
            image_url.clone(),
            info.thumburl
                .filter(|u| is_http_url(u))
                .or_else(|| image_url.clone()),
            info.descriptionurl.filter(|u| is_http_url(u)),
        ) else {
            continue;
        };
        let raw_title = page.title.unwrap_or_default();
        let title = raw_title
            .trim_start_matches("File:")
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .unwrap_or(&raw_title)
            .replace('_', " ");
        let title = shorten(&title, 64);
        let title = if title.is_empty() {
            "Без названия".to_string()
        } else {
            title
        };
        let author_raw = strip_html(&meta_value(&info.extmetadata, "Artist"));
        let author = if author_raw.is_empty() {
            "Неизвестный автор".to_string()
        } else {
            shorten(&author_raw, 80)
        };
        let license = if license.is_empty() {
            "Wikimedia Commons (свободная лицензия)".to_string()
        } else {
            license
        };
        let cats = strip_html(&meta_value(&info.extmetadata, "Categories"));
        let mut tags: Vec<String> = cats
            .split('|')
            .map(|c| c.trim().trim_start_matches("Category:").to_string())
            .filter(|c| !c.is_empty())
            .take(12)
            .collect();
        if tags.is_empty() {
            let desc = strip_html(&meta_value(&info.extmetadata, "ImageDescription"));
            tags = desc
                .split(|c: char| !c.is_alphanumeric() && c != '-')
                .filter(|w| w.len() > 2)
                .take(8)
                .map(str::to_string)
                .collect();
        }
        let license_url = meta_value(&info.extmetadata, "LicenseUrl");
        hits.push(SearchHit {
            id: format!("commons-{}", title),
            title,
            author,
            license,
            license_url,
            source: "Wikimedia Commons".to_string(),
            landing_url: landing,
            image_url,
            thumbnail_url: thumb_url,
            attribution: "Wikimedia Commons (свободная лицензия); подробности на странице файла"
                .to_string(),
            score: 0,
            palette: Vec::new(),
            tags,
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        });
    }
    Ok((hits, total))
}

/// Надёжный резерв Wikimedia Commons без поискового индекса: файлы из тематической категории.
fn fetch_commons_category(category: &str) -> Result<(Vec<SearchHit>, u64)> {
    let title = format!("Category:{category}");
    let url = format!(
        "{COMMONS_API}?action=query&format=json&generator=categorymembers&gcmtitle={}&gcmtype=file&gcmlimit=16&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiurlwidth=480&origin=*",
        encode_query(&title)
    );
    let r = agent(25)
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| anyhow::anyhow!("нет связи с Wikimedia Commons"))?;
    let status = r.status().as_u16();
    if status != 200 {
        bail!("Wikimedia Commons вернул ошибку {status}");
    }
    let mut body = String::new();
    r.into_body()
        .into_reader()
        .take(MAX_RESPONSE)
        .read_to_string(&mut body)
        .context("Не удалось прочитать ответ Wikimedia Commons")?;
    parse_wikimedia(&body)
}

fn commons_category_for(theme_id: &str) -> Option<&'static str> {
    Some(match theme_id {
        "animals" => "Animal_art",
        "characters" => "Character_design",
        "art" => "Digital_art",
        "birds" => "Birds_in_art",
        "cats" => "Cats_in_art",
        "dogs" => "Dogs_in_art",
        "dragons" => "Dragons_in_art",
        "furry" => "Furry_art",
        "insects" => "Insects_in_art",
        "sea" => "Marine_animals_in_art",
        "nature" => "Botanical_illustrations",
        _ => return None,
    })
}

fn fetch_wikimedia(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
) -> Result<(Vec<SearchHit>, u64)> {
    let fetch = |query: &str| -> Result<(Vec<SearchHit>, u64)> {
        let q = format!("{} filetype:bitmap", query.trim());
        let url = format!(
            "{COMMONS_API}?action=query&format=json&generator=search&gsrsearch={}&gsrnamespace=6&gsrlimit=16&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiurlwidth=480&origin=*",
            encode_query(&q)
        );
        let r = agent(25)
            .get(&url)
            .header("Accept", "application/json")
            .call()
            .map_err(|_| anyhow::anyhow!("нет связи с Wikimedia Commons"))?;
        let status = r.status().as_u16();
        if status == 429 {
            bail!("Wikimedia Commons временно ограничил частоту запросов");
        }
        if status != 200 {
            bail!("Wikimedia Commons вернул ошибку {status}");
        }
        let mut body = String::new();
        r.into_body()
            .into_reader()
            .take(MAX_RESPONSE)
            .read_to_string(&mut body)
            .context("Не удалось прочитать ответ Wikimedia Commons")?;
        parse_wikimedia(&body)
    };
    let theme = theme_by_index(theme_index);
    let kw = normalize_keywords(keywords);
    let join = |base: &str| {
        let mut q = base.to_string();
        if !kw.is_empty() {
            q.push(' ');
            q.push_str(&kw);
        }
        q
    };
    if theme_index == 0 {
        let base = palette_color_words(colors, 2).join(" ");
        return fetch(&join(&base));
    }
    // Пробуем несколько тематических запросов по очереди: узкий художественный,
    // широкий термин и запасной близкий запрос. Временная перегрузка одного
    // запроса Wikimedia не должна обрывать весь резервный поиск.
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |q: String| {
        if !q.trim().is_empty() && !candidates.iter().any(|c| c == &q) {
            candidates.push(q);
        }
    };
    push(join(theme.query));
    let base_word = match theme.id {
        "animals" => "animal",
        "characters" => "character",
        "art" => "digital art",
        "birds" => "bird",
        "cats" => "cat",
        "dogs" => "dog",
        "dragons" => "dragon",
        "furry" => "anthropomorphic",
        "insects" => "insect",
        "sea" => "sea life",
        "nature" => "botanical",
        _ => theme.query,
    };
    push(join(base_word));
    let alt = match theme.id {
        "characters" | "furry" => Some("fantasy art"),
        "art" => Some("fantasy art"),
        "cats" => Some("cat painting"),
        "dogs" => Some("dog painting"),
        "nature" => Some("flower painting"),
        "sea" => Some("marine life"),
        _ => None,
    };
    if let Some(alt) = alt {
        push(join(alt));
    }
    if !kw.is_empty() {
        // Если с пользовательскими словами ничего не нашлось — пробуем без них.
        push(theme.query.to_string());
    }
    let mut last_err: Option<anyhow::Error> = None;
    let mut empty_result = (Vec::new(), 0);
    for q in candidates {
        match fetch(&q) {
            Ok((hits, total)) if !hits.is_empty() => return Ok((hits, total)),
            Ok((hits, total)) => empty_result = (hits, total),
            Err(e) => last_err = Some(e),
        }
    }
    if let Some(cat) = commons_category_for(theme.id) {
        match fetch_commons_category(cat) {
            Ok((hits, total)) if !hits.is_empty() => return Ok((hits, total)),
            Ok(_) => {}
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }
    }
    if let Some(e) = last_err {
        Err(e)
    } else {
        Ok(empty_result)
    }
}

/// Поиск через Openverse с автоматическим резервом Wikimedia Commons
/// (Openverse ограничивает анонимный поиск 10 запросами в день).
pub fn fetch_openverse_with_fallback(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
) -> Result<FetchOutcome> {
    match fetch_openverse(colors, keywords, theme_index) {
        Ok((hits, total)) if !hits.is_empty() => Ok(FetchOutcome {
            hits,
            total,
            provider: "Openverse".to_string(),
            note: None,
        }),
        Ok((_, total)) => match fetch_wikimedia(colors, keywords, theme_index) {
            Ok((wh, wt)) if !wh.is_empty() => Ok(FetchOutcome {
                hits: wh,
                total: wt,
                provider: "Wikimedia Commons".to_string(),
                note: Some(format!(
                    "Openverse не дал результатов (совпадений: {total}); показан резерв — Wikimedia Commons."
                )),
            }),
            _ => Ok(FetchOutcome {
                hits: Vec::new(),
                total,
                provider: "Openverse".to_string(),
                note: None,
            }),
        },
        Err(e) if e.to_string().contains("ограничил частоту") => {
            match fetch_wikimedia(colors, keywords, theme_index) {
                Ok((wh, wt)) if !wh.is_empty() => Ok(FetchOutcome {
                    hits: wh,
                    total: wt,
                    provider: "Wikimedia Commons".to_string(),
                    note: Some(
                        "Openverse исчерпал анонимный дневной лимит запросов — показан резерв Wikimedia Commons; попробуйте Openverse завтра или получите ключ API."
                            .to_string(),
                    ),
                }),
                Ok((_, total)) => Err(anyhow::anyhow!(
                    "{e} Резерв Wikimedia Commons не дал результатов (получено {total})."
                )),
                Err(we) => Err(anyhow::anyhow!(
                    "{e} Резерв Wikimedia Commons: {we:#}"
                )),
            }
        }
        Err(e) => Err(e),
    }
}

/// Официальный поиск Pinterest по ключевым словам/цветам палитры.
/// Требует OAuth-токен с правом `pins:read`; без токена вернёт понятную ошибку.
pub fn fetch_pinterest(
    token: &str,
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
) -> Result<(Vec<SearchHit>, u64)> {
    let token = token.trim();
    if token.is_empty() {
        bail!("Не задан токен Pinterest API");
    }
    let url = format!(
        "https://api.pinterest.com/v5/search/pins?query={}&page_size=16",
        encode_query(&build_search_query(colors, keywords, theme_index, true))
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
        let url = search_url(&cs, "лес", 0, 12);
        assert!(url.contains("q=red+green+blue+forest"));
        assert!(url.contains("license_type=commercial,modification"));
        let pin = pinterest_search_url(&cs, "");
        assert!(pin.starts_with("https://www.pinterest.com/search/pins/?q=red+green+blue"));
    }

    #[test]
    fn theme_queries_use_subject_terms_and_translate_russian_keywords() {
        assert!(THEMES.len() >= 10);
        let labels: Vec<&str> = THEMES.iter().map(|t| t.label).collect();
        for expected in [
            "Все",
            "Животные",
            "Персонажи",
            "Арты",
            "Птицы",
            "Кошки",
            "Собаки",
            "Драконы",
            "Фурри",
            "Насекомые",
            "Морские",
            "Природа",
        ] {
            assert!(labels.contains(&expected), "missing theme {expected}");
        }
        let cs = sample_colors();
        let animals = THEMES.iter().position(|t| t.id == "animals").unwrap();
        let q = build_search_query(&cs, "рыжий лиса", animals, false);
        assert_eq!(q, "animal art ginger fox");
        assert!(
            !q.contains("red green blue"),
            "theme query should not be diluted by color words: {q}"
        );
        let q_pin = build_search_query(&cs, "рыжий лиса", animals, true);
        assert_eq!(q_pin, "animal art red green ginger fox");
        let cats = THEMES.iter().position(|t| t.id == "cats").unwrap();
        let url = search_url(&cs, "кошка шерсть", cats, 16);
        assert!(url.contains("q=cat+art+fur"));
        assert!(url.contains("page_size=16"));
        let all = build_search_query(&cs, "", 0, false);
        assert_eq!(all, "red green blue");
        assert_eq!(
            normalize_keywords("Оранжевый, Кот  чёрный"),
            "orange cat black"
        );
    }

    #[test]
    fn theme_ranking_filters_landscapes_and_explains_match() {
        let animals = THEMES.iter().position(|t| t.id == "animals").unwrap();
        let (animal_score, shown) = theme_match(
            animals,
            "Red fox portrait",
            &[
                "animal".into(),
                "fox".into(),
                "wildlife".into(),
                "art".into(),
            ],
            "Ann",
        );
        assert!(animal_score >= 90, "animal score {animal_score}");
        assert!(shown.iter().any(|t| t == "fox"));
        let (sunset_score, _) = theme_match(
            animals,
            "Sunset over the mountains",
            &["sunset".into(), "landscape".into(), "sky".into()],
            "Bob",
        );
        assert_eq!(sunset_score, 0);

        let make = |title: &str, tags: &[&str], palette: Vec<Rgb>| SearchHit {
            id: title.into(),
            title: title.into(),
            author: "A".into(),
            license: "CC BY 4.0".into(),
            license_url: String::new(),
            source: "flickr".into(),
            landing_url: "https://example.org/p".into(),
            image_url: "https://example.org/i.jpg".into(),
            thumbnail_url: "https://example.org/t.jpg".into(),
            attribution: String::new(),
            score: 0,
            palette,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        };
        let target = sample_colors();
        let mut hits = vec![
            make("Sunset mountains", &["sunset", "landscape"], target.clone()),
            make(
                "Red fox illustration",
                &["animal", "fox", "art"],
                target.clone(),
            ),
            make(
                "Blue bird painting",
                &["bird", "animal", "art"],
                vec![Rgb::new(40, 90, 230), Rgb::new(60, 60, 120)],
            ),
        ];
        assert_eq!(prepare_themed_hits(&mut hits, animals), 2);
        assert!(!hits.iter().any(|h| h.title.starts_with("Sunset")));
        for h in hits.iter_mut() {
            h.score = score_match(&target, &h.palette);
        }
        apply_final_ranking(&mut hits, animals);
        // У рыжей лисы палитра совпадает лучше, она должна быть первой.
        assert_eq!(hits[0].title, "Red fox illustration");
        assert!(hits[0].rank_score >= hits[1].rank_score);
        assert!(hits.iter().all(|h| h.theme_score > 0));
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
    fn parses_wikimedia_commons_and_filters_nonfree_and_nonbitmap() {
        let body = r#"{
            "query": {
                "pages": {
                    "2": {"index": 2, "title": "File:Bad NC.svg", "imageinfo": [{"url":"https://upload.wikimedia.org/a.svg","thumburl":"https://upload.wikimedia.org/a.png","descriptionurl":"https://commons.wikimedia.org/wiki/File:Bad_NC.svg","mime":"image/svg+xml","extmetadata":{"LicenseShortName":{"value":"CC BY-NC 4.0"}}}]},
                    "1": {"index": 1, "title": "File:Red fox illustration.jpg", "imageinfo": [{"url":"https://upload.wikimedia.org/fox.jpg","thumburl":"https://upload.wikimedia.org/fox_thumb.jpg","descriptionurl":"https://commons.wikimedia.org/wiki/File:Red_fox_illustration.jpg","mime":"image/jpeg","extmetadata":{"LicenseShortName":{"value":"CC BY-SA 4.0"},"Artist":{"value":"<a href=\"x\">Ann</a>"},"Categories":{"value":"Foxes|Animal art|Red"}}}]},
                    "3": {"index": 3, "title": "File:No thumb.jpg", "imageinfo": [{"url":"https://upload.wikimedia.org/nothumb.jpg","descriptionurl":"https://commons.wikimedia.org/wiki/File:No_thumb.jpg","mime":"image/jpeg","extmetadata":{"LicenseShortName":{"value":"CC0"}}}]}
                }
            }
        }"#;
        let (hits, total) = parse_wikimedia(body).unwrap();
        assert_eq!(total, 3);
        assert_eq!(hits.len(), 2);
        let fox = hits.iter().find(|h| h.title.contains("Red fox")).unwrap();
        assert_eq!(fox.source, "Wikimedia Commons");
        assert_eq!(fox.author, "Ann");
        assert_eq!(fox.license, "CC BY-SA 4.0");
        assert_eq!(fox.image_url, "https://upload.wikimedia.org/fox.jpg");
        assert_eq!(
            fox.thumbnail_url,
            "https://upload.wikimedia.org/fox_thumb.jpg"
        );
        assert!(fox.tags.contains(&"Animal art".to_string()));
        assert!(!hits.iter().any(|h| h.title.contains("Bad NC")));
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
