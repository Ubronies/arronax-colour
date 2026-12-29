//! Разбор данных перетаскивания: файлы, картинка из буфера/drag, HTML и URL браузера.

#[derive(Debug, Clone, PartialEq)]
pub enum DropContent {
    Files(Vec<String>),
    Bytes(Vec<u8>),
    Url(String),
    Unsupported(String),
}

pub fn is_image_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn has_image_signature(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"BM")
        || bytes.starts_with(b"\xFF\xD8")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

fn url_candidate(html: Option<&str>, url: Option<&str>, text: Option<&str>) -> Option<String> {
    let base = html.and_then(html_base_url);
    let mut candidates: Vec<String> = Vec::new();
    if let Some(html) = html {
        if let Some(src) = extract_img_src(html) {
            if src.starts_with("data:") {
                return Some(src);
            }
            if let Some(resolved) = resolve_url(base.as_deref(), &src) {
                candidates.push(resolved);
            }
        }
    }
    if let Some(url) = url.and_then(|u| resolve_url(base.as_deref(), u.trim())) {
        candidates.push(url);
    }
    if let Some(text) = text {
        if let Some(u) = extract_uri_list(text) {
            if let Some(resolved) = resolve_url(base.as_deref(), &u) {
                candidates.push(resolved);
            }
        }
    }
    candidates.into_iter().find(|u| {
        let l = u.to_ascii_lowercase();
        // C17: из HTML/текста не открываем локальные file:// пути автоматически.
        l.starts_with("http://") || l.starts_with("https://") || l.starts_with("data:image/")
    })
}

/// Выбирает, что загрузить из упавших данных. Приоритет: файлы, готовые байты картинки, URL.
pub fn resolve_drop(
    files: Vec<String>,
    bytes: Option<Vec<u8>>,
    html: Option<&str>,
    url: Option<&str>,
    text: Option<&str>,
    formats: &[String],
) -> DropContent {
    // C15: единый приоритет для drag-and-drop и буфера — файлы-картинки,
    // затем валидные байты картинки, затем URL/HTML.
    let image_files: Vec<String> = files.iter().filter(|p| is_image_file(p)).cloned().collect();
    if !image_files.is_empty() {
        return DropContent::Files(image_files);
    }
    if let Some(bytes) = bytes {
        if has_image_signature(&bytes) {
            return DropContent::Bytes(bytes);
        }
    }
    if let Some(found) = url_candidate(html, url, text) {
        return DropContent::Url(found);
    }
    DropContent::Unsupported(formats.join(", "))
}

/// Выбирает картинку из буфера обмена: файлы-картинки (CF_HDROP), PNG/DIB-байты,
/// затем HTML Format/URL/text data-URI. Не-картинки среди файлов пропускаются,
/// если в буфере есть изображение в другом формате.
pub fn resolve_clipboard(
    files: Vec<String>,
    bytes: Option<Vec<u8>>,
    html: Option<&str>,
    url: Option<&str>,
    text: Option<&str>,
    formats: &[String],
) -> DropContent {
    let image_files: Vec<String> = files.iter().filter(|p| is_image_file(p)).cloned().collect();
    if !image_files.is_empty() {
        return DropContent::Files(image_files);
    }
    if let Some(bytes) = bytes {
        if has_image_signature(&bytes) {
            return DropContent::Bytes(bytes);
        }
    }
    if let Some(found) = url_candidate(html, url, text) {
        return DropContent::Url(found);
    }
    if formats.is_empty() && files.is_empty() {
        return DropContent::Unsupported("буфер пуст".to_string());
    }
    let mut details: Vec<String> = formats.to_vec();
    if !files.is_empty() {
        let names: Vec<String> = files
            .iter()
            .map(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.clone())
            })
            .collect();
        details.push(format!("файлы не-картинки: {}", names.join(", ")));
    }
    DropContent::Unsupported(if details.is_empty() {
        "неизвестный формат".to_string()
    } else {
        details.join("; ")
    })
}

/// Ссылка на исходную страницу из буфера (для ручной вставки референса с Pinterest):
/// сначала SourceURL из HTML Format, затем URL/HTML-картинка/text.
pub fn clipboard_source_url(
    html: Option<&str>,
    url: Option<&str>,
    text: Option<&str>,
) -> Option<String> {
    if let Some(base) = html.and_then(html_base_url) {
        let l = base.to_ascii_lowercase();
        if l.starts_with("http://") || l.starts_with("https://") {
            return Some(base);
        }
    }
    url_candidate(html, url, text)
}

