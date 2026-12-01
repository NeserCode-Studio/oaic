use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde_json::Value;

use crate::{
    domain::{
        model::{
            Album, AlbumSummary, Artist, ArtistSummary, AudioQuality, Availability, Lyrics,
            Playlist, PlaylistKind, QualityLevel, Track,
        },
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        lyrics::{parse_lrc, parse_lyrics},
        media::{
            media_expiry_ms, media_protocol_error, quality_unavailable, MediaUrl, ResolvedMedia,
        },
        AlbumDetail, ArtistDetail, Page, PageRequest, PlaylistDetail, SearchKind, SearchResults,
    },
};

const FALLBACK_MEDIA_DOMAIN: &str = "https://isure.stream.qqmusic.qq.com/";

pub(super) fn map_search(
    body: &Value,
    kind: SearchKind,
    page: PageRequest,
) -> Result<SearchResults, AppError> {
    match kind {
        SearchKind::Track => {
            let data = body.get("data").ok_or_else(|| {
                protocol_error("qq_search_data_missing", "search data is missing")
            })?;
            let result = data
                .get("song")
                .filter(|value| value.is_object())
                .ok_or_else(|| {
                    protocol_error("qq_track_search_missing", "track search result is missing")
                })?;
            let items = map_array(result.get("list"), map_track)?;
            let total = result.get("totalnum").and_then(Value::as_u64);
            Ok(SearchResults::Tracks(Page::new(items, page, total)))
        }
        SearchKind::Artist | SearchKind::Album | SearchKind::Playlist => Err(protocol_error(
            "provider_capability_unsupported",
            "QQ Music category search is not supported by the verified protocol",
        )),
    }
}

pub(super) fn map_track_detail(body: &Value) -> Result<Track, AppError> {
    let mut track = map_track(
        body.pointer("/songinfo/data/track_info")
            .ok_or_else(|| protocol_error("qq_protocol_error", "track detail is missing"))?,
    )?;
    track.introduction = track_introduction(body);
    Ok(track)
}

pub(super) fn map_media_resolution(
    body: &Value,
    track_id: SourceTrackId,
    requested_quality: QualityLevel,
) -> Result<ResolvedMedia, AppError> {
    let info = body
        .pointer("/req_0/data/midurlinfo")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| {
            media_protocol_error(
                MusicSource::Qq,
                "qq_media_info_missing",
                "QQ Music media info is missing",
            )
        })?;
    let result = info["result"].as_i64().unwrap_or_default();
    if result != 0 {
        if result == 104_003 && requested_quality != QualityLevel::Standard {
            return Err(quality_unavailable(MusicSource::Qq));
        }
        let kind = if result == 104_003 {
            AppErrorKind::Forbidden
        } else {
            AppErrorKind::Protocol
        };
        let code = if result == 104_003 {
            "qq_media_access_denied".to_string()
        } else {
            format!("qq_media_result_{result}")
        };
        let mut error = AppError::new(kind, code, "QQ Music rejected the media request")
            .with_provider(MusicSource::Qq);
        error.retryable = false;
        return Err(error);
    }
    let Some(path) = info["purl"].as_str().filter(|value| !value.is_empty()) else {
        return Err(quality_unavailable(MusicSource::Qq));
    };
    let url = if path.starts_with("https://") || path.starts_with("http://") {
        MediaUrl::parse(MusicSource::Qq, path)?
    } else {
        MediaUrl::parse(MusicSource::Qq, &format!("{}{path}", media_domain(body)))?
    };
    let filename = info["filename"].as_str().unwrap_or_default();
    let (level, format, bitrate) = if filename.starts_with("F000") {
        (QualityLevel::Lossless, "flac", None)
    } else if filename.starts_with("M800") {
        (QualityLevel::High, "mp3", Some(320))
    } else {
        (QualityLevel::Standard, "mp3", Some(128))
    };
    let expires_at_ms = media_expiry_ms(
        body.pointer("/req_0/data/expiration")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
    )?;
    Ok(ResolvedMedia {
        track_id,
        url,
        quality: crate::domain::model::AudioQuality {
            level,
            format: Some(format.to_string()),
            bitrate_kbps: bitrate,
            sample_rate_hz: None,
            channels: None,
        },
        requested_quality,
        attempted_qualities: Vec::new(),
        expires_at_ms,
        size_bytes: None,
    })
}

