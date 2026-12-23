use crate::{
	helpers, settings,
	models::{
		ApiChapter, ApiRefusal, ApiResponse, BrowseHarvestResult, ChapterItems,
		ChaptersHarvestResult, EncryptedBody, HarvestedChapter, InitialData, PagesHarvestResult,
		TagsSearchResponse,
	},
	site_key::{self, CachedSiteKey, SiteKey, USER_AGENT},
};
use aidoku::{
	Result,
	alloc::{String, Vec, format, string::ToString, vec},
	helpers::uri::{QueryParameters, encode_uri_component},
	imports::{
		js::{JsContext, WebView},
		net::{Request, Response},
		std::sleep,
	},
	prelude::*,
};
use serde::{Deserialize, de::DeserializeOwned};

const HARVEST_BROWSE_JS: &str = include_str!("../assets/harvest_browse.js");
const HARVEST_CHAPTERS_JS: &str = include_str!("../assets/harvest_chapters.js");
const CHAPTER_PAGES_JS: &str = include_str!("../assets/chapter_pages.js");

const WAF_ERROR_MSG: &str = "Comix requested a security check. Open Comix Settings → Connection (Verify comix.li / Verify comix.st / Verify comix.ws) or switch Mirror.";

const READY_PROBE_JS: &str = "(() => JSON.stringify({ ready: document.readyState || 'loading', href: location.href || '', path: location.pathname || '', title: document.title || '', hasInitialData: !!document.querySelector('script#initial-data'), waf: (location.pathname || '').startsWith('/@waf/') || document.title === 'Security check' || document.title === 'Just a moment...' || !!document.querySelector('iframe[src*=\"/@waf/challenge\"]') }))()";

const POLL_RESULT_JS: &str = "(() => JSON.stringify({ waf: !!window.__comixWaf || (location.pathname || '').startsWith('/@waf/') || document.title === 'Security check' || !!document.querySelector('iframe[src*=\"/@waf/challenge\"]'), done: !!window.__comixResult, error: window.__comixError || null, result: window.__comixResult || null }))()";

const READ_INITIAL_DATA_JS: &str = "(() => { const s = document.querySelector('script#initial-data'); return s ? (s.textContent || '') : ''; })()";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadyProbe {
	ready: String,
	href: String,
	#[serde(default)]
	has_initial_data: bool,
	waf: bool,
}

#[derive(Deserialize)]
struct PollState {
	waf: bool,
	done: bool,
	error: Option<String>,
	result: Option<serde_json::Value>,
}

/// How long to let a security check resolve on its own before giving up.
/// The Turnstile widget on `/@waf/challenge` usually passes automatically in a real
/// WebView and then redirects, so we wait for that instead of failing immediately.
const WAF_AUTO_PASS_SECS: i32 = 25;

enum Ready {
	Page,
	Waf,
}

enum Polled<T> {
	Done(T),
	Waf,
}

fn sleep_ms(timer: &JsContext, ms: u32) {
	let _ = timer.eval(&format!("var t=Date.now()+{ms};while(Date.now()<t){{}};''"));
}

fn pause_poll(timer: &JsContext, step: i32, fast_steps: i32) {
	if step < fast_steps {
		sleep_ms(timer, 25);
	} else {
		sleep(1);
	}
}

fn wait_webview_ready(wv: &WebView, timeout_secs: i32, wait_for_initial_data: bool) -> Result<Ready> {
	const FAST_STEPS: i32 = 60;
	let timer = JsContext::new();
	for step in 0..(FAST_STEPS + timeout_secs) {
		if let Ok(raw) = wv.eval(READY_PROBE_JS)
			&& let Ok(probe) = serde_json::from_str::<ReadyProbe>(&raw)
		{
			if probe.waf {
				return Ok(Ready::Waf);
			}
			let loaded = !probe.href.is_empty()
				&& probe.href != "about:blank"
				&& probe.ready != "loading";
			if loaded && (!wait_for_initial_data || probe.has_initial_data || probe.ready == "complete") {
				return Ok(Ready::Page);
			}
		}
		pause_poll(&timer, step, FAST_STEPS);
	}
	bail!("Timed out waiting for Comix WebView to load")
}

const SYNC_WAF_COOKIE_JS: &str = "(() => { const m = document.cookie.match(/(?:^|;\\s*)waf_pass=([^;]+)/); return m ? decodeURIComponent(m[1]) : ''; })()";

fn extract_waf_pass_from_header(raw: &str) -> Option<String> {
	for segment in raw.split([',', ';']) {
		let trimmed = segment.trim();
		if let Some(value) = trimmed.strip_prefix("waf_pass=") {
			let token = value.split(';').next().unwrap_or(value).trim();
			if !token.is_empty() {
				return Some(token.to_string());
			}
		}
	}
	None
}

