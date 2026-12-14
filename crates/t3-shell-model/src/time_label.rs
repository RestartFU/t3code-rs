use crate::wire::Ms;

const MINUTE_MS: Ms = 60_000;
const HOUR_MS: Ms = 3_600_000;
const DAY_MS: Ms = 86_400_000;

/// `threadListV2` `relativeTime`: `<1m`, `5m`, `3h`, `2d`. A missing timestamp reads `<1m`.
pub fn relative_time(timestamp: Option<Ms>, now_ms: Ms) -> String {
    let Some(timestamp) = timestamp else {
        return "<1m".to_owned();
    };
    let seconds = (now_ms - timestamp).max(0).div_euclid(1000);
    if seconds < 60 {
        return "<1m".to_owned();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    format!("{}d", hours / 24)
}

/// `minuteTick`: the clock the sidebar's time labels read, floored to the UTC minute.
pub fn floor_to_minute(now_ms: Ms) -> Ms {
    now_ms - now_ms.rem_euclid(MINUTE_MS)
}

fn relative_time_unit_ms(elapsed_ms: Ms) -> Ms {
    if elapsed_ms < HOUR_MS {
        MINUTE_MS
    } else if elapsed_ms < DAY_MS {
        HOUR_MS
    } else {
        DAY_MS
    }
}

/// `relativeTimeElapsedMs`: elapsed time floored to the label's unit.
pub fn relative_time_elapsed_ms(timestamp: Ms, now_ms: Ms) -> Ms {
    let elapsed_ms = (now_ms - timestamp).max(0);
    let unit_ms = relative_time_unit_ms(elapsed_ms);
    elapsed_ms.div_euclid(unit_ms) * unit_ms
}

/// `msUntilRelativeTimeChange`: when a label for `timestamp` next changes, capped at a day.
pub fn ms_until_relative_time_change(timestamp: Ms, now_ms: Ms) -> Ms {
    let elapsed_ms = (now_ms - timestamp).max(0);
    let unit_ms = relative_time_unit_ms(elapsed_ms);
    let next_change_ms = timestamp + (elapsed_ms.div_euclid(unit_ms) + 1) * unit_ms;
    (next_change_ms - now_ms).min(DAY_MS)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelativeTimeParts {
    /// `5m`, or the whole label under a minute.
    pub value: String,
    /// `ago`, or `None` under a minute.
    pub suffix: Option<&'static str>,
    /// `just now`, `5m ago`, `3h ago`, `2d ago`.
    pub label: String,
}

/// `formatRelativeElapsed`.
pub fn format_relative_elapsed(elapsed_ms: Ms) -> RelativeTimeParts {
    let seconds = elapsed_ms.div_euclid(1000);
    if seconds < 60 {
        return RelativeTimeParts {
            value: "just now".to_owned(),
            suffix: None,
            label: "just now".to_owned(),
        };
    }
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let value = if minutes < 60 {
        format!("{minutes}m")
    } else if hours < 24 {
        format!("{hours}h")
    } else {
        format!("{}d", hours / 24)
    };
    RelativeTimeParts {
        label: format!("{value} ago"),
        value,
        suffix: Some("ago"),
    }
}

/// `formatRelativeTime`.
pub fn format_relative_time(timestamp: Ms, now_ms: Ms) -> RelativeTimeParts {
    format_relative_elapsed(relative_time_elapsed_ms(timestamp, now_ms))
}

/// The sidebar row's time label (`compactSidebarTimeLabel` on the minute tick): `now` under a
/// minute, else `5m`, `3h` or `2d`. An absent timestamp shows nothing.
pub fn sidebar_time_label(timestamp: Option<Ms>, now_ms: Ms) -> String {
    let Some(timestamp) = timestamp else {
        return String::new();
    };
    let parts = format_relative_time(timestamp, floor_to_minute(now_ms));
    match parts.suffix {
        None => "now".to_owned(),
        Some(_) => parts.value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iso;

    fn at(value: &str) -> Ms {
        iso::parse(value).unwrap()
    }

    #[test]
    fn relative_time_compacts_elapsed_units() {
        let now = at("2026-03-04T12:00:00.000Z");
        assert_eq!(
            relative_time(Some(at("2026-03-04T11:59:30.000Z")), now),
            "<1m"
        );
        assert_eq!(
            relative_time(Some(at("2026-03-04T11:55:00.000Z")), now),
            "5m"
        );
        assert_eq!(
            relative_time(Some(at("2026-03-04T09:00:00.000Z")), now),
            "3h"
        );
        assert_eq!(
            relative_time(Some(at("2026-03-02T11:00:00.000Z")), now),
            "2d"
        );
        assert_eq!(
            relative_time(Some(at("2026-03-04T13:00:00.000Z")), now),
            "<1m"
        );
        assert_eq!(relative_time(None, now), "<1m");
    }

    #[test]
    fn sidebar_label_reads_the_minute_tick() {
        let now = at("2026-03-04T12:00:59.000Z");
        assert_eq!(
            sidebar_time_label(Some(at("2026-03-04T12:00:10.000Z")), now),
            "now"
        );
        assert_eq!(
            sidebar_time_label(Some(at("2026-03-04T11:59:50.000Z")), now),
            "now"
        );
        assert_eq!(
            sidebar_time_label(Some(at("2026-03-04T11:58:59.000Z")), now),
            "1m"
        );
        assert_eq!(
            sidebar_time_label(Some(at("2026-03-04T10:30:00.000Z")), now),
            "1h"
        );
        assert_eq!(
            sidebar_time_label(Some(at("2026-03-01T12:00:00.000Z")), now),
            "3d"
        );
        assert_eq!(sidebar_time_label(None, now), "");
    }

    #[test]
    fn relative_parts_split_value_and_suffix() {
        assert_eq!(
            format_relative_elapsed(5 * MINUTE_MS + 10),
            RelativeTimeParts {
                value: "5m".to_owned(),
                suffix: Some("ago"),
                label: "5m ago".to_owned(),
            }
        );
        assert_eq!(format_relative_elapsed(59_999).label, "just now");
    }

    #[test]
    fn label_changes_on_unit_boundaries() {
        let start = at("2026-03-04T12:00:00.000Z");
        assert_eq!(ms_until_relative_time_change(start, start + 90_000), 30_000);
        assert_eq!(
            ms_until_relative_time_change(start, start + 2 * HOUR_MS + 1),
            HOUR_MS - 1
        );
        assert_eq!(
            ms_until_relative_time_change(start, start + 5 * DAY_MS),
            DAY_MS
        );
    }
}
