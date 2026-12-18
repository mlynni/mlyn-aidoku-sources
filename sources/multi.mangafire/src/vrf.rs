use aes_gcm::{Aes256Gcm, Nonce, aead::Aead};
use aidoku::{
	Result,
	alloc::{format, string::String, vec::Vec},
	imports::std::current_date,
	prelude::*,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;

const SIGN_KEY: [u8; 32] = [
	0x09, 0x4a, 0x0f, 0x89, 0xc9, 0x82, 0x4d, 0xc1, 0xc3, 0x98, 0x67, 0xde, 0x5a, 0xd3, 0x76, 0xc0,
	0x17, 0x3f, 0x4f, 0x48, 0x55, 0x4d, 0x3b, 0xed, 0x80, 0x87, 0x32, 0xde, 0x70, 0x13, 0x2e, 0x96,
];

const DATA_KEY: [u8; 32] = [
	0xb6, 0x0c, 0xea, 0xe8, 0xb0, 0x03, 0xf9, 0xd2, 0xe4, 0x4e, 0x28, 0xcd, 0x96, 0xbc, 0x90, 0xb0,
	0x41, 0xc6, 0x75, 0xb0, 0x5a, 0x20, 0x62, 0xbb, 0xad, 0x46, 0x03, 0x2e, 0xe2, 0x78, 0x3e, 0xc7,
];

const IV_SIZE: usize = 12;
const TAG_SIZE: usize = 16;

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

pub fn sign_at(target: &str, epoch_secs: i64) -> String {
	let period = to_base36((epoch_secs.max(0) as u64) / 600);
	let msg = format!("{period}\n{target}");
	let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&SIGN_KEY).expect("valid HMAC key");
	mac.update(msg.as_bytes());
	let digest = mac.finalize().into_bytes();
	let encoded = URL_SAFE_NO_PAD.encode(digest);
	format!("utl.{period}.{}", &encoded[..16])
}

pub fn sign(target: &str) -> String {
	sign_at(target, current_date())
}

pub fn decrypt_response(body: &[u8]) -> Result<Vec<u8>> {
	if body.len() <= IV_SIZE + TAG_SIZE {
		bail!("Encrypted MangaFire response too short");
	}
	let cipher = <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&DATA_KEY).expect("valid AES-256 key");
	let nonce = Nonce::from_slice(&body[..IV_SIZE]);
	let decrypted = cipher
		.decrypt(nonce, &body[IV_SIZE..])
		.map_err(|_| error!("Failed to decrypt MangaFire response"))?;
	miniz_oxide::inflate::decompress_to_vec(&decrypted)
		.map_err(|_| error!("Failed to inflate MangaFire response"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn signs_v2_targets_deterministically() {
		assert_eq!(
			sign_at("/api/v2/titles?page=1&limit=24", 1_797_120_000),
			"utl.1s740.OOVZrUipn3Cq3ZdU"
		);
		assert_eq!(
			sign_at("/api/v2/titles/yqwpx", 1_797_120_600),
			"utl.1s741.OBrqVg5_MvmzKatW"
		);
	}

	#[test]
	fn decrypts_aes_gcm_and_raw_deflate_payload() {
		let plain = br#"{"data":[{"id":"yqwpx","title":"Overgeared"}],"meta":{"has_more":true}}"#;
		let compressed = miniz_oxide::deflate::compress_to_vec(plain, 6);
		let iv = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
		let cipher = <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&DATA_KEY).unwrap();
		let ciphertext = cipher
			.encrypt(Nonce::from_slice(&iv), compressed.as_slice())
			.unwrap();

		let mut packet = Vec::with_capacity(iv.len() + ciphertext.len());
		packet.extend_from_slice(&iv);
		packet.extend_from_slice(&ciphertext);

		let decoded = decrypt_response(&packet).unwrap();
		assert_eq!(decoded, plain);
	}
}