fn capture_waf_pass(resp: &Response, base_url: &str) {
	if let Some(raw) = resp
		.get_header("Set-Cookie")
		.or_else(|| resp.get_header("set-cookie"))
		&& let Some(token) = extract_waf_pass_from_header(&raw)
	{
		settings::set_waf_pass_for(base_url, &token);
	}
}

fn sync_waf_cookie_from_webview(wv: &WebView, url: &str) {
	if let Ok(token) = wv.eval(SYNC_WAF_COOKIE_JS) {
		let trimmed = token.trim();
		if !trimmed.is_empty() {
			settings::set_waf_pass_for(url, trimmed);
		}
	}
}

const WV_FETCH_BATCH_JS: &str = r#"(() => {
	window.__comixResult = null;
	window.__comixError = null;
	window.__comixWaf = false;
	const urls = __URLS_JSON__;
	const toBase64 = (buf) => {
		const bytes = new Uint8Array(buf);
		let bin = "";
		for (let i = 0; i < bytes.length; i += 8192) {
			bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 8192));
		}
		return btoa(bin);
	};
	Promise.all(urls.map((u) =>
		fetch(u, {
			credentials: "include",
			headers: {
				"Accept": "application/json",
				"X-Requested-With": "XMLHttpRequest",
				"X-Rt": "0"
			}
		}).then(async (r) => {
			const enc = r.headers.get("x-enc") || "";
			const buildId = r.headers.get("x-build-id") || "";
			if (enc === "3" && r.ok) {
				const buf = await r.arrayBuffer();
				return { status: r.status, enc, buildId, body: "", bodyBase64: toBase64(buf) };
			}
			return { status: r.status, enc, buildId, body: await r.text(), bodyBase64: "" };
		})
	)).then((items) => {
		window.__comixResult = items;
	}).catch((e) => {
		window.__comixError = String((e && e.message) || e);
	});
	return "started";
})()"#;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WvFetchItem {
	status: i32,
	#[serde(default)]
	enc: String,
	#[serde(default)]
	build_id: String,
	#[serde(default)]
	body: String,
	#[serde(default)]
	body_base64: String,
}

#[allow(dead_code)]
pub enum ApiError {
	CaptchaRequired,
	Other(String),
}

enum PayloadOutcome<T> {
	Ok(T),
	CaptchaRequired,
	KeyRetired,
	GatewayRetry,
	Fatal(String),
}

pub fn is_waf_error(err: &aidoku::AidokuError) -> bool {
	format!("{err:?}").contains(WAF_ERROR_MSG)
}

pub fn load_or_extract_site_key(
	base_url: &str,
	force_refresh: bool,
) -> core::result::Result<CachedSiteKey, ApiError> {
	let current_host = base_url
		.strip_prefix("https://")
		.or_else(|| base_url.strip_prefix("http://"))
		.unwrap_or(base_url)
		.split(['/', ':', '?', '#'])
		.next()
		.unwrap_or("");
	if !force_refresh
		&& let Some(raw) = settings::cached_site_key()
		&& let Some(cached) = CachedSiteKey::deserialize(&raw)
		&& (cached.host.is_empty() || cached.host == current_host)
	{
		return Ok(cached);
	}
	let waf_pass = settings::waf_pass_for(base_url);
	site_key::extract_site_key(base_url, waf_pass.as_deref())
		.map_err(|e| ApiError::Other(format!("{e:?}")))
}

pub fn build_signed_api_url(
	base_url: &str,
	api_path: &str,
	params: &[(String, String)],
	key: &SiteKey,
) -> String {
	let base = base_url.trim_end_matches('/');
	let sig = key.sign(api_path, params);
	let mut qs = QueryParameters::new();
	for (k, v) in params {
		qs.push(k, Some(v));
	}
	qs.push("_", Some(&sig));
	format!("{base}/api/v1{api_path}?{qs}")
}

fn resolve_referer(base_url: &str, referer_path: &str) -> String {
	let base = base_url.trim_end_matches('/');
	if referer_path.starts_with("http") {
		referer_path.to_string()
	} else {
		format!("{base}{referer_path}")
	}
}

