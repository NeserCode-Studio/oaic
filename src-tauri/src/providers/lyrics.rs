use std::collections::HashSet;

use serde_json::Value;

use crate::domain::{
    model::{LyricLine, LyricLink, LyricLinkKind, LyricSegment, LyricWord},
    MusicSource, SourceId,
};

const INTERLUDE_GAP_THRESHOLD_MS: u64 = 12_000;
const INTERLUDE_BREATHING_ROOM_MS: u64 = 1_000;
const INTERLUDE_MIN_DISPLAY_MS: u64 = 4_000;
const INTERLUDE_HINT_TEXT: &str = "● ● ●";

#[derive(Debug, Clone)]
struct RawWord {
    position_ms: u64,
    duration_ms: Option<u64>,
    text: String,
}

#[derive(Debug, Clone)]
struct RawSegment {
    text: String,
    link: Option<SourceId>,
}

#[derive(Debug, Clone)]
struct RawLine {
    position_ms: Option<u64>,
    duration_ms: Option<u64>,
    text: String,
    words: Vec<RawWord>,
    segments: Vec<RawSegment>,
}

pub(crate) fn parse_lyrics(
    lrc: Option<&str>,
    yrc: Option<&str>,
    karaoke_lrc: Option<&str>,
) -> Vec<LyricLine> {
    let lrc_lines = parse_lrc_raw(lrc);
    let karaoke_lines = parse_lrc_raw(karaoke_lrc);
    let yrc_lines = parse_yrc_raw(yrc.unwrap_or_default());
    let mut metadata = Vec::new();
    for lines in [&lrc_lines, &karaoke_lines, &yrc_lines] {
        append_metadata_lines(&mut metadata, lines);
    }

    let mut selected = if raw_has_word_timings(&yrc_lines) {
        yrc_lines
    } else if raw_has_word_timings(&karaoke_lines) {
        karaoke_lines
    } else {
        lrc_lines
    };

    merge_metadata_lines(&mut selected, metadata);
    finalize_lines(insert_interlude_hints(selected))
}

pub(crate) fn parse_lrc(value: Option<&str>) -> Vec<LyricLine> {
    finalize_lines(parse_lrc_raw(value))
}

fn parse_lrc_raw(value: Option<&str>) -> Vec<RawLine> {
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return Vec::new();
    };
    let offset_ms = parse_offset(value);
    let mut raw_lines = Vec::new();

    for raw_line in value.lines() {
        let raw_line = raw_line.trim();
        if raw_line.is_empty() {
            continue;
        }
        if let Some(line) = parse_json_metadata_line(raw_line, offset_ms) {
            raw_lines.push(line);
            continue;
        }
        if looks_like_json_metadata(raw_line) {
            continue;
        }
        let mut rest = raw_line;
        let mut positions = Vec::new();
        while let Some(timestamp) = rest.strip_prefix('[') {
            let Some(end) = timestamp.find(']') else {
                break;
            };
            let Some(position) = parse_timestamp(&timestamp[..end]) else {
                break;
            };
            positions.push(position);
            rest = &timestamp[end + 1..];
        }
        if positions.is_empty() {
            if !raw_line.starts_with('[') {
                raw_lines.push(RawLine {
                    position_ms: None,
                    duration_ms: None,
                    text: raw_line.to_string(),
                    words: Vec::new(),
                    segments: Vec::new(),
                });
            }
            continue;
        }

        let (text, words) = parse_enhanced_text(rest.trim(), positions[0]);
        if text.is_empty() && words.is_empty() {
            continue;
        }
        let anchor = positions[0];
        for position_ms in positions {
            let delta = i64::try_from(position_ms)
                .ok()
                .zip(i64::try_from(anchor).ok())
                .map(|(position, anchor)| position.saturating_sub(anchor))
                .unwrap_or_default();
            raw_lines.push(RawLine {
                position_ms: Some(shift_position(position_ms, offset_ms)),
                duration_ms: None,
                text: text.clone(),
                words: words
                    .iter()
                    .cloned()
                    .map(|mut word| {
                        word.position_ms =
                            shift_position(shift_signed(word.position_ms, delta), offset_ms);
                        word
                    })
                    .collect(),
                segments: Vec::new(),
            });
        }
    }

    raw_lines
}

