use crate::BASE_URL;
use aidoku::{
	Chapter, Manga, Page, PageContent,
	alloc::{String, Vec, format, string::ToString, vec},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: serde::Deserialize<'de>"))]
pub struct ApiResponse<T> {
	#[serde(default = "Vec::new")]
	pub data: Vec<T>,
	pub meta: Option<ApiMeta>,
}

fn default_last_page() -> i32 {
	1
}

#[derive(Deserialize)]
pub struct ApiMeta {
	#[serde(default)]
	pub has_more: bool,
	#[serde(default = "default_last_page")]
	#[allow(dead_code)]
	pub last_page: i32,
}

#[derive(Deserialize)]
pub struct ApiManga {
	pub id: String,
	#[allow(dead_code)]
	pub slug: Option<String>,
	pub title: String,
	pub poster: Option<ApiPoster>,
	pub latest_chapter: Option<f32>,
}

impl From<ApiManga> for Manga {
	fn from(value: ApiManga) -> Self {
		Manga {
			key: value.id,
			title: value.title,
			cover: value.poster.and_then(ApiPoster::url),
			..Default::default()
		}
	}
}

#[derive(Deserialize)]
pub struct ApiPoster {
	pub small: Option<String>,
	pub medium: Option<String>,
	pub large: Option<String>,
}

impl ApiPoster {
	pub fn url(self) -> Option<String> {
		self.large.or(self.medium).or(self.small)
	}
}

#[derive(Deserialize)]
pub struct ApiDetailsResponse {
	pub data: ApiMangaDetails,
}

#[derive(Deserialize)]
pub struct ApiMangaDetails {
	pub title: String,
	#[serde(rename = "type")]
	pub manga_type: Option<String>,
	pub status: Option<String>,
	pub content_rating: Option<String>,
	pub poster: Option<ApiPoster>,
	pub synopsis_html: Option<String>,
	pub authors: Option<Vec<ApiEntity>>,
	pub artists: Option<Vec<ApiEntity>>,
	pub genres: Option<Vec<ApiEntity>>,
	pub themes: Option<Vec<ApiEntity>>,
	pub demographics: Option<Vec<ApiEntity>>,
}

#[derive(Deserialize)]
pub struct ApiEntity {
	pub name: String,
}

#[derive(Deserialize)]
pub struct ApiChapter {
	pub id: String,
	pub number: f32,
	pub name: Option<String>,
	pub volume: Option<f32>,
	pub r#type: Option<String>,
	pub created_at: Option<i64>,
}

impl ApiChapter {
	pub fn into_chapter(self, manga_key: &str, lang: &str) -> Chapter {
		Chapter {
			key: self.id.clone(),
			title: self.name.filter(|name| !name.is_empty()),
			volume_number: self.volume,
			chapter_number: Some(self.number),
			date_uploaded: self.created_at,
			scanlators: if self.r#type.as_deref() == Some("official") {
				Some(vec!["Official".into()])
			} else {
				None
			},
			url: Some(format!("{BASE_URL}/title/{manga_key}/chapter/{}", self.id)),
			language: Some(lang.to_string()),
			..Default::default()
		}
	}
}

#[derive(Deserialize)]
pub struct ApiVolume {
	pub id: String,
	pub number: f32,
	pub name: Option<String>,
	#[serde(default)]
	pub chapter_count: Option<i32>,
	pub language: Option<String>,
}

fn format_number(number: f32) -> String {
	let raw = number.to_string();
	raw.strip_suffix(".0").map(String::from).unwrap_or(raw)
}

impl ApiVolume {
	pub fn into_chapter(self, manga_key: &str, lang: &str) -> Chapter {
		let number_text = format_number(self.number);
		let title = match self.name.filter(|n| !n.is_empty()) {
			Some(name) => format!("Vol. {number_text} - {name}"),
			None => format!("Vol. {number_text}"),
		};
		Chapter {
			key: format!("volume/{}", self.id),
			title: Some(title),
			volume_number: Some(self.number),
			chapter_number: Some(self.number),
			scanlators: self.chapter_count.map(|c| vec![format!("{c} chapters")]),
			url: Some(format!("{BASE_URL}/title/{manga_key}/volume/{}", self.id)),
			language: Some(self.language.unwrap_or_else(|| lang.to_string())),
			..Default::default()
		}
	}
}

#[derive(Deserialize)]
pub struct ApiPagesResponse {
	pub data: ApiChapterPages,
}

#[derive(Deserialize)]
pub struct ApiChapterPages {
	pub pages: ApiPageList,
}

#[derive(Deserialize)]
pub struct ApiPageList {
	#[serde(default)]
	pub items: Vec<ApiPage>,
}

#[derive(Deserialize)]
pub struct ApiPage {
	pub url: String,
}

impl From<ApiPage> for Page {
	fn from(value: ApiPage) -> Self {
		Page {
			content: PageContent::url(value.url),
			..Default::default()
		}
	}
}

#[derive(Deserialize)]
pub struct ApiTagsResponse {
	#[serde(default)]
	pub data: Vec<ApiTag>,
}

#[derive(Deserialize)]
pub struct ApiTag {
	pub id: i32,
	pub name: String,
	#[serde(rename = "type")]
	pub tag_type: String,
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn deserializes_v2_responses() {
		let titles_json = r#"{
			"data": [{
				"id": "yqwpx",
				"slug": "overgeared",
				"title": "Overgeared",
				"poster": { "small": "s.jpg", "medium": "m.jpg", "large": "l.jpg" },
				"latest_chapter": 352
			}],
			"meta": { "page": 1, "limit": 5, "has_more": true }
		}"#;
		let list: ApiResponse<ApiManga> = serde_json::from_str(titles_json).unwrap();
		assert_eq!(list.data.len(), 1);
		assert_eq!(list.data[0].id, "yqwpx");
		assert_eq!(list.data[0].latest_chapter, Some(352.0));
		assert!(list.meta.unwrap().has_more);

		let chapters_json = r#"{
			"data": [{
				"id": "wn91py7",
				"number": 352,
				"name": null,
				"language": "en",
				"type": "unofficial",
				"created_at": 1797001201
			}],
			"meta": { "page": 1, "limit": 5, "has_more": false, "total": 1, "last_page": 1 }
		}"#;
		let ch_res: ApiResponse<ApiChapter> = serde_json::from_str(chapters_json).unwrap();
		assert_eq!(ch_res.data[0].id, "wn91py7");
		let ch = ch_res.data.into_iter().next().unwrap().into_chapter("yqwpx", "en");
		assert_eq!(ch.key, "wn91py7");
		assert_eq!(ch.chapter_number, Some(352.0));
		assert_eq!(ch.date_uploaded, Some(1_797_001_201));

		let pages_json = r#"{
			"data": {
				"pages": {
					"items": [{ "url": "https://l1n.mfcdn2.xyz/p1.jpg", "width": 800, "height": 1200 }]
				}
			}
		}"#;
		let p_res: ApiPagesResponse = serde_json::from_str(pages_json).unwrap();
		assert_eq!(p_res.data.pages.items.len(), 1);
		assert_eq!(p_res.data.pages.items[0].url, "https://l1n.mfcdn2.xyz/p1.jpg");
	}
}