fn build_signed_api_request(
	base: &str,
	api_path: &str,
	params: &[(String, String)],
	key: &SiteKey,
	referer: &str,
	waf_pass: Option<&str>,
) -> core::result::Result<Request, ApiError> {
	let url = build_signed_api_url(base, api_path, params, key);
	let mut req = Request::get(&url)
		.map_err(|e| ApiError::Other(format!("{e:?}")))?
		.header("User-Agent", USER_AGENT)
		.header("Accept", "application/json")
		.header("X-Requested-With", "XMLHttpRequest")
		.header("X-Rt", "0")
		.header("Referer", referer);
	if let Some(token) = waf_pass.filter(|t| !t.trim().is_empty()) {
		req = req.header("Cookie", &format!("waf_pass={token}"));
	}
	Ok(req)
}

fn decode_signed_payload<T: DeserializeOwned>(
	cached: &CachedSiteKey,
	status: i32,
	build_id: Option<&str>,
	enc_header: Option<&str>,
	raw_bytes: &[u8],
) -> PayloadOutcome<T> {
	if (200..300).contains(&status) {
		if let Some(bid) = build_id.map(str::trim).filter(|s| !s.is_empty())
			&& site_key::is_newer_build(bid, &cached.build)
		{
			settings::set_cached_site_key(None);
		}
		let payload = if enc_header == Some("3") {
			match cached.key.decrypt(raw_bytes) {
				Ok(p) => p,
				Err(e) => return PayloadOutcome::Fatal(format!("{e:?}")),
			}
		} else if enc_header == Some("2") {
			let raw_body = String::from_utf8_lossy(raw_bytes);
			let wrapper = match serde_json::from_str::<EncryptedBody>(&raw_body) {
				Ok(w) => w,
				Err(e) => return PayloadOutcome::Fatal(format!("Encrypted wrapper JSON error: {e}")),
			};
			match cached.key.decrypt_v2(&wrapper.e) {
				Ok(p) => p,
				Err(e) => return PayloadOutcome::Fatal(format!("{e:?}")),
			}
		} else {
			String::from_utf8_lossy(raw_bytes).into_owned()
		};
		return match serde_json::from_str::<T>(&payload) {
			Ok(parsed) => {
				settings::mark_verified(true);
				PayloadOutcome::Ok(parsed)
			}
			Err(e) => PayloadOutcome::Fatal(format!("API JSON parse error: {e}")),
		};
	}

	let raw_body = String::from_utf8_lossy(raw_bytes);
	let refusal = serde_json::from_str::<ApiRefusal>(&raw_body).ok();
	let err_str = refusal
		.as_ref()
		.and_then(|r| r.error.as_deref())
		.unwrap_or("");
	let code_str = refusal.as_ref().and_then(|r| r.code_str());

	if err_str == "captcha_required" {
		return PayloadOutcome::CaptchaRequired;
	}
	if matches!(code_str.as_deref(), Some("key_retired" | "invalid_token")) {
		return PayloadOutcome::KeyRetired;
	}
	if status == 502 {
		return PayloadOutcome::GatewayRetry;
	}
	PayloadOutcome::Fatal(format!("Comix API returned status {status}"))
}

fn resolve_active_site_key(
	base: &str,
	key_refreshed: bool,
	referer_path: &str,
) -> core::result::Result<(CachedSiteKey, String, String, Option<String>), ApiError> {
	let active_base = settings::base_url();
	let effective_base = if cached_host_differs(base, &active_base) {
		active_base.as_str()
	} else {
		base
	};
	let cached = load_or_extract_site_key(effective_base, key_refreshed)?;
	let post_base = if !cached.host.is_empty()
		&& !helpers::host_of(effective_base).eq_ignore_ascii_case(&cached.host)
	{
		format!("https://{}", cached.host)
	} else {
		effective_base.to_string()
	};
	let active_referer = resolve_referer(&post_base, referer_path);
	let waf_pass = settings::waf_pass_for(&post_base);
	Ok((cached, post_base, active_referer, waf_pass))
}

pub fn call_signed_api<T: DeserializeOwned>(
	base_url: &str,
	api_path: &str,
	params: &[(String, String)],
	referer_path: &str,
) -> core::result::Result<T, ApiError> {
	let base = base_url.trim_end_matches('/');
	let mut key_refreshed = false;
	let mut gateway_retried = false;

	loop {
		let (cached, post_base, active_referer, waf_pass) =
			resolve_active_site_key(base, key_refreshed, referer_path)?;
		let req = build_signed_api_request(
			&post_base,
			api_path,
			params,
			&cached.key,
			&active_referer,
			waf_pass.as_deref(),
		)?;

		let resp = req.send().map_err(|e| ApiError::Other(format!("{e:?}")))?;
		capture_waf_pass(&resp, &post_base);

		let status = resp.status_code();
		let build_id = resp.get_header("x-build-id");
		let enc_header = resp.get_header("x-enc");
		let body_bytes = resp.get_data().unwrap_or_default();

		match decode_signed_payload::<T>(
			&cached,
			status,
			build_id.as_deref(),
			enc_header.as_deref(),
			&body_bytes,
		) {
			PayloadOutcome::Ok(parsed) => return Ok(parsed),
			PayloadOutcome::CaptchaRequired => return Err(ApiError::CaptchaRequired),
			PayloadOutcome::KeyRetired if !key_refreshed => {
				settings::set_cached_site_key_for(&post_base, None);
				key_refreshed = true;
			}
			PayloadOutcome::KeyRetired => {
				return Err(ApiError::Other("Comix signing key retired".into()));
			}
			PayloadOutcome::GatewayRetry if !gateway_retried => {
				sleep(1);
				gateway_retried = true;
			}
			PayloadOutcome::GatewayRetry => {
				return Err(ApiError::Other("Comix API returned status 502".into()));
			}
			PayloadOutcome::Fatal(msg) => return Err(ApiError::Other(msg)),
		}
	}
}

