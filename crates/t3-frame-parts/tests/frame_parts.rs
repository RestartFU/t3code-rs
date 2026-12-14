use t3_frame_parts::*;

fn join(parts: &[String]) -> String {
    let mut whole = String::new();
    for part in parts {
        whole.push_str(part.strip_prefix(PART_PREFIX).unwrap_or(part));
    }
    whole
}

#[test]
fn ack_window_matches_upstream() {
    assert_eq!(parse_socket_ack_window(None), 1);
    assert_eq!(parse_socket_ack_window(Some("")), 1);
    assert_eq!(parse_socket_ack_window(Some("0")), 1);
    assert_eq!(parse_socket_ack_window(Some("3")), 3);
    assert_eq!(parse_socket_ack_window(Some("9")), 4);
    assert_eq!(parse_socket_ack_window(Some("-2")), 1);
    assert_eq!(parse_socket_ack_window(Some("2.5")), 1);
    assert_eq!(parse_socket_ack_window(Some("99999999999999999999999")), 4);
}

#[test]
fn small_frames_stay_whole() {
    let frame = "x".repeat(SOCKET_FRAME_PART_BYTES as usize / 3);
    assert_eq!(
        split_socket_frame(&frame, SOCKET_FRAME_PART_BYTES),
        vec![frame]
    );
}

#[test]
fn parts_fit_and_rejoin() {
    let frame: String = (0..60_000)
        .map(|i| match i % 4 {
            0 => 'a',
            1 => 'é',
            2 => '漢',
            _ => '🦀',
        })
        .collect();
    let parts = split_socket_frame(&frame, SOCKET_FRAME_PART_BYTES);
    assert!(parts.len() > 1);
    for part in &parts[..parts.len() - 1] {
        assert!(is_partial_frame(part));
        assert!(part.len() as f64 <= SOCKET_FRAME_PART_BYTES);
    }
    assert!(!is_partial_frame(parts.last().unwrap()));
    assert_eq!(join(&parts), frame);
}
