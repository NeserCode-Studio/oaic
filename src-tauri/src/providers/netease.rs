use std::time::{Duration, Instant};

use qrcode::{render::svg::Color as SvgColor, QrCode};
use tracing::instrument;

use super::{parse_response, ApiResponse};

const BASE_URL: &str = "https://music.163.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

#[derive(Debug)]
pub struct QrLoginClient {
    client: reqwest::blocking::Client,
}

#[derive(Debug)]
pub struct SmsLoginClient {
    client: reqwest::blocking::Client,
}

impl QrLoginClient {
    pub fn new() -> Self {
        Self {
            client: reqwest::blocking::Client::builder()
                .user_agent(USER_AGENT)
                .cookie_store(true)
                .timeout(Duration::from_secs(15))
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    #[instrument(skip(self))]
    pub fn create_qr_key(&self) -> Result<ApiResponse, reqwest::Error> {
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{BASE_URL}/api/login/qrcode/unikey"))
            .header(reqwest::header::REFERER, BASE_URL)
            .form(&[("type", "3")])
            .send()?;
        parse_response(response, started.elapsed())
    }

    pub fn login_qr_url(key: &str) -> String {
        format!("https://music.163.com/login?codekey={key}")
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
    pub fn check_qr_login(&self, key: &str) -> Result<ApiResponse, reqwest::Error> {
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{BASE_URL}/api/login/qrcode/client/login"))
            .header(reqwest::header::REFERER, BASE_URL)
            .form(&[("key", key), ("type", "3")])
            .send()?;

        parse_response(response, started.elapsed())
    }
}

impl SmsLoginClient {
    pub fn new() -> Self {
        Self {
            client: reqwest::blocking::Client::builder()
                .user_agent(USER_AGENT)
                .cookie_store(true)
                .timeout(Duration::from_secs(15))
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    #[instrument(skip(self, phone))]
    pub fn send_sms_code(
        &self,
        phone: &str,
        country_code: &str,
    ) -> Result<ApiResponse, reqwest::Error> {
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{BASE_URL}/api/sms/captcha/sent"))
            .header(reqwest::header::REFERER, BASE_URL)
            .form(&[
                ("ctcode", country_code),
                ("secrete", "music_middleuser_pclogin"),
                ("cellphone", phone),
            ])
            .send()?;

        parse_response(response, started.elapsed())
    }

    #[instrument(skip(self, phone, captcha))]
    pub fn login_with_sms(
        &self,
        phone: &str,
        country_code: &str,
        captcha: &str,
    ) -> Result<ApiResponse, reqwest::Error> {
        let started = Instant::now();
        let response = self
            .client
            .post(format!("{BASE_URL}/api/w/login/cellphone"))
            .header(reqwest::header::REFERER, BASE_URL)
            .form(&[
                ("type", "1"),
                ("https", "true"),
                ("phone", phone),
                ("countrycode", country_code),
                ("captcha", captcha),
                ("remember", "true"),
                ("secureCaptcha", ""),
            ])
            .send()?;

        parse_response(response, started.elapsed())
    }
}

impl Default for SmsLoginClient {
    fn default() -> Self {
        Self::new()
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
        let url = QrLoginClient::login_qr_url("test-key");
        let svg = QrLoginClient::qr_svg(&url).expect("render QR SVG");

        assert_eq!(url, "https://music.163.com/login?codekey=test-key");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("viewBox="));
        assert!(svg.contains("<path"));
    }
}