pub fn call_signed_api_batch<T: DeserializeOwned>(
	base_url: &str,
	requests: &[(&str, Vec<(String, String)>)],
	referer_path: &str,
) -> core::result::Result<Vec<T>, ApiError> {
	if requests.is_empty() {
		return Ok(Vec::new());
	}
	let base = base_url.trim_end_matches('/');
	let mut out = Vec::with_capacity(requests.len());
	let mut key_refreshed = false;

	for chunk in requests.chunks(4) {
		let mut gateway_retried = false;
		loop {
			let (cached, post_base, active_referer, waf_pass) =
				resolve_active_site_key(base, key_refreshed, referer_path)?;
			let mut reqs = Vec::with_capacity(chunk.len());
			for (api_path, params) in chunk {
				reqs.push(build_signed_api_request(
					&post_base,
					api_path,
					params,
					&cached.key,
					&active_referer,
					waf_pass.as_deref(),
				)?);
			}

			let responses = Request::send_all(reqs);
			if responses.len() != chunk.len() {
				return Err(ApiError::Other("Mismatched Comix batch response count".into()));
			}

			let mut chunk_results = Vec::with_capacity(chunk.len());
			let mut retry_reason: Option<PayloadOutcome<T>> = None;

			for resp_res in responses {
				let resp = resp_res.map_err(|e| ApiError::Other(format!("{e:?}")))?;
				capture_waf_pass(&resp, &post_base);
				let status = resp.status_code();
				let build_id = resp.get_header("x-build-id");
				let enc_header = resp.get_header("x-enc");
				let body_bytes = resp.get_data().unwrap_or_default();

				match decode_signed_payload::<T>(
					&cached,
					status,
					build_id.as_deref(),
					enc_header.as_deref(),
					&body_bytes,
				) {
					PayloadOutcome::Ok(val) => chunk_results.push(val),
					other => {
						retry_reason = Some(other);
						break;
					}
				}
			}

			match retry_reason {
				None => {
					out.extend(chunk_results);
					break;
				}
				Some(PayloadOutcome::CaptchaRequired) => return Err(ApiError::CaptchaRequired),
				Some(PayloadOutcome::KeyRetired) if !key_refreshed => {
					settings::set_cached_site_key_for(&post_base, None);
					key_refreshed = true;
				}
				Some(PayloadOutcome::KeyRetired) => {
					return Err(ApiError::Other("Comix signing key retired".into()));
				}
				Some(PayloadOutcome::GatewayRetry) if !gateway_retried => {
					sleep(1);
					gateway_retried = true;
				}
				Some(PayloadOutcome::GatewayRetry) => {
					return Err(ApiError::Other("Comix API returned status 502".into()));
				}
				Some(PayloadOutcome::Fatal(msg)) => return Err(ApiError::Other(msg)),
				Some(PayloadOutcome::Ok(_)) => unreachable!(),
			}
		}
	}

	Ok(out)
}

fn recover_from_waf_inner(
	wv: &WebView,
	url: &str,
	wait_for_initial_data: bool,
	wait_for_challenge_load: bool,
) -> Result<()> {
	if wait_for_challenge_load {
		let timer = JsContext::new();
		for _ in 0..12 {
			sleep_ms(&timer, 150);
			if let Ok(raw) = wv.eval(READY_PROBE_JS)
				&& let Ok(probe) = serde_json::from_str::<ReadyProbe>(&raw)
				&& (probe.waf || probe.href != url)
			{
				break;
			}
		}
	}

	let mut cleared = false;
	for _ in 0..WAF_AUTO_PASS_SECS {
		sleep(1);
		if let Ok(raw) = wv.eval(READY_PROBE_JS)
			&& let Ok(probe) = serde_json::from_str::<ReadyProbe>(&raw)
			&& !probe.waf
			&& probe.ready != "loading"
		{
			cleared = true;
			break;
		}
	}
	if !cleared {
		settings::mark_verified(false);
		bail!("{WAF_ERROR_MSG}");
	}
	// The check may redirect to `/` instead of the page we wanted, so load it again.
	wv.load(Request::get(url)?)?;
	match wait_webview_ready(wv, 20, wait_for_initial_data)? {
		Ready::Page => {
			sync_waf_cookie_from_webview(wv, url);
			settings::mark_verified(true);
			Ok(())
		}
		Ready::Waf => {
			settings::mark_verified(false);
			bail!("{WAF_ERROR_MSG}")
		}
	}
}

