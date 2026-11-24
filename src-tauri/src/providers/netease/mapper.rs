use std::ops::Range;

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
        lyrics::parse_lrc,
        media::{
            media_expiry_ms, media_protocol_error, quality_unavailable, MediaUrl, ResolvedMedia,
        },
        AlbumDetail, ArtistDetail, Page, PageRequest, SearchKind, SearchResults,
    },
};

pub(super) fn map_search(
    body: &Value,
    kind: SearchKind,
    page: PageRequest,
) -> Result<SearchResults, AppError> {
    let result = body
        .get("result")
        .ok_or_else(|| protocol_error("search result is missing"))?;
    match kind {
        SearchKind::Track => {
            let items = map_array(result.get("songs"), map_track)?;
            let total = optional_u64(result.get("songCount"));
            Ok(SearchResults::Tracks(Page::new(items, page, total)))
        }
        SearchKind::Artist => {
            let items = map_array(result.get("artists"), map_artist)?;
            let total = optional_u64(result.get("artistCount"));
            Ok(SearchResults::Artists(Page::new(items, page, total)))
        }
        SearchKind::Album => {
            let items = map_array(result.get("albums"), map_album)?;
            let total = optional_u64(result.get("albumCount"));
            Ok(SearchResults::Albums(Page::new(items, page, total)))
        }
        SearchKind::Playlist => {
            let items = map_array(result.get("playlists"), map_playlist)?;
            let total = optional_u64(result.get("playlistCount"));
            Ok(SearchResults::Playlists(Page::new(items, page, total)))
        }
    }
}

pub(super) fn map_track_detail(body: &Value) -> Result<Track, AppError> {
    body.get("songs")
        .and_then(Value::as_array)
        .and_then(|songs| songs.first())
        .ok_or_else(|| protocol_error("track detail is missing"))
        .and_then(map_track)
}

pub(super) fn map_media_resolution(
    body: &Value,
    track_id: SourceTrackId,
    requested_quality: QualityLevel,
) -> Result<ResolvedMedia, AppError> {
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| {
            media_protocol_error(
                MusicSource::Netease,
                "netease_media_missing",
                "media result is missing",
            )
        })?;
    if data["code"].as_i64().unwrap_or(200) != 200 {
        return Err(media_protocol_error(
            MusicSource::Netease,
            "netease_media_unavailable",
            "Netease Music did not return a playable media result",
        ));
    }
    let Some(url) = data["url"].as_str().filter(|value| !value.is_empty()) else {
        return Err(quality_unavailable(MusicSource::Netease));
    };
    let url = MediaUrl::parse(MusicSource::Netease, url)?;
    let bitrate = data["br"].as_u64().unwrap_or_default();
    let level = if bitrate >= 900_000 {
        QualityLevel::Lossless
    } else if bitrate >= 320_000 {
        QualityLevel::High
    } else {
        QualityLevel::Standard
    };
    let expires_at_ms = media_expiry_ms(data["expi"].as_u64().unwrap_or_default())?;
    Ok(ResolvedMedia {
        track_id,
        url,
        quality: crate::domain::model::AudioQuality {
            level,
            format: data["type"].as_str().map(str::to_string),
            bitrate_kbps: u32::try_from(bitrate / 1_000).ok(),
            sample_rate_hz: data["sr"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok()),
            channels: None,
        },
        requested_quality,
        attempted_qualities: Vec::new(),
        expires_at_ms,
        size_bytes: data["size"].as_u64(),
    })
}

pub(super) fn map_track_details(body: &Value) -> Result<Vec<Track>, AppError> {
    map_array(body.get("songs"), map_track)
}

