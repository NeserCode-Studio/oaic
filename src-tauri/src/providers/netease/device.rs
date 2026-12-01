use std::{
    fmt, io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use md5::{Digest as _, Md5};
use rand::{rngs::OsRng, Rng as _};
use serde_json::Value;

use crate::security::session::{AccountSession, AccountSessionStore};

use super::{
    crypto, parse_response, response_headers, xeapi, ApiResponse, SmsLoginError, BASE_URL,
    WEAPI_USER_AGENT,
};

pub const DEVICE_PROVIDER: &str = "netease-device";
const REGISTRATION_RETRY_COOLDOWN: Duration = Duration::from_secs(15 * 60);
const ID_XOR_KEY: &[u8] = b"3go8&$8*3*3h0k(2)2";
const XEAPI_API_URL: &str = "https://interface.music.163.com";
const XEAPI_URL: &str = "https://interface3.music.163.com";
const XEAPI_USER_AGENT: &str = "NeteaseMusic/9.5.61.260802021928(9005061);Dalvik/2.1.0 (Linux; U; Android 12; HBN-AL00 Build/cd737a2.0)";

#[derive(Clone)]
pub struct DeviceIdentity {
    device_id: String,
    nuid: String,
    wnmcid: String,
    created_at_ms: u64,
    nmtid: String,
    music_a: Option<String>,
    registration_failed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Registered,
    RetryAllowed,
    Cooldown { retry_after_ms: u64 },
}

impl DeviceIdentity {
    pub fn generate(created_at_ms: u64) -> Self {
        let mut rng = OsRng;
        Self {
            device_id: random_hex(&mut rng, 52, true),
            nuid: random_hex(&mut rng, 64, false),
            wnmcid: (0..6)
                .map(|_| char::from(b'a' + rng.gen_range(0..26)))
                .collect(),
            created_at_ms: created_at_ms.max(1),
            nmtid: format!("00O{}", random_hex(&mut rng, 38, false)),
            music_a: None,
            registration_failed_at_ms: None,
        }
    }

    pub fn is_registered(&self) -> bool {
        self.music_a.is_some()
    }

    pub fn registration_status(&self, now_ms: u64) -> RegistrationStatus {
        if self.is_registered() {
            return RegistrationStatus::Registered;
        }
        let retry_at_ms = self.registration_failed_at_ms.and_then(|failed_at| {
            failed_at.checked_add(REGISTRATION_RETRY_COOLDOWN.as_millis() as u64)
        });
        match retry_at_ms {
            Some(retry_at_ms) if now_ms < retry_at_ms => RegistrationStatus::Cooldown {
                retry_after_ms: retry_at_ms,
            },
            _ => RegistrationStatus::RetryAllowed,
        }
    }

    pub fn cookie_header(&self) -> String {
        let mut fields = vec![
            "__remember_me=true".to_string(),
            "ntes_kaola_ad=1".to_string(),
            format!("_ntes_nuid={}", self.nuid),
            format!("_ntes_nnid={},{}", self.nuid, self.created_at_ms),
            format!("WNMCID={}.{}.01.0", self.wnmcid, self.created_at_ms),
            "WEVNSM=1.0.0".to_string(),
            "osver=Microsoft-Windows-10-Professional-build-19045-64bit".to_string(),
            format!("deviceId={}", self.device_id),
            "os=pc".to_string(),
            "channel=netease".to_string(),
            "appver=3.1.17.204416".to_string(),
            format!("NMTID={}", self.nmtid),
        ];
        if let Some(music_a) = &self.music_a {
            fields.push(format!("MUSIC_A={music_a}"));
        }
        fields.join("; ")
    }

    pub fn chain_id(&self, timestamp_ms: u64) -> String {
        format!("v1_{}_web_login_{timestamp_ms}", self.device_id)
    }

    pub fn eapi_header(&self, timestamp_ms: u64, request_suffix: u16) -> Value {
        let mut header = serde_json::json!({
            "osver": "Microsoft-Windows-10-Professional-build-19045-64bit",
            "deviceId": self.device_id,
            "os": "pc",
            "appver": "3.1.17.204416",
            "versioncode": "140",
            "mobilename": "",
            "buildver": (timestamp_ms / 1000).to_string(),
            "resolution": "1920x1080",
            "__csrf": "",
            "channel": "netease",
            "requestId": format!("{timestamp_ms}_{request_suffix:04}"),
        });
        if let Some(music_a) = &self.music_a {
            header["MUSIC_A"] = Value::String(music_a.clone());
        }
        header
    }

    pub(super) fn account_cookie_header(&self) -> String {
        self.cookie_header()
            .split("; ")
            .filter(|field| !field.starts_with("MUSIC_A="))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn registration_username(&self) -> String {
        let xored = self
            .device_id
            .bytes()
            .enumerate()
            .map(|(index, byte)| byte ^ ID_XOR_KEY[index % ID_XOR_KEY.len()])
            .collect::<Vec<_>>();
        let encoded_id = STANDARD.encode(Md5::digest(&xored));
        STANDARD.encode(format!("{} {encoded_id}", self.device_id))
    }

    fn xeapi_cookie_header(&self, build_version: &str) -> String {
        let mut fields = vec![
            "__remember_me=true".to_string(),
            "ntes_kaola_ad=1".to_string(),
            format!("_ntes_nuid={}", self.nuid),
            format!("_ntes_nnid={},{}", self.nuid, self.created_at_ms),
            format!("WNMCID={}.{}.01.0", self.wnmcid, self.created_at_ms),
            "WEVNSM=1.0.0".to_string(),
            "osver=16".to_string(),
            format!("deviceId={}", self.device_id),
            "os=android".to_string(),
            "channel=netease".to_string(),
            "appver=9.1.65".to_string(),
            format!("buildver={build_version}"),
            format!("sDeviceId={}", self.device_id),
            format!("NMTID={}", self.nmtid),
        ];
        if let Some(music_a) = &self.music_a {
            fields.push(format!("MUSIC_A={music_a}"));
        }
        fields.join("; ")
    }

    fn from_session(session: &AccountSession) -> io::Result<Self> {
        let required = |name: &str| {
            session
                .field(name)
                .map(str::to_string)
                .ok_or_else(|| invalid_data(format!("missing Netease device field: {name}")))
        };
        let identity = Self {
            device_id: required("device_id")?,
            nuid: required("nuid")?,
            wnmcid: required("wnmcid")?,
            created_at_ms: required("created_at_ms")?
                .parse()
                .map_err(|_| invalid_data("Netease device timestamp is invalid"))?,
            nmtid: required("nmtid")?,
            music_a: session.field("music_a").map(str::to_string),
            registration_failed_at_ms: session
                .field("registration_failed_at_ms")
                .map(|value| {
                    value
                        .parse()
                        .map_err(|_| invalid_data("Netease registration failure time is invalid"))
                })
                .transpose()?,
        };
        identity.validate()?;
        Ok(identity)
    }

    fn to_session(&self, saved_at_ms: u64) -> io::Result<AccountSession> {
        self.validate()?;
        let mut session = AccountSession::new(DEVICE_PROVIDER, saved_at_ms, None)?;
        session.insert("device_id", &self.device_id)?;
        session.insert("nuid", &self.nuid)?;
        session.insert("wnmcid", &self.wnmcid)?;
        session.insert("created_at_ms", self.created_at_ms.to_string())?;
        session.insert("nmtid", &self.nmtid)?;
        if let Some(music_a) = &self.music_a {
            session.insert("music_a", music_a)?;
        }
        if let Some(failed_at) = self.registration_failed_at_ms {
            session.insert("registration_failed_at_ms", failed_at.to_string())?;
        }
        Ok(session)
    }

    pub(super) fn capture_response(&mut self, response: &ApiResponse) -> bool {
        let mut changed = false;
        for (name, value) in response_cookies(&response.headers) {
            match name.as_str() {
                "MUSIC_A" if valid_cookie_value(&value, 8 * 1024) => {
                    changed |= self.music_a.as_deref() != Some(value.as_str());
                    self.music_a = Some(value);
                }
                "NMTID" if valid_cookie_value(&value, 128) => {
                    changed |= self.nmtid != value;
                    self.nmtid = value;
                }
                _ => {}
            }
        }
        changed
    }

    fn capture_body_token(&mut self, response: &ApiResponse) -> bool {
        let Some(token) = response.body["token"].as_str() else {
            return false;
        };
        if !valid_cookie_value(token, 8 * 1024) {
            return false;
        }
        let changed = self.music_a.as_deref() != Some(token);
        self.music_a = Some(token.to_string());
        changed
    }

    fn validate(&self) -> io::Result<()> {
        if self.device_id.len() != 52
            || !self
                .device_id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_lowercase())
            || self.nuid.len() != 64
            || !self
                .nuid
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || self.wnmcid.len() != 6
            || !self.wnmcid.bytes().all(|byte| byte.is_ascii_lowercase())
            || self.created_at_ms == 0
            || !valid_cookie_value(&self.nmtid, 128)
            || self
                .music_a
                .as_deref()
                .is_some_and(|value| !valid_cookie_value(value, 8 * 1024))
        {
            return Err(invalid_data("Netease device identity is invalid"));
        }
        Ok(())
    }
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceIdentity")
            .field("device_id", &"<redacted>")
            .field("nuid", &"<redacted>")
            .field("wnmcid", &"<redacted>")
            .field("created_at_ms", &self.created_at_ms)
            .field("nmtid", &"<redacted>")
            .field("registered", &self.is_registered())
            .field("registration_failed_at_ms", &self.registration_failed_at_ms)
            .finish()
    }
}

