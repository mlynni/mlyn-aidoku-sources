use crate::{
	BASE_URL,
	models::{ApiEntity, ApiTagsResponse},
	settings,
	vrf::{self, SiteKeys},
};
use aidoku::{
	AidokuError, Result,
	alloc::{
		borrow::Cow,
		format,
		string::{String, ToString},
		vec::Vec,
	},
	helpers::uri::encode_uri_component,
	imports::net::{Request, Response},
	prelude::*,
};
use serde::de::DeserializeOwned;

pub enum DecodeOutcome<T> {
	Ok(T),
	KeyRetired,
	Err(AidokuError),
}

pub fn get_site_keys(force_refresh: bool) -> Result<SiteKeys> {
	if !force_refresh
		&& let Some(raw) = settings::cached_site_keys()
		&& let Some(keys) = SiteKeys::deserialize(&raw)
	{
		return Ok(keys);
	}
	let keys = vrf::fetch_site_keys(BASE_URL)?;
	settings::set_cached_site_keys(Some(&keys.serialize()));
	Ok(keys)
}

pub fn api_request_with_keys<'a>(
	path: &str,
	params: &[(Cow<'a, str>, Cow<'a, str>)],
	keys: &SiteKeys,
) -> Result<Request> {
	let mut target = format!("/api/v2{path}");

	if !params.is_empty() {
		target.push('?');
		for (position, (key, value)) in params.iter().enumerate() {
			if position != 0 {
				target.push('&');
			}
			target.push_str(&encode_uri_component(key.as_ref()));
			target.push('=');
			target.push_str(&encode_uri_component(value.as_ref()));
		}
	}

	let sig = vrf::sign_with_keys(&target, keys);
	let sep = if params.is_empty() { '?' } else { '&' };
	let url = format!("{BASE_URL}{target}{sep}vrf={sig}");

	Ok(Request::get(url)?
		.header("Accept", "application/json")
		.header("Referer", &format!("{BASE_URL}/")))
}

pub fn decode_api_response_with_keys<T: DeserializeOwned>(
	resp: Response,
	keys: &SiteKeys,
	allow_decrypt_retry: bool,
) -> DecodeOutcome<T> {
	let status = resp.status_code();
	let is_enc = resp
		.get_header("x-enc")
		.or_else(|| resp.get_header("X-Enc"))
		.is_some_and(|v| v.trim() == "1");
	let body = match resp.get_data() {
		Ok(bytes) => bytes,
		Err(e) => return DecodeOutcome::Err(e.into()),
	};

	if status == 403 && core::str::from_utf8(&body).is_ok_and(|s| s.contains("key_retired")) {
		return DecodeOutcome::KeyRetired;
	}
	if status >= 400 {
		return DecodeOutcome::Err(error!("MangaFire API returned HTTP {status}"));
	}

	let plain = if is_enc {
		match vrf::decrypt_response_with_key(&body, &keys.data) {
			Ok(data) => data,
			Err(_) if allow_decrypt_retry => return DecodeOutcome::KeyRetired,
			Err(e) => return DecodeOutcome::Err(e),
		}
	} else {
		body
	};

	match serde_json::from_slice::<T>(&plain) {
		Ok(val) => DecodeOutcome::Ok(val),
		Err(e) => DecodeOutcome::Err(error!("Failed to parse MangaFire API response: {e}")),
	}
}

pub fn api_get<'a, T: DeserializeOwned>(
	path: &str,
	params: &[(Cow<'a, str>, Cow<'a, str>)],
) -> Result<T> {
	let mut keys = get_site_keys(false)?;
	for attempt in 0..2 {
		let resp = api_request_with_keys(path, params, &keys)?.send()?;
		match decode_api_response_with_keys::<T>(resp, &keys, attempt == 0) {
			DecodeOutcome::Ok(val) => return Ok(val),
			DecodeOutcome::KeyRetired if attempt == 0 => {
				settings::set_cached_site_keys(None);
				keys = get_site_keys(true)?;
			}
			DecodeOutcome::KeyRetired => bail!("MangaFire signing keys retired"),
			DecodeOutcome::Err(e) => return Err(e),
		}
	}
	bail!("MangaFire API request failed")
}

