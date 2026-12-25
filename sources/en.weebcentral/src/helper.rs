use aidoku::{
	alloc::String,
	imports::{defaults::defaults_get, html::Element},
};

const CLEAN_TITLE_KEY: &str = "cleanTitle";

pub fn remove_special_chars(string: String) -> String {
	let chars_to_replace = ['[', '!', '#', ':', '(', ')', ',', '-', ']'];
	let mut result = String::new();

	for c in string.chars() {
		if chars_to_replace.contains(&c) {
			result.push(' ');
		} else {
			result.push(c);
		}
	}

	result
}

pub fn clean_title_if_needed(title: String) -> String {
	let trimmed = title.trim();
	if !defaults_get::<bool>(CLEAN_TITLE_KEY).unwrap_or(false) {
		return String::from(trimmed);
	}

	let cleaned = strip_trailing_brackets(trimmed);
	String::from(cleaned.trim())
}

fn strip_trailing_brackets(s: &str) -> &str {
	let s = s.trim_end();
	if let Some(without_paren) = s.strip_suffix(')')
		&& let Some(open) = without_paren.rfind('(')
		&& !without_paren[open + 1..].contains('(')
	{
		return &without_paren[..open];
	}
	if let Some(without_bracket) = s.strip_suffix(']')
		&& let Some(open) = without_bracket.rfind('[')
		&& !without_bracket[open + 1..].contains('[')
	{
		return &without_bracket[..open];
	}
	s
}

pub fn source_img(el: &Element) -> Option<String> {
	if let Some(srcset) = el.select_first("source").and_then(|s| s.attr("srcset"))
		&& !srcset.is_empty()
	{
		return Some(srcset.replace("small", "normal"));
	}
	el.select_first("img")
		.and_then(|img| img.attr("abs:src").or_else(|| img.attr("src")))
}

pub fn has_season_prefix(title: &str) -> bool {
	let lower = title.to_ascii_lowercase();
	let bytes = lower.as_bytes();
	let is_word_boundary = |idx: usize| -> bool {
		idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric()
	};
	for (idx, _) in lower.match_indices("season") {
		if is_word_boundary(idx) {
			let rest = lower[idx + 6..].trim_start();
			if rest.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
				return true;
			}
		}
	}
	for (idx, _) in lower.match_indices('s') {
		if is_word_boundary(idx) {
			let rest = lower[idx + 1..].trim_start();
			if rest.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) {
				return true;
			}
		}
	}
	false
}

pub fn parse_status(status: &str) -> aidoku::MangaStatus {
	match status.trim() {
		"Complete" => aidoku::MangaStatus::Completed,
		"Ongoing" => aidoku::MangaStatus::Ongoing,
		"Hiatus" => aidoku::MangaStatus::Hiatus,
		"Canceled" => aidoku::MangaStatus::Cancelled,
		_ => aidoku::MangaStatus::Unknown,
	}
}

pub fn parse_content_rating(tags: &[String]) -> aidoku::ContentRating {
	if tags
		.iter()
		.any(|e| matches!(e.as_str(), "Adult" | "Hentai" | "Mature"))
	{
		aidoku::ContentRating::NSFW
	} else if tags.iter().any(|e| e == "Ecchi") {
		aidoku::ContentRating::Suggestive
	} else {
		aidoku::ContentRating::Safe
	}
}

pub fn parse_viewer(type_str: &str) -> aidoku::Viewer {
	match type_str.trim() {
		"Manhua" | "Manhwa" => aidoku::Viewer::Webtoon,
		_ => aidoku::Viewer::RightToLeft,
	}
}

pub fn is_metadata_refresh(manga: &aidoku::Manga) -> bool {
	// Search/browse cards now pre-populate authors, tags, status, rating and viewer.
	// Only details fetches populate `url` and `description`.
	manga.url.is_some() || manga.description.is_some()
}

pub fn strip_query(url: &str) -> &str {
	match url.split_once('?') {
		Some((base, _)) => base,
		None => url,
	}
}

pub fn sanitize_version_token(raw: &str) -> Option<String> {
	let mut s = raw.trim();
	if let Some(rest) = s.strip_prefix("W/").or_else(|| s.strip_prefix("w/")) {
		s = rest.trim();
	}
	s = s.trim_matches('"').trim();
	if s.is_empty() {
		return None;
	}
	let mut out = String::with_capacity(s.len());
	let mut last_dash = false;
	for ch in s.chars() {
		if ch.is_ascii_alphanumeric() || ch == '_' {
			out.push(ch);
			last_dash = false;
		} else if ch == '-' || ch == ' ' || ch == ':' || ch == ',' || ch == '.' {
			if !out.is_empty() && !last_dash {
				out.push('-');
				last_dash = true;
			}
		}
	}
	while out.ends_with('-') {
		out.pop();
	}
	(!out.is_empty()).then_some(out)
}

