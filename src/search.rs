//! Поиск референсов и локальное сравнение цветов превью.

mod inaturalist;
mod subject;

use crate::color::Rgb;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const OPENVERSE_SEARCH: &str = "https://api.openverse.org/v1/images/";
const USER_AGENT: &str = concat!(
    "ArronaxColour/",
    env!("CARGO_PKG_VERSION"),
    " (desktop palette reference search; https://github.com/Ubronies/arronax-colour)"
);
const FURRY_GALLERY: &str = "Furry in art";
const COMMONS_PROVIDER: &str = "Wikimedia Commons";
pub const FURBOORU_PROVIDER: &str = "Furbooru";
const FURBOORU_CDN: &str = "https://furrycdn.org/img/";
pub const E621_PROVIDER: &str = "e621";
const E621_CDN: &str = "https://static1.e621.net/";
pub const DERPI_PROVIDER: &str = "Derpibooru";
const DERPI_CDN: &str = "https://derpicdn.net/";
pub const GALLERY_PROVIDERS: &str = "Furbooru · e621 · Derpibooru";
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
            "foxes",
            "raccoon",
            "hare",
            "squirrel",
            "leopard",
            "zebra",
            "panda",
            "lynx",
            "wolf",
            "wolves",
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
        terms: &["dragon", "dragons", "wyvern", "wyverns", "wyrm", "wyrms"],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "furry",
        label: "Фурри",
        query: "furry art",
        terms: &[
            "furry", "furryart", "fursona", "fursonas", "kemono", "protogen", "manokit",
        ],
        exclude: &[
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
            "photo",
            "photograph",
        ],
    },
    ThemePreset {
        id: "insects",
        label: "Насекомые",
        query: "insect macro photography",
        terms: &[
            "insect",
            "insects",
            "bug",
            "bugs",
            "beetle",
            "beetles",
            "butterfly",
            "butterflies",
            "moth",
            "moths",
            "bee",
            "bees",
            "mantis",
            "ant",
            "dragonfly",
            "dragonflies",
            "wasp",
            "cicada",
            "grasshopper",
            "ladybird",
            "caterpillar",
            "ladybug",
        ],
        exclude: LANDSCAPE_EXCLUDE,
    },
    ThemePreset {
        id: "sea",
        label: "Морские",
        query: "marine wildlife photography",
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
        "насекомое" | "насекомые" => "insect",
        "жук" | "жуки" => "beetle",
        "стрекоза" | "стрекозы" => "dragonfly",
        "мотылёк" | "мотылек" | "мотыльки" => "moth",
        "пчела" | "пчёлы" | "пчелы" => "bee",
        "богомол" | "богомолы" => "mantis",
        "енот" | "еноты" => "raccoon",
        "тигр" | "тигры" => "tiger",
        "заяц" | "зайцы" => "hare",
        "кролик" | "кролики" => "rabbit",
        "бабочка" | "бабочки" => "butterfly",
        "медуза" | "медузы" => "jellyfish",
        "акула" | "акулы" => "shark",
        "рыба" | "рыбы" => "fish",
        "осьминог" | "осьминоги" => "octopus",
        "коралл" | "кораллы" => "coral",
        "морской" | "морские" | "морская" | "океан" | "океана" | "подводный" | "подводные" => {
            "sea"
        }
        "природа" | "растение" | "растения" | "цветок" | "цветы" | "цветов" | "лист" | "листья" => {
            "botanical"
        }
        "лес" | "леса" | "лесной" => "forest",
        "туман" | "тумана" | "туманный" => "fog",
        "ночь" | "ночной" | "ночная" => "night",
        "огонь" | "огня" | "пламя" => "fire",
        "вода" | "воды" | "водный" => "water",
        "снег" | "снега" | "снежный" => "snow",
        "лёд" | "лед" | "ледяной" => "ice",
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
    let _ = author;
    let hay_title = title.to_lowercase();
    let hay_tags: Vec<String> = tags.iter().map(|t| t.to_lowercase()).collect();
    // С4: имя автора не является доказательством сюжета (например, фамилия Fox).
    let hay_all = format!("{} {}", hay_title, hay_tags.join(" "));
    let count_hits = |words: &[&str], hay: &str| -> usize {
        words
            .iter()
            .filter(|term| {
                let term = term.to_lowercase();
                hay.split(|c: char| !c.is_alphanumeric()).any(|w| w == term)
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
            low.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == t.to_lowercase())
        }) {
            shown.push(orig.clone());
        }
        if shown.len() == 4 {
            break;
        }
    }
    (relevance, shown)
}

/// Явно нерелевантные для референсов окраса подписи/теги: мемы, иконки, логотипы,
/// бесшовные текстуры, шкуры/таксидермия и т.п. Возвращает причину отказа.
pub fn text_reject_reason(
    theme_index: usize,
    title: &str,
    tags: &[String],
    author: &str,
    source: &str,
) -> Option<&'static str> {
    const BAD: &[(&str, &str)] = &[
        ("meme", "мем/шутка"),
        ("memes", "мем/шутка"),
        ("emoticon", "иконка/эмодзи"),
        ("emoticons", "иконка/эмодзи"),
        ("smiley", "иконка/эмодзи"),
        ("smilies", "иконка/эмодзи"),
        ("emoji", "иконка/эмодзи"),
        ("logo", "логотип"),
        ("logos", "логотип"),
        ("icon", "иконка"),
        ("icons", "иконка"),
        ("sticker", "наклейка/стикер"),
        ("stickers", "наклейка/стикер"),
        ("clipart", "клипарт"),
        ("clip art", "клипарт"),
        ("stock photo", "стоковое фото"),
        ("stock photography", "стоковое фото"),
        ("seamless", "бесшовная текстура"),
        ("tileable", "бесшовная текстура"),
        ("texture", "текстура"),
        ("wallpaper", "обои"),
        ("pelt", "шкура"),
        ("pelts", "шкура"),
        ("animal hide", "шкура"),
        ("fur trade", "мех/шкура"),
        ("taxidermy", "таксидермия"),
        ("rug", "ковёр"),
        ("carpet", "ковёр"),
        ("fur coat", "шкура/шуба"),
        ("leather", "кожа"),
        ("screenshot", "скриншот"),
        ("company logo", "логотип"),
    ];
    let hay = format!(
        "{} {} {} {}",
        title.to_lowercase(),
        tags.join(" ").to_lowercase(),
        author.to_lowercase(),
        source.to_lowercase()
    )
    .replace(['-', '_', '/'], " ");
    let hay = clean_text(&hay);
    let is_word = |phrase: &str| -> bool {
        if phrase.contains(' ') {
            hay.contains(phrase)
        } else {
            hay.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == phrase)
        }
    };
    for (term, reason) in BAD {
        if is_word(term) {
            // Для темы «Все» тоже отсекаем явный мусор, но мягче: не трогаем texture/leather
            // вне художественных тем, чтобы не мешать пользователю искать материалы.
            let hard_for_all = matches!(
                *term,
                "meme"
                    | "memes"
                    | "logo"
                    | "logos"
                    | "icon"
                    | "icons"
                    | "pelt"
                    | "pelts"
                    | "taxidermy"
                    | "rug"
                    | "carpet"
                    | "screenshot"
            );
            if theme_index != 0 || hard_for_all {
                return Some(reason);
            }
        }
    }
    None
}

pub fn is_furry_theme(theme_index: usize) -> bool {
    theme_by_index(theme_index).id == "furry"
}

pub fn uses_furbooru(theme_index: usize) -> bool {
    matches!(theme_by_index(theme_index).id, "furry" | "dragons")
}

pub fn is_gallery_source(source: &str) -> bool {
    matches!(source, FURBOORU_PROVIDER | E621_PROVIDER | DERPI_PROVIDER)
}

/// Пользовательские теги поиска: через запятую или пробел, русские слова переводятся,
/// регистр и повторяющиеся теги убираются.
pub fn parse_tags(text: &str) -> Vec<String> {
    normalize_keywords(text)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn normalized_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['_', '-'], " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Все ли теги встречаются в названии или тегах работы.
pub fn hit_matches_tags(hit: &SearchHit, tags: &[String]) -> bool {
    if tags.is_empty() {
        return true;
    }
    let mut meta = normalized_words(&hit.title);
    for tag in &hit.tags {
        meta.extend(normalized_words(tag));
    }
    tags.iter().all(|tag| {
        let words = normalized_words(tag);
        !words.is_empty()
            && words.iter().all(|w| {
                meta.iter().any(|m| {
                    m == w
                        || m.strip_suffix('s') == Some(w.as_str())
                        || w.strip_suffix('s') == Some(m.as_str())
                })
            })
    })
}

pub fn uses_inaturalist(theme_index: usize) -> bool {
    matches!(theme_by_index(theme_index).id, "insects" | "sea")
}

fn dragon_illustration(hit: &SearchHit) -> bool {
    let text = format!("{} {}", hit.title, hit.tags.join(" ")).to_lowercase();
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if [
        "badge",
        "badges",
        "patch",
        "patches",
        "insignia",
        "emblem",
        "heraldry",
        "coin",
        "coins",
        "origami",
        "papercraft",
        "miniature",
        "sculpture",
        "statue",
        "graffiti",
        "mural",
        "aircraft",
        "airplane",
        "aircrafts",
        "photograph",
        "photography",
        "photo",
        "fursuit",
        "costume",
        "cosplay",
        "plush",
        "manuscript",
        "museum",
        "embroidered",
    ]
    .iter()
    .any(|term| words.contains(term))
        || ["paper made", "paper craft", "festa major", "on the wall"]
            .iter()
            .any(|term| text.contains(term))
    {
        return false;
    }
    if is_gallery_source(&hit.source) {
        return hit.tags.iter().any(|tag| {
            let tag = tag.to_lowercase();
            tag == "dragon" || tag == "dragons" || tag.starts_with("dragon ") || tag == "dragoness"
        });
    }
    let subject = ["dragon", "dragons", "wyvern", "wyverns", "wyrm", "wyrms"];
    let illustration = [
        "illustration",
        "illustrations",
        "drawing",
        "drawings",
        "concept art",
        "digital art",
        "digital painting",
        "character design",
    ];
    subject.iter().any(|term| words.contains(term))
        && illustration.iter().any(|term| {
            if term.contains(' ') {
                text.contains(term)
            } else {
                words.contains(term)
            }
        })
}

pub fn is_furry_gallery_hit(hit: &SearchHit) -> bool {
    is_gallery_source(&hit.source)
        || (hit.source == COMMONS_PROVIDER && hit.tags.iter().any(|tag| tag == FURRY_GALLERY))
}

fn furry_gallery_matches(hit: &SearchHit, keywords: &str) -> bool {
    let metadata = format!("{} {}", hit.title, hit.tags.join(" ")).to_lowercase();
    let words: Vec<_> = metadata.split(|c: char| !c.is_alphanumeric()).collect();
    if [
        "advert",
        "advertisement",
        "advertising",
        "photo",
        "photos",
        "photograph",
        "photographs",
        "nudity",
        "explicit",
        "yiff",
        "doodle",
        "scribble",
        "sketchbook",
    ]
    .iter()
    .any(|word| words.contains(word))
        || ["work in progress", "coloring page", "(base)"]
            .iter()
            .any(|term| metadata.contains(term))
    {
        return false;
    }
    keywords
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| {
            words.contains(&word)
                || words.iter().any(|w| {
                    w.strip_suffix("es") == Some(word) || w.strip_suffix('s') == Some(word)
                })
        })
}

