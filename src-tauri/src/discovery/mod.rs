use crate::integrations::streaming::{check_tcp_port, detect_moonlight_binary, detect_sunshine_or_apollo};
use crate::models::{
    ConnectionChannel, OsKind, PeerDevice, PinnedPeerConfig, TransferActivity, LOCALSEND_PORT,
    SYNCSYSTEMS_PORT,
};
use chrono::Utc;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::net::UdpSocket;
use tokio::sync::RwLock;

pub struct AppState {
    pub local_id: String,
    pub local_name: String,
    pub peers: RwLock<HashMap<String, PeerDevice>>,
    pub pinned: RwLock<Vec<PinnedPeerConfig>>,
    pub activities: RwLock<Vec<TransferActivity>>,
    pub http_client: reqwest::Client,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        let config_dir = config_dir_path();
        let _ = fs::create_dir_all(&config_dir);

        let id_file = config_dir.join("node_id.txt");
        let local_id = if let Ok(existing) = fs::read_to_string(&id_file) {
            existing.trim().to_string()
        } else {
            let generated = uuid::Uuid::new_v4().to_string();
            let _ = fs::write(&id_file, &generated);
            generated
        };

        let local_name = sysinfo::System::host_name().unwrap_or_else(|| "SyncNode".to_string());
        let pinned_list = load_or_seed_pinned_peers(&config_dir);

        let local_ip = current_lan_ip();
        let mut initial_peers = HashMap::new();
        for p in &pinned_list {
            if p.ip == local_ip {
                continue;
            }
            initial_peers.insert(
                p.id.clone(),
                PeerDevice {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    ip: p.ip.clone(),
                    port: p.port,
                    os: p.os,
                    channel: ConnectionChannel::PinnedHost,
                    online: false,
                    latency_ms: None,
                    battery_percent: None,
                    charging: None,
                    mac_address: p.mac_address.clone(),
                    sunshine_running: false,
                    sunshine_variant: None,
                    moonlight_installed: false,
                    last_seen_epoch: 0,
                },
            );
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap_or_default();

        Arc::new(Self {
            local_id,
            local_name,
            peers: RwLock::new(initial_peers),
            pinned: RwLock::new(pinned_list),
            activities: RwLock::new(Vec::new()),
            http_client,
        })
    }
}

pub fn config_dir_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".syncsystems")
}

fn load_or_seed_pinned_peers(config_dir: &PathBuf) -> Vec<PinnedPeerConfig> {
    let peers_file = config_dir.join("peers.json");
    if let Ok(raw) = fs::read_to_string(&peers_file) {
        if let Ok(parsed) = serde_json::from_str::<Vec<PinnedPeerConfig>>(&raw) {
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }

    // Templates genéricos iniciais (IPs/MACs reais ficam somente em ~/.syncsystems/peers.json local do usuário)
    let seeded = vec![
        PinnedPeerConfig {
            id: "preset-windows-host".to_string(),
            name: "Desktop Gaming Host".to_string(),
            ip: "gaming-pc.local".to_string(),
            port: SYNCSYSTEMS_PORT,
            os: OsKind::Windows,
            mac_address: None,
        },
        PinnedPeerConfig {
            id: "preset-macbook".to_string(),
            name: "MacBook Air".to_string(),
            ip: "macbook.local".to_string(),
            port: SYNCSYSTEMS_PORT,
            os: OsKind::Macos,
            mac_address: None,
        },
        PinnedPeerConfig {
            id: "preset-steamdeck-oled".to_string(),
            name: "Steam Deck OLED".to_string(),
            ip: "steamdeck.local".to_string(),
            port: SYNCSYSTEMS_PORT,
            os: OsKind::Steamos,
            mac_address: None,
        },
        PinnedPeerConfig {
            id: "preset-android".to_string(),
            name: "Android (LocalSend)".to_string(),
            ip: "android.local".to_string(),
            port: LOCALSEND_PORT,
            os: OsKind::Android,
            mac_address: None,
        },
    ];

    if let Ok(json) = serde_json::to_string_pretty(&seeded) {
        let _ = fs::write(&peers_file, json);
    }
    seeded
}

pub fn persist_pinned_peers(list: &[PinnedPeerConfig]) {
    let peers_file = config_dir_path().join("peers.json");
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = fs::write(peers_file, json);
    }
}

