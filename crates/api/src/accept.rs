//! `Accept` negotiation between JSON (the default) and plain text.

use axum::http::{header, HeaderMap};

/// Whether the client prefers `text/plain` over JSON.
///
/// JSON wins ties with an explicitly listed `application/json`, because common
/// HTTP clients send `application/json, text/plain, */*` by default. A bare
/// `*/*` or a missing header also means JSON.
pub fn prefers_plain_text(headers: &HeaderMap) -> bool {
    let (mut text, mut json, mut any) = (None, None, None);

    for value in headers.get_all(header::ACCEPT) {
        let Ok(value) = value.to_str() else { continue };
        for range in value.split(',') {
            let mut parts = range.split(';').map(str::trim);
            let slot = match parts.next().unwrap_or("").to_ascii_lowercase().as_str() {
                "text/plain" => &mut text,
                "application/json" => &mut json,
                "*/*" => &mut any,
                _ => continue,
            };
            let quality = parts
                .filter_map(|param| param.split_once('='))
                .find(|(name, _)| name.trim().eq_ignore_ascii_case("q"))
                .and_then(|(_, q)| q.trim().parse::<f32>().ok())
                .unwrap_or(1.0);
            *slot = Some(slot.map_or(quality, |current: f32| current.max(quality)));
        }
    }

    let text = text.unwrap_or(0.0);
    text > 0.0
        && match json {
            Some(json) => text > json,
            None => text >= any.unwrap_or(0.0),
        }
}

/// Escapes line breaks and other control characters so a value cannot spill
/// over onto a second line.
pub fn single_line(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefers(accept: &str) -> bool {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, accept.parse().unwrap());
        prefers_plain_text(&headers)
    }

    #[test]
    fn plain_text_is_chosen_only_when_preferred() {
        for accept in [
            "text/plain",
            "Text/Plain; charset=utf-8",
            "text/plain, */*",
            "text/plain, application/json;q=0.5",
        ] {
            assert!(prefers(accept), "{accept}");
        }
        for accept in [
            "",
            "*/*",
            "text/html",
            "application/json",
            "application/json, text/plain, */*",
            "text/plain;q=0.5, application/json",
            "text/plain;q=0.5, */*",
            "text/plain;q=0",
        ] {
            assert!(!prefers(accept), "{accept}");
        }
        assert!(!prefers_plain_text(&HeaderMap::new()));
    }

    #[test]
    fn single_line_escapes_breaks_and_keeps_unicode() {
        assert_eq!(single_line("a\r\nb\u{2028}é"), "a\\r\\nb\\u{2028}é");
    }
}
