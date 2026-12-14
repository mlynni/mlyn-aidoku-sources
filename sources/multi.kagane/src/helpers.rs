use aidoku::{
	ContentRating, HashMap, MangaPageResult, MangaStatus, Result, Viewer,
	alloc::{
		format,
		string::{String, ToString},
		vec,
		vec::Vec,
	},
	helpers::uri::encode_uri_component,
	imports::{
		defaults::{DefaultValue, defaults_get, defaults_set},
		net::{Request, RequestError, Response},
		std::current_date,
	},
	prelude::*,
};

use crate::models::{
	GroupResults, SearchResponse, SourceList, StaffResults, TagEntry, UploadSource,
};

const MIRRORS: [&str; 2] = ["https://kagane.moe", "https://kagane.org"];

pub const VERIFY_MOE_KEY: &str = "verifyMoe";
pub const VERIFY_ORG_KEY: &str = "verifyOrg";
const CF_CLEARANCE_MOE_KEY: &str = "cfClearanceMoe";
const CF_CLEARANCE_ORG_KEY: &str = "cfClearanceOrg";
const CF_WARMED_HOST_KEY: &str = "cfWarmedHost";
const CF_WARMED_AT_KEY: &str = "cfWarmedAt";
const CF_WARM_TTL_SECS: i64 = 300;
const CF_VERIFY_MSG: &str = "Cloudflare verification required. Open Kagane -> Settings -> Verification, verify the active mirror, and retry.";

/// The mirror picked in the app; the first url in source.json until one is.
pub fn base_url() -> String {
	defaults_get::<String>("url")
		.filter(|url| MIRRORS.contains(&url.as_str()))
		.unwrap_or_else(|| String::from(MIRRORS[0]))
}

pub fn api_base() -> String {
	format!("{}/api/v2", base_url())
}

pub fn mirror_url_for_verify_key(key: &str) -> Option<&'static str> {
	match key {
		VERIFY_MOE_KEY => Some("https://kagane.moe"),
		VERIFY_ORG_KEY => Some("https://kagane.org"),
		_ => None,
	}
}

fn keys_for_mirror(url: &str) -> (&'static str, &'static str) {
	if url.contains("kagane.org") {
		(VERIFY_ORG_KEY, CF_CLEARANCE_ORG_KEY)
	} else {
		(VERIFY_MOE_KEY, CF_CLEARANCE_MOE_KEY)
	}
}

pub fn extract_cf_clearance(cookies: &HashMap<String, String>) -> Option<String> {
	cookies
		.iter()
		.find(|(name, value)| name.eq_ignore_ascii_case("cf_clearance") && !value.trim().is_empty())
		.map(|(_, value)| String::from(value.trim()))
}

fn is_warm_entry(saved_host: Option<&str>, saved_at: Option<i64>, active_host: &str, now: i64) -> bool {
	let Some(at) = saved_at else {
		return false;
	};
	saved_host == Some(active_host) && (now - at) >= 0 && (now - at) < CF_WARM_TTL_SECS
}

pub fn cf_clearance_for(url: &str) -> Option<String> {
	let (verify_key, clearance_key) = keys_for_mirror(url);
	let verified = defaults_get::<String>(verify_key).is_some_and(|v| !v.trim().is_empty());
	if !verified {
		return None;
	}
	defaults_get::<String>(clearance_key).filter(|token| !token.trim().is_empty())
}

pub fn set_cf_clearance_for(url: &str, token: &str) {
	let (_, clearance_key) = keys_for_mirror(url);
	let trimmed = token.trim();
	if trimmed.is_empty() {
		defaults_set(clearance_key, DefaultValue::Null);
		return;
	}
	defaults_set(clearance_key, DefaultValue::String(trimmed.into()));
	mark_session_ok_for(url);
}