/// Waits for the security check to clear, then reloads `url` and waits for the real page.
/// Fails with `WAF_ERROR_MSG` if the check needs manual interaction or never clears.
fn recover_from_waf(wv: &WebView, url: &str, wait_for_initial_data: bool) -> Result<()> {
	recover_from_waf_inner(wv, url, wait_for_initial_data, false)
}

/// Opens `url` in a fresh WebView, recovering from a security check when possible.
fn open_page(url: &str, wait_for_initial_data: bool) -> Result<WebView> {
	let wv = WebView::new();
	wv.load(Request::get(url)?)?;
	match wait_webview_ready(&wv, 20, wait_for_initial_data)? {
		Ready::Page => {
			sync_waf_cookie_from_webview(&wv, url);
			settings::mark_verified(true);
		}
		Ready::Waf => recover_from_waf(&wv, url, wait_for_initial_data)?,
	}
	Ok(wv)
}

fn open_lightweight_origin(base_url: &str) -> Result<WebView> {
	let robots_url = format!("{}/robots.txt", base_url.trim_end_matches('/'));
	open_page(&robots_url, false)
}

pub fn eval_secure_key_module(
	base_url: &str,
	secure_url: &str,
	find_key_js: &str,
) -> Result<String> {
	let wv = open_lightweight_origin(base_url)?;
	let url_json = serde_json::to_string(secure_url)
		.map_err(|e| error!("Failed to encode Comix secure module URL: {e}"))?;
	let inject_js = format!(
		"(() => {{ if (!window.keyHolders) {{ window.keyHolders = new Set(); Object.defineProperty = new Proxy(Object.defineProperty, {{ apply(define, self, args) {{ const holder = Reflect.apply(define, self, args); window.keyHolders.add(holder); return holder; }}, }}); }} const s = document.createElement('script'); s.type = 'module'; s.src = {url_json}; (document.head || document.documentElement).appendChild(s); return 'ok'; }})()"
	);
	wv.eval(&inject_js)
		.map_err(|_| error!("Failed to inject Comix secure module script"))?;

	const FAST_STEPS: i32 = 80;
	let timer = JsContext::new();
	for step in 0..(FAST_STEPS + 18) {
		if let Ok(raw) = wv.eval(find_key_js) {
			let trimmed = raw.trim();
			if !trimmed.is_empty() {
				return Ok(trimmed.to_string());
			}
		}
		pause_poll(&timer, step, FAST_STEPS);
	}
	bail!("Timed out extracting Comix site key in WebView")
}

fn poll_webview_result<T: DeserializeOwned>(wv: &WebView, max_secs: i32) -> Result<Polled<T>> {
	const FAST_STEPS: i32 = 120;
	let timer = JsContext::new();
	sleep_ms(&timer, 20);
	for step in 0..(FAST_STEPS + max_secs) {
		if let Ok(raw) = wv.eval(POLL_RESULT_JS)
			&& let Ok(state) = serde_json::from_str::<PollState>(&raw)
		{
			if state.waf {
				return Ok(Polled::Waf);
			}
			if let Some(err) = state.error {
				bail!("Comix error: {err}");
			}
			if state.done
				&& let Some(val) = state.result
			{
				return serde_json::from_value::<T>(val)
					.map(Polled::Done)
					.map_err(|e| error!("Failed to parse Comix WebView result: {e}"));
			}
		}
		pause_poll(&timer, step, FAST_STEPS);
	}
	bail!("Timed out waiting for Comix page data")
}

/// Runs a harvest script and polls for its result. If a security check shows up mid-run,
/// waits for it to clear, reloads the page, and runs the script once more.
fn run_script<T: DeserializeOwned>(
	wv: &WebView,
	url: &str,
	script: &str,
	start_error: &str,
	max_secs: i32,
) -> Result<T> {
	for attempt in 0..2 {
		wv.eval(script).map_err(|_| error!("{start_error}"))?;
		match poll_webview_result::<T>(wv, max_secs)? {
			Polled::Done(value) => return Ok(value),
			Polled::Waf if attempt == 0 => recover_from_waf(wv, url, false)?,
			Polled::Waf => break,
		}
	}
	settings::mark_verified(false);
	bail!("{WAF_ERROR_MSG}")
}