pub fn find_tag_id(keyword: &str, tag_type: &str) -> Result<Option<String>> {
	let response: ApiTagsResponse = api_get("/tags", &[("keyword".into(), keyword.into())])?;

	Ok(response
		.data
		.iter()
		.find(|tag| tag.tag_type == tag_type && tag.name.eq_ignore_ascii_case(keyword))
		.or_else(|| response.data.iter().find(|tag| tag.tag_type == tag_type))
		.or_else(|| {
			response
				.data
				.iter()
				.find(|tag| tag_type == "author" && tag.tag_type == "artist")
		})
		.map(|tag| tag.id.to_string()))
}

pub fn entity_names(entities: Vec<ApiEntity>) -> Vec<String> {
	entities.into_iter().map(|entity| entity.name).collect()
}

pub fn api_tags(
	genres: Option<Vec<ApiEntity>>,
	demographics: Option<Vec<ApiEntity>>,
	themes: Option<Vec<ApiEntity>>,
) -> Vec<String> {
	let mut tags = Vec::new();
	if let Some(genres) = genres {
		tags.extend(entity_names(genres));
	}
	if let Some(demographics) = demographics {
		tags.extend(entity_names(demographics));
	}
	if let Some(themes) = themes {
		tags.extend(entity_names(themes));
	}
	tags
}

fn decode_html_entities(input: &str) -> String {
	let mut out = String::with_capacity(input.len());
	let mut rest = input;
	while let Some(amp_idx) = rest.find('&') {
		out.push_str(&rest[..amp_idx]);
		let after_amp = &rest[amp_idx..];
		if let Some(semi_idx) = after_amp.find(';')
			&& semi_idx <= 12
		{
			let entity = &after_amp[1..semi_idx];
			let decoded = match entity {
				"amp" => Some('&'),
				"lt" => Some('<'),
				"gt" => Some('>'),
				"quot" => Some('"'),
				"apos" => Some('\''),
				"nbsp" => Some(' '),
				"mdash" => Some('—'),
				"ndash" => Some('–'),
				"hellip" => Some('…'),
				"rsquo" => Some('’'),
				"lsquo" => Some('‘'),
				"rdquo" => Some('”'),
				"ldquo" => Some('“'),
				_ if entity.starts_with("#x") || entity.starts_with("#X") => {
					u32::from_str_radix(&entity[2..], 16)
						.ok()
						.and_then(char::from_u32)
				}
				_ if entity.starts_with('#') => entity[1..]
					.parse::<u32>()
					.ok()
					.and_then(char::from_u32),
				_ => None,
			};
			if let Some(ch) = decoded {
				out.push(ch);
				rest = &after_amp[semi_idx + 1..];
				continue;
			}
		}
		out.push('&');
		rest = &after_amp[1..];
	}
	out.push_str(rest);
	out
}

fn html_to_lines(html: &str) -> String {
	let mut out = String::with_capacity(html.len());
	let mut rest = html;
	while let Some(lt_idx) = rest.find('<') {
		let text = &rest[..lt_idx];
		if !text.is_empty() {
			out.push_str(&decode_html_entities(text));
		}
		let after_lt = &rest[lt_idx + 1..];
		let Some(gt_idx) = after_lt.find('>') else {
			out.push_str(&decode_html_entities(&rest[lt_idx..]));
			return out;
		};
		let tag_raw = after_lt[..gt_idx].trim();
		let tag_name = tag_raw
			.split(|c: char| c.is_ascii_whitespace() || c == '/')
			.next()
			.unwrap_or("")
			.to_ascii_lowercase();
		let is_closing = tag_raw.starts_with('/');
		let clean_name = if is_closing {
			tag_raw[1..]
				.split(|c: char| c.is_ascii_whitespace() || c == '/')
				.next()
				.unwrap_or("")
				.to_ascii_lowercase()
		} else {
			tag_name
		};

		if clean_name == "hr" {
			out.push_str("\n\x00HR\n");
		} else if matches!(
			clean_name.as_str(),
			"p" | "br" | "div" | "li" | "blockquote" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
		) {
			out.push('\n');
		}
		rest = &after_lt[gt_idx + 1..];
	}
	if !rest.is_empty() {
		out.push_str(&decode_html_entities(rest));
	}
	out
}

