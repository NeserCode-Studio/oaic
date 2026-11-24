use std::fmt;
use std::time::{Instant, SystemTime};

use qrcode::{render::svg::Color as SvgColor, QrCode};
use tracing::instrument;

use crate::security::session::AccountSessionStore;

use super::{parse_response, response_headers, ApiResponse};

mod account;
mod client;
mod crypto;
mod device;
mod login;
mod mapper;
mod xeapi;

pub use client::NeteaseClient;
pub use device::{NeteaseDeviceClient, RegistrationStatus, DEVICE_PROVIDER};
pub use login::{
    account_status, cancel_qr_login, login_with_sms, logout, qr_login_status, send_sms_code,
    start_qr_login, NeteaseQrChallenge, NeteaseQrController, NeteaseQrStatus,
    NeteaseSmsActionResult,
};

const BASE_URL: &str = "https://music.163.com";
const EAPI_URL: &str = "https://interfacepc.music.163.com";
const API_USER_AGENT: &str = "NeteaseMusic 9.0.90/5038 (iPhone; iOS 16.2; zh_CN)";
const WEAPI_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36 Edg/124.0.0.0";

#[derive(Debug)]
pub struct QrLoginClient {
    client: reqwest::blocking::Client,
    identity: device::DeviceIdentity,
}

#[derive(Debug)]
pub struct SmsLoginClient {
    client: reqwest::blocking::Client,
    store: AccountSessionStore,
    identity: device::DeviceIdentity,
}

#[derive(Debug)]
pub enum SmsLoginError {
    Crypto(String),
    Session(String),
    Transport(reqwest::Error),
    DeviceNotReady,
    DeviceAlreadyReady,
    DeviceRegistrationCooldown { retry_after_ms: u64 },
    Account(String),
}

impl fmt::Display for SmsLoginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Crypto(message) => write!(formatter, "Netease encryption failed: {message}"),
            Self::Session(message) => write!(formatter, "Netease device session failed: {message}"),
            Self::Transport(error) => write!(formatter, "Netease request failed: {error}"),
            Self::DeviceNotReady => formatter.write_str(
                "Netease anonymous device is not ready; run netease_device_probe register first",
            ),
            Self::DeviceAlreadyReady => {
                formatter.write_str("Netease anonymous device is already registered")
            }
            Self::DeviceRegistrationCooldown { retry_after_ms } => write!(
                formatter,
                "Netease anonymous registration is cooling down; retry after local timestamp {retry_after_ms}"
            ),
            Self::Account(message) => write!(formatter, "Netease account validation failed: {message}"),
        }
    }
}

impl std::error::Error for SmsLoginError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Crypto(_) => None,
            Self::Session(_)
            | Self::DeviceNotReady
            | Self::DeviceAlreadyReady
            | Self::DeviceRegistrationCooldown { .. }
            | Self::Account(_) => None,
            Self::Transport(error) => Some(error),
        }
    }
}

impl From<crypto::CryptoError> for SmsLoginError {
    fn from(error: crypto::CryptoError) -> Self {
        Self::Crypto(error.to_string())
    }
}

impl From<xeapi::XeApiError> for SmsLoginError {
    fn from(error: xeapi::XeApiError) -> Self {
        Self::Crypto(error.to_string())
    }
}

impl From<reqwest::Error> for SmsLoginError {
    fn from(error: reqwest::Error) -> Self {
        Self::Transport(error)
    }
}

impl QrLoginClient {
    pub fn new() -> Self {
        Self::with_identity(device::DeviceIdentity::generate(now_ms()))
    }

    #[cfg(windows)]
    pub fn with_session_store(store: &AccountSessionStore) -> Result<Self, SmsLoginError> {
        Ok(Self::with_identity(device::load_or_create_identity(store)?))
    }

    fn with_identity(identity: device::DeviceIdentity) -> Self {
        Self {
            client: device::http_client().expect("failed to build HTTP client"),
            identity,
        }
    }

    #[instrument(skip(self))]
    pub fn create_qr_key(&self) -> Result<ApiResponse, SmsLoginError> {
        self.post_eapi("/api/login/qrcode/unikey", serde_json::json!({ "type": 3 }))
    }

    pub fn login_qr_url(&self, key: &str) -> String {
        Self::login_qr_url_at(key, &self.identity.chain_id(now_ms()))
    }

    fn login_qr_url_at(key: &str, chain_id: &str) -> String {
        format!("https://music.163.com/login?codekey={key}&chainId={chain_id}")
    }

    pub fn qr_svg(login_url: &str) -> Result<String, qrcode::types::QrError> {
        let code = QrCode::new(login_url)?;
        Ok(code
            .render::<SvgColor>()
            .min_dimensions(320, 320)
            .dark_color(SvgColor("#111111"))
            .light_color(SvgColor("#ffffff"))
            .build())
    }

