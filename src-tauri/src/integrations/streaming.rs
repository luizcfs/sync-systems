use crate::discovery::detect_local_os;
use crate::integrations::wol::send_wake_on_lan;
use crate::models::{OsKind, RemoteHostProbe, StreamingReadiness};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;

/// Limpa variáveis injetadas pelo runtime do AppImage no Linux/SteamOS para que binários do sistema
/// (como `flatpak`, `konsole`, `xdg-open` e `xprop`) usem as bibliotecas nativas do SteamOS.
pub fn clean_host_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "linux")]
    {
        for var in [
            "LD_LIBRARY_PATH",
            "APPDIR",
            "APPIMAGE",
            "GIO_MODULE_DIR",
            "GSETTINGS_SCHEMA_DIR",
            "GTK_PATH",
            "QT_PLUGIN_PATH",
        ] {
            cmd.env_remove(var);
        }
    }
    cmd
}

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
            (
                "/var/lib/flatpak/exports/bin/dev.lizardbyte.app.Sunshine",
                "Sunshine (Flatpak)",
            ),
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
    let os = detect_local_os();
    let candidates: &[&str] = match os {
        OsKind::Windows => &[
            r"C:\Program Files\Moonlight Game Streaming\Moonlight.exe",
            r"E:\Program Files\Moonlight Game Streaming\Moonlight.exe",
        ],
        OsKind::Macos => &["/Applications/Moonlight.app/Contents/MacOS/Moonlight"],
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
        let user_flatpak =
            home.join(".local/share/flatpak/exports/bin/com.moonlight_stream.Moonlight");
        if user_flatpak.exists() {
            return Some(user_flatpak.to_string_lossy().to_string());
        }
    }

    if matches!(os, OsKind::Steamos | OsKind::Linux) && command_exists("flatpak") {
        if let Ok(out) = clean_host_command("flatpak")
            .args(["info", "com.moonlight_stream.Moonlight"])
            .output()
        {
            if out.status.success() {
                return Some("flatpak:com.moonlight_stream.Moonlight".to_string());
            }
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

    clean_host_command(checker)
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn parse_excluded_ports_conflict(netsh_output: &str) -> bool {
    for line in netsh_output.lines() {
        let nums: Vec<u16> = line
            .split_whitespace()
            .filter_map(|tok| tok.parse::<u16>().ok())
            .collect();
        if nums.len() >= 2 {
            let start = nums[0];
            let end = nums[1];
            if start <= end && start <= 48010 && end >= 47984 {
                return true;
            }
        }
    }
    false
}

pub fn build_sunshine_conf_patch(existing: &str, local_ip: &str, hostname: &str) -> String {
    let host_clean = hostname
        .trim()
        .to_ascii_lowercase()
        .replace([' ', ','], "-");
    let csrf_value = if host_clean.is_empty() {
        format!("https://{local_ip}:47990")
    } else {
        format!(
            "https://{local_ip}:47990,https://{host_clean}.local:47990,https://{host_clean}:47990"
        )
    };

    let managed_keys: [(&str, &str); 6] = [
        ("origin_web_ui_allowed", "lan"),
        ("csrf_allowed_origins", &csrf_value),
        ("controller", "enabled"),
        ("gamepad", "auto"),
        ("keyboard", "enabled"),
        ("mouse", "enabled"),
    ];

    let mut out_lines: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || !trimmed.contains('=') {
            if !trimmed.is_empty() {
                out_lines.push(raw_line.to_string());
            }
            continue;
        }
        let key = trimmed.split('=').next().unwrap_or("").trim();
        if let Some((_, replacement)) = managed_keys.iter().find(|(k, _)| *k == key) {
            if !seen.contains(&key) {
                out_lines.push(format!("{key} = {replacement}"));
                seen.push(key);
            }
        } else {
            out_lines.push(raw_line.to_string());
        }
    }

    for (key, value) in managed_keys {
        if !seen.contains(&key) {
            out_lines.push(format!("{key} = {value}"));
        }
    }

    let mut result = out_lines.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

pub fn is_sunshine_conf_ready(content: &str) -> bool {
    let mut lan_ok = false;
    let mut controller_ok = false;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('#') || !trimmed.contains('=') {
            continue;
        }
        let mut parts = trimmed.splitn(2, '=');
        let key = parts.next().unwrap_or("").trim();
        let val = parts.next().unwrap_or("").trim();
        if key == "origin_web_ui_allowed" && val.eq_ignore_ascii_case("lan") {
            lan_ok = true;
        }
        if (key == "controller" && val.eq_ignore_ascii_case("enabled"))
            || (key == "gamepad" && !val.eq_ignore_ascii_case("disabled"))
        {
            controller_ok = true;
        }
    }
    lan_ok && controller_ok
}

fn detect_vigembus_ready() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("sc.exe")
            .args(["query", "ViGEmBus"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| {
                if !o.status.success() {
                    return false;
                }
                let text = String::from_utf8_lossy(&o.stdout);
                text.contains("RUNNING") || text.contains("4  ")
            })
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn detect_sunshine_service_running() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("sc.exe")
            .args(["query", "SunshineService"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| {
                if !o.status.success() {
                    return false;
                }
                let text = String::from_utf8_lossy(&o.stdout);
                text.contains("RUNNING") || text.contains("4  ")
            })
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn detect_winnat_port_conflict() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("netsh.exe")
            .args(["interface", "ipv4", "show", "excludedportrange", "protocol=tcp"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| parse_excluded_ports_conflict(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn detect_sunshine_config_ready() -> bool {
    #[cfg(target_os = "windows")]
    {
        let conf_path = Path::new(r"C:\Program Files\Sunshine\config\sunshine.conf");
        std::fs::read_to_string(conf_path)
            .map(|c| is_sunshine_conf_ready(&c))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn parse_uac_secure_desktop_enabled(reg_output: &str) -> bool {
    for line in reg_output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("PromptOnSecureDesktop") {
            if let Some(val) = trimmed.split_whitespace().last() {
                return val.eq_ignore_ascii_case("0x1") || val == "1";
            }
        }
    }
    false
}

fn detect_uac_secure_desktop_blocking() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("reg.exe")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
                "/v",
                "PromptOnSecureDesktop",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| parse_uac_secure_desktop_enabled(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub async fn get_local_streaming_readiness() -> StreamingReadiness {
    let os = detect_local_os();
    let (host_installed, host_variant) = detect_sunshine_or_apollo();
    let host_running = check_tcp_port("127.0.0.1", 47989, 350).await.is_some()
        || check_tcp_port("127.0.0.1", 47990, 350).await.is_some();
    let client_binary_path = detect_moonlight_binary();
    let vigembus_ready = detect_vigembus_ready();
    let host_service_running = detect_sunshine_service_running();
    let winnat_port_conflict = detect_winnat_port_conflict();
    let sunshine_config_ready = detect_sunshine_config_ready();
    let uac_secure_desktop_blocking = detect_uac_secure_desktop_blocking();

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
            "flatpak install --user -y flathub dev.lizardbyte.app.Sunshine".to_string(),
            "flatpak install --user -y flathub com.moonlight_stream.Moonlight".to_string(),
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
        vigembus_ready,
        host_service_running,
        winnat_port_conflict,
        sunshine_config_ready,
        uac_secure_desktop_blocking,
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
        let mut cmd = clean_host_command("flatpak");
        if app_name == "__OPEN_UI__" {
            cmd.args(["run", "com.moonlight_stream.Moonlight"]);
        } else {
            cmd.args([
                "run",
                "com.moonlight_stream.Moonlight",
                "stream",
                host_ip,
                app_name,
            ]);
        }
        cmd.spawn()
            .map_err(|e| format!("Falha ao abrir Moonlight via Flatpak: {e}"))?;
    } else {
        let mut cmd = clean_host_command(&bin);
        if app_name != "__OPEN_UI__" {
            cmd.args(["stream", host_ip, app_name]);
        }
        cmd.spawn()
            .map_err(|e| format!("Falha ao iniciar Moonlight ({bin}): {e}"))?;
    }

    if app_name == "__OPEN_UI__" {
        Ok("Moonlight aberto para pareamento de PIN.".to_string())
    } else {
        Ok(format!("Iniciando sessão Moonlight -> {host_ip} ({app_name})"))
    }
}

pub async fn smart_wake_and_stream(
    mac: Option<String>,
    host_ip: String,
    app_name: String,
) -> Result<String, String> {
    if app_name == "__OPEN_UI__" {
        return launch_moonlight_stream(&host_ip, "__OPEN_UI__");
    }

    let initial = probe_remote_streaming_host(&host_ip).await;
    if !initial.sunshine_http_open && !initial.sunshine_webui_open {
        if let Some(ref mac_addr) = mac {
            send_wake_on_lan(mac_addr, Some(&host_ip))?;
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
                    "Magic Packet enviado para {mac_addr}, porém Sunshine/Apollo ainda não respondeu em {host_ip}:47989."
                ));
            }
        } else {
            return Err(format!(
                "Host {host_ip} não respondeu nas portas 47989/47990 e não há MAC salvo para Wake-on-LAN."
            ));
        }
    }

    launch_moonlight_stream(&host_ip, &app_name)
}

/// Abre uma URL ou pasta usando o utilitário nativo do SO (com ambiente limpo no AppImage).
pub fn open_url_or_path(target: &str) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("Erro ao abrir '{target}': {e}"))?;
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", target])
            .spawn()
            .map_err(|e| format!("Erro ao abrir '{target}': {e}"))?;
    }
    #[cfg(target_os = "linux")]
    {
        clean_host_command("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("Erro ao abrir '{target}': {e}"))?;
    }
    Ok(format!("Aberto: {target}"))
}

/// Dispara instalação assistida via gerenciador nativo da plataforma (winget / brew / flatpak --user).
pub fn trigger_assisted_install(component: &str) -> Result<String, String> {
    let os = detect_local_os();
    match (os, component) {
        (OsKind::Windows, "sunshine") => {
            Command::new("cmd")
                .args([
                    "/C",
                    "start",
                    "powershell",
                    "-NoExit",
                    "-Command",
                    "winget install -e --id LizardByte.Sunshine",
                ])
                .spawn()
                .map_err(|e| format!("Erro ao iniciar instalador winget: {e}"))?;
            Ok("Instalador do Sunshine aberto via winget no PowerShell.".into())
        }
        (OsKind::Windows, "moonlight") => {
            Command::new("cmd")
                .args([
                    "/C",
                    "start",
                    "powershell",
                    "-NoExit",
                    "-Command",
                    "winget install -e --id MoonlightGameStreamingProject.Moonlight",
                ])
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
            // No SteamOS existem dois remotes 'flathub' (system e user); '--user' elimina a ambiguidade e dispensa sudo!
            let script = "echo '=== SyncSystems: Instalando Moonlight via Flathub (User) ==='; flatpak install --user -y flathub com.moonlight_stream.Moonlight; echo ''; echo 'Concluído! Clique em Atualizar no SyncSystems.'; sleep 4";
            if command_exists("konsole") {
                clean_host_command("konsole")
                    .args(["-e", "bash", "-c", script])
                    .spawn()
                    .map_err(|e| format!("Erro ao abrir Konsole p/ instalar Moonlight: {e}"))?;
                Ok("Konsole aberto instalando o Moonlight via Flathub (--user)!".into())
            } else {
                clean_host_command("flatpak")
                    .args([
                        "install",
                        "--user",
                        "-y",
                        "--noninteractive",
                        "flathub",
                        "com.moonlight_stream.Moonlight",
                    ])
                    .spawn()
                    .map_err(|e| format!("Erro ao iniciar flatpak install --user: {e}"))?;
                Ok("Instalando Moonlight em segundo plano via Flatpak (--user)...".into())
            }
        }
        _ => Err(format!(
            "Instalação automática de '{component}' não mapeada para este SO."
        )),
    }
}

#[cfg(target_os = "windows")]
fn encode_powershell_utf16_base64(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn repair_windows_sunshine_host(
    action: &str,
    local_ip: &str,
    hostname: &str,
) -> Result<String, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (action, local_ip, hostname);
        Err("Reparo de Host Sunshine é específico para Windows.".into())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let (ps_script, ok_msg) = match action {
            "vigembus" => (
                r#"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$exe = Join-Path $env:TEMP 'ViGEmBus_1.22.0.exe'
Invoke-WebRequest -Uri 'https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe' -OutFile $exe -UseBasicParsing
$p = Start-Process -FilePath $exe -ArgumentList '/exenoui','/qn','/norestart' -Wait -PassThru
Remove-Item $exe -Force -ErrorAction SilentlyContinue
if ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) {
    Stop-Service SunshineService -Force -ErrorAction SilentlyContinue
    Get-Process -Name 'sunshine*' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Service SunshineService -ErrorAction SilentlyContinue
}
"#.to_string(),
                "Instalador do driver ViGEmBus v1.22.0 acionado (confirme o UAC e clique em Atualizar em instantes).".to_string(),
            ),
            "restart_service" => (
                r#"
Stop-Service SunshineService -Force -ErrorAction SilentlyContinue
Get-Process -Name 'sunshine*' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1
Start-Service SunshineService
"#.to_string(),
                "Serviço SunshineService (SYSTEM) reiniciado via UAC!".to_string(),
            ),
            "fix_winnat" => (
                r#"
Stop-Service SunshineService -Force -ErrorAction SilentlyContinue
Get-Process -Name 'sunshine*' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
net stop winnat
netsh int ipv4 set dynamicport tcp start=49152 num=16384
netsh int ipv6 set dynamicport tcp start=49152 num=16384
net start winnat
Start-Service SunshineService -ErrorAction SilentlyContinue
"#.to_string(),
                "Intervalo TCP do WinNAT ajustado (49152+) e SunshineService reiniciado via UAC.".to_string(),
            ),
            "optimize_config" => {
                let conf_path = Path::new(r"C:\Program Files\Sunshine\config\sunshine.conf");
                let existing = std::fs::read_to_string(conf_path).unwrap_or_default();
                let patched = build_sunshine_conf_patch(&existing, local_ip, hostname)
                    .replace('\'', "''");
                (
                    format!(
                        "$p = 'C:\\Program Files\\Sunshine\\config\\sunshine.conf'\n[System.IO.File]::WriteAllText($p, '{patched}', [System.Text.UTF8Encoding]::new($false))\nStop-Service SunshineService -Force -ErrorAction SilentlyContinue\nGet-Process -Name 'sunshine*' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue\nStart-Service SunshineService -ErrorAction SilentlyContinue\n"
                    ),
                    "sunshine.conf otimizado (LAN + Controle + Teclado/Mouse) e serviço reiniciado!".to_string(),
                )
            }
            "disable_uac_dimming" => (
                "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System' -Name 'PromptOnSecureDesktop' -Value 0 -Type DWord\n".to_string(),
                "UAC ajustado para abrir na área de trabalho normal (compatível com Moonlight)!".to_string(),
            ),
            _ => return Err(format!("Ação de reparo desconhecida: {action}")),
        };

        let encoded = encode_powershell_utf16_base64(&ps_script);
        let launcher = format!(
            "Start-Process powershell -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-EncodedCommand','{encoded}'"
        );
        Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Falha ao solicitar elevação UAC para reparo do Sunshine: {e}"))?;

        Ok(ok_msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_winnat_port_conflict_in_netsh_output() {
        let conflicting = "Porta Inicial    Porta Final\n  47965        48064\n  50000        50059 *\n";
        let clean = "Porta Inicial    Porta Final\n   5357         5357\n  50000        50059 *\n";
        assert!(parse_excluded_ports_conflict(conflicting));
        assert!(!parse_excluded_ports_conflict(clean));
    }

    #[test]
    fn patches_sunshine_conf_preserving_existing_keys() {
        let existing = "min_threads = 2\norigin_web_ui_allowed = pc\n";
        let patched = build_sunshine_conf_patch(existing, "10.0.0.5", "Gaming Host");
        assert!(patched.contains("min_threads = 2"));
        assert!(patched.contains("origin_web_ui_allowed = lan"));
        assert!(patched.contains("csrf_allowed_origins = https://10.0.0.5:47990,https://gaming-host.local:47990,https://gaming-host:47990"));
        assert!(patched.contains("controller = enabled"));
        assert!(patched.contains("gamepad = auto"));
        assert!(patched.contains("keyboard = enabled"));
        assert!(patched.contains("mouse = enabled"));
        assert!(is_sunshine_conf_ready(&patched));
    }

    #[test]
    fn detects_uac_secure_desktop_from_reg_output() {
        let enabled = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System\n    PromptOnSecureDesktop    REG_DWORD    0x1\n";
        let disabled = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System\n    PromptOnSecureDesktop    REG_DWORD    0x0\n";
        assert!(parse_uac_secure_desktop_enabled(enabled));
        assert!(!parse_uac_secure_desktop_enabled(disabled));
    }
}