fn media_domain(body: &Value) -> &str {
    let domains = body.pointer("/req_0/data/sip").and_then(Value::as_array);
    domains
        .and_then(|domains| {
            domains
                .iter()
                .filter_map(Value::as_str)
                .find(|domain| !domain.starts_with("http://ws"))
        })
        .or_else(|| domains.and_then(|domains| domains.iter().find_map(Value::as_str)))
        .unwrap_or(FALLBACK_MEDIA_DOMAIN)
}

pub(super) fn map_artist_detail(body: &Value, page: PageRequest) -> Result<ArtistDetail, AppError> {
    let data = body
        .pointer("/singer/data")
        .ok_or_else(|| protocol_error("qq_protocol_error", "artist detail is missing"))?;
    let artist = map_artist(
        data.get("singer_info")
            .ok_or_else(|| protocol_error("qq_protocol_error", "artist identity is missing"))?,
    )?;
    let artist = Artist {
        biography: data
            .get("singer_brief")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        ..artist
    };
    let items = map_array(data.get("songlist"), map_track)?;
    let total = data.get("total_song").and_then(Value::as_u64);
    Ok(ArtistDetail {
        artist,
        tracks: Page::new(items, page, total),
    })
}

pub(super) fn map_album_detail(body: &Value, page: PageRequest) -> Result<AlbumDetail, AppError> {
    let data = body
        .get("data")
        .ok_or_else(|| protocol_error("qq_protocol_error", "album detail is missing"))?;
    let album = map_album(data)?;
    let songs = data
        .get("list")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total = data
        .get("total_song_num")
        .or_else(|| data.get("total"))
        .and_then(Value::as_u64)
        .unwrap_or(songs.len() as u64);
    let start = usize::try_from(page.offset())
        .unwrap_or(usize::MAX)
        .min(songs.len());
    let end = start.saturating_add(page.limit as usize).min(songs.len());
    let items = songs[start..end]
        .iter()
        .map(map_track)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(AlbumDetail {
        album,
        tracks: Page::new(items, page, Some(total)),
    })
}

pub(super) fn map_playlist_detail(
    body: &Value,
    page: PageRequest,
) -> Result<PlaylistDetail, AppError> {
    let data = body
        .get("cdlist")
        .and_then(Value::as_array)
        .and_then(|playlists| playlists.first())
        .ok_or_else(|| {
            protocol_error(
                "qq_empty_playlist_detail",
                "QQ Music returned no playlist detail",
            )
        })?;
    let playlist = map_playlist(data)?;
    let songs = data
        .get("songlist")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total = data
        .get("songnum")
        .and_then(Value::as_u64)
        .unwrap_or(songs.len() as u64);
    let start = usize::try_from(page.offset())
        .unwrap_or(usize::MAX)
        .min(songs.len());
    let end = start.saturating_add(page.limit as usize).min(songs.len());
    let items = songs[start..end]
        .iter()
        .map(map_track)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PlaylistDetail {
        playlist,
        tracks: Page::new(items, page, Some(total)),
    })
}

pub(super) fn map_lyrics(body: &Value, track_id: SourceTrackId) -> Result<Lyrics, AppError> {
    let original = decode_lyric(body.get("lyric"))?;
    Ok(Lyrics {
        track_id,
        original: parse_lyrics(original.as_deref(), None, None),
        translation: parse_lrc(decode_lyric(body.get("trans"))?.as_deref()),
        romanization: parse_lrc(decode_lyric(body.get("roma"))?.as_deref()),
    })
}

