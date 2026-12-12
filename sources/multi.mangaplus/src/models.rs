use crate::BASE_URL;
use aidoku::{
	AidokuError, Chapter, ContentRating, Manga, MangaStatus, Result, Viewer,
	alloc::{
		format,
		string::{String, ToString},
		vec::Vec,
	},
	prelude::*,
};
use prost::Message;

#[derive(Message)]
pub struct MangaPlusResponse {
	#[prost(message, optional, tag = "1")]
	pub success: Option<SuccessResult>,
	#[prost(message, optional, tag = "2")]
	pub error: Option<ErrorResult>,
}

impl MangaPlusResponse {
	pub fn decode(data: &[u8]) -> Result<Self> {
		<Self as Message>::decode(data)
			.map_err(|error| error!("Invalid protobuf response: {error}"))
	}

	pub fn result_or_error<T: AsRef<str>>(self, fallback: T) -> Result<SuccessResult> {
		self.success.ok_or_else(|| {
			AidokuError::Message(
				self.error
					.and_then(ErrorResult::body)
					.unwrap_or_else(|| fallback.as_ref().into()),
			)
		})
	}
}

#[derive(Message)]
pub struct ErrorResult {
	#[prost(message, optional, tag = "2")]
	english_popup: Option<Popup>,
	#[prost(message, optional, tag = "3")]
	spanish_popup: Option<Popup>,
}
impl ErrorResult {
	fn body(self) -> Option<String> {
		self.english_popup
			.or(self.spanish_popup)
			.map(|popup| popup.body)
	}
}

#[derive(Message)]
struct Popup {
	#[prost(string, tag = "2")]
	body: String,
}

#[derive(Message)]
pub struct SuccessResult {
	#[prost(message, optional, tag = "8")]
	pub title_detail_view: Option<TitleDetailView>,
	#[prost(message, optional, tag = "10")]
	pub manga_viewer: Option<MangaViewer>,
	#[prost(message, optional, tag = "35")]
	pub all_titles_view_v3: Option<AllTitlesViewV3>,
	#[prost(message, optional, tag = "37")]
	pub title_ranking_view: Option<TitleRankingView>,
	#[prost(message, optional, tag = "38")]
	pub web_home_view: Option<WebHomeView>,
}

#[derive(Message)]
pub struct AllTitlesViewV3 {
	#[prost(message, repeated, tag = "3")]
	pub titles: Vec<AllTitlesV3Entry>,
}

#[derive(Message)]
pub struct AllTitlesV3Entry {
	#[prost(message, required, tag = "2")]
	pub title: Title,
}

#[derive(Message)]
pub struct TitleRankingView {
	#[prost(message, repeated, tag = "3")]
	pub ranked_titles: Vec<RankedTitle>,
}

#[derive(Message)]
pub struct RankedTitle {
	#[prost(message, repeated, tag = "2")]
	pub titles: Vec<Title>,
}

#[derive(Message)]
pub struct WebHomeView {
	#[prost(message, repeated, tag = "2")]
	pub groups: Vec<UpdatedTitleGroup>,
}

#[derive(Message)]
pub struct UpdatedTitleGroup {
	#[prost(message, repeated, tag = "2")]
	pub titles: Vec<UpdatedTitle>,
}

#[derive(Message)]
pub struct UpdatedTitle {
	#[prost(message, optional, tag = "3")]
	latest_chapter: Option<LatestChapter>,
}
impl UpdatedTitle {
	pub fn title(self) -> Option<Title> {
		self.latest_chapter.and_then(|chapter| chapter.title)
	}
}

#[derive(Message)]
struct LatestChapter {
	#[prost(message, optional, tag = "1")]
	title: Option<Title>,
}

