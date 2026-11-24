use crate::domain::model::LyricLine;

pub(crate) fn parse_lrc(value: Option<&str>) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw_line in value.unwrap_or_default().lines() {
        let raw_line = raw_line.trim();
        if raw_line.is_empty() {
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
        let text = rest.trim();
        if text.is_empty() {
            continue;
        }
        if positions.is_empty() {
            if !raw_line.starts_with('[') {
                lines.push(LyricLine {
                    position_ms: None,
                    text: text.to_string(),
                });
            }
        } else {
            lines.extend(positions.into_iter().map(|position_ms| LyricLine {
                position_ms: Some(position_ms),
                text: text.to_string(),
            }));
        }
    }
    lines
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
    fn handles_multiple_timestamps_and_rejects_overflow() {
        let lines = parse_lrc(Some("[00:01.02][00:02.500]Line"));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].position_ms, Some(1_020));
        assert_eq!(lines[1].position_ms, Some(2_500));
        assert!(parse_timestamp("18446744073709551615:59.999").is_none());
    }
}
