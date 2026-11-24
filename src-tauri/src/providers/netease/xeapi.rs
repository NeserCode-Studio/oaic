use std::fmt;
use std::io::Read as _;

use aes_gcm::{
    aead::{Aead as _, KeyInit as _},
    Aes128Gcm,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use ecb::cipher::{block_padding::Pkcs7, BlockDecryptMut as _, BlockEncryptMut as _};
use flate2::read::GzDecoder;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore as _};
use serde_json::Value;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

const STATIC_KEY: [u8; 32] = [
    0xab, 0x1d, 0x5a, 0x43, 0x0f, 0x6b, 0xb0, 0x4a, 0x3f, 0x01, 0xe8, 0x1d, 0xdd, 0x72, 0xbd, 0x91,
    0x6d, 0x5c, 0xe5, 0x91, 0x24, 0x8a, 0xc1, 0x28, 0x71, 0x48, 0x06, 0xd7, 0xf8, 0xfb, 0x1b, 0x84,
];
const SIGN_KEY: &[u8] =
    b"mUHCwVNWJbunMqAHf5MImuirT6plvs6VSFW62MGHstFQxhBGdEoIhLItH3djc4+FB/OKty3+lL2rGeoFBpVe5g==";
const RESPONSE_KEY: &[u8; 16] = b"e82ckenh8dichen8";

type HmacSha256 = Hmac<Sha256>;

pub(super) struct PublicKeyState {
    public_key: [u8; 32],
    version: String,
    sk: String,
}

