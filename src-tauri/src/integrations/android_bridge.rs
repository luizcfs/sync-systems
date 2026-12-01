use crate::models::AndroidToolsStatus;
use std::path::Path;
use std::process::Command;

fn has_cmd(bin: &str) -> bool {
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

pub fn detect_android_tools() -> AndroidToolsStatus {
    let kdeconnect_installed = has_cmd("kdeconnect-cli")
        || Path::new("/Applications/KDE Connect.app").exists()
        || Path::new(r"C:\Program Files\KDE Connect\bin\kdeconnect-cli.exe").exists();

    let adb_installed = has_cmd("adb") || Path::new("/opt/homebrew/bin/adb").exists();
    let scrcpy_installed = has_cmd("scrcpy") || Path::new("/opt/homebrew/bin/scrcpy").exists();
    let openmtp_installed = Path::new("/Applications/OpenMTP.app").exists();

    AndroidToolsStatus {
        kdeconnect_installed,
        adb_installed,
        scrcpy_installed,
        openmtp_installed,
    }
}

pub fn launch_android_action(action: &str, target_ip: Option<&str>) -> Result<String, String> {
    match action {
        "scrcpy" => {
            if let Some(ip) = target_ip {
                let _ = Command::new("adb").args(["connect", &format!("{ip}:5555")]).output();
            }
            Command::new("scrcpy")
                .args(["--stay-awake", "--window-title", "S25 Ultra • SyncSystems"])
                .spawn()
                .map_err(|e| format!("Não foi possível iniciar o scrcpy (instale scrcpy + adb): {e}"))?;
            Ok("Espelhamento scrcpy iniciado para o Galaxy S25 Ultra.".into())
        }
        "openmtp" => {
            #[cfg(target_os = "macos")]
            {
                Command::new("open")
                    .args(["-a", "OpenMTP"])
                    .spawn()
                    .map_err(|e| format!("OpenMTP não encontrado em /Applications: {e}"))?;
                return Ok("OpenMTP aberto.".into());
            }
            #[cfg(not(target_os = "macos"))]
            {
                Err("OpenMTP é específico para macOS; no Windows/SteamOS o MTP já monta nativamente no Explorer/Dolphin.".into())
            }
        }
        "kdeconnect" => {
            #[cfg(target_os = "macos")]
            let res = Command::new("open").args(["-a", "KDE Connect"]).spawn();
            #[cfg(target_os = "windows")]
            let res = Command::new(r"C:\Program Files\KDE Connect\bin\kdeconnect-app.exe").spawn();
            #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
            let res = Command::new("kdeconnect-app").spawn();

            res.map_err(|e| format!("KDE Connect não encontrado: {e}"))?;
            Ok("Interface do KDE Connect aberta.".into())
        }
        _ => Err(format!("Ação Android desconhecida: {action}")),
    }
}