pub fn set_query_param(url: &str, key: &str, value: &str) -> String {
	let (base, query) = match url.split_once('?') {
		Some((b, q)) => (b, Some(q)),
		None => (url, None),
	};
	let key_eq = aidoku::alloc::format!("{key}=");
	let mut kept = aidoku::alloc::Vec::new();
	if let Some(q) = query {
		for part in q.split('&') {
			if part.is_empty() || part == key || part.starts_with(&key_eq) {
				continue;
			}
			// Drop legacy timestamp cache-buster when switching to deterministic ETag `v`.
			if key == "v" && (part == "t" || part.starts_with("t=")) {
				continue;
			}
			kept.push(part);
		}
	}
	if kept.is_empty() {
		aidoku::alloc::format!("{base}?{key}={value}")
	} else {
		aidoku::alloc::format!("{base}?{}&{key}={value}", kept.join("&"))
	}
}

pub fn resolve_refreshed_cover_url(
	existing: Option<&str>,
	fresh: &str,
	version_token: Option<&str>,
) -> String {
	if let Some(v) = version_token.filter(|v| !v.is_empty()) {
		return set_query_param(fresh, "v", v);
	}
	if let Some(ex) = existing
		&& strip_query(ex) == strip_query(fresh)
	{
		return String::from(ex);
	}
	String::from(fresh)
}

pub fn cache_bust_cover_url(url: &str, timestamp: i64) -> String {
	set_query_param(url, "t", &aidoku::alloc::format!("{timestamp}"))
}

