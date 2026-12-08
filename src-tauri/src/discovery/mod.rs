use crate::integrations::streaming::{
    check_tcp_port, detect_moonlight_binary, detect_sunshine_or_apollo,
};
use crate::models::{
    AppSettings, ConnectionChannel, OsKind, PeerDevice, PinnedPeerConfig, TransferActivity,
    LOCALSEND_PORT, SYNCSYSTEMS_PORT,
};
use chrono::Utc;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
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
use tokio::sync::{RwLock, Semaphore};

pub struct AppState {
    pub local_id: String,
    pub local_name: String,
    pub peers: RwLock<HashMap<String, PeerDevice>>,
    pub pinned: RwLock<Vec<PinnedPeerConfig>>,
    pub activities: RwLock<Vec<TransferActivity>>,
    pub settings: RwLock<AppSettings>,
    pub last_observed_clipboard: RwLock<String>,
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
        let pinned_list = load_pinned_peers(&config_dir);
        let settings = load_settings(&config_dir);

        let local_ip = current_lan_ip();
        let local_os = detect_local_os();
        let mut initial_peers = HashMap::new();
        for p in &pinned_list {
            if is_self_peer(&p.ip, p.os, &p.name, &local_ip, local_os, &local_name) {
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
                    channel: if p.port == LOCALSEND_PORT {
                        ConnectionChannel::LocalSend
                    } else {
                        ConnectionChannel::PinnedHost
                    },
                    online: false,
                    latency_ms: None,
                    battery_percent: None,
                    charging: None,
                    mac_address: p.mac_address.clone(),
                    sunshine_running: false,
                    sunshine_variant: None,
                    moonlight_installed: false,
                    protocol: None,
                    last_seen_epoch: 0,
                },
            );
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap_or_default();

        Arc::new(Self {
            local_id,
            local_name,
            peers: RwLock::new(initial_peers),
            pinned: RwLock::new(pinned_list),
            activities: RwLock::new(Vec::new()),
            settings: RwLock::new(settings),
            last_observed_clipboard: RwLock::new(String::new()),
            http_client,
        })
    }
}

fn is_self_peer(
    peer_ip: &str,
    peer_os: OsKind,
    peer_name: &str,
    local_ip: &str,
    local_os: OsKind,
    local_name: &str,
) -> bool {
    if peer_ip == local_ip || peer_ip == "127.0.0.1" || peer_ip == "localhost" {
        return true;
    }
    if peer_os == local_os && peer_name.eq_ignore_ascii_case(local_name) {
        return true;
    }
    if local_os == OsKind::Steamos && peer_ip.eq_ignore_ascii_case("steamdeck.local") {
        return true;
    }
    false
}

pub fn config_dir_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".syncsystems")
}

fn load_pinned_peers(config_dir: &PathBuf) -> Vec<PinnedPeerConfig> {
    let peers_file = config_dir.join("peers.json");
    if let Ok(raw) = fs::read_to_string(&peers_file) {
        if let Ok(parsed) = serde_json::from_str::<Vec<PinnedPeerConfig>>(&raw) {
            return parsed;
        }
    }
    // Sem presets fantasmas (.local): a descoberta mDNS + varredura rápida /24 encontra apenas dispositivos reais!
    Vec::new()
}

pub fn persist_pinned_peers(list: &[PinnedPeerConfig]) {
    let peers_file = config_dir_path().join("peers.json");
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = fs::write(peers_file, json);
    }
}

fn load_settings(config_dir: &PathBuf) -> AppSettings {
    let file = config_dir.join("settings.json");
    if let Ok(raw) = fs::read_to_string(&file) {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
            return parsed;
        }
    }
    AppSettings::default()
}