pub fn clear_cf_state_for(url: &str) {
	let (verify_key, clearance_key) = keys_for_mirror(url);
	defaults_set(CF_WARMED_AT_KEY, DefaultValue::Null);
	defaults_set(CF_WARMED_HOST_KEY, DefaultValue::Null);
	defaults_set(clearance_key, DefaultValue::Null);
	defaults_set(verify_key, DefaultValue::Null);
}

pub fn mark_session_ok() {
	mark_session_ok_for(&base_url());
}

pub fn mark_session_ok_for(url: &str) {
	defaults_set(CF_WARMED_HOST_KEY, DefaultValue::String(String::from(url)));
	defaults_set(CF_WARMED_AT_KEY, DefaultValue::String(current_date().to_string()));
}

pub fn is_session_warm() -> bool {
	let active = base_url();
	let saved_host = defaults_get::<String>(CF_WARMED_HOST_KEY);
	let saved_at = defaults_get::<String>(CF_WARMED_AT_KEY).and_then(|s| s.parse::<i64>().ok());
	is_warm_entry(saved_host.as_deref(), saved_at, &active, current_date())
}

pub fn with_cf_cookie(req: Request, url: &str) -> Request {
	match cf_clearance_for(url) {
		Some(token) => req.header("Cookie", &format!("cf_clearance={token}")),
		None => req,
	}
}

/// Validates an HTTP status code from Kagane, clearing stale CF state on 403/503.
pub fn check_api_status(status: i32, base: &str) -> Result<()> {
	if status == 403 || status == 503 {
		clear_cf_state_for(base);
		bail!("{CF_VERIFY_MSG}");
	}
	if status >= 500 {
		bail!("Kagane server error (HTTP {status}). The site may be temporarily down.");
	}
	if status < 0 || status >= 400 {
		bail!("Kagane returned HTTP {status}.");
	}
	Ok(())
}

/// Ensures at most one sequential GET / warmup precedes any parallel or POST API calls
/// so Aidoku never opens stacked 0px Cloudflare popups on /api/v2/* endpoints.
pub fn ensure_cf_ready() -> Result<()> {
	if is_session_warm() {
		return Ok(());
	}
	let base = base_url();
	let req = with_cf_cookie(
		Request::get(format!("{base}/"))?
			.header(
				"Accept",
				"text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
			)
			.header("Referer", &format!("{base}/")),
		&base,
	);
	let resp = match req.send() {
		Ok(resp) => resp,
		Err(_) => {
			clear_cf_state_for(&base);
			bail!("{CF_VERIFY_MSG}");
		}
	};
	let status = resp.status_code();
	if (200..400).contains(&status) {
		mark_session_ok_for(&base);
		return Ok(());
	}
	if status == 403 || status == 503 {
		clear_cf_state_for(&base);
		bail!("{CF_VERIFY_MSG}");
	}
	if status >= 500 {
		bail!("Kagane server error (HTTP {status}). The site may be temporarily down.");
	}
	bail!("Kagane returned HTTP {status}.");
}

/// Sort field by the position of the option in `res/filters.json`, as the site lists them.
pub const SORT_PARAMS: &[&str] = &[
	"",                // 0: Relevance
	"avg_views_week",  // 1: Most Read This Week
	"popular_now",     // 2: Popular Now
	"avg_views_month", // 3: Most Read This Month
	"avg_views",       // 4: Most Read of All Time
	"updated_at",      // 5: Last Updated
	"rating",          // 6: Rating
	"created_at",      // 7: Date Added
];

/// An empty sort asks for relevance.
pub fn search_url(page: i32, size: i32, sort: &str, ascending: bool) -> String {
	let mut url = format!("{}/search/series?page={}&size={size}", api_base(), page - 1);
	if !sort.is_empty() {
		let order = if ascending { "asc" } else { "desc" };
		url.push_str(&format!("&sort={sort},{order}"));
	}
	url
}

