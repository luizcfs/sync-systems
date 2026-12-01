pub mod discovery;
pub mod integrations;
pub mod models;
pub mod transfer;

use discovery::{
    build_local_peer_snapshot, persist_pinned_peers, refresh_all_peers, spawn_discovery_services,
    AppState,
};
use integrations::{
    android_bridge::{detect_android_tools, launch_android_action},
    streaming::{
        get_local_streaming_readiness, probe_remote_streaming_host, smart_wake_and_stream,
        trigger_assisted_install,
    },
    wol::send_wake_on_lan,
};
use models::{
    AndroidToolsStatus, ConnectionChannel, PeerDevice, PinnedPeerConfig, RemoteHostProbe,
    StreamingReadiness, TransferActivity,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, PhysicalPosition, State,
};
use transfer::{push_clipboard, send_files_streaming, spawn_transfer_server};

#[derive(Serialize)]
pub struct BootstrapPayload {
    pub local_device: PeerDevice,
    pub peers: Vec<PeerDevice>,
    pub activities: Vec<TransferActivity>,
    pub streaming: StreamingReadiness,
    pub android_tools: AndroidToolsStatus,
}

#[tauri::command]
async fn get_bootstrap_state(state: State<'_, Arc<AppState>>) -> Result<BootstrapPayload, String> {
    let local_device = build_local_peer_snapshot(&state).await;
    let peers = {
        let map = state.peers.read().await;
        let mut v: Vec<PeerDevice> = map.values().cloned().collect();
        v.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
        v
    };
    let activities = state.activities.read().await.clone();
    let streaming = get_local_streaming_readiness().await;
    let android_tools = detect_android_tools();

    Ok(BootstrapPayload {
        local_device,
        peers,
        activities,
        streaming,
        android_tools,
    })
}

#[tauri::command]
async fn refresh_ecosystem(state: State<'_, Arc<AppState>>) -> Result<BootstrapPayload, String> {
    refresh_all_peers(&state).await;
    get_bootstrap_state(state).await
}

#[tauri::command]
async fn wake_peer(mac: String, ip: Option<String>) -> Result<String, String> {
    let sent = send_wake_on_lan(&mac, ip.as_deref())?;
    Ok(format!(
        "⚡ Pacote Wake-on-LAN enviado para {} ({})",
        mac,
        sent.join(", ")
    ))
}

#[tauri::command]
async fn probe_streaming_host(ip: String) -> Result<RemoteHostProbe, String> {
    Ok(probe_remote_streaming_host(&ip).await)
}

#[tauri::command]
async fn start_game_stream(
    ip: String,
    mac: Option<String>,
    app_name: Option<String>,
) -> Result<String, String> {
    let target_app = app_name.unwrap_or_else(|| "Desktop".to_string());
    smart_wake_and_stream(mac, ip, target_app).await
}

#[tauri::command]
async fn install_streaming_component(component: String) -> Result<String, String> {
    trigger_assisted_install(&component)
}

#[tauri::command]
async fn push_clipboard_to_peer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_id: String,
    text: Option<String>,
) -> Result<String, String> {
    push_clipboard(&app, &state, &peer_id, text).await
}

#[tauri::command]
async fn send_files_to_peer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_id: String,
    paths: Vec<String>,
) -> Result<String, String> {
    send_files_streaming(&app, &state, &peer_id, paths).await
}

#[tauri::command]
async fn save_pinned_peer(
    state: State<'_, Arc<AppState>>,
    peer: PinnedPeerConfig,
) -> Result<Vec<PeerDevice>, String> {
    {
        let mut pinned = state.pinned.write().await;
        if let Some(existing) = pinned.iter_mut().find(|p| p.id == peer.id) {
            *existing = peer.clone();
        } else {
            pinned.push(peer.clone());
        }
        persist_pinned_peers(&pinned);
    }

    {
        let mut map = state.peers.write().await;
        map.insert(
            peer.id.clone(),
            PeerDevice {
                id: peer.id,
                name: peer.name,
                ip: peer.ip,
                port: peer.port,
                os: peer.os,
                channel: ConnectionChannel::PinnedHost,
                online: false,
                latency_ms: None,
                battery_percent: None,
                charging: None,
                mac_address: peer.mac_address,
                sunshine_running: false,
                sunshine_variant: None,
                moonlight_installed: false,
                last_seen_epoch: 0,
            },
        );
    }

    refresh_all_peers(&state).await;
    let map = state.peers.read().await;
    let mut list: Vec<PeerDevice> = map.values().cloned().collect();
    list.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    Ok(list)
}