pub fn persist_settings(settings: &AppSettings) {
    let file = config_dir_path().join("settings.json");
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(file, json);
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
                        .map(|s| {
                            s.to_lowercase().contains("charging")
                                && !s.to_lowercase().contains("discharging")
                        })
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
        protocol: Some("http".to_string()),
        last_seen_epoch: Utc::now().timestamp(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSendAnnouncementDto {
    pub alias: String,
    pub version: String,
    #[serde(rename = "deviceModel")]
    pub device_model: Option<String>,
    #[serde(rename = "deviceType")]
    pub device_type: Option<String>,
    pub fingerprint: String,
    pub port: Option<u16>,
    pub protocol: Option<String>,
    pub download: Option<bool>,
    pub announce: Option<bool>,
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
                            if peer_ip == current_lan_ip() {
                                continue;
                            }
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
                                    Some("http".to_string()),
                                )
                                .await;
                            });
                        }
                    }
                }
            }
        }
    });

    // 2. Multicast LocalSend v2 (Escuta + Anúncio ativo 224.0.0.167:53317 para o S25 Ultra nos ver na hora!)
    let state_ls = Arc::clone(&state);
    let app_ls = app.clone();
    tauri::async_runtime::spawn(async move {
        let multicast_ip = Ipv4Addr::new(224, 0, 0, 167);
        let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, LOCALSEND_PORT);
        if let Ok(sock) = UdpSocket::bind(bind_addr).await {
            let _ = sock.join_multicast_v4(multicast_ip, Ipv4Addr::UNSPECIFIED);
            let sock = Arc::new(sock);

            // Anúncio periódico p/ o app LocalSend do Android encontrar Mac/Windows/Deck automaticamente
            let sock_tx = Arc::clone(&sock);
            let st_tx = Arc::clone(&state_ls);
            tauri::async_runtime::spawn(async move {
                let dest = SocketAddrV4::new(multicast_ip, LOCALSEND_PORT);
                loop {
                    let msg = LocalSendAnnouncementDto {
                        alias: st_tx.local_name.clone(),
                        version: "2.1".to_string(),
                        device_model: Some("SyncSystems".to_string()),
                        device_type: Some("desktop".to_string()),
                        fingerprint: st_tx.local_id.clone(),
                        port: Some(LOCALSEND_PORT),
                        protocol: Some("http".to_string()),
                        download: Some(false),
                        announce: Some(true),
                    };
                    if let Ok(bytes) = serde_json::to_vec(&msg) {
                        let _ = sock_tx.send_to(&bytes, dest).await;
                    }
                    tokio::time::sleep(Duration::from_secs(12)).await;
                }
            });

            let mut buf = [0u8; 4096];
            loop {
                if let Ok((len, src)) = sock.recv_from(&mut buf).await {
                    let src_ip = src.ip().to_string();
                    if src_ip == current_lan_ip() {
                        continue;
                    }
                    if let Ok(dto) =
                        serde_json::from_slice::<LocalSendAnnouncementDto>(&buf[..len])
                    {
                        if dto.fingerprint == state_ls.local_id {
                            continue;
                        }
                        let os = match dto.device_type.as_deref() {
                            Some("mobile") => OsKind::Android,
                            _ => OsKind::Unknown,
                        };
                        let port = dto.port.unwrap_or(LOCALSEND_PORT);
                        upsert_discovered_peer(
                            &state_ls,
                            &app_ls,
                            dto.fingerprint,
                            dto.alias,
                            src_ip,
                            port,
                            os,
                            ConnectionChannel::LocalSend,
                            dto.protocol,
                        )
                        .await;
                    }
                }
            }
        }
    });

    // 3. Varredura TCP rápida /24 (atravessa firewalld do SteamOS sem precisar de UDP mDNS!) + Health Probe
    let state_probe = Arc::clone(&state);
    let app_probe = app;
    tauri::async_runtime::spawn(async move {
        let mut tick: u64 = 0;
        loop {
            if tick % 6 == 0 {
                // Roda no segundo 0 e depois a cada 30s (~1s de duração c/ 64 conexões concorrentes)
                scan_local_subnet(&state_probe, &app_probe).await;
            }
            refresh_all_peers(&state_probe).await;
            let snapshot = sorted_peers_snapshot(&state_probe).await;
            let _ = app_probe.emit("sync://peers-updated", snapshot);
            tick = tick.wrapping_add(1);
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

/// Varredura TCP assíncrona ultra-leve na sub-rede /24 local (portas 53319 SyncSystems e 53317 LocalSend).
/// Permite que o Steam Deck encontre Mac, Windows e S25 Ultra em ~1 segundo mesmo com firewalld ativo!
pub async fn scan_local_subnet(state: &Arc<AppState>, app: &AppHandle) {
    let local_ip = current_lan_ip();
    let Ok(ipv4) = local_ip.parse::<Ipv4Addr>() else {
        return;
    };
    if ipv4.is_loopback() {
        return;
    }
    let octets = ipv4.octets();
    let sem = Arc::new(Semaphore::new(64));
    let mut handles = Vec::with_capacity(254);

    for host in 1u8..=254u8 {
        if host == octets[3] {
            continue;
        }
        let target_ip = format!("{}.{}.{}.{}", octets[0], octets[1], octets[2], host);
        let sem_clone = Arc::clone(&sem);
        let st = Arc::clone(state);
        let ah = app.clone();

        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem_clone.acquire().await else {
                return;
            };
            // 1. Checa SyncSystems Desktop (:53319)
            if check_tcp_port(&target_ip, SYNCSYSTEMS_PORT, 260)
                .await
                .is_some()
            {
                let url = format!("http://{target_ip}:{SYNCSYSTEMS_PORT}/api/v1/info");
                if let Ok(resp) = st
                    .http_client
                    .get(&url)
                    .timeout(Duration::from_millis(700))
                    .send()
                    .await
                {
                    if let Ok(info) = resp.json::<PeerDevice>().await {
                        if info.id != st.local_id {
                            upsert_discovered_peer(
                                &st,
                                &ah,
                                info.id,
                                info.name,
                                target_ip,
                                SYNCSYSTEMS_PORT,
                                info.os,
                                ConnectionChannel::LanMdns,
                                Some("http".to_string()),
                            )
                            .await;
                            return;
                        }
                    }
                }
            }

            // 2. Checa LocalSend Android (:53317 HTTPS ou HTTP)
            if check_tcp_port(&target_ip, LOCALSEND_PORT, 260)
                .await
                .is_some()
            {
                for scheme in ["https", "http"] {
                    let url =
                        format!("{scheme}://{target_ip}:{LOCALSEND_PORT}/api/localsend/v2/info");
                    if let Ok(resp) = st
                        .http_client
                        .get(&url)
                        .timeout(Duration::from_millis(800))
                        .send()
                        .await
                    {
                        if let Ok(dto) = resp.json::<LocalSendAnnouncementDto>().await {
                            if dto.fingerprint != st.local_id {
                                let os = match dto.device_type.as_deref() {
                                    Some("mobile") => OsKind::Android,
                                    _ => OsKind::Unknown,
                                };
                                upsert_discovered_peer(
                                    &st,
                                    &ah,
                                    dto.fingerprint,
                                    dto.alias,
                                    target_ip,
                                    LOCALSEND_PORT,
                                    os,
                                    ConnectionChannel::LocalSend,
                                    Some(scheme.to_string()),
                                )
                                .await;
                                break;
                            }
                        }
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }
}

pub async fn upsert_discovered_peer(
    state: &Arc<AppState>,
    app: &AppHandle,
    id: String,
    name: String,
    ip: String,
    port: u16,
    os: OsKind,
    channel: ConnectionChannel,
    protocol: Option<String>,
) {
    if id == state.local_id || ip == current_lan_ip() {
        return;
    }

    let mut map = state.peers.write().await;

    // Mescla por IP ou ID já existente para nunca duplicar cards!
    let matching_key = map
        .iter()
        .find(|(k, p)| *k == &id || p.ip == ip)
        .map(|(k, _)| k.clone());

    let key = matching_key.unwrap_or_else(|| id.clone());
    let existing_mac = map.get(&key).and_then(|p| p.mac_address.clone());
    let preserved_name = map
        .get(&key)
        .filter(|p| p.channel == ConnectionChannel::PinnedHost && !p.name.is_empty())
        .map(|p| p.name.clone())
        .unwrap_or(name);

    map.insert(
        key.clone(),
        PeerDevice {
            id: key,
            name: preserved_name,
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
            protocol,
            last_seen_epoch: Utc::now().timestamp(),
        },
    );

    drop(map);
    let list = sorted_peers_snapshot(state).await;
    let _ = app.emit("sync://peers-updated", list);
}

pub async fn sorted_peers_snapshot(state: &Arc<AppState>) -> Vec<PeerDevice> {
    let map = state.peers.read().await;
    let mut list: Vec<PeerDevice> = map.values().cloned().collect();
    list.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    list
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
        let started = Instant::now();
        let mut updated = false;

        if peer.channel != ConnectionChannel::LocalSend && peer.port != LOCALSEND_PORT {
            let info_url = format!("http://{}:{}/api/v1/info", peer.ip, peer.port);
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
        }

        if !updated && (peer.channel == ConnectionChannel::LocalSend || peer.port == LOCALSEND_PORT)
        {
            let schemes = if peer.protocol.as_deref() == Some("http") {
                ["http", "https"]
            } else {
                ["https", "http"]
            };
            for scheme in schemes {
                let ls_url = format!("{scheme}://{}:{}/api/localsend/v2/info", peer.ip, peer.port);
                if let Ok(resp) = state
                    .http_client
                    .get(&ls_url)
                    .timeout(Duration::from_millis(850))
                    .send()
                    .await
                {
                    if let Ok(dto) = resp.json::<LocalSendAnnouncementDto>().await {
                        peer.online = true;
                        peer.latency_ms = Some(started.elapsed().as_millis() as u64);
                        peer.name = dto.alias;
                        peer.protocol = Some(scheme.to_string());
                        peer.last_seen_epoch = Utc::now().timestamp();
                        updated = true;
                        break;
                    }
                }
            }
        }

        if !updated {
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