pub fn sources_request() -> Result<Request> {
	api_post(
		&format!("{}/sources/list", api_base()),
		String::from(r#"{"source_types":null}"#),
	)
}

fn hide_disturbing() -> bool {
	defaults_get::<bool>("hideDisturbing").unwrap_or(true)
}

pub fn show_source() -> bool {
	defaults_get::<bool>("showSourceInTitle").unwrap_or_default()
}

pub fn data_saver() -> bool {
	defaults_get::<bool>("dataSaver").unwrap_or_default()
}

pub fn find_source<'a>(sources: &'a [UploadSource], id: Option<&str>) -> Option<&'a UploadSource> {
	sources
		.iter()
		.find(|source| Some(source.source_id.as_str()) == id)
}

/// The title, followed by its source's name when `sources` holds it.
pub fn source_title(title: &str, sources: &[UploadSource], id: Option<&str>) -> String {
	let title = title.trim();
	match find_source(sources, id) {
		Some(source) => format!("{title} [{}]", source.title),
		None => String::from(title),
	}
}

/// How the series' chapters are credited: its source, ticked when it publishes officially.
pub fn scanlator(source: &UploadSource) -> String {
	match source.source_type.as_deref() {
		Some("Official") => format!("{} ✓", source.title),
		_ => source.title.clone(),
	}
}

/// One search page, with the upload sources fetched alongside when titles name them.
pub fn search_page(url: &str, body: String) -> Result<MangaPageResult> {
	ensure_cf_ready()?;
	let mut requests = vec![api_post(url, body)?];
	if show_source() {
		requests.push(sources_request()?);
	}
	let mut responses = Request::send_all(requests).into_iter();
	let resp = responses
		.next()
		.ok_or_else(|| error!("Kagane sent no response"))??;
	check_api_status(resp.status_code(), &base_url())?;
	let page: SearchResponse = resp.get_json_owned()?;
	mark_session_ok();
	let sources = parse_sources(responses.next());
	Ok(MangaPageResult {
		has_next_page: !page.last,
		entries: page
			.content
			.into_iter()
			.map(|item| item.into_manga(&sources))
			.collect(),
	})
}

/// The sources from their response, or none when it failed; titles and credits then go
/// without them.
pub fn parse_sources(
	response: Option<core::result::Result<Response, RequestError>>,
) -> Vec<UploadSource> {
	response
		.and_then(|response| {
			let resp = response.ok()?;
			if resp.status_code() >= 400 {
				return None;
			}
			resp.get_json_owned::<SourceList>().ok()
		})
		.map(|list| list.sources)
		.unwrap_or_default()
}

pub fn api_get(url: &str) -> Result<Request> {
	let base = base_url();
	Ok(with_cf_cookie(
		Request::get(url)?
			.header("Accept", "application/json")
			.header("Origin", &base)
			.header("Referer", &format!("{base}/")),
		&base,
	))
}

pub fn api_post(url: &str, body: String) -> Result<Request> {
	let base = base_url();
	Ok(with_cf_cookie(
		Request::post(url)?
			.header("Accept", "application/json")
			.header("Content-Type", "application/json")
			.header("Origin", &base)
			.header("Referer", &format!("{base}/"))
			.body(body),
		&base,
	))
}

/// The content languages to request from the API. Reads the app's built-in
/// language selection (populated from the `languages` array in source.json)
/// and maps each canonical code to the code kagane's API expects. Falls back
/// to English when nothing is selected.
fn languages() -> Vec<String> {
	defaults_get::<Vec<String>>("languages")
		.filter(|langs| !langs.is_empty())
		.map(|langs| {
			langs
				.into_iter()
				.map(|lang| match lang.as_str() {
					"pt-BR" => String::from("pt-br"),
					_ => lang,
				})
				.collect()
		})
		.unwrap_or_else(|| vec![String::from("en")])
}

