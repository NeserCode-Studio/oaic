use std::ops::Range;

use serde_json::Value;

use crate::{
    domain::{
        model::{
            Album, AlbumSummary, Artist, ArtistSummary, AudioQuality, Availability, Lyrics,
            PlayHistoryEntry, Playlist, PlaylistKind, QualityLevel, Track, UserProfile,
        },
        AppError, AppErrorKind, MusicSource, SourceId, SourceTrackId,
    },
    providers::{
        lyrics::parse_lyrics,
        media::{
            media_expiry_ms, media_protocol_error, quality_unavailable, MediaUrl, ResolvedMedia,
        },
        provider::TrackComment,
        AlbumDetail, ArtistDetail, Page, PageRequest, SearchKind, SearchResults, TrackComments,
        UserPlaylists,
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

pub(super) fn map_track_introduction(body: &Value) -> Option<String> {
    let text = body
        .pointer("/data/blocks")
        .and_then(Value::as_array)?
        .iter()
        .find_map(|block| {
            block
                .pointer("/rnData/blocks")
                .and_then(Value::as_array)?
                .iter()
                .find(|sub_block| {
                    sub_block.get("blockCode").and_then(Value::as_str)
                        == Some("wikiSubBlockSongInfoVo")
                })
                .and_then(|sub_block| sub_block.pointer("/blockInfo/desc"))
                .and_then(Value::as_str)
        })?
        .trim();
    (!text.is_empty()).then(|| text.to_string())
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
    let result_code = data["code"].as_i64().unwrap_or(200);
    if data["fee"].as_i64() == Some(1) && (result_code != 200 || data["url"].is_null()) {
        let mut error = AppError::new(
            AppErrorKind::Forbidden,
            "netease_vip_required",
            "Netease Music requires an account entitlement to play this track",
        )
        .with_provider(MusicSource::Netease);
        error.retryable = false;
        return Err(error);
    }
    if result_code != 200 {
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
        original: parse_lyrics(
            body.pointer("/lrc/lyric").and_then(Value::as_str),
            body.pointer("/yrc/lyric").and_then(Value::as_str),
            body.pointer("/klyric/lyric").and_then(Value::as_str),
        ),
        translation: parse_lyrics(
            body.pointer("/tlyric/lyric").and_then(Value::as_str),
            body.pointer("/ytlrc/lyric").and_then(Value::as_str),
            None,
        ),
        romanization: parse_lyrics(
            body.pointer("/romalrc/lyric").and_then(Value::as_str),
            body.pointer("/yromalrc/lyric").and_then(Value::as_str),
            None,
        ),
    }
}

pub(super) fn map_track_comments(
    body: &Value,
    track_id: SourceTrackId,
    page: PageRequest,
) -> Result<TrackComments, AppError> {
    let values = body
        .get("comments")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("track comments are missing"))?;
    let items = map_array_slice(values, map_track_comment)?;
    let total = optional_u64(body.get("total"));
    let mut comments = Page::new(items, page, total);
    if let Some(has_more) = body.get("more").and_then(Value::as_bool) {
        comments.has_more = has_more;
    }
    Ok(TrackComments { track_id, comments })
}

fn map_track_comment(value: &Value) -> Result<TrackComment, AppError> {
    Ok(TrackComment {
        id: native_id(value.get("commentId"))?,
        author_name: value
            .pointer("/user/nickname")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or_default()
            .to_string(),
        avatar_url: image_url(value.get("user").unwrap_or(&Value::Null), &["avatarUrl"]),
        content: required_string(value.get("content"), "comment content")?.to_string(),
        liked_count: value
            .get("likedCount")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        published_at_ms: optional_u64(value.get("time")),
    })
}

pub(super) fn map_user_profile(body: &Value) -> Result<UserProfile, AppError> {
    let profile = body.get("profile").unwrap_or(body);
    let id = if profile.get("userId").is_some() {
        native_id(profile.get("userId"))?
    } else {
        native_id(body.pointer("/account/id"))?
    };
    let nickname = profile
        .get("nickname")
        .or_else(|| body.pointer("/account/userName"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| protocol_error("user nickname is missing"))?;
    Ok(UserProfile {
        id: SourceId::new(MusicSource::Netease, id)
            .map_err(|_| protocol_error("user ID is invalid"))?,
        nickname: nickname.to_string(),
        avatar_url: image_url(profile, &["avatarUrl"]),
        signature: optional_string(profile.get("signature")),
        level: optional_u32(body.get("level")),
        listen_songs: optional_u32(body.get("listenSongs")),
        following_count: optional_u32(profile.get("follows")),
        follower_count: optional_u32(profile.get("followeds")),
        playlist_count: optional_u32(profile.get("playlistCount")),
        vip_type: profile
            .get("vipType")
            .or_else(|| body.pointer("/account/vipType"))
            .and_then(Value::as_i64),
        vip_level: optional_u32(profile.get("vipLevel").or_else(|| body.get("vipLevel"))),
        vip_experience: optional_u64(
            profile
                .get("vipExperience")
                .or_else(|| body.get("vipExperience")),
        ),
    })
}

pub(super) fn merge_user_vip_info(mut profile: UserProfile, body: &Value) -> UserProfile {
    let data = body.get("data").unwrap_or(body);
    if let Some(level) = optional_u32(data.get("redVipLevel").or_else(|| data.get("level"))) {
        profile.vip_level = Some(level);
    }
    if let Some(experience) = optional_u64(
        data.get("redVipLevelScore")
            .or_else(|| data.get("levelScore")),
    ) {
        profile.vip_experience = Some(experience);
    }
    profile
}

pub(super) fn map_user_playlists(
    body: &Value,
    page: PageRequest,
    user_id: &str,
) -> Result<UserPlaylists, AppError> {
    let values = body
        .get("playlist")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("user playlists are missing"))?;
    let favorite_playlist_id = values
        .iter()
        .find(|value| value.get("specialType").and_then(Value::as_u64) == Some(5))
        .map(source_id)
        .transpose()?;
    let total = body.get("total").and_then(Value::as_u64);
    let mut playlists = Vec::new();
    for value in page_slice(values, page) {
        let mut playlist = map_playlist(value)?;
        let owner_id = value
            .get("userId")
            .or_else(|| value.pointer("/creator/userId"))
            .map(|value| native_id(Some(value)))
            .transpose()?;
        playlist.kind = if owner_id.as_deref() == Some(user_id) {
            PlaylistKind::Owned
        } else {
            PlaylistKind::Subscribed
        };
        playlists.push(playlist);
    }
    let mut playlists = Page::new(playlists, page, total);
    if let Some(has_more) = body.get("more").and_then(Value::as_bool) {
        playlists.has_more = has_more;
    }
    Ok(UserPlaylists {
        playlists,
        favorite_playlist_id,
    })
}

pub(super) fn map_favorite_playlist_id(body: &Value) -> Result<SourceId, AppError> {
    body.get("playlist")
        .and_then(Value::as_array)
        .and_then(|values| {
            values
                .iter()
                .find(|value| value.get("specialType").and_then(Value::as_u64) == Some(5))
        })
        .map(source_id)
        .transpose()?
        .ok_or_else(|| {
            AppError::new(
                AppErrorKind::NotFound,
                "netease_favorites_missing",
                "Netease Music did not return the liked-songs playlist",
            )
            .with_provider(MusicSource::Netease)
        })
}

pub(super) fn map_play_history(
    body: &Value,
    page: PageRequest,
) -> Result<Page<PlayHistoryEntry>, AppError> {
    let values = body
        .get("weekData")
        .and_then(Value::as_array)
        .or_else(|| body.get("allData").and_then(Value::as_array))
        .ok_or_else(|| history_protocol_error("netease_history_missing"))?;
    let total = values.len() as u64;
    let mut items = Vec::new();
    for value in page_slice(values, page) {
        let track = map_track(
            value
                .get("song")
                .ok_or_else(|| history_protocol_error("netease_history_track_missing"))?,
        )
        .map_err(|_| history_protocol_error("netease_history_track_invalid"))?;
        items.push(PlayHistoryEntry {
            track,
            play_count: value
                .get("playCount")
                .and_then(Value::as_u64)
                .and_then(|count| u32::try_from(count).ok())
                .unwrap_or_default(),
            played_at_ms: value
                .get("playedAt")
                .or_else(|| value.get("playTime"))
                .and_then(Value::as_u64),
        });
    }
    Ok(Page::new(items, page, Some(total)))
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
        introduction: None,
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

fn optional_u32(value: Option<&Value>) -> Option<u32> {
    optional_u64(value).and_then(|value| u32::try_from(value).ok())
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

fn history_protocol_error(code: &str) -> AppError {
    AppError::new(
        AppErrorKind::Protocol,
        code,
        "Netease Music returned an unsupported play-history response",
    )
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
    fn maps_vip_media_rejection_to_a_stable_error() {
        let body = json!({
            "data": [{ "code": -110, "url": null, "fee": 1, "br": 0 }]
        });
        let id = SourceTrackId::new(MusicSource::Netease, "167691").expect("track ID");
        let error = map_media_resolution(&body, id, QualityLevel::Lossless)
            .expect_err("VIP media must not be treated as a transport failure");
        assert_eq!(error.code, "netease_vip_required");
        assert_eq!(error.kind, AppErrorKind::Forbidden);
        assert!(!error.retryable);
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
    fn prefers_yrc_and_yrc_translation_when_available() {
        let body = json!({
            "lrc": { "lyric": "[00:01.00]Fallback" },
            "yrc": { "lyric": "[1000,1000](0,200,0)你(200,300,0)好" },
            "ytlrc": { "lyric": "[1000,1000](0,1000,0)Hello" },
            "tlyric": { "lyric": "[00:01.00]Old translation" },
            "yromalrc": { "lyric": "[1000,1000](0,1000,0)Ni hao" },
            "romalrc": { "lyric": "" }
        });
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let lyrics = map_lyrics(&body, id);

        assert_eq!(lyrics.original[0].text, "你好");
        assert_eq!(lyrics.original[0].words.len(), 2);
        assert_eq!(lyrics.translation[0].text, "Hello");
        assert_eq!(lyrics.romanization[0].text, "Ni hao");
    }

    #[test]
    fn maps_track_comments_with_total_and_pagination() {
        let body = json!({
            "code": 200,
            "total": 42,
            "more": true,
            "comments": [{
                "commentId": 9001,
                "content": "A useful comment",
                "likedCount": 12,
                "time": 1_700_000_000_000_u64,
                "user": {
                    "nickname": "Listener",
                    "avatarUrl": "https://p1.music.126.net/avatar.jpg"
                }
            }]
        });
        let id = SourceTrackId::new(MusicSource::Netease, "123").expect("track ID");
        let result =
            map_track_comments(&body, id, PageRequest::default()).expect("map track comments");

        assert_eq!(result.comments.total, Some(42));
        assert!(result.comments.has_more);
        assert_eq!(result.comments.items[0].id, "9001");
        assert_eq!(result.comments.items[0].author_name, "Listener");
        assert_eq!(result.comments.items[0].liked_count, 12);
        assert_eq!(
            result.comments.items[0].published_at_ms,
            Some(1_700_000_000_000)
        );
    }

    #[test]
    fn maps_song_wiki_introduction() {
        let body = json!({
            "code": 200,
            "data": {
                "blocks": [{
                    "rnData": {
                        "blocks": [
                            {
                                "blockCode": "wikiSubBlockCoverVo",
                                "blockInfo": { "desc": "cover metadata" }
                            },
                            {
                                "blockCode": "wikiSubBlockSongInfoVo",
                                "blockInfo": {
                                    "desc": "  这首歌记录了温柔与疗愈的力量。  "
                                }
                            }
                        ]
                    }
                }]
            }
        });

        assert_eq!(
            map_track_introduction(&body).as_deref(),
            Some("这首歌记录了温柔与疗愈的力量。")
        );
        assert_eq!(map_track_introduction(&json!({ "data": {} })), None);
    }

    #[test]
    fn rejects_missing_or_invalid_required_fields() {
        assert!(map_track_detail(&json!({ "songs": [] })).is_err());
        assert!(map_track(&json!({ "id": "../bad", "name": "Track" })).is_err());
        assert!(map_playlist_summary(&json!({})).is_err());
        assert!(map_track_comments(
            &json!({ "code": 200 }),
            SourceTrackId::new(MusicSource::Netease, "123").expect("track ID"),
            PageRequest::default()
        )
        .is_err());
    }

    #[test]
    fn maps_account_profile_without_exposing_session_material() {
        let profile = map_user_profile(&json!({
            "code": 200,
            "level": 8,
            "listenSongs": 1234,
            "account": { "id": 123, "userName": "Account" },
            "profile": {
                "userId": 123,
                "nickname": "Listener",
                "avatarUrl": "https://p1.music.126.net/avatar.jpg",
                "signature": "Notes",
                "follows": 12,
                "followeds": 34,
                "playlistCount": 5,
                "vipType": 11,
                "vipLevel": 6,
                "vipExperience": 4200
            }
        }))
        .expect("map user profile");
        assert_eq!(profile.id.native_id, "123");
        assert_eq!(profile.nickname, "Listener");
        assert_eq!(
            profile.avatar_url.as_deref(),
            Some("https://p1.music.126.net/avatar.jpg")
        );
        assert_eq!(profile.signature.as_deref(), Some("Notes"));
        assert_eq!(profile.level, Some(8));
        assert_eq!(profile.listen_songs, Some(1234));
        assert_eq!(profile.following_count, Some(12));
        assert_eq!(profile.follower_count, Some(34));
        assert_eq!(profile.playlist_count, Some(5));
        assert_eq!(profile.vip_type, Some(11));
        assert_eq!(profile.vip_level, Some(6));
        assert_eq!(profile.vip_experience, Some(4200));
    }

    #[test]
    fn merges_vip_membership_details_without_replacing_identity() {
        let profile = map_user_profile(&json!({
            "account": { "id": 123, "userName": "Account", "vipType": 11 },
            "profile": { "nickname": "Listener" }
        }))
        .expect("map base profile");
        let profile = merge_user_vip_info(
            profile,
            &json!({
                "code": 200,
                "data": { "redVipLevel": 7, "redVipLevelScore": 5678 }
            }),
        );
        assert_eq!(profile.id.native_id, "123");
        assert_eq!(profile.nickname, "Listener");
        assert_eq!(profile.vip_type, Some(11));
        assert_eq!(profile.vip_level, Some(7));
        assert_eq!(profile.vip_experience, Some(5678));
    }

    #[test]
    fn maps_owned_subscribed_and_liked_playlists() {
        let body = json!({
            "code": 200,
            "more": true,
            "playlist": [
                {
                    "id": 1,
                    "name": "Owned",
                    "userId": 123,
                    "creator": { "userId": 123, "nickname": "Listener" },
                    "trackCount": 10
                },
                {
                    "id": 2,
                    "name": "Liked",
                    "specialType": 5,
                    "userId": 123,
                    "creator": { "userId": 123, "nickname": "Listener" }
                },
                {
                    "id": 3,
                    "name": "Subscribed",
                    "userId": 456,
                    "creator": { "userId": 456, "nickname": "Other" }
                }
            ]
        });
        let result =
            map_user_playlists(&body, PageRequest::new(1, 2).expect("page request"), "123")
                .expect("map user playlists");
        assert_eq!(result.playlists.items.len(), 2);
        assert_eq!(result.playlists.items[0].kind, PlaylistKind::Owned);
        assert_eq!(result.playlists.items[1].kind, PlaylistKind::Owned);
        assert_eq!(
            result.favorite_playlist_id.expect("liked ID").native_id,
            "2"
        );
        assert!(result.playlists.has_more);
        let second =
            map_user_playlists(&body, PageRequest::new(2, 2).expect("page request"), "123")
                .expect("map second page");
        assert_eq!(second.playlists.items[0].kind, PlaylistKind::Subscribed);
        assert_eq!(
            map_favorite_playlist_id(&body)
                .expect("favorite playlist")
                .native_id,
            "2"
        );
        assert!(map_favorite_playlist_id(&json!({ "playlist": [] })).is_err());
    }

    #[test]
    fn maps_and_paginates_play_history_with_counts() {
        let first = detail_track();
        let mut second = detail_track();
        second["id"] = json!(456);
        second["name"] = json!("Second");
        let history = map_play_history(
            &json!({
                "code": 200,
                "allData": [
                    { "song": first, "playCount": 12 },
                    { "song": second, "playCount": 3, "playedAt": 1000 }
                ]
            }),
            PageRequest::new(2, 1).expect("page request"),
        )
        .expect("map play history");
        assert_eq!(history.total, Some(2));
        assert!(!history.has_more);
        assert_eq!(history.items.len(), 1);
        assert_eq!(history.items[0].track.id.native_id, "456");
        assert_eq!(history.items[0].track.availability, Availability::VipOnly);
        assert_eq!(history.items[0].play_count, 3);
        assert_eq!(history.items[0].played_at_ms, Some(1000));
    }

    #[test]
    fn recent_play_history_reads_week_data_before_all_data() {
        let mut recent = detail_track();
        recent["id"] = json!(456);
        recent["name"] = json!("Recent");
        let history = map_play_history(
            &json!({
                "code": 200,
                "allData": null,
                "weekData": [{ "song": recent, "playCount": 2 }]
            }),
            PageRequest::default(),
        )
        .expect("map recent play history");
        assert_eq!(history.total, Some(1));
        assert_eq!(history.items[0].track.id.native_id, "456");
        assert_eq!(history.items[0].track.title, "Recent");
        assert_eq!(history.items[0].play_count, 2);

        let fallback = map_play_history(
            &json!({
                "code": 200,
                "weekData": null,
                "allData": [{ "song": detail_track(), "playCount": 8 }]
            }),
            PageRequest::default(),
        )
        .expect("fall back when recent history is null");
        assert_eq!(fallback.items[0].track.id.native_id, "123");
        assert_eq!(fallback.items[0].play_count, 8);

        let error = map_play_history(
            &json!({ "code": 200, "allData": null, "weekData": null }),
            PageRequest::default(),
        )
        .expect_err("missing history arrays");
        assert_eq!(error.code, "netease_history_missing");
    }
}
