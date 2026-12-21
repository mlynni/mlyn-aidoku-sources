use crate::BASE_URL;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use aidoku::{
	Result,
	alloc::{String, Vec},
	imports::{
		defaults::{DefaultValue, defaults_get_json, defaults_set},
		js::WebView,
		net::Request,
		std::sleep,
	},
	prelude::*,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

const KEYS_KEY: &str = "keys";

const KEYS_SCRIPT: &str = r#"<head><script type="module">switch (e.data) { case 'site': return eval("site"); }
const keys = {};
const importKey = SubtleCrypto.prototype.importKey;
SubtleCrypto.prototype.importKey = function (format, key, algorithm) {
	keys[algorithm.name ?? algorithm] = Array.from(new Uint8Array(key));
	return importKey.apply(this, arguments);
};
try {
	const site = await import(document.querySelector('[href*="/polyfill-"]').href);
	const sign = Object.values(site).find((value) => typeof value === 'function' && value.length === 2);
	const { url } = await sign({ url: location.origin + '/api/v2/me' }, (config) => config.url);
	const prefix = new URL(url).searchParams.get('vrf').split('.')[0];
	window.__aidokuKeys = JSON.stringify({ prefix, sign_key: keys['HMAC'], data_key: keys['AES-GCM'] });
} catch (error) {
	window.__aidokuKeys = 'error: ' + error;
}
</script>"#;

#[derive(Deserialize)]
pub struct Keys {
	prefix: String,
	sign_key: Vec<u8>,
	data_key: [u8; 32],
}

impl Keys {
	pub fn get() -> Result<Self> {
		defaults_get_json(KEYS_KEY).or_else(|_| Self::refresh())
	}

	pub fn refresh() -> Result<Self> {
		let home = Request::get(BASE_URL)?.string()?;
		let view = WebView::new();
		view.load_html_blocking(&home.replacen("<head>", KEYS_SCRIPT, 1), Some(BASE_URL))?;
		for _ in 0..20 {
			let json = view.eval("window.__aidokuKeys ?? 'pending'")?;
			if let Some(error) = json.strip_prefix("error: ") {
				bail!("Failed to read the site's keys: {error}");
			}
			if json != "pending" {
				let keys = serde_json::from_str(&json)?;
				defaults_set(KEYS_KEY, DefaultValue::String(json));
				return Ok(keys);
			}
			sleep(1);
		}
		bail!("Timed out reading the site's keys")
	}

	pub fn sign(&self, target: &str, now: i64) -> String {
		let mut period = Vec::new();
		let mut window = now / 600;
		loop {
			period.push(char::from_digit((window % 36) as u32, 36).unwrap_or('0'));
			window /= 36;
			if window == 0 {
				break;
			}
		}
		let period: String = period.into_iter().rev().collect();
		let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.sign_key)
			.expect("hmac accepts any key length");
		mac.update(format!("{period}\n{target}").as_bytes());
		format!(
			"{}.{period}.{}",
			self.prefix,
			URL_SAFE_NO_PAD.encode(&mac.finalize().into_bytes()[..12])
		)
	}

	pub fn decrypt(&self, data: &[u8]) -> Result<Vec<u8>> {
		if data.len() < 12 {
			bail!("Invalid encrypted response");
		}
		let (iv, ciphertext) = data.split_at(12);
		let compressed = Aes256Gcm::new(&self.data_key.into())
			.decrypt(Nonce::from_slice(iv), ciphertext)
			.map_err(|_| error!("Failed to decrypt the response"))?;
		miniz_oxide::inflate::decompress_to_vec(&compressed)
			.map_err(|_| error!("Failed to inflate the response"))
	}
}