fn map_track(value: &Value) -> Result<Track, AppError> {
    let album = if value.get("album").is_some_and(Value::is_object) {
        Some(map_album_summary(&value["album"])?)
    } else if has_any(value, &["albummid", "albumMID", "albumid", "albumID"]) {
        Some(map_album_summary(value)?)
    } else {
        None
    };
    Ok(Track {
        id: SourceTrackId::new(
            MusicSource::Qq,
            native_id(value, &["songmid", "mid", "songid", "id"])?,
        )
        .map_err(|_| protocol_error("qq_protocol_error", "track ID is invalid"))?,
        title: required_text(value, &["name", "title", "songname"], "track name")?.to_string(),
        artists: map_array(value.get("singer"), map_artist_summary)?,
        album,
        duration_ms: value
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or_default()
            .saturating_mul(1_000),
        qualities: map_qualities(value),
        availability: map_availability(value),
        introduction: None,
    })
}

fn track_introduction(body: &Value) -> Option<String> {
    let sections = body
        .pointer("/songinfo/data/info/intro/content")
        .and_then(Value::as_array)?;
    let text = sections
        .iter()
        .filter_map(|section| section.get("value").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}

fn map_artist_summary(value: &Value) -> Result<ArtistSummary, AppError> {
    Ok(ArtistSummary {
        id: source_id(value, &["mid", "singermid", "singerMID", "id", "singerid"])?,
        name: required_text(value, &["name", "singerName", "title"], "artist name")?.to_string(),
    })
}

fn map_album_summary(value: &Value) -> Result<AlbumSummary, AppError> {
    let mid = native_id(value, &["albummid", "albumMID", "mid"])?;
    Ok(AlbumSummary {
        id: SourceId::new(MusicSource::Qq, mid.clone())
            .map_err(|_| protocol_error("qq_protocol_error", "album ID is invalid"))?,
        name: required_text(
            value,
            &["albumname", "albumName", "name", "title"],
            "album name",
        )?
        .to_string(),
        cover_url: Some(cover_url(&mid)),
    })
}

fn map_artist(value: &Value) -> Result<Artist, AppError> {
    Ok(Artist {
        id: source_id(
            value,
            &[
                "singermid",
                "singerMID",
                "mid",
                "singerid",
                "singerID",
                "id",
            ],
        )?,
        name: required_text(value, &["singerName", "name", "title"], "artist name")?.to_string(),
        avatar_url: text(value, &["avatar", "picurl", "pic", "singerPic"]).map(str::to_string),
        biography: text(value, &["singer_brief", "briefDesc", "desc"]).map(str::to_string),
    })
}

fn map_album(value: &Value) -> Result<Album, AppError> {
    let summary = map_album_summary(value)?;
    Ok(Album {
        id: summary.id,
        name: summary.name,
        cover_url: summary.cover_url,
        release_date: text(value, &["aDate", "time_public", "publicTime", "pubtime"])
            .map(str::to_string),
        track_count: value
            .get("total_song_num")
            .or_else(|| value.get("total"))
            .or_else(|| value.get("songnum"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()),
    })
}

fn map_playlist(value: &Value) -> Result<Playlist, AppError> {
    Ok(Playlist {
        id: source_id(value, &["disstid", "id"])?,
        name: required_text(value, &["dissname", "name"], "playlist name")?.to_string(),
        cover_url: text(value, &["logo", "picurl", "cover"]).map(str::to_string),
        owner_name: text(value, &["nickname", "nick"])
            .or_else(|| value.pointer("/creator/nickname").and_then(Value::as_str))
            .map(str::to_string),
        track_count: value
            .get("songnum")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()),
        kind: PlaylistKind::Public,
    })
}

fn map_qualities(value: &Value) -> Vec<AudioQuality> {
    let file = value.get("file").unwrap_or(value);
    let mut qualities = Vec::new();
    for (fields, level, format, bitrate) in [
        (
            &["size128", "size_128mp3"][..],
            QualityLevel::Standard,
            "mp3",
            128,
        ),
        (
            &["size320", "size_320mp3"][..],
            QualityLevel::High,
            "mp3",
            320,
        ),
    ] {
        if fields
            .iter()
            .any(|field| file.get(*field).and_then(Value::as_u64).unwrap_or_default() > 0)
        {
            qualities.push(AudioQuality {
                level,
                format: Some(format.to_string()),
                bitrate_kbps: Some(bitrate),
                sample_rate_hz: None,
                channels: None,
            });
        }
    }
    let flac = nonzero(file, &["sizeflac", "size_flac"]);
    let ape = nonzero(file, &["sizeape", "size_ape"]);
    if flac || ape {
        qualities.push(AudioQuality {
            level: QualityLevel::Lossless,
            format: Some(if flac { "flac" } else { "ape" }.to_string()),
            bitrate_kbps: None,
            sample_rate_hz: None,
            channels: None,
        });
    }
    if nonzero(file, &["size_hires"]) {
        qualities.push(AudioQuality {
            level: QualityLevel::HiRes,
            format: None,
            bitrate_kbps: None,
            sample_rate_hz: file
                .get("hires_sample")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok()),
            channels: None,
        });
    }
    qualities
}