pub fn full_chapter_list_url(base_url: &str, manga_key: &str) -> String {
	let base = base_url.trim_end_matches('/');
	let trimmed = manga_key.trim_start_matches('/');
	if let Some(rest) = trimmed.strip_prefix("series/")
		&& let Some(id) = rest.split('/').next().filter(|s| !s.is_empty())
	{
		return aidoku::alloc::format!("{base}/series/{id}/full-chapter-list");
	}
	let full = aidoku::alloc::format!("{base}/{trimmed}");
	full.rfind('/')
		.map(|pos| aidoku::alloc::format!("{}/full-chapter-list", &full[..pos]))
		.unwrap_or(full)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn cache_bust_cover_url_replaces_only_t_param() {
		assert_eq!(
			cache_bust_cover_url(
				"https://temp.compsci88.com/cover/normal/01J76XY7E9FNDZ1DBBM6PBJPFK.webp",
				1_798_000_000
			),
			"https://temp.compsci88.com/cover/normal/01J76XY7E9FNDZ1DBBM6PBJPFK.webp?t=1798000000"
		);
		assert_eq!(
			cache_bust_cover_url(
				"https://temp.compsci88.com/cover/normal/01ABC.webp?t=111",
				222
			),
			"https://temp.compsci88.com/cover/normal/01ABC.webp?t=222"
		);
		assert_eq!(
			cache_bust_cover_url(
				"https://temp.compsci88.com/cover/normal/01ABC.webp?foo=1&t=10&bar=2",
				999
			),
			"https://temp.compsci88.com/cover/normal/01ABC.webp?foo=1&bar=2&t=999"
		);
	}

	#[test]
	fn full_chapter_list_url_handles_with_and_without_slug() {
		assert_eq!(
			full_chapter_list_url(
				"https://weebcentral.com",
				"/series/01J76XY7E9FNDZ1DBBM6PBJPFK/One-Piece"
			),
			"https://weebcentral.com/series/01J76XY7E9FNDZ1DBBM6PBJPFK/full-chapter-list"
		);
		assert_eq!(
			full_chapter_list_url(
				"https://weebcentral.com",
				"/series/01J76XY7E9FNDZ1DBBM6PBJPFK"
			),
			"https://weebcentral.com/series/01J76XY7E9FNDZ1DBBM6PBJPFK/full-chapter-list"
		);
		assert_eq!(
			full_chapter_list_url(
				"https://weebcentral.com",
				"/series/01J76XY7E9FNDZ1DBBM6PBJPFK/"
			),
			"https://weebcentral.com/series/01J76XY7E9FNDZ1DBBM6PBJPFK/full-chapter-list"
		);
	}

	#[test]
	fn is_metadata_refresh_distinguishes_card_from_loaded_manga() {
		let card = aidoku::Manga {
			key: "/series/01ABC/Test".into(),
			title: "Test".into(),
			cover: Some("https://temp.compsci88.com/cover/normal/01ABC.webp".into()),
			authors: Some(aidoku::alloc::vec!["Author".into()]),
			tags: Some(aidoku::alloc::vec!["Romance".into(), "Manga".into()]),
			status: aidoku::MangaStatus::Ongoing,
			content_rating: aidoku::ContentRating::Safe,
			viewer: aidoku::Viewer::RightToLeft,
			..Default::default()
		};
		assert!(!is_metadata_refresh(&card));

		let mut with_url = card.clone();
		with_url.url = Some("https://weebcentral.com/series/01ABC/Test".into());
		assert!(is_metadata_refresh(&with_url));

		let mut with_desc = card;
		with_desc.description = Some("Synopsis".into());
		assert!(is_metadata_refresh(&with_desc));
	}

	#[test]
	fn metadata_parsers_match_weebcentral_values() {
		assert_eq!(parse_status("Complete"), aidoku::MangaStatus::Completed);
		assert_eq!(parse_status("Ongoing"), aidoku::MangaStatus::Ongoing);
		assert_eq!(parse_status("Hiatus"), aidoku::MangaStatus::Hiatus);
		assert_eq!(parse_status("Canceled"), aidoku::MangaStatus::Cancelled);
		assert_eq!(parse_status("Other"), aidoku::MangaStatus::Unknown);

		assert_eq!(
			parse_content_rating(&aidoku::alloc::vec!["Action".into(), "Mature".into()]),
			aidoku::ContentRating::NSFW
		);
		assert_eq!(
			parse_content_rating(&aidoku::alloc::vec!["Ecchi".into()]),
			aidoku::ContentRating::Suggestive
		);
		assert_eq!(
			parse_content_rating(&aidoku::alloc::vec!["Comedy".into()]),
			aidoku::ContentRating::Safe
		);

		assert_eq!(parse_viewer("Manhwa"), aidoku::Viewer::Webtoon);
		assert_eq!(parse_viewer("Manhua"), aidoku::Viewer::Webtoon);
		assert_eq!(parse_viewer("Manga"), aidoku::Viewer::RightToLeft);
	}

	#[test]
	fn sanitize_and_resolve_cover_version_url() {
		assert_eq!(
			sanitize_version_token("\"6b020b9f-12324\""),
			Some(String::from("6b020b9f-12324"))
		);
		assert_eq!(
			sanitize_version_token("W/\"abc-123\""),
			Some(String::from("abc-123"))
		);
		assert_eq!(
			sanitize_version_token("Sat, 21 Nov 2026 21:22:39 GMT"),
			Some(String::from("Sat-21-Nov-2026-21-22-39-GMT"))
		);
		assert_eq!(sanitize_version_token("   \"\"  "), None);

		let base = "https://temp.compsci88.com/cover/normal/01ABC.webp";
		// Unchanged ETag yields byte-for-byte identical URL (no reload/flash).
		let existing = "https://temp.compsci88.com/cover/normal/01ABC.webp?v=6b020b9f-12324";
		assert_eq!(
			resolve_refreshed_cover_url(Some(existing), base, Some("6b020b9f-12324")),
			existing
		);
		// Changed ETag updates `?v=`.
		assert_eq!(
			resolve_refreshed_cover_url(Some(existing), base, Some("7c999999-11111")),
			"https://temp.compsci88.com/cover/normal/01ABC.webp?v=7c999999-11111"
		);
		// Legacy `?t=` is replaced with deterministic `?v=`.
		assert_eq!(
			resolve_refreshed_cover_url(
				Some("https://temp.compsci88.com/cover/normal/01ABC.webp?t=123"),
				"https://temp.compsci88.com/cover/normal/01ABC.webp?t=123",
				Some("etag-1")
			),
			"https://temp.compsci88.com/cover/normal/01ABC.webp?v=etag-1"
		);
		// Missing version (transient HEAD failure) preserves existing URL if same base.
		assert_eq!(
			resolve_refreshed_cover_url(Some(existing), base, None),
			existing
		);
		// Different base falls back to fresh URL.
		assert_eq!(
			resolve_refreshed_cover_url(
				Some("https://temp.compsci88.com/cover/normal/01OTHER.webp?v=1"),
				base,
				None
			),
			base
		);
	}
}