impl fmt::Debug for PublicKeyState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PublicKeyState")
            .field("public_key", &"<redacted>")
            .field("version", &self.version)
            .field("sk", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Form {
    pub c: String,
    pub s: String,
    pub r: String,
}

#[derive(Debug)]
pub(super) struct XeApiError(String);

impl fmt::Display for XeApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for XeApiError {}

pub(super) fn sign(timestamp: &str, nonce: &str) -> String {
    STANDARD.encode(signature_mac(timestamp, nonce).finalize().into_bytes())
}

pub(super) fn verify_signature(timestamp: &str, nonce: &str, signature: &str) -> bool {
    let Ok(signature) = STANDARD.decode(signature) else {
        return false;
    };
    signature_mac(timestamp, nonce)
        .verify_slice(&signature)
        .is_ok()
}

fn signature_mac(timestamp: &str, nonce: &str) -> HmacSha256 {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(SIGN_KEY).expect("HMAC accepts keys of any length");
    mac.update(timestamp.as_bytes());
    mac.update(nonce.as_bytes());
    mac
}

pub(super) fn decrypt_public_key(encrypted_data: &str) -> Result<PublicKeyState, XeApiError> {
    let encrypted = STANDARD
        .decode(encrypted_data)
        .map_err(|error| XeApiError(format!("invalid XEAPI key-state Base64: {error}")))?;
    let decrypted = aes_ecb_decrypt(&STATIC_KEY, &encrypted)?;
    let state: Value = serde_json::from_slice(&decrypted)
        .map_err(|error| XeApiError(format!("invalid XEAPI key-state JSON: {error}")))?;
    let public_key = state["publicKey"]
        .as_str()
        .and_then(|value| STANDARD.decode(value).ok())
        .and_then(|value| <[u8; 32]>::try_from(value).ok())
        .ok_or_else(|| XeApiError("XEAPI key state has no valid publicKey".to_string()))?;
    let version = match &state["version"] {
        Value::String(version) => version.clone(),
        Value::Number(version) => version.to_string(),
        _ => return Err(XeApiError("XEAPI key state has no version".to_string())),
    };
    let sk = state["sk"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| XeApiError("XEAPI key state has no sk".to_string()))?
        .to_string();
    Ok(PublicKeyState {
        public_key,
        version,
        sk,
    })
}

pub(super) fn encrypt(
    uri: &str,
    data: &Value,
    key_state: &PublicKeyState,
    session: Option<(&str, &str)>,
) -> Result<Form, XeApiError> {
    let mut dynamic_key = [0_u8; 16];
    let mut mask = [0_u8; 16];
    let mut nonce = [0_u8; 12];
    OsRng.fill_bytes(&mut dynamic_key);
    OsRng.fill_bytes(&mut mask);
    OsRng.fill_bytes(&mut nonce);
    let ephemeral = StaticSecret::random_from_rng(OsRng);
    encrypt_deterministic(
        uri,
        data,
        key_state,
        session,
        &dynamic_key,
        &mask,
        ephemeral,
        &nonce,
    )
}

#[allow(clippy::too_many_arguments)]
fn encrypt_deterministic(
    uri: &str,
    data: &Value,
    key_state: &PublicKeyState,
    session: Option<(&str, &str)>,
    random_dynamic_key: &[u8; 16],
    mask: &[u8; 16],
    ephemeral: StaticSecret,
    nonce: &[u8; 12],
) -> Result<Form, XeApiError> {
    let dynamic_key = match session {
        Some((_, key)) => key.as_bytes().to_vec(),
        None => random_dynamic_key.to_vec(),
    };
    if !matches!(dynamic_key.len(), 16 | 24 | 32) {
        return Err(XeApiError(
            "XEAPI session key must contain 16, 24, or 32 bytes".to_string(),
        ));
    }
    let plaintext = build_plaintext(uri, data)?;
    let inner = aes_ecb_encrypt(&STATIC_KEY, plaintext.as_bytes())?;
    let c = aes_ecb_encrypt(&dynamic_key, &mid_transform(&inner, mask))?;
    let s = encrypt_s(&dynamic_key, key_state, ephemeral, nonce)?;
    let session_id = session.map_or("", |(id, _)| id);
    let r = aes_ecb_encrypt(
        &STATIC_KEY,
        format!("{}|{session_id}", key_state.version).as_bytes(),
    )?;
    Ok(Form {
        c: URL_SAFE_NO_PAD.encode(c),
        s: STANDARD.encode(s),
        r: STANDARD.encode(r),
    })
}

fn build_plaintext(uri: &str, data: &Value) -> Result<String, XeApiError> {
    let object = data
        .as_object()
        .ok_or_else(|| XeApiError("XEAPI payload must be a JSON object".to_string()))?;
    let mut fields = Vec::with_capacity(object.len());
    for (name, value) in object {
        if name == "e_r" {
            continue;
        }
        let value = match value {
            Value::String(value) => value.clone(),
            Value::Number(_) | Value::Bool(_) | Value::Null => value.to_string(),
            Value::Array(_) | Value::Object(_) => {
                return Err(XeApiError(format!(
                    "XEAPI form field {name} must be a scalar"
                )))
            }
        };
        fields.push((name, value));
    }
    let content = serde_urlencoded::to_string(fields)
        .map_err(|error| XeApiError(format!("cannot encode XEAPI form: {error}")))?;
    let query = uri.split_once('?').map_or("", |(_, query)| query);
    let query_string = if query.is_empty() {
        "e_r=true".to_string()
    } else {
        format!("{query}&e_r=true")
    };
    let mut envelope = serde_json::Map::new();
    if !content.is_empty() {
        envelope.insert("content".to_string(), Value::String(content));
    }
    envelope.insert("queryString".to_string(), Value::String(query_string));
    serde_json::to_string(&envelope)
        .map_err(|error| XeApiError(format!("cannot serialize XEAPI envelope: {error}")))
}

fn mid_transform(ciphertext: &[u8], mask: &[u8; 16]) -> Vec<u8> {
    let xored = ciphertext
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ mask[index & 15])
        .collect::<Vec<_>>();
    let rotation = if xored.is_empty() {
        0
    } else {
        usize::from(mask[0] & 15) % xored.len()
    };
    let mut output = Vec::with_capacity(16 + xored.len());
    output.extend_from_slice(mask);
    output.extend_from_slice(&xored[rotation..]);
    output.extend_from_slice(&xored[..rotation]);
    output
}

