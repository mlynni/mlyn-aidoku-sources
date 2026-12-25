#![no_std]
use aidoku::{
	AidokuError, Chapter, DeepLinkHandler, DeepLinkResult, FilterValue, Home, HomeComponent,
	HomeLayout, HomePartialResult, ImageRequestProvider, Listing, ListingProvider, Manga,
	MangaPageResult, MangaWithChapter, Page, PageContent, Result, Source,
	alloc::{String, Vec, borrow::ToOwned, vec},
	imports::{
		html::Element,
		net::{Request, TimeUnit, set_rate_limit},
		std::{current_date, send_partial_result},
	},
	prelude::*,
};

mod filter;
mod helper;
mod model;

const BASE_URL: &str = "https://weebcentral.com";
const REFERER: &str = "https://weebcentral.com/";
const FETCH_LIMIT: i32 = 32;

struct WeebCentral;

impl Source for WeebCentral {
	fn new() -> Self {
		// Allow burst requests (browse -> details + chapters + optional cover HEAD) without stalling.
		set_rate_limit(5, 1, TimeUnit::Seconds);
		Self
	}

	fn get_search_manga_list(
		&self,
		query: Option<String>,
		page: i32,
		filters: Vec<FilterValue>,
	) -> Result<MangaPageResult> {
		let offset = (page - 1) * FETCH_LIMIT;

		let url = format!(
			"{BASE_URL}/search/data\
					?limit={FETCH_LIMIT}\
					&offset={offset}\
					&display_mode=Full+Display\
					&{}",
			filter::get_filters(query, filters)
		);

		let html = Request::get(&url)?.header("Referer", REFERER).html()?;

		let entries = html
			.select("article:has(section)")
			.map(|elements| {
				elements
					.filter_map(|element| {
						let cover = helper::source_img(&element);

						let title_element = element.select_first("a")?;
						let mut title = title_element.text().unwrap_or_default();

						const OFFICIAL_PREFIX: &str = "Official ";
						if title.starts_with(OFFICIAL_PREFIX) {
							title = title[OFFICIAL_PREFIX.len()..].trim().into();
						}
						let title = helper::clean_title_if_needed(title);

						let url = title_element.attr("abs:href")?;
						let key = url.strip_prefix(BASE_URL).map(String::from)?;

						let info_section = element.select("section").and_then(|s| s.last());
						let authors = info_section.as_ref().and_then(|info| {
							let list: Vec<String> = info
								.select("div:has(strong:contains(Author)) a")
								.map(|els| {
									els.filter_map(|el| {
										el.text()
											.map(|t| String::from(t.trim()))
											.filter(|t| !t.is_empty())
									})
									.collect()
								})
								.unwrap_or_default();
							(!list.is_empty()).then_some(list)
						});
						let status = info_section
							.as_ref()
							.and_then(|info| {
								info.select_first("div:has(strong:contains(Status)) span")
							})
							.and_then(|el| el.text())
							.map(|s| helper::parse_status(&s))
							.unwrap_or_default();
						let type_str = info_section
							.as_ref()
							.and_then(|info| {
								info.select_first("div:has(strong:contains(Type)) span")
							})
							.and_then(|el| el.text())
							.map(|t| String::from(t.trim()))
							.unwrap_or_default();
						let mut tags_vec: Vec<String> = info_section
							.as_ref()
							.and_then(|info| info.select("div:has(strong:contains(Tag)) span"))
							.map(|els| {
								els.filter_map(|el| {
									el.text().map(|t| {
										String::from(t.trim().trim_end_matches(',').trim())
									})
								})
								.filter(|t| !t.is_empty())
								.collect()
							})
							.unwrap_or_default();
						if !type_str.is_empty() && !tags_vec.iter().any(|t| t == &type_str) {
							tags_vec.push(type_str.clone());
						}
						let content_rating = helper::parse_content_rating(&tags_vec);
						let viewer = helper::parse_viewer(&type_str);
						let tags = (!tags_vec.is_empty()).then_some(tags_vec);

						Some(Manga {
							key,
							title,
							cover,
							authors,
							tags,
							status,
							content_rating,
							viewer,
							..Default::default()
						})
					})
					.collect::<Vec<Manga>>()
			})
			.unwrap_or_default();

		let has_next_page = html.select_first("button").is_some();

		Ok(MangaPageResult {
			entries,
			has_next_page,
		})
	}

