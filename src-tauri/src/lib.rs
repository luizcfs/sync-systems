pub mod discovery;
pub mod integrations;
pub mod models;
pub mod transfer;

use discovery::{
    build_local_peer_snapshot, persist_pinned_peers, persist_settings, refresh_all_peers,
    scan_local_subnet, sorted_peers_snapshot, spawn_discovery_services, AppState,
};
use integrations::{
    android_bridge::{detect_android_tools, launch_android_action},
    autostart::{is_autostart_enabled, set_autostart_enabled as toggle_os_autostart},
    power::send_remote_power_command,
    streaming::{
        get_local_streaming_readiness, open_url_or_path, probe_remote_streaming_host,
        repair_windows_sunshine_host, smart_wake_and_stream, trigger_assisted_install,
    },
    updater::{check_github_updates, open_validated_release_url, CURRENT_VERSION},
    wol::send_wake_on_lan,
};
use models::{
    AndroidToolsStatus, AppSettings, ConnectionChannel, PeerDevice, PinnedPeerConfig, PowerAction,
    RemoteHostProbe, StreamingReadiness, TransferActivity, UpdateInfo, LOCALSEND_PORT,
};
use serde::Serialize;
use std::sync::{Arc, OnceLock};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, State,
};
use transfer::{downloads_sync_dir, push_clipboard, send_files_streaming, spawn_transfer_server};

#[derive(Serialize)]
pub struct BootstrapPayload {
    pub local_device: PeerDevice,
    pub peers: Vec<PeerDevice>,
    pub activities: Vec<TransferActivity>,
    pub streaming: StreamingReadiness,
    pub android_tools: AndroidToolsStatus,
    pub settings: AppSettings,
    /// `true` quando o app foi aberto no Gaming Mode do Steam Deck (gamescope) ou via `--gaming`/`--deck`.
    pub gaming_mode: bool,
    pub autostart_enabled: bool,
    pub app_version: String,
}

static GAMING_MODE: OnceLock<bool> = OnceLock::new();

/// Detecta (uma única vez por processo) se o SyncSystems deve rodar no Modo Gaming (Console Hub).
///
/// Condições (qualquer uma):
/// 1. Argumento `--gaming` ou `--deck`;
/// 2. Variável `SYNCSYSTEMS_GAMING=1`;
/// 3. Linux: `GAMESCOPE_WAYLAND_DISPLAY` presente OU (`SteamDeck=1` fora de uma sessão KDE).
pub fn is_gaming_mode() -> bool {
    *GAMING_MODE.get_or_init(detect_gaming_mode)
}

fn detect_gaming_mode() -> bool {
    if std::env::args().any(|a| a == "--gaming" || a == "--deck") {
        return true;
    }
    if std::env::var("SYNCSYSTEMS_GAMING").as_deref() == Ok("1") {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some() {
            return true;
        }
        let is_steam_deck = std::env::var("SteamDeck").as_deref() == Ok("1");
        let outside_kde = std::env::var("XDG_CURRENT_DESKTOP")
            .map(|d| !d.to_lowercase().contains("kde"))
            .unwrap_or(true);
        if is_steam_deck && outside_kde {
            return true;
        }
    }
    false
}

#[tauri::command]
async fn get_bootstrap_state(state: State<'_, Arc<AppState>>) -> Result<BootstrapPayload, String> {
    let local_device = build_local_peer_snapshot(&state).await;
    let peers = sorted_peers_snapshot(&state).await;
    let activities = state.activities.read().await.clone();
    let streaming = get_local_streaming_readiness().await;
    let android_tools = detect_android_tools();
    let settings = state.settings.read().await.clone();
    let autostart_enabled = is_autostart_enabled();

    Ok(BootstrapPayload {
        local_device,
        peers,
        activities,
        streaming,
        android_tools,
        settings,
        gaming_mode: is_gaming_mode(),
        autostart_enabled,
        app_version: CURRENT_VERSION.to_string(),
    })
}

/// Consulta leve (sem varredura de rede) usada pelo `App.tsx` p/ decidir entre Hub e GamingWindow no boot.
#[tauri::command]
fn get_gaming_mode() -> bool {
    is_gaming_mode()
}

