use crate::models::HarvestedChapter;
use aidoku::{
	HashMap,
	alloc::{
		String, Vec, format,
		string::ToString,
	},
	imports::std::current_date,
};

pub fn resolve_url(base_url: &str, raw: &str) -> String {
	let trimmed = raw.trim();
	if trimmed.starts_with("http://") || trimmed.starts_with("https://") || trimmed.starts_with("data:") {
		return trimmed.to_string();
	}
	if trimmed.starts_with("//") {
		return format!("https:{trimmed}");
	}
	let base = base_url.trim_end_matches('/');
	if trimmed.starts_with('/') {
		format!("{base}{trimmed}")
	} else {
		format!("{base}/{trimmed}")
	}
}

/// Swap Comix cover size suffixes while avoiding non-existent sizes (`@100.jpg` often isn't generated).
pub fn apply_cover_quality(url: &str, quality: &str) -> String {
	if let Some(pos) = url.rfind("/images/covers/") {
		let (prefix, suffix) = url.split_at(pos);
		let cleaned = suffix
			.replace("@280.jpg", ".jpg")
			.replace("@280.jpeg", ".jpeg")
			.replace("@280.webp", ".webp")
			.replace("@100.jpg", ".jpg")
			.replace("@100.webp", ".webp");
		return match quality {
			"medium" | "small" => {
				if let Some(base) = cleaned.strip_suffix(".jpg") {
					format!("{prefix}{base}@280.jpg")
				} else if let Some(base) = cleaned.strip_suffix(".webp") {
					format!("{prefix}{base}@280.webp")
				} else {
					format!("{prefix}{cleaned}")
				}
			}
			_ => format!("{prefix}{cleaned}"),
		};
	}
	url.to_string()
}

pub fn extract_path(url_or_path: &str) -> String {
	let s = url_or_path.trim();
	if let Some(rest) = s
		.strip_prefix("https://")
		.or_else(|| s.strip_prefix("http://"))
	{
		if let Some(slash) = rest.find('/') {
			return rest[slash..].split(['?', '#']).next().unwrap_or("/").to_string();
		}
		return "/".into();
	}
	if s.starts_with('/') {
		s.split(['?', '#']).next().unwrap_or("/").to_string()
	} else {
		format!("/{}", s.split(['?', '#']).next().unwrap_or(s))
	}
}

pub fn extract_hid_from_url(url_or_path: &str) -> Option<String> {
	let path = extract_path(url_or_path);
	let rest = path.strip_prefix("/title/")?;
	let seg = rest.split('/').next()?;
	let hid = seg.split('-').next().unwrap_or(seg).trim();
	(!hid.is_empty()).then(|| hid.to_string())
}

pub fn extract_initial_data_json(html: &str) -> Option<&str> {
	let marker_pos = html
		.find("id=\"initial-data\"")
		.or_else(|| html.find("id='initial-data'"))?;
	let after_marker = &html[marker_pos..];
	let gt_offset = after_marker.find('>')?;
	let content_start = &after_marker[gt_offset + 1..];
	let end_offset = content_start.find("</script>")?;
	Some(content_start[..end_offset].trim())
}

pub fn host_of(url: &str) -> &str {
	let after_scheme = url
		.trim()
		.strip_prefix("https://")
		.or_else(|| url.trim().strip_prefix("http://"))
		.unwrap_or(url.trim());
	let host = after_scheme
		.split(['/', ':', '?', '#'])
		.next()
		.unwrap_or("");
	host.strip_prefix("www.").unwrap_or(host)
}

pub fn replace_origin(url: &str, new_origin: &str) -> String {
	let base = new_origin.trim().trim_end_matches('/');
	let trimmed = url.trim();
	if let Some(rest) = trimmed
		.strip_prefix("https://")
		.or_else(|| trimmed.strip_prefix("http://"))
	{
		if let Some(slash) = rest.find('/') {
			return format!("{base}{}", &rest[slash..]);
		}
		return base.to_string();
	}
	if trimmed.starts_with('/') {
		format!("{base}{trimmed}")
	} else {
		format!("{base}/{trimmed}")
	}
}

pub fn is_waf_or_cf_html(html: &str) -> bool {
	html.contains("<title>Security check</title>")
		|| html.contains("<title>Just a moment...</title>")
		|| html.contains("/@waf/challenge")
		|| html.contains("cf-mitigated")
}

pub fn is_domain_move_html(html: &str) -> bool {
	!html.contains("/dist/main-")
		&& (html.contains("We're moving to a new domain")
			|| html.contains("DOMAIN MOVE")
			|| (html.contains("mycomix.info") && !html.contains("id=\"initial-data\"")))
}

