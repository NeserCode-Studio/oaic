use std::{fmt, time::SystemTime};

use crate::security::session::{AccountSession, AccountSessionStore};

use super::{device, ApiResponse, SmsLoginError};

#[derive(Clone, Copy)]
pub(super) enum LoginOrigin {
    Qr,
    Sms,
}

impl LoginOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Qr => "qr",
            Self::Sms => "sms",
        }
    }
}

pub(super) struct AccountCandidate {
    music_u: String,
    csrf: Option<String>,
}

impl AccountCandidate {
    pub fn new(music_u: String, csrf: Option<String>) -> Result<Self, SmsLoginError> {
        if !valid_cookie(&music_u, 8 * 1024)
            || csrf
                .as_deref()
                .is_some_and(|value| !valid_cookie(value, 512))
        {
            return Err(SmsLoginError::Account(
                "invalid Netease account cookie shape".to_string(),
            ));
        }
        Ok(Self { music_u, csrf })
    }

    pub fn from_login_response(response: &ApiResponse) -> Result<Self, SmsLoginError> {
        let mut music_u = None;
        let mut csrf = None;
        for (name, value) in device::response_cookies(&response.headers) {
            match name.as_str() {
                "MUSIC_U" => music_u = Some(value),
                "__csrf" => csrf = Some(value),
                _ => {}
            }
        }
        if let Some(cookie) = response.body["cookie"].as_str() {
            for field in cookie.split(';') {
                let Some((name, value)) = field.split_once('=') else {
                    continue;
                };
                match name.trim() {
                    "MUSIC_U" if music_u.is_none() => music_u = Some(value.trim().to_string()),
                    "__csrf" if csrf.is_none() => csrf = Some(value.trim().to_string()),
                    _ => {}
                }
            }
        }
        let music_u = music_u.ok_or_else(|| {
            SmsLoginError::Account("Netease login response has no MUSIC_U".to_string())
        })?;
        Self::new(music_u, csrf)
    }

    fn cookie_fields(&self) -> String {
        let mut fields = format!("MUSIC_U={}", self.music_u);
        if let Some(csrf) = &self.csrf {
            fields.push_str(&format!("; __csrf={csrf}"));
        }
        fields
    }

    fn csrf(&self) -> &str {
        self.csrf.as_deref().unwrap_or("")
    }

    fn capture_response(&mut self, response: &ApiResponse) {
        for (name, value) in device::response_cookies(&response.headers) {
            match name.as_str() {
                "MUSIC_U" if valid_cookie(&value, 8 * 1024) => self.music_u = value,
                "__csrf" if valid_cookie(&value, 512) => self.csrf = Some(value),
                _ => {}
            }
        }
    }

    fn to_session(
        &self,
        account_id: &str,
        saved_at_ms: u64,
        origin: LoginOrigin,
    ) -> Result<AccountSession, SmsLoginError> {
        let mut session = AccountSession::new("netease", saved_at_ms, None)
            .map_err(|error| SmsLoginError::Session(error.to_string()))?;
        for (name, value) in [
            ("music_u", self.music_u.clone()),
            ("account_id", account_id.to_string()),
            ("login_origin", origin.as_str().to_string()),
            ("refresh_policy", "unverified".to_string()),
        ] {
            session
                .insert(name, value)
                .map_err(|error| SmsLoginError::Session(error.to_string()))?;
        }
        if let Some(csrf) = &self.csrf {
            session
                .insert("csrf", csrf)
                .map_err(|error| SmsLoginError::Session(error.to_string()))?;
        }
        Ok(session)
    }
}