	fn get_manga_update(
		&self,
		mut manga: Manga,
		needs_details: bool,
		needs_chapters: bool,
	) -> Result<Manga> {
		let manga_url = format!("{BASE_URL}{}", manga.key);
		let chapters_url = helper::full_chapter_list_url(BASE_URL, &manga.key);
		let refresh_cover = helper::is_metadata_refresh(&manga);

		let mut requests: Vec<Request> = Vec::new();
		let details_idx = if needs_details {
			let idx = requests.len();
			requests.push(Request::get(&manga_url)?.header("Referer", REFERER));
			Some(idx)
		} else {
			None
		};
		let chapters_idx = if needs_chapters {
			let idx = requests.len();
			requests.push(Request::get(&chapters_url)?.header("Referer", REFERER));
			Some(idx)
		} else {
			None
		};
		let cover_head_idx = if needs_details
			&& refresh_cover
			&& let Some(existing) = manga.cover.as_deref()
			&& let Ok(req) = Request::head(helper::cache_bust_cover_url(
				helper::strip_query(existing),
				current_date(),
			)) {
			let idx = requests.len();
			requests.push(req.header("Referer", REFERER));
			Some(idx)
		} else {
			None
		};

		let mut details_html = None;
		let mut chapters_html = None;
		let mut cover_version = None;

		if requests.len() == 1 {
			let resp = requests.pop().unwrap().send()?;
			if details_idx.is_some() {
				details_html = Some(resp.get_html()?);
			} else if chapters_idx.is_some() {
				chapters_html = Some(resp.get_html()?);
			}
		} else if !requests.is_empty() {
			let mut responses: Vec<_> = Request::send_all(requests).into_iter().map(Some).collect();
			if let Some(idx) = details_idx {
				let resp = responses[idx]
					.take()
					.ok_or_else(|| error!("Missing details response"))??;
				details_html = Some(resp.get_html()?);
			}
			if let Some(idx) = chapters_idx {
				let resp = responses[idx]
					.take()
					.ok_or_else(|| error!("Missing chapters response"))??;
				chapters_html = Some(resp.get_html()?);
			}
			if let Some(idx) = cover_head_idx
				&& let Some(Ok(resp)) = responses[idx].take()
			{
				cover_version = resp
					.get_header("etag")
					.or_else(|| resp.get_header("ETag"))
					.or_else(|| resp.get_header("last-modified"))
					.or_else(|| resp.get_header("Last-Modified"))
					.and_then(|v| helper::sanitize_version_token(&v));
			}
		}

		if let Some(html) = details_html {

			let (info_element, title_element) = html
				.select("section[x-data] > section")
				.as_ref()
				.and_then(|els| {
					let info = els.first();
					let title = els.last();
					match (info, title) {
						(Some(info), Some(title)) => Some((info, title)),
						_ => None,
					}
				})
				.ok_or_else(|| error!("Missing elements"))?;

			let get_text = |el: &Element, sel: &str| el.select_first(sel).and_then(|e| e.text());

			manga.title = get_text(&title_element, "h1")
				.map(helper::clean_title_if_needed)
				.unwrap_or(manga.title);
			let fresh_cover = helper::source_img(&info_element);
			manga.cover = fresh_cover
				.map(|u| {
					if refresh_cover {
						helper::resolve_refreshed_cover_url(
							manga.cover.as_deref(),
							&u,
							cover_version.as_deref(),
						)
					} else {
						u
					}
				})
				.or(manga.cover);
			manga.authors = info_element
				.select("ul > li:has(strong:contains(Author)) > span > a")
				.map(|els| els.filter_map(|el| el.text()).collect::<Vec<String>>());

			let mut desc = get_text(&title_element, "li:has(strong:contains(Description)) > p")
				.map(|d| d.replace("NOTE: ", "\n\nNOTE: "))
				.unwrap_or_default();

			if let Some(related) = title_element.select("li:has(strong:contains(Related Series)) li") {
				let items: Vec<String> = related
					.filter_map(|series| {
						let link = series.select_first("a")?;
						let link_text = link.text()?;
						let href = link.attr("abs:href").or_else(|| link.attr("href"))?;
						let relation = series
							.select_first("span")
							.and_then(|s| s.text())
							.unwrap_or_default();
						let suffix = if relation.is_empty() {
							String::new()
						} else {
							format!(" {relation}")
						};
						Some(format!("\n- [{link_text}]({href}){suffix}"))
					})
					.collect();
				if !items.is_empty() {
					desc.push_str("\n\nRelated Series(s):");
					for item in items {
						desc.push_str(&item);
					}
				}
			}

			if let Some(alt_titles) = title_element.select("li:has(strong:contains(Associated Name)) li") {
				let items: Vec<String> = alt_titles.filter_map(|el| el.text()).collect();
				if !items.is_empty() {
					desc.push_str("\n\nAssociated Name(s):");
					for item in items {
						desc.push_str(&format!("\n- {item}"));
					}
				}
			}

			if let Some(trackers) = html.select("li:has(strong:contains(Track)) span[data-tip] > a") {
				let items: Vec<String> = trackers
					.filter_map(|tracker| {
						let tip = tracker.parent().and_then(|p| p.attr("data-tip"))?;
						let href = tracker.attr("abs:href").or_else(|| tracker.attr("href"))?;
						Some(format!("\n- [{tip}]({href})"))
					})
					.collect();
				if !items.is_empty() {
					desc.push_str("\n\nTracker(s):");
					for item in items {
						desc.push_str(&item);
					}
				}
			}

			manga.description = (!desc.trim().is_empty()).then(|| desc.trim().into());
			manga.url = Some(manga_url.clone());
			manga.tags = info_element
				.select("ul > li:has(strong:contains(Tag),strong:contains(Type)) a")
				.map(|els| els.filter_map(|el| el.text()).collect::<Vec<String>>());

			let status_str = info_element
				.select_first("ul > li:has(strong:contains(Status)) a")
				.and_then(|x| x.text())
				.unwrap_or_default();

			manga.status = helper::parse_status(&status_str);

			let tags = manga.tags.as_deref().unwrap_or(&[]);
			manga.content_rating = helper::parse_content_rating(tags);

			let type_str =
				get_text(&info_element, "ul > li:has(strong:contains(Type)) a").unwrap_or_default();
			manga.viewer = helper::parse_viewer(&type_str);

		}

		if let Some(html) = chapters_html {

			manga.chapters = html.select("div[x-data]").map(|elements| {
				let elements_vec: Vec<Element> = elements.collect();
				let total = elements_vec.len();
				let titles: Vec<Option<String>> = elements_vec
					.iter()
					.map(|el| el.select_first("span.flex > span").and_then(|e| e.text()))
					.collect();
				let use_indexing = titles
					.iter()
					.any(|t| t.as_deref().is_some_and(helper::has_season_prefix));
				elements_vec
					.into_iter()
					.zip(titles)
					.enumerate()
					.filter_map(|(idx, (element, title))| {
						let url = element
							.select_first("a")
							.and_then(|el| el.attr("abs:href"))?;

						let key = url.strip_prefix(BASE_URL)?.into();

						let mut chapter_number = if use_indexing {
							Some((total - idx) as f32)
						} else {
							title
								.as_ref()
								.and_then(|t| t.rsplit(' ').next())
								.and_then(|num| num.parse::<f32>().ok())
						};

						let is_volume = title.as_ref().is_some_and(|t| t.contains("Volume"));
						let is_chapter = title.as_ref().is_some_and(|t| t.contains("Chapter"));

						let (final_title, volume_number) = match (is_volume, is_chapter) {
							(true, _) => (None, chapter_number.take()),
							(_, true) if !use_indexing => (None, None),
							_ => (title, None),
						};

						let date_uploaded = element
							.select_first("time[datetime]")
							.and_then(|el| el.attr("datetime"))
							.and_then(|dt| chrono::DateTime::parse_from_rfc3339(&dt).ok())
							.map(|d| d.timestamp());

						let is_official = element.select("img").is_some_and(|imgs| {
							imgs.into_iter().any(|img| {
								img.attr("src")
									.is_some_and(|src| src.to_ascii_lowercase().contains("official"))
							})
						});
						let scanlators = is_official.then(|| vec!["Official".into()]);

						Some(Chapter {
							key,
							title: final_title,
							chapter_number,
							volume_number,
							date_uploaded,
							scanlators,
							url: Some(url),
							..Default::default()
						})
					})
					.collect::<Vec<_>>()
			});
		}

		Ok(manga)
	}

