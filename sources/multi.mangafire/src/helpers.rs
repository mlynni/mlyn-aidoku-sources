use crate::{
	BASE_URL,
	models::{ApiEntity, ApiTagsResponse},
	vrf,
};
use aidoku::{
	Result,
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

pub fn api_request<'a>(path: &str, params: &[(Cow<'a, str>, Cow<'a, str>)]) -> Result<Request> {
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

	let sig = vrf::sign(&target);
	let sep = if params.is_empty() { '?' } else { '&' };
	let url = format!("{BASE_URL}{target}{sep}vrf={sig}");

	Ok(Request::get(url)?
		.header("Accept", "application/json")
		.header("Referer", &format!("{BASE_URL}/")))
}

pub fn decode_api_response<T: DeserializeOwned>(resp: Response) -> Result<T> {
	let status = resp.status_code();
	let is_enc = resp
		.get_header("x-enc")
		.or_else(|| resp.get_header("X-Enc"))
		.is_some_and(|v| v.trim() == "1");
	let body = resp.get_data()?;

	if status >= 400 {
		bail!("MangaFire API returned HTTP {status}");
	}

	let plain = if is_enc {
		vrf::decrypt_response(&body)?
	} else {
		body
	};

	serde_json::from_slice::<T>(&plain)
		.map_err(|e| error!("Failed to parse MangaFire API response: {e}"))
}

pub fn find_tag_id(keyword: &str, tag_type: &str) -> Result<Option<String>> {
	let resp = api_request("/tags", &[("keyword".into(), keyword.into())])?
		.header("Referer", &format!("{BASE_URL}/browse"))
		.send()?;
	let response: ApiTagsResponse = decode_api_response(resp)?;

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
