use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde_json::Value;
use sha1::{Digest, Sha1};
use tracing::instrument;

use super::{parse_response, response_headers, ApiResponse};

const CREATE_QR_URL: &str = "https://u6.y.qq.com/cgi-bin/musics.fcg";
const LONG_POLL_URL: &str = "https://mu.y.qq.com/longpolling/api/v1/subscribe";
const USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 16; PJD110 Build/BP2A.250605.015; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/148.0.7778.96 Mobile Safari/537.36 QQJSSDK/1.3 /ANDROIDQQMUSIC/20030508 QQMusic/20.3.5.8 H5/1 NetType/WIFI Mskin/white isNorch/1 statusBar/160 topBar/340 topBarShrink/232 Pixel/1440 Mcolor/3ce68eff Bcolor/0 skinid[902] skin_css/skin2_1_902 navigationBar/0 channel/60009 teenMode/0 ReleasedForAndroid[0] isWebviewPreload/1 NewDeviceLevel/50 DeviceLevel/50 DeviceScore/880.0 H5TestFPS/0 model130200/1 TraceId/ct11.u6643576483.t1778763987035";
const REFERER: &str = "https://y.qq.com/m/client/qr_code_login/index.html";
const P1_INDICES: [usize; 8] = [23, 14, 6, 36, 16, 40, 7, 19];
const P2_INDICES: [usize; 8] = [16, 1, 32, 12, 19, 27, 8, 5];
const SCRAMBLE: [u8; 20] = [
    89, 39, 179, 150, 218, 82, 58, 252, 177, 52, 186, 123, 120, 64, 242, 133, 143, 161, 121, 179,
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

    fn signed_request(
        &self,
        method: &str,
        param: Value,
        comm: Value,
    ) -> Result<SignedApiResponse, reqwest::Error> {
        let request_body = serde_json::json!({
            "comm": comm,
            "req_0": {
                "module": "music.login.LoginServer",
                "method": method,
                "param": param
            }
        });
        let payload = serde_json::to_string(&request_body).expect("serialize QQ QR request");
        let sign = zzc_sign(&payload);
        let requested_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let url = format!("{CREATE_QR_URL}?_webcgikey={method}&sign={sign}&_={requested_at_ms}");
        let started = Instant::now();
        let response = self
            .client
            .post(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ORIGIN, "https://y.qq.com")
            .header(reqwest::header::REFERER, REFERER)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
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

fn zzc_sign(payload: &str) -> String {
    let digest = Sha1::digest(payload.as_bytes());
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<String>();
    let p1 = P1_INDICES
        .iter()
        .filter_map(|index| hex.as_bytes().get(*index))
        .map(|byte| char::from(*byte))
        .collect::<String>();
    let p2 = P2_INDICES
        .iter()
        .filter_map(|index| hex.as_bytes().get(*index))
        .map(|byte| char::from(*byte))
        .collect::<String>();
    let mut scrambled = [0_u8; 20];
    for (index, output) in scrambled.iter_mut().enumerate() {
        let byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .expect("SHA-1 output is hexadecimal");
        *output = SCRAMBLE[index] ^ byte;
    }
    let encoded = BASE64_STANDARD
        .encode(scrambled)
        .replace(['/', '+', '='], "");
    format!("zzc{p1}{encoded}{p2}").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zzc_sign_matches_pinned_reference_vector() {
        assert_eq!(
            zzc_sign("test"),
            "zzc3aeb15c8g08cxbjovqteliiq9ebaheowma1999c1cf"
        );
    }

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
}