fn map_availability(value: &Value) -> Availability {
    let pay = value.get("pay").unwrap_or(value);
    let Some(vip) = pay
        .get("payplay")
        .or_else(|| pay.get("pay_play"))
        .or_else(|| pay.get("pay_status"))
        .and_then(Value::as_i64)
    else {
        return Availability::Unknown;
    };
    let paid_album = pay
        .get("payalbum")
        .or_else(|| pay.get("price_album"))
        .and_then(Value::as_i64)
        .unwrap_or_default();
    if vip != 0 {
        Availability::VipOnly
    } else if paid_album != 0 {
        Availability::Unavailable
    } else {
        Availability::Available
    }
}

fn decode_lyric(value: Option<&Value>) -> Result<Option<String>, AppError> {
    let Some(encoded) = value.and_then(Value::as_str) else {
        return Ok(None);
    };
    if encoded.is_empty() {
        return Ok(None);
    }
    let decoded = BASE64_STANDARD
        .decode(encoded)
        .map_err(|_| protocol_error("qq_invalid_lyric", "QQ Music lyric is not valid Base64"))?;
    let text = String::from_utf8(decoded)
        .map_err(|_| protocol_error("qq_invalid_lyric", "QQ Music lyric is not UTF-8"))?;
    Ok(Some(text))
}

fn source_id(value: &Value, fields: &[&str]) -> Result<SourceId, AppError> {
    SourceId::new(MusicSource::Qq, native_id(value, fields)?)
        .map_err(|_| protocol_error("qq_protocol_error", "source ID is invalid"))
}

fn native_id(value: &Value, fields: &[&str]) -> Result<String, AppError> {
    for field in fields {
        match value.get(*field) {
            Some(Value::String(id)) if !id.is_empty() => return Ok(id.clone()),
            Some(Value::Number(id)) => return Ok(id.to_string()),
            _ => {}
        }
    }
    Err(protocol_error("qq_protocol_error", "source ID is missing"))
}

fn required_text<'a>(value: &'a Value, fields: &[&str], label: &str) -> Result<&'a str, AppError> {
    text(value, fields)
        .ok_or_else(|| protocol_error("qq_protocol_error", format!("{label} is missing")))
}

fn text<'a>(value: &'a Value, fields: &[&str]) -> Option<&'a str> {
    fields
        .iter()
        .find_map(|field| value.get(*field).and_then(Value::as_str))
        .filter(|value| !value.is_empty())
}

fn has_any(value: &Value, fields: &[&str]) -> bool {
    fields.iter().any(|field| value.get(*field).is_some())
}

fn nonzero(value: &Value, fields: &[&str]) -> bool {
    fields.iter().any(|field| {
        value
            .get(*field)
            .and_then(Value::as_u64)
            .unwrap_or_default()
            > 0
    })
}

fn map_array<T>(
    value: Option<&Value>,
    mapper: fn(&Value) -> Result<T, AppError>,
) -> Result<Vec<T>, AppError> {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(mapper)
        .collect()
}

