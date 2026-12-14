//! The Rust port of `socketFrameParts.ts`, delegating to `t3-frame-parts`, which the daemon uses.

#![forbid(unsafe_code)]

use serde_json::Value;

use crate::js;

pub fn parse_socket_ack_window(value: Option<String>) -> Result<f64, String> {
    Ok(t3_frame_parts::parse_socket_ack_window(value.as_deref()) as f64)
}

pub fn split_socket_frame(frame: String, part_bytes: Value) -> Result<Vec<String>, String> {
    let part_bytes = if js::is_undefined(&part_bytes) {
        t3_frame_parts::SOCKET_FRAME_PART_BYTES
    } else {
        to_number(&part_bytes)
    };
    Ok(t3_frame_parts::split_socket_frame(&frame, part_bytes))
}

fn to_number(value: &Value) -> f64 {
    if js::is_undefined(value) {
        return 0.0;
    }
    match (js::as_number(value), value) {
        (Some(n), _) => n,
        (_, Value::Null) => 0.0,
        (_, Value::Bool(b)) => f64::from(u8::from(*b)),
        (_, Value::String(s)) => string_to_number(s),
        (_, Value::Array(items)) => match items.as_slice() {
            [] => 0.0,
            [Value::Bool(_)] => f64::NAN,
            [item] => to_number(item),
            _ => f64::NAN,
        },
        _ => f64::NAN,
    }
}

fn string_to_number(text: &str) -> f64 {
    let text = text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
    let lower = text.get(..2).map(str::to_ascii_lowercase);
    let radix = match lower.as_deref() {
        Some("0x") => 16,
        Some("0o") => 8,
        Some("0b") => 2,
        _ => 10,
    };
    if radix != 10 {
        return u128::from_str_radix(&text[2..], radix).map_or(f64::NAN, |n| n as f64);
    }
    match text.trim_start_matches(['+', '-']) {
        "" if text.is_empty() => 0.0,
        "Infinity" if text.len() <= 9 => {
            text.replace("Infinity", "inf").parse().unwrap_or(f64::NAN)
        }
        digits
            if digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
                && text.len() - digits.len() <= 1 =>
        {
            text.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}
