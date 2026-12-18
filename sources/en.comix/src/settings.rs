use crate::helpers;
use aidoku::{
	alloc::{String, Vec, format, string::ToString, vec},
	imports::defaults::{DefaultValue, defaults_get, defaults_set},
};

pub const DEFAULT_MIRROR: &str = "https://comix.li";
pub const ST_MIRROR: &str = "https://comix.st";
pub const WS_MIRROR: &str = "https://comix.ws";
pub const HUB_URL: &str = "https://mycomix.info/";
pub const KNOWN_MIRRORS: &[&str] = &[DEFAULT_MIRROR, ST_MIRROR, WS_MIRROR];

pub const VERIFY_KEY: &str = "verify";
pub const VERIFY_ST_KEY: &str = "verifySt";
pub const VERIFY_WS_KEY: &str = "verifyWs";

const MIRROR_KEY: &str = "mirror";
const CUSTOM_MIRROR_KEY: &str = "customMirror";
const THUMBNAIL_QUALITY_KEY: &str = "thumbnailQuality";
const CONTENT_RATING_KEY: &str = "contentRating";
const DEDUPED_CHAPTER_KEY: &str = "dedupedChapter";
const SCANLATOR_BLACKLIST_KEY: &str = "scanlatorBlacklist";
const SHOW_SCORE_KEY: &str = "showScore";
const SHOW_EXTRA_INFO_KEY: &str = "showExtraInfo";
const ALT_NAMES_IN_DESC_KEY: &str = "altNamesInDesc";
const SHOW_TAGS_IN_GENRES_KEY: &str = "showTagsInGenres";

const DEFAULT_TYPES_KEY: &str = "defaultTypes";
const DEFAULT_DEMOGRAPHICS_KEY: &str = "defaultDemographics";
const BLOCKED_GENRES_KEY: &str = "blockedGenres";
const PREFERRED_GROUP_PREFIX: &str = "preferredGroup.";
const WAF_PASS_KEY: &str = "wafPass";
const WAF_PASS_ST_KEY: &str = "wafPassSt";
const WAF_PASS_WS_KEY: &str = "wafPassWs";
const SITE_KEY_CACHE_KEY: &str = "siteKeyCache";
const SITE_KEY_CACHE_ST_KEY: &str = "siteKeyCacheSt";
const SITE_KEY_CACHE_WS_KEY: &str = "siteKeyCacheWs";

fn is_retired_host(url: &str) -> bool {
	helpers::host_of(url).eq_ignore_ascii_case("comix.to")
}

fn normalize_origin(raw: &str) -> Option<String> {
	let trimmed = raw.trim();
	if trimmed.is_empty() {
		return None;
	}
	let host = trimmed
		.strip_prefix("https://")
		.or_else(|| trimmed.strip_prefix("http://"))
		.unwrap_or(trimmed)
		.split(['/', '?', '#'])
		.next()
		.unwrap_or("")
		.trim();
	if host.is_empty()
		|| !host.contains('.')
		|| host.eq_ignore_ascii_case("comix.to")
		|| host.eq_ignore_ascii_case("www.comix.to")
	{
		return None;
	}
	Some(format!("https://{host}"))
}

pub fn base_url() -> String {
	if let Some(custom) = defaults_get::<String>(CUSTOM_MIRROR_KEY) {
		if let Some(origin) = normalize_origin(&custom) {
			return origin;
		}
		if !custom.trim().is_empty() {
			defaults_set(CUSTOM_MIRROR_KEY, DefaultValue::Null);
		}
	}

	if let Some(saved) = defaults_get::<String>(MIRROR_KEY) {
		if is_retired_host(&saved) {
			defaults_set(MIRROR_KEY, DefaultValue::String(DEFAULT_MIRROR.into()));
			defaults_set(VERIFY_KEY, DefaultValue::Null);
			defaults_set(WAF_PASS_KEY, DefaultValue::Null);
			defaults_set(SITE_KEY_CACHE_KEY, DefaultValue::Null);
			return DEFAULT_MIRROR.into();
		}
		if let Some(origin) = normalize_origin(&saved) {
			return origin;
		}
	}

	DEFAULT_MIRROR.into()
}

