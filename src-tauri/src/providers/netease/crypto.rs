use std::fmt;

use aes::Aes128;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use cbc::{
    cipher::{block_padding::Pkcs7, BlockEncryptMut as _, KeyIvInit as _},
    Encryptor,
};
use md5::{Digest as _, Md5};
use rand::{rngs::OsRng, Rng as _};
use rsa::{hazmat::rsa_encrypt, pkcs8::DecodePublicKey as _, BigUint, RsaPublicKey};
use serde_json::Value;

const IV: &str = "0102030405060708";
const PRESET_KEY: &str = "0CoJUm6Qyw8W8jud";
const EAPI_KEY: &str = "e82ckenh8dichen8";
const PUBLIC_KEY: &str = concat!(
    "-----BEGIN PUBLIC KEY-----\n",
    "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDgtQn2JZ34ZC28NWYpAUd98iZ3\n",
    "7BUrX/aKzmFbt7clFSs6sXqHauqKWqdtLkF2KexO40H1YTX8z2lSgBBOAxLsvakl\n",
    "V8k4cBFK9snQXE9/DDaFt6Rr7iVZMldczhC0JNgTz+SHXT6CBHuX3e9SdB1Ua44o\n",
    "ncaTWz7OBGLbCiK45wIDAQAB\n",
    "-----END PUBLIC KEY-----"
);
const BASE62: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

pub(super) struct WeApiForm {
    pub params: String,
    pub enc_sec_key: String,
}

#[derive(Debug)]
pub(super) struct CryptoError(String);

impl fmt::Display for CryptoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CryptoError {}

pub(super) fn encrypt(payload: &Value) -> Result<WeApiForm, CryptoError> {
    let payload = serde_json::to_string(payload)
        .map_err(|error| CryptoError(format!("cannot serialize weapi payload: {error}")))?;
    let secret_key = random_secret_key();
    encrypt_with_secret(&payload, &secret_key)
}

fn encrypt_with_secret(payload: &str, secret_key: &str) -> Result<WeApiForm, CryptoError> {
    if secret_key.len() != 16 || !secret_key.is_ascii() {
        return Err(CryptoError(
            "weapi secret key must contain 16 ASCII bytes".to_string(),
        ));
    }

    let first = STANDARD.encode(aes_cbc_encrypt(payload.as_bytes(), PRESET_KEY.as_bytes()));
    let second = aes_cbc_encrypt(first.as_bytes(), secret_key.as_bytes());
    let params = STANDARD.encode(second);
    let enc_sec_key = rsa_encrypt_reversed(secret_key)?;
    Ok(WeApiForm {
        params,
        enc_sec_key,
    })
}

fn aes_cbc_encrypt(plaintext: &[u8], key: &[u8]) -> Vec<u8> {
    Encryptor::<Aes128>::new_from_slices(key, IV.as_bytes())
        .expect("weapi uses fixed AES-128-CBC key and IV lengths")
        .encrypt_padded_vec_mut::<Pkcs7>(plaintext)
}

pub(super) fn encrypt_eapi(uri: &str, payload: &Value) -> Result<String, CryptoError> {
    let payload = serde_json::to_string(payload)
        .map_err(|error| CryptoError(format!("cannot serialize eapi payload: {error}")))?;
    Ok(encrypt_eapi_text(uri, &payload))
}

fn encrypt_eapi_text(uri: &str, payload: &str) -> String {
    let digest = format!(
        "{:x}",
        Md5::digest(format!("nobody{uri}use{payload}md5forencrypt"))
    );
    let plaintext = format!("{uri}-36cd479b6b5-{payload}-36cd479b6b5-{digest}");
    use ecb::cipher::{BlockEncryptMut as _, KeyInit as _};

    let encrypted = ecb::Encryptor::<Aes128>::new_from_slice(EAPI_KEY.as_bytes())
        .expect("eapi uses a fixed AES-128 key")
        .encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
    to_upper_hex(&encrypted)
}