impl Drop for DeviceIdentity {
    fn drop(&mut self) {
        // SAFETY: these strings own their buffers and are not used afterwards.
        crate::security::wipe(unsafe { self.nmtid.as_bytes_mut() });
        if let Some(music_a) = &mut self.music_a {
            // SAFETY: this string owns its buffer and is not used afterwards.
            crate::security::wipe(unsafe { music_a.as_bytes_mut() });
        }
    }
}

#[derive(Debug)]
pub struct NeteaseDeviceClient {
    client: reqwest::blocking::Client,
    store: AccountSessionStore,
    identity: DeviceIdentity,
}

#[derive(Debug)]
pub struct DeviceRegistration {
    pub key_response: ApiResponse,
    pub registration_response: Option<ApiResponse>,
    pub key_error: Option<&'static str>,
}

impl NeteaseDeviceClient {
    #[cfg(windows)]
    pub fn with_session_store(store: AccountSessionStore) -> Result<Self, SmsLoginError> {
        let identity = match store.load(DEVICE_PROVIDER).map_err(session_error)? {
            Some(session) => DeviceIdentity::from_session(&session).map_err(session_error)?,
            None => {
                let identity = DeviceIdentity::generate(now_ms());
                store
                    .save(&identity.to_session(now_ms()).map_err(session_error)?)
                    .map_err(session_error)?;
                identity
            }
        };
        Ok(Self {
            client: http_client()?,
            store,
            identity,
        })
    }