fn run_wv_signed_batch<T: DeserializeOwned>(
	wv: &WebView,
	base_url: &str,
	requests: &[(&str, Vec<(String, String)>)],
) -> Result<Vec<T>> {
	if requests.is_empty() {
		return Ok(Vec::new());
	}
	let base = base_url.trim_end_matches('/');
	let robots_url = format!("{base}/robots.txt");
	let challenge_url = format!("{base}/@waf/challenge");
	let mut key_refreshed = false;
	let mut waf_retried = false;
	let mut gateway_retried = false;

	loop {
		let cached = load_or_extract_site_key(base, key_refreshed).map_err(|e| match e {
			ApiError::CaptchaRequired => error!("{WAF_ERROR_MSG}"),
			ApiError::Other(msg) => error!("{msg}"),
		})?;

		let urls: Vec<String> = requests
			.iter()
			.map(|(api_path, params)| build_signed_api_url(base, api_path, params, &cached.key))
			.collect();
		let urls_json = serde_json::to_string(&urls)
			.map_err(|e| error!("Failed to serialize Comix API URLs: {e}"))?;
		let script = WV_FETCH_BATCH_JS.replace("__URLS_JSON__", &urls_json);

		let items: Vec<WvFetchItem> = run_script(
			wv,
			&robots_url,
			&script,
			"Failed to start Comix WebView API fetch",
			25,
		)?;
		if items.len() != requests.len() {
			bail!("Unexpected Comix WebView API batch response count");
		}

		let mut out = Vec::with_capacity(items.len());
		let mut retry_reason: Option<PayloadOutcome<T>> = None;

		for item in items {
			let bid = (!item.build_id.is_empty()).then_some(item.build_id.as_str());
			let enc = (!item.enc.is_empty()).then_some(item.enc.as_str());
			let outcome = if !item.body_base64.is_empty() {
				match site_key::decode_base64(&item.body_base64) {
					Some(bytes) => {
						decode_signed_payload::<T>(&cached, item.status, bid, enc, &bytes)
					}
					None => PayloadOutcome::Fatal(
						"Invalid base64 payload from Comix WebView API".into(),
					),
				}
			} else {
				decode_signed_payload::<T>(&cached, item.status, bid, enc, item.body.as_bytes())
			};
			match outcome {
				PayloadOutcome::Ok(val) => out.push(val),
				other => {
					retry_reason = Some(other);
					break;
				}
			}
		}

		match retry_reason {
			None => return Ok(out),
			Some(PayloadOutcome::CaptchaRequired) if !waf_retried => {
				wv.load(Request::get(&challenge_url)?)?;
				recover_from_waf_inner(wv, &robots_url, false, true)?;
				waf_retried = true;
			}
			Some(PayloadOutcome::CaptchaRequired) => {
				settings::mark_verified(false);
				bail!("{WAF_ERROR_MSG}");
			}
			Some(PayloadOutcome::KeyRetired) if !key_refreshed => {
				settings::set_cached_site_key(None);
				key_refreshed = true;
			}
			Some(PayloadOutcome::KeyRetired) => {
				bail!("Comix signing key retired");
			}
			Some(PayloadOutcome::GatewayRetry) if !gateway_retried => {
				sleep(1);
				gateway_retried = true;
			}
			Some(PayloadOutcome::GatewayRetry) => {
				bail!("Comix API returned status 502");
			}
			Some(PayloadOutcome::Fatal(msg)) => bail!("{msg}"),
			Some(PayloadOutcome::Ok(_)) => unreachable!(),
		}
	}
}

pub fn call_signed_api_in_webview<T: DeserializeOwned>(
	base_url: &str,
	api_path: &str,
	params: &[(String, String)],
) -> Result<T> {
	let wv = open_lightweight_origin(base_url)?;
	let mut res: Vec<T> = run_wv_signed_batch(&wv, base_url, &[(api_path, params.to_vec())])?;
	res.pop()
		.ok_or_else(|| error!("Empty Comix WebView API response"))
}

