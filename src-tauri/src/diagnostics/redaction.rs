use serde_json::{Map, Value};

pub const REDACTION_VERSION: u32 = 2;

pub fn redaction_kind(key: &str) -> Option<&'static str> {
    let key = key.to_ascii_lowercase();

    if key.contains("cookie") {
        return Some("cookie");
    }
    if key == "authorization" || key.contains("accesstoken") {
        return Some("authorization");
    }
    if key.contains("password") || key.contains("secret") {
        return Some("credential");
    }
    if key == "musickey"
        || key == "refreshkey"
        || key == "refresh_key"
        || key == "qm_keyst"
        || key == "p_lskey"
    {
        return Some("credential");
    }
    if key.contains("token") {
        return Some("token");
    }
    if key.contains("captcha") || key.contains("smscode") || key.contains("verifycode") {
        return Some("sms-code");
    }
    if key.contains("phone") || key.contains("mobile") {
        return Some("phone");
    }
    if key.contains("vkey") {
        return Some("vkey");
    }
    if key == "key"
        || key.contains("unikey")
        || key.contains("qrkey")
        || key.contains("codekey")
        || key.contains("qrcode")
    {
        return Some("qr-token");
    }
    if key == "sign" || key.contains("signature") || key.contains("signstr") {
        return Some("signature");
    }
    if key.contains("session") {
        return Some("session");
    }

    None
}

pub fn redact_string(key: &str, value: &str) -> String {
    if let Some(kind) = redaction_kind(key) {
        return redacted(kind);
    }

    if value.starts_with("http://") || value.starts_with("https://") {
        return redact_url(value);
    }

    if looks_like_phone_number(value) {
        return redacted("phone");
    }

    value.to_string()
}

pub fn redact_text(value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        return redact_url(value);
    }
    if looks_like_phone_number(value) {
        return redacted("phone");
    }
    value.to_string()
}

pub fn redact_url(value: &str) -> String {
    match value.find('?') {
        Some(index) => format!("{}?<redacted:query>", &value[..index]),
        None => value.to_string(),
    }
}

pub fn redact_json(value: &mut Value) {
    match value {
        Value::Object(map) => redact_map(map),
        Value::Array(items) => {
            for item in items {
                redact_json(item);
            }
        }
        _ => {}
    }
}

fn redact_map(map: &mut Map<String, Value>) {
    let keys: Vec<String> = map.keys().cloned().collect();

    for key in keys {
        let kind = redaction_kind(&key);
        let Some(current) = map.get_mut(&key) else {
            continue;
        };

        if let Some(kind) = kind {
            *current = Value::String(redacted(kind));
            continue;
        }

        if let Value::String(text) = current {
            *text = redact_string(&key, text);
        } else {
            redact_json(current);
        }
    }
}

fn looks_like_phone_number(value: &str) -> bool {
    let digits = value.chars().filter(|c| c.is_ascii_digit()).count();
    digits >= 7 && digits == value.chars().count()
}

fn redacted(kind: &str) -> String {
    format!("<redacted:{}>", kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_sensitive_keys_at_any_depth() {
        let mut value = json!({
            "Set-Cookie": "MUSIC_U=secret",
            "data": {
                "phone": "13800138000",
                "captcha": "1234",
                "unikey": "qr-secret",
                "musickey": "music-secret",
                "refresh_key": "refresh-secret",
                "musickeyCreateTime": 123,
                "needRefreshKeyIn": 456,
                "name": "safe"
            }
        });

        redact_json(&mut value);

        assert_eq!(value["Set-Cookie"], json!("<redacted:cookie>"));
        assert_eq!(value["data"]["phone"], json!("<redacted:phone>"));
        assert_eq!(value["data"]["captcha"], json!("<redacted:sms-code>"));
        assert_eq!(value["data"]["unikey"], json!("<redacted:qr-token>"));
        assert_eq!(value["data"]["musickey"], json!("<redacted:credential>"));
        assert_eq!(value["data"]["refresh_key"], json!("<redacted:credential>"));
        assert_eq!(value["data"]["musickeyCreateTime"], json!(123));
        assert_eq!(value["data"]["needRefreshKeyIn"], json!(456));
        assert_eq!(value["data"]["name"], json!("safe"));
    }

    #[test]
    fn redacts_url_query() {
        assert_eq!(
            redact_string("url", "https://example.com/a.mp3?sign=abc&vkey=def"),
            "https://example.com/a.mp3?<redacted:query>"
        );
    }
}
