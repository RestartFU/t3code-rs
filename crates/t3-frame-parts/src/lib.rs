pub const SOCKET_FRAME_PARTS_QUERY_PARAM: &str = "frameParts";
pub const SOCKET_ACK_WINDOW_QUERY_PARAM: &str = "ackWindow";
pub const DEFAULT_SOCKET_ACK_WINDOW: u32 = 4;
pub const MAX_SOCKET_ACK_WINDOW: u32 = 4;
pub const SOCKET_FRAME_PART_BYTES: f64 = 48.0 * 1024.0;
pub const PART_PREFIX: char = '\u{1e}';
pub const PART_RECEIVED_FRAME: &str = r#"{"_tag":"Pong"}"#;

pub fn parse_socket_ack_window(value: Option<&str>) -> u32 {
    let Some(value) = value else { return 1 };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return 1;
    }
    let parsed = value.parse::<f64>().unwrap_or(f64::INFINITY);
    parsed.clamp(1.0, MAX_SOCKET_ACK_WINDOW as f64) as u32
}

pub fn is_partial_frame(frame: &str) -> bool {
    frame.starts_with(PART_PREFIX)
}

pub fn split_socket_frame(frame: &str, part_bytes: f64) -> Vec<String> {
    let utf16_len: usize = frame.chars().map(char::len_utf16).sum();
    if (utf16_len * 3) as f64 <= part_bytes {
        return vec![frame.to_owned()];
    }
    let prefix_len = PART_PREFIX.len_utf16();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut bytes = prefix_len;
    for (index, ch) in frame.char_indices() {
        let size = ch.len_utf8();
        if (bytes + size) as f64 > part_bytes {
            let mut part = String::with_capacity(index - start + PART_PREFIX.len_utf8());
            part.push(PART_PREFIX);
            part.push_str(&frame[start..index]);
            parts.push(part);
            start = index;
            bytes = prefix_len;
        }
        bytes += size;
    }
    parts.push(frame[start..].to_owned());
    parts
}