pub fn fetch_chapters_in_webview(base_url: &str, hid: &str) -> Result<Vec<HarvestedChapter>> {
	let wv = open_lightweight_origin(base_url)?;
	let api_path = format!("/manga/{hid}/chapters");
	let page1_params = vec![
		("page".into(), "1".into()),
		("limit".into(), "100".into()),
		("order[number]".into(), "desc".into()),
	];

	let mut first_batch: Vec<ApiResponse<ChapterItems>> =
		run_wv_signed_batch(&wv, base_url, &[(&api_path, page1_params)])?;
	let Some(first) = first_batch.pop() else {
		bail!("Empty Comix WebView chapters response");
	};

	let last_page = first.result.meta.last_page;
	let mut all: Vec<HarvestedChapter> = first
		.result
		.items
		.into_iter()
		.map(ApiChapter::into_harvested)
		.collect();

	if last_page > 1 {
		let rest_reqs: Vec<(String, Vec<(String, String)>)> = (2..=last_page)
			.map(|page| {
				(
					api_path.clone(),
					vec![
						("page".into(), page.to_string()),
						("limit".into(), "100".into()),
						("order[number]".into(), "desc".into()),
					],
				)
			})
			.collect();
		for chunk in rest_reqs.chunks(6) {
			let chunk_refs: Vec<(&str, Vec<(String, String)>)> = chunk
				.iter()
				.map(|(p, q)| (p.as_str(), q.clone()))
				.collect();
			let batch_res: Vec<ApiResponse<ChapterItems>> =
				run_wv_signed_batch(&wv, base_url, &chunk_refs)?;
			for page_res in batch_res {
				all.extend(
					page_res
						.result
						.items
						.into_iter()
						.map(ApiChapter::into_harvested),
				);
			}
		}
	}

	Ok(all)
}

fn cached_host_differs(a: &str, b: &str) -> bool {
	!helpers::host_of(a).eq_ignore_ascii_case(helpers::host_of(b))
}

pub fn refresh_mirror_from_hub(avoid_host: Option<&str>) -> Option<String> {
	let avoid = avoid_host.map(helpers::host_of).filter(|h| !h.is_empty());
	let mut candidates = Vec::new();
	if let Ok(req) = Request::get(settings::HUB_URL)
		&& let Ok(resp) = req.header("User-Agent", USER_AGENT).send()
		&& resp.status_code() < 400
		&& let Ok(html) = resp.get_string()
	{
		candidates = helpers::parse_hub_domains(&html);
	}
	for &fallback in settings::KNOWN_MIRRORS {
		if !candidates
			.iter()
			.any(|c| c.eq_ignore_ascii_case(fallback))
		{
			candidates.push(fallback.to_string());
		}
	}
	let picked = candidates
		.iter()
		.find(|c| {
			avoid
				.as_deref()
				.is_none_or(|a| !helpers::host_of(c).eq_ignore_ascii_case(a))
		})
		.cloned()
		.or_else(|| candidates.into_iter().next())?;
	settings::apply_active_mirror(&picked);
	Some(picked)
}

enum HttpInitOutcome {
	Ok(InitialData),
	DomainMoved,
	Unavailable,
}

fn try_http_initial_data_outcome(url: &str) -> HttpInitOutcome {
	let Ok(mut req) = Request::get(url) else {
		return HttpInitOutcome::Unavailable;
	};
	req = req
		.header("User-Agent", USER_AGENT)
		.header("Accept", "text/html,application/xhtml+xml");
	if let Some(token) = settings::waf_pass_for(url) {
		req = req.header("Cookie", &format!("waf_pass={token}"));
	}
	let Ok(resp) = req.send() else {
		return HttpInitOutcome::Unavailable;
	};
	capture_waf_pass(&resp, url);
	if resp.status_code() >= 400 {
		return HttpInitOutcome::Unavailable;
	}
	let Ok(html) = resp.get_string() else {
		return HttpInitOutcome::Unavailable;
	};
	if helpers::is_domain_move_html(&html) {
		return HttpInitOutcome::DomainMoved;
	}
	if helpers::is_waf_or_cf_html(&html) {
		return HttpInitOutcome::Unavailable;
	}
	let Some(json_str) = helpers::extract_initial_data_json(&html) else {
		return HttpInitOutcome::Unavailable;
	};
	let Ok(parsed) = serde_json::from_str::<InitialData>(json_str) else {
		return HttpInitOutcome::Unavailable;
	};
	settings::mark_verified(true);
	HttpInitOutcome::Ok(parsed)
}

fn try_http_initial_data(url: &str) -> Option<InitialData> {
	match try_http_initial_data_outcome(url) {
		HttpInitOutcome::Ok(parsed) => Some(parsed),
		HttpInitOutcome::DomainMoved | HttpInitOutcome::Unavailable => None,
	}
}