pub fn apply_active_mirror(origin: &str) {
	let Some(norm) = normalize_origin(origin) else {
		return;
	};
	if KNOWN_MIRRORS
		.iter()
		.any(|m| m.eq_ignore_ascii_case(&norm))
	{
		defaults_set(MIRROR_KEY, DefaultValue::String(norm));
		defaults_set(CUSTOM_MIRROR_KEY, DefaultValue::Null);
	} else {
		defaults_set(CUSTOM_MIRROR_KEY, DefaultValue::String(norm));
	}
}

fn verify_key_for(url: &str) -> &'static str {
	let host = helpers::host_of(url);
	if host.eq_ignore_ascii_case("comix.ws") {
		VERIFY_WS_KEY
	} else if host.eq_ignore_ascii_case("comix.st") {
		VERIFY_ST_KEY
	} else {
		VERIFY_KEY
	}
}

fn waf_pass_key_for(url: &str) -> String {
	let host = helpers::host_of(url);
	if host.eq_ignore_ascii_case("comix.ws") {
		WAF_PASS_WS_KEY.into()
	} else if host.eq_ignore_ascii_case("comix.st") {
		WAF_PASS_ST_KEY.into()
	} else if host.eq_ignore_ascii_case("comix.li") || host.is_empty() {
		WAF_PASS_KEY.into()
	} else {
		format!("wafPass_{host}")
	}
}

fn site_key_cache_key_for(url: &str) -> String {
	let host = helpers::host_of(url);
	if host.eq_ignore_ascii_case("comix.ws") {
		SITE_KEY_CACHE_WS_KEY.into()
	} else if host.eq_ignore_ascii_case("comix.st") {
		SITE_KEY_CACHE_ST_KEY.into()
	} else if host.eq_ignore_ascii_case("comix.li") || host.is_empty() {
		SITE_KEY_CACHE_KEY.into()
	} else {
		format!("siteKeyCache_{host}")
	}
}

/// Keeps the "Verify" menu entry of the active mirror in sync with reality.
///
/// Aidoku shows a login item as "logged in" whenever its settings key is non-empty, but it only
/// sets that key after the manual WebView check finishes. Comix often passes its check on its own
/// while loading pages, so we flip the key ourselves based on whether the site actually loaded.
pub fn mark_verified(ok: bool) {
	let active = base_url();
	let key = verify_key_for(&active);
	let current = defaults_get::<String>(key).is_some_and(|s| !s.is_empty());
	if ok == current {
		return;
	}
	if ok {
		defaults_set(key, DefaultValue::String("logged_in".into()));
	} else {
		defaults_set(key, DefaultValue::Null);
	}
}

pub fn waf_pass_for(url: &str) -> Option<String> {
	let key = waf_pass_key_for(url);
	defaults_get::<String>(&key).filter(|s| !s.trim().is_empty())
}

pub fn set_waf_pass_for(url: &str, token: &str) {
	let waf_key = waf_pass_key_for(url);
	let trimmed = token.trim();
	if trimmed.is_empty() {
		defaults_set(&waf_key, DefaultValue::Null);
		return;
	}
	if defaults_get::<String>(&waf_key).as_deref() != Some(trimmed) {
		defaults_set(&waf_key, DefaultValue::String(trimmed.into()));
	}
	let verify_key = verify_key_for(url);
	if defaults_get::<String>(verify_key)
		.as_deref()
		.is_none_or(str::is_empty)
	{
		defaults_set(verify_key, DefaultValue::String("logged_in".into()));
	}
}

pub fn cached_site_key() -> Option<String> {
	let active = base_url();
	let key = site_key_cache_key_for(&active);
	defaults_get::<String>(&key).filter(|s| !s.trim().is_empty())
}

pub fn set_cached_site_key(val: Option<&str>) {
	let active = base_url();
	set_cached_site_key_for(&active, val);
}

pub fn set_cached_site_key_for(url: &str, val: Option<&str>) {
	let key = site_key_cache_key_for(url);
	match val.map(str::trim).filter(|s| !s.is_empty()) {
		Some(v) => defaults_set(&key, DefaultValue::String(v.into())),
		None => defaults_set(&key, DefaultValue::Null),
	}
}

