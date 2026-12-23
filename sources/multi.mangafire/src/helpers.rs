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