fn parse_yrc_raw(value: &str) -> Vec<RawLine> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    let offset_ms = parse_offset(value);
    let mut raw_lines = Vec::new();
    for raw_line in value.lines() {
        let raw_line = raw_line.trim();
        if raw_line.is_empty() {
            continue;
        }
        if let Some(line) = parse_json_metadata_line(raw_line, offset_ms) {
            raw_lines.push(line);
            continue;
        }
        if looks_like_json_metadata(raw_line) {
            continue;
        }
        let Some(body) = raw_line.strip_prefix('[') else {
            continue;
        };
        let Some(end) = body.find(']') else {
            continue;
        };
        let Some((start, duration)) = body[..end].split_once(',') else {
            continue;
        };
        let (Ok(start), Ok(duration)) =
            (start.trim().parse::<u64>(), duration.trim().parse::<u64>())
        else {
            continue;
        };
        let (text, words) = parse_yrc_words(&body[end + 1..], start);
        if text.is_empty() && words.is_empty() {
            continue;
        }
        raw_lines.push(RawLine {
            position_ms: Some(shift_position(start, offset_ms)),
            duration_ms: Some(duration),
            text,
            words: words
                .into_iter()
                .map(|mut word| {
                    word.position_ms = shift_position(word.position_ms, offset_ms);
                    word
                })
                .collect(),
            segments: Vec::new(),
        });
    }
    raw_lines
}

fn parse_json_metadata_line(raw_line: &str, offset_ms: i64) -> Option<RawLine> {
    if !raw_line.starts_with('{') {
        return None;
    }
    let value = serde_json::from_str::<Value>(raw_line).ok()?;
    let parts = value.get("c")?.as_array()?;
    let mut segments = Vec::new();
    for part in parts {
        let Some(text) = part.get("tx").and_then(Value::as_str) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let link = part
            .get("or")
            .and_then(Value::as_str)
            .and_then(parse_netease_artist_link);
        segments.push(RawSegment {
            text: text.to_string(),
            link,
        });
    }
    let text = segments
        .iter()
        .map(|segment| segment.text.as_str())
        .collect::<String>()
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }
    let position_ms = value
        .get("t")
        .and_then(json_u64)
        .map(|position| shift_position(position, offset_ms));
    Some(RawLine {
        position_ms,
        duration_ms: None,
        text,
        words: Vec::new(),
        segments,
    })
}

fn looks_like_json_metadata(raw_line: &str) -> bool {
    raw_line.starts_with('{') && raw_line.contains("\"c\"") && raw_line.contains("\"tx\"")
}

fn json_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse::<u64>().ok())
}

fn parse_netease_artist_link(value: &str) -> Option<SourceId> {
    let query = value.trim().strip_prefix("orpheus://nm/artist/home?")?;
    let native_id = query.split('&').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key == "id" && !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(value)
    })?;
    SourceId::new(MusicSource::Netease, native_id).ok()
}

fn raw_has_word_timings(lines: &[RawLine]) -> bool {
    lines.iter().any(|line| !line.words.is_empty())
}

fn append_metadata_lines(target: &mut Vec<RawLine>, lines: &[RawLine]) {
    target.extend(
        lines
            .iter()
            .filter(|line| !line.segments.is_empty())
            .cloned(),
    );
}

fn merge_metadata_lines(target: &mut Vec<RawLine>, metadata: Vec<RawLine>) {
    let mut seen = target
        .iter()
        .filter(|line| !line.segments.is_empty())
        .map(|line| (line.position_ms, line.text.clone()))
        .collect::<HashSet<_>>();
    for line in metadata {
        if seen.insert((line.position_ms, line.text.clone())) {
            target.push(line);
        }
    }
}

