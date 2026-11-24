use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const MAX_NATIVE_ID_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicSource {
    Netease,
    Qq,
}

impl MusicSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Netease => "netease",
            Self::Qq => "qq",
        }
    }
}

impl fmt::Display for MusicSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for MusicSource {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "netease" => Ok(Self::Netease),
            "qq" => Ok(Self::Qq),
            _ => Err("music source must be netease or qq".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceId {
    pub source: MusicSource,
    pub native_id: String,
}

impl SourceId {
    pub fn new(source: MusicSource, native_id: impl Into<String>) -> Result<Self, String> {
        let native_id = native_id.into();
        validate_native_id(&native_id)?;
        Ok(Self { source, native_id })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTrackId {
    pub source: MusicSource,
    pub native_id: String,
}

impl SourceTrackId {
    pub fn new(source: MusicSource, native_id: impl Into<String>) -> Result<Self, String> {
        let native_id = native_id.into();
        validate_native_id(&native_id)?;
        Ok(Self { source, native_id })
    }

    pub fn cache_key(&self, revision: &str) -> String {
        let input = format!("{}:{}:{revision}", self.source, self.native_id);
        format!("{:x}", Sha256::digest(input.as_bytes()))
    }
}

impl From<SourceTrackId> for SourceId {
    fn from(id: SourceTrackId) -> Self {
        Self {
            source: id.source,
            native_id: id.native_id,
        }
    }
}

impl fmt::Display for SourceTrackId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.source, self.native_id)
    }
}

fn validate_native_id(native_id: &str) -> Result<(), String> {
    if native_id.is_empty()
        || native_id.len() > MAX_NATIVE_ID_BYTES
        || !native_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(
            "native ID must contain 1 to 128 ASCII letters, digits, hyphens, or underscores"
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_track_id_serializes_as_a_source_scoped_reference() {
        let id = SourceTrackId::new(MusicSource::Netease, "123456").expect("valid track ID");
        let json = serde_json::to_string(&id).expect("serialize track ID");
        assert_eq!(json, r#"{"source":"netease","nativeId":"123456"}"#);
        assert_eq!(id.to_string(), "netease:123456");
        assert_eq!(
            id.cache_key("v1"),
            "9786a3675ae9f70c7d5652471b434331ec3a7e492dbd47a58368e8ccd01f95f2"
        );
        assert_ne!(
            id.cache_key("v1"),
            SourceTrackId::new(MusicSource::Qq, "123456")
                .expect("valid QQ ID")
                .cache_key("v1")
        );
    }

    #[test]
    fn rejects_ambiguous_sources_and_unsafe_native_ids() {
        assert!("other".parse::<MusicSource>().is_err());
        assert!(SourceTrackId::new(MusicSource::Qq, "").is_err());
        assert!(SourceTrackId::new(MusicSource::Qq, "../credential").is_err());
        assert!(SourceTrackId::new(MusicSource::Qq, "id with spaces").is_err());
        assert!(SourceId::new(MusicSource::Netease, "playlist_123").is_ok());
    }
}