/// Extracts official mirror origins from `mycomix.info` (`section[aria-labelledby=domains-title]`).
pub fn parse_hub_domains(html: &str) -> Vec<String> {
	let section_start = html
		.find("aria-labelledby=\"domains-title\"")
		.or_else(|| html.find("aria-labelledby='domains-title'"))
		.or_else(|| html.find("aria-labelledby=domains-title"));
	let scope = match section_start {
		Some(idx) => {
			let after = &html[idx..];
			let end = after.find("</section>").unwrap_or(after.len());
			&after[..end]
		}
		None => return Vec::new(),
	};

	let mut out = Vec::new();
	let mut cursor = 0;
	while let Some(pos) = scope[cursor..].find("href=") {
		let after_attr = &scope[cursor + pos + 5..];
		let quote = match after_attr.as_bytes().first().copied() {
			Some(b'"') | Some(b'\'') => after_attr.as_bytes()[0] as char,
			_ => {
				cursor += pos + 5;
				continue;
			}
		};
		let val_slice = &after_attr[1..];
		let Some(end_q) = val_slice.find(quote) else {
			break;
		};
		let href = val_slice[..end_q].trim();
		if let Some(after_scheme) = href.strip_prefix("https://") {
			let host = after_scheme
				.split(['/', '?', '#'])
				.next()
				.unwrap_or("")
				.trim();
			let bare = host.strip_prefix("www.").unwrap_or(host);
			if !bare.is_empty()
				&& !bare.eq_ignore_ascii_case("mycomix.info")
				&& !bare.eq_ignore_ascii_case("comix.to")
			{
				let origin = format!("https://{host}");
				if !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&origin)) {
					out.push(origin);
				}
			}
		}
		cursor += pos + 5 + 1 + end_q + 1;
	}
	out
}

pub fn parse_relative_date(token: &str) -> Option<i64> {
	let now = current_date();
	let s = token.trim().to_ascii_lowercase();
	if s.is_empty() {
		return None;
	}
	if s == "just now" || s == "today" || s == "now" {
		return Some(now);
	}
	if s == "yesterday" {
		return Some(now - 86400);
	}

	let cleaned = s.strip_suffix("ago").unwrap_or(&s).trim();
	let mut num = String::new();
	let mut unit = String::new();

	for c in cleaned.chars() {
		if c.is_ascii_digit() && unit.is_empty() {
			num.push(c);
		} else if c.is_ascii_alphabetic() {
			unit.push(c);
		} else if !c.is_whitespace() {
			return None;
		}
	}

	let n: i64 = num.parse().ok()?;
	let seconds = match unit.as_str() {
		"s" | "sec" | "secs" | "second" | "seconds" => n,
		"m" | "min" | "mins" | "minute" | "minutes" => n * 60,
		"h" | "hr" | "hrs" | "hour" | "hours" => n * 3600,
		"d" | "day" | "days" => n * 86400,
		"w" | "wk" | "wks" | "week" | "weeks" => n * 7 * 86400,
		"mo" | "mos" | "month" | "months" => n * 30 * 86400,
		"y" | "yr" | "yrs" | "year" | "years" => n * 365 * 86400,
		_ => return None,
	};

	Some(now - seconds)
}

pub fn extract_relative_date(text: &str) -> Option<i64> {
	let trimmed = text.trim();
	if let Some(ts) = parse_relative_date(trimmed) {
		return Some(ts);
	}

	let lower = trimmed.to_ascii_lowercase();
	if lower.contains("just now") {
		return Some(current_date());
	}
	if lower.contains("yesterday") {
		return Some(current_date() - 86400);
	}

	// Scan backwards for `<num><unit> ago` or `<num> <unit> ago`
	let words: Vec<&str> = lower.split_whitespace().collect();
	for idx in (0..words.len()).rev() {
		if let Some(ts) = parse_relative_date(words[idx]) {
			return Some(ts);
		}
		if idx > 0 {
			let pair = format!("{} {}", words[idx - 1], words[idx]);
			if let Some(ts) = parse_relative_date(&pair) {
				return Some(ts);
			}
		}
	}

	None
}

pub fn format_chapter_num(num: f32) -> String {
	let raw = num.to_string();
	if let Some(stripped) = raw.strip_suffix(".0") {
		stripped.to_string()
	} else {
		raw
	}
}

pub fn format_number_commas(n: i64) -> String {
	let digits = n.to_string();
	if digits.len() <= 3 {
		return digits;
	}
	let mut out = String::new();
	for (i, ch) in digits.chars().rev().enumerate() {
		if i > 0 && i % 3 == 0 && ch != '-' {
			out.push(',');
		}
		out.push(ch);
	}
	out.chars().rev().collect()
}

pub fn format_score(avg: f64, count: Option<i64>) -> String {
	let scaled = (avg * 100.0 + 0.5) as i64;
	let whole = scaled / 100;
	let frac = (scaled % 100).abs();
	match count.filter(|&c| c > 0) {
		Some(c) => format!("★ {whole}.{frac:02} ({})", format_number_commas(c)),
		None => format!("★ {whole}.{frac:02}"),
	}
}

pub fn chapter_group_label(ch: &HarvestedChapter) -> Option<&str> {
	let name = ch
		.group
		.as_ref()
		.map(|g| g.name.trim())
		.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"));
	if let Some(name) = name {
		Some(name)
	} else if ch.group.as_ref().is_some_and(|g| g.is_official) {
		Some("Official")
	} else {
		None
	}
}