fn parse_enhanced_text(input: &str, line_start: u64) -> (String, Vec<RawWord>) {
    let mut tags = Vec::new();
    let mut cursor = 0;
    while let Some(open_offset) = input[cursor..].find('<') {
        let open = cursor + open_offset;
        let Some(close_offset) = input[open + 1..].find('>') else {
            break;
        };
        let close = open + 1 + close_offset;
        if let Some(position) = parse_timestamp(&input[open + 1..close]) {
            tags.push((open, close, position));
        }
        cursor = close + 1;
    }
    if tags.is_empty() {
        return (input.trim().to_string(), Vec::new());
    }

    let mut text = String::new();
    let mut words = Vec::new();
    let prefix = &input[..tags[0].0];
    text.push_str(prefix);
    if !prefix.trim().is_empty() {
        words.push(RawWord {
            position_ms: line_start,
            duration_ms: tags[0]
                .2
                .checked_sub(line_start)
                .filter(|duration| *duration > 0),
            text: prefix.to_string(),
        });
    }

    for (index, (_, close, position)) in tags.iter().enumerate() {
        let end = tags
            .get(index + 1)
            .map(|(start, _, _)| *start)
            .unwrap_or(input.len());
        let segment = &input[close + 1..end];
        text.push_str(segment);
        if segment.trim().is_empty() {
            continue;
        }
        words.push(RawWord {
            position_ms: *position,
            duration_ms: tags
                .get(index + 1)
                .and_then(|(_, _, next)| next.checked_sub(*position))
                .filter(|duration| *duration > 0),
            text: segment.to_string(),
        });
    }

    (text.trim().to_string(), words)
}

fn parse_yrc_words(input: &str, line_start: u64) -> (String, Vec<RawWord>) {
    let mut parsed = Vec::new();
    let mut cursor = 0;
    while let Some(open_offset) = input[cursor..].find('(') {
        let open = cursor + open_offset;
        let Some(close_offset) = input[open + 1..].find(')') else {
            break;
        };
        let close = open + 1 + close_offset;
        let mut parts = input[open + 1..close].split(',');
        let Some(offset_ms) = parts
            .next()
            .and_then(|value| value.trim().parse::<u64>().ok())
        else {
            cursor = close + 1;
            continue;
        };
        let Some(duration_ms) = parts
            .next()
            .and_then(|value| value.trim().parse::<u64>().ok())
        else {
            cursor = close + 1;
            continue;
        };
        let next_open = input[close + 1..]
            .find('(')
            .map(|offset| close + 1 + offset)
            .unwrap_or(input.len());
        let text = &input[close + 1..next_open];
        if !text.trim().is_empty() {
            parsed.push((offset_ms, duration_ms, text.to_string()));
        }
        cursor = next_open;
    }
    if parsed.is_empty() {
        return (input.trim().to_string(), Vec::new());
    }

    let absolute = parsed[0].0 >= line_start && line_start > 0;
    let text = parsed
        .iter()
        .map(|(_, _, text)| text.as_str())
        .collect::<String>()
        .trim()
        .to_string();
    let words = parsed
        .into_iter()
        .map(|(offset_ms, duration_ms, text)| RawWord {
            position_ms: if absolute {
                offset_ms
            } else {
                line_start.saturating_add(offset_ms)
            },
            duration_ms: Some(duration_ms).filter(|duration| *duration > 0),
            text,
        })
        .collect();
    (text, words)
}