fn cover_url(mid: &str) -> String {
    format!("https://y.gtimg.cn/music/photo_new/T002R300x300M000{mid}.jpg?max_age=2592000")
}

fn protocol_error(code: &'static str, message: impl Into<String>) -> AppError {
    AppError::new(AppErrorKind::Protocol, code, message).with_provider(MusicSource::Qq)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn search_track() -> Value {
        json!({
            "songid": 123,
            "songmid": "track_mid",
            "songname": "Track",
            "singer": [{ "id": 10, "mid": "artist_mid", "name": "Artist" }],
            "albummid": "album_mid",
            "albumname": "Album",
            "interval": 245,
            "size128": 1000,
            "size320": 3000,
            "sizeflac": 9000,
            "pay": { "payplay": 1, "payalbum": 0 }
        })
    }

    #[test]
    fn maps_search_track_identity_cover_and_quality() {
        let body = json!({ "data": { "song": { "list": [search_track()], "totalnum": 1 } } });
        let SearchResults::Tracks(page) =
            map_search(&body, SearchKind::Track, PageRequest::default()).expect("map search")
        else {
            panic!("expected tracks");
        };
        let track = &page.items[0];
        assert_eq!(track.id.to_string(), "qq:track_mid");
        assert_eq!(track.duration_ms, 245_000);
        assert_eq!(track.qualities.len(), 3);
        assert_eq!(track.availability, Availability::VipOnly);
        assert!(track
            .album
            .as_ref()
            .and_then(|album| album.cover_url.as_deref())
            .is_some_and(|url| url.contains("album_mid")));
    }

    #[test]
    fn missing_qq_playback_permissions_are_not_reported_as_available() {
        let mut track = search_track();
        track["pay"] = json!({ "payalbum": 0 });
        assert_eq!(
            map_track(&track).expect("map track").availability,
            Availability::Unknown
        );
    }

    #[test]
    fn rejects_unsupported_category_search_instead_of_mapping_aggregate_results() {
        let aggregate = json!({ "data": {
            "song": { "list": [search_track()], "totalnum": 1 },
            "zhida": { "zhida_singer": {
                "singerMID": "artist_mid",
                "singerName": "Artist",
                "hotalbum": [{ "albumMID": "album_mid", "albumName": "Album" }]
            } }
        } });
        for kind in [SearchKind::Artist, SearchKind::Album, SearchKind::Playlist] {
            let error = map_search(&aggregate, kind, PageRequest::default())
                .expect_err("aggregate content is not a paged category search");
            assert_eq!(error.code, "provider_capability_unsupported");
            assert!(!error.retryable);
        }
    }

    #[test]
    fn reports_specific_track_search_protocol_errors() {
        let missing_data = map_search(&json!({}), SearchKind::Track, PageRequest::default())
            .expect_err("search data is required");
        assert_eq!(missing_data.code, "qq_search_data_missing");

        let missing_tracks = map_search(
            &json!({ "data": { "zhida": {} } }),
            SearchKind::Track,
            PageRequest::default(),
        )
        .expect_err("track search results are required");
        assert_eq!(missing_tracks.code, "qq_track_search_missing");
    }

    #[test]
    fn maps_track_info_and_hires_metadata() {
        let mut track = search_track();
        track["mid"] = json!("track_mid");
        track["name"] = json!("Track detail");
        track["file"] = json!({
            "size_128mp3": 1000,
            "size_flac": 5000,
            "size_hires": 9000,
            "hires_sample": 96000
        });
        let body = json!({ "songinfo": { "data": {
            "track_info": track,
            "info": { "intro": { "content": [
                { "value": "First paragraph" },
                { "value": " Second paragraph " }
            ] } }
        } } });
        let track = map_track_detail(&body).expect("map track detail");
        assert_eq!(track.title, "Track detail");
        assert_eq!(
            track.introduction.as_deref(),
            Some("First paragraph\n\nSecond paragraph")
        );
        assert!(track
            .qualities
            .iter()
            .any(|quality| quality.level == QualityLevel::HiRes
                && quality.sample_rate_hz == Some(96000)));
    }

    #[test]
    fn maps_artist_and_album_details() {
        let artist = map_artist_detail(
            &json!({ "singer": { "data": {
                "singer_info": { "mid": "artist_mid", "name": "Artist" },
                "singer_brief": "Biography",
                "songlist": [search_track()],
                "total_song": 100
            } } }),
            PageRequest::default(),
        )
        .expect("map artist");
        assert_eq!(artist.artist.biography.as_deref(), Some("Biography"));
        assert!(artist.tracks.has_more);

        let album = map_album_detail(
            &json!({ "data": {
                "mid": "album_mid",
                "name": "Album",
                "aDate": "2026-01-02",
                "total_song_num": 1,
                "list": [search_track()]
            } }),
            PageRequest::default(),
        )
        .expect("map album");
        assert_eq!(album.album.release_date.as_deref(), Some("2026-01-02"));
        assert_eq!(album.tracks.items.len(), 1);
    }

    #[test]
    fn maps_playlists_and_rejects_empty_payloads() {
        let body = json!({ "cdlist": [{
            "disstid": 30,
            "dissname": "Playlist",
            "nickname": "Owner",
            "logo": "https://example.com/playlist.jpg",
            "songnum": 1,
            "songlist": [search_track()]
        }] });
        let playlist = map_playlist_detail(&body, PageRequest::default()).expect("map playlist");
        assert_eq!(playlist.playlist.id.native_id, "30");
        assert_eq!(playlist.playlist.owner_name.as_deref(), Some("Owner"));
        let error = map_playlist_detail(
            &json!({ "code": 0, "subcode": 1, "msg": "no detail" }),
            PageRequest::default(),
        )
        .expect_err("empty playlist must fail");
        assert_eq!(error.code, "qq_empty_playlist_detail");
    }

    #[test]
    fn decodes_original_and_translated_lyrics() {
        let body = json!({
            "lyric": BASE64_STANDARD.encode("[00:01.02]Original"),
            "trans": BASE64_STANDARD.encode("[00:01.02]Translation")
        });
        let id = SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID");
        let lyrics = map_lyrics(&body, id).expect("decode lyrics");
        assert_eq!(lyrics.original[0].position_ms, Some(1_020));
        assert_eq!(lyrics.translation[0].text, "Translation");
        assert!(map_lyrics(
            &json!({ "lyric": "not base64!" }),
            SourceTrackId::new(MusicSource::Qq, "track_mid").expect("ID")
        )
        .is_err());
    }

    #[test]
    fn decodes_enhanced_lrc_word_timings() {
        let body = json!({
            "lyric": BASE64_STANDARD.encode(
                "[00:01.00]<00:01.00>Hello <00:01.50>world<00:02.00>\n[00:03.00]Next"
            )
        });
        let lyrics = map_lyrics(
            &body,
            SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID"),
        )
        .expect("decode enhanced lyrics");

        assert_eq!(lyrics.original[0].words.len(), 2);
        assert_eq!(lyrics.original[0].words[0].duration_ms, Some(500));
        assert_eq!(lyrics.original[0].words[1].position_ms, 1_500);
    }

    #[test]
    fn uses_the_verified_cdn_fallback_when_sip_is_empty() {
        let body = json!({
            "req_0": {
                "data": {
                    "expiration": 120,
                    "sip": [],
                    "midurlinfo": [{
                        "result": 0,
                        "filename": "M500track_mid.mp3",
                        "purl": "media.mp3?sign=synthetic"
                    }]
                }
            }
        });
        let id = SourceTrackId::new(MusicSource::Qq, "track_mid").expect("track ID");
        let media =
            map_media_resolution(&body, id, QualityLevel::Standard).expect("map media without sip");
        assert_eq!(
            media.url.as_str(),
            "https://isure.stream.qqmusic.qq.com/media.mp3?sign=synthetic"
        );
    }
}
