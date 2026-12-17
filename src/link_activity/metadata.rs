use crate::assets::icons::decode_raster_icon;
use sha2::{Digest, Sha256};
use skia_safe::Image;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};
use url::Url;
use ureq::ResponseExt;

mod svg;

const MAX_ICON: u64 = 256 * 1024;
const MAX_PAGE: u64 = 64 * 1024;
const LOOKUP_TIME: Duration = Duration::from_millis(4500);
const REQUEST_TIME: Duration = Duration::from_millis(1800);

pub(super) fn site_icon(dir: &Path, origin: &str) -> Option<Image> {
    let cache = dir.join(format!("{:x}.icon", Sha256::digest(origin.as_bytes())));
    if let Some(image) = std::fs::File::open(&cache).ok()
        .and_then(|file| read_bytes(file, MAX_ICON + 1))
        .and_then(|bytes| decode_icon(&bytes))
    {
        return Some(image);
    }
    let (bytes, image) = fetch_icon(&Url::parse(origin).ok()?)?;
    let temp = cache.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&temp, bytes).and_then(|()| std::fs::rename(&temp, &cache)).is_err() {
        let _ = std::fs::remove_file(temp);
    }
    Some(image)
}

pub(super) fn page_title(mut url: Url) -> Option<String> {
    if !url.username().is_empty() || url.password().is_some() { return None; }
    url.set_fragment(None);
    let (_, bytes) = get_bytes(&url, MAX_PAGE, Instant::now() + LOOKUP_TIME)?;
    title_of(&String::from_utf8_lossy(&bytes))
}

fn title_of(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let body = lower.find("<body").unwrap_or(html.len());
    for (at, _) in lower[..body].match_indices("<title") {
        let start = &html[at + "<title".len()..body];
        if !start.starts_with('>') && !start.starts_with(char::is_whitespace) { continue; }
        let (_, value) = start.split_once('>')?;
        let end = lower[body - value.len()..body].find("</title")?;
        let title = decode_title(&value[..end]);
        if !title.is_empty() { return Some(title); }
    }
    None
}

fn decode_title(value: &str) -> String {
    let mut decoded = String::new();
    let mut tail = value;
    while let Some((before, rest)) = tail.split_once('&') {
        decoded.push_str(before);
        let parsed = rest.split_once(';').filter(|(entity, _)| entity.len() <= 12)
            .and_then(|(entity, after)| {
                let ch = match entity {
                    "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ',
                    number => {
                        let code = if let Some(hex) = number.strip_prefix("#x").or_else(|| number.strip_prefix("#X")) {
                            u32::from_str_radix(hex, 16).ok()?
                        } else {
                            number.strip_prefix('#')?.parse().ok()?
                        };
                        char::from_u32(code)?
                    }
                };
                Some((ch, after))
            });
        if let Some((ch, after)) = parsed {
            decoded.push(ch);
            tail = after;
        } else {
            decoded.push('&');
            tail = rest;
        }
    }
    decoded.push_str(tail);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(180).collect()
}

fn fetch_icon(base: &Url) -> Option<(Vec<u8>, Image)> {
    let deadline = Instant::now() + LOOKUP_TIME;
    let standard = base.join("/favicon.ico").ok()?;
    let mut attempted = vec![standard.clone()];
    if let Some((url, bytes)) = get_bytes(&standard, MAX_ICON + 1, deadline) {
        if let Some(image) = decode_icon(&bytes) {
            return Some((bytes, image));
        }
        if let Some(icon) = declared_icon(&url, &bytes, &mut attempted, deadline) {
            return Some(icon);
        }
    }
    let (url, bytes) = get_bytes(base, MAX_PAGE, deadline)?;
    declared_icon(&url, &bytes, &mut attempted, deadline)
}

