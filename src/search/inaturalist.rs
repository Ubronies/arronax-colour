use super::{
    agent, encode_query, normalize_keywords, FetchOutcome, SearchCursor, SearchHit, MAX_RESPONSE,
};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::io::Read;

pub(super) const PROVIDER: &str = "iNaturalist";
const INSECTA: u64 = 47158;
const ANIMALIA: u64 = 1;
const AVES: u64 = 3;
const PAGE_SIZE: usize = 40;

#[derive(Deserialize)]
struct Page {
    total_results: u64,
    results: Vec<Observation>,
}

#[derive(Deserialize)]
struct Observation {
    id: u64,
    quality_grade: String,
    taxon: Option<Taxon>,
    photos: Vec<Photo>,
}

#[derive(Deserialize)]
struct Taxon {
    name: String,
    preferred_common_name: Option<String>,
    ancestor_ids: Vec<u64>,
}

#[derive(Deserialize)]
struct Photo {
    url: Option<String>,
    license_code: Option<String>,
    attribution: Option<String>,
}

impl Observation {
    fn into_hit(self, ancestor: u64, marine: bool) -> Option<SearchHit> {
        let taxon = self.taxon?;
        if self.quality_grade != "research"
            || !taxon.ancestor_ids.contains(&ancestor)
            || (marine && taxon.ancestor_ids.contains(&AVES))
        {
            return None;
        }
        let (stem, extension, license, author) = self.photos.iter().find_map(|photo| {
            let url = photo.url.as_deref()?;
            if ![
                "https://inaturalist-open-data.s3.amazonaws.com/photos/",
                "https://static.inaturalist.org/photos/",
            ]
            .iter()
            .any(|prefix| url.starts_with(prefix))
            {
                return None;
            }
            let (stem, extension) = url.rsplit_once("/square.")?;
            let license = match photo.license_code.as_deref()? {
                "cc0" => "CC0",
                "cc-by" => "CC BY",
                "cc-by-sa" => "CC BY-SA",
                _ => return None,
            };
            let author = photo.attribution.as_deref()?.trim();
            (matches!(extension, "jpg" | "jpeg" | "png") && !author.is_empty())
                .then_some((stem, extension, license, author))
        })?;
        let title = match taxon.preferred_common_name.as_deref() {
            Some(name) if !name.is_empty() && name != taxon.name => {
                format!("{name} · {}", taxon.name)
            }
            _ => taxon.name,
        };
        let landing_url = format!("https://www.inaturalist.org/observations/{}", self.id);
        let photographer = author
            .trim_start_matches("(c) ")
            .split(", some rights reserved")
            .next()
            .unwrap_or(author);
        let photographer = if photographer.eq_ignore_ascii_case("no rights reserved") {
            "Автор не указан"
        } else {
            photographer
        };
        Some(SearchHit {
            id: format!("inaturalist-{}", self.id),
            title,
            author: photographer.to_owned(),
            license: license.into(),
            license_url: String::new(),
            source: PROVIDER.into(),
            attribution: format!("{author}. iNaturalist: {landing_url}"),
            landing_url,
            image_url: format!("{stem}/original.{extension}"),
            thumbnail_url: format!("{stem}/medium.{extension}"),
            score: 0,
            palette: Vec::new(),
            tags: Vec::new(),
            theme: String::new(),
            theme_score: 0,
            rank_score: 0,
        })
    }
}

fn taxon_search(keywords: &str, marine: bool) -> (u64, &str) {
    if marine {
        return (ANIMALIA, keywords);
    }
    match keywords {
        "beetle" | "beetles" => (47208, ""),
        "butterfly" | "butterflies" => (47224, ""),
        "mantis" | "mantises" => (48112, ""),
        _ => (INSECTA, keywords),
    }
}

pub(super) fn fetch(keywords: &str, page: usize, marine: bool) -> Result<FetchOutcome> {
    let keywords = normalize_keywords(keywords);
    let (ancestor, keywords) = taxon_search(&keywords, marine);
    let mut url = format!("https://api.inaturalist.org/v1/observations?taxon_id={ancestor}&quality_grade=research&photos=true&photo_license=cc0,cc-by,cc-by-sa&popular=true&per_page={PAGE_SIZE}&page={page}&locale=ru");
    if marine {
        url.push_str(&format!(
            "&project_id=worldwide-marine-life&without_taxon_id={AVES}"
        ));
    }
    if !keywords.is_empty() {
        url.push_str("&q=");
        url.push_str(&encode_query(keywords));
    }
    let response = agent(8)
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .context("Нет связи с каталогом наблюдений iNaturalist")?;
    let status = response.status().as_u16();
    if status != 200 {
        bail!("iNaturalist вернул ошибку {status}");
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_RESPONSE)
        .read_to_end(&mut body)?;
    let data: Page =
        serde_json::from_slice(&body).context("Не удалось разобрать наблюдения iNaturalist")?;
    let more = !data.results.is_empty()
        && (page.saturating_mul(PAGE_SIZE) as u64) < data.total_results.min(10_000);
    Ok(FetchOutcome {
        hits: data
            .results
            .into_iter()
            .filter_map(|observation| observation.into_hit(ancestor, marine))
            .collect(),
        total: data.total_results,
        provider: PROVIDER.into(),
        note: None,
        next: more.then_some(SearchCursor::Inaturalist { page: page + 1 }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_licensed_research_photos_of_insects_are_used() {
        let json = r#"{"id":42,"quality_grade":"research","taxon":{"name":"Carabus intricatus","ancestor_ids":[47158]},
          "photos":[{"url":"https://inaturalist-open-data.s3.amazonaws.com/photos/11/square.jpg","license_code":"cc-by-nc","attribution":"Example"},
                    {"url":"https://inaturalist-open-data.s3.amazonaws.com/photos/12/square.jpg","license_code":"cc-by","attribution":"(c) Example, some rights reserved (CC BY)"}]}"#;
        let parse = |text: &str| {
            serde_json::from_str::<Observation>(text)
                .unwrap()
                .into_hit(INSECTA, false)
        };
        let hit = parse(json).unwrap();
        assert!(hit.thumbnail_url.ends_with("/12/medium.jpg"));
        assert_eq!(hit.author, "Example");
        assert!(parse(&json.replace("47158", "47157")).is_none());
        assert!(parse(&json.replace("research", "casual")).is_none());
        assert!(parse(&json.replace("s3.amazonaws.com", "example.org")).is_none());
        let coastal_bird = serde_json::from_str::<Observation>(
            &json
                .replace("47158", "1,3")
                .replace("Carabus intricatus", "Larus occidentalis"),
        )
        .unwrap();
        assert!(coastal_bird.into_hit(ANIMALIA, true).is_none());
        assert_eq!(taxon_search(&normalize_keywords("жук"), false), (47208, ""));
        assert_eq!(
            taxon_search(&normalize_keywords("бабочки"), false),
            (47224, "")
        );
        assert_eq!(taxon_search("jellyfish", true), (ANIMALIA, "jellyfish"));
    }
}
