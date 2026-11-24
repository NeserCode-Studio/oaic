use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde_json::Value;
use tracing::instrument;

use crate::security::session::AccountSession;

use super::{parse_response, response_headers, ApiResponse};

mod client;
mod mapper;
mod sign;

pub use client::QqClient;

const CREATE_QR_URL: &str = "https://u6.y.qq.com/cgi-bin/musics.fcg";
const MUSICU_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const LONG_POLL_URL: &str = "https://mu.y.qq.com/longpolling/api/v1/subscribe";
const USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 16; PJD110 Build/BP2A.250605.015; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/148.0.7778.96 Mobile Safari/537.36 QQJSSDK/1.3 /ANDROIDQQMUSIC/20030508 QQMusic/20.3.5.8 H5/1 NetType/WIFI Mskin/white isNorch/1 statusBar/160 topBar/340 topBarShrink/232 Pixel/1440 Mcolor/3ce68eff Bcolor/0 skinid[902] skin_css/skin2_1_902 navigationBar/0 channel/60009 teenMode/0 ReleasedForAndroid[0] isWebviewPreload/1 NewDeviceLevel/50 DeviceLevel/50 DeviceScore/880.0 H5TestFPS/0 model130200/1 TraceId/ct11.u6643576483.t1778763987035";
const REFERER: &str = "https://y.qq.com/m/client/qr_code_login/index.html";
const SESSION_FIELDS: [&str; 14] = [
    "access_token",
    "musickey",
    "musickeyCreateTime",
    "needRefreshKeyIn",
    "refresh_key",
    "refresh_token",
    "sessionKey",
    "token",
    "musicid",
    "str_musicid",
    "encryptUin",
    "openid",
    "unionid",
    "loginType",
];

#[derive(Debug)]
pub struct QqLoginClient {
    client: reqwest::blocking::Client,
}

#[derive(Debug)]
pub struct SignedApiResponse {
    pub response: ApiResponse,
    pub request_body: Value,
    pub requested_at_ms: u64,
}

pub fn session_from_login_response(
    response: &ApiResponse,
    saved_at_ms: u64,
) -> Result<AccountSession, String> {
    let data = &response.body["req_0"]["data"];
    if data["musickey"].as_str().unwrap_or_default().is_empty() {
        return Err("QQ login response has no musickey".to_string());
    }
    let expires_at_ms = data["expired_at"]
        .as_u64()
        .filter(|timestamp| *timestamp > 0)
        .map(normalize_timestamp_ms)
        .or_else(|| {
            data["keyExpiresIn"]
                .as_u64()
                .filter(|seconds| *seconds > 0)
                .and_then(|seconds| seconds.checked_mul(1_000))
                .and_then(|lifetime| saved_at_ms.checked_add(lifetime))
        });
    let mut session = AccountSession::new("qq", saved_at_ms, expires_at_ms)
        .map_err(|error| format!("create QQ account session: {error}"))?;
    for name in SESSION_FIELDS {
        let value = match &data[name] {
            Value::String(value) if !value.is_empty() => Some(value.clone()),
            Value::Number(value) => Some(value.to_string()),
            _ => None,
        };
        if let Some(value) = value {
            session
                .insert(name, value)
                .map_err(|error| format!("store QQ session field {name}: {error}"))?;
        }
    }
    let set_cookies = header_values(&response.headers["set-cookie"]);
    if !set_cookies.is_empty() {
        session
            .insert("set_cookie", set_cookies.join("\n"))
            .map_err(|error| format!("store QQ session cookies: {error}"))?;
    }
    Ok(session)
}