	fn get_page_list(&self, _manga: Manga, chapter: Chapter) -> Result<Vec<Page>> {
		let url = format!(
			"{BASE_URL}{}/images?is_prev=False&reading_style=long_strip",
			chapter.key
		);
		let html = Request::get(url)?.header("Referer", REFERER).html()?;

		let pages = html
			.select("section[x-data*=scroll] > img")
			.map(|els| {
				els.filter_map(|el| {
					let page_url = el.attr("abs:src")?;
					Some(Page {
						content: PageContent::url(page_url),
						..Default::default()
					})
				})
				.collect::<Vec<_>>()
			})
			.unwrap_or_default();

		Ok(pages)
	}
}

impl ListingProvider for WeebCentral {
	fn get_manga_list(&self, listing: Listing, page: i32) -> Result<MangaPageResult> {
		match listing.id.as_str() {
			"popular" => self.get_search_manga_list(
				None,
				page,
				vec![FilterValue::Sort {
					id: "Sort".into(),
					index: 2,
					ascending: false,
				}],
			),
			"latest" => self.get_search_manga_list(
				None,
				page,
				vec![FilterValue::Sort {
					id: "Sort".into(),
					index: 5,
					ascending: false,
				}],
			),
			"hot" => {
				let html = Request::get(format!("{BASE_URL}/hot-updates"))?
					.header("Referer", REFERER)
					.html()?;

				let entries = html
					.select("article:not(.hidden)")
					.map(|els| {
						els.filter_map(|el| {
							let manga_key = el
								.select_first("a")?
								.attr("href")?
								.trim_start_matches(BASE_URL)
								.into();
							let cover = helper::source_img(&el);
							let title = el
								.select_first(".text-lg")?
								.text()
								.map(helper::clean_title_if_needed)?;
							Some(Manga {
								key: manga_key,
								title,
								cover,
								..Default::default()
							})
						})
						.collect::<Vec<_>>()
					})
					.unwrap_or_default();

				Ok(MangaPageResult {
					entries,
					has_next_page: false,
				})
			}
			_ => bail!("Invalid listing"),
		}
	}
}