#[derive(Clone, Message)]
pub struct Title {
	#[prost(int32, tag = "1")]
	pub title_id: i32,
	#[prost(string, tag = "2")]
	pub name: String,
	#[prost(string, optional, tag = "3")]
	pub author: Option<String>,
	#[prost(string, tag = "4")]
	pub portrait_image_url: String,
	#[prost(enumeration = "Language", optional, tag = "7")]
	language_code: Option<i32>,
}
impl Title {
	pub fn language(&self) -> Option<Language> {
		self.language_code
			.and_then(|value| Language::try_from(value).ok())
	}
}
impl From<Title> for Manga {
	fn from(value: Title) -> Self {
		Self {
			key: value.title_id.to_string(),
			title: value.name,
			cover: Some(value.portrait_image_url),
			authors: value.author.map(|author| {
				author
					.split(['/', ','])
					.map(|part| part.trim().into())
					.collect()
			}),
			..Default::default()
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum Language {
	English = 0,
	Spanish = 1,
	French = 2,
	Indonesian = 3,
	BrazilianPortuguese = 4,
	Russian = 5,
	Thai = 6,
	German = 7,
	Vietnamese = 9,
}

#[derive(Clone, Message)]
pub struct TagName {
	#[prost(string, tag = "1")]
	pub name: String,
	#[prost(string, tag = "2")]
	pub slug: String,
}

#[derive(Clone, Message)]
pub struct TitleLabels {
	#[prost(int32, tag = "1")]
	pub release_schedule: i32,
}

#[derive(Clone, Message)]
pub struct LabelV2 {
	#[prost(int32, tag = "1")]
	pub id: i32,
}
impl LabelV2 {
	pub fn magazine(&self) -> Option<&'static str> {
		match self.id {
			1 => Some("Weekly Shounen Jump"),
			2 => Some("Jump SQ."),
			3 => Some("V Jump"),
			4 => Some("Weekly Young Jump"),
			5 => Some("Shounen Jump+"),
			8 => Some("MANGA Plus Creators"),
			9 => Some("Manga Mee"),
			12 => Some("Tonari no Young Jump"),
			16 => Some("Saikyou Jump"),
			19 => Some("Shounen Jump GIGA"),
			20 => Some("Ultra Jump"),
			21 => Some("Dash X Comic"),
			23 => Some("Bessatsu Margaret"),
			24 => Some("Young Jump+"),
			_ => None,
		}
	}
}

const SCHEDULE_COMPLETED: i32 = 8;
const SCHEDULE_ONE_SHOT: i32 = 9;
const SCHEDULE_HIATUS: i32 = 10;

#[derive(Message)]
pub struct TitleDetailView {
	#[prost(message, required, tag = "1")]
	pub title: Title,
	#[prost(string, optional, tag = "3")]
	pub overview: Option<String>,
	#[prost(string, tag = "7")]
	pub viewing_period_description: String,
	#[prost(string, tag = "8")]
	pub non_appearance_info: String,
	#[prost(message, repeated, tag = "28")]
	pub chapter_list_group: Vec<ChapterListGroup>,
	#[prost(message, repeated, tag = "31")]
	pub genre_list: Vec<TagName>,
	#[prost(message, optional, tag = "32")]
	pub title_labels: Option<TitleLabels>,
	#[prost(message, optional, tag = "39")]
	pub label_v2: Option<LabelV2>,
}
impl TitleDetailView {
	pub fn chapter_list(&self) -> Vec<&MangaPlusChapter> {
		self.chapter_list_group
			.iter()
			.flat_map(|group| {
				group
					.first_chapter_list
					.iter()
					.chain(group.last_chapter_list.iter())
			})
			.collect()
	}
	fn is_oneshot(&self) -> bool {
		self.chapter_list().len() == 1 && self.chapter_list()[0].name.to_lowercase() == "one-shot"
	}
	fn is_hiatus_text(non_appearance_info: &str) -> bool {
		let lower = non_appearance_info.to_lowercase();
		lower.contains("on a hiatus")
			|| lower.contains("on hiatus")
			|| lower.contains("suspendid")
			|| lower.contains("suspendu")
	}
	fn is_completed_legacy(&self) -> bool {
		self.non_appearance_info.to_lowercase().contains("complet")
			|| self.is_oneshot()
			|| self
				.viewing_period_description
				.contains("latest 0 chapters")
	}
	pub fn status(&self) -> MangaStatus {
		match self.title_labels.as_ref().map(|l| l.release_schedule) {
			Some(SCHEDULE_COMPLETED | SCHEDULE_ONE_SHOT) => MangaStatus::Completed,
			Some(SCHEDULE_HIATUS) => MangaStatus::Hiatus,
			Some(schedule) if schedule > 0 => {
				if Self::is_hiatus_text(&self.non_appearance_info) {
					MangaStatus::Hiatus
				} else {
					MangaStatus::Ongoing
				}
			}
			_ => {
				if self.is_completed_legacy() {
					MangaStatus::Completed
				} else if Self::is_hiatus_text(&self.non_appearance_info) {
					MangaStatus::Hiatus
				} else {
					MangaStatus::Ongoing
				}
			}
		}
	}
}
impl From<TitleDetailView> for Manga {
	fn from(value: TitleDetailView) -> Self {
		let status = value.status();
		let description = format!(
			"{}\n\n{}",
			value.overview.as_deref().unwrap_or_default(),
			if status == MangaStatus::Completed {
				""
			} else {
				&value.viewing_period_description
			},
		)
		.trim()
		.into();
		let mut tags: Vec<String> = value
			.genre_list
			.iter()
			.map(|tag| tag.name.trim())
			.filter(|name| !name.is_empty())
			.map(Into::into)
			.collect();
		if let Some(magazine) = value.label_v2.as_ref().and_then(LabelV2::magazine)
			&& !tags.iter().any(|existing| existing == magazine)
		{
			tags.push(magazine.into());
		}
		let base: Manga = value.title.into();
		Manga {
			description: Some(description),
			url: Some(format!("{BASE_URL}/titles/{}", base.key)),
			tags: (!tags.is_empty()).then_some(tags),
			status,
			content_rating: ContentRating::Safe,
			viewer: Viewer::RightToLeft,
			..base
		}
	}
}

#[derive(Message)]
pub struct ChapterListGroup {
	#[prost(message, repeated, tag = "2")]
	pub first_chapter_list: Vec<MangaPlusChapter>,
	#[prost(message, repeated, tag = "4")]
	pub last_chapter_list: Vec<MangaPlusChapter>,
}

#[derive(Clone, Message)]
pub struct MangaPlusChapter {
	#[prost(int32, tag = "2")]
	pub chapter_id: i32,
	#[prost(string, tag = "3")]
	pub name: String,
	#[prost(string, optional, tag = "4")]
	pub sub_title: Option<String>,
	#[prost(int64, tag = "6")]
	pub start_time_stamp: i64,
}
impl MangaPlusChapter {
	pub fn is_expired(&self) -> bool {
		self.sub_title.is_none()
	}
}
impl From<MangaPlusChapter> for Chapter {
	fn from(value: MangaPlusChapter) -> Self {
		let chapter_number = value
			.name
			.find('#')
			.and_then(|idx| value.name[idx + 1..].parse::<f32>().ok());
		Chapter {
			key: value.chapter_id.to_string(),
			title: Some(value.sub_title.unwrap_or(value.name)),
			chapter_number,
			date_uploaded: Some(value.start_time_stamp),
			url: Some(format!("{BASE_URL}/viewer/{}", value.chapter_id)),
			..Default::default()
		}
	}
}

#[derive(Message)]
pub struct MangaViewer {
	#[prost(message, repeated, tag = "1")]
	pub pages: Vec<MangaPlusPage>,
	#[prost(int32, optional, tag = "9")]
	pub title_id: Option<i32>,
	#[prost(string, optional, tag = "19")]
	pub view_token: Option<String>,
}

#[derive(Message)]
pub struct MangaPlusPage {
	#[prost(message, optional, tag = "1")]
	pub manga_page: Option<MangaPage>,
}

#[derive(Message)]
pub struct MangaPage {
	#[prost(string, tag = "1")]
	pub image_url: String,
	#[prost(string, optional, tag = "5")]
	pub encryption_key: Option<String>,
}

#[cfg(test)]
mod tests {
	use super::*;
	use aidoku::alloc::vec;

	fn sample_detail(
		release_schedule: Option<i32>,
		non_appearance_info: &str,
		label_id: Option<i32>,
		genres: &[&str],
	) -> TitleDetailView {
		TitleDetailView {
			title: Title {
				title_id: 100,
				name: "Sample".into(),
				author: None,
				portrait_image_url: "https://example.com/cover.jpg".into(),
				language_code: Some(0),
			},
			overview: Some("Overview".into()),
			viewing_period_description: "First 3 and latest 3 chapters free".into(),
			non_appearance_info: non_appearance_info.into(),
			chapter_list_group: vec![],
			genre_list: genres
				.iter()
				.map(|name| TagName {
					name: (*name).into(),
					slug: (*name).into(),
				})
				.collect(),
			title_labels: release_schedule.map(|schedule| TitleLabels {
				release_schedule: schedule,
			}),
			label_v2: label_id.map(|id| LabelV2 { id }),
		}
	}

	#[test]
	fn release_schedule_maps_status_and_hiatus_text() {
		assert_eq!(
			sample_detail(Some(SCHEDULE_COMPLETED), "", None, &[]).status(),
			MangaStatus::Completed
		);
		assert_eq!(
			sample_detail(Some(SCHEDULE_ONE_SHOT), "", None, &[]).status(),
			MangaStatus::Completed
		);
		assert_eq!(
			sample_detail(Some(SCHEDULE_HIATUS), "", None, &[]).status(),
			MangaStatus::Hiatus
		);
		assert_eq!(
			sample_detail(Some(1), "Series suspendido", None, &[]).status(),
			MangaStatus::Hiatus
		);
		assert_eq!(
			sample_detail(Some(1), "Next chapter next week", None, &[]).status(),
			MangaStatus::Ongoing
		);
	}

	#[test]
	fn magazine_label_and_genres_merge_without_duplicates() {
		let manga: Manga =
			sample_detail(Some(1), "", Some(5), &["Action", "", "Shounen Jump+"]).into();
		assert_eq!(
			manga.tags,
			Some(vec!["Action".into(), "Shounen Jump+".into()])
		);

		let manga_with_mag: Manga = sample_detail(Some(1), "", Some(1), &["Action"]).into();
		assert_eq!(
			manga_with_mag.tags,
			Some(vec!["Action".into(), "Weekly Shounen Jump".into()])
		);
	}
}