fn html_base_url(html: &str) -> Option<String> {
    for line in html.lines() {
        let trimmed = line.trim();
        if let Some(v) = trimmed.strip_prefix("SourceURL:") {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Достаёт значение src= из первого тега <img> (кавычки одинарные/двойные/без).
pub fn extract_img_src(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut start = 0;
    while let Some(pos) = lower[start..].find("<img") {
        let tag_start = start + pos;
        let tag_end = lower[tag_start..]
            .find('>')
            .map(|p| tag_start + p)
            .unwrap_or(html.len());
        let tag = &html[tag_start..tag_end];
        if let Some(value) = find_src_attribute(tag) {
            return Some(value);
        }
        start = tag_end;
        if start >= lower.len() {
            break;
        }
    }
    None
}

fn find_src_attribute(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("src") {
        let idx = search_from + rel;
        let before_ok = idx == 0 || bytes[idx - 1].is_ascii_whitespace();
        let mut j = idx + 3;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if before_ok && bytes.get(j) == Some(&b'=') {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= bytes.len() {
                return None;
            }
            let quote = bytes[j] as char;
            let rest = &tag[j + 1..];
            let value = if quote == '"' || quote == '\'' {
                let end = rest.find(quote).unwrap_or(rest.len());
                &rest[..end]
            } else {
                let rest = &tag[j..];
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(rest.len());
                &rest[..end]
            };
            let value = decode_entities(value.trim());
            if !value.is_empty() {
                return Some(value);
            }
        }
        search_from = idx + 3;
        if search_from >= lower.len() {
            break;
        }
    }
    None
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

pub fn resolve_url(base: Option<&str>, src: &str) -> Option<String> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:image/")
    {
        return Some(src.to_string());
    }
    if lower.starts_with("file://") {
        // Прямой локальный путь допускается только вне HTML-контекста (не через resolve_url).
        return None;
    }
    let base = base?.trim();
    if src.starts_with("//") {
        let scheme = base.split("://").next()?;
        return Some(format!("{scheme}:{src}"));
    }
    if let Some((scheme, rest)) = base.split_once("://") {
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        let host_end = rest.find('/').unwrap_or(rest.len());
        let host = &rest[..host_end];
        if src.starts_with('/') {
            return Some(format!("{scheme}://{host}{src}"));
        }
        let dir = rest.rfind('/').map(|p| &rest[..p]).unwrap_or(host);
        return Some(format!("{scheme}://{dir}/{src}"));
    }
    if src.starts_with('/') {
        return None;
    }
    let base_path = base.trim_end_matches('/');
    let dir = if base_path.ends_with(|c: char| c != '/' && !c.is_ascii_alphabetic()) {
        base_path
    } else {
        base
    };
    Some(format!("{}/{}", dir.trim_end_matches('/'), src))
}

/// Первая строка списка text/uri-list (комментарии `#` пропускаются).
pub fn extract_uri_list(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
}

/// Декодирует data:image/...;base64,... в байты.
pub fn decode_data_uri(uri: &str) -> Option<Vec<u8>> {
    let rest = uri.strip_prefix("data:")?;
    let comma = rest.find(',')?;
    let meta = &rest[..comma];
    if !meta.contains(";base64") {
        return None;
    }
    let data: String = rest[comma + 1..]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    base64_decode(&data)
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let trimmed = s.trim_end_matches('=');
    if s.len() - trimmed.len() > 2 {
        return None;
    }
    let bytes: Vec<u8> = trimmed.bytes().collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk.len() > 2 {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk.len() > 3 {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

/// Добавляет к CF_DIB 14-байтный заголовок BMP, чтобы декодер image понял файл.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    if bi_size < 40 || bi_size > dib.len() {
        return None;
    }
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?) as usize;
    let palette = if bpp <= 8 {
        (if clr_used == 0 {
            1usize << bpp
        } else {
            clr_used
        }) * 4
    } else if compression == 3 && bi_size == 40 {
        12
    } else {
        0
    };
    let data_offset = bi_size + palette;
    if data_offset > dib.len() {
        return None;
    }
    let file_size = 14 + dib.len();
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((14 + data_offset) as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Преобразует file:///C:/path в обычный путь Windows без паники на некорректном UTF-8.
pub fn file_url_to_path(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("file:///") {
        &url[8..]
    } else {
        url.strip_prefix("file://localhost/")?
    };
    let decoded = percent_decode(rest)?;
    let path = decoded.replace('/', "\\");
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        Some(path)
    } else {
        None
    }
}

/// Побайтовое percent-декодирование; невалидный UTF-8 возвращает None.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let hex = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    while i < b.len() {
        if b[i] == b'%' {
            if i + 2 >= b.len() {
                return None;
            }
            let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) else {
                return None;
            };
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_img_src_from_browser_html() {
        let html = "<html><body><img class=\"x\" src=\"https://example.com/pic.png?w=100&amp;h=50\" alt=\"\"></body></html>";
        assert_eq!(
            extract_img_src(html),
            Some("https://example.com/pic.png?w=100&h=50".to_string())
        );
        assert_eq!(
            extract_img_src("<img src='a.png'>"),
            Some("a.png".to_string())
        );
        assert_eq!(extract_img_src("<p>no image</p>"), None);
    }

    #[test]
    fn resolves_relative_urls_and_html_format() {
        let html = "Version:0.9\r\nSourceURL:https://site.example/gallery/index.html\r\n<html><img src=\"img/photo.jpg\"></html>";
        assert_eq!(
            html_base_url(html).as_deref(),
            Some("https://site.example/gallery/index.html")
        );
        let content = resolve_drop(
            vec![],
            None,
            Some(html),
            None,
            None,
            &["HTML Format".into()],
        );
        assert_eq!(
            content,
            DropContent::Url("https://site.example/gallery/img/photo.jpg".into())
        );
        assert_eq!(
            resolve_url(Some("https://site.example/a/b.html"), "/x.png").as_deref(),
            Some("https://site.example/x.png")
        );
        assert_eq!(
            resolve_url(Some("https://site.example/a/b.html"), "//cdn.example/x.png").as_deref(),
            Some("https://cdn.example/x.png")
        );
    }

    #[test]
    fn picks_files_bytes_url_and_unsupported() {
        let files = vec!["C:/Temp/a.png".into()];
        assert_eq!(
            resolve_drop(files, None, None, None, None, &[]),
            DropContent::Files(vec!["C:/Temp/a.png".into()])
        );
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        assert_eq!(
            resolve_drop(vec![], Some(png.clone()), None, None, None, &[]),
            DropContent::Bytes(png)
        );
        let text = "# comment\r\nhttps://example.com/img.webp\r\n";
        assert_eq!(
            resolve_drop(vec![], None, None, None, Some(text), &[]),
            DropContent::Url("https://example.com/img.webp".into())
        );
        assert_eq!(
            resolve_drop(vec![], None, None, None, None, &["Custom Format".into()]),
            DropContent::Unsupported("Custom Format".into())
        );
    }

    #[test]
    fn clipboard_prefers_image_files_and_skips_non_images() {
        let files = vec!["C:\\Temp\\note.txt".into(), "C:\\Temp\\photo.PNG".into()];
        let content =
            resolve_clipboard(files.clone(), None, None, None, None, &["CF_HDROP".into()]);
        assert_eq!(
            content,
            DropContent::Files(vec!["C:\\Temp\\photo.PNG".into()])
        );
        // В буфере и не-картинка (CF_HDROP), и PNG-байты — берём картинку.
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        assert_eq!(
            resolve_clipboard(
                vec!["C:\\Temp\\note.txt".into()],
                Some(png.clone()),
                None,
                None,
                None,
                &["CF_HDROP".into(), "PNG".into()]
            ),
            DropContent::Bytes(png)
        );
        // Только не-картинки: понятный статус с форматами и именами файлов.
        let only = resolve_clipboard(
            vec!["C:\\Temp\\note.txt".into()],
            None,
            None,
            None,
            Some("обычный текст"),
            &["CF_HDROP".into(), "CF_UNICODETEXT".into()],
        );
        match only {
            DropContent::Unsupported(detail) => {
                assert!(detail.contains("CF_HDROP"));
                assert!(detail.contains("файлы не-картинки: note.txt"));
            }
            other => panic!("ожидался Unsupported, получено {other:?}"),
        }
        assert_eq!(
            resolve_clipboard(vec![], None, None, None, None, &[]),
            DropContent::Unsupported("буфер пуст".into())
        );
    }

    #[test]
    fn clipboard_browser_html_and_urls() {
        let html =
            "Version:0.9\r\nSourceURL:https://site.example/page\r\n<img src=\"/img/pic.webp\">";
        assert_eq!(
            resolve_clipboard(
                vec![],
                None,
                Some(html),
                Some("https://site.example/page"),
                None,
                &["HTML Format".into(), "UniformResourceLocatorW".into()]
            ),
            DropContent::Url("https://site.example/img/pic.webp".into())
        );
        let uri = "data:image/png;base64,iVBORw0KGgo=";
        assert_eq!(
            resolve_clipboard(
                vec![],
                None,
                None,
                None,
                Some(uri),
                &["text/uri-list".into()]
            ),
            DropContent::Url(uri.into())
        );
    }

    #[test]
    fn recognizes_gif_and_webp_signatures_and_files() {
        assert!(is_image_file("C:\\Temp\\анимация.GIF"));
        assert!(is_image_file("photo.WebP"));
        assert!(!is_image_file("note.txt"));
        assert!(has_image_signature(b"GIF89a...."));
        assert!(has_image_signature(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!has_image_signature(b"RIFF....WAVE"));
        let gif = b"GIF89a....".to_vec();
        assert_eq!(
            resolve_clipboard(vec![], Some(gif.clone()), None, None, None, &["PNG".into()]),
            DropContent::Bytes(gif)
        );
    }

    #[test]
    fn decodes_data_uri_and_file_url() {
        // 1x1 прозрачный PNG в base64 (обрезанный пример достаточен для проверки декодера).
        let uri = "data:image/png;base64,iVBORw0KGgo=";
        let bytes = decode_data_uri(uri).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(decode_data_uri("data:text/plain,hello"), None);
        assert_eq!(
            file_url_to_path("file:///C:/Temp/my%20photo.png").as_deref(),
            Some("C:\\Temp\\my photo.png")
        );
    }

    #[test]
    fn converts_dib_to_bmp() {
        // Минимальный BITMAPINFOHEADER 40 байт + 4 байта пикселей (1x1, 32bpp BI_RGB).
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40);
        assert_eq!(bmp.len(), 14 + 44);
        assert!(dib_to_bmp(&[0u8; 10]).is_none());
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn malformed_file_url_does_not_panic() {
        assert_eq!(file_url_to_path("file:///C:/%E"), None);
        assert_eq!(file_url_to_path("file:///C:/%E2%82"), None);
        assert_eq!(file_url_to_path("file:///C:/%ZZ"), None);
        assert_eq!(file_url_to_path("file:///relative/path"), None);
        assert_eq!(
            file_url_to_path("file:///C:/plain.png").as_deref(),
            Some("C:\\plain.png")
        );
        let decoded =
            file_url_to_path("file:///C:/%D0%BF%D0%B0%D0%BB%D0%B8%D1%82%D1%80%D0%B0.png").unwrap();
        assert!(decoded.ends_with("палитра.png"));
    }

    #[test]
    fn img_src_ignores_srcset_and_data_src() {
        let html = r#"<img data-src="placeholder.png" srcset="a.png 1x, b.png 2x" alt="x" src="real.png?x=1&amp;y=2">"#;
        assert_eq!(extract_img_src(html).as_deref(), Some("real.png?x=1&y=2"));
        assert_eq!(extract_img_src("<img srcset=\"only.png 1x\">"), None);
    }

    #[test]
    fn file_url_from_html_is_not_opened_and_drop_priority_is_unified() {
        let html =
            "SourceURL:file:///C:/secret.txt\r\n<html><img src=\"file:///C:/secret.png\"></html>";
        assert!(!matches!(
            resolve_drop(vec![], None, Some(html), None, None, &[]),
            DropContent::Url(_)
        ));
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        assert_eq!(
            resolve_drop(
                vec!["C:/Temp/note.txt".into()],
                Some(png.clone()),
                None,
                None,
                None,
                &[]
            ),
            DropContent::Bytes(png)
        );
        assert_eq!(
            resolve_url(
                Some("https://site.example/gallery/index.html?x=1#top"),
                "img/photo.jpg"
            )
            .as_deref(),
            Some("https://site.example/gallery/img/photo.jpg")
        );
    }

    #[test]
    fn base64_padding_is_not_stripped_in_the_middle() {
        assert_eq!(base64_decode("YQ==").as_deref(), Some(&b"a"[..]));
        assert_eq!(base64_decode("YQ=a"), None);
        assert_eq!(base64_decode("YQ==="), None);
    }
}