fn encrypt_s(
    dynamic_key: &[u8],
    key_state: &PublicKeyState,
    ephemeral: StaticSecret,
    nonce: &[u8; 12],
) -> Result<Vec<u8>, XeApiError> {
    let ephemeral_public = PublicKey::from(&ephemeral);
    let shared = ephemeral.diffie_hellman(&PublicKey::from(key_state.public_key));
    let aes_key = derive_aes_key(shared.as_bytes(), ephemeral_public.as_bytes());
    let plaintext = format!("{}|android|{}", STANDARD.encode(dynamic_key), key_state.sk);
    let sealed = Aes128Gcm::new_from_slice(&aes_key)
        .expect("XEAPI derived AES key is 16 bytes")
        .encrypt(nonce.into(), plaintext.as_bytes())
        .map_err(|_| XeApiError("XEAPI AES-GCM encryption failed".to_string()))?;
    let mut output = Vec::with_capacity(32 + 12 + sealed.len());
    output.extend_from_slice(ephemeral_public.as_bytes());
    output.extend_from_slice(nonce);
    output.extend_from_slice(&sealed);
    Ok(output)
}

fn derive_aes_key(shared_secret: &[u8], ephemeral_public: &[u8]) -> [u8; 16] {
    let mut extract =
        <HmacSha256 as Mac>::new_from_slice(&[0_u8; 32]).expect("HMAC accepts keys of any length");
    extract.update(shared_secret);
    let prk = extract.finalize().into_bytes();
    let mut expand =
        <HmacSha256 as Mac>::new_from_slice(&prk).expect("HMAC accepts keys of any length");
    expand.update(ephemeral_public);
    expand.update(&[1]);
    let output = expand.finalize().into_bytes();
    let mut key = [0_u8; 16];
    key.copy_from_slice(&output[..16]);
    key
}

pub(super) fn decrypt_response(encrypted: &[u8]) -> Result<Value, XeApiError> {
    let decrypted = aes_ecb_decrypt(RESPONSE_KEY, encrypted)?;
    let plaintext = if decrypted.starts_with(&[0x1f, 0x8b]) {
        let mut plaintext = Vec::new();
        GzDecoder::new(decrypted.as_slice())
            .read_to_end(&mut plaintext)
            .map_err(|error| XeApiError(format!("invalid XEAPI gzip response: {error}")))?;
        plaintext
    } else {
        decrypted
    };
    serde_json::from_slice(&plaintext)
        .map_err(|error| XeApiError(format!("invalid XEAPI response JSON: {error}")))
}

