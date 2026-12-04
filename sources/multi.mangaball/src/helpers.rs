use aidoku::alloc::{String, Vec};

// Chapters also use legacy and regional codes.
const LANGUAGE_ALIASES: [(&str, &[&str]); 5] = [
	("es", &["es-la", "es-419"]),
	("ja", &["jp"]),
	("ko", &["kr"]),
	("pt", &["pt-pt"]),
	("zh", &["cn", "zh-hk", "zh-hans", "zh-hant"]),
];

// The site's types group original languages.
const TYPES: [(&str, &[&str]); 4] = [
	("manga", &["ja", "jp"]),
	("manhwa", &["ko", "kr"]),
	("manhua", &["cn", "zh", "zh-hk", "zh-hans", "zh-hant"]),
	("comics", &["en"]),
];

pub enum Link {
	Title(String),
	Chapter(String),
}

// Title URLs append a slug or ID.
pub fn parse_link(url: &str) -> Option<Link> {
	let trimmed = url.trim();
	let path = trimmed
		.strip_prefix("https://mangaball.net")
		.or_else(|| trimmed.strip_prefix("http://mangaball.net"))
		.or_else(|| trimmed.strip_prefix("https://mangaball.com"))
		.or_else(|| trimmed.strip_prefix("http://mangaball.com"))?;
	let title_id = path
		.strip_prefix("/title-detail/")
		.and_then(|sub| sub.split(['/', '?', '#']).next())
		.filter(|seg| !seg.is_empty())
		.map(|seg| {
			let candidate = seg.split('-').next().unwrap_or(seg);
			if candidate.len() == 24 && candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
				candidate.into()
			} else {
				seg.into()
			}
		});
	if let Some(id) = title_id {
		return Some(Link::Title(id));
	}
	let chapter_id = path
		.strip_prefix("/chapter-detail/")
		.and_then(|sub| sub.split(['/', '?', '#']).next())
		.filter(|seg| !seg.is_empty())
		.map(String::from);
	chapter_id.map(Link::Chapter)
}

pub fn site_languages(languages: Vec<String>) -> Vec<(String, String)> {
	let mut codes = Vec::new();
	for language in languages {
		let aliases = LANGUAGE_ALIASES
			.iter()
			.find(|(code, _)| *code == language)
			.map(|(_, aliases)| *aliases)
			.unwrap_or_default();
		codes.extend(
			aliases
				.iter()
				.map(|alias| ((*alias).into(), language.clone())),
		);
		codes.push((language.to_lowercase(), language));
	}
	codes
}

pub fn title_type(original_language: &str) -> Option<&'static str> {
	TYPES
		.iter()
		.find(|(_, languages)| languages.contains(&original_language))
		.map(|(kind, _)| *kind)
}
