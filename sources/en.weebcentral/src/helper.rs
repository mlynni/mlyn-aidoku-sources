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

pub fn is_metadata_refresh(manga: &aidoku::Manga) -> bool {
	manga.url.is_some()
		|| manga.description.is_some()
		|| manga.tags.is_some()
		|| manga.authors.is_some()
}

pub fn cache_bust_cover_url(url: &str, timestamp: i64) -> String {
	let (base, query) = match url.split_once('?') {
		Some((b, q)) => (b, Some(q)),
		None => (url, None),
	};
	let mut kept = aidoku::alloc::Vec::new();
	if let Some(q) = query {
		for part in q.split('&') {
			if part.is_empty() || part.starts_with("t=") || part == "t" {
				continue;
			}
			kept.push(part);
		}
	}
	if kept.is_empty() {
		aidoku::alloc::format!("{base}?t={timestamp}")
	} else {
		aidoku::alloc::format!("{base}?{}&t={timestamp}", kept.join("&"))
	}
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
			..Default::default()
		};
		assert!(!is_metadata_refresh(&card));

		let mut with_url = card.clone();
		with_url.url = Some("https://weebcentral.com/series/01ABC/Test".into());
		assert!(is_metadata_refresh(&with_url));

		let mut with_desc = card.clone();
		with_desc.description = Some("Synopsis".into());
		assert!(is_metadata_refresh(&with_desc));

		let mut with_tags = card.clone();
		with_tags.tags = Some(aidoku::alloc::vec!["Romance".into()]);
		assert!(is_metadata_refresh(&with_tags));

		let mut with_authors = card;
		with_authors.authors = Some(aidoku::alloc::vec!["Author".into()]);
		assert!(is_metadata_refresh(&with_authors));
	}
}