fn header_values(value: &Value) -> Vec<&str> {
    match value {
        Value::String(value) if !value.is_empty() => vec![value],
        Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn normalize_timestamp_ms(timestamp: u64) -> u64 {
    if timestamp >= 1_000_000_000_000 {
        timestamp
    } else {
        timestamp.saturating_mul(1_000)
    }
}

impl QqLoginClient {
    pub fn new() -> Self {
        Self {
            client: reqwest::blocking::Client::builder()
                .cookie_store(true)
                .timeout(Duration::from_secs(30))
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    #[instrument(skip(self))]
    pub fn create_qr_code(&self) -> Result<SignedApiResponse, reqwest::Error> {
        self.signed_request(
            "CreateQRCode",
            serde_json::json!({
                "tmeAppID": "qqmusic",
                "ct": 11,
                "cv": 20030508
            }),
            default_comm(23, 0),
        )
    }

    #[instrument(skip(self, music_id, qr_code_id, token))]
    pub fn login_with_qr(
        &self,
        music_id: &str,
        qr_code_id: &str,
        token: &str,
    ) -> Result<SignedApiResponse, reqwest::Error> {
        self.signed_request(
            "Login",
            serde_json::json!({
                "loginType": 6,
                "needCookie": 1,
                "tmeAppID": "qqmusic",
                "str_musicid": music_id,
                "qrCodeID": qr_code_id,
                "token": token
            }),
            default_comm(11, 20030508),
        )
    }

    #[instrument(skip(self, session))]
    pub fn validate_stored_session(
        &self,
        session: &AccountSession,
    ) -> Result<SignedApiResponse, String> {
        let comm = stored_session_comm(session)?;
        self.api_request(
            MUSICU_URL,
            "VipLogin.VipLoginInter",
            "vip_login_base",
            serde_json::json!({}),
            comm,
            false,
        )
        .map_err(|error| error.to_string())
    }

    #[instrument(skip(self, phone))]
    pub fn send_sms_code(
        &self,
        phone: &str,
        country_code: &str,
    ) -> Result<SignedApiResponse, String> {
        validate_phone(phone, country_code)?;
        self.api_request(
            MUSICU_URL,
            "music.login.LoginServer",
            "SendPhoneAuthCode",
            serde_json::json!({
                "tmeAppid": "qqmusic",
                "areaCode": country_code,
                "phoneNo": phone
            }),
            anonymous_sms_comm(false),
            false,
        )
        .map_err(|error| error.to_string())
    }

    #[instrument(skip(self, phone, captcha))]
    pub fn login_with_sms(
        &self,
        phone: &str,
        country_code: &str,
        captcha: &str,
    ) -> Result<SignedApiResponse, String> {
        validate_phone(phone, country_code)?;
        if captcha.len() < 4 || captcha.len() > 8 || !captcha.chars().all(|ch| ch.is_ascii_digit())
        {
            return Err("SMS code must contain 4 to 8 ASCII digits".to_string());
        }
        self.api_request(
            MUSICU_URL,
            "music.login.LoginServer",
            "Login",
            serde_json::json!({
                "phoneNo": phone,
                "code": captcha,
                "loginMode": 1
            }),
            anonymous_sms_comm(true),
            false,
        )
        .map_err(|error| error.to_string())
    }

    fn signed_request(
        &self,
        method: &str,
        param: Value,
        comm: Value,
    ) -> Result<SignedApiResponse, reqwest::Error> {
        self.api_request(
            CREATE_QR_URL,
            "music.login.LoginServer",
            method,
            param,
            comm,
            true,
        )
    }

    fn api_request(
        &self,
        base_url: &str,
        module: &str,
        method: &str,
        param: Value,
        comm: Value,
        signed: bool,
    ) -> Result<SignedApiResponse, reqwest::Error> {
        let request_body = serde_json::json!({
            "comm": comm,
            "req_0": {
                "module": module,
                "method": method,
                "param": param
            }
        });
        let payload = serde_json::to_string(&request_body).expect("serialize QQ QR request");
        let requested_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let url = if signed {
            let sign = sign::zzc_sign(&payload);
            format!("{base_url}?_webcgikey={method}&sign={sign}&_={requested_at_ms}")
        } else {
            base_url.to_string()
        };
        let started = Instant::now();
        let response = self
            .client
            .post(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ORIGIN, "https://y.qq.com")
            .header(reqwest::header::REFERER, REFERER)
            .header(
                reqwest::header::CONTENT_TYPE,
                if signed {
                    "application/x-www-form-urlencoded"
                } else {
                    "application/json"
                },
            )
            .body(payload)
            .send()?;

        Ok(SignedApiResponse {
            response: parse_response(response, started.elapsed())?,
            request_body,
            requested_at_ms,
        })
    }

    #[instrument(skip(self, url))]
    pub fn fetch_qr_image(&self, url: &str) -> Result<Vec<u8>, reqwest::Error> {
        let bytes = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, REFERER)
            .send()?
            .error_for_status()?
            .bytes()?;
        Ok(bytes.to_vec())
    }

    #[instrument(skip(self, qr_id))]
    pub fn poll_qr_login(&self, qr_id: &str, last_msg_id: u64) -> Result<ApiResponse, String> {
        let body = serde_json::json!({
            "topicFilter": format!("management.qrcode_login/{qr_id}"),
            "userID": qr_id,
            "lastMsgID": last_msg_id.to_string(),
            "clientTag": "management.user",
            "hashTag": qr_id
        });
        let started = Instant::now();
        let response = self
            .client
            .post(LONG_POLL_URL)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ORIGIN, "https://y.qq.com")
            .header(reqwest::header::REFERER, REFERER)
            .header(reqwest::header::CONTENT_TYPE, "text/plain;charset=UTF-8")
            .header("x-goms-serial", "json")
            .timeout(Duration::from_secs(65))
            .body(serde_json::to_string(&body).expect("serialize QQ long-poll request"))
            .send()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let headers = response_headers(&response);
        let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let text = response.text().map_err(|error| error.to_string())?;
        let body = if text.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&text).map_err(|error| error.to_string())?
        };
        Ok(ApiResponse {
            status,
            headers,
            body,
            latency_ms,
        })
    }
}