/// The content ratings to request from the API, from the "Content Rating"
/// setting. Falls back to Safe + Suggestive when the setting is unset.
fn content_ratings() -> Vec<String> {
	defaults_get::<Vec<String>>("contentRating")
		.unwrap_or_else(|| vec![String::from("Safe"), String::from("Suggestive")])
}

/// The source types to request from the API, from the "Source Type" setting.
/// Falls back to all types when the setting is unset.
fn source_types() -> Vec<String> {
	defaults_get::<Vec<String>>("sourceType").unwrap_or_else(|| {
		vec![
			String::from("Official"),
			String::from("Unofficial"),
			String::from("Mixed"),
		]
	})
}

pub fn parse_status(s: &str) -> MangaStatus {
	match s.to_uppercase().as_str() {
		"ONGOING" => MangaStatus::Ongoing,
		"COMPLETED" => MangaStatus::Completed,
		"HIATUS" => MangaStatus::Hiatus,
		"ABANDONED" => MangaStatus::Cancelled,
		_ => MangaStatus::Unknown,
	}
}

pub fn parse_viewer(format: Option<&str>) -> Viewer {
	match format {
		Some("Manga") => Viewer::RightToLeft,
		Some("Comic") => Viewer::LeftToRight,
		_ => Viewer::Webtoon,
	}
}

/// Series are rated by age band, with a flag on the pornographic ones; the older single
/// rating is the fallback.
pub fn parse_content_rating(
	age: Option<&str>,
	pornographic: Option<bool>,
	legacy: Option<&str>,
) -> ContentRating {
	match (age, pornographic) {
		(_, Some(true)) | (Some("EighteenPlus"), _) => return ContentRating::NSFW,
		(Some("FifteenPlus"), _) => return ContentRating::Suggestive,
		(Some("Safe"), _) => return ContentRating::Safe,
		_ => {}
	}
	let lower = legacy.map(|s| s.to_lowercase());
	match lower.as_deref() {
		Some("safe") => ContentRating::Safe,
		Some("suggestive") => ContentRating::Suggestive,
		Some("erotica") | Some("pornographic") => ContentRating::NSFW,
		_ => ContentRating::Suggestive,
	}
}

/// The site rejects a list of more ids than this.
const MAX_IDS: usize = 50;

#[derive(Default)]
pub struct SearchFilters {
	pub ratings: Vec<String>,
	pub upload_statuses: Vec<String>,
	pub publication_statuses: Vec<String>,
	pub formats: Vec<String>,
	pub genres_included: Vec<String>,
	pub genres_excluded: Vec<String>,
	pub genres_match_any: bool,
	pub tags_included: Vec<String>,
	pub tags_excluded: Vec<String>,
	pub tags_match_any: bool,
	pub sources: Vec<String>,
	pub staff: Option<String>,
	pub group: Option<String>,
	/// Overrides the hide disturbing setting when set.
	pub include_disturbing: Option<bool>,
	/// The API field and its lower and upper bound.
	pub ranges: Vec<(String, Option<f32>, Option<f32>)>,
}

fn checked<'a>(ids: &'a [String], label: &str) -> Result<&'a [String]> {
	if ids.len() > MAX_IDS {
		bail!(
			"Kagane allows at most {MAX_IDS} {label}, and {} are picked",
			ids.len()
		);
	}
	Ok(ids)
}

fn id_filter(
	included: &[String],
	excluded: &[String],
	match_any: bool,
	label: &str,
) -> Result<Option<serde_json::Value>> {
	if included.is_empty() && excluded.is_empty() {
		return Ok(None);
	}
	let mut filter = serde_json::Map::new();
	filter.insert(
		String::from("values"),
		serde_json::json!(checked(included, label)?),
	);
	filter.insert(String::from("match_all"), serde_json::json!(!match_any));
	if !excluded.is_empty() {
		filter.insert(
			String::from("exclude"),
			serde_json::json!(checked(excluded, label)?),
		);
	}
	Ok(Some(serde_json::Value::Object(filter)))
}