/// Encerra o processo inteiro. No Gaming Mode não há bandeja nem botão X: é o "Sair para a Steam".
#[tauri::command]
fn exit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
async fn refresh_ecosystem(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<BootstrapPayload, String> {
    scan_local_subnet(&state, &app).await;
    refresh_all_peers(&state).await;
    get_bootstrap_state(state).await
}

#[tauri::command]
async fn set_auto_clipboard_sync(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<AppSettings, String> {
    let updated = {
        let mut s = state.settings.write().await;
        s.auto_clipboard_sync = enabled;
        persist_settings(&s);
        s.clone()
    };
    let _ = app.emit("sync://settings-updated", updated.clone());
    Ok(updated)
}

#[tauri::command]
async fn set_allow_remote_power(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<AppSettings, String> {
    let updated = {
        let mut s = state.settings.write().await;
        s.allow_remote_power = enabled;
        persist_settings(&s);
        s.clone()
    };
    let _ = app.emit("sync://settings-updated", updated.clone());
    Ok(updated)
}

#[tauri::command]
async fn send_remote_power(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_id: String,
    action: PowerAction,
) -> Result<String, String> {
    send_remote_power_command(&app, &state, &peer_id, action).await
}

#[tauri::command]
fn get_autostart_enabled() -> Result<bool, String> {
    Ok(is_autostart_enabled())
}

#[tauri::command]
fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    toggle_os_autostart(enabled)
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateInfo, String> {
    check_github_updates().await
}

#[tauri::command]
fn open_release_url(url: String) -> Result<String, String> {
    open_validated_release_url(&url)
}

#[tauri::command]
async fn delete_peer(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer_id: String,
) -> Result<Vec<PeerDevice>, String> {
    let removed_ip = {
        let mut map = state.peers.write().await;
        map.remove(&peer_id).map(|p| p.ip)
    };

    {
        let mut pinned = state.pinned.write().await;
        pinned.retain(|p| {
            if p.id == peer_id {
                return false;
            }
            if let Some(ref rip) = removed_ip {
                if &p.ip == rip {
                    return false;
                }
            }
            true
        });
        persist_pinned_peers(&pinned);
    }

    let list = sorted_peers_snapshot(&state).await;
    let _ = app.emit("sync://peers-updated", list.clone());
    Ok(list)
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
async fn open_sunshine_pin_page(ip: String) -> Result<String, String> {
    let url = format!("https://{ip}:47990/pin");
    open_url_or_path(&url)
}

#[tauri::command]
async fn open_downloads_folder() -> Result<String, String> {
    let dir = downloads_sync_dir();
    let _ = std::fs::create_dir_all(&dir);
    open_url_or_path(&dir.to_string_lossy())
}

#[tauri::command]
async fn install_streaming_component(component: String) -> Result<String, String> {
    trigger_assisted_install(&component)
}

#[tauri::command]
async fn repair_sunshine_host(
    state: State<'_, Arc<AppState>>,
    action: String,
) -> Result<String, String> {
    let local = build_local_peer_snapshot(&state).await;
    repair_windows_sunshine_host(&action, &local.ip, &local.name)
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
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    peer: PinnedPeerConfig,
) -> Result<Vec<PeerDevice>, String> {
    {
        let mut pinned = state.pinned.write().await;
        if let Some(existing) = pinned.iter_mut().find(|p| p.id == peer.id || p.ip == peer.ip) {
            *existing = peer.clone();
        } else {
            pinned.push(peer.clone());
        }
        persist_pinned_peers(&pinned);
    }

    {
        let mut map = state.peers.write().await;
        // Se havia outro registro com mesmo ID ou mesmo IP, substitui no lugar sem duplicar!
        let duplicate_keys: Vec<String> = map
            .iter()
            .filter(|(k, v)| *k != &peer.id && v.ip == peer.ip)
            .map(|(k, _)| k.clone())
            .collect();
        for k in duplicate_keys {
            map.remove(&k);
        }

        let channel = if peer.port == LOCALSEND_PORT {
            ConnectionChannel::LocalSend
        } else {
            ConnectionChannel::PinnedHost
        };

        map.insert(
            peer.id.clone(),
            PeerDevice {
                id: peer.id,
                name: peer.name,
                ip: peer.ip,
                port: peer.port,
                os: peer.os,
                channel,
                online: false,
                latency_ms: None,
                battery_percent: None,
                charging: None,
                mac_address: peer.mac_address,
                sunshine_running: false,
                sunshine_variant: None,
                moonlight_installed: false,
                protocol: None,
                last_seen_epoch: 0,
            },
        );
    }

    refresh_all_peers(&state).await;
    let list = sorted_peers_snapshot(&state).await;
    let _ = app.emit("sync://peers-updated", list.clone());
    Ok(list)
}

#[tauri::command]
async fn run_android_tool(action: String, ip: Option<String>) -> Result<String, String> {
    launch_android_action(&action, ip.as_deref())
}

fn set_hub_visibility(app: &AppHandle, should_show: bool) {
    if is_gaming_mode() {
        // No gamescope não existe bandeja nem Gota: o Hub é a única superfície e nunca deve sumir.
        if let Some(drop_win) = app.get_webview_window("droplet") {
            let _ = drop_win.hide();
        }
        if let Some(hub) = app.get_webview_window("hub") {
            let _ = hub.show();
            let _ = hub.set_focus();
        }
        return;
    }

    if let Some(hub) = app.get_webview_window("hub") {
        if should_show {
            // Oculta a Gota alwaysOnTop enquanto o Hub estiver aberto p/ nunca sobrepor a barra de abas em telas 1280x800 (Deck)
            if let Some(drop_win) = app.get_webview_window("droplet") {
                let _ = drop_win.hide();
            }
            let _ = hub.show();
            #[cfg(target_os = "windows")]
            apply_hub_dwm_attributes(&hub);
            #[cfg(target_os = "linux")]
            apply_linux_kwin_blur();
            let _ = hub.set_focus();
        } else {
            let _ = hub.hide();
            if let Some(drop_win) = app.get_webview_window("droplet") {
                let _ = drop_win.show();
                position_droplet_top_center(app);
            }
        }
    }
}

#[tauri::command]
async fn toggle_hub_window(app: AppHandle, force_open: Option<bool>) -> Result<(), String> {
    if let Some(hub) = app.get_webview_window("hub") {
        let visible = hub.is_visible().unwrap_or(false);
        let should_show = force_open.unwrap_or(!visible);
        set_hub_visibility(&app, should_show);
    }
    Ok(())
}

/// Ativa o efeito nativo de blur do KDE Plasma / KWin (SteamOS Desktop Mode) na janela Hub via XWayland!
#[cfg(target_os = "linux")]
fn apply_linux_kwin_blur() {
    use integrations::streaming::clean_host_command;
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(120));
        let _ = clean_host_command("xprop")
            .args([
                "-name",
                "SyncSystems",
                "-f",
                "_KDE_NET_WM_BLUR_BEHIND_REGION",
                "32c",
                "-set",
                "_KDE_NET_WM_BLUR_BEHIND_REGION",
                "0",
            ])
            .output();
    });
}

fn position_droplet_top_center(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("droplet") {
        let _ = win.set_shadow(false);
        if let Ok(Some(monitor)) = win.primary_monitor() {
            let screen_size = monitor.size();
            let win_size = win.outer_size().unwrap_or(tauri::PhysicalSize {
                width: 460,
                height: 64,
            });
            let x = ((screen_size.width as i32) - (win_size.width as i32)) / 2;
            #[cfg(target_os = "macos")]
            let y = 0;
            #[cfg(not(target_os = "macos"))]
            let y = 4;
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn frameless_subclass_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    umsg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    uidsubclass: usize,
    _dwrefdata: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, STYLESTRUCT, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCPAINT, WM_STYLECHANGING,
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    match umsg {
        WM_STYLECHANGING if wparam == (GWL_STYLE as usize) && lparam != 0 => {
            let ss = &mut *(lparam as *mut STYLESTRUCT);
            if uidsubclass == 1 {
                let forbidden =
                    WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
                ss.styleNew = (ss.styleNew & !forbidden) | WS_POPUP;
            } else {
                let forbidden = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
                ss.styleNew = (ss.styleNew & !forbidden) | WS_POPUP;
            }
            0
        }
        WM_NCCALCSIZE => 0,
        WM_NCACTIVATE => DefSubclassProc(hwnd, umsg, wparam, -1),
        WM_NCPAINT => 0,
        _ => DefSubclassProc(hwnd, umsg, wparam, lparam),
    }
}

#[cfg(target_os = "windows")]
fn apply_hub_dwm_attributes(hub_win: &tauri::WebviewWindow) {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMNCRP_ENABLED,
        DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows_sys::Win32::UI::Controls::{
        SetWindowThemeAttribute, MARGINS, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION,
        WTNCA_NODRAWICON, WTNCA_NOMIRRORHELP, WTNCA_NOSYSMENU,
    };
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
    };

    const DWM_COLOR_NONE: u32 = 0xFFFFFFFE;
    const DWMSBT_TRANSIENTWINDOW_ACRYLIC: i32 = 3;

    let hide_nc_glyphs = WTA_OPTIONS {
        dwFlags: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU | WTNCA_NOMIRRORHELP,
        dwMask: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU | WTNCA_NOMIRRORHELP,
    };

    if let Ok(hwnd_raw) = hub_win.hwnd() {
        let hwnd = hwnd_raw.0 as *mut c_void;
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(frameless_subclass_proc), 2, 0);

            let _ = SetWindowThemeAttribute(
                hwnd,
                WTA_NONCLIENT,
                &hide_nc_glyphs as *const _ as *const c_void,
                size_of::<WTA_OPTIONS>() as u32,
            );

            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let forbidden = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
            SetWindowLongPtrW(hwnd, GWL_STYLE, ((style & !forbidden) | WS_POPUP) as isize);

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex_style & !WS_EX_WINDOWEDGE) as isize);

            let full_glass = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let dwm_enabled: i32 = DWMNCRP_ENABLED;
            let dark_mode: i32 = 1;
            let backdrop_acrylic: i32 = DWMSBT_TRANSIENTWINDOW_ACRYLIC;
            let round_corners: i32 = DWMWCP_ROUND;
            let no_border: u32 = DWM_COLOR_NONE;

            let _ = DwmExtendFrameIntoClientArea(hwnd, &full_glass);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY as u32,
                &dwm_enabled as *const _ as *const c_void,
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &dark_mode as *const _ as *const c_void,
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                &backdrop_acrylic as *const _ as *const c_void,
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &round_corners as *const _ as *const c_void,
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                &no_border as *const _ as *const c_void,
                4,
            );

            let _ = SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(target_os = "windows")]