/// Проставляет тематическую оценку и отбрасывает мусор (мемы/иконки/шкуры)
/// и результаты без тематических совпадений.
pub fn prepare_themed_hits(hits: &mut Vec<SearchHit>, theme_index: usize) -> usize {
    let theme = theme_by_index(theme_index);
    let mut matched = 0;
    for hit in hits.iter_mut() {
        hit.theme = theme.label.to_string();
        if uses_inaturalist(theme_index) {
            if hit.source == inaturalist::PROVIDER {
                hit.theme_score = 100;
                matched += 1;
                continue;
            }
            let metadata = format!("{} {}", hit.title, hit.tags.join(" ")).to_lowercase();
            let has_word = |word| {
                metadata
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|part| part == word)
            };
            let excluded = [
                "illustration",
                "drawing",
                "art",
                "graffiti",
                "inflatable",
                "balloon",
                "toy",
                "sculpture",
                "costume",
            ];
            if !["photo", "photography", "macrophotography", "photograph"]
                .into_iter()
                .any(has_word)
                || excluded.into_iter().any(has_word)
            {
                hit.theme = "Отсеяно: не подтверждён снимок живой природы".into();
                hit.theme_score = 0;
                continue;
            }
        }
        if theme.id == "dragons" && !dragon_illustration(hit) {
            hit.theme = "Отсеяно: не подтверждена иллюстрация дракона".into();
            hit.theme_score = 0;
            continue;
        }
        if let Some(reason) =
            text_reject_reason(theme_index, &hit.title, &hit.tags, &hit.author, &hit.source)
        {
            hit.theme = format!("Отсеяно: {reason}");
            hit.theme_score = 0;
            hit.rank_score = 0;
            continue;
        }
        if theme_index == 0 {
            hit.theme_score = 0;
            matched += 1;
            continue;
        }
        if uses_furbooru(theme_index) && is_furry_gallery_hit(hit) {
            hit.theme_score = 100;
            matched += 1;
            continue;
        }
        let (score, tags) = theme_match(theme_index, &hit.title, &hit.tags, &hit.author);
        hit.theme_score = score;
        // Показываем именно совпавшие с темой теги, а не первые попавшиеся.
        hit.tags = tags;
        if score > 0 {
            matched += 1;
        }
    }
    hits.retain(|h| !h.theme.starts_with("Отсеяно:") && (theme_index == 0 || h.theme_score > 0));
    matched
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    Scene,
    Object,
}

pub const NO_OBJECT: &str = "не удалось отделить объект от фона";

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Preferences {
    pub required: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub balance: i32,
}

impl Preferences {
    pub fn rank(self, color: u8, theme: u8, index: usize) -> u8 {
        if index == 0 {
            return color;
        }
        let weight = match self.balance {
            -1 => 35,
            1 => 90,
            _ => 65,
        };
        ((u32::from(color) * weight + u32::from(theme) * (100 - weight) + 50) / 100) as u8
    }
}

#[cfg(test)]
pub fn analyze_reference(
    img: &image::RgbaImage,
    target: &[Rgb],
    mode: ColorMode,
) -> Result<(ImageQuality, Vec<Rgb>), &'static str> {
    analyze_with_preferences(img, target, mode, Preferences::default())
}

pub fn analyze_with_preferences(
    img: &image::RgbaImage,
    target: &[Rgb],
    mode: ColorMode,
    prefs: Preferences,
) -> Result<(ImageQuality, Vec<Rgb>), &'static str> {
    let mask;
    let region = match mode {
        ColorMode::Scene => img,
        ColorMode::Object => {
            mask = subject::foreground(img).ok_or(NO_OBJECT)?;
            &mask
        }
    };
    let samples = crate::extract::sample(region);
    if samples.is_empty() {
        return Err("нет видимых пикселей");
    }
    let palette: Vec<_> = crate::extract::extract_colors(&samples, 6)
        .into_iter()
        .map(|c| c.color)
        .collect();
    let primary: Vec<_> = target
        .iter()
        .copied()
        .filter(|c| Some(*c) != prefs.accent || target.len() == 1)
        .collect();
    let mut quality = assess_image(region, &primary, &palette);
    // Та же область и маска, включая мелкие детали, которые не вошли в шесть основных цветов.
    let support = |c: Rgb| {
        let lab = c.oklab();
        samples
            .iter()
            .map(|&p| ((0.12 - dist(p, lab)) / 0.075).clamp(0.0, 1.0))
            .sum::<f32>()
            / samples.len() as f32
    };
    quality.missing_required = prefs.required.is_some_and(|c| support(c) < 0.025);
    if let Some(accent) = prefs.accent {
        let bonus = (support(accent) / 0.015).min(1.0);
        quality.match_score = (quality.match_score as f32 + 10.0 * bonus)
            .round()
            .min(100.0) as u8;
    }
    if quality.missing_required {
        quality.match_score = 0;
    }
    quality.balance = prefs.balance;
    (quality.width, quality.height) = img.dimensions();
    Ok((quality, palette))
}

/// Метрики картинки для проверки, что палитра реально присутствует,
/// а картинка не является белой шкуркой/иконкой/почти однотонным фоном.
#[derive(Debug, Clone, Copy, Default)]
pub struct ImageQuality {
    pub width: u32,
    pub height: u32,
    pub target_coverage: f32,
    pub palette_coverage: f32,
    pub white_fraction: f32,
    pub colorful_share: f32,
    pub dominant_share: f32,
    pub match_score: u8,
    missing_required: bool,
    balance: i32,
    matching_colors: usize,
    requested_colors: usize,
}

pub fn assess_image(img: &image::RgbaImage, target: &[Rgb], palette: &[Rgb]) -> ImageQuality {
    let (w, h) = img.dimensions();
    let mut target_labs = Vec::new();
    for color in target {
        let lab = color.oklab();
        if !target_labs.iter().any(|&chosen| dist(lab, chosen) <= 0.045) {
            target_labs.push(lab);
        }
    }
    let palette_labs: Vec<[f32; 3]> = palette.iter().map(|c| c.oklab()).collect();
    let mut q = ImageQuality {
        width: w,
        height: h,
        ..Default::default()
    };
    if w == 0 || h == 0 || palette_labs.is_empty() {
        return q;
    }
    let mut step = 1u32;
    while ((w / step) as u64) * ((h / step) as u64) > 4096 {
        step += 1;
    }
    let min_dist = |lab: [f32; 3], list: &[[f32; 3]]| -> f32 {
        list.iter()
            .map(|&p| dist(lab, p))
            .fold(f32::INFINITY, f32::min)
    };
    let mut pixels = 0u32;
    let mut white = 0u32;
    let mut colorful = 0u32;
    let mut target_hits = 0u32;
    let mut palette_hits = 0u32;
    let mut support = vec![0.0; target_labs.len()];
    let mut bins: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    let mut y = 0u32;
    while y < h {
        let mut x = 0u32;
        while x < w {
            let p = img.get_pixel(x, y);
            if p[3] >= 128 {
                let rgb = Rgb::new(p[0], p[1], p[2]);
                let (_, s, l) = rgb.to_hsl();
                let lab = rgb.oklab();
                pixels += 1;
                let bin =
                    ((p[0] as u32 >> 4) << 8) | ((p[1] as u32 >> 4) << 4) | (p[2] as u32 >> 4);
                *bins.entry(bin).or_insert(0) += 1;
                if l > 0.90 && s < 0.14 {
                    white += 1;
                }
                if s > 0.18 && l > 0.12 && l < 0.90 {
                    colorful += 1;
                }
                let nearest = target_labs
                    .iter()
                    .enumerate()
                    .map(|(index, &target)| (index, dist(lab, target)))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((index, distance)) = nearest {
                    if distance <= 0.16 {
                        target_hits += 1;
                    }
                    let affinity = ((0.155 - distance) / 0.11).clamp(0.0, 1.0);
                    support[index] += affinity;
                }
                if min_dist(lab, &palette_labs) <= 0.14 {
                    palette_hits += 1;
                }
            }
            x += step;
        }
        y += step;
    }
    if pixels > 0 {
        q.white_fraction = white as f32 / pixels as f32;
        q.colorful_share = colorful as f32 / pixels as f32;
        q.target_coverage = target_hits as f32 / pixels as f32;
        q.palette_coverage = palette_hits as f32 / pixels as f32;
        let dominant = bins.values().copied().max().unwrap_or(0);
        q.dominant_share = dominant as f32 / pixels as f32;
        if !support.is_empty() {
            let foreground = pixels as f32;
            let coverage = support.iter().sum::<f32>() / foreground;
            let available = support
                .iter()
                .map(|area| (area / (foreground * 0.05)).min(1.0))
                .sum::<f32>()
                / support.len() as f32;
            q.matching_colors = support
                .iter()
                .filter(|&&area| area >= foreground * 0.04)
                .count();
            q.requested_colors = support.len();
            q.match_score = (100.0 * (coverage * available).sqrt()).round() as u8;
        }
    }
    q
}

fn target_is_colorful(target: &[Rgb]) -> bool {
    if target.is_empty() {
        return false;
    }
    let avg = target.iter().map(|c| c.to_hsl().1).sum::<f32>() / target.len() as f32;
    avg > 0.22
}

/// Отбрасывает технически слабые превью и изображения мимо палитры.
#[cfg(test)]
pub fn image_reject_reason(
    q: &ImageQuality,
    target: &[Rgb],
    from_furry_gallery: bool,
) -> Option<&'static str> {
    image_reject_reason_with_threshold(q, target, from_furry_gallery, 40)
}

/// То же, но с пользовательским порогом схожести палитры (0..=95 %).
pub fn image_reject_reason_with_threshold(
    q: &ImageQuality,
    target: &[Rgb],
    from_furry_gallery: bool,
    min_score: u8,
) -> Option<&'static str> {
    if q.width < 160 || q.height < 160 || (q.width as u64 * q.height as u64) < 50_000 {
        return Some("слишком маленькая картинка (похоже на иконку)");
    }
    let needed = q
        .requested_colors
        .div_ceil(2)
        .max(2)
        .min(q.requested_colors);
    if q.missing_required {
        return Some("нет обязательного оттенка");
    }
    if !target.is_empty() && (q.match_score < min_score || q.matching_colors < needed) {
        return Some("слабое совпадение с палитрой");
    }
    if !from_furry_gallery && q.white_fraction > 0.52 {
        return Some("белый фон или однотонная белая шкурка");
    }
    // С5: сплошная яркая заливка/почти однотонный фон — не референс окраса.
    if q.dominant_share > 0.90 {
        return Some("однотонная заливка или почти однотонный фон");
    }
    if !from_furry_gallery && target_is_colorful(target) {
        if q.colorful_share < 0.08 {
            return Some("почти однотонная/серая картинка без нужных цветов");
        }
        if q.target_coverage < 0.05 {
            return Some("цветов вашей палитры почти нет на картинке");
        }
    }
    if q.palette_coverage < 0.25 {
        return Some("почти однотонная картинка");
    }
    None
}