fn aes_ecb_encrypt(key: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, XeApiError> {
    match key.len() {
        16 => ecb::Encryptor::<aes::Aes128>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-128 key".to_string()))
            .map(|cipher| cipher.encrypt_padded_vec_mut::<Pkcs7>(plaintext)),
        24 => ecb::Encryptor::<aes::Aes192>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-192 key".to_string()))
            .map(|cipher| cipher.encrypt_padded_vec_mut::<Pkcs7>(plaintext)),
        32 => ecb::Encryptor::<aes::Aes256>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-256 key".to_string()))
            .map(|cipher| cipher.encrypt_padded_vec_mut::<Pkcs7>(plaintext)),
        length => Err(XeApiError(format!("invalid AES-ECB key length: {length}"))),
    }
}

fn aes_ecb_decrypt(key: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, XeApiError> {
    let error = || XeApiError("invalid XEAPI ciphertext or PKCS7 padding".to_string());
    match key.len() {
        16 => ecb::Decryptor::<aes::Aes128>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-128 key".to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|_| error()),
        24 => ecb::Decryptor::<aes::Aes192>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-192 key".to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|_| error()),
        32 => ecb::Decryptor::<aes::Aes256>::new_from_slice(key)
            .map_err(|_| XeApiError("invalid AES-256 key".to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|_| error()),
        length => Err(XeApiError(format!("invalid AES-ECB key length: {length}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_state() -> PublicKeyState {
        decrypt_public_key("Lm75gHI5RIC3FX6HXBLOWr+2mYGeCrKckXAvqkiiSrQ+bsXAIBXSMrE1Gupz/+0EHBNDiut+6Gk1aHnDgAB/pa/yuRNHDRsC1EbA+H7reOArQdTFtwPY8IU/Cw4GkNlI")
            .expect("decrypt fixed key state")
    }

    #[test]
    fn signature_matches_node_known_answer() {
        let signature = sign("1700000000000", "1234567890123456");
        assert_eq!(signature, "AfwKXk83sQ/wAKzoswSsn7/DgRvQ6zfI4O5eOSKnkIA=");
        assert!(verify_signature(
            "1700000000000",
            "1234567890123456",
            &signature
        ));
        assert!(!verify_signature(
            "1700000000001",
            "1234567890123456",
            &signature
        ));
        assert!(!verify_signature(
            "1700000000000",
            "1234567890123456",
            "not-base64"
        ));
    }

    #[test]
    fn plaintext_preserves_upstream_form_envelope() {
        assert_eq!(
            build_plaintext(
                "/api/register/anonimous",
                &serde_json::json!({"username": "dGVzdA==", "e_r": false})
            )
            .expect("build registration plaintext"),
            r#"{"content":"username=dGVzdA%3D%3D","queryString":"e_r=true"}"#
        );
        assert_eq!(
            build_plaintext(
                "/api/song/enhance/player/url/v1?trace=synthetic",
                &serde_json::json!({
                    "ids": "[347230]",
                    "level": "lossless",
                    "encodeType": "flac"
                })
            )
            .expect("build media plaintext"),
            r#"{"content":"encodeType=flac&ids=%5B347230%5D&level=lossless","queryString":"trace=synthetic&e_r=true"}"#
        );
    }

    #[test]
    fn complete_form_matches_node_x25519_aes_gcm_vector() {
        let form = encrypt_deterministic(
            "/api/register/anonimous",
            &serde_json::json!({"username": "dGVzdA=="}),
            &key_state(),
            None,
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            &[
                16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
            ],
            StaticSecret::from([
                32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52,
                53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
            ]),
            &[96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107],
        )
        .expect("encrypt deterministic form");
        assert_eq!(form.c, "B_7vdOHVA26QDu4RjpSSk5FyXmHiS5VrlXntv-fyoXd6pmN84GSbS14RDCkZdB-MQ-2tInxJFOXJk0hbtj5zQOKvbK5MsL427Pt7wxgfIOOVT2Ty5Ohunu6C0gIWaEiZ");
        assert_eq!(form.s, "NYBy1jZYgNGu6jKa35EhODhR7SGijjt16WXQ0s0WYlRgYWJjZGVmZ2hpamtfEo/rKkY92mEEiOmPjm7ZngKvVxdVGbPqjPGXgy74Z5c0NBE6Lordw10PFOsZxyy4MvnfnFph6A==");
        assert_eq!(form.r, "e/V4Ujz2MSzee8dJ2jEe9w==");
    }

    #[test]
    fn key_state_and_response_vectors_decode_independently() {
        let state = key_state();
        assert_eq!(state.version, "7");
        assert_eq!(state.sk, "test-sk");
        assert!(!format!("{state:?}").contains("test-sk"));

        let response = decode_hex("1d34b94d81ac6dd446631f054ec783aa20a66e96b4b45fd2d1194ee542b79d836aa3b102fbe7296ab0db9ea5c46ad12b");
        assert_eq!(
            decrypt_response(&response).expect("decrypt plain response"),
            serde_json::json!({"code": 200, "token": "synthetic"})
        );
        let gzip = decode_hex("52da83621fa2e4b846413e043a2baf559f30aaa872d7feb0578a002c1012b829867f05a2b965db58788b563da18aa1d6");
        assert_eq!(
            decrypt_response(&gzip).expect("decrypt gzip response"),
            serde_json::json!({"code": 200, "gzip": true})
        );
    }

    #[test]
    fn malformed_protocol_inputs_are_rejected() {
        assert!(decrypt_public_key("not-base64").is_err());
        assert!(decrypt_response(&[0_u8; 16]).is_err());
        assert!(build_plaintext("/api/test", &serde_json::json!({"nested": []})).is_err());
        let result = encrypt_deterministic(
            "/api/test",
            &serde_json::json!({}),
            &key_state(),
            Some(("session", "short")),
            &[0_u8; 16],
            &[0_u8; 16],
            StaticSecret::from([0_u8; 32]),
            &[0_u8; 12],
        );
        assert!(result.is_err());
    }

    fn decode_hex(value: &str) -> Vec<u8> {
        value
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                let text = std::str::from_utf8(pair).expect("ASCII hex");
                u8::from_str_radix(text, 16).expect("valid fixed-vector hex")
            })
            .collect()
    }
}