fn stored_session_comm(session: &AccountSession) -> Result<Value, String> {
    let music_id = required_session_field(session, "musicid")?;
    let music_key = required_session_field(session, "musickey")?;
    let login_type = session
        .field("loginType")
        .unwrap_or("6")
        .parse::<u64>()
        .map_err(|_| "QQ session loginType is invalid".to_string())?;
    Ok(serde_json::json!({
        "ct": 11,
        "cv": 20030508,
        "v": 20030508,
        "qq": music_id,
        "authst": music_key,
        "tmeAppID": "qqmusic",
        "tmeLoginType": login_type,
        "format": "json",
        "inCharset": "utf-8",
        "outCharset": "utf-8"
    }))
}

fn anonymous_sms_comm(login: bool) -> Value {
    let mut comm = serde_json::json!({
        "ct": 11,
        "cv": 20030508,
        "v": 20030508,
        "tmeAppID": "qqmusic",
        "tmeLoginMethod": 3,
        "format": "json",
        "inCharset": "utf-8",
        "outCharset": "utf-8"
    });
    if login {
        comm["tmeLoginType"] = Value::from(0);
    }
    comm
}

fn validate_phone(phone: &str, country_code: &str) -> Result<(), String> {
    if phone.len() < 5 || phone.len() > 15 || !phone.chars().all(|ch| ch.is_ascii_digit()) {
        return Err("phone must contain 5 to 15 ASCII digits".to_string());
    }
    if country_code.len() > 3
        || !country_code.chars().all(|ch| ch.is_ascii_digit())
        || country_code.starts_with('0')
    {
        return Err("country code must contain 1 to 3 digits and not start with zero".to_string());
    }
    Ok(())
}

fn required_session_field<'a>(session: &'a AccountSession, name: &str) -> Result<&'a str, String> {
    session
        .field(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("QQ session is missing {name}"))
}