impl Home for WeebCentral {
	fn get_home(&self) -> Result<HomeLayout> {
		send_partial_result(&HomePartialResult::Layout(HomeLayout {
			components: vec![
				HomeComponent {
					title: Some("Hot Updates".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::empty_manga_chapter_list(),
				},
				HomeComponent {
					title: Some("Latest Updates".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::empty_manga_chapter_list(),
				},
				HomeComponent {
					title: Some("Recommendations".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::empty_scroller(),
				},
			],
		}));

		let html = Request::get(BASE_URL)?.header("Referer", REFERER).html()?;

		fn parse_manga_with_chapter(el: &Element) -> Option<MangaWithChapter> {
			let mut links = el.select("a")?;
			let manga_key = links
				.first()?
				.attr("href")?
				.trim_start_matches(BASE_URL)
				.into();
			let chapter_link = links.next_back()?;
			let chapter_key = chapter_link
				.attr("href")?
				.trim_start_matches(BASE_URL)
				.into();
			let cover = helper::source_img(el);
			let title = el
				.select_first(".text-lg")?
				.text()
				.map(helper::clean_title_if_needed)?;
			let chapter_number = chapter_link
				.select_first("div.flex > span")?
				.text()
				.as_ref()
				.and_then(|t| t.rsplit(' ').next())
				.and_then(|num| num.parse::<f32>().ok());
			let date_uploaded = el
				.select_first("time[datetime]")
				.and_then(|el| el.attr("datetime"))
				.and_then(|dt| chrono::DateTime::parse_from_rfc3339(&dt).ok())
				.map(|d| d.timestamp());
			Some(MangaWithChapter {
				manga: Manga {
					key: manga_key,
					title,
					cover,
					..Default::default()
				},
				chapter: Chapter {
					key: chapter_key,
					chapter_number,
					date_uploaded,
					..Default::default()
				},
			})
		}

		fn parse_manga(el: &Element) -> Option<Manga> {
			let key = el
				.select_first("a")?
				.attr("href")?
				.trim_start_matches(BASE_URL)
				.into();
			let cover = helper::source_img(el);
			let title = el
				.select_first(".text-lg")?
				.text()
				.map(helper::clean_title_if_needed)?;
			Some(Manga {
				key,
				title,
				cover,
				..Default::default()
			})
		}

		let hot_updates = html
			.select("section:has(h2:contains(Hot Updates)) article:not(.hidden)")
			.map(|els| {
				els.filter_map(|el| parse_manga_with_chapter(&el))
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();

		let latest_updates = html
			.select("section:has(h2:contains(Latest Updates)) article")
			.map(|els| {
				els.filter_map(|el| parse_manga_with_chapter(&el))
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();

		let recommendations = html
			.select(
				"section:has(span:contains(Recommendations)) li.glide__slide:not(.glide__slide--clone)",
			)
			.map(|els| {
				els.filter_map(|el| parse_manga(&el).map(Into::into))
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();

		Ok(HomeLayout {
			components: vec![
				HomeComponent {
					title: Some("Hot Updates".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::MangaChapterList {
						page_size: Some(3),
						entries: hot_updates,
						listing: Some(Listing {
							id: "hot".into(),
							name: "Hot Updates".into(),
							..Default::default()
						}),
					},
				},
				HomeComponent {
					title: Some("Latest Updates".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::MangaChapterList {
						page_size: Some(3),
						entries: latest_updates,
						listing: None,
					},
				},
				HomeComponent {
					title: Some("Recommendations".into()),
					subtitle: None,
					value: aidoku::HomeComponentValue::Scroller {
						entries: recommendations,
						listing: None,
					},
				},
			],
		})
	}
}

impl ImageRequestProvider for WeebCentral {
	fn get_image_request(
		&self,
		url: String,
		_context: Option<aidoku::PageContext>,
	) -> Result<Request> {
		Ok(Request::get(url)?.header("Referer", REFERER))
	}
}

impl DeepLinkHandler for WeebCentral {
	fn handle_deep_link(&self, url: String) -> Result<Option<DeepLinkResult>> {
		if !url.starts_with(BASE_URL) {
			return Ok(None);
		}

		let key = &url[BASE_URL.len()..]; // remove base url prefix

		const SERIES_PATH: &str = "/series";
		const CHAPTER_PATH: &str = "/chapters";

		if key.starts_with(SERIES_PATH) {
			// ex: https://weebcentral.com/series/01J76XYEZYBE7Y3MEY7AEQ8MQN/Solo-Max-Level-Newbie
			Ok(Some(DeepLinkResult::Manga { key: key.into() }))
		} else if key.starts_with(CHAPTER_PATH) {
			// ex: https://weebcentral.com/chapters/01JXNANGY619TDR9F4FST2M5E8
			let html = Request::get(&url)?.html()?;
			let manga_key = html
				.select_first("main a")
				.and_then(|e| e.attr("href"))
				.and_then(|url| url.strip_prefix(BASE_URL).map(|s| s.to_owned()))
				.ok_or(AidokuError::message("Missing manga key"))?;

			Ok(Some(DeepLinkResult::Chapter {
				manga_key,
				key: key.into(),
			}))
		} else {
			Ok(None)
		}
	}
}

register_source!(
	WeebCentral,
	ListingProvider,
	Home,
	ImageRequestProvider,
	DeepLinkHandler
);
