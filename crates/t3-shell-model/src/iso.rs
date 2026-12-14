pub fn parse(value: &str) -> Option<i64> {
    let mut cursor = Cursor {
        bytes: value.as_bytes(),
        at: 0,
    };
    let year = match cursor.peek() {
        Some(sign @ (b'+' | b'-')) => {
            cursor.at += 1;
            let digits = cursor.digits(6)?;
            if sign == b'-' {
                if digits == 0 {
                    return None;
                }
                -digits
            } else {
                digits
            }
        }
        _ => cursor.digits(4)?,
    };
    let mut month = 1;
    let mut day = 1;
    if cursor.eat(b'-') {
        month = cursor.digits(2)?;
        if cursor.eat(b'-') {
            day = cursor.digits(2)?;
        }
    }
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut time_ms = 0;
    let mut offset_ms = 0;
    if cursor.eat(b'T') || cursor.eat(b't') {
        let hour = cursor.digits(2)?;
        if !cursor.eat(b':') {
            return None;
        }
        let minute = cursor.digits(2)?;
        let mut second = 0;
        let mut millis = 0;
        if cursor.eat(b':') {
            second = cursor.digits(2)?;
            if cursor.eat(b'.') || cursor.eat(b',') {
                let start = cursor.at;
                let mut scale = 100;
                while let Some(byte) = cursor.peek().filter(u8::is_ascii_digit) {
                    millis += i64::from(byte - b'0') * scale;
                    scale /= 10;
                    cursor.at += 1;
                }
                if cursor.at == start {
                    return None;
                }
            }
        }
        if hour > 24 || (hour == 24 && (minute, second, millis) != (0, 0, 0)) {
            return None;
        }
        if minute > 59 || second > 59 {
            return None;
        }
        time_ms = hour * 3_600_000 + minute * 60_000 + second * 1000 + millis;
        match cursor.peek() {
            Some(b'Z' | b'z') => cursor.at += 1,
            Some(sign @ (b'+' | b'-')) => {
                cursor.at += 1;
                let hours = cursor.digits(2)?;
                cursor.eat(b':');
                let minutes = cursor.digits(2)?;
                if hours > 23 || minutes > 59 {
                    return None;
                }
                let magnitude = hours * 3_600_000 + minutes * 60_000;
                offset_ms = if sign == b'+' { magnitude } else { -magnitude };
            }
            _ => {}
        }
    }
    if cursor.at != cursor.bytes.len() {
        return None;
    }
    let ms = days_from_civil(year, month, day) * 86_400_000 + time_ms - offset_ms;
    (ms.abs() <= 8_640_000_000_000_000).then_some(ms)
}

pub fn format(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(86_400_000);
    let ms_of_day = epoch_ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        ms_of_day / 3_600_000,
        ms_of_day / 60_000 % 60,
        ms_of_day / 1000 % 60,
        ms_of_day % 1000
    )
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let matched = self.peek() == Some(byte);
        if matched {
            self.at += 1;
        }
        matched
    }

    fn digits(&mut self, count: usize) -> Option<i64> {
        let slice = self.bytes.get(self.at..self.at + count)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.at += count;
        Some(
            slice
                .iter()
                .fold(0, |value, byte| value * 10 + i64::from(byte - b'0')),
        )
    }
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_forms_date_parse_reads() {
        assert_eq!(parse("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("1970-01-01T00:01Z"), Some(60_000));
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("1970-01-01T01:00:00.5+01:00"), Some(500));
        assert_eq!(parse("2026-06-01T00:00:01Z"), Some(1_780_272_001_000));
        assert_eq!(parse("1970-01-01T00:00:00.123456Z"), Some(123));
        assert_eq!(parse("invalid"), None);
        assert_eq!(parse("2026-02-30T00:00:00Z"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn formats_like_to_iso_string() {
        for value in ["2026-06-20T00:00:00.000Z", "1969-12-31T23:59:59.999Z"] {
            assert_eq!(format(parse(value).unwrap()), value);
        }
    }
}