    pub fn is_registered(&self) -> bool {
        self.identity.is_registered()
    }

    pub fn registration_status(&self) -> RegistrationStatus {
        self.identity.registration_status(now_ms())
    }

    #[cfg(windows)]
    pub fn record_registration_failure(&mut self) -> Result<(), SmsLoginError> {
        if self.is_registered() {
            return Err(SmsLoginError::DeviceAlreadyReady);
        }
        self.identity.registration_failed_at_ms = Some(now_ms());
        self.save()
    }

    pub fn register(&mut self) -> Result<DeviceRegistration, SmsLoginError> {
        match self.registration_status() {
            RegistrationStatus::Registered => return Err(SmsLoginError::DeviceAlreadyReady),
            RegistrationStatus::Cooldown { retry_after_ms } => {
                return Err(SmsLoginError::DeviceRegistrationCooldown { retry_after_ms })
            }
            RegistrationStatus::RetryAllowed => {}
        }
        let (key_response, key_state, key_error) = self.acquire_key_state()?;
        let Some(key_state) = key_state else {
            return Ok(DeviceRegistration {
                key_response,
                registration_response: None,
                key_error,
            });
        };
        let response = self.post_xeapi(
            &key_state,
            "/api/register/anonimous",
            serde_json::json!({"username": self.identity.registration_username()}),
        )?;
        if response.body["code"].as_i64() == Some(200) {
            self.identity.capture_body_token(&response);
            self.identity.capture_response(&response);
            if self.is_registered() {
                self.identity.registration_failed_at_ms = None;
                self.save()?;
            }
        } else {
            self.identity.registration_failed_at_ms = Some(now_ms());
            self.save()?;
        }
        Ok(DeviceRegistration {
            key_response,
            registration_response: Some(response),
            key_error: None,
        })
    }

