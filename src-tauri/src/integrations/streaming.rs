use crate::discovery::detect_local_os;
use crate::integrations::wol::send_wake_on_lan;
use crate::models::{OsKind, RemoteHostProbe, StreamingReadiness};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;

pub async fn check_tcp_port(ip: &str, port: u16, timeout_ms: u64) -> Option<u64> {
    let addr = format!("{ip}:{port}");
    let start = Instant::now();
    match timeout(Duration::from_millis(timeout_ms), TcpStream::connect(&addr)).await {
        Ok(Ok(_stream)) => Some(start.elapsed().as_millis() as u64),
        _ => None,
    }
}

pub fn detect_sunshine_or_apollo() -> (bool, Option<String>) {
    let candidates: &[(&str, &str)] = match detect_local_os() {
        OsKind::Windows => &[
            (r"C:\Program Files\Apollo\sunshine.exe", "Apollo"),
            (r"C:\Program Files\Apollo\apollo.exe", "Apollo"),
            (r"C:\Program Files\Sunshine\sunshine.exe", "Sunshine"),
            (r"E:\Program Files\Sunshine\sunshine.exe", "Sunshine"),
        ],
        OsKind::Macos => &[
            ("/opt/homebrew/bin/sunshine", "Sunshine"),
            ("/usr/local/bin/sunshine", "Sunshine"),
            ("/Applications/Sunshine.app", "Sunshine"),
        ],
        _ => &[
            ("/usr/bin/sunshine", "Sunshine"),
            ("/var/lib/flatpak/exports/bin/dev.lizardbyte.app.Sunshine", "Sunshine (Flatpak)"),
        ],
    };

    for (path, label) in candidates {
        if Path::new(path).exists() {
            return (true, Some((*label).to_string()));
        }
    }

    if command_exists("sunshine") {
        return (true, Some("Sunshine".to_string()));
    }

    (false, None)
}

pub fn detect_moonlight_binary() -> Option<String> {
    let candidates: &[&str] = match detect_local_os() {
        OsKind::Windows => &[
            r"C:\Program Files\Moonlight Game Streaming\Moonlight.exe",
            r"E:\Program Files\Moonlight Game Streaming\Moonlight.exe",
        ],
        OsKind::Macos => &[
            "/Applications/Moonlight.app/Contents/MacOS/Moonlight",
        ],
        _ => &[
            "/usr/bin/moonlight",
            "/usr/bin/moonlight-qt",
            "/var/lib/flatpak/exports/bin/com.moonlight_stream.Moonlight",
        ],
    };

    for path in candidates {
        if Path::new(path).exists() {
            return Some((*path).to_string());
        }
    }

    if let Some(home) = dirs::home_dir() {
        let user_flatpak = home.join(".local/share/flatpak/exports/bin/com.moonlight_stream.Moonlight");
        if user_flatpak.exists() {
            return Some(user_flatpak.to_string_lossy().to_string());
        }
    }

    if command_exists("moonlight") {
        return Some("moonlight".to_string());
    }

    None
}

