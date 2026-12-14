pub mod b64;
pub mod claims;
pub mod desktop_bootstrap;
pub mod dpop;
pub mod iso;
pub mod signer;

pub const MCP_CLIENT_SUBJECT: &str = "mcp-client";
pub const DESKTOP_BOOTSTRAP_SUBJECT: &str = "desktop-bootstrap";
pub const REUSABLE_DEV_SESSION_PREFIX: &str = "dev-auth-";
pub const WEBSOCKET_TICKET_TTL_MS: i64 = 5 * 60 * 1000;

pub const SCOPES: [&str; 18] = [
    "orchestration:read",
    "orchestration:operate",
    "settings:write",
    "providers:manage",
    "environment:maintain",
    "preview:operate",
    "diagnostics:read",
    "terminal:read",
    "terminal:operate",
    "filesystem:read",
    "filesystem:write",
    "review:write",
    "source-control:write",
    "access:read",
    "access:write",
    "relay:read",
    "relay:write",
    "relay:configure",
];

pub const SESSION_METHODS: [&str; 3] = [
    "browser-session-cookie",
    "bearer-access-token",
    "dpop-access-token",
];

pub const DEVICE_TYPES: [&str; 5] = ["desktop", "mobile", "tablet", "bot", "unknown"];

pub fn is_entity_id(value: &str) -> bool {
    !value.is_empty() && value.trim() == value
}