    #[instrument(skip(self))]
    pub fn check_qr_login(&self, key: &str) -> Result<ApiResponse, SmsLoginError> {
        self.post_eapi(
            "/api/login/qrcode/client/login",
            serde_json::json!({ "key": key, "type": 3 }),
        )
    }

    fn post_eapi(
        &self,
        uri: &str,
        mut payload: serde_json::Value,
    ) -> Result<ApiResponse, SmsLoginError> {
        use rand::Rng as _;

        let timestamp = now_ms();
        let header = self
            .identity
            .eapi_header(timestamp, rand::rngs::OsRng.gen_range(0..1000));
        let cookie = eapi_cookie_header(&header)?;
        payload["e_r"] = serde_json::Value::Bool(false);
        payload["header"] = header;
        let params = crypto::encrypt_eapi(uri, &payload)?;
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{EAPI_URL}/eapi/{}", &uri[5..]))
            .header(reqwest::header::USER_AGENT, API_USER_AGENT)
            .header(reqwest::header::COOKIE, cookie)
            .form(&[("params", params)])
            .send()?;

        Ok(parse_response(response, started.elapsed())?)
    }
}

fn eapi_cookie_header(header: &serde_json::Value) -> Result<String, SmsLoginError> {
    let fields = header
        .as_object()
        .ok_or_else(|| SmsLoginError::Crypto("EAPI header must be an object".to_string()))?
        .iter()
        .map(|(name, value)| {
            value
                .as_str()
                .map(|value| (name.as_str(), value))
                .ok_or_else(|| {
                    SmsLoginError::Crypto("EAPI header must contain strings".to_string())
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    serde_urlencoded::to_string(fields)
        .map(|encoded| encoded.replace('&', "; "))
        .map_err(|error| SmsLoginError::Crypto(error.to_string()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl SmsLoginClient {
    #[cfg(windows)]
    pub fn with_session_store(store: AccountSessionStore) -> Result<Self, SmsLoginError> {
        let identity = device::load_identity(&store)?;
        Ok(Self {
            client: device::http_client()?,
            store,
            identity,
        })
    }

    #[instrument(skip(self, phone))]
    pub fn send_sms_code(
        &mut self,
        phone: &str,
        country_code: &str,
    ) -> Result<ApiResponse, SmsLoginError> {
        let response = device::post_weapi(
            &self.client,
            &self.identity,
            "/weapi/sms/captcha/sent",
            serde_json::json!({
                "ctcode": country_code,
                "secrete": "music_middleuser_pclogin",
                "cellphone": phone,
            }),
        )?;
        self.capture_response(response)
    }

    #[instrument(skip(self, phone, captcha))]
    pub fn login_with_sms(
        &mut self,
        phone: &str,
        country_code: &str,
        captcha: &str,
    ) -> Result<ApiResponse, SmsLoginError> {
        let response = device::post_weapi(
            &self.client,
            &self.identity,
            "/weapi/w/login/cellphone",
            serde_json::json!({
                "type": "1",
                "https": "true",
                "phone": phone,
                "countrycode": country_code,
                "captcha": captcha,
                "remember": "true",
                "secureCaptcha": "",
            }),
        )?;
        self.capture_response(response)
    }

    fn capture_response(&mut self, response: ApiResponse) -> Result<ApiResponse, SmsLoginError> {
        if self.identity.capture_response(&response) {
            device::save_identity(&self.store, &self.identity)?;
        }
        Ok(response)
    }
}

impl Default for QrLoginClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_login_url_as_local_svg_qr_code() {
        let url =
            QrLoginClient::login_qr_url_at("test-key", "v1_test-device_web_login_1700000001234");
        let svg = QrLoginClient::qr_svg(&url).expect("render QR SVG");

        assert_eq!(
            url,
            "https://music.163.com/login?codekey=test-key&chainId=v1_test-device_web_login_1700000001234"
        );
        assert!(svg.contains("<svg"));
        assert!(svg.contains("viewBox="));
        assert!(svg.contains("<path"));
    }

    #[test]
    fn eapi_cookie_uses_encoded_header_fields() {
        let identity = device::DeviceIdentity::generate(1);
        let cookie = eapi_cookie_header(&identity.eapi_header(1_700_000_001_234, 7))
            .expect("encode EAPI cookie");

        assert!(cookie.contains("deviceId="));
        assert!(cookie.contains("os=pc"));
        assert!(cookie.contains("requestId=1700000001234_0007"));
        assert!(cookie.contains("osver=Microsoft-Windows-10-Professional-build-19045-64bit"));
        assert!(!cookie.contains('&'));
    }
}