pub(super) fn map_artist_detail(body: &Value, page: PageRequest) -> Result<ArtistDetail, AppError> {
    let artist = map_artist(
        body.get("artist")
            .ok_or_else(|| protocol_error("artist detail is missing"))?,
    )?;
    let songs = body
        .get("hotSongs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total = songs.len() as u64;
    let tracks = map_array_slice(page_slice(songs, page), map_track)?;
    Ok(ArtistDetail {
        artist,
        tracks: Page::new(tracks, page, Some(total)),
    })
}

pub(super) fn map_album_detail(body: &Value, page: PageRequest) -> Result<AlbumDetail, AppError> {
    let album = map_album(
        body.get("album")
            .ok_or_else(|| protocol_error("album detail is missing"))?,
    )?;
    let songs = body
        .get("songs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total = songs.len() as u64;
    let tracks = map_array_slice(page_slice(songs, page), map_track)?;
    Ok(AlbumDetail {
        album,
        tracks: Page::new(tracks, page, Some(total)),
    })
}

pub(super) fn map_playlist_summary(body: &Value) -> Result<Playlist, AppError> {
    map_playlist(
        body.get("playlist")
            .ok_or_else(|| protocol_error("playlist detail is missing"))?,
    )
}

pub(super) fn map_playlist_track_page(
    body: &Value,
    page: PageRequest,
) -> Result<(Vec<String>, u64), AppError> {
    let playlist = body
        .get("playlist")
        .ok_or_else(|| protocol_error("playlist detail is missing"))?;
    let track_ids = playlist
        .get("trackIds")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total = playlist
        .get("trackCount")
        .and_then(Value::as_u64)
        .unwrap_or(track_ids.len() as u64);
    let ids = page_slice(track_ids, page)
        .iter()
        .map(|track| native_id(track.get("id")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((ids, total))
}

pub(super) fn map_lyrics(body: &Value, track_id: SourceTrackId) -> Lyrics {
    Lyrics {
        track_id,
        original: parse_lrc(body.pointer("/lrc/lyric").and_then(Value::as_str)),
        translation: parse_lrc(body.pointer("/tlyric/lyric").and_then(Value::as_str)),
        romanization: parse_lrc(body.pointer("/romalrc/lyric").and_then(Value::as_str)),
    }
}

fn map_track(value: &Value) -> Result<Track, AppError> {
    let artists = value
        .get("ar")
        .or_else(|| value.get("artists"))
        .ok_or_else(|| protocol_error("track artists are missing"))?;
    let album_value = value.get("al").or_else(|| value.get("album"));
    let album = album_value
        .filter(|value| !value.is_null())
        .map(map_album_summary)
        .transpose()?;
    Ok(Track {
        id: SourceTrackId::new(MusicSource::Netease, native_id(value.get("id"))?)
            .map_err(|_| protocol_error("track ID is invalid"))?,
        title: required_string(value.get("name"), "track name")?.to_string(),
        artists: map_array(Some(artists), map_artist_summary)?,
        album,
        duration_ms: value
            .get("dt")
            .or_else(|| value.get("duration"))
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        qualities: map_qualities(value),
        availability: map_availability(value),
    })
}

fn map_artist_summary(value: &Value) -> Result<ArtistSummary, AppError> {
    Ok(ArtistSummary {
        id: source_id(value)?,
        name: required_string(value.get("name"), "artist name")?.to_string(),
    })
}

fn map_album_summary(value: &Value) -> Result<AlbumSummary, AppError> {
    Ok(AlbumSummary {
        id: source_id(value)?,
        name: required_string(value.get("name"), "album name")?.to_string(),
        cover_url: image_url(value, &["picUrl", "blurPicUrl"]),
    })
}

fn map_artist(value: &Value) -> Result<Artist, AppError> {
    Ok(Artist {
        id: source_id(value)?,
        name: required_string(value.get("name"), "artist name")?.to_string(),
        avatar_url: image_url(value, &["avatar", "cover", "picUrl", "img1v1Url"]),
        biography: optional_string(value.get("briefDesc")),
    })
}

fn map_album(value: &Value) -> Result<Album, AppError> {
    Ok(Album {
        id: source_id(value)?,
        name: required_string(value.get("name"), "album name")?.to_string(),
        cover_url: image_url(value, &["picUrl", "blurPicUrl"]),
        release_date: value
            .get("publishTime")
            .and_then(Value::as_u64)
            .map(timestamp_to_date),
        track_count: value
            .get("size")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()),
    })
}

fn map_playlist(value: &Value) -> Result<Playlist, AppError> {
    Ok(Playlist {
        id: source_id(value)?,
        name: required_string(value.get("name"), "playlist name")?.to_string(),
        cover_url: image_url(value, &["coverImgUrl", "cover"]),
        owner_name: value
            .pointer("/creator/nickname")
            .and_then(Value::as_str)
            .map(str::to_string),
        track_count: value
            .get("trackCount")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok()),
        kind: PlaylistKind::Public,
    })
}

fn map_qualities(value: &Value) -> Vec<AudioQuality> {
    [
        ("l", QualityLevel::Standard),
        ("h", QualityLevel::High),
        ("sq", QualityLevel::Lossless),
        ("hr", QualityLevel::HiRes),
    ]
    .into_iter()
    .filter_map(|(field, level)| {
        let quality = if level == QualityLevel::High && value.get("h").is_none() {
            value.get("m")?
        } else {
            value.get(field)?
        };
        if quality.is_null() {
            return None;
        }
        Some(AudioQuality {
            level,
            format: None,
            bitrate_kbps: quality
                .get("br")
                .and_then(Value::as_u64)
                .map(|bitrate| (bitrate / 1_000) as u32),
            sample_rate_hz: quality
                .get("sr")
                .and_then(Value::as_u64)
                .and_then(|sample_rate| u32::try_from(sample_rate).ok()),
            channels: None,
        })
    })
    .collect()
}

fn map_availability(value: &Value) -> Availability {
    if value.get("resourceState").and_then(Value::as_bool) == Some(false) {
        return Availability::Unavailable;
    }
    if !value.get("noCopyrightRcmd").is_none_or(Value::is_null) {
        return Availability::CopyrightBlocked;
    }
    if value
        .get("st")
        .or_else(|| value.get("status"))
        .and_then(Value::as_i64)
        .is_some_and(|status| status < 0)
    {
        return Availability::Unavailable;
    }
    match value.get("fee").and_then(Value::as_i64) {
        Some(1) => Availability::VipOnly,
        Some(4) => Availability::Unavailable,
        _ => Availability::Available,
    }
}

fn timestamp_to_date(timestamp_ms: u64) -> String {
    let days = (timestamp_ms / 86_400_000) as i64;
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn source_id(value: &Value) -> Result<SourceId, AppError> {
    SourceId::new(MusicSource::Netease, native_id(value.get("id"))?)
        .map_err(|_| protocol_error("source ID is invalid"))
}

fn native_id(value: Option<&Value>) -> Result<String, AppError> {
    match value {
        Some(Value::Number(value)) => Ok(value.to_string()),
        Some(Value::String(value))
            if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            Ok(value.clone())
        }
        _ => Err(protocol_error("numeric source ID is missing")),
    }
}

fn required_string<'a>(value: Option<&'a Value>, field: &str) -> Result<&'a str, AppError> {
    value
        .and_then(Value::as_str)
        .ok_or_else(|| protocol_error(format!("{field} is missing")))
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn optional_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(Value::as_u64)
}