impl fmt::Debug for AccountCandidate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountCandidate")
            .field("music_u", &"<redacted>")
            .field("csrf", &self.csrf.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Drop for AccountCandidate {
    fn drop(&mut self) {
        // SAFETY: these strings own their buffers and are not used afterwards.
        crate::security::wipe(unsafe { self.music_u.as_bytes_mut() });
        if let Some(csrf) = &mut self.csrf {
            // SAFETY: this string owns its buffer and is not used afterwards.
            crate::security::wipe(unsafe { csrf.as_bytes_mut() });
        }
    }
}

#[derive(Debug)]
pub(super) struct AccountValidation {
    pub response: ApiResponse,
    pub session: Option<AccountSession>,
}

pub(super) fn validate_login(
    store: &AccountSessionStore,
    mut candidate: AccountCandidate,
    origin: LoginOrigin,
) -> Result<AccountValidation, SmsLoginError> {
    let identity = device::load_or_create_identity(store)?;
    let client = device::http_client()?;
    let cookie = format!(
        "{}; {}",
        identity.account_cookie_header(),
        candidate.cookie_fields()
    );
    let response = device::post_account_weapi(
        &client,
        "/weapi/w/nuser/account/get",
        serde_json::json!({}),
        &cookie,
        candidate.csrf(),
    )?;
    let account_id = account_id(&response);
    let verified = response.body["code"].as_i64() == Some(200) && account_id.is_some();
    if !verified {
        return Ok(AccountValidation {
            response,
            session: None,
        });
    }
    candidate.capture_response(&response);
    let session = candidate.to_session(
        account_id.as_deref().expect("verified account ID"),
        now_ms(),
        origin,
    )?;
    Ok(AccountValidation {
        response,
        session: Some(session),
    })
}

fn account_id(response: &ApiResponse) -> Option<String> {
    let value = if response.body["account"]["id"].is_null() {
        &response.body["profile"]["userId"]
    } else {
        &response.body["account"]["id"]
    };
    let id = match value {
        serde_json::Value::Number(value) => value.to_string(),
        serde_json::Value::String(value) => value.clone(),
        _ => return None,
    };
    (!id.is_empty() && id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_digit())).then_some(id)
}

fn valid_cookie(value: &str, max_bytes: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_bytes
        && value
            .bytes()
            .all(|byte| (0x21..=0x7e).contains(&byte) && byte != b';')
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_candidate_redacts_secrets_and_persists_only_allowlisted_fields() {
        let candidate = AccountCandidate::new(
            "synthetic-music-u".to_string(),
            Some("synthetic-csrf".to_string()),
        )
        .expect("valid candidate");
        let session = candidate
            .to_session("123456", 1_000, LoginOrigin::Qr)
            .expect("serialize account");
        assert_eq!(session.field("music_u"), Some("synthetic-music-u"));
        assert_eq!(session.field("account_id"), Some("123456"));
        assert_eq!(session.field("login_origin"), Some("qr"));
        assert_eq!(session.field("refresh_policy"), Some("unverified"));
        assert!(session.field("music_a").is_none());
        let debug = format!("{candidate:?} {session:?}");
        assert!(!debug.contains("synthetic-music-u"));
        assert!(!debug.contains("synthetic-csrf"));
    }

    #[test]
    fn rejects_invalid_cookie_shapes() {
        assert!(AccountCandidate::new(String::new(), None).is_err());
        assert!(AccountCandidate::new("bad;cookie".to_string(), None).is_err());
        assert!(
            AccountCandidate::new("synthetic".to_string(), Some("bad\ncookie".to_string()))
                .is_err()
        );
    }

    #[test]
    fn account_id_requires_a_numeric_account_or_profile_id() {
        let mut response = ApiResponse {
            status: 200,
            headers: serde_json::json!({}),
            body: serde_json::json!({"account": {"id": 123456}}),
            latency_ms: 1,
        };
        assert_eq!(account_id(&response).as_deref(), Some("123456"));
        response.body = serde_json::json!({"profile": {"userId": "654321"}});
        assert_eq!(account_id(&response).as_deref(), Some("654321"));
        response.body = serde_json::json!({"profile": {"userId": "not-an-id"}});
        assert_eq!(account_id(&response), None);
    }

    #[test]
    fn extracts_only_account_cookies_from_login_response() {
        let response = ApiResponse {
            status: 200,
            headers: serde_json::json!({
                "set-cookie": ["MUSIC_A=anonymous-token; Path=/; HttpOnly"]
            }),
            body: serde_json::json!({
                "cookie": "MUSIC_U=synthetic-account; Path=/; __csrf=synthetic-csrf; Path=/"
            }),
            latency_ms: 1,
        };
        let candidate = AccountCandidate::from_login_response(&response).expect("account cookies");
        let session = candidate
            .to_session("123456", 1_000, LoginOrigin::Sms)
            .expect("serialize account");
        assert_eq!(session.field("music_u"), Some("synthetic-account"));
        assert_eq!(session.field("csrf"), Some("synthetic-csrf"));
        assert_eq!(session.field("login_origin"), Some("sms"));
        assert!(session.field("music_a").is_none());
    }
}