fn declared_icon(base: &Url, bytes: &[u8], attempted: &mut Vec<Url>, deadline: Instant) -> Option<(Vec<u8>, Image)> {
    let html = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_PAGE as usize)]);
    let lower = html.to_ascii_lowercase();
    let mut candidates = Vec::new();
    for (at, _) in lower.match_indices("<link") {
        let Some((tag, _)) = html[at + 5..].split_once('>') else { continue };
        if !tag.starts_with(char::is_whitespace) { continue; }
        let Some(rel) = attribute(tag, "rel") else { continue };
        let regular = rel.split_ascii_whitespace().any(|part| part.eq_ignore_ascii_case("icon"));
        if !regular && !rel.eq_ignore_ascii_case("apple-touch-icon") && !rel.eq_ignore_ascii_case("apple-touch-icon-precomposed") { continue; }
        let Some(url) = attribute(tag, "href").and_then(|href| base.join(href).ok()) else { continue };
        if matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none() {
            candidates.push((!regular, url));
        }
    }
    candidates.sort_by_key(|(touch, _)| *touch);
    for (_, url) in candidates {
        if attempted.contains(&url) { continue; }
        if attempted.len() >= 7 || Instant::now() >= deadline { break; }
        attempted.push(url.clone());
        if let Some((_, bytes)) = get_bytes(&url, MAX_ICON + 1, deadline) {
            if let Some(image) = decode_icon(&bytes) {
                return Some((bytes, image));
            }
        }
    }
    None
}

fn attribute<'a>(mut tag: &'a str, key: &str) -> Option<&'a str> {
    loop {
        tag = tag.trim_start().trim_start_matches('=').trim_start();
        if tag.is_empty() { return None; }
        let end = tag.find(|ch: char| ch == '=' || ch.is_ascii_whitespace()).unwrap_or(tag.len());
        let name = &tag[..end];
        tag = tag[end..].trim_start();
        let Some(value) = tag.strip_prefix('=') else { continue };
        let value = value.trim_start();
        let (attribute_value, rest) = if let Some(quote) = value.chars().next().filter(|ch| *ch == '\'' || *ch == '"') {
            value[1..].split_once(quote)?
        } else {
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            value.split_at(end)
        };
        if name.eq_ignore_ascii_case(key) {
            return Some(attribute_value);
        }
        tag = rest;
    }
}

fn decode_icon(bytes: &[u8]) -> Option<Image> {
    if bytes.len() as u64 > MAX_ICON { return None; }
    decode_raster_icon(bytes).or_else(|| svg::decode(bytes))
}

fn read_bytes(reader: impl Read, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn get_bytes(url: &Url, limit: u64, deadline: Instant) -> Option<(Url, Vec<u8>)> {
    let timeout = deadline.saturating_duration_since(Instant::now()).min(REQUEST_TIME);
    if timeout.is_zero() { return None; }
    let route = crate::general_services::network_route(url.as_str());
    let client = crate::mail::proxy::agent(route.as_ref(), timeout);
    let mut response = client.get(url.as_str()).header("User-Agent", "Ciallo").call().ok()?;
    let address = Url::parse(&response.get_uri().to_string()).ok()?;
    let bytes = read_bytes(response.body_mut().as_reader(), limit)?;
    Some((address, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_site_icons_support_ico_and_svg() {
        assert!(decode_icon(include_bytes!("../../assets/icons/ciallo.ico")).is_some());
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8">
            <rect width="16" height="8" fill="#fc3300"/>
        </svg>"##;
        let image = decode_icon(svg).expect("rasterized SVG favicon");
        let mut surface = skia_safe::surfaces::raster_n32_premul((96, 96)).unwrap();
        surface.canvas().draw_image(&image, (0.0, 0.0), None);
        let png = surface.image_snapshot();
        let pixels = png.peek_pixels().unwrap();
        assert_eq!(pixels.get_color((3, 48)), skia_safe::Color::from_rgb(252, 51, 0));
        assert_eq!(pixels.get_color((48, 3)), skia_safe::Color::TRANSPARENT);
    }

    #[test]
    fn disk_cache_loads_by_origin_without_a_network_connection() {
        let dir = std::env::temp_dir().join(format!("ciallo-site-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let origin = "http://localhost:1";
        let cache = dir.join(format!("{:x}.icon", Sha256::digest(origin.as_bytes())));
        std::fs::write(&cache, include_bytes!("../../assets/icons/qq.png")).unwrap();
        let icon = site_icon(&dir, origin).expect("cached favicon");
        assert_eq!((icon.width(), icon.height()), (256, 256));
        std::fs::remove_file(cache).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