pub fn alternate_mirrors(url: &str) -> Vec<String> {
	let cur_host = helpers::host_of(url);
	if !cur_host.starts_with("comix.") {
		return Vec::new();
	}
	let mut out = Vec::new();
	for &mirror in KNOWN_MIRRORS {
		let m_host = helpers::host_of(mirror);
		if m_host.eq_ignore_ascii_case(cur_host) {
			continue;
		}
		out.push(helpers::replace_origin(url, mirror));
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn alternate_mirrors_skips_retired_and_current_host() {
		assert_eq!(
			alternate_mirrors("https://comix.li/static/poster.jpg"),
			vec![
				"https://comix.st/static/poster.jpg",
				"https://comix.ws/static/poster.jpg",
			]
		);
		assert_eq!(
			alternate_mirrors("https://comix.to/title/abc"),
			vec![
				"https://comix.li/title/abc",
				"https://comix.st/title/abc",
				"https://comix.ws/title/abc",
			]
		);
		assert!(alternate_mirrors("https://cdn.example.com/a.jpg").is_empty());
	}
}

pub fn thumbnail_quality() -> String {
	defaults_get::<String>(THUMBNAIL_QUALITY_KEY).unwrap_or_else(|| "large".into())
}

pub fn content_rating() -> String {
	defaults_get::<String>(CONTENT_RATING_KEY).unwrap_or_else(|| "suggestive".into())
}

pub fn content_ratings_up_to(rating: &str) -> Vec<&'static str> {
	match rating {
		"safe" => vec!["safe"],
		"suggestive" => vec!["safe", "suggestive"],
		"erotica" => vec!["safe", "suggestive", "erotica"],
		"pornographic" | "all" | "" => vec!["safe", "suggestive", "erotica", "pornographic"],
		_ => vec!["safe", "suggestive"],
	}
}

pub fn default_types() -> Vec<String> {
	defaults_get::<Vec<String>>(DEFAULT_TYPES_KEY).unwrap_or_else(|| {
		vec![
			"manga".into(),
			"manhwa".into(),
			"manhua".into(),
			"other".into(),
		]
	})
}

pub fn default_demographics() -> Vec<String> {
	defaults_get::<Vec<String>>(DEFAULT_DEMOGRAPHICS_KEY)
		.unwrap_or_else(|| vec!["3".into(), "4".into(), "1".into(), "2".into()])
}

pub fn blocked_genres() -> Vec<String> {
	defaults_get::<Vec<String>>(BLOCKED_GENRES_KEY).unwrap_or_default()
}

pub fn dedup_chapters() -> bool {
	defaults_get::<bool>(DEDUPED_CHAPTER_KEY).unwrap_or(false)
}

pub fn scanlator_blacklist() -> Vec<String> {
	defaults_get::<String>(SCANLATOR_BLACKLIST_KEY)
		.unwrap_or_default()
		.split(',')
		.map(|s| s.trim().to_ascii_lowercase())
		.filter(|s| !s.is_empty())
		.collect()
}

pub fn preferred_group(manga_key: &str) -> Option<String> {
	let key = format!("{PREFERRED_GROUP_PREFIX}{manga_key}");
	defaults_get::<String>(&key)
		.map(|s| s.trim().to_string())
		.filter(|s| !s.is_empty())
}

pub fn set_preferred_group(manga_key: &str, group: &str) {
	let trimmed = group.trim();
	if trimmed.is_empty() {
		return;
	}
	let key = format!("{PREFERRED_GROUP_PREFIX}{manga_key}");
	defaults_set(&key, DefaultValue::String(trimmed.into()));
}

pub fn show_score() -> bool {
	defaults_get::<bool>(SHOW_SCORE_KEY).unwrap_or(true)
}

pub fn show_extra_info() -> bool {
	defaults_get::<bool>(SHOW_EXTRA_INFO_KEY).unwrap_or(true)
}

pub fn alt_names_in_desc() -> bool {
	defaults_get::<bool>(ALT_NAMES_IN_DESC_KEY).unwrap_or(false)
}

pub fn show_tags_in_genres() -> bool {
	defaults_get::<bool>(SHOW_TAGS_IN_GENRES_KEY).unwrap_or(false)
}

pub fn reset_filters() {
	defaults_set(CONTENT_RATING_KEY, DefaultValue::Null);
	defaults_set(DEFAULT_TYPES_KEY, DefaultValue::Null);
	defaults_set(DEFAULT_DEMOGRAPHICS_KEY, DefaultValue::Null);
	defaults_set(BLOCKED_GENRES_KEY, DefaultValue::Null);
}
