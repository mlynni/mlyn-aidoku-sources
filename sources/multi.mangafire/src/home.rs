use crate::{
	MangaFire,
	helpers::{api_request, decode_api_response},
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

		let responses: [core::result::Result<Response, RequestError>; 2] = Request::send_all([
			api_request("/titles", &trending_params)?,
			api_request("/titles", &latest_params)?,
		])
		.try_into()
		.expect("requests vec length should be 2");
		let [trending_res, latest_res] = responses;

		let trending: ApiResponse<ApiManga> = decode_api_response(trending_res?)?;
		let latest: ApiResponse<ApiManga> = decode_api_response(latest_res?)?;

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
