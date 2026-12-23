use aes_gcm::{Aes256Gcm, Nonce, aead::Aead};
use aidoku::{
	Result,
	alloc::{format, string::String, vec::Vec},
	imports::{
		js::{JsContext, WebView},
		net::Request,
		std::{current_date, sleep},
	},
	prelude::*,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

const IV_SIZE: usize = 12;
const TAG_SIZE: usize = 16;

const READY_PROBE_JS: &str = "(() => JSON.stringify({ ready: document.readyState || 'loading', href: location.href || '', title: document.title || '' }))()";

const EXTRACT_KEYS_JS: &str = r#"(() => {
	window.__mfDone = false;
	window.__mfError = null;
	window.__mfResult = null;
	(async () => {
		const keys = {};
		const proto = (typeof SubtleCrypto !== 'undefined' && SubtleCrypto.prototype) ? SubtleCrypto.prototype : null;
		const target = proto || (crypto && crypto.subtle ? crypto.subtle : null);
		if (!target || typeof target.importKey !== 'function') {
			throw new Error('SubtleCrypto.importKey unavailable');
		}
		const origImportKey = target.importKey;
		target.importKey = function (format, key, algorithm) {
			try {
				const name = typeof algorithm === 'string' ? algorithm : (algorithm && algorithm.name);
				if (name && key) {
					const bytes = ArrayBuffer.isView(key)
						? new Uint8Array(key.buffer, key.byteOffset, key.byteLength)
						: new Uint8Array(key);
					keys[name] = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
				}
			} catch (_) {}
			return origImportKey.apply(this, arguments);
		};
		try {
			const site = await import(__POLYFILL_URL__);
			const sign = Object.values(site).find((v) => typeof v === 'function' && v.length === 2);
			if (!sign) throw new Error('MangaFire signer function not found');
			const out = await sign({ url: location.origin + '/api/v2/me' }, (config) => config.url);
			const vrf = new URL(out.url).searchParams.get('vrf');
			if (!vrf) throw new Error('MangaFire signer did not produce vrf');
			const prefix = vrf.split('.')[0];
			if (!prefix || !keys['HMAC'] || !keys['AES-GCM']) {
				throw new Error('Incomplete MangaFire keys captured');
			}
			window.__mfResult = { prefix, sign: keys['HMAC'], data: keys['AES-GCM'] };
		} finally {
			target.importKey = origImportKey;
		}
	})().catch((e) => {
		window.__mfError = String((e && e.message) || e);
	}).finally(() => {
		window.__mfDone = true;
	});
	return 'started';
})()"#;

const POLL_KEYS_JS: &str = "(() => JSON.stringify({ done: !!window.__mfDone, error: window.__mfError || null, result: window.__mfResult || null }))()";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteKeys {
	pub prefix: String,
	pub sign: [u8; 32],
	pub data: [u8; 32],
}

#[derive(Deserialize)]
struct ReadyProbe {
	ready: String,
	href: String,
	#[serde(default)]
	title: String,
}

#[derive(Deserialize)]
struct PollState {
	done: bool,
	error: Option<String>,
	result: Option<ExtractedKeys>,
}

#[derive(Deserialize)]
struct ExtractedKeys {
	prefix: String,
	sign: String,
	data: String,
}

fn hex_nibble(b: u8) -> Option<u8> {
	match b {
		b'0'..=b'9' => Some(b - b'0'),
		b'a'..=b'f' => Some(b - b'a' + 10),
		b'A'..=b'F' => Some(b - b'A' + 10),
		_ => None,
	}
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
	let bytes = hex.trim().as_bytes();
	if bytes.len() != 64 {
		return None;
	}
	let mut out = [0u8; 32];
	for (i, slot) in out.iter_mut().enumerate() {
		let hi = hex_nibble(bytes[i * 2])?;
		let lo = hex_nibble(bytes[i * 2 + 1])?;
		*slot = (hi << 4) | lo;
	}
	Some(out)
}

fn encode_hex(bytes: &[u8]) -> String {
	const HEX: &[u8; 16] = b"0123456789abcdef";
	let mut out = Vec::with_capacity(bytes.len() * 2);
	for &b in bytes {
		out.push(HEX[(b >> 4) as usize]);
		out.push(HEX[(b & 0x0f) as usize]);
	}
	String::from_utf8(out).unwrap_or_default()
}