pub fn build_search_body(query: Option<&str>, filters: SearchFilters) -> Result<String> {
	let mut body = serde_json::Map::new();

	if let Some(q) = query {
		body.insert(String::from("title"), serde_json::json!(q));
	}

	body.insert(String::from("content_lang"), serde_json::json!(languages()));
	body.insert(
		String::from("source_type"),
		serde_json::json!(source_types()),
	);
	// A rating picked in search overrides the setting for that search.
	let ratings = if filters.ratings.is_empty() {
		content_ratings()
	} else {
		filters.ratings
	};
	// The search takes age bands, which put Erotica and Pornographic together under 18+.
	let mut age_ratings: Vec<&str> = ratings
		.iter()
		.map(|rating| match rating.as_str() {
			"Safe" => "Safe",
			"Suggestive" => "FifteenPlus",
			_ => "EighteenPlus",
		})
		.collect();
	age_ratings.sort_unstable();
	age_ratings.dedup();
	body.insert(String::from("age_rating"), serde_json::json!(age_ratings));
	// The flag applies to every band, so it can only ask for pornographic titles alone.
	let pornographic = ratings.iter().any(|rating| rating == "Pornographic");
	if !pornographic || ratings.len() == 1 {
		body.insert(
			String::from("is_pornographic"),
			serde_json::json!(pornographic),
		);
	}
	if filters
		.include_disturbing
		.map_or_else(hide_disturbing, |include| !include)
	{
		body.insert(String::from("is_disturbing"), serde_json::json!(false));
	}

	for (field, values) in [
		("upload_status", filters.upload_statuses),
		("publication_status", filters.publication_statuses),
		("format", filters.formats),
	] {
		if !values.is_empty() {
			body.insert(String::from(field), serde_json::json!(values));
		}
	}
	if !filters.sources.is_empty() {
		body.insert(
			String::from("source_id"),
			serde_json::json!(checked(&filters.sources, "sources")?),
		);
	}
	if let Some(genres) = id_filter(
		&filters.genres_included,
		&filters.genres_excluded,
		filters.genres_match_any,
		"genres",
	)? {
		body.insert(String::from("genres"), genres);
	}
	if let Some(tags) = id_filter(
		&filters.tags_included,
		&filters.tags_excluded,
		filters.tags_match_any,
		"tags",
	)? {
		body.insert(String::from("tags"), tags);
	}
	for (field, id) in [("staff", filters.staff), ("groups", filters.group)] {
		if let Some(id) = id {
			body.insert(String::from(field), serde_json::json!({ "values": [id] }));
		}
	}
	for (field, min, max) in filters.ranges {
		let mut range = serde_json::Map::new();
		for (bound, value) in [("min", min), ("max", max)] {
			if let Some(value) = value {
				range.insert(String::from(bound), serde_json::json!(value as i64));
			}
		}
		if !range.is_empty() {
			body.insert(field, serde_json::Value::Object(range));
		}
	}

	Ok(serde_json::to_string(&serde_json::Value::Object(body)).unwrap_or_default())
}

/// The one candidate named `name`, preferring an exact match.
fn single_match(candidates: Vec<(String, String)>, name: &str) -> Result<String> {
	let count = candidates.len();
	let mut matches = candidates
		.into_iter()
		.filter(|(_, candidate)| count == 1 || candidate.eq_ignore_ascii_case(name));
	match (matches.next(), matches.next()) {
		(Some((id, _)), None) => Ok(id),
		(None, None) if count == 0 => bail!("Kagane has no matches for {name}"),
		_ => bail!("Kagane has several matches for {name}; enter the full name"),
	}
}

pub fn staff_id(name: &str) -> Result<String> {
	ensure_cf_ready()?;
	let resp = api_post(
		&format!("{}/search/staff?size=8", api_base()),
		serde_json::json!({ "name": name }).to_string(),
	)?
	.send()?;
	check_api_status(resp.status_code(), &base_url())?;
	let results: StaffResults = resp.get_json_owned()?;
	mark_session_ok();
	single_match(
		results
			.content
			.into_iter()
			.map(|staff| (staff.staff_id, staff.name))
			.collect(),
		name,
	)
}