#[tauri::command]
async fn run_android_tool(action: String, ip: Option<String>) -> Result<String, String> {
    launch_android_action(&action, ip.as_deref())
}

#[tauri::command]
async fn toggle_hub_window(app: AppHandle, force_open: Option<bool>) -> Result<(), String> {
    if let Some(hub) = app.get_webview_window("hub") {
        let visible = hub.is_visible().unwrap_or(false);
        let should_show = force_open.unwrap_or(!visible);
        if should_show {
            let _ = hub.show();
            let _ = hub.set_focus();
        } else {
            let _ = hub.hide();
        }
    }
    Ok(())
}

fn position_droplet_top_center(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("droplet") {
        if let Ok(Some(monitor)) = win.primary_monitor() {
            let screen_size = monitor.size();
            let win_size = win.outer_size().unwrap_or(tauri::PhysicalSize {
                width: 440,
                height: 168,
            });
            let x = ((screen_size.width as i32) - (win_size.width as i32)) / 2;
            #[cfg(target_os = "macos")]
            let y = 0;
            #[cfg(not(target_os = "macos"))]
            let y = 6;
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }
}

fn setup_tray(app: &AppHandle, state: Arc<AppState>) -> Result<(), Box<dyn std::error::Error>> {
    let open_hub = MenuItem::with_id(app, "open_hub", "Abrir Painel SyncSystems", true, None::<&str>)?;
    let toggle_drop = MenuItem::with_id(app, "toggle_drop", "Mostrar/Ocultar Gota no Topo", true, None::<&str>)?;
    let wake_host = MenuItem::with_id(app, "wake_host", "⚡ Acordar Host Principal (WoL)", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Sair do SyncSystems", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_hub, &toggle_drop, &wake_host, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("SyncSystems • Ecossistema Conectado")
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open_hub" => {
                if let Some(hub) = app.get_webview_window("hub") {
                    let _ = hub.show();
                    let _ = hub.set_focus();
                }
            }
            "toggle_drop" => {
                if let Some(drop_win) = app.get_webview_window("droplet") {
                    if drop_win.is_visible().unwrap_or(false) {
                        let _ = drop_win.hide();
                    } else {
                        let _ = drop_win.show();
                    }
                }
            }
            "wake_host" => {
                let st = Arc::clone(&state);
                tauri::async_runtime::spawn(async move {
                    let target = {
                        let map = st.peers.read().await;
                        map.values()
                            .find(|p| p.mac_address.is_some())
                            .map(|p| (p.mac_address.clone().unwrap_or_default(), p.ip.clone()))
                    };
                    if let Some((mac, ip)) = target {
                        let _ = send_wake_on_lan(&mac, Some(&ip));
                    }
                });
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Some(hub) = tray.app_handle().get_webview_window("hub") {
                    let _ = hub.show();
                    let _ = hub.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared_state = AppState::new();

    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(shared_state.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            position_droplet_top_center(&handle);
            let _ = setup_tray(&handle, Arc::clone(&shared_state));

            spawn_transfer_server(handle.clone(), Arc::clone(&shared_state));
            spawn_discovery_services(handle, Arc::clone(&shared_state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            refresh_ecosystem,
            wake_peer,
            probe_streaming_host,
            start_game_stream,
            install_streaming_component,
            push_clipboard_to_peer,
            send_files_to_peer,
            save_pinned_peer,
            run_android_tool,
            toggle_hub_window,
        ])
        .run(tauri::generate_context!())
        .expect("erro fatal ao iniciar aplicação Tauri SyncSystems");
}