impl Default for QqLoginClient {
    fn default() -> Self {
        Self::new()
    }
}

fn default_comm(ct: u32, cv: u32) -> Value {
    serde_json::json!({
        "g_tk": 0,
        "uin": 0,
        "format": "json",
        "inCharset": "utf-8",
        "outCharset": "utf-8",
        "notice": 0,
        "platform": "h5",
        "needNewCode": 1,
        "ct": ct,
        "cv": cv
    })
}

pub fn decode_data_image(value: &str) -> Result<Option<Vec<u8>>, String> {
    if !value.starts_with("data:") {
        return Ok(None);
    }
    let (_, encoded) = value
        .split_once(',')
        .ok_or_else(|| "QR data URL has no payload".to_string())?;
    let image = BASE64_STANDARD
        .decode(encoded)
        .map_err(|error| format!("cannot decode QR image: {error}"))?;
    Ok(Some(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_data_image_and_leaves_remote_urls() {
        assert_eq!(
            decode_data_image("data:image/png;base64,AQID").expect("decode image"),
            Some(vec![1, 2, 3])
        );
        assert_eq!(
            decode_data_image("https://example.com/qr.png").expect("remote URL"),
            None
        );
    }

    #[test]
    fn maps_only_session_fields_and_normalizes_expiry() {
        let response = ApiResponse {
            status: 200,
            headers: serde_json::json!({
                "set-cookie": ["first=synthetic; HttpOnly", "second=synthetic; Secure"]
            }),
            body: serde_json::json!({
                "req_0": {
                    "data": {
                        "musickey": "synthetic-music-key",
                        "refresh_key": "synthetic-refresh-key",
                        "musicid": 123456,
                        "str_musicid": "123456",
                        "expired_at": 1_800_000_000_u64,
                        "nick": "not-part-of-the-session",
                        "phoneNo": "13800138000"
                    }
                }
            }),
            latency_ms: 10,
        };
        let session =
            session_from_login_response(&response, 1_700_000_000_000).expect("map QQ session");
        assert_eq!(session.field("musickey"), Some("synthetic-music-key"));
        assert_eq!(session.field("musicid"), Some("123456"));
        assert_eq!(
            session.field("set_cookie"),
            Some("first=synthetic; HttpOnly\nsecond=synthetic; Secure")
        );
        assert_eq!(session.expires_at_ms(), Some(1_800_000_000_000));
        assert_eq!(session.field("nick"), None);
        assert_eq!(session.field("phoneNo"), None);
    }

    #[test]
    fn builds_authenticated_comm_without_exposing_session_values() {
        let mut session = AccountSession::new("qq", 1_000, None).expect("new session");
        session
            .insert("musicid", "123456")
            .expect("insert music ID");
        session
            .insert("musickey", "synthetic-music-key")
            .expect("insert music key");
        let comm = stored_session_comm(&session).expect("build authenticated comm");
        assert_eq!(comm["qq"], "123456");
        assert_eq!(comm["authst"], "synthetic-music-key");
        assert_eq!(comm["tmeLoginType"], 6);

        let mut incomplete = AccountSession::new("qq", 1_000, None).expect("new session");
        incomplete
            .insert("musickey", "synthetic-music-key")
            .expect("insert music key");
        assert!(stored_session_comm(&incomplete).is_err());
    }

    #[test]
    fn validates_sms_inputs_and_builds_login_comm() {
        assert!(validate_phone("13800138000", "86").is_ok());
        assert!(validate_phone("+8613800138000", "86").is_err());
        assert!(validate_phone("13800138000", "0").is_err());
        assert_eq!(anonymous_sms_comm(false)["tmeLoginMethod"], 3);
        assert!(anonymous_sms_comm(false).get("tmeLoginType").is_none());
        assert_eq!(anonymous_sms_comm(true)["tmeLoginType"], 0);
    }
}
