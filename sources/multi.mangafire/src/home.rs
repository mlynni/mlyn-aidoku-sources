use crate::{
	MangaFire,
	helpers::{DecodeOutcome, api_request_with_keys, decode_api_response_with_keys, get_site_keys},
	models::{ApiManga, ApiResponse},
	settings,
};
use aidoku::{
	Chapter, Home, HomeComponent, HomeLayout, HomePartialResult, Manga, MangaWithChapter, Result,
	alloc::{Vec, borrow::Cow, vec},
	imports::{
		net::{Request, RequestError, Response},
		std::send_partial_result,
	},
	prelude::*,
};

fn build_home_params(order_key: &'static str) -> Vec<(Cow<'static, str>, Cow<'static, str>)> {
	let mut params: Vec<(Cow<'static, str>, Cow<'static, str>)> = vec![
		(order_key.into(), "desc".into()),
		("page".into(), "1".into()),
		("limit".into(), "30".into()),
	];
	if let Ok(langs) = settings::get_languages() {
		for lang in langs {
			params.push(("languages[]".into(), lang.into()));
		}
	}
	for rating in settings::get_content_ratings() {
		params.push(("content_ratings[]".into(), rating.into()));
	}
	params
}

fn fetch_home_pair(
	trending_params: &[(Cow<'_, str>, Cow<'_, str>)],
	latest_params: &[(Cow<'_, str>, Cow<'_, str>)],
) -> Result<(ApiResponse<ApiManga>, ApiResponse<ApiManga>)> {
	let mut keys = get_site_keys(false)?;
	for attempt in 0..2 {
		let responses: [core::result::Result<Response, RequestError>; 2] = Request::send_all([
			api_request_with_keys("/titles", trending_params, &keys)?,
			api_request_with_keys("/titles", latest_params, &keys)?,
		])
		.try_into()
		.expect("requests vec length should be 2");
		let [trending_res, latest_res] = responses;

		let trending_dec =
			decode_api_response_with_keys::<ApiResponse<ApiManga>>(trending_res?, &keys, attempt == 0);
		let latest_dec =
			decode_api_response_with_keys::<ApiResponse<ApiManga>>(latest_res?, &keys, attempt == 0);

		match (trending_dec, latest_dec) {
			(DecodeOutcome::Ok(t), DecodeOutcome::Ok(l)) => return Ok((t, l)),
			(DecodeOutcome::KeyRetired, _) | (_, DecodeOutcome::KeyRetired) if attempt == 0 => {
				settings::set_cached_site_keys(None);
				keys = get_site_keys(true)?;
			}
			(DecodeOutcome::KeyRetired, _) | (_, DecodeOutcome::KeyRetired) => {
				bail!("MangaFire signing keys retired");
			}
			(DecodeOutcome::Err(e), _) | (_, DecodeOutcome::Err(e)) => return Err(e),
		}
	}
	bail!("Failed to load MangaFire home feed")
}

impl Home for MangaFire {
	fn get_home(&self) -> Result<HomeLayout> {
		// send basic home layout
		send_partial_result(&HomePartialResult::Layout(HomeLayout {
			components: vec![
				HomeComponent {
					title: Some("Trending".into()),
					subtitle: Some("Trending Now".into()),
					value: aidoku::HomeComponentValue::empty_scroller(),
				},
				HomeComponent {
					title: Some("Latest Updates".into()),
					subtitle: Some("Fresh Chapters".into()),
					value: aidoku::HomeComponentValue::empty_manga_chapter_list(),
				},
			],
		}));

		let trending_params = build_home_params("order[trending]");
		let latest_params = build_home_params("order[chapter_updated_at]");
		let (trending, latest) = fetch_home_pair(&trending_params, &latest_params)?;

		let components = vec![
			HomeComponent {
				title: Some("Trending".into()),
				subtitle: Some("Trending Now".into()),
				value: aidoku::HomeComponentValue::Scroller {
					entries: trending
						.data
						.into_iter()
						.map(Manga::from)
						.map(Into::into)
						.collect(),
					listing: None,
				},
			},
			HomeComponent {
				title: Some("Latest Updates".into()),
				subtitle: Some("Fresh Chapters".into()),
				value: aidoku::HomeComponentValue::MangaChapterList {
					page_size: Some(5),
					entries: latest
						.data
						.into_iter()
						.map(|item| {
							let chapter_number = item.latest_chapter;
							MangaWithChapter {
								manga: item.into(),
								chapter: Chapter {
									chapter_number,
									..Default::default()
								},
							}
						})
						.collect(),
					listing: None,
				},
			},
		];

		Ok(HomeLayout { components })
	}
}
