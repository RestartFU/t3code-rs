pub mod message;

pub use message::{
    parse_client_text, ClientMessage, ClientText, RequestId, PING_FRAME, PONG_FRAME,
};
pub use t3_frame_parts::{
    is_partial_frame, parse_socket_ack_window, split_socket_frame, DEFAULT_SOCKET_ACK_WINDOW,
    MAX_SOCKET_ACK_WINDOW, PART_PREFIX, PART_RECEIVED_FRAME, SOCKET_ACK_WINDOW_QUERY_PARAM,
    SOCKET_FRAME_PARTS_QUERY_PARAM, SOCKET_FRAME_PART_BYTES,
};

pub const SOCKET_HEARTBEAT_INTERVAL_SECS: u64 = 20;