/// Fetches SSR `script#initial-data` via HTTP first, falling back to WebView if challenged.
pub fn fetch_initial_data(url: &str) -> Result<InitialData> {
	let mut target_url = url.to_string();
	match try_http_initial_data_outcome(&target_url) {
		HttpInitOutcome::Ok(parsed) => return Ok(parsed),
		HttpInitOutcome::DomainMoved => {
			if let Some(new_base) = refresh_mirror_from_hub(Some(helpers::host_of(&target_url))) {
				target_url = helpers::replace_origin(&target_url, &new_base);
				if let Some(parsed) = try_http_initial_data(&target_url) {
					return Ok(parsed);
				}
			}
		}
		HttpInitOutcome::Unavailable => {}
	}

	let wv = open_page(&target_url, true)?;
	let raw = wv
		.eval(READ_INITIAL_DATA_JS)
		.map_err(|_| error!("Failed to read initial-data from WebView"))?;
	if raw.trim().is_empty() {
		bail!("Comix page did not include initial-data");
	}
	serde_json::from_str::<InitialData>(&raw)
		.map_err(|e| error!("Failed to parse Comix initial-data: {e}"))
}

/// Resolves comma-separated author/artist/tag names via `/api/v1/tags/search`.
pub fn fetch_tag_ids(base_url: &str, term_type: &str, raw_csv: &str) -> Vec<String> {
	let base = base_url.trim_end_matches('/');
	let mut ids = Vec::new();
	for token in raw_csv.split(',') {
		let query = token.trim();
		if query.is_empty() {
			continue;
		}
		if query.chars().all(|c| c.is_ascii_digit()) {
			if !ids.iter().any(|x| x == query) {
				ids.push(query.to_string());
			}
			continue;
		}
		let url = format!(
			"{base}/api/v1/tags/search?type={term_type}&q={}&limit=20",
			encode_uri_component(query)
		);
		if let Ok(mut req) = Request::get(&url).map(|r| {
			r.header("User-Agent", USER_AGENT)
				.header("Accept", "application/json")
				.header("X-Requested-With", "XMLHttpRequest")
				.header("Referer", &format!("{base}/browse"))
		}) {
			if let Some(token) = settings::waf_pass_for(base) {
				req = req.header("Cookie", &format!("waf_pass={token}"));
			}
			if let Ok(resp) = req.send()
				&& resp.status_code() < 400
				&& let Ok(parsed) = resp.get_json_owned::<TagsSearchResponse>()
				&& let Some(items) = parsed.result
			{
				let picked = items
					.iter()
					.find(|item| item.label.eq_ignore_ascii_case(query))
					.or_else(|| items.first());
				if let Some(item) = picked {
					let id_str = item.id.to_string();
					if !ids.contains(&id_str) {
						ids.push(id_str);
					}
				}
			}
		}
	}
	ids
}

pub fn harvest_browse(url: &str) -> Result<BrowseHarvestResult> {
	let wv = open_page(url, false)?;
	run_script(&wv, url, HARVEST_BROWSE_JS, "Failed to start Comix browse script", 35)
}

pub fn harvest_title_page<F>(
	url: &str,
	needs_details: bool,
	needs_chapters: bool,
	on_details: F,
) -> Result<(Option<InitialData>, Option<ChaptersHarvestResult>)>
where
	F: FnOnce(&InitialData),
{
	let mut on_details = Some(on_details);
	let mut details: Option<InitialData> = None;

	if needs_details
		&& let Some(data) = try_http_initial_data(url)
	{
		if let Some(cb) = on_details.take() {
			cb(&data);
		}
		details = Some(data);
	}

	if !needs_chapters {
		if needs_details && details.is_none() {
			let data = fetch_initial_data(url)?;
			if let Some(cb) = on_details.take() {
				cb(&data);
			}
			return Ok((Some(data), None));
		}
		return Ok((details, None));
	}

	let wv = open_page(url, needs_details && details.is_none())?;

	if needs_details && details.is_none() {
		let raw = wv.eval(READ_INITIAL_DATA_JS).unwrap_or_default();
		let parsed = serde_json::from_str::<InitialData>(&raw).ok();
		if let Some(ref data) = parsed
			&& let Some(cb) = on_details.take()
		{
			cb(data);
		}
		details = parsed;
	}

	let chapters: ChaptersHarvestResult = run_script(
		&wv,
		url,
		HARVEST_CHAPTERS_JS,
		"Failed to start Comix chapter script",
		90,
	)?;
	Ok((details, Some(chapters)))
}

pub fn harvest_chapter_pages(url: &str) -> Result<PagesHarvestResult> {
	let wv = open_page(url, false)?;
	run_script(&wv, url, CHAPTER_PAGES_JS, "Failed to start Comix reader script", 90)
}