pub fn group_id(name: &str) -> Result<String> {
	ensure_cf_ready()?;
	let resp = api_get(&format!(
		"{}/groups/search?q={}&limit=8",
		api_base(),
		encode_uri_component(name)
	))?
	.send()?;
	check_api_status(resp.status_code(), &base_url())?;
	let results: GroupResults = resp.get_json_owned()?;
	mark_session_ok();
	single_match(
		results
			.items
			.into_iter()
			.map(|group| (group.group_id, group.title))
			.collect(),
		name,
	)
}

/// Comma-separated tag names, a leading `-` excluding one, as included and excluded ids.
pub fn tag_ids(input: &str) -> Result<(Vec<String>, Vec<String>)> {
	ensure_cf_ready()?;
	let resp = api_get(&format!("{}/tags/list", api_base()))?.send()?;
	check_api_status(resp.status_code(), &base_url())?;
	let tags: Vec<TagEntry> = resp.get_json_owned()?;
	mark_session_ok();
	let mut included = Vec::new();
	let mut excluded = Vec::new();
	for name in input
		.split(',')
		.map(str::trim)
		.filter(|name| !name.is_empty())
	{
		let (list, name) = match name.strip_prefix('-') {
			Some(name) => (&mut excluded, name.trim()),
			None => (&mut included, name),
		};
		let before = list.len();
		list.extend(
			tags.iter()
				.filter(|tag| tag.tag_name.eq_ignore_ascii_case(name))
				.map(|tag| tag.id.clone()),
		);
		if list.len() == before {
			bail!("Kagane has no tag named {name}");
		}
	}
	Ok((included, excluded))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn verify_keys_map_to_expected_mirrors() {
		assert_eq!(
			mirror_url_for_verify_key(VERIFY_MOE_KEY),
			Some("https://kagane.moe")
		);
		assert_eq!(
			mirror_url_for_verify_key(VERIFY_ORG_KEY),
			Some("https://kagane.org")
		);
		assert_eq!(mirror_url_for_verify_key("other"), None);
		assert_eq!(
			keys_for_mirror("https://kagane.moe/series/123"),
			(VERIFY_MOE_KEY, CF_CLEARANCE_MOE_KEY)
		);
		assert_eq!(
			keys_for_mirror("https://kagane.org"),
			(VERIFY_ORG_KEY, CF_CLEARANCE_ORG_KEY)
		);
	}

	#[test]
	fn extracts_cf_clearance_case_insensitively() {
		let mut cookies = HashMap::new();
		cookies.insert(String::from("other"), String::from("123"));
		assert_eq!(extract_cf_clearance(&cookies), None);

		cookies.insert(String::from("CF_Clearance"), String::from("  tok_abc  "));
		assert_eq!(
			extract_cf_clearance(&cookies),
			Some(String::from("tok_abc"))
		);

		let mut empty = HashMap::new();
		empty.insert(String::from("cf_clearance"), String::from("   "));
		assert_eq!(extract_cf_clearance(&empty), None);
	}

	#[test]
	fn session_warm_ttl_checks_host_and_window() {
		assert!(is_warm_entry(
			Some("https://kagane.moe"),
			Some(1_000),
			"https://kagane.moe",
			1_299
		));
		assert!(!is_warm_entry(
			Some("https://kagane.moe"),
			Some(1_000),
			"https://kagane.moe",
			1_300
		));
		assert!(!is_warm_entry(
			Some("https://kagane.org"),
			Some(1_100),
			"https://kagane.moe",
			1_200
		));
		assert!(!is_warm_entry(
			Some("https://kagane.moe"),
			None,
			"https://kagane.moe",
			1_200
		));
	}
}
