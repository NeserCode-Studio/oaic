use serde_json::{Map, Value};

pub const REDACTION_VERSION: u32 = 3;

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
        || key == "authst"
        || key == "qm_keyst"
        || key == "qqmusic_key"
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
    redact_inline_secrets(value)
}

fn redact_inline_secrets(value: &str) -> String {
    const KEYS: [&str; 10] = [
        "set-cookie",
        "cookie",
        "authorization",
        "access_token",
        "refresh_token",
        "password",
        "captcha",
        "smscode",
        "verifycode",
        "phone",
    ];
    let lowercase = value.to_ascii_lowercase();
    let mut output = String::with_capacity(value.len());
    let mut cursor = 0;
    let mut search_from = 0;
    while search_from < value.len() {
        let mut matched = None;
        for (index, _) in lowercase[search_from..].char_indices() {
            let index = search_from + index;
            if index > 0
                && !matches!(
                    lowercase.as_bytes()[index - 1],
                    b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'{' | b'[' | b'(' | b','
                )
            {
                continue;
            }
            for key in KEYS {
                if !lowercase[index..].starts_with(key) {
                    continue;
                }
                let mut separator = index + key.len();
                while lowercase.as_bytes().get(separator) == Some(&b' ') {
                    separator += 1;
                }
                if !matches!(lowercase.as_bytes().get(separator), Some(b':' | b'=')) {
                    continue;
                }
                separator += 1;
                while lowercase.as_bytes().get(separator) == Some(&b' ') {
                    separator += 1;
                }
                let kind = redaction_kind(key).unwrap_or("credential");
                matched = Some((separator, kind));
                break;
            }
            if matched.is_some() {
                break;
            }
        }
        let Some((value_start, kind)) = matched else {
            break;
        };
        output.push_str(&value[cursor..value_start]);
        output.push_str(&redacted(kind));
        let value_end = value[value_start..]
            .find(['\r', '\n', ';', ',', '&'])
            .map(|offset| value_start + offset)
            .unwrap_or(value.len());
        cursor = value_end;
        search_from = value_end;
    }
    output.push_str(&value[cursor..]);
    output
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
                "authst": "music-secret",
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
        assert_eq!(value["data"]["authst"], json!("<redacted:credential>"));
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

    #[test]
    fn redacts_inline_headers_and_assignments() {
        let redacted = redact_text(
            "request failed Cookie: synthetic-secret\nauthorization = Bearer synthetic-token",
        );
        assert!(!redacted.contains("synthetic-secret"));
        assert!(!redacted.contains("synthetic-token"));
        assert!(redacted.contains("<redacted:cookie>"));
        assert!(redacted.contains("<redacted:authorization>"));
        assert_eq!(redact_text("elapsed: 12ms"), "elapsed: 12ms");
    }
}