fn finalize_lines(raw_lines: Vec<RawLine>) -> Vec<LyricLine> {
    let mut lines = raw_lines
        .into_iter()
        .map(|raw| LyricLine {
            position_ms: raw.position_ms,
            duration_ms: raw.duration_ms,
            text: raw.text,
            words: raw
                .words
                .into_iter()
                .map(|word| LyricWord {
                    position_ms: word.position_ms,
                    duration_ms: word.duration_ms,
                    text: word.text,
                })
                .collect(),
            segments: raw
                .segments
                .into_iter()
                .map(|segment| LyricSegment {
                    text: segment.text,
                    link: segment.link.map(|id| LyricLink {
                        kind: LyricLinkKind::Artist,
                        id,
                    }),
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    lines.sort_by_key(|line| {
        (
            line.position_ms.is_none(),
            line.position_ms.unwrap_or_default(),
        )
    });

    let mut next_position = None;
    let mut next_positions = vec![None; lines.len()];
    for (index, line) in lines.iter().enumerate().rev() {
        next_positions[index] = next_position;
        if let Some(position) = line.position_ms {
            next_position = Some(position);
        }
    }

    for (index, line) in lines.iter_mut().enumerate() {
        let Some(position) = line.position_ms else {
            continue;
        };
        if line.duration_ms.is_none() {
            line.duration_ms = next_positions[index]
                .filter(|next| *next > position)
                .map(|next| next - position);
        }
        let line_end = line
            .duration_ms
            .and_then(|duration| position.checked_add(duration));
        for word_index in 0..line.words.len() {
            if line.words[word_index].duration_ms.is_some() {
                continue;
            }
            let word_position = line.words[word_index].position_ms;
            let next_word = line
                .words
                .get(word_index + 1)
                .map(|word| word.position_ms)
                .filter(|next| *next > word_position);
            line.words[word_index].duration_ms = next_word
                .or(line_end.filter(|end| *end > word_position))
                .map(|end| end - word_position);
        }
    }

    lines
}

fn insert_interlude_hints(mut lines: Vec<RawLine>) -> Vec<RawLine> {
    lines.sort_by_key(|line| {
        (
            line.position_ms.is_none(),
            line.position_ms.unwrap_or_default(),
        )
    });
    let mut hinted = Vec::with_capacity(lines.len());
    let mut previous: Option<&RawLine> = None;

    for line in &lines {
        let Some(position) = line.position_ms else {
            hinted.push(line.clone());
            continue;
        };
        let previous_position = previous
            .and_then(|line| line.position_ms)
            .unwrap_or_default();
        let content_end = previous.map(estimated_line_end_ms).unwrap_or_default();
        let hint_position = previous
            .map(|_| content_end.saturating_add(INTERLUDE_BREATHING_ROOM_MS))
            .unwrap_or_default();
        let has_long_gap = position
            .saturating_sub(previous.map(|_| previous_position).unwrap_or_default())
            > INTERLUDE_GAP_THRESHOLD_MS;
        let has_enough_interlude =
            position.saturating_sub(hint_position) >= INTERLUDE_MIN_DISPLAY_MS;
        let already_has_hint = hinted
            .last()
            .is_some_and(|previous| previous.text.trim() == INTERLUDE_HINT_TEXT);
        if has_long_gap
            && has_enough_interlude
            && !already_has_hint
            && line.text.trim() != INTERLUDE_HINT_TEXT
        {
            hinted.push(RawLine {
                position_ms: Some(hint_position),
                duration_ms: None,
                text: INTERLUDE_HINT_TEXT.to_string(),
                words: Vec::new(),
                segments: Vec::new(),
            });
        }
        previous = Some(line);
        hinted.push(line.clone());
    }

    hinted
}

fn estimated_line_end_ms(line: &RawLine) -> u64 {
    let Some(position) = line.position_ms else {
        return 0;
    };
    if let Some(duration) = line.duration_ms {
        return position.saturating_add(duration);
    }
    let word_end = line
        .words
        .iter()
        .enumerate()
        .filter_map(|(index, word)| {
            let duration = word.duration_ms.or_else(|| {
                line.words
                    .get(index + 1)
                    .map(|next| next.position_ms.saturating_sub(word.position_ms))
            });
            duration.map(|duration| word.position_ms.saturating_add(duration))
        })
        .max();
    word_end.unwrap_or_else(|| position.saturating_add(estimated_text_duration_ms(&line.text)))
}

fn estimated_text_duration_ms(text: &str) -> u64 {
    let characters = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .count() as u64;
    characters.saturating_mul(320).clamp(2_000, 10_000)
}

fn parse_offset(value: &str) -> i64 {
    for line in value.lines().rev() {
        let line = line.trim();
        if !line.to_ascii_lowercase().starts_with("[offset:") {
            continue;
        }
        let Some(value) = line
            .get(8..)
            .and_then(|value| value.strip_suffix(']'))
            .map(str::trim)
        else {
            continue;
        };
        return value.parse::<i64>().unwrap_or_default();
    }
    0
}

fn shift_position(position: u64, offset_ms: i64) -> u64 {
    if offset_ms >= 0 {
        position.saturating_sub(offset_ms.unsigned_abs())
    } else {
        position.saturating_add(offset_ms.unsigned_abs())
    }
}

fn shift_signed(position: u64, delta_ms: i64) -> u64 {
    if delta_ms >= 0 {
        position.saturating_add(delta_ms.unsigned_abs())
    } else {
        position.saturating_sub(delta_ms.unsigned_abs())
    }
}

fn parse_timestamp(value: &str) -> Option<u64> {
    let (minutes, seconds) = value.split_once(':')?;
    let minutes = minutes.trim().parse::<u64>().ok()?;
    let (seconds, fraction) = seconds
        .split_once(['.', ':'])
        .map_or((seconds, "0"), |parts| parts);
    let seconds = seconds.trim().parse::<u64>().ok()?;
    if seconds >= 60 {
        return None;
    }
    let mut milliseconds = fraction
        .chars()
        .take(3)
        .collect::<String>()
        .parse::<u64>()
        .ok()?;
    milliseconds *= match fraction.chars().count() {
        0 => 0,
        1 => 100,
        2 => 10,
        _ => 1,
    };
    minutes
        .checked_mul(60)
        .and_then(|seconds_total| seconds_total.checked_add(seconds))
        .and_then(|seconds_total| seconds_total.checked_mul(1_000))
        .and_then(|position| position.checked_add(milliseconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_multiple_timestamps_offsets_and_inferred_durations() {
        let lines = parse_lrc(Some(
            "[offset:+100]\n[00:01.02][00:02.500]Line\n[00:04.00]Next",
        ));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].position_ms, Some(920));
        assert_eq!(lines[0].duration_ms, Some(1_480));
        assert_eq!(lines[1].position_ms, Some(2_400));
        assert_eq!(lines[1].duration_ms, Some(1_500));
        assert_eq!(lines[2].position_ms, Some(3_900));
        assert_eq!(lines[2].duration_ms, None);
        assert!(parse_timestamp("18446744073709551615:59.999").is_none());
    }

    #[test]
    fn parses_enhanced_lrc_word_timings_and_trailing_end_marker() {
        let lines = parse_lrc(Some(
            "[00:01.00]<00:01.00>Hello <00:01.50>world<00:02.00>\n[00:03.00]Next",
        ));

        assert_eq!(lines[0].text, "Hello world");
        assert_eq!(lines[0].duration_ms, Some(2_000));
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[0].position_ms, 1_000);
        assert_eq!(lines[0].words[0].duration_ms, Some(500));
        assert_eq!(lines[0].words[1].position_ms, 1_500);
        assert_eq!(lines[0].words[1].duration_ms, Some(500));
    }

    #[test]
    fn parses_yrc_and_prefers_it_over_line_level_lrc() {
        let yrc = "[1000,1000](0,200,0)你(200,300,0)好\n[2500,500](2500,500,0)再";
        let lines = parse_lyrics(Some("[00:01.00]Fallback"), Some(yrc), None);

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "你好");
        assert_eq!(lines[0].position_ms, Some(1_000));
        assert_eq!(lines[0].duration_ms, Some(1_000));
        assert_eq!(lines[0].words[0].position_ms, 1_000);
        assert_eq!(lines[0].words[0].duration_ms, Some(200));
        assert_eq!(lines[0].words[1].position_ms, 1_200);
        assert_eq!(lines[1].words[0].position_ms, 2_500);
    }

    #[test]
    fn falls_back_to_plain_lrc_when_karaoke_tracks_have_no_word_timing() {
        let lines = parse_lyrics(
            Some("[00:01.00]Plain"),
            Some("[ti:unsupported]"),
            Some("[00:01.00]Karaoke fallback"),
        );

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Plain");
        assert!(lines[0].words.is_empty());
    }

    #[test]
    fn parses_netease_json_metadata_and_artist_links() {
        let lines = parse_lrc(Some(concat!(
            "{\"t\":1000,\"c\":[{\"tx\":\"作曲: \"},{\"tx\":\"许嵩\",",
            "\"li\":\"http://p1.music.126.net/cover.jpg\",",
            "\"or\":\"orpheus://nm/artist/home?id=5771&type=artist\"}]}\n",
            "{\"t\":2000,\"c\":[{\"tx\":\"编曲: \"},{\"tx\":\"郑楠\",",
            "\"or\":\"orpheus://nm/artist/home?id=48361565&type=artist\"}]}\n",
            "{\"t\":3000,\"c\":[{\"tx\":\"制作人: \"},{\"tx\":\"许嵩\",",
            "\"or\":\"orpheus://nm/artist/home?id=5771&type=artist\"}]}\n",
            "[00:04.00]第一句歌词"
        )));

        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].text, "作曲: 许嵩");
        assert_eq!(lines[0].position_ms, Some(1_000));
        assert_eq!(lines[0].duration_ms, Some(1_000));
        assert_eq!(lines[1].text, "编曲: 郑楠");
        assert_eq!(lines[1].position_ms, Some(2_000));
        assert_eq!(lines[2].text, "制作人: 许嵩");
        assert_eq!(lines[2].position_ms, Some(3_000));
        assert_eq!(lines[3].text, "第一句歌词");
        assert!(lines[3].segments.is_empty());

        let composer = lines[0].segments[1].link.as_ref().expect("composer link");
        assert_eq!(composer.kind, LyricLinkKind::Artist);
        assert_eq!(composer.id.native_id, "5771");
        let arranger = lines[1].segments[1].link.as_ref().expect("arranger link");
        assert_eq!(arranger.id.native_id, "48361565");
        assert_eq!(
            lines[2].segments[1]
                .link
                .as_ref()
                .expect("producer link")
                .id
                .native_id,
            "5771"
        );
        assert!(lines
            .iter()
            .all(|line| !line.text.contains("orpheus://") && !line.text.contains("cover.jpg")));
    }

    #[test]
    fn merges_json_metadata_into_yrc_and_deduplicates_sources() {
        let metadata = concat!(
            "{\"t\":500,\"c\":[{\"tx\":\"作词: \"},",
            "{\"tx\":\"许嵩\",\"or\":\"orpheus://nm/artist/home?id=5771\"}]}\n"
        );
        let yrc = "[1500,1000](0,500,0)你(500,500,0)好";
        let lines = parse_lyrics(Some(metadata), Some(yrc), Some(metadata));

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "作词: 许嵩");
        assert_eq!(lines[0].position_ms, Some(500));
        assert_eq!(
            lines[0].segments[1]
                .link
                .as_ref()
                .expect("artist link")
                .id
                .native_id,
            "5771"
        );
        assert_eq!(lines[1].text, "你好");
        assert_eq!(lines[1].words.len(), 2);
    }

    #[test]
    fn inserts_an_interlude_hint_before_lyrics_after_a_long_gap() {
        let lines = parse_lyrics(Some("[00:01.00]Before\n[00:21.00]After"), None, None);

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Before");
        assert_eq!(lines[1].text, "● ● ●");
        assert_eq!(lines[1].position_ms, Some(4_000));
        assert_eq!(lines[1].duration_ms, Some(17_000));
        assert!(lines[1].words.is_empty());
        assert!(lines[1].segments.is_empty());
        assert_eq!(lines[2].text, "After");
    }

    #[test]
    fn inserts_a_hint_across_a_long_instrumental_intro() {
        let lines = parse_lyrics(Some("[00:18.00]First lyric"), None, None);

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "● ● ●");
        assert_eq!(lines[0].position_ms, Some(0));
        assert_eq!(lines[0].duration_ms, Some(18_000));
    }

    #[test]
    fn does_not_insert_an_interlude_hint_for_a_normal_gap() {
        let lines = parse_lyrics(Some("[00:01.00]Before\n[00:09.00]After"), None, None);

        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.text != "● ● ●"));
    }

    #[test]
    fn only_accepts_netease_artist_links_from_metadata() {
        let lines = parse_lrc(Some(concat!(
            "{\"t\":1000,\"c\":[{\"tx\":\"作词: \"},{\"tx\":\"Artist\",",
            "\"or\":\"https://example.com/artist/1\"}]}\n",
            "{\"t\":2000,\"c\":[{\"tx\":\"作曲: \"},{\"tx\":\"Artist\",",
            "\"or\":\"orpheus://nm/artist/home?id=12x&type=artist\"}]}\n",
            "{\"t\":3000,\"c\":[{\"tx\":\"制作人: \"},{\"tx\":\"Artist\",",
            "\"or\":\"orpheus://nm/album/home?id=12\"}]}"
        )));

        assert_eq!(lines.len(), 3);
        assert!(lines
            .iter()
            .flat_map(|line| &line.segments)
            .all(|segment| segment.link.is_none()));
    }
}