fn is_hr_line(line: &str) -> bool {
	let trimmed = line.trim();
	let mut rule_char: Option<char> = None;
	let mut count = 0usize;
	for ch in trimmed.chars() {
		if ch == ' ' || ch == '\t' {
			continue;
		}
		if matches!(ch, '_' | '-' | '*') {
			if let Some(existing) = rule_char
				&& existing != ch
			{
				return false;
			}
			rule_char = Some(ch);
			count += 1;
		} else {
			return false;
		}
	}
	count >= 3
}

fn is_extra_section_header(lower: &str) -> bool {
	[
		"note:",
		"notes:",
		"**note",
		"original ",
		"official ",
		"additional links",
		"links:",
		"awards",
		"(source:",
		"[written by",
	]
	.iter()
	.any(|prefix| lower.starts_with(prefix))
}

fn collapse_inline_spaces(line: &str) -> String {
	let mut out = String::with_capacity(line.len());
	let mut prev_space = false;
	for ch in line.trim().chars() {
		if ch == ' ' || ch == '\t' {
			if !prev_space {
				out.push(' ');
				prev_space = true;
			}
		} else {
			out.push(ch);
			prev_space = false;
		}
	}
	out
}

/// Converts MangaFire `synopsis_html` into clean lines that Aidoku's collapsed
/// `ExpandableTextView` can render immediately without hiding Line 1 on `___` or empty lines.
pub fn format_synopsis_html(html: &str) -> Option<String> {
	let raw = html_to_lines(html).replace("\r\n", "\n").replace('\r', "\n");
	let mut main_lines: Vec<String> = Vec::new();
	let mut extra_blocks: Vec<String> = Vec::new();
	let mut cur_extra: Vec<String> = Vec::new();
	let mut in_extra = false;

	for raw_line in raw.lines() {
		let collapsed = collapse_inline_spaces(raw_line);
		if collapsed.is_empty() {
			continue;
		}
		if collapsed == "\x00HR" || is_hr_line(&collapsed) {
			if !in_extra {
				if !main_lines.is_empty() {
					in_extra = true;
				}
			} else if !cur_extra.is_empty() {
				extra_blocks.push(cur_extra.join("\n"));
				cur_extra.clear();
			}
			continue;
		}
		let safe_line = collapsed.replace("___", "———");
		if !in_extra {
			let lower = safe_line.to_ascii_lowercase();
			if !main_lines.is_empty() && is_extra_section_header(&lower) {
				in_extra = true;
				cur_extra.push(safe_line);
			} else {
				main_lines.push(safe_line);
			}
		} else {
			cur_extra.push(safe_line);
		}
	}

	if !cur_extra.is_empty() {
		extra_blocks.push(cur_extra.join("\n"));
	}

	let mut sections: Vec<String> = Vec::new();
	if !main_lines.is_empty() {
		sections.push(main_lines.join("\n"));
	}
	sections.extend(extra_blocks);

	(!sections.is_empty()).then(|| sections.join("\n\n"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn strips_hr_and_triple_underscores_keeping_first_line_visible() {
		let html = r#"<p>Story &amp; magic begin.</p><p>___</p><p>Official English by VIZ</p>"#;
		let formatted = format_synopsis_html(html).unwrap();
		let first_line = formatted.lines().next().unwrap();
		assert_eq!(first_line, "Story & magic begin.");
		assert!(!formatted.contains("___"));
		assert_eq!(formatted, "Story & magic begin.\n\nOfficial English by VIZ");
	}

	#[test]
	fn handles_inline_underscores_hr_tag_and_leading_breaks() {
		let html = r#"<br><p>   </p><p>Line ___ one</p><hr><p>Note: bonus chapter</p>"#;
		let formatted = format_synopsis_html(html).unwrap();
		assert_eq!(formatted, "Line ——— one\n\nNote: bonus chapter");
		assert!(!formatted.contains("___"));
	}

	#[test]
	fn decodes_named_and_numeric_html_entities() {
		let html = r#"<p>It&#39;s &quot;great&quot;&#x2014;really&nbsp;good &amp; fun.</p>"#;
		assert_eq!(
			format_synopsis_html(html).as_deref(),
			Some("It's \"great\"—really good & fun.")
		);
	}
}