fn configure_windows_dwm_chrome(app: &AppHandle) {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMNCRP_ENABLED,
        DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_DONOTROUND,
    };
    use windows_sys::Win32::UI::Controls::{
        SetWindowThemeAttribute, MARGINS, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION,
        WTNCA_NODRAWICON, WTNCA_NOMIRRORHELP, WTNCA_NOSYSMENU,
    };
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    const DWM_COLOR_NONE: u32 = 0xFFFFFFFE;

    let hide_nc_glyphs = WTA_OPTIONS {
        dwFlags: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU | WTNCA_NOMIRRORHELP,
        dwMask: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU | WTNCA_NOMIRRORHELP,
    };

    if let Some(drop_win) = app.get_webview_window("droplet") {
        if let Ok(hwnd_raw) = drop_win.hwnd() {
            let hwnd = hwnd_raw.0 as *mut c_void;
            unsafe {
                let _ = SetWindowSubclass(hwnd, Some(frameless_subclass_proc), 1, 0);

                let _ = SetWindowThemeAttribute(
                    hwnd,
                    WTA_NONCLIENT,
                    &hide_nc_glyphs as *const _ as *const c_void,
                    size_of::<WTA_OPTIONS>() as u32,
                );

                let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                let forbidden =
                    WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
                let clean_style = ((style & !forbidden) | WS_POPUP) as isize;
                SetWindowLongPtrW(hwnd, GWL_STYLE, clean_style);

                let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex_style & !WS_EX_WINDOWEDGE) as isize);

                let dwm_enabled: i32 = DWMNCRP_ENABLED;
                let no_round: i32 = DWMWCP_DONOTROUND;
                let no_border: u32 = DWM_COLOR_NONE;
                let zero_margins = MARGINS {
                    cxLeftWidth: 0,
                    cxRightWidth: 0,
                    cyTopHeight: 0,
                    cyBottomHeight: 0,
                };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &zero_margins);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY as u32,
                    &dwm_enabled as *const _ as *const c_void,
                    4,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    &no_round as *const _ as *const c_void,
                    4,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR as u32,
                    &no_border as *const _ as *const c_void,
                    4,
                );

                let _ = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    if let Some(hub_win) = app.get_webview_window("hub") {
        apply_hub_dwm_attributes(&hub_win);
    }
}