pub fn is_chapter_blacklisted(ch: &HarvestedChapter, blacklist: &[String]) -> bool {
	if blacklist.is_empty() {
		return false;
	}
	ch.group.as_ref().is_some_and(|g| {
		let name_lower = g.name.trim().to_ascii_lowercase();
		let id_str = g.id.map(|id| id.to_string()).unwrap_or_default();
		blacklist
			.iter()
			.any(|b| b == &name_lower || (!id_str.is_empty() && b == &id_str))
	})
}

pub fn sort_fallback_chapters(
	chapters: &mut [HarvestedChapter],
	preferred_group: Option<&str>,
) {
	let preferred = preferred_group.map(str::trim).filter(|s| !s.is_empty());
	chapters.sort_by(|a, b| {
		if let Some(pref) = preferred {
			let a_pref = chapter_group_label(a).is_some_and(|g| g.eq_ignore_ascii_case(pref));
			let b_pref = chapter_group_label(b).is_some_and(|g| g.eq_ignore_ascii_case(pref));
			if a_pref != b_pref {
				return b_pref.cmp(&a_pref);
			}
		}
		if a.id == b.id && is_official_like(a) == is_official_like(b) && a.votes == b.votes {
			core::cmp::Ordering::Equal
		} else if is_better_chapter(a, b) {
			core::cmp::Ordering::Less
		} else {
			core::cmp::Ordering::Greater
		}
	});
}

fn is_official_like(ch: &HarvestedChapter) -> bool {
	ch.group.as_ref().is_some_and(|g| {
		g.is_official || g.id == Some(10702) || g.name.eq_ignore_ascii_case("official")
	})
}

fn is_better_chapter(new_ch: &HarvestedChapter, cur: &HarvestedChapter) -> bool {
	let off_new = is_official_like(new_ch);
	let off_cur = is_official_like(cur);
	if off_new != off_cur {
		return off_new;
	}
	if new_ch.votes != cur.votes {
		return new_ch.votes > cur.votes;
	}
	new_ch.id > cur.id
}

pub fn dedup_insert(map: &mut HashMap<String, HarvestedChapter>, ch: HarvestedChapter) {
	let key = format_chapter_num(ch.number);
	let replace = match map.get(&key) {
		None => true,
		Some(cur) => is_better_chapter(&ch, cur),
	};
	if replace {
		map.insert(key, ch);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use aidoku::alloc::vec;

	#[test]
	fn parse_hub_domains_extracts_official_mirrors_only() {
		let html = r#"
			<section aria-labelledby="domains-title">
				<ul>
					<li><a href="https://comix.li">comix.li</a></li>
					<li><a href="https://comix.st/">comix.st</a></li>
					<li><a href="https://comix.ws">comix.ws</a></li>
				</ul>
			</section>
			<section aria-labelledby="hub-domains-title">
				<a href="https://mycomix.info/">mycomix.info</a>
			</section>
			<section aria-labelledby="community-title">
				<a href="https://comix.li/community">Community</a>
				<a href="https://discord.gg/at5d9rkfUy">Discord</a>
			</section>
		"#;
		assert_eq!(
			parse_hub_domains(html),
			vec![
				"https://comix.li",
				"https://comix.st",
				"https://comix.ws",
			]
		);
	}

	#[test]
	fn domain_move_detection_distinguishes_retired_notice_from_site() {
		let moved = r#"<html><title>We're moving to a new domain - Comix</title><body>Find the new domain mycomix.info</body></html>"#;
		let live = r#"<html><head><script type="module" src="/assets/build/35595e/dist/main-abc.js"></script></head><body><script id="initial-data">{}</script></body></html>"#;
		assert!(is_domain_move_html(moved));
		assert!(!is_domain_move_html(live));
	}

	fn make_chapter(id: i64, name: &str, votes: i64, is_official: bool) -> HarvestedChapter {
		HarvestedChapter {
			id,
			number: 10.0,
			volume: None,
			url: String::new(),
			text: String::new(),
			name: None,
			votes,
			group: Some(crate::models::HarvestedGroup {
				id: None,
				name: name.into(),
				is_official,
			}),
		}
	}

	#[test]
	fn fallback_sorting_prioritizes_preferred_group_then_quality() {
		let mut list = vec![
			make_chapter(1, "Group B", 50, false),
			make_chapter(2, "Official", 1, true),
			make_chapter(3, "Group A", 10, false),
		];
		sort_fallback_chapters(&mut list, Some("group a"));
		let ids: Vec<i64> = list.iter().map(|c| c.id).collect();
		assert_eq!(ids, vec![3, 2, 1]);

		sort_fallback_chapters(&mut list, None);
		let ids_no_pref: Vec<i64> = list.iter().map(|c| c.id).collect();
		assert_eq!(ids_no_pref, vec![2, 1, 3]);
	}
}