    pub(crate) fn resolve_media(&self, id: u64, level: &str) -> Result<ApiResponse, SmsLoginError> {
        let (_, key_state, key_error) = self.acquire_key_state()?;
        let key_state = key_state.ok_or_else(|| {
            SmsLoginError::Crypto(
                key_error
                    .unwrap_or("XEAPI key state is unavailable")
                    .to_string(),
            )
        })?;
        let build_version = (now_ms() / 1000).to_string();
        let mut cookie = self.identity.xeapi_cookie_header(&build_version);
        if let Some(session) = self.store.load("netease").map_err(session_error)? {
            if let Some(music_u) = session.field("music_u") {
                cookie.push_str(&format!("; MUSIC_U={music_u}"));
            }
            if let Some(csrf) = session.field("csrf") {
                cookie.push_str(&format!("; __csrf={csrf}"));
            }
        }
        self.post_xeapi_with_cookie(
            &key_state,
            "/api/song/enhance/player/url/v1",
            serde_json::json!({
                "ids": format!("[{id}]"),
                "level": level,
                "encodeType": "flac"
            }),
            cookie,
            &build_version,
        )
    }

    fn acquire_key_state(
        &self,
    ) -> Result<
        (
            ApiResponse,
            Option<xeapi::PublicKeyState>,
            Option<&'static str>,
        ),
        SmsLoginError,
    > {
        let timestamp = now_ms().to_string();
        let nonce = random_digits(16);
        let signature = xeapi::sign(&timestamp, &nonce);
        let device_cookie = serde_urlencoded::to_string([("deviceId", &self.identity.device_id)])
            .map_err(|error| SmsLoginError::Crypto(error.to_string()))?;
        let started = std::time::Instant::now();
        let response = self
            .client
            .post(format!("{XEAPI_API_URL}/api/bsr/sk/get"))
            .header(reqwest::header::USER_AGENT, XEAPI_USER_AGENT)
            .header(reqwest::header::COOKIE, device_cookie)
            .form(&[
                ("appVersion", "9.5.61".to_string()),
                ("currentKeyVersion", String::new()),
                ("deviceId", self.identity.device_id.clone()),
                ("nonce", nonce.clone()),
                ("os", "android".to_string()),
                ("requestType", "active".to_string()),
                ("signature", signature),
                ("t1", String::new()),
                ("t2", String::new()),
                ("timestamp", timestamp),
                ("uid", String::new()),
            ])
            .send()?;
        let response = parse_response(response, started.elapsed())?;
        let data = &response.body["data"];
        if response.body["code"].as_i64() != Some(200) {
            return Ok((response, None, Some("key state business code is not 200")));
        }
        let Some(response_timestamp) = json_scalar_string(&data["timestamp"]) else {
            return Ok((response, None, Some("key state timestamp is missing")));
        };
        let valid_signature = data["signature"]
            .as_str()
            .is_some_and(|value| xeapi::verify_signature(&response_timestamp, &nonce, value));
        if !valid_signature {
            return Ok((response, None, Some("key state signature is invalid")));
        }
        let Some(encrypted_data) = data["encryptedData"].as_str() else {
            return Ok((response, None, Some("key state encryptedData is missing")));
        };
        match xeapi::decrypt_public_key(encrypted_data) {
            Ok(state) => Ok((response, Some(state), None)),
            Err(_) => Ok((response, None, Some("key state cannot be decrypted"))),
        }
    }