fn rsa_encrypt_reversed(secret_key: &str) -> Result<String, CryptoError> {
    use rsa::traits::PublicKeyParts as _;

    let public_key = RsaPublicKey::from_public_key_pem(PUBLIC_KEY)
        .map_err(|error| CryptoError(format!("cannot parse weapi public key: {error}")))?;
    let reversed = secret_key.bytes().rev().collect::<Vec<_>>();
    let message = BigUint::from_bytes_be(&reversed);
    let encrypted = rsa_encrypt(&public_key, &message)
        .map_err(|error| CryptoError(format!("weapi RSA encryption failed: {error}")))?
        .to_bytes_be();
    let key_bytes = public_key.size();
    if encrypted.len() > key_bytes {
        return Err(CryptoError(
            "weapi RSA output exceeds the public-key size".to_string(),
        ));
    }

    let mut padded = vec![0_u8; key_bytes - encrypted.len()];
    padded.extend_from_slice(&encrypted);
    Ok(to_lower_hex(&padded))
}

fn random_secret_key() -> String {
    let mut rng = OsRng;
    (0..16)
        .map(|_| char::from(BASE62[rng.gen_range(0..BASE62.len())]))
        .collect()
}

fn to_lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("writing to a String cannot fail");
    }
    output
}

fn to_upper_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02X}").expect("writing to a String cannot fail");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_openssl_known_answer() {
        let payload = r#"{"phone":"13000000000","captcha":"0000","csrf_token":"","e_r":false}"#;
        let form = encrypt_with_secret(payload, "0123456789abcdef").expect("encrypt vector");

        assert_eq!(
            form.params,
            "8Tv+MwmuUV2AW3jyBtLqcavxF+C/m71yEAeA73Pd+xYA0ptyq98NemreAPecoA3bVdW0moiReY3kY8pOn16waJy4LPH/7zy2gbhgtOfVqcOgmCctVF8oy9x2UzwN5dP1BrCuw9Kw4FzZ7g3NosJUFg=="
        );
        assert_eq!(
            form.enc_sec_key,
            "35701388baf89fed412e11269b9c76625d095ecaf17f03fa018abe19ea2d38b949debf242ee39a71ca1f6cda71b1b86a45aa909ee27f7e78e267d34e732f0de948206c3340a788d0003372183e2f753c1f78b66ac23d134ac1fc9b993156520ea826b8aa89a962d4491b4b8d7e08738e1da9b07aa39bf4a7ef0b1c210728cd52"
        );
    }

    #[test]
    fn generates_protocol_shaped_keys_and_forms() {
        let secret_key = random_secret_key();
        assert_eq!(secret_key.len(), 16);
        assert!(secret_key.bytes().all(|byte| BASE62.contains(&byte)));

        let form = encrypt(&serde_json::json!({"test": true})).expect("encrypt random form");
        assert!(!form.params.is_empty());
        assert_eq!(form.enc_sec_key.len(), 256);
        assert!(form
            .enc_sec_key
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn rejects_invalid_deterministic_keys() {
        assert!(encrypt_with_secret("{}", "too-short").is_err());
        assert!(encrypt_with_secret("{}", "0123456789abcde\u{4e2d}").is_err());
    }

    #[test]
    fn matches_node_eapi_known_answer() {
        let params = encrypt_eapi_text(
            "/api/login/qrcode/client/login",
            r#"{"key":"test-key","type":3,"e_r":false}"#,
        );

        assert_eq!(
            params,
            "1CA81A97B7BAEB099F29A9B99A25CD6EEB07A96476EBB336CC9DE7F57581855B8F776DF5B44425C82267FA8FD6FCF4D50B48CBD3209B2893ADDFC612FD9424438FCA0F7B9892043CC13089E5238052401C4B034EBDDCEDD36E2869313D81C1E9B0445718BAE99732C992268BDB504352987F4D605D8D633F77D7D3EA1F980991"
        );
    }
}