/// Gaming Mode (gamescope): oculta a Gota alwaysOnTop (o gamescope a esticaria p/ 1280x800 e
/// bloquearia a tela) e entrega o Hub em tela cheia 1280x800 com foco imediato.
fn configure_gaming_mode_windows(app: &AppHandle) {
    if let Some(drop_win) = app.get_webview_window("droplet") {
        let _ = drop_win.hide();
    }
    if let Some(hub) = app.get_webview_window("hub") {
        let _ = hub.set_size(tauri::LogicalSize::new(1280.0, 800.0));
        #[cfg(target_os = "linux")]
        {
            let _ = hub.set_fullscreen(true);
        }
        #[cfg(not(target_os = "linux"))]
        {
            // macOS/Windows (`--gaming` p/ testes): janela 1280x800 centralizada, sem tocar no DWM/vibrancy.
            let _ = hub.center();
        }
        let _ = hub.show();
        let _ = hub.set_focus();
    }
}

fn setup_tray(app: &AppHandle, state: Arc<AppState>) -> Result<(), Box<dyn std::error::Error>> {
    let open_hub = MenuItem::with_id(app, "open_hub", "Abrir Painel SyncSystems", true, None::<&str>)?;
    let toggle_drop =
        MenuItem::with_id(app, "toggle_drop", "Mostrar/Ocultar Gota no Topo", true, None::<&str>)?;
    let wake_host =
        MenuItem::with_id(app, "wake_host", "⚡ Acordar Host Principal (WoL)", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Sair do SyncSystems", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_hub, &toggle_drop, &wake_host, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("SyncSystems • Ecossistema Conectado")
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open_hub" => {
                set_hub_visibility(app, true);
            }
            "toggle_drop" => {
                if let Some(drop_win) = app.get_webview_window("droplet") {
                    if drop_win.is_visible().unwrap_or(false) {
                        let _ = drop_win.hide();
                    } else {
                        let _ = drop_win.show();
                        position_droplet_top_center(app);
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
                set_hub_visibility(tray.app_handle(), true);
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
            let gaming = is_gaming_mode();
            if !gaming {
                position_droplet_top_center(&handle);
            }
            #[cfg(target_os = "windows")]
            configure_windows_dwm_chrome(&handle);
            #[cfg(target_os = "linux")]
            {
                if !gaming {
                    apply_linux_kwin_blur();
                }
            }
            if gaming {
                configure_gaming_mode_windows(&handle);
            }
            let _ = setup_tray(&handle, Arc::clone(&shared_state));

            spawn_transfer_server(handle.clone(), Arc::clone(&shared_state));
            spawn_discovery_services(handle, Arc::clone(&shared_state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            refresh_ecosystem,
            set_auto_clipboard_sync,
            delete_peer,
            wake_peer,
            probe_streaming_host,
            start_game_stream,
            open_sunshine_pin_page,
            open_downloads_folder,
            install_streaming_component,
            repair_sunshine_host,
            push_clipboard_to_peer,
            send_files_to_peer,
            save_pinned_peer,
            run_android_tool,
            toggle_hub_window,
            get_gaming_mode,
            exit_app,
            send_remote_power,
            set_allow_remote_power,
            get_autostart_enabled,
            set_autostart_enabled,
            check_for_updates,
            open_release_url,
        ])
        .run(tauri::generate_context!())
        .expect("erro fatal ao iniciar aplicação Tauri SyncSystems");
}
