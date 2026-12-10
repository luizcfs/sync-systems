#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::fs;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
const MACOS_PLIST_NAME: &str = "com.syncsystems.hub.plist";
#[cfg(target_os = "linux")]
const LINUX_DESKTOP_NAME: &str = "syncsystems.desktop";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_VALUE: &str = "SyncSystems";

fn resolve_executable_path() -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            let trimmed = appimage.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("Não foi possível localizar o executável atual: {e}"))?;
    Ok(exe.to_string_lossy().to_string())
}

#[allow(dead_code)]
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[allow(dead_code)]
pub fn build_linux_desktop_entry(exec_path: &str) -> String {
    let escaped_exec = exec_path.replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=SyncSystems\nComment=Ecossistema Liquid Glass entre sistemas\nExec=\"{escaped_exec}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

#[allow(dead_code)]
pub fn build_macos_launch_agent_plist(exec_path: &str) -> String {
    let escaped_exec = xml_escape(exec_path);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>com.syncsystems.hub</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{escaped_exec}</string>\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <false/>\n</dict>\n</plist>\n"
    )
}

#[cfg(target_os = "macos")]
fn macos_plist_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("Library/LaunchAgents").join(MACOS_PLIST_NAME))
}

#[cfg(target_os = "linux")]
fn linux_autostart_path() -> Option<PathBuf> {
    dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .map(|cfg| cfg.join("autostart").join(LINUX_DESKTOP_NAME))
}

#[allow(dead_code)]
fn ensure_unused_pathbuf_type_used(_: Option<PathBuf>) {}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        ensure_unused_pathbuf_type_used(None);
        Command::new("reg.exe")
            .args(["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[cfg(target_os = "macos")]
    {
        macos_plist_path().map(|p| p.exists()).unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    {
        linux_autostart_path().map(|p| p.exists()).unwrap_or(false)
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        if enabled {
            let exe = resolve_executable_path()?;
            let quoted = format!("\"{exe}\"");
            let out = Command::new("reg.exe")
                .args([
                    "add",
                    WINDOWS_RUN_KEY,
                    "/v",
                    WINDOWS_RUN_VALUE,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &quoted,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Falha ao gravar registro do Windows: {e}"))?;
            if !out.status.success() {
                return Err("Não foi possível registrar o SyncSystems na inicialização do Windows.".into());
            }
        } else {
            let _ = Command::new("reg.exe")
                .args(["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_VALUE, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }

    #[cfg(target_os = "macos")]
    {
        let path = macos_plist_path()
            .ok_or_else(|| "Diretório ~/Library/LaunchAgents não localizado.".to_string())?;
        if enabled {
            let exe = resolve_executable_path()?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Erro ao criar LaunchAgents: {e}"))?;
            }
            fs::write(&path, build_macos_launch_agent_plist(&exe))
                .map_err(|e| format!("Erro ao gravar LaunchAgent: {e}"))?;
        } else if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("Erro ao remover LaunchAgent: {e}"))?;
        }
    }

    #[cfg(target_os = "linux")]
    {
        let path = linux_autostart_path()
            .ok_or_else(|| "Diretório ~/.config/autostart não localizado.".to_string())?;
        if enabled {
            let exe = resolve_executable_path()?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Erro ao criar ~/.config/autostart: {e}"))?;
            }
            fs::write(&path, build_linux_desktop_entry(&exe))
                .map_err(|e| format!("Erro ao gravar entrada autostart: {e}"))?;
        } else if path.exists() {
            fs::remove_file(&path)
                .map_err(|e| format!("Erro ao remover entrada autostart: {e}"))?;
        }
    }

    Ok(is_autostart_enabled())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_linux_desktop_entry() {
        let entry = build_linux_desktop_entry("/home/deck/Applications/SyncSystems.AppImage");
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Exec=\"/home/deck/Applications/SyncSystems.AppImage\""));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn builds_valid_macos_launch_agent_with_xml_escape() {
        let plist = build_macos_launch_agent_plist("/Applications/Sync & Test.app/MacOS/App");
        assert!(plist.contains("<string>com.syncsystems.hub</string>"));
        assert!(plist.contains("<string>/Applications/Sync &amp; Test.app/MacOS/App</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }

    #[test]
    fn resolves_current_executable_path() {
        assert!(resolve_executable_path().is_ok());
    }
}