fn command_exists(bin: &str) -> bool {
    #[cfg(target_os = "windows")]
    let checker = "where";
    #[cfg(not(target_os = "windows"))]
    let checker = "which";

    Command::new(checker)
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub async fn get_local_streaming_readiness() -> StreamingReadiness {
    let os = detect_local_os();
    let (host_installed, host_variant) = detect_sunshine_or_apollo();
    let host_running = check_tcp_port("127.0.0.1", 47989, 350).await.is_some()
        || check_tcp_port("127.0.0.1", 47990, 350).await.is_some();
    let client_binary_path = detect_moonlight_binary();

    let (install_hint_host, install_hint_client) = match os {
        OsKind::Windows => (
            "winget install -e --id LizardByte.Sunshine".to_string(),
            "winget install -e --id MoonlightGameStreamingProject.Moonlight".to_string(),
        ),
        OsKind::Macos => (
            "brew install lizardbyte/homebrew/sunshine".to_string(),
            "brew install --cask moonlight".to_string(),
        ),
        OsKind::Steamos | OsKind::Linux => (
            "flatpak install -y flathub dev.lizardbyte.app.Sunshine".to_string(),
            "flatpak install -y flathub com.moonlight_stream.Moonlight".to_string(),
        ),
        _ => (
            "Instale Sunshine ou Apollo no Host".to_string(),
            "Instale Moonlight no Cliente".to_string(),
        ),
    };

    StreamingReadiness {
        local_os: os,
        host_installed,
        host_variant,
        host_running,
        web_ui_port: 47990,
        client_installed: client_binary_path.is_some(),
        client_binary_path,
        install_hint_host,
        install_hint_client,
    }
}

pub async fn probe_remote_streaming_host(ip: &str) -> RemoteHostProbe {
    let (http_res, https_res, webui_res, sync_res) = tokio::join!(
        check_tcp_port(ip, 47989, 550),
        check_tcp_port(ip, 47984, 550),
        check_tcp_port(ip, 47990, 550),
        check_tcp_port(ip, 53319, 550),
    );

    let latency_ms = http_res.or(webui_res).or(sync_res).or(https_res);
    let reachable = latency_ms.is_some();

    RemoteHostProbe {
        ip: ip.to_string(),
        reachable,
        sunshine_http_open: http_res.is_some(),
        sunshine_https_open: https_res.is_some(),
        sunshine_webui_open: webui_res.is_some(),
        latency_ms,
    }
}

pub fn launch_moonlight_stream(host_ip: &str, app_name: &str) -> Result<String, String> {
    let bin = detect_moonlight_binary().ok_or_else(|| {
        "Moonlight não encontrado neste sistema. Use o botão 'Instalar Moonlight' na Central Game Stream.".to_string()
    })?;

    if bin.contains("com.moonlight_stream.Moonlight") && command_exists("flatpak") {
        Command::new("flatpak")
            .args(["run", "com.moonlight_stream.Moonlight", "stream", host_ip, app_name])
            .spawn()
            .map_err(|e| format!("Falha ao abrir Moonlight via Flatpak: {e}"))?;
    } else {
        Command::new(&bin)
            .args(["stream", host_ip, app_name])
            .spawn()
            .map_err(|e| format!("Falha ao iniciar Moonlight ({bin}): {e}"))?;
    }

    Ok(format!("Iniciando sessão Moonlight -> {host_ip} ({app_name})"))
}

/// Acorda o host via Wake-on-LAN se necessário, aguarda Sunshine responder na porta 47989 e abre o Moonlight.
pub async fn smart_wake_and_stream(
    mac: Option<String>,
    host_ip: String,
    app_name: String,
) -> Result<String, String> {
    let initial = probe_remote_streaming_host(&host_ip).await;
    if !initial.sunshine_http_open && !initial.sunshine_webui_open {
        if let Some(ref mac_addr) = mac {
            send_wake_on_lan(mac_addr, Some(&host_ip))?;
            // Aguarda até 35s pelo boot e subida do Sunshine/Apollo
            let mut ready = false;
            for _ in 0..35 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let probe = probe_remote_streaming_host(&host_ip).await;
                if probe.sunshine_http_open || probe.sunshine_webui_open {
                    ready = true;
                    break;
                }
            }
            if !ready {
                return Err(format!(
                    "Magic Packet enviado para {mac_addr}, porém Sunshine/Apollo ainda não respondeu em {host_ip}:47989. Verifique se o Sunshine está instalado e com inicialização automática no host."
                ));
            }
        } else {
            return Err(format!(
                "Host {host_ip} não está respondendo nas portas 47989/47990 do Sunshine/Apollo e não há MAC Address salvo para Wake-on-LAN."
            ));
        }
    }

    launch_moonlight_stream(&host_ip, &app_name)
}

/// Dispara instalação assistida via gerenciador nativo da plataforma (winget / brew / flatpak).
pub fn trigger_assisted_install(component: &str) -> Result<String, String> {
    let os = detect_local_os();
    match (os, component) {
        (OsKind::Windows, "sunshine") => {
            Command::new("cmd")
                .args(["/C", "start", "powershell", "-NoExit", "-Command", "winget install -e --id LizardByte.Sunshine"])
                .spawn()
                .map_err(|e| format!("Erro ao iniciar instalador winget: {e}"))?;
            Ok("Instalador do Sunshine aberto via winget no PowerShell.".into())
        }
        (OsKind::Windows, "moonlight") => {
            Command::new("cmd")
                .args(["/C", "start", "powershell", "-NoExit", "-Command", "winget install -e --id MoonlightGameStreamingProject.Moonlight"])
                .spawn()
                .map_err(|e| format!("Erro ao iniciar instalador winget: {e}"))?;
            Ok("Instalador do Moonlight aberto via winget no PowerShell.".into())
        }
        (OsKind::Macos, "moonlight") => {
            Command::new("osascript")
                .args([
                    "-e",
                    "tell application \"Terminal\" to do script \"/opt/homebrew/bin/brew install --cask moonlight\"",
                    "-e",
                    "tell application \"Terminal\" to activate",
                ])
                .spawn()
                .map_err(|e| format!("Erro ao acionar Homebrew no Terminal: {e}"))?;
            Ok("Instalando Moonlight via Homebrew no Terminal do macOS.".into())
        }
        (OsKind::Steamos | OsKind::Linux, "moonlight") => {
            Command::new("flatpak")
                .args(["install", "-y", "flathub", "com.moonlight_stream.Moonlight"])
                .spawn()
                .map_err(|e| format!("Erro ao iniciar flatpak install: {e}"))?;
            Ok("Instalando Moonlight via Flatpak (Flathub).".into())
        }
        _ => Err(format!("Instalação automática de '{component}' não mapeada para este SO.")),
    }
}