fn image_url(value: &Value, fields: &[&str]) -> Option<String> {
    fields
        .iter()
        .find_map(|field| optional_string(value.get(*field)))
}

fn map_array<T>(
    value: Option<&Value>,
    mapper: fn(&Value) -> Result<T, AppError>,
) -> Result<Vec<T>, AppError> {
    let values = value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    map_array_slice(values, mapper)
}

fn map_array_slice<T>(
    values: &[Value],
    mapper: fn(&Value) -> Result<T, AppError>,
) -> Result<Vec<T>, AppError> {
    values.iter().map(mapper).collect()
}

fn page_slice(values: &[Value], page: PageRequest) -> &[Value] {
    let Range { start, end } = page_range(values.len(), page);
    &values[start..end]
}

fn page_range(length: usize, page: PageRequest) -> Range<usize> {
    let start = usize::try_from(page.offset())
        .unwrap_or(usize::MAX)
        .min(length);
    let end = start.saturating_add(page.limit as usize).min(length);
    start..end
}

fn protocol_error(message: impl Into<String>) -> AppError {
    AppError::new(AppErrorKind::Protocol, "netease_protocol_error", message)
        .with_provider(MusicSource::Netease)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn detail_track() -> Value {
        json!({
            "id": 123,
            "name": "Track",
            "ar": [{ "id": 10, "name": "Artist" }],
            "al": { "id": 20, "name": "Album", "picUrl": "https://example.com/album.jpg" },
            "dt": 245000,
            "fee": 1,
            "st": 0,
            "l": { "br": 128000, "sr": 44100 },
            "h": { "br": 320000, "sr": 44100 },
            "sq": { "br": 900000, "sr": 48000 }
        })
    }

    #[test]
    fn maps_search_track_shape_without_losing_source_identity() {
        let body = json!({
            "code": 200,
            "result": {
                "songCount": 1,
                "songs": [{
                    "id": 123,
                    "name": "Search track",
                    "artists": [{ "id": 10, "name": "Artist" }],
                    "album": { "id": 20, "name": "Album" },
                    "duration": 123456,
                    "fee": 0,
                    "status": 0
                }]
            }
        });
        let SearchResults::Tracks(page) =
            map_search(&body, SearchKind::Track, PageRequest::default())
                .expect("map search results")
        else {
            panic!("expected track results");
        };
        assert_eq!(page.total, Some(1));
        assert_eq!(page.items[0].id.to_string(), "netease:123");
        assert_eq!(page.items[0].duration_ms, 123456);
        assert_eq!(page.items[0].artists[0].id.native_id, "10");
        assert_eq!(page.items[0].availability, Availability::Available);
    }

    #[test]
    fn maps_cloudsearch_track_cover() {
        let body = json!({
            "code": 200,
            "result": {
                "songCount": 1,
                "songs": [{
                    "id": 123,
                    "name": "Cloudsearch track",
                    "ar": [{ "id": 10, "name": "Artist" }],
                    "al": {
                        "id": 20,
                        "name": "Album",
                        "picUrl": "https://p1.music.126.net/album.jpg"
                    },
                    "dt": 123456
                }]
            }
        });
        let SearchResults::Tracks(page) =
            map_search(&body, SearchKind::Track, PageRequest::default())
                .expect("map cloudsearch results")
        else {
            panic!("expected track results");
        };
        assert_eq!(
            page.items[0]
                .album
                .as_ref()
                .and_then(|album| album.cover_url.as_deref()),
            Some("https://p1.music.126.net/album.jpg")
        );
    }

    #[test]
    fn maps_detail_quality_and_account_restrictions() {
        let body = json!({ "songs": [detail_track()] });
        let track = map_track_detail(&body).expect("map track detail");
        assert_eq!(track.qualities.len(), 3);
        assert_eq!(track.qualities[0].level, QualityLevel::Standard);
        assert_eq!(track.qualities[1].bitrate_kbps, Some(320));
        assert_eq!(track.qualities[2].level, QualityLevel::Lossless);
        assert_eq!(track.availability, Availability::VipOnly);
        assert_eq!(
            track.album.expect("album").cover_url.as_deref(),
            Some("https://example.com/album.jpg")
        );
    }

    #[test]
    fn maps_and_paginates_album_and_artist_details() {
        let album = map_album_detail(
            &json!({
                "album": {
                    "id": 20,
                    "name": "Album",
                    "picUrl": "https://example.com/album.jpg",
                    "publishTime": 0,
                    "size": 1
                },
                "songs": [detail_track()]
            }),
            PageRequest::default(),
        )
        .expect("map album");
        assert_eq!(album.album.release_date.as_deref(), Some("1970-01-01"));
        assert_eq!(album.tracks.total, Some(1));

        let artist = map_artist_detail(
            &json!({
                "artist": {
                    "id": 10,
                    "name": "Artist",
                    "picUrl": "https://example.com/artist.jpg",
                    "briefDesc": "Biography"
                },
                "hotSongs": [detail_track()]
            }),
            PageRequest::default(),
        )
        .expect("map artist");
        assert_eq!(artist.artist.biography.as_deref(), Some("Biography"));
        assert_eq!(artist.tracks.items.len(), 1);
    }

    #[test]
    fn extracts_only_the_requested_playlist_track_page() {
        let body = json!({
            "playlist": {
                "id": 30,
                "name": "Playlist",
                "coverImgUrl": "https://example.com/playlist.jpg",
                "creator": { "nickname": "Owner" },
                "trackCount": 3,
                "trackIds": [{ "id": 1 }, { "id": 2 }, { "id": 3 }]
            }
        });
        let playlist = map_playlist_summary(&body).expect("map playlist");
        assert_eq!(playlist.owner_name.as_deref(), Some("Owner"));
        let (ids, total) =
            map_playlist_track_page(&body, PageRequest::new(2, 2).expect("valid page"))
                .expect("map track IDs");
        assert_eq!(ids, vec!["3"]);
        assert_eq!(total, 3);
    }

    #[test]
    fn parses_translation_and_multiple_lrc_timestamps() {
        let body = json!({
            "lrc": { "lyric": "[ti:ignored]\n[00:01.02][00:02.500]First\nuntimed" },
            "tlyric": { "lyric": "[00:01.02]Translation" },
            "romalrc": { "lyric": "" }
        });
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let lyrics = map_lyrics(&body, id);
        assert_eq!(lyrics.original.len(), 3);
        assert_eq!(lyrics.original[0].position_ms, Some(1_020));
        assert_eq!(lyrics.original[1].position_ms, Some(2_500));
        assert_eq!(lyrics.original[2].position_ms, None);
        assert_eq!(lyrics.translation[0].text, "Translation");
        assert!(lyrics.romanization.is_empty());
    }

    #[test]
    fn rejects_missing_or_invalid_required_fields() {
        assert!(map_track_detail(&json!({ "songs": [] })).is_err());
        assert!(map_track(&json!({ "id": "../bad", "name": "Track" })).is_err());
        assert!(map_playlist_summary(&json!({})).is_err());
    }
}
