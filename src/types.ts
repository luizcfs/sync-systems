export type OsKind = "macos" | "windows" | "steamos" | "linux" | "android" | "unknown";

export type ConnectionChannel = "lan_mdns" | "local_send" | "pinned_host" | "tailscale";

export interface AppSettings {
  auto_clipboard_sync: boolean;
  allow_remote_power: boolean;
}

export type PowerAction = "sleep" | "shutdown" | "lock";

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_name: string | null;
  release_notes: string | null;
  release_url: string;
  download_url: string | null;
  asset_name: string | null;
  published_at: string | null;
}

export interface PeerDevice {
  id: string;
  name: string;
  ip: string;
  port: number;
  os: OsKind;
  channel: ConnectionChannel;
  online: boolean;
  latency_ms: number | null;
  battery_percent: number | null;
  charging: boolean | null;
  mac_address: string | null;
  sunshine_running: boolean;
  sunshine_variant: string | null;
  moonlight_installed: boolean;
  protocol?: string | null;
  last_seen_epoch: number;
}

export interface PinnedPeerConfig {
  id: string;
  name: string;
  ip: string;
  port: number;
  os: OsKind;
  mac_address: string | null;
}

export interface TransferActivity {
  id: string;
  kind: "file" | "clipboard" | "power";
  title: string;
  preview: string | null;
  size_bytes: number;
  peer_name: string;
  direction: "sent" | "received";
  saved_path: string | null;
  timestamp: string;
}

export interface StreamingReadiness {
  local_os: OsKind;
  host_installed: boolean;
  host_variant: string | null;
  host_running: boolean;
  web_ui_port: number;
  client_installed: boolean;
  client_binary_path: string | null;
  install_hint_host: string;
  install_hint_client: string;
  vigembus_ready: boolean;
  host_service_running: boolean;
  winnat_port_conflict: boolean;
  sunshine_config_ready: boolean;
  uac_secure_desktop_blocking: boolean;
}

export interface RemoteHostProbe {
  ip: string;
  reachable: boolean;
  sunshine_http_open: boolean;
  sunshine_https_open: boolean;
  sunshine_webui_open: boolean;
  latency_ms: number | null;
}

export interface AndroidToolsStatus {
  kdeconnect_installed: boolean;
  adb_installed: boolean;
  scrcpy_installed: boolean;
  openmtp_installed: boolean;
}

export interface TransferProgressPayload {
  transfer_id: string;
  file_name: string;
  peer_name: string;
  bytes_done: number;
  bytes_total: number;
  percent: number;
  direction: "sent" | "received";
}

export interface BootstrapPayload {
  local_device: PeerDevice;
  peers: PeerDevice[];
  activities: TransferActivity[];
  streaming: StreamingReadiness;
  android_tools: AndroidToolsStatus;
  settings: AppSettings;
  /** true quando o processo foi aberto no Gaming Mode do Steam Deck (gamescope) ou via --gaming/--deck */
  gaming_mode: boolean;
  autostart_enabled: boolean;
  app_version: string;
}