    fn post_xeapi(
        &self,
        key_state: &xeapi::PublicKeyState,
        uri: &str,
        data: Value,
    ) -> Result<ApiResponse, SmsLoginError> {
        let build_version = (now_ms() / 1000).to_string();
        let cookie = self.identity.xeapi_cookie_header(&build_version);
        self.post_xeapi_with_cookie(key_state, uri, data, cookie, &build_version)
    }

    fn post_xeapi_with_cookie(
        &self,
        key_state: &xeapi::PublicKeyState,
        uri: &str,
        data: Value,
        cookie: String,
        build_version: &str,
    ) -> Result<ApiResponse, SmsLoginError> {
        let form = xeapi::encrypt(uri, &data, key_state, None)?;
        let started = std::time::Instant::now();
        let response = self
            .client
            .post(format!("{XEAPI_URL}/xeapi/{}", &uri[5..]))
            .header(reqwest::header::USER_AGENT, XEAPI_USER_AGENT)
            .header("X-Client-Enc-State", "ENCRYPTED")
            .header("x-aeapi", "true")
            .header("x-deviceid", &self.identity.device_id)
            .header("x-os", "android")
            .header("x-osver", "16")
            .header("x-appver", "9.1.65")
            .header("x-sdeviceid", &self.identity.device_id)
            .header("x-buildver", build_version)
            .header(reqwest::header::COOKIE, cookie)
            .form(&[("C", form.c), ("S", form.s), ("R", form.r)])
            .send()?;
        let status = response.status().as_u16();
        let headers = response_headers(&response);
        let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let body = xeapi::decrypt_response(&response.bytes()?)?;
        Ok(ApiResponse {
            status,
            headers,
            body,
            latency_ms,
        })
    }

    fn save(&self) -> Result<(), SmsLoginError> {
        self.store
            .save(&self.identity.to_session(now_ms()).map_err(session_error)?)
            .map_err(session_error)
    }
}

pub(super) fn load_identity(store: &AccountSessionStore) -> Result<DeviceIdentity, SmsLoginError> {
    let session = store
        .load(DEVICE_PROVIDER)
        .map_err(session_error)?
        .ok_or(SmsLoginError::DeviceNotReady)?;
    DeviceIdentity::from_session(&session).map_err(session_error)
}

#[cfg(windows)]
pub(super) fn load_or_create_identity(
    store: &AccountSessionStore,
) -> Result<DeviceIdentity, SmsLoginError> {
    if let Some(session) = store.load(DEVICE_PROVIDER).map_err(session_error)? {
        return DeviceIdentity::from_session(&session).map_err(session_error);
    }
    let identity = DeviceIdentity::generate(now_ms());
    save_identity(store, &identity)?;
    Ok(identity)
}

pub(super) fn save_identity(
    store: &AccountSessionStore,
    identity: &DeviceIdentity,
) -> Result<(), SmsLoginError> {
    store
        .save(&identity.to_session(now_ms()).map_err(session_error)?)
        .map_err(session_error)
}

pub(super) fn http_client() -> Result<reqwest::blocking::Client, SmsLoginError> {
    Ok(reqwest::blocking::Client::builder()
        .cookie_store(true)
        .timeout(Duration::from_secs(15))
        .build()?)
}

pub(super) fn post_weapi(
    client: &reqwest::blocking::Client,
    identity: &DeviceIdentity,
    path: &str,
    payload: Value,
) -> Result<ApiResponse, SmsLoginError> {
    if !identity.is_registered() && path != "/weapi/register/anonimous" {
        return Err(SmsLoginError::DeviceNotReady);
    }
    post_weapi_with_cookie(client, path, payload, &identity.cookie_header(), "")
}

pub(super) fn post_account_weapi(
    client: &reqwest::blocking::Client,
    path: &str,
    payload: Value,
    cookie_header: &str,
    csrf_token: &str,
) -> Result<ApiResponse, SmsLoginError> {
    post_weapi_with_cookie(client, path, payload, cookie_header, csrf_token)
}