impl SiteKeys {
	pub fn from_hex(prefix: &str, sign_hex: &str, data_hex: &str) -> Result<Self> {
		let prefix = prefix.trim();
		if prefix.is_empty() {
			bail!("Empty MangaFire VRF prefix");
		}
		let sign =
			decode_hex_32(sign_hex).ok_or_else(|| error!("Invalid MangaFire HMAC key hex"))?;
		let data =
			decode_hex_32(data_hex).ok_or_else(|| error!("Invalid MangaFire AES-GCM key hex"))?;
		Ok(Self {
			prefix: String::from(prefix),
			sign,
			data,
		})
	}

	pub fn serialize(&self) -> String {
		format!(
			"{}|{}|{}",
			self.prefix,
			encode_hex(&self.sign),
			encode_hex(&self.data)
		)
	}

	pub fn deserialize(raw: &str) -> Option<Self> {
		let mut parts = raw.trim().split('|');
		let prefix = parts.next()?;
		let sign_hex = parts.next()?;
		let data_hex = parts.next()?;
		if parts.next().is_some() {
			return None;
		}
		Self::from_hex(prefix, sign_hex, data_hex).ok()
	}
}

pub fn extract_polyfill_script_url(html: &str) -> Option<String> {
	let mut search_from = 0usize;
	while let Some(rel) = html[search_from..].find("/polyfill-") {
		let pos = search_from + rel;
		let before = &html[..pos];
		let after = &html[pos..];

		let quote_start = before.rfind(['"', '\'']);
		if let Some(q_idx) = quote_start {
			let quote = before.as_bytes()[q_idx] as char;
			let prefix = &before[q_idx + 1..];
			if (prefix.starts_with("https://") || prefix.starts_with("http://"))
				&& let Some(end_rel) = after.find(quote)
			{
				let suffix = &after[..end_rel];
				if suffix.ends_with(".js") {
					return Some(format!("{prefix}{suffix}"));
				}
			}
		}
		search_from = pos + 10;
	}
	None
}

fn to_base36(mut n: u64) -> String {
	if n == 0 {
		return String::from("0");
	}
	const CHARS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
	let mut buf = Vec::new();
	while n > 0 {
		buf.push(CHARS[(n % 36) as usize]);
		n /= 36;
	}
	buf.reverse();
	String::from_utf8(buf).unwrap_or_else(|_| String::from("0"))
}

pub fn sign_at_with_keys(target: &str, epoch_secs: i64, keys: &SiteKeys) -> String {
	let period = to_base36((epoch_secs.max(0) as u64) / 600);
	let msg = format!("{period}\n{target}");
	let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&keys.sign).expect("valid HMAC key");
	mac.update(msg.as_bytes());
	let digest = mac.finalize().into_bytes();
	let encoded = URL_SAFE_NO_PAD.encode(digest);
	format!("{}.{period}.{}", keys.prefix, &encoded[..16])
}

pub fn sign_with_keys(target: &str, keys: &SiteKeys) -> String {
	sign_at_with_keys(target, current_date(), keys)
}

