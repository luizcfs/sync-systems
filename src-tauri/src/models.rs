use serde::{Deserialize, Serialize};

pub const SYNCSYSTEMS_PORT: u16 = 53319;
pub const LOCALSEND_PORT: u16 = 53317;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsKind {
    Macos,
    Windows,
    Steamos,
    Linux,
    Android,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionChannel {
    LanMdns,
    LocalSend,
    PinnedHost,
    Tailscale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub auto_clipboard_sync: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_clipboard_sync: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerDevice {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub os: OsKind,
    pub channel: ConnectionChannel,
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub battery_percent: Option<u8>,
    pub charging: Option<bool>,
    pub mac_address: Option<String>,
    pub sunshine_running: bool,
    pub sunshine_variant: Option<String>,
    pub moonlight_installed: bool,
    #[serde(default)]
    pub protocol: Option<String>, // "http" | "https" (usado p/ LocalSend v2)
    pub last_seen_epoch: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedPeerConfig {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub os: OsKind,
    pub mac_address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferActivity {
    pub id: String,
    pub kind: String, // "file" | "clipboard"
    pub title: String,
    pub preview: Option<String>,
    pub size_bytes: u64,
    pub peer_name: String,
    pub direction: String, // "sent" | "received"
    pub saved_path: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamingReadiness {
    pub local_os: OsKind,
    pub host_installed: bool,
    pub host_variant: Option<String>,
    pub host_running: bool,
    pub web_ui_port: u16,
    pub client_installed: bool,
    pub client_binary_path: Option<String>,
    pub install_hint_host: String,
    pub install_hint_client: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteHostProbe {
    pub ip: String,
    pub reachable: bool,
    pub sunshine_http_open: bool,
    pub sunshine_https_open: bool,
    pub sunshine_webui_open: bool,
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidToolsStatus {
    pub kdeconnect_installed: bool,
    pub adb_installed: bool,
    pub scrcpy_installed: bool,
    pub openmtp_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProgressPayload {
    pub transfer_id: String,
    pub file_name: String,
    pub peer_name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub percent: u8,
    pub direction: String,
}