/// Итоговое ранжирование списка результатов (используется в тестах и как эталон).
#[cfg(test)]
pub fn apply_final_ranking(hits: &mut [SearchHit], theme_index: usize) {
    for hit in hits.iter_mut() {
        hit.rank_score = Preferences::default().rank(hit.score, hit.theme_score, theme_index);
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
#[cfg(test)]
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

pub fn search_url_page(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    page_size: usize,
    page: usize,
) -> String {
    format!(
        "{OPENVERSE_SEARCH}?q={}&page_size={}&page={}&mature=false&license_type=commercial,modification",
        encode_query(&build_search_query(colors, keywords, theme_index, false)),
        page_size.clamp(1, 20),
        page.max(1)
    )
}

#[cfg(test)]
pub fn search_url(colors: &[Rgb], keywords: &str, theme_index: usize, page_size: usize) -> String {
    search_url_page(colors, keywords, theme_index, page_size, 1)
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

/// Одна страница Openverse: (результаты, всего, есть ли следующая страница).
pub fn fetch_openverse_page(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    page: usize,
) -> Result<(Vec<SearchHit>, u64, bool)> {
    const PAGE_SIZE: usize = 16;
    let url = search_url_page(colors, keywords, theme_index, PAGE_SIZE, page);
    let r = agent(10)
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| {
            anyhow::anyhow!(
                "Openverse не ответил вовремя или нет связи. Проверьте интернет и повторите."
            )
        })?;
    let status = r.status().as_u16();
    if status == 429 {
        bail!("Openverse ограничил частоту запросов (анонимный лимит). Попробуйте позже.");
    }
    if status != 200 {
        bail!("Openverse вернул ошибку {status}. Попробуйте повторить позже.");
    }
    let mut body = String::new();
    r.into_body()
        .into_reader()
        .take(MAX_RESPONSE)
        .read_to_string(&mut body)
        .context("Не удалось прочитать ответ Openverse")?;
    let (hits, total) = parse_openverse(&body)?;
    let more = !hits.is_empty() && total > (page as u64).saturating_mul(PAGE_SIZE as u64);
    Ok((hits, total, more))
}

/// Скачивает байты по http(s)-ссылке с ограничением размера.
pub fn download_bytes(url: &str, max_bytes: u64, timeout_secs: u64) -> Result<Vec<u8>> {
    if url.starts_with(FURBOORU_CDN) {
        return furbooru_bytes(url, max_bytes, timeout_secs);
    }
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

/// Скачивает и декодирует превью для карточки результата (таймаут 8 с, лимит памяти).
pub fn download_thumbnail(url: &str) -> Result<image::DynamicImage> {
    let data = download_bytes(url, 8 * 1024 * 1024, 8)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let reader = image::ImageReader::new(std::io::Cursor::new(&data));
    let mut reader = reader
        .with_guessed_format()
        .context("Не удалось распознать превью")?;
    reader.limits(limits);
    reader.decode().context("Не удалось распознать превью")
}

#[cfg(test)]
fn lab(c: Rgb) -> [f32; 3] {
    c.oklab()
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Симметричное расстояние между палитрами в OKLab: среднее ближайших расстояний
/// от каждого цвета целевой палитры к палитре изображения и наоборот.
#[cfg(test)]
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
#[cfg(test)]
pub fn score_match(target: &[Rgb], candidate: &[Rgb]) -> u8 {
    if target.is_empty() || candidate.is_empty() {
        return 1;
    }
    let d = palette_distance(target, candidate);
    let score = (100.0 * (-d * 4.0).exp()).round();
    score.clamp(1.0, 100.0) as u8
}

/// URL поиска Pinterest для открытия в браузере (без скрапинга и API-ключей).
pub fn pinterest_search_url(colors: &[Rgb], keywords: &str, theme_index: usize) -> String {
    let query = build_search_query(colors, keywords, theme_index, true);
    let query = if is_furry_theme(theme_index) {
        query.replacen("furry art", "furry character illustration", 1)
    } else {
        query
    };
    format!(
        "https://www.pinterest.com/search/pins/?q={}",
        encode_query(&query)
    )
}

// ---------------------------------------------------------------------------
// Pinterest API v5 (только официальный API с OAuth-токеном владельца).
// Токен хранится локально в %APPDATA%\ArronaxColour\pinterest-token.txt и не попадает в git/логи.
// ---------------------------------------------------------------------------

pub fn pinterest_token_path() -> Option<PathBuf> {
    let base = std::env::var_os("ARRONAX_APPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)?;
    if !base.is_absolute() {
        return None;
    }
    Some(base.join("ArronaxColour").join("pinterest-token.txt"))
}

pub fn load_pinterest_token() -> Option<String> {
    std::fs::read_to_string(pinterest_token_path()?)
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
    let path = pinterest_token_path().context("Не удалось определить папку настроек (APPDATA)")?;
    let parent = path.parent().context("Некорректный путь настроек")?;
    std::fs::create_dir_all(parent).context("Не удалось создать папку настроек")?;
    std::fs::write(&path, token).context("Не удалось сохранить токен Pinterest")?;
    Ok(())
}

/// Удаляет файл токена. Отсутствие файла считается успехом,
/// но реальная ошибка удаления возвращается вызывающему коду.
pub fn clear_pinterest_token() -> Result<()> {
    let Some(path) = pinterest_token_path() else {
        return Ok(());
    };
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).context("Не удалось удалить файл токена Pinterest"),
    }
}

#[derive(Deserialize)]
struct PinterestResponse {
    #[serde(default)]
    items: Vec<PinItem>,
    #[serde(default)]
    bookmark: Option<String>,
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
#[cfg(test)]
pub fn parse_pinterest(body: &str) -> Result<(Vec<SearchHit>, u64)> {
    let (hits, total, _) = parse_pinterest_page(body)?;
    Ok((hits, total))
}

pub fn parse_pinterest_page(body: &str) -> Result<(Vec<SearchHit>, u64, Option<String>)> {
    let r: PinterestResponse =
        serde_json::from_str(body).context("Не удалось разобрать ответ Pinterest")?;
    let bookmark = r.bookmark.filter(|b| !b.trim().is_empty());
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
            license: "Условия Pinterest — проверьте источник".to_string(),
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
    Ok((hits, count, bookmark))
}

// ---------------------------------------------------------------------------
// Резервный источник: Wikimedia Commons API (без ключей; свободные лицензии).
// Используется, когда Openverse исчерпал анонимный дневной лимит поиска (10/день)
// или не дал результатов; результаты так же ранжируются по теме и палитре.
// ---------------------------------------------------------------------------

const COMMONS_API: &str = "https://commons.wikimedia.org/w/api.php";

/// Курсор следующей страницы результатов для источника.
#[derive(Clone, Debug, PartialEq)]
pub enum SearchCursor {
    Openverse { page: usize },
    Furbooru { page: usize, mode: ColorMode },
    Gallery { page: usize, mode: ColorMode },
    Inaturalist { page: usize },
    WikimediaSearch { query: String, offset: usize },
    WikimediaCategory { category: String, cont: String },
    Pinterest { bookmark: String },
}

#[derive(Debug)]
pub struct FetchOutcome {
    pub hits: Vec<SearchHit>,
    pub total: u64,
    /// Название фактически использованного источника для интерфейса.
    pub provider: String,
    /// Пояснение, если сработал резервный источник.
    pub note: Option<String>,
    /// Курсор следующей порции результатов; None — больше результатов нет.
    pub next: Option<SearchCursor>,
}

#[derive(Default)]
struct FurbooruCache {
    entries: std::collections::VecDeque<(String, Instant, Vec<u8>)>,
    retry_at: Option<Instant>,
}

fn furbooru_bytes(url: &str, limit: u64, timeout_secs: u64) -> Result<Vec<u8>> {
    use std::sync::{LazyLock, Mutex};
    static CACHE: LazyLock<Mutex<FurbooruCache>> = LazyLock::new(Mutex::default);
    const CAPACITY: usize = 32 * 1024 * 1024;
    let now = Instant::now();
    {
        let mut cache = CACHE.lock().unwrap();
        cache.entries.retain(|(_, expiry, _)| *expiry > now);
        if let Some((_, _, body)) = cache.entries.iter().find(|(key, _, _)| key == url) {
            ensure!(body.len() as u64 <= limit, "Ответ Furbooru слишком большой");
            return Ok(body.clone());
        }
        ensure!(
            cache.retry_at.is_none_or(|until| until <= now),
            "Furbooru просит повторить запрос позже"
        );
    }
    let response = match agent(timeout_secs).get(url).call() {
        Ok(response) => response,
        Err(_) => {
            std::thread::sleep(Duration::from_millis(350));
            agent(timeout_secs)
                .get(url)
                .call()
                .context("Нет связи с источником")?
        }
    };
    let status = response.status().as_u16();
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    if matches!(status, 429 | 503) {
        let seconds = header("retry-after")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60);
        CACHE.lock().unwrap().retry_at =
            Instant::now().checked_add(Duration::from_secs(seconds.max(1)));
        bail!("Furbooru временно недоступен ({status})");
    }
    ensure!(status == 200, "Furbooru вернул ошибку {status}");
    let control = header("cache-control").unwrap_or("");
    let age = header("age")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let ttl = if control
        .split(',')
        .any(|v| matches!(v.trim(), "no-store" | "no-cache"))
    {
        0
    } else {
        control
            .split(',')
            .find_map(|v| v.trim().strip_prefix("max-age=")?.parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_sub(age)
            .min(3600)
    };
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut body)?;
    ensure!(
        !body.is_empty() && body.len() as u64 <= limit,
        "Недопустимый размер ответа Furbooru"
    );
    if ttl > 0 && body.len() <= CAPACITY {
        let mut cache = CACHE.lock().unwrap();
        let mut size = cache
            .entries
            .iter()
            .map(|(_, _, bytes)| bytes.len())
            .sum::<usize>();
        while size + body.len() > CAPACITY || cache.entries.len() >= 128 {
            if let Some((_, _, bytes)) = cache.entries.pop_front() {
                size -= bytes.len();
            }
        }
        cache.entries.push_back((
            url.to_owned(),
            Instant::now() + Duration::from_secs(ttl),
            body.clone(),
        ));
    }
    Ok(body)
}

#[derive(Deserialize)]
struct FurbooruPage {
    total: u64,
    images: Vec<FurbooruImage>,
}

#[derive(Deserialize)]
struct FurbooruImage {
    id: u64,
    score: i32,
    #[serde(default)]
    hidden_from_users: bool,
    mime_type: String,
    tags: Vec<String>,
    #[serde(default)]
    source_urls: Vec<String>,
    representations: std::collections::HashMap<String, String>,
}

impl FurbooruImage {
    fn into_hit(self, subject: &str) -> Option<SearchHit> {
        let tags = self.tags;
        if self.hidden_from_users
            || self.score < 25
            || !matches!(
                self.mime_type.as_str(),
                "image/jpeg" | "image/png" | "image/webp"
            )
            || !tags.iter().any(|tag| tag == "safe")
            || !tags.iter().any(|tag| tag == subject)
            || tags.iter().any(|tag| {
                matches!(
                    tag.as_str(),
                    "suggestive"
                        | "questionable"
                        | "explicit"
                        | "nudity"
                        | "partial nudity"
                        | "sexualized"
                        | "fetish"
                        | "sketch"
                        | "ai generated"
                )
            })
        {
            return None;
        }
        let source = self
            .source_urls
            .into_iter()
            .find(|url| url.starts_with("https://"))?;
        let image = |kind: &str| {
            self.representations
                .get(kind)
                .filter(|url| url.starts_with(FURBOORU_CDN))
                .cloned()
        };
        let mut names = tags.iter().filter_map(|tag| tag.strip_prefix("artist:"));
        let name = names.next()?.to_owned();
        let author = std::iter::once(name.as_str())
            .chain(names)
            .collect::<Vec<_>>()
            .join(", ");
        let title = tags
            .iter()
            .find_map(|tag| {
                tag.strip_prefix("oc:")
                    .or_else(|| tag.strip_prefix("character:"))
            })
            .map(|name| shorten(name, 64))
            .unwrap_or_else(|| format!("Иллюстрация Furbooru №{}", self.id));
        Some(SearchHit {
            id: format!("furbooru-{}", self.id),
            attribution: format!("«{title}» — {author}. Оригинал: {source}. Furbooru: https://furbooru.org/images/{}", self.id),
            title, author, license: "Проверьте права у автора".to_owned(), license_url: String::new(),
            source: FURBOORU_PROVIDER.to_owned(), landing_url: source,
            image_url: image("full")?, thumbnail_url: image("medium")?,
            score: 0, palette: Vec::new(), tags, theme: String::new(), theme_score: 0, rank_score: 0,
        })
    }
}

fn furbooru_query(keywords: &str, mode: ColorMode, subject: &str) -> String {
    let style = match mode {
        ColorMode::Scene => "digital painting OR detailed background",
        ColorMode::Object => "simple background OR transparent background OR white background",
    };
    let mut query = format!(
        "safe, {subject}, ({style}), score.gte:25, -nudity, -sexualized, -sketch, -ai generated"
    );
    for word in normalize_keywords(keywords)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(6)
    {
        query.push_str(", ");
        query.push_str(word);
    }
    query
}

fn fetch_furbooru(
    keywords: &str,
    page: usize,
    mode: ColorMode,
    theme_index: usize,
) -> Result<FetchOutcome> {
    const PAGE_SIZE: usize = 24;
    let subject = if is_furry_theme(theme_index) {
        "anthro"
    } else {
        "dragon"
    };
    let query = furbooru_query(keywords, mode, subject);
    let url = format!("https://furbooru.org/api/v1/json/search/images?q={}&per_page={PAGE_SIZE}&page={page}&sf=wilson_score&sd=desc", encode_query(&query));
    let body = furbooru_bytes(&url, MAX_RESPONSE, 8)?;
    let result: FurbooruPage =
        serde_json::from_slice(&body).context("Не удалось разобрать ответ Furbooru")?;
    let more = !result.images.is_empty() && result.total > page.saturating_mul(PAGE_SIZE) as u64;
    Ok(FetchOutcome {
        hits: result
            .images
            .into_iter()
            .filter_map(|image| image.into_hit(subject))
            .collect(),
        total: result.total,
        provider: FURBOORU_PROVIDER.to_owned(),
        note: None,
        next: more.then_some(SearchCursor::Furbooru {
            page: page + 1,
            mode,
        }),
    })
}

#[derive(Deserialize)]
struct E621Post {
    id: u64,
    #[serde(default)]
    rating: String,
    #[serde(default)]
    files: E621Files,
    #[serde(default)]
    tags: E621Tags,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    uploader_name: Option<String>,
}

#[derive(Deserialize, Default)]
struct E621Files {
    #[serde(default)]
    original: E621File,
    #[serde(default)]
    sample: E621File,
    #[serde(default)]
    preview: E621File,
}

#[derive(Deserialize, Default)]
struct E621File {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    jpg: Option<String>,
    #[serde(default)]
    webp: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum E621Tags {
    List(Vec<String>),
    Groups(E621TagGroups),
}

impl Default for E621Tags {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

#[derive(Deserialize, Default)]
struct E621TagGroups {
    #[serde(default)]
    artist: Vec<String>,
    #[serde(default)]
    character: Vec<String>,
    #[serde(default)]
    species: Vec<String>,
    #[serde(default)]
    general: Vec<String>,
    #[serde(default)]
    meta: Vec<String>,
    #[serde(default)]
    copyright: Vec<String>,
}

impl E621Post {
    fn into_hit(self) -> Option<SearchHit> {
        if self.rating != "s" {
            return None;
        }
        let (entries, artists, characters): (Vec<String>, Vec<String>, Vec<String>) =
            match self.tags {
                E621Tags::List(list) => (list.clone(), Vec::new(), Vec::new()),
                E621Tags::Groups(g) => (
                    g.artist
                        .iter()
                        .chain(g.character.iter())
                        .chain(g.species.iter())
                        .chain(g.general.iter())
                        .chain(g.meta.iter())
                        .chain(g.copyright.iter())
                        .cloned()
                        .collect(),
                    g.artist,
                    g.character,
                ),
            };
        let tags: Vec<String> = entries.iter().map(|tag| tag.replace('_', " ")).collect();
        let has = |name: &str| tags.iter().any(|tag| tag == name);
        if has("ai generated")
            || has("sketch")
            || has("unfinished")
            || has("meme")
            || has("young")
            || has("cub")
        {
            return None;
        }
        let cdn_url = |url: &Option<String>| {
            url.as_deref()
                .filter(|u| {
                    u.starts_with(E621_CDN)
                        && (u.ends_with(".jpg") || u.ends_with(".png") || u.ends_with(".webp"))
                })
                .map(str::to_owned)
        };
        let image_url = cdn_url(&self.files.sample.webp)
            .or_else(|| cdn_url(&self.files.sample.jpg))
            .or_else(|| cdn_url(&self.files.sample.url))
            .or_else(|| cdn_url(&self.files.original.url))?;
        let thumbnail_url = cdn_url(&self.files.preview.webp)
            .or_else(|| cdn_url(&self.files.preview.jpg))
            .or_else(|| Some(image_url.clone()))?;
        let author = if !artists.is_empty() {
            artists.join(", ")
        } else {
            self.uploader_name
                .clone()
                .unwrap_or_else(|| "Неизвестный автор".to_string())
        };
        let title = if let Some(name) = characters.first() {
            shorten(&name.replace('_', " "), 64)
        } else {
            format!("Иллюстрация e621 №{}", self.id)
        };
        let landing = self
            .sources
            .iter()
            .find(|url| url.starts_with("https://"))
            .cloned()
            .unwrap_or_else(|| format!("https://e621.net/posts/{}", self.id));
        Some(SearchHit {
            id: format!("e621-{}", self.id),
            attribution: format!(
                "«{title}» — {author}. Оригинал: {landing}. e621: https://e621.net/posts/{}",
                self.id
            ),
            title,
            author,
            license: "Проверьте права у автора".to_owned(),
            license_url: String::new(),
            source: E621_PROVIDER.to_owned(),
            landing_url: landing,
            image_url,
            thumbnail_url,
            score: 0,
            palette: Vec::new(),
            tags,
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        })
    }
}

fn e621_query(keywords: &str, theme_index: usize) -> String {
    let subject = if is_furry_theme(theme_index) {
        "anthro"
    } else {
        "dragon"
    };
    let mut query = format!("rating:s score:>=20 order:score {subject}");
    for word in normalize_keywords(keywords)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(4)
    {
        query.push(' ');
        query.push_str(word);
    }
    query
}

fn fetch_e621(keywords: &str, page: usize, theme_index: usize) -> Result<(Vec<SearchHit>, bool)> {
    const PAGE_SIZE: usize = 24;
    let url = format!(
        "https://e621.net/posts.json?tags={}&limit={PAGE_SIZE}&page={page}",
        encode_query(&e621_query(keywords, theme_index))
    );
    let body = furbooru_bytes(&url, MAX_RESPONSE, 8)?;
    let posts: Vec<E621Post> =
        serde_json::from_slice(&body).context("Не удалось разобрать ответ e621")?;
    let more = posts.len() >= PAGE_SIZE;
    Ok((
        posts.into_iter().filter_map(E621Post::into_hit).collect(),
        more,
    ))
}

#[derive(Deserialize)]
struct DerpiPage {
    #[serde(default)]
    total: u64,
    #[serde(default)]
    images: Vec<DerpiImage>,
}

#[derive(Deserialize)]
struct DerpiImage {
    id: u64,
    #[serde(default)]
    score: i32,
    #[serde(default)]
    hidden_from_users: bool,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    source_urls: Vec<String>,
    #[serde(default)]
    representations: std::collections::HashMap<String, String>,
    #[serde(default)]
    uploader: Option<String>,
}

impl DerpiImage {
    fn into_hit(self, subject: &str) -> Option<SearchHit> {
        let tags = self.tags;
        if self.hidden_from_users
            || self.score < 20
            || !matches!(
                self.mime_type.as_str(),
                "image/jpeg" | "image/png" | "image/webp"
            )
            || !tags.iter().any(|tag| tag == "safe")
            || !tags.iter().any(|tag| tag == subject)
            || tags.iter().any(|tag| {
                matches!(
                    tag.as_str(),
                    "suggestive"
                        | "questionable"
                        | "explicit"
                        | "nudity"
                        | "partial nudity"
                        | "sexualized"
                        | "fetish"
                        | "sketch"
                        | "ai generated"
                        | "ai_generated"
                )
            })
        {
            return None;
        }
        let image = |kind: &str| {
            self.representations
                .get(kind)
                .filter(|url| url.starts_with(DERPI_CDN) && url.starts_with("https://"))
                .cloned()
        };
        let image_url = image("full").or_else(|| image("large"))?;
        let thumbnail_url = image("thumb")
            .or_else(|| image("small"))
            .or_else(|| image("medium"))
            .unwrap_or_else(|| image_url.clone());
        let mut names = tags.iter().filter_map(|tag| tag.strip_prefix("artist:"));
        let author = names.next().map(str::to_owned).unwrap_or_else(|| {
            self.uploader
                .clone()
                .unwrap_or_else(|| "Неизвестный автор".to_string())
        });
        let title = tags
            .iter()
            .find_map(|tag| tag.strip_prefix("oc:"))
            .map(|name| shorten(name, 64))
            .unwrap_or_else(|| format!("Иллюстрация Derpibooru №{}", self.id));
        let page_url = format!("https://derpibooru.org/images/{}", self.id);
        let landing = self
            .source_urls
            .into_iter()
            .find(|url| url.starts_with("https://"))
            .unwrap_or_else(|| page_url.clone());
        let display_tags: Vec<String> = tags
            .iter()
            .filter(|tag| !tag.starts_with("artist:"))
            .take(24)
            .cloned()
            .collect();
        Some(SearchHit {
            id: format!("derpi-{}", self.id),
            attribution: format!(
                "«{title}» — {author}. Оригинал: {landing}. Derpibooru: {page_url}"
            ),
            title,
            author,
            license: "Проверьте права у автора".to_owned(),
            license_url: String::new(),
            source: DERPI_PROVIDER.to_owned(),
            landing_url: landing,
            image_url,
            thumbnail_url,
            score: 0,
            palette: Vec::new(),
            tags: display_tags,
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        })
    }
}

fn derpi_query(keywords: &str, theme_index: usize) -> String {
    let subject = if is_furry_theme(theme_index) {
        "anthro"
    } else {
        "dragon"
    };
    let mut query = format!("{subject} AND safe AND score.gt:20");
    for word in normalize_keywords(keywords)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(4)
    {
        query.push_str(&format!(" AND {word}"));
    }
    query
}

fn fetch_derpi(keywords: &str, page: usize, theme_index: usize) -> Result<(Vec<SearchHit>, bool)> {
    const PAGE_SIZE: usize = 24;
    let subject = if is_furry_theme(theme_index) {
        "anthro"
    } else {
        "dragon"
    };
    let url = format!(
        "https://derpibooru.org/api/v1/json/search/images?q={}&per_page={PAGE_SIZE}&page={page}&sf=score&sd=desc",
        encode_query(&derpi_query(keywords, theme_index))
    );
    let body = furbooru_bytes(&url, MAX_RESPONSE, 8)?;
    let result: DerpiPage =
        serde_json::from_slice(&body).context("Не удалось разобрать ответ Derpibooru")?;
    let more = !result.images.is_empty() && result.total > page.saturating_mul(PAGE_SIZE) as u64;
    Ok((
        result
            .images
            .into_iter()
            .filter_map(|image| image.into_hit(subject))
            .collect(),
        more,
    ))
}

/// Собирает одну порцию из галерей Furbooru, e621 и Derpibooru.
fn fetch_gallery_page(
    keywords: &str,
    page: usize,
    mode: ColorMode,
    theme_index: usize,
) -> Result<FetchOutcome> {
    let (furbooru, e621, derpi) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            fetch_furbooru(keywords, page, mode, theme_index).map(|o| (o.hits, o.next.is_some()))
        });
        let b = scope.spawn(|| fetch_e621(keywords, page, theme_index));
        let c = scope.spawn(|| fetch_derpi(keywords, page, theme_index));
        (
            a.join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Furbooru: сбой потока"))),
            b.join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("e621: сбой потока"))),
            c.join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Derpibooru: сбой потока"))),
        )
    });
    let mut lists: Vec<std::collections::VecDeque<SearchHit>> = Vec::new();
    let mut total = 0u64;
    let mut more = false;
    let mut providers = Vec::new();
    let mut errors = Vec::new();
    for (name, result) in [
        (FURBOORU_PROVIDER, furbooru),
        (E621_PROVIDER, e621),
        (DERPI_PROVIDER, derpi),
    ] {
        match result {
            Ok((list, has_more)) => {
                if !list.is_empty() {
                    providers.push(name);
                }
                total = total.saturating_add(list.len() as u64);
                more |= has_more;
                lists.push(list.into());
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    // Чередуем источники, чтобы при лимите на проверку превью ни один сайт не вытеснял остальные.
    let mut hits = Vec::new();
    loop {
        let mut added = false;
        for list in &mut lists {
            if let Some(hit) = list.pop_front() {
                hits.push(hit);
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    let provider = if providers.is_empty() {
        GALLERY_PROVIDERS.to_string()
    } else {
        providers.join(" · ")
    };
    let note = (!errors.is_empty())
        .then(|| format!("Часть источников недоступна ({}).", errors.join("; ")));
    let next = (more && !hits.is_empty()).then_some(SearchCursor::Gallery {
        page: page + 1,
        mode,
    });
    Ok(FetchOutcome {
        hits,
        total,
        provider,
        note,
        next,
    })
}

#[derive(Deserialize)]
struct CommonsResponse {
    #[serde(default)]
    query: Option<CommonsQuery>,
    #[serde(default)]
    error: Option<CommonsError>,
    #[serde(default, rename = "continue")]
    continue_: Option<CommonsContinue>,
}

#[derive(Deserialize, Default)]
struct CommonsContinue {
    #[serde(default)]
    gsroffset: Option<usize>,
    #[serde(default)]
    gcmcontinue: Option<String>,
}

struct ParsedCommons {
    hits: Vec<SearchHit>,
    total: u64,
    gsroffset: Option<usize>,
    gcmcontinue: Option<String>,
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

fn parse_commons_page(body: &str) -> Result<ParsedCommons> {
    let r: CommonsResponse =
        serde_json::from_str(body).context("Не удалось разобрать ответ Wikimedia Commons")?;
    let cont = r.continue_.unwrap_or_default();
    let Some(q) = r.query else {
        if let Some(err) = r.error {
            let code = err.code.unwrap_or_default();
            let info = err.info.unwrap_or_default();
            if code.contains("too-busy") || info.to_lowercase().contains("too busy") {
                bail!("поиск временно перегружен, повторите позже или выберите другую тему");
            }
            bail!("ошибка API: {}", if info.is_empty() { code } else { info });
        }
        return Ok(ParsedCommons {
            hits: Vec::new(),
            total: 0,
            gsroffset: None,
            gcmcontinue: None,
        });
    };
    let mut pages: Vec<(String, CommonsPage)> = q.pages.into_iter().collect();
    pages.sort_by_key(|(_, p)| p.index);
    let total = pages.len() as u64;
    let mut hits = Vec::new();
    for (page_id, page) in pages {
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
            "Лицензия не указана — проверьте источник".to_string()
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
        let attribution = format!("«{title}» — {author}, {license}. Источник: {landing}");
        hits.push(SearchHit {
            id: format!("commons-{page_id}"),
            title,
            author,
            license,
            license_url,
            source: COMMONS_PROVIDER.to_string(),
            landing_url: landing,
            image_url,
            thumbnail_url: thumb_url,
            attribution,
            score: 0,
            palette: Vec::new(),
            tags,
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        });
    }
    Ok(ParsedCommons {
        hits,
        total,
        gsroffset: cont.gsroffset,
        gcmcontinue: cont.gcmcontinue,
    })
}

#[cfg(test)]
fn parse_wikimedia(body: &str) -> Result<(Vec<SearchHit>, u64)> {
    let p = parse_commons_page(body)?;
    Ok((p.hits, p.total))
}

/// Надёжный резерв Wikimedia Commons без поискового индекса: файлы из тематической категории.
fn fetch_commons_category(
    category: &str,
    cont: Option<&str>,
) -> Result<(Vec<SearchHit>, u64, Option<String>)> {
    let title = format!("Category:{category}");
    let page_size = if category == FURRY_GALLERY { 32 } else { 16 };
    let mut url = format!(
        "{COMMONS_API}?action=query&format=json&generator=categorymembers&gcmtitle={}&gcmtype=file&gcmlimit={page_size}&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiurlwidth=480",
        encode_query(&title)
    );
    if let Some(c) = cont.filter(|c| !c.is_empty()) {
        url.push_str(&format!(
            "&gcmcontinue={}&continue=gcmcontinue%7C%7C",
            encode_query(c)
        ));
    }
    let r = agent(8)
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
    let mut p = parse_commons_page(&body)?;
    // Участие в запрошенной категории известно даже при сокращённом списке тегов.
    let tag = category.replace('_', " ");
    for hit in &mut p.hits {
        if !hit.tags.contains(&tag) {
            hit.tags.push(tag.clone());
        }
    }
    Ok((p.hits, p.total, p.gcmcontinue))
}

fn fetch_furry_gallery(
    keywords: &str,
    theme_index: usize,
    mut cursor: Option<String>,
    is_current: impl Fn() -> bool,
) -> Result<FetchOutcome> {
    let keywords = normalize_keywords(keywords);
    let mut hits = Vec::new();
    let mut total = 0;
    for _ in 0..4 {
        ensure!(is_current(), "Поиск отменён");
        let (page, count, next) = fetch_commons_category(FURRY_GALLERY, cursor.as_deref())?;
        hits = page
            .into_iter()
            .filter(|hit| {
                furry_gallery_matches(hit, &keywords)
                    && text_reject_reason(
                        theme_index,
                        &hit.title,
                        &hit.tags,
                        &hit.author,
                        &hit.source,
                    )
                    .is_none()
            })
            .collect();
        total += count;
        cursor = next.filter(|next| Some(next) != cursor.as_ref());
        if !hits.is_empty() || cursor.is_none() {
            break;
        }
    }
    Ok(FetchOutcome {
        hits,
        total,
        provider: COMMONS_PROVIDER.to_owned(),
        note: None,
        next: cursor.map(|cont| SearchCursor::WikimediaCategory {
            category: FURRY_GALLERY.to_owned(),
            cont,
        }),
    })
}

fn commons_category_for(theme_id: &str) -> Option<&'static str> {
    Some(match theme_id {
        "animals" => "Animal_art",
        "characters" => "Character_design",
        "art" => "Digital_art",
        "birds" => "Birds_in_art",
        "cats" => "Cats_in_art",
        "dogs" => "Dogs_in_art",
        "dragons" => "Drawings_of_dragons",
        "nature" => "Botanical_illustrations",
        _ => return None,
    })
}

fn fetch_commons_search(
    query: &str,
    offset: usize,
) -> Result<(Vec<SearchHit>, u64, Option<usize>)> {
    let q = format!("{} filetype:bitmap", query.trim());
    let mut url = format!(
        "{COMMONS_API}?action=query&format=json&generator=search&gsrsearch={}&gsrnamespace=6&gsrlimit=16&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiurlwidth=480&origin=*",
        encode_query(&q)
    );
    if offset > 0 {
        url.push_str(&format!("&gsroffset={offset}"));
    }
    let r = agent(8)
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| anyhow::anyhow!("Wikimedia Commons не ответил вовремя"))?;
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
    let p = parse_commons_page(&body)?;
    Ok((p.hits, p.total, p.gsroffset))
}

/// Первая страница резервного поиска Wikimedia Commons: не больше двух
/// поисковых запросов и одной категории, чтобы не ждать минутами.
fn fetch_wikimedia_first(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    is_current: impl Fn() -> bool,
) -> Result<FetchOutcome> {
    ensure!(is_current(), "Поиск отменён");
    let theme = theme_by_index(theme_index);
    let kw = normalize_keywords(keywords);
    // С2: при уточняющих ключевых словах сначала ищем по ним, а не по общей категории.
    // Категория остаётся быстрым резервом при пустых ключевых словах или после поиска.
    if kw.is_empty() {
        if let Some(cat) = commons_category_for(theme.id) {
            if let Ok((hits, total, next_cont)) = fetch_commons_category(cat, None) {
                if !hits.is_empty() {
                    let next = next_cont.map(|cont| SearchCursor::WikimediaCategory {
                        category: cat.to_string(),
                        cont,
                    });
                    return Ok(FetchOutcome {
                        hits,
                        total,
                        provider: "Wikimedia Commons".to_string(),
                        note: None,
                        next,
                    });
                }
            }
        }
    }
    let join = |base: &str| {
        let mut q = base.to_string();
        if !kw.is_empty() {
            q.push(' ');
            q.push_str(&kw);
        }
        q
    };
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |q: String| {
        if !q.trim().is_empty() && !candidates.iter().any(|c| c == &q) {
            candidates.push(q);
        }
    };
    if theme_index == 0 {
        let base = palette_color_words(colors, 2).join(" ");
        push(join(&base));
    } else {
        push(join(theme.query));
        let broad = match theme.id {
            "animals" => "animal",
            "characters" => "character",
            "art" => "digital art",
            "birds" => "bird",
            "cats" => "cat",
            "dogs" => "dog",
            "dragons" => "dragon illustration",
            "insects" => "insect",
            "sea" => "sea life",
            "nature" => "botanical",
            _ => theme.query,
        };
        push(join(broad));
    }
    candidates.truncate(2);
    let mut last_err: Option<anyhow::Error> = None;
    for q in candidates {
        ensure!(is_current(), "Поиск отменён");
        match fetch_commons_search(&q, 0) {
            Ok((hits, total, next_offset)) if !hits.is_empty() => {
                let next = next_offset.map(|offset| SearchCursor::WikimediaSearch {
                    query: q.clone(),
                    offset,
                });
                return Ok(FetchOutcome {
                    hits,
                    total,
                    provider: "Wikimedia Commons".to_string(),
                    note: None,
                    next,
                });
            }
            Ok(_) => {}
            Err(e) => last_err = Some(e),
        }
    }
    ensure!(is_current(), "Поиск отменён");
    if let Some(cat) = commons_category_for(theme.id).filter(|_| !kw.is_empty()) {
        if let Ok((hits, total, next_cont)) = fetch_commons_category(cat, None) {
            if !hits.is_empty() {
                let next = next_cont.map(|cont| SearchCursor::WikimediaCategory {
                    category: cat.to_string(),
                    cont,
                });
                return Ok(FetchOutcome {
                    hits,
                    total,
                    provider: "Wikimedia Commons".to_string(),
                    note: Some(
                        "Поиск по уточняющим словам не дал результатов — показана тематическая категория Wikimedia Commons."
                            .into(),
                    ),
                    next,
                });
            }
        }
    }
    if let Some(e) = last_err {
        Err(e)
    } else {
        Ok(FetchOutcome {
            hits: Vec::new(),
            total: 0,
            provider: "Wikimedia Commons".to_string(),
            note: None,
            next: None,
        })
    }
}
/// Первая страница поиска: Openverse, при дневном лимите/пустой выдаче — Wikimedia Commons.
pub fn fetch_first_page(
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    mode: ColorMode,
    is_current: impl Fn() -> bool,
) -> Result<FetchOutcome> {
    ensure!(is_current(), "Поиск отменён");
    if uses_inaturalist(theme_index) {
        return inaturalist::fetch(keywords, 1, theme_by_index(theme_index).id == "sea");
    }
    if uses_furbooru(theme_index) {
        let note = match fetch_gallery_page(keywords, 1, mode, theme_index) {
            Ok(page) if !page.hits.is_empty() || page.next.is_some() => return Ok(page),
            Ok(page) => page
                .note
                .unwrap_or_else(|| "В галереях Furbooru, e621 и Derpibooru ничего не найдено. Проверили резерв Wikimedia Commons.".to_string()),
            Err(_) => "Галереи Furbooru, e621 и Derpibooru недоступны. Проверили резерв Wikimedia Commons.".to_string(),
        };
        let mut reserve = if is_furry_theme(theme_index) {
            fetch_furry_gallery(keywords, theme_index, None, is_current)
        } else {
            fetch_wikimedia_first(colors, keywords, theme_index, is_current)
        }
        .with_context(|| note.clone())?;
        reserve.note = Some(format!("{note} [резерв]"));
        return Ok(reserve);
    }
    let reason = match fetch_openverse_page(colors, keywords, theme_index, 1) {
        Ok((hits, total, more)) if !hits.is_empty() => {
            return Ok(FetchOutcome {
                hits,
                total,
                provider: "Openverse".to_string(),
                note: None,
                next: more.then_some(SearchCursor::Openverse { page: 2 }),
            })
        }
        Ok(_) => "Openverse не дал результатов.",
        Err(e) if e.to_string().contains("ограничил частоту") => {
            "Openverse ограничил частоту запросов."
        }
        Err(e) => return Err(e),
    };
    let mut reserve = fetch_wikimedia_first(colors, keywords, theme_index, is_current)
        .map_err(|e| anyhow::anyhow!("{reason} Резерв Wikimedia Commons: {e:#}"))?;
    let detail = reserve
        .note
        .as_deref()
        .unwrap_or("Проверили резерв Wikimedia Commons.");
    reserve.note = Some(format!("{reason} {detail}"));
    Ok(reserve)
}

/// Следующая страница по курсору (Openverse page, Wikimedia offset/continue, Pinterest bookmark).
pub fn fetch_next_page(
    cursor: &SearchCursor,
    token: Option<&str>,
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    is_current: impl Fn() -> bool,
) -> Result<FetchOutcome> {
    ensure!(is_current(), "Поиск отменён");
    match cursor {
        SearchCursor::Inaturalist { page } => inaturalist::fetch(keywords, *page, theme_by_index(theme_index).id == "sea"),
        SearchCursor::Furbooru { page, mode } => fetch_furbooru(keywords, *page, *mode, theme_index),
        SearchCursor::Gallery { page, mode } => {
            fetch_gallery_page(keywords, *page, *mode, theme_index)
        }
        SearchCursor::Openverse { page } => match fetch_openverse_page(colors, keywords, theme_index, *page) {
            Ok((hits, total, more)) => Ok(FetchOutcome {
                hits,
                total,
                provider: "Openverse".to_string(),
                note: None,
                next: more.then_some(SearchCursor::Openverse { page: page + 1 }),
            }),
            Err(e) if e.to_string().contains("ограничил частоту") => bail!(
                "Openverse ограничил частоту — следующая порция недоступна. Нажмите «Найти» заново: сработает резерв Wikimedia Commons."
            ),
            Err(e) => Err(e),
        },
        SearchCursor::WikimediaSearch { query, offset } => {
            let (hits, total, next_offset) = fetch_commons_search(query, *offset)?;
            Ok(FetchOutcome {
                hits,
                total,
                provider: "Wikimedia Commons".to_string(),
                note: None,
                next: next_offset.map(|offset| SearchCursor::WikimediaSearch {
                    query: query.clone(),
                    offset,
                }),
            })
        }
        SearchCursor::WikimediaCategory { category, cont } => {
            if category == FURRY_GALLERY {
                return fetch_furry_gallery(keywords, theme_index, Some(cont.clone()), is_current);
            }
            let (hits, total, next_cont) = fetch_commons_category(category, Some(cont))?;
            Ok(FetchOutcome {
                hits,
                total,
                provider: "Wikimedia Commons".to_string(),
                note: None,
                next: next_cont.map(|cont| SearchCursor::WikimediaCategory {
                    category: category.clone(),
                    cont,
                }),
            })
        }
        SearchCursor::Pinterest { bookmark } => {
            let Some(token) = token else {
                bail!("Не задан токен Pinterest API");
            };
            let (hits, total, next_bookmark) = fetch_pinterest_page(
                token,
                colors,
                keywords,
                theme_index,
                Some(bookmark.as_str()),
            )?;
            Ok(FetchOutcome {
                hits,
                total,
                provider: "Pinterest".to_string(),
                note: None,
                next: next_bookmark.map(|bookmark| SearchCursor::Pinterest { bookmark }),
            })
        }
    }
}

/// Официальный постраничный поиск Pinterest (bookmark) с таймаутом 10 с.
pub fn fetch_pinterest_page(
    token: &str,
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
    bookmark: Option<&str>,
) -> Result<(Vec<SearchHit>, u64, Option<String>)> {
    let token = token.trim();
    if token.is_empty() {
        bail!("Не задан токен Pinterest API");
    }
    // С1: /v5/search/pins ищет пины аккаунта; page_size в спецификации не указан.
    let mut url = format!(
        "https://api.pinterest.com/v5/search/pins?query={}",
        encode_query(&build_search_query(colors, keywords, theme_index, true))
    );
    if let Some(b) = bookmark.filter(|b| !b.is_empty()) {
        url.push_str(&format!("&bookmark={}", encode_query(b)));
    }
    let r = agent(10)
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/json")
        .call()
        .map_err(|_| anyhow::anyhow!("Pinterest API не ответил вовремя. Проверьте интернет."))?;
    let status = r.status().as_u16();
    if status == 401 {
        bail!("Pinterest отклонил токен (ошибка 401). Проверьте токен и срок его действия.");
    }
    if status == 403 {
        bail!(
            "Pinterest запретил доступ (ошибка 403). У приложения может не быть права pins:read или доступа к поиску пинов аккаунта."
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
    parse_pinterest_page(&body)
}

pub fn fetch_pinterest_first(
    token: &str,
    colors: &[Rgb],
    keywords: &str,
    theme_index: usize,
) -> Result<FetchOutcome> {
    let (hits, total, bookmark) = fetch_pinterest_page(token, colors, keywords, theme_index, None)?;
    Ok(FetchOutcome {
        hits,
        total,
        provider: "Pinterest".to_string(),
        note: None,
        next: bookmark.map(|bookmark| SearchCursor::Pinterest { bookmark }),
    })
}

/// Сравниваем две страницы до сортировки. У Pinterest размер страницы не задан,
/// а резерв «Фурри» уже перебирает несколько страниц категории по словам.
pub fn gather_candidates(
    mut page: FetchOutcome,
    previous: Option<&SearchCursor>,
    fetch: impl FnOnce(&SearchCursor) -> Result<FetchOutcome>,
) -> FetchOutcome {
    let Some(cursor) = page.next.as_ref() else {
        return page;
    };
    if Some(cursor) == previous {
        page.next = None;
        return page;
    }
    if matches!(
        cursor,
        SearchCursor::Pinterest { .. } | SearchCursor::Inaturalist { .. }
    ) || matches!(cursor, SearchCursor::WikimediaCategory { category, .. } if category == FURRY_GALLERY)
    {
        return page;
    }
    match fetch(cursor) {
        Ok(other) => {
            if page.provider == COMMONS_PROVIDER {
                page.total += other.total;
            } else {
                page.total = page.total.max(other.total);
            }
            page.hits.extend(other.hits);
            page.next = other
                .next
                .filter(|next| next != cursor && Some(next) != previous);
        }
        Err(_) => {
            // Не теряем первую страницу и оставляем курсор для повтора по кнопке.
            let note = page.note.get_or_insert_default();
            if !note.is_empty() {
                note.push(' ');
            }
            note.push_str("Вторая страница недоступна. Повторите через «Показать ещё».");
        }
    }
    page
}

/// Убирает дубликаты по id и ссылкам (при склейке страниц).
pub fn dedupe_hits(hits: &mut Vec<SearchHit>) {
    let mut ids = std::collections::HashSet::new();
    let mut urls = std::collections::HashSet::new();
    let mut images = std::collections::HashSet::new();
    hits.retain(|h| {
        let id_ok = h.id.is_empty() || ids.insert(h.id.clone());
        let url_ok = h.landing_url.is_empty() || urls.insert(h.landing_url.clone());
        let image_ok = h.image_url.is_empty() || images.insert(h.image_url.clone());
        id_ok && url_ok && image_ok
    });
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furbooru_modes_request_different_backgrounds_with_same_safety_filter() {
        let object = furbooru_query("лиса", ColorMode::Object, "anthro");
        let scene = furbooru_query("лиса", ColorMode::Scene, "anthro");
        assert!(
            object.contains("transparent background") && !object.contains("detailed background")
        );
        assert!(scene.contains("detailed background"));
        for query in [object, scene] {
            assert!(query.starts_with("safe, anthro, "));
            assert!(query.contains("score.gte:25"));
            assert!(query.ends_with(", fox"));
        }
    }

    #[test]
    fn furbooru_requires_safe_rating_artist_original_and_catalog_cdn() {
        let json = r#"{"id":7,"score":63,"mime_type":"image/png",
            "tags":["safe","anthro","artist:example","oc:test character"],
            "source_urls":["https://example.com/art/7"],
            "representations":{"full":"https://furrycdn.org/img/view/7.png",
              "medium":"https://furrycdn.org/img/7/medium.png"}}"#;
        let parse = |text: &str| {
            serde_json::from_str::<FurbooruImage>(text)
                .unwrap()
                .into_hit("anthro")
        };
        let hit = parse(json).unwrap();
        assert_eq!(hit.author, "example");
        assert_eq!(hit.landing_url, "https://example.com/art/7");
        assert!(is_furry_gallery_hit(&hit));
        assert!(parse(&json.replace("safe", "explicit")).is_none());
        assert!(parse(&json.replace("artist:example", "uploader")).is_none());
        assert!(parse(&json.replace("https://example.com", "http://example.com")).is_none());
        assert!(parse(&json.replace("furrycdn.org", "furrycdn.org.example.com")).is_none());
    }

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
        let pin = pinterest_search_url(&cs, "", 0);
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
        assert_eq!(hit.license, "Условия Pinterest — проверьте источник");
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
    fn furry_theme_rejects_generic_anthropomorphism() {
        let furry = THEMES.iter().position(|t| t.id == "furry").unwrap();
        for title in [
            "Anthropomorphic Kazoo Cartoon Character Illustration",
            "Anthropomorphic Popcorn Bucket Cartoon Character",
            "Nacre plate with anthropomorphic animals",
            "Anthropomorphic Bird Figure MET",
        ] {
            assert_eq!(theme_match(furry, title, &[], "").0, 0, "{title}");
        }
        assert!(theme_match(furry, "Feline fursona reference sheet", &[], "").0 > 0);
    }

    #[test]
    fn furry_gallery_accepts_character_sheets_and_matches_local_keywords() {
        let body = r#"{"query":{"pages":{"42":{"title":"File:AR-angel72-cA.png","imageinfo":[{
          "mime":"image/png","url":"https://upload.wikimedia.org/file.png",
          "descriptionurl":"https://commons.wikimedia.org/wiki/File:AR-angel72-cA.png",
          "extmetadata":{"Categories":{"value":"Anthropomorphic foxes|Art with white background|Furry in art"}}
        }]}}}}"#;
        let (mut hits, _) = parse_wikimedia(body).unwrap();
        let hit = &hits[0];
        assert!(furry_gallery_matches(hit, &normalize_keywords("лиса")));
        assert!(!furry_gallery_matches(hit, &normalize_keywords("дракон")));
        let mut advert = hit.clone();
        advert.title = "Advert for Malmö University with anthro-animals".to_owned();
        assert!(!furry_gallery_matches(&advert, ""));
        let furry = THEMES.iter().position(|t| t.id == "furry").unwrap();
        assert_eq!(prepare_themed_hits(&mut hits, furry), 1);
        assert!(is_furry_gallery_hit(&hits[0]));
    }

    #[test]
    fn furry_gallery_scoring_ignores_white_paper_but_rejects_mismatched_art() {
        let target = sample_colors();
        let mut sheet = image::RgbaImage::from_pixel(400, 300, image::Rgba([255; 4]));
        for (x, y, p) in sheet.enumerate_pixels_mut() {
            if (60..150).contains(&y) {
                let c = target[(x / 134) as usize];
                *p = image::Rgba([c.r, c.g, c.b, 255]);
            }
        }
        let (matching, _) = analyze_reference(&sheet, &target, ColorMode::Object).unwrap();
        assert!(matching.match_score >= 95, "{matching:?}");
        assert!(image_reject_reason(&matching, &target, true).is_none());
        let only_one_color = assess_image(
            &image::RgbaImage::from_pixel(400, 300, image::Rgba([230, 40, 40, 255])),
            &target,
            &target,
        );
        assert_eq!(
            image_reject_reason(&only_one_color, &target, true),
            Some("слабое совпадение с палитрой")
        );
        for (x, y, p) in sheet.enumerate_pixels_mut() {
            if (60..150).contains(&y) && x > 10 {
                *p = image::Rgba([90, 75, 120, 255]);
            }
        }
        let (mismatch, _) = analyze_reference(&sheet, &target, ColorMode::Object).unwrap();
        assert!(mismatch.match_score < 40, "{mismatch:?}");
        assert!(image_reject_reason(&mismatch, &target, true).is_some());
    }

    #[test]
    fn text_filters_reject_memes_icons_pelts_and_allow_character_art() {
        let furry = THEMES.iter().position(|t| t.id == "furry").unwrap();
        for bad in [
            "Fox meme funny",
            "Furry icon 256x256",
            "White fox pelt animal hide",
            "Seamless fur texture",
            "Anthropomorphic logo",
            "White background sticker",
            "Taxidermy fox rug",
            "Stock photo of a wolf",
        ] {
            assert!(
                text_reject_reason(furry, bad, &[], "author", "flickr").is_some(),
                "should reject: {bad}"
            );
        }
        for good in [
            "Furry character design ref sheet",
            "Anthro fox portrait",
            "Original character reference — fursona",
        ] {
            assert!(
                text_reject_reason(
                    furry,
                    good,
                    &["furry".into(), "character".into(), "oc".into()],
                    "artist",
                    "flickr"
                )
                .is_none(),
                "should allow: {good}"
            );
        }
        assert!(text_reject_reason(0, "Funny meme face", &[], "", "").is_some());
        assert!(text_reject_reason(0, "Red fox portrait", &["fox".into()], "", "").is_none());
    }

    #[test]
    fn roles_use_visible_pixels_and_preserve_theme_priority() {
        let red = Rgb::new(220, 20, 20);
        let blue = Rgb::new(30, 40, 220);
        let prefs = Preferences {
            required: Some(red),
            accent: Some(blue),
            balance: 0,
        };
        let mut img = image::RgbaImage::from_fn(320, 240, |x, _| {
            if x < 200 {
                image::Rgba([220, 20, 20, 255])
            } else {
                image::Rgba([40, 200, 40, 255])
            }
        });
        let score = |img: &image::RgbaImage, p| {
            analyze_with_preferences(img, &[red, blue], ColorMode::Scene, p)
                .unwrap()
                .0
        };
        let old = score(&img, prefs);
        assert!(image_reject_reason(&old, &[red, blue], false).is_none());
        assert!(
            score(
                &img,
                Preferences {
                    required: Some(blue),
                    ..Default::default()
                }
            )
            .missing_required
        );
        for (x, _, p) in img.enumerate_pixels_mut() {
            if x >= 312 {
                *p = image::Rgba([30, 40, 220, 255]);
            }
        }
        assert!(score(&img, prefs).match_score > old.match_score);
        assert!(
            Preferences {
                balance: -1,
                ..prefs
            }
            .rank(50, 90, 1)
                > prefs.rank(50, 90, 1)
        );
        assert_eq!(prefs.rank(50, 90, 0), 50);
    }

    #[test]
    fn image_quality_rejects_white_tiny_and_mono_and_rewards_palette_coverage() {
        use image::{Rgba, RgbaImage};
        let target = sample_colors();
        let palette = target.clone();
        let white = RgbaImage::from_pixel(320, 240, Rgba([250, 250, 250, 255]));
        let qw = assess_image(&white, &target, &palette);
        assert!(qw.white_fraction > 0.9);
        assert!(image_reject_reason(&qw, &target, false).is_some());

        let gray = RgbaImage::from_pixel(320, 240, Rgba([128, 128, 128, 255]));
        let qg = assess_image(&gray, &target, &palette);
        assert!(image_reject_reason(&qg, &target, false).is_some());

        let tiny = RgbaImage::from_pixel(64, 64, Rgba([230, 40, 40, 255]));
        let qt = assess_image(&tiny, &target, &palette);
        assert!(image_reject_reason(&qt, &target, false).is_some());

        let mut colorful = RgbaImage::new(320, 200);
        for (x, _y, p) in colorful.enumerate_pixels_mut() {
            let c = match x / 106 {
                0 => [230, 40, 40, 255],
                1 => [40, 180, 50, 255],
                _ => [40, 70, 220, 255],
            };
            *p = Rgba(c);
        }
        let qc = assess_image(&colorful, &target, &palette);
        assert!(image_reject_reason(&qc, &target, false).is_none(), "{qc:?}");
        assert!(qc.target_coverage > 0.8);
        assert!(qc.match_score >= 80, "{qc:?}");
    }

    #[test]
    fn bright_background_does_not_count_as_the_objects_color() {
        let target = [Rgb::new(230, 40, 40)];
        let img = image::RgbaImage::from_fn(400, 300, |x, y| {
            image::Rgba(if (90..310).contains(&x) && (60..240).contains(&y) {
                if x < 200 {
                    [20, 50, 180, 255]
                } else {
                    [20, 180, 50, 255]
                }
            } else {
                [230, 40, 40, 255]
            })
        });
        let (scene, _) = analyze_reference(&img, &target, ColorMode::Scene).unwrap();
        let (object, palette) = analyze_reference(&img, &target, ColorMode::Object).unwrap();
        assert!(scene.match_score > 75 && image_reject_reason(&scene, &target, false).is_none());
        assert_eq!(object.match_score, 0);
        assert!(image_reject_reason(&object, &target, true).is_some());
        assert!(palette.iter().all(|c| c.r < 50));
    }

    #[test]
    fn transparent_pixels_never_contribute_and_one_of_three_colors_is_insufficient() {
        let target = sample_colors();
        let mut img = image::RgbaImage::from_fn(360, 300, |x, y| {
            if (60..300).contains(&x) && (60..240).contains(&y) {
                let c = target[((x - 60) / 80) as usize];
                image::Rgba([c.r, c.g, c.b, 255])
            } else {
                image::Rgba([255, 0, 255, 0])
            }
        });
        for mode in [ColorMode::Object, ColorMode::Scene] {
            let (q, palette) = analyze_reference(&img, &target, mode).unwrap();
            assert_eq!(q.match_score, 100);
            assert_eq!(palette.len(), 3);
            assert!(image_reject_reason(&q, &target, false).is_none());
        }
        for (x, _, p) in img.enumerate_pixels_mut() {
            if p[3] != 0 && x > 139 {
                *p = image::Rgba([24, 24, 24, 255]);
            }
        }
        let (q, _) = analyze_reference(&img, &target, ColorMode::Object).unwrap();
        assert_eq!(q.matching_colors, 1);
        assert_eq!(
            image_reject_reason(&q, &target, true),
            Some("слабое совпадение с палитрой")
        );
    }

    #[test]
    fn ambiguous_mask_never_falls_back_to_scene_matching() {
        let target = sample_colors();
        let stripes = image::RgbaImage::from_fn(360, 300, |x, _| {
            let c = target[(x / 120) as usize];
            image::Rgba([c.r, c.g, c.b, 255])
        });
        assert_eq!(
            analyze_reference(&stripes, &target, ColorMode::Scene)
                .unwrap()
                .0
                .match_score,
            100
        );
        let gradient = image::RgbaImage::from_fn(360, 300, |x, y| {
            let gray = 255 - x.min(359 - x).min(y).min(299 - y) as u8;
            image::Rgba([gray, gray, gray, 255])
        });
        for img in [stripes, gradient, image::RgbaImage::new(360, 300)] {
            assert_eq!(
                analyze_reference(&img, &target, ColorMode::Object).unwrap_err(),
                NO_OBJECT
            );
        }
    }

    #[test]
    fn batch_uses_two_pages_and_keeps_retry_cursor_on_failure() {
        let cursor = |page| SearchCursor::Furbooru {
            page,
            mode: ColorMode::Object,
        };
        let page = |n: usize| FetchOutcome {
            hits: vec![make_hit(
                &n.to_string(),
                &format!("https://example.org/{n}"),
            )],
            provider: FURBOORU_PROVIDER.into(),
            total: 70,
            note: None,
            next: Some(cursor(n + 1)),
        };
        let result = gather_candidates(page(1), None, |c| {
            assert_eq!(*c, cursor(2));
            Ok(page(2))
        });
        assert_eq!(result.hits.len(), 2);
        assert_eq!(result.next, Some(cursor(3)));
        assert_eq!(result.total, 70);
        let result = gather_candidates(page(3), Some(&cursor(3)), |_| bail!("timeout"));
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.next, Some(cursor(4)));
        assert!(result.note.is_some());
        let stalled = gather_candidates(page(3), Some(&cursor(4)), |_| panic!("repeated cursor"));
        assert!(stalled.next.is_none());
    }

    #[test]
    fn topical_candidates_include_isolated_insects_but_not_just_wings() {
        let insects = THEMES.iter().position(|t| t.id == "insects").unwrap();
        assert_eq!(
            normalize_keywords("жук стрекоза пчела"),
            "beetle dragonfly bee"
        );
        assert!(theme_match(insects, "Butterflies on white background", &[], "").0 > 0);
        assert_eq!(theme_match(insects, "Bird wings", &[], "").0, 0);
        assert!(
            text_reject_reason(insects, "Beetle isolated on white background", &[], "", "")
                .is_none()
        );
    }

    #[test]
    fn pagination_cursors_and_dedupe_work() {
        let cs = sample_colors();
        let url2 = search_url_page(&cs, "лес", 0, 16, 2);
        assert!(url2.contains("page=2"));
        assert!(url2.contains("page_size=16"));
        let body = r#"{
            "continue": {"gsroffset": 16},
            "query": {"pages": {"1": {"index": 1, "title": "File:Red fox illustration.jpg", "imageinfo": [{"url":"https://upload.wikimedia.org/fox.jpg","descriptionurl":"https://commons.wikimedia.org/wiki/File:Red_fox_illustration.jpg","mime":"image/jpeg","extmetadata":{"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]}}}
        }"#;
        let p = parse_commons_page(body).unwrap();
        assert_eq!(p.hits.len(), 1);
        assert_eq!(p.gsroffset, Some(16));
        let cont_body = r#"{"continue":{"gcmcontinue":"page|abc"},"query":{"pages":{}}}"#;
        let p2 = parse_commons_page(cont_body).unwrap();
        assert_eq!(p2.gcmcontinue.as_deref(), Some("page|abc"));

        let pin_body = r#"{"items":[{"id":"1","title":"Fox","media":{"images":{"600x":{"url":"https://i.pinimg.com/600.jpg","width":600,"height":400}}}}],"bookmark":"next-page"}"#;
        let (hits, _, bookmark) = parse_pinterest_page(pin_body).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(bookmark.as_deref(), Some("next-page"));

        let mut list = vec![
            hits[0].clone(),
            hits[0].clone(),
            make_hit("second", "https://example.org/second"),
        ];
        dedupe_hits(&mut list);
        assert_eq!(list.len(), 2);
    }

    fn make_hit(id: &str, landing: &str) -> SearchHit {
        SearchHit {
            id: id.into(),
            title: id.into(),
            author: "A".into(),
            license: "CC BY 4.0".into(),
            license_url: String::new(),
            source: "flickr".into(),
            landing_url: landing.into(),
            image_url: "https://example.org/i.jpg".into(),
            thumbnail_url: "https://example.org/t.jpg".into(),
            attribution: String::new(),
            score: 0,
            palette: Vec::new(),
            tags: Vec::new(),
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        }
    }

    #[test]
    fn wildlife_themes_reject_decorations_and_art() {
        for (theme, title) in [
            ("insects", "Photograph of butterfly graffiti"),
            ("insects", "Butterfly book illustration"),
            ("sea", "Photo of a fish balloon"),
            ("sea", "Marine animals in art"),
        ] {
            let index = THEMES.iter().position(|preset| preset.id == theme).unwrap();
            let mut hits = vec![make_hit(title, "")];
            assert_eq!(prepare_themed_hits(&mut hits, index), 0, "{title}");
        }
    }

    #[test]
    fn dragon_search_filters_artifacts_even_with_dragon_tags() {
        let dragons = THEMES
            .iter()
            .position(|theme| theme.id == "dragons")
            .unwrap();
        for title in [
            "012 CASA C-295 PAF VBY",
            "Dragon badge",
            "Dragon in a paper made miniature",
            "A dragon on the wall",
            "1 Warn, Korea, 1888, sample coin",
            "Uniform insignia patch",
            "252 Festa Major de Gràcia",
        ] {
            let mut hit = make_hit(title, "");
            hit.source = COMMONS_PROVIDER.into();
            let tag = if title.starts_with("012 CASA") {
                "aircraft"
            } else {
                "digital drawing"
            };
            hit.tags = vec!["dragon".into(), "fantasy".into(), tag.into()];
            assert_eq!(prepare_themed_hits(&mut vec![hit], dragons), 0, "{title}");
        }
        let art = make_hit("Wyvern concept illustration", "");
        assert_eq!(prepare_themed_hits(&mut vec![art], dragons), 1);
        assert!(furbooru_query("", ColorMode::Scene, "dragon").starts_with("safe, dragon,"));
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

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn dictionary_keeps_water_ice_fog_night_and_butterfly() {
        let kw = normalize_keywords("вода снег лёд туман ночь бабочка огонь");
        for expected in ["water", "snow", "ice", "fog", "night", "butterfly", "fire"] {
            assert!(
                kw.split_whitespace().any(|w| w == expected),
                "нет {expected} в {kw}"
            );
        }
    }

    #[test]
    fn solid_color_fill_is_rejected_even_if_it_matches_palette() {
        let red = Rgb::new(230, 30, 40);
        let img = image::RgbaImage::from_pixel(320, 240, image::Rgba([230, 30, 40, 255]));
        let q = assess_image(&img, &[red], &[red]);
        assert!(q.dominant_share > 0.9);
        assert!(image_reject_reason(&q, &[red], false).is_some());
    }

    #[test]
    fn author_name_is_not_theme_evidence_and_tags_are_not_invented() {
        let (score, shown) = theme_match(1, "Portrait of a lady", &[], "Fox");
        assert_eq!(score, 0);
        assert!(shown.is_empty());
        let (score2, _) = theme_match(1, "Animal character art", &[], "Ann");
        assert!(score2 > 0);
    }

    #[test]
    fn blank_commons_license_is_not_called_free() {
        let body = r#"{"query":{"pages":{"42":{"index":1,"title":"File:Unknown.jpg","imageinfo":[{"url":"https://upload.wikimedia.org/a.jpg","thumburl":"https://upload.wikimedia.org/a_thumb.jpg","descriptionurl":"https://commons.wikimedia.org/wiki/File:Unknown.jpg","mime":"image/jpeg","extmetadata":{}}]}}}}"#;
        let page = parse_commons_page(body).unwrap();
        assert_eq!(page.hits.len(), 1);
        assert_eq!(page.hits[0].id, "commons-42");
        assert_eq!(
            page.hits[0].license,
            "Лицензия не указана — проверьте источник"
        );
    }

    #[test]
    fn browser_pinterest_url_uses_selected_theme() {
        let furry = THEMES.iter().position(|t| t.id == "furry").unwrap();
        let url = pinterest_search_url(&[Rgb::new(255, 120, 40)], "", furry);
        assert!(url.contains("furry"), "{url}");
        let url2 = pinterest_search_url(&[], "", furry);
        assert!(url2.contains("furry"), "{url2}");
    }

    #[test]
    fn tags_are_normalized_and_all_required_for_a_hit() {
        assert_eq!(
            parse_tags("Дракон, red_fur  RED"),
            vec!["dragon", "red_fur", "red"]
        );
        let body = r#"{"id":7,"score":63,"mime_type":"image/png",
            "tags":["safe","anthro","artist:example","oc:test character","red fur"],
            "source_urls":["https://example.com/art/7"],
            "representations":{"full":"https://furrycdn.org/img/view/7.png",
              "medium":"https://furrycdn.org/img/7/medium.png"}}"#;
        let hit = serde_json::from_str::<FurbooruImage>(body)
            .unwrap()
            .into_hit("anthro")
            .unwrap();
        assert!(hit_matches_tags(&hit, &parse_tags("safe, red fur")));
        assert!(hit_matches_tags(&hit, &parse_tags("red_fur")));
        assert!(!hit_matches_tags(&hit, &parse_tags("red, blue")));
        assert!(!hit_matches_tags(&hit, &parse_tags("dragon")));
    }

    #[test]
    fn e621_keeps_only_safe_posts_with_catalog_cdn() {
        let json = r#"{"id":42,"rating":"s",
            "files":{"original":{"url":"https://static1.e621.net/data/a.png"},
                     "sample":{"jpg":"https://static1.e621.net/data/s.jpg"},
                     "preview":{"webp":"https://static1.e621.net/data/preview/p.webp"}},
            "tags":["dragon","anthro","detailed background"],
            "sources":["https://example.com/art/42"],
            "uploader_name":"uploader"}"#;
        let parse = |text: &str| serde_json::from_str::<E621Post>(text).unwrap().into_hit();
        let hit = parse(json).unwrap();
        assert_eq!(hit.source, E621_PROVIDER);
        assert_eq!(
            hit.thumbnail_url,
            "https://static1.e621.net/data/preview/p.webp"
        );
        assert_eq!(hit.image_url, "https://static1.e621.net/data/s.jpg");
        assert_eq!(hit.landing_url, "https://example.com/art/42");
        assert!(parse(&json.replace("\"s\"", "\"q\"")).is_none());
        assert!(parse(&json.replace("static1.e621.net", "evil.example")).is_none());
        assert!(parse(&json.replace("detailed background", "ai generated")).is_none());
        assert!(e621_query("red fox", 3).contains("rating:s"));
        assert!(e621_query("", 8).starts_with("rating:s score:>=20 order:score anthro"));
    }

    #[test]
    fn derpibooru_keeps_only_safe_images_with_catalog_cdn() {
        let json = r#"{"id":42,"score":120,"mime_type":"image/png",
            "tags":["safe","dragon","artist:someone","oc:spark"],
            "uploader":"uploader",
            "source_urls":["https://example.com/art/42"],
            "representations":{"full":"https://derpicdn.net/img/42.png",
              "thumb":"https://derpicdn.net/img/42/thumb.png"}}"#;
        let parse = |text: &str| {
            serde_json::from_str::<DerpiImage>(text)
                .unwrap()
                .into_hit("dragon")
        };
        let hit = parse(json).unwrap();
        assert_eq!(hit.source, DERPI_PROVIDER);
        assert_eq!(hit.author, "someone");
        assert_eq!(hit.title, "spark");
        assert_eq!(hit.thumbnail_url, "https://derpicdn.net/img/42/thumb.png");
        assert!(parse(&json.replace("safe", "explicit")).is_none());
        assert!(parse(&json.replace("derpicdn.net", "evil.example")).is_none());
        assert!(parse(&json.replace("dragon", "pony")).is_none());
        assert!(derpi_query("", 3).starts_with("dragon AND safe"));
        assert!(derpi_query("red fox", 8).contains("AND red AND fox"));
    }
}
