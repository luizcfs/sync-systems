use crate::discovery::AppState;
use crate::models::{
    ConnectionChannel, OsKind, PowerAction, RemotePowerRequest, TransferActivity, SYNCSYSTEMS_PORT,
};
use crate::transfer::record_activity;
use chrono::Local;
use std::sync::Arc;
use tauri::AppHandle;

pub fn action_label_pt(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Sleep => "suspensão",
        PowerAction::Shutdown => "desligamento",
        PowerAction::Lock => "bloqueio",
    }
}

pub fn execute_local_power_action(action: PowerAction) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        match action {
            PowerAction::Sleep => {
                // bHibernate = 0 (suspensão S3/Modern Standby), bWakeupEventsDisabled = 0 (mantém WoL ativo)
                let ok = unsafe { windows_sys::Win32::System::Power::SetSuspendState(0, 0, 0) };
                if ok == 0 {
                    return Err("Falha ao suspender o Windows via SetSuspendState.".into());
                }
                Ok(())
            }
            PowerAction::Shutdown => {
                Command::new("shutdown.exe")
                    .args([
                        "/s",
                        "/t",
                        "3",
                        "/c",
                        "SyncSystems: desligamento remoto solicitado",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| format!("Falha ao executar shutdown.exe: {e}"))?;
                Ok(())
            }
            PowerAction::Lock => {
                Command::new("rundll32.exe")
                    .args(["user32.dll,LockWorkStation"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| format!("Falha ao bloquear a sessão do Windows: {e}"))?;
                Ok(())
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        match action {
            PowerAction::Sleep => {
                Command::new("pmset")
                    .arg("sleepnow")
                    .spawn()
                    .map_err(|e| format!("Falha ao suspender o macOS via pmset: {e}"))?;
                Ok(())
            }
            PowerAction::Shutdown => {
                Command::new("osascript")
                    .args(["-e", r#"tell application "System Events" to shut down"#])
                    .spawn()
                    .map_err(|e| format!("Falha ao desligar o macOS via osascript: {e}"))?;
                Ok(())
            }
            PowerAction::Lock => {
                Command::new("pmset")
                    .arg("displaysleepnow")
                    .spawn()
                    .map_err(|e| format!("Falha ao bloquear tela do macOS via pmset: {e}"))?;
                Ok(())
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        use crate::integrations::streaming::clean_host_command;

        match action {
            PowerAction::Sleep => {
                clean_host_command("systemctl")
                    .arg("suspend")
                    .spawn()
                    .map_err(|e| format!("Falha ao suspender via systemctl: {e}"))?;
                Ok(())
            }
            PowerAction::Shutdown => {
                clean_host_command("systemctl")
                    .arg("poweroff")
                    .spawn()
                    .map_err(|e| format!("Falha ao desligar via systemctl: {e}"))?;
                Ok(())
            }
            PowerAction::Lock => {
                clean_host_command("loginctl")
                    .arg("lock-session")
                    .spawn()
                    .map_err(|e| format!("Falha ao bloquear sessão via loginctl: {e}"))?;
                Ok(())
            }
        }
    }
}

pub async fn send_remote_power_command(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_id: &str,
    action: PowerAction,
) -> Result<String, String> {
    let peer = {
        let map = state.peers.read().await;
        map.get(peer_id)
            .cloned()
            .ok_or_else(|| "Dispositivo de destino não encontrado.".to_string())?
    };

    if peer.channel == ConnectionChannel::LocalSend || peer.os == OsKind::Android {
        return Err(
            "Controle remoto de energia não é suportado no protocolo LocalSend / Android.".into(),
        );
    }

    if peer.port != SYNCSYSTEMS_PORT {
        return Err(format!(
            "{} está na porta {}, incompatível com controle remoto SyncSystems ({SYNCSYSTEMS_PORT}).",
            peer.name, peer.port
        ));
    }

    let url = format!("http://{}:{}/api/v1/power", peer.ip, peer.port);
    let payload = RemotePowerRequest {
        action,
        sender_name: state.local_name.clone(),
    };

    let resp = state
        .http_client
        .post(&url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| {
            format!(
                "Não foi possível enviar comando de energia para {} ({}:{}): {e}",
                peer.name, peer.ip, peer.port
            )
        })?;

    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "{} bloqueou comandos remotos de energia nas configurações.",
            peer.name
        ));
    }

    if !resp.status().is_success() {
        return Err(format!(
            "{} respondeu com erro HTTP {} ao comando de energia.",
            peer.name,
            resp.status()
        ));
    }

    let label = action_label_pt(action);
    let item = TransferActivity {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "power".to_string(),
        title: format!("Energia ({label}) → {}", peer.name),
        preview: Some(format!("Comando '{label}' enviado para {}", peer.ip)),
        size_bytes: 0,
        peer_name: peer.name.clone(),
        direction: "sent".to_string(),
        saved_path: None,
        timestamp: Local::now().format("%H:%M:%S").to_string(),
    };
    record_activity(state, app, item).await;

    Ok(match action {
        PowerAction::Sleep => format!("🌙 Comando de suspensão enviado para {}!", peer.name),
        PowerAction::Shutdown => {
            format!("⏻ Comando de desligamento enviado para {}!", peer.name)
        }
        PowerAction::Lock => format!("🔒 Sessão bloqueada remotamente em {}!", peer.name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_action_serializes_lowercase() {
        assert_eq!(serde_json::to_string(&PowerAction::Sleep).unwrap(), "\"sleep\"");
        assert_eq!(
            serde_json::to_string(&PowerAction::Shutdown).unwrap(),
            "\"shutdown\""
        );
        assert_eq!(serde_json::to_string(&PowerAction::Lock).unwrap(), "\"lock\"");
    }

    #[test]
    fn remote_power_request_roundtrip() {
        let req = RemotePowerRequest {
            action: PowerAction::Sleep,
            sender_name: "SteamDeck".to_string(),
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: RemotePowerRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.action, PowerAction::Sleep);
        assert_eq!(parsed.sender_name, "SteamDeck");
    }
}