pub fn decrypt_response_with_key(body: &[u8], data_key: &[u8; 32]) -> Result<Vec<u8>> {
	if body.len() <= IV_SIZE + TAG_SIZE {
		bail!("Encrypted MangaFire response too short");
	}
	let cipher = <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(data_key).expect("valid AES-256 key");
	let nonce = Nonce::from_slice(&body[..IV_SIZE]);
	let decrypted = cipher
		.decrypt(nonce, &body[IV_SIZE..])
		.map_err(|_| error!("Failed to decrypt MangaFire response"))?;
	miniz_oxide::inflate::decompress_to_vec(&decrypted)
		.map_err(|_| error!("Failed to inflate MangaFire response"))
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

pub fn fetch_site_keys(base_url: &str) -> Result<SiteKeys> {
	let origin = base_url.trim_end_matches('/');
	let home_html = Request::get(&format!("{origin}/"))?
		.header("Accept", "text/html,application/xhtml+xml")
		.send()?
		.get_string()?;
	let polyfill_url = extract_polyfill_script_url(&home_html)
		.ok_or_else(|| error!("MangaFire polyfill script URL not found"))?;

	let wv = WebView::new();
	wv.load(Request::get(&format!("{origin}/robots.txt"))?)?;

	const FAST_STEPS: i32 = 60;
	let timer = JsContext::new();
	let mut ready = false;
	for step in 0..(FAST_STEPS + 15) {
		if let Ok(raw) = wv.eval(READY_PROBE_JS)
			&& let Ok(probe) = serde_json::from_str::<ReadyProbe>(&raw)
		{
			if probe.title.contains("Just a moment") {
				pause_poll(&timer, step, FAST_STEPS);
				continue;
			}
			if probe.href.starts_with(origin) && probe.ready != "loading" {
				ready = true;
				break;
			}
		}
		pause_poll(&timer, step, FAST_STEPS);
	}
	if !ready {
		bail!("Timed out loading MangaFire WebView origin");
	}

	let polyfill_json = serde_json::to_string(&polyfill_url)
		.map_err(|e| error!("Failed to encode MangaFire script URL: {e}"))?;
	let script = EXTRACT_KEYS_JS.replace("__POLYFILL_URL__", &polyfill_json);
	wv.eval(&script)
		.map_err(|_| error!("Failed to start MangaFire key extractor"))?;

	for step in 0..(FAST_STEPS + 15) {
		if let Ok(raw) = wv.eval(POLL_KEYS_JS)
			&& let Ok(state) = serde_json::from_str::<PollState>(&raw)
		{
			if let Some(err) = state.error {
				bail!("MangaFire key extraction failed: {err}");
			}
			if state.done
				&& let Some(ext) = state.result
			{
				return SiteKeys::from_hex(&ext.prefix, &ext.sign, &ext.data);
			}
		}
		pause_poll(&timer, step, FAST_STEPS);
	}

	bail!("Timed out extracting MangaFire site keys")
}

#[cfg(test)]
mod tests {
	use super::*;

	const SAMPLE_SIGN_HEX: &str =
		"094a0f89c9824dc1c39867de5ad376c0173f4f48554d3bed808732de70132e96";
	const SAMPLE_DATA_HEX: &str =
		"b60ceae8b003f9d2e44e28cd96bc90b041c675b05a2062bbad46032ee2783ec7";

	fn sample_keys() -> SiteKeys {
		SiteKeys::from_hex("utl", SAMPLE_SIGN_HEX, SAMPLE_DATA_HEX).unwrap()
	}

	#[test]
	fn signs_v2_targets_deterministically() {
		let keys = sample_keys();
		assert_eq!(
			sign_at_with_keys("/api/v2/titles?page=1&limit=24", 1_797_120_000, &keys),
			"utl.1s740.OOVZrUipn3Cq3ZdU"
		);
		assert_eq!(
			sign_at_with_keys("/api/v2/titles/yqwpx", 1_797_120_600, &keys),
			"utl.1s741.OBrqVg5_MvmzKatW"
		);
	}

	#[test]
	fn serializes_and_deserializes_site_keys() {
		let keys = sample_keys();
		let encoded = keys.serialize();
		assert_eq!(SiteKeys::deserialize(&encoded), Some(keys));
		assert!(SiteKeys::deserialize("bad").is_none());
	}

	#[test]
	fn extracts_polyfill_script_url_from_home_html() {
		let html = r#"
			<script type="module" src="https://s.mfcdn.nl/build/mf24/assets/main-mxzhrgtnCCJ2UK7w.js"></script>
			<link rel="modulepreload" href="https://s.mfcdn.nl/build/mf24/assets/rolldown-runtime-mxzhrgtnDilRcmsr.js">
			<link rel="modulepreload" href="https://s.mfcdn.nl/build/mf24/assets/polyfill-mxzhrgtnCMbLIs6d.js">
		"#;
		assert_eq!(
			extract_polyfill_script_url(html).as_deref(),
			Some("https://s.mfcdn.nl/build/mf24/assets/polyfill-mxzhrgtnCMbLIs6d.js")
		);
	}

	#[test]
	fn decrypts_aes_gcm_and_raw_deflate_payload() {
		let keys = sample_keys();
		let plain = br#"{"data":[{"id":"yqwpx","title":"Overgeared"}],"meta":{"has_more":true}}"#;
		let compressed = miniz_oxide::deflate::compress_to_vec(plain, 6);
		let iv = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
		let cipher = <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&keys.data).unwrap();
		let ciphertext = cipher
			.encrypt(Nonce::from_slice(&iv), compressed.as_slice())
			.unwrap();

		let mut packet = Vec::with_capacity(iv.len() + ciphertext.len());
		packet.extend_from_slice(&iv);
		packet.extend_from_slice(&ciphertext);

		let decoded = decrypt_response_with_key(&packet, &keys.data).unwrap();
		assert_eq!(decoded, plain);
	}
}