fn post_weapi_with_cookie(
    client: &reqwest::blocking::Client,
    path: &str,
    mut payload: Value,
    cookie_header: &str,
    csrf_token: &str,
) -> Result<ApiResponse, SmsLoginError> {
    payload["csrf_token"] = Value::String(csrf_token.to_string());
    payload["e_r"] = Value::Bool(false);
    let body = crypto::encrypt(&payload)?;
    let started = std::time::Instant::now();
    let response = client
        .post(format!("{BASE_URL}{path}"))
        .header(reqwest::header::USER_AGENT, WEAPI_USER_AGENT)
        .header(reqwest::header::REFERER, BASE_URL)
        .header(reqwest::header::COOKIE, cookie_header)
        .form(&[
            ("params", body.params.as_str()),
            ("encSecKey", body.enc_sec_key.as_str()),
        ])
        .send()?;
    Ok(parse_response(response, started.elapsed())?)
}

pub(super) fn response_cookies(headers: &Value) -> Vec<(String, String)> {
    let values: Vec<&str> = match headers.get("set-cookie") {
        Some(Value::String(value)) => vec![value],
        Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    values
        .into_iter()
        .filter_map(|header| header.split(';').next())
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect()
}

fn random_hex(rng: &mut impl rand::Rng, length: usize, uppercase: bool) -> String {
    let alphabet = if uppercase {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    (0..length)
        .map(|_| char::from(alphabet[rng.gen_range(0..alphabet.len())]))
        .collect()
}

fn random_digits(length: usize) -> String {
    let mut rng = OsRng;
    (0..length)
        .map(|_| char::from(b'0' + rng.gen_range(0..10)))
        .collect()
}

fn json_scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn valid_cookie_value(value: &str, max_bytes: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_bytes
        && value
            .bytes()
            .all(|byte| (0x21..=0x7e).contains(&byte) && byte != b';')
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn session_error(error: io::Error) -> SmsLoginError {
    SmsLoginError::Session(error.to_string())
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use std::{fs, path::PathBuf, process};

    use super::*;

    #[test]
    fn registration_username_matches_node_known_answers() {
        let mut identity = DeviceIdentity::generate(1);
        identity.device_id = "testdev".to_string();
        assert_eq!(
            identity.registration_username(),
            "dGVzdGRldiBhVU5uWlE0dDRnOXhPdVMvbEZYYTdRPT0="
        );
        identity.device_id = "AB23CD45EF67AB23CD45EF67AB23CD45EF67AB23CD45EF67AB23CD4".to_string();
        assert_eq!(
            identity.registration_username(),
            "QUIyM0NENDVFRjY3QUIyM0NENDVFRjY3QUIyM0NENDVFRjY3QUIyM0NENDVFRjY3QUIyM0NENCBBUW5LVlJtQnppdTdGSklTQXpicjZBPT0="
        );
    }

    #[test]
    fn generated_identity_has_stable_protocol_shape() {
        let identity = DeviceIdentity::generate(1_700_000_000_000);
        identity.validate().expect("valid generated identity");
        let cookie = identity.cookie_header();
        assert!(cookie.contains("os=pc"));
        assert!(cookie.contains("appver=3.1.17.204416"));
        assert!(cookie.contains("NMTID=00O"));
        assert!(!cookie.contains("MUSIC_A="));
        assert!(!format!("{identity:?}").contains(&identity.device_id));
    }

    #[test]
    fn eapi_identity_matches_reference_shape() {
        let identity = DeviceIdentity::generate(1_700_000_000_000);
        let header = identity.eapi_header(1_700_000_001_234, 7);

        assert_eq!(header["os"], "pc");
        assert_eq!(header["deviceId"], identity.device_id.as_str());
        assert_eq!(header["buildver"], "1700000001");
        assert_eq!(header["requestId"], "1700000001234_0007");
        assert_eq!(
            identity.chain_id(1_700_000_001_234),
            format!("v1_{}_web_login_1700000001234", identity.device_id)
        );
    }

    #[test]
    fn session_roundtrip_preserves_identity_without_exposing_debug_values() {
        let mut identity = DeviceIdentity::generate(1_000);
        identity.music_a = Some("synthetic-music-a".to_string());
        let session = identity.to_session(2_000).expect("serialize device");
        let restored = DeviceIdentity::from_session(&session).expect("restore device");
        assert_eq!(restored.device_id, identity.device_id);
        assert_eq!(restored.nuid, identity.nuid);
        assert_eq!(restored.created_at_ms, 1_000);
        assert_eq!(restored.music_a.as_deref(), Some("synthetic-music-a"));
        assert!(!format!("{session:?}").contains("synthetic-music-a"));
        assert!(!format!("{restored:?}").contains("synthetic-music-a"));
    }

    #[test]
    fn registration_failure_cools_down_and_survives_session_roundtrip() {
        let mut identity = DeviceIdentity::generate(1_000);
        assert_eq!(
            identity.registration_status(2_000),
            RegistrationStatus::RetryAllowed
        );
        identity.registration_failed_at_ms = Some(10_000);
        assert_eq!(
            identity.registration_status(10_001),
            RegistrationStatus::Cooldown {
                retry_after_ms: 910_000
            }
        );
        assert_eq!(
            identity.registration_status(910_000),
            RegistrationStatus::RetryAllowed
        );
        let session = identity
            .to_session(11_000)
            .expect("serialize failure state");
        let mut restored = DeviceIdentity::from_session(&session).expect("restore failure state");
        assert_eq!(restored.registration_failed_at_ms, Some(10_000));
        restored.music_a = Some("synthetic-music-a".to_string());
        assert_eq!(
            restored.registration_status(10_001),
            RegistrationStatus::Registered
        );
    }

    #[test]
    fn response_capture_only_accepts_anonymous_device_cookies() {
        let mut identity = DeviceIdentity::generate(1_000);
        let response = ApiResponse {
            status: 200,
            headers: serde_json::json!({
                "set-cookie": [
                    "MUSIC_A=synthetic-token; Path=/; HttpOnly",
                    "MUSIC_U=must-not-enter-device-store; Path=/",
                    "NMTID=synthetic-nmtid; Path=/"
                ]
            }),
            body: serde_json::json!({}),
            latency_ms: 1,
        };
        assert!(identity.capture_response(&response));
        assert_eq!(identity.music_a.as_deref(), Some("synthetic-token"));
        assert_eq!(identity.nmtid, "synthetic-nmtid");
        let session = identity.to_session(2_000).expect("serialize device");
        assert!(session.field("MUSIC_U").is_none());
        assert!(!format!("{session:?}").contains("must-not-enter-device-store"));
    }

    #[test]
    fn account_cookie_header_excludes_anonymous_music_a() {
        let mut identity = DeviceIdentity::generate(1_000);
        identity.music_a = Some("synthetic-music-a".to_string());
        let cookie = identity.account_cookie_header();
        assert!(cookie.contains("deviceId="));
        assert!(cookie.contains("NMTID="));
        assert!(!cookie.contains("MUSIC_A="));
        assert!(!cookie.contains("synthetic-music-a"));
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_store_restores_the_same_unregistered_identity_without_network() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("netease-device-tests")
            .join(process::id().to_string());
        let _ = fs::remove_dir_all(&root);
        let store = AccountSessionStore::new(&root).expect("create device store");
        let first = NeteaseDeviceClient::with_session_store(store.clone())
            .expect("create local device identity");
        assert!(!first.is_registered());
        let second =
            NeteaseDeviceClient::with_session_store(store).expect("restore local device identity");
        assert_eq!(first.identity.device_id, second.identity.device_id);
        assert_eq!(first.identity.nuid, second.identity.nuid);
        assert_eq!(first.identity.nmtid, second.identity.nmtid);
        assert_eq!(first.identity.created_at_ms, second.identity.created_at_ms);
        let _ = fs::remove_dir_all(root);
    }
}