pub fn detect_local_os() -> OsKind {
    #[cfg(target_os = "macos")]
    {
        return OsKind::Macos;
    }
    #[cfg(target_os = "windows")]
    {
        return OsKind::Windows;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(release) = fs::read_to_string("/etc/os-release") {
            if release.to_lowercase().contains("steamos") {
                return OsKind::Steamos;
            }
        }
        return OsKind::Linux;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        OsKind::Unknown
    }
}

pub fn current_lan_ip() -> String {
    local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

pub fn read_local_battery() -> (Option<u8>, Option<bool>) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("pmset").args(["-g", "batt"]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for token in text.split_whitespace() {
                if token.ends_with("%;") || token.ends_with('%') {
                    let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
                    if let Ok(pct) = digits.parse::<u8>() {
                        let charging = text.contains("charging") && !text.contains("discharging");
                        return (Some(pct), Some(charging));
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for bat in ["BAT1", "BAT0"] {
            let cap_path = format!("/sys/class/power_supply/{bat}/capacity");
            let status_path = format!("/sys/class/power_supply/{bat}/status");
            if let Ok(cap_str) = fs::read_to_string(&cap_path) {
                if let Ok(pct) = cap_str.trim().parse::<u8>() {
                    let charging = fs::read_to_string(&status_path)
                        .map(|s| s.to_lowercase().contains("charging") && !s.to_lowercase().contains("discharging"))
                        .unwrap_or(false);
                    return (Some(pct), Some(charging));
                }
            }
        }
    }

    (None, None)
}

pub async fn build_local_peer_snapshot(state: &AppState) -> PeerDevice {
    let (battery_percent, charging) = read_local_battery();
    let (_installed, sunshine_variant) = detect_sunshine_or_apollo();
    let sunshine_running = check_tcp_port("127.0.0.1", 47989, 250).await.is_some()
        || check_tcp_port("127.0.0.1", 47990, 250).await.is_some();
    let moonlight_installed = detect_moonlight_binary().is_some();
    let os = detect_local_os();
    let ip = current_lan_ip();

    let mac_address = {
        let pinned = state.pinned.read().await;
        pinned
            .iter()
            .find(|p| p.ip == ip)
            .and_then(|p| p.mac_address.clone())
    };

    PeerDevice {
        id: state.local_id.clone(),
        name: state.local_name.clone(),
        ip,
        port: SYNCSYSTEMS_PORT,
        os,
        channel: ConnectionChannel::LanMdns,
        online: true,
        latency_ms: Some(0),
        battery_percent,
        charging,
        mac_address,
        sunshine_running,
        sunshine_variant,
        moonlight_installed,
        last_seen_epoch: Utc::now().timestamp(),
    }
}

#[derive(Debug, Deserialize)]
struct LocalSendMulticastDto {
    alias: Option<String>,
    #[serde(rename = "deviceType")]
    device_type: Option<String>,
    port: Option<u16>,
    fingerprint: Option<String>,
}

pub fn spawn_discovery_services(app: AppHandle, state: Arc<AppState>) {
    // 1. Anúncio e escuta mDNS (_syncsystems._tcp.local.)
    let state_mdns = Arc::clone(&state);
    let app_mdns = app.clone();
    std::thread::spawn(move || {
        if let Ok(mdns) = ServiceDaemon::new() {
            let service_type = "_syncsystems._tcp.local.";
            let ip = current_lan_ip();
            let host_fqdn = format!("{}.local.", state_mdns.local_id);
            let os_label = serde_json::to_string(&detect_local_os())
                .unwrap_or_else(|_| "\"unknown\"".into())
                .trim_matches('"')
                .to_string();
            let props = [
                ("id", state_mdns.local_id.as_str()),
                ("name", state_mdns.local_name.as_str()),
                ("os", os_label.as_str()),
            ];

            if let Ok(info) = ServiceInfo::new(
                service_type,
                &state_mdns.local_name,
                &host_fqdn,
                &ip,
                SYNCSYSTEMS_PORT,
                &props[..],
            ) {
                let _ = mdns.register(info);
            }

            if let Ok(receiver) = mdns.browse(service_type) {
                while let Ok(event) = receiver.recv() {
                    if let ServiceEvent::ServiceResolved(info) = event {
                        let peer_id = info
                            .get_property_val_str("id")
                            .unwrap_or(info.get_fullname())
                            .to_string();
                        if peer_id == state_mdns.local_id {
                            continue;
                        }
                        if let Some(addr) = info.get_addresses_v4().iter().next() {
                            let peer_ip = addr.to_string();
                            let peer_name = info
                                .get_property_val_str("name")
                                .unwrap_or("SyncNode")
                                .to_string();
                            let os_str = info.get_property_val_str("os").unwrap_or("unknown");
                            let peer_os = match os_str {
                                "macos" => OsKind::Macos,
                                "windows" => OsKind::Windows,
                                "steamos" => OsKind::Steamos,
                                "linux" => OsKind::Linux,
                                "android" => OsKind::Android,
                                _ => OsKind::Unknown,
                            };
                            let port = info.get_port();
                            let st = Arc::clone(&state_mdns);
                            let ah = app_mdns.clone();
                            tauri::async_runtime::spawn(async move {
                                upsert_discovered_peer(
                                    &st,
                                    &ah,
                                    peer_id,
                                    peer_name,
                                    peer_ip,
                                    port,
                                    peer_os,
                                    ConnectionChannel::LanMdns,
                                )
                                .await;
                            });
                        }
                    }
                }
            }
        }
    });

    // 2. Listener Multicast LocalSend v2 (224.0.0.167:53317) para descobrir S25 Ultra automaticamente!
    let state_ls = Arc::clone(&state);
    let app_ls = app.clone();
    tauri::async_runtime::spawn(async move {
        let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, LOCALSEND_PORT);
        if let Ok(sock) = UdpSocket::bind(bind_addr).await {
            let _ = sock.join_multicast_v4(Ipv4Addr::new(224, 0, 0, 167), Ipv4Addr::UNSPECIFIED);
            let mut buf = [0u8; 4096];
            loop {
                if let Ok((len, src)) = sock.recv_from(&mut buf).await {
                    let src_ip = src.ip().to_string();
                    if src_ip == current_lan_ip() {
                        continue;
                    }
                    if let Ok(dto) = serde_json::from_slice::<LocalSendMulticastDto>(&buf[..len]) {
                        let os = match dto.device_type.as_deref() {
                            Some("mobile") => OsKind::Android,
                            _ => OsKind::Unknown,
                        };
                        let alias = dto.alias.unwrap_or_else(|| format!("LocalSend ({src_ip})"));
                        let id = dto.fingerprint.unwrap_or_else(|| format!("localsend-{src_ip}"));
                        let port = dto.port.unwrap_or(LOCALSEND_PORT);
                        upsert_discovered_peer(
                            &state_ls,
                            &app_ls,
                            id,
                            alias,
                            src_ip,
                            port,
                            os,
                            ConnectionChannel::LocalSend,
                        )
                        .await;
                    }
                }
            }
        }
    });

    // 3. Loop periódico de Health Probe (5s) p/ Pinned Hosts, Cross-Subnet e Sunshine
    let state_probe = Arc::clone(&state);
    let app_probe = app;
    tauri::async_runtime::spawn(async move {
        loop {
            refresh_all_peers(&state_probe).await;
            let snapshot: Vec<PeerDevice> = {
                let map = state_probe.peers.read().await;
                let mut list: Vec<PeerDevice> = map.values().cloned().collect();
                list.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
                list
            };
            let _ = app_probe.emit("sync://peers-updated", snapshot);
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn upsert_discovered_peer(
    state: &Arc<AppState>,
    app: &AppHandle,
    id: String,
    name: String,
    ip: String,
    port: u16,
    os: OsKind,
    channel: ConnectionChannel,
) {
    let mut map = state.peers.write().await;

    // Se já tínhamos um preset do mesmo SO ou mesmo IP (ex: S25 Ultra ou MacBook Air M5), atualizamos no lugar!
    let matching_key = map
        .iter()
        .find(|(_, p)| p.ip == ip || (p.id.starts_with("preset-") && p.os == os))
        .map(|(k, _)| k.clone());

    let key = matching_key.unwrap_or_else(|| id.clone());
    let existing_mac = map.get(&key).and_then(|p| p.mac_address.clone());

    map.insert(
        key.clone(),
        PeerDevice {
            id: key,
            name,
            ip,
            port,
            os,
            channel,
            online: true,
            latency_ms: Some(2),
            battery_percent: None,
            charging: None,
            mac_address: existing_mac,
            sunshine_running: false,
            sunshine_variant: None,
            moonlight_installed: false,
            last_seen_epoch: Utc::now().timestamp(),
        },
    );

    let mut list: Vec<PeerDevice> = map.values().cloned().collect();
    list.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    drop(map);
    let _ = app.emit("sync://peers-updated", list);
}

pub async fn refresh_all_peers(state: &Arc<AppState>) {
    let local_ip = current_lan_ip();
    let entries: Vec<(String, PeerDevice)> = {
        let map = state.peers.read().await;
        map.iter()
            .filter(|(_, p)| p.ip != local_ip)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };

    for (key, mut peer) in entries {
        let info_url = format!("http://{}:{}/api/v1/info", peer.ip, peer.port);
        let started = Instant::now();
        let mut updated = false;

        if let Ok(resp) = state
            .http_client
            .get(&info_url)
            .timeout(Duration::from_millis(850))
            .send()
            .await
        {
            if let Ok(remote_info) = resp.json::<PeerDevice>().await {
                peer.online = true;
                peer.latency_ms = Some(started.elapsed().as_millis() as u64);
                peer.name = remote_info.name;
                peer.os = remote_info.os;
                peer.battery_percent = remote_info.battery_percent;
                peer.charging = remote_info.charging;
                peer.sunshine_running = remote_info.sunshine_running;
                peer.sunshine_variant = remote_info.sunshine_variant;
                peer.moonlight_installed = remote_info.moonlight_installed;
                if peer.mac_address.is_none() {
                    peer.mac_address = remote_info.mac_address;
                }
                peer.last_seen_epoch = Utc::now().timestamp();
                updated = true;
            }
        }

        if !updated {
            // Fallback: testa Sunshine (47989), LocalSend (53317) ou SSH (22) para detectar host ativo mesmo sem o daemon aberto!
            let (sunshine_lat, ls_lat, ssh_lat) = tokio::join!(
                check_tcp_port(&peer.ip, 47989, 500),
                check_tcp_port(&peer.ip, LOCALSEND_PORT, 500),
                check_tcp_port(&peer.ip, 22, 500),
            );
            if let Some(lat) = sunshine_lat.or(ls_lat).or(ssh_lat) {
                peer.online = true;
                peer.latency_ms = Some(lat);
                peer.sunshine_running = sunshine_lat.is_some();
                peer.last_seen_epoch = Utc::now().timestamp();
            } else {
                peer.online = false;
                peer.latency_ms = None;
                peer.sunshine_running = false;
            }
        }

        let mut map = state.peers.write().await;
        map.insert(key, peer);
    }
}
