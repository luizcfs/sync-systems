pub mod localsend;

use crate::discovery::{build_local_peer_snapshot, AppState};
use crate::integrations::power::{action_label_pt, execute_local_power_action};
use crate::models::{
    ConnectionChannel, PeerDevice, PowerAction, RemotePowerRequest, TransferActivity,
    TransferProgressPayload, LOCALSEND_PORT, SYNCSYSTEMS_PORT,
};
use axum::{
    extract::{DefaultBodyLimit, Multipart, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use futures_util::StreamExt;
use localsend::{send_files_via_localsend, send_text_via_localsend, spawn_localsend_server};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
struct HttpCtx {
    app: AppHandle,
    state: Arc<AppState>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ClipboardPushBody {
    pub text: String,
    pub sender_name: String,
}

pub fn downloads_sync_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("SyncSystems")
}

pub fn spawn_transfer_server(app: AppHandle, state: Arc<AppState>) {
    // 1. Servidor nativo SyncSystems (:53319)
    let ctx = HttpCtx {
        app: app.clone(),
        state: Arc::clone(&state),
    };

    tauri::async_runtime::spawn(async move {
        let router = Router::new()
            .route("/api/v1/info", get(handle_info))
            .route("/api/v1/clipboard", post(handle_clipboard))
            .route("/api/v1/upload", post(handle_file_upload))
            .route("/api/v1/power", post(handle_power))
            .layer(DefaultBodyLimit::disable())
            .layer(CorsLayer::permissive())
            .with_state(ctx);

        let bind_addr = format!("0.0.0.0:{SYNCSYSTEMS_PORT}");
        if let Ok(listener) = tokio::net::TcpListener::bind(&bind_addr).await {
            let _ = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }
    });

    // 2. Servidor LocalSend v2 (:53317) p/ receber arquivos e textos direto do S25 Ultra!
    spawn_localsend_server(app.clone(), Arc::clone(&state));

    // 3. Observador opcional de Auto-Sync do Ctrl+C / Cmd+C sem loop infinito!
    spawn_auto_clipboard_watcher(app, state);
}

fn spawn_auto_clipboard_watcher(app: AppHandle, state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        // Inicializa snapshot inicial do clipboard para não disparar envio antigo no boot
        if let Ok(initial) = app.clipboard().read_text() {
            *state.last_observed_clipboard.write().await = initial;
        }

        loop {
            tokio::time::sleep(Duration::from_millis(950)).await;
            let enabled = state.settings.read().await.auto_clipboard_sync;
            if !enabled {
                continue;
            }

            let Ok(current) = app.clipboard().read_text() else {
                continue;
            };
            if current.trim().is_empty() {
                continue;
            }

            let changed = {
                let last = state.last_observed_clipboard.read().await;
                *last != current
            };

            if !changed {
                continue;
            }

            *state.last_observed_clipboard.write().await = current.clone();

            // Envia automaticamente para todos os peers SyncSystems online!
            let targets: Vec<PeerDevice> = {
                let map = state.peers.read().await;
                map.values()
                    .filter(|p| {
                        p.online
                            && p.channel != ConnectionChannel::LocalSend
                            && p.port == SYNCSYSTEMS_PORT
                    })
                    .cloned()
                    .collect()
            };

            for peer in targets {
                let url = format!("http://{}:{}/api/v1/clipboard", peer.ip, peer.port);
                let payload = ClipboardPushBody {
                    text: current.clone(),
                    sender_name: state.local_name.clone(),
                };
                let _ = state.http_client.post(&url).json(&payload).send().await;
            }
        }
    });
}

async fn handle_info(State(ctx): State<HttpCtx>) -> Json<PeerDevice> {
    Json(build_local_peer_snapshot(&ctx.state).await)
}

async fn handle_clipboard(
    State(ctx): State<HttpCtx>,
    Json(body): Json<ClipboardPushBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    // Grava no registro ANTES de alterar o clipboard do SO para evitar ping-pong no Auto-Sync!
    *ctx.state.last_observed_clipboard.write().await = body.text.clone();

    ctx.app
        .clipboard()
        .write_text(body.text.clone())
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Erro ao gravar clipboard: {e}"),
            )
        })?;

    let preview: String = body.text.chars().take(120).collect();
    let item = TransferActivity {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "clipboard".to_string(),
        title: format!("Clipboard de {}", body.sender_name),
        preview: Some(preview),
        size_bytes: body.text.len() as u64,
        peer_name: body.sender_name.clone(),
        direction: "received".to_string(),
        saved_path: None,
        timestamp: Local::now().format("%H:%M:%S").to_string(),
    };

    record_activity(&ctx.state, &ctx.app, item).await;
    let _ = ctx.app.emit(
        "sync://toast",
        format!("📋 Área de transferência sincronizada de {}", body.sender_name),
    );

    Ok(StatusCode::OK)
}

async fn handle_power(
    State(ctx): State<HttpCtx>,
    Json(body): Json<RemotePowerRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let allowed = ctx.state.settings.read().await.allow_remote_power;
    if !allowed {
        return Err((
            StatusCode::FORBIDDEN,
            "Controle remoto de energia desativado neste dispositivo.".to_string(),
        ));
    }

    let label = action_label_pt(body.action);
    let item = TransferActivity {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "power".to_string(),
        title: format!("Energia ({label}) solicitada por {}", body.sender_name),
        preview: Some(format!("Ação executada: {label}")),
        size_bytes: 0,
        peer_name: body.sender_name.clone(),
        direction: "received".to_string(),
        saved_path: None,
        timestamp: Local::now().format("%H:%M:%S").to_string(),
    };
    record_activity(&ctx.state, &ctx.app, item).await;

    let toast_msg = match body.action {
        PowerAction::Sleep => format!("🌙 Suspensão remota solicitada por {}...", body.sender_name),
        PowerAction::Shutdown => {
            format!("⏻ Desligamento remoto solicitado por {}...", body.sender_name)
        }
        PowerAction::Lock => format!("🔒 Bloqueio remoto solicitado por {}...", body.sender_name),
    };
    let _ = ctx.app.emit("sync://toast", toast_msg);

    // Delay curto garante que a resposta HTTP 200 chegue ao remetente antes da placa de rede dormir
    let action = body.action;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        let _ = execute_local_power_action(action);
    });

    Ok(StatusCode::OK)
}

async fn handle_file_upload(
    State(ctx): State<HttpCtx>,
    mut multipart: Multipart,
) -> Result<StatusCode, (StatusCode, String)> {
    let dest_dir = downloads_sync_dir();
    fs::create_dir_all(&dest_dir)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut sender_name = "Dispositivo Remoto".to_string();

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?
    {
        let field_name = field.name().unwrap_or("").to_string();
        if field_name == "sender_name" {
            if let Ok(txt) = field.text().await {
                sender_name = txt;
            }
            continue;
        }

        let raw_name = field
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("arquivo_{}.bin", chrono::Utc::now().timestamp()));
        let safe_name = sanitize_filename(&raw_name);
        let save_path = dest_dir.join(&safe_name);

        let mut out_file = File::create(&save_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let transfer_id = uuid::Uuid::new_v4().to_string();
        let mut written: u64 = 0;

        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?
        {
            out_file
                .write_all(&chunk)
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            written += chunk.len() as u64;

            let _ = ctx.app.emit(
                "sync://transfer-progress",
                TransferProgressPayload {
                    transfer_id: transfer_id.clone(),
                    file_name: safe_name.clone(),
                    peer_name: sender_name.clone(),
                    bytes_done: written,
                    bytes_total: written,
                    percent: 100,
                    direction: "received".to_string(),
                },
            );
        }

        out_file
            .flush()
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let saved_str = save_path.to_string_lossy().to_string();
        let item = TransferActivity {
            id: transfer_id,
            kind: "file".to_string(),
            title: safe_name.clone(),
            preview: None,
            size_bytes: written,
            peer_name: sender_name.clone(),
            direction: "received".to_string(),
            saved_path: Some(saved_str),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
        };
        record_activity(&ctx.state, &ctx.app, item).await;
        let _ = ctx.app.emit(
            "sync://toast",
            format!("📥 Arquivo '{}' salvo em Downloads/SyncSystems", safe_name),
        );
    }

    Ok(StatusCode::OK)
}

pub fn sanitize_filename(name: &str) -> String {
    std::path::Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "arquivo_recebido".to_string())
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")
}

pub(crate) async fn record_activity(state: &Arc<AppState>, app: &AppHandle, item: TransferActivity) {
    let mut list = state.activities.write().await;
    list.insert(0, item);
    if list.len() > 40 {
        list.truncate(40);
    }
    let snapshot = list.clone();
    drop(list);
    let _ = app.emit("sync://activities-updated", snapshot);
}

pub async fn push_clipboard(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_id: &str,
    explicit_text: Option<String>,
) -> Result<String, String> {
    let peer = {
        let map = state.peers.read().await;
        map.get(peer_id)
            .cloned()
            .ok_or_else(|| "Dispositivo de destino não encontrado.".to_string())?
    };

    let text = match explicit_text {
        Some(t) if !t.is_empty() => t,
        _ => app
            .clipboard()
            .read_text()
            .map_err(|e| format!("Não foi possível ler sua área de transferência atual: {e}"))?,
    };

    if text.trim().is_empty() {
        return Err("Sua área de transferência está vazia.".into());
    }

    if peer.channel == ConnectionChannel::LocalSend || peer.port == LOCALSEND_PORT {
        return send_text_via_localsend(app, state, &peer, &text).await;
    }

    let url = format!("http://{}:{}/api/v1/clipboard", peer.ip, peer.port);
    let payload = ClipboardPushBody {
        text: text.clone(),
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
                "Falha ao conectar em {} ({}:{}): verifique se o SyncSystems está aberto lá ({e})",
                peer.name, peer.ip, peer.port
            )
        })?;

    if !resp.status().is_success() {
        return Err(format!("Destino respondeu com status {}", resp.status()));
    }

    let preview: String = text.chars().take(120).collect();
    let item = TransferActivity {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "clipboard".to_string(),
        title: format!("Clipboard enviado p/ {}", peer.name),
        preview: Some(preview),
        size_bytes: text.len() as u64,
        peer_name: peer.name.clone(),
        direction: "sent".to_string(),
        saved_path: None,
        timestamp: Local::now().format("%H:%M:%S").to_string(),
    };
    record_activity(state, app, item).await;

    Ok(format!("Área de transferência enviada para {}!", peer.name))
}

pub async fn send_files_streaming(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer_id: &str,
    file_paths: Vec<String>,
) -> Result<String, String> {
    let peer = {
        let map = state.peers.read().await;
        map.get(peer_id)
            .cloned()
            .ok_or_else(|| "Dispositivo de destino não encontrado.".to_string())?
    };

    if file_paths.is_empty() {
        return Err("Nenhum arquivo selecionado para envio.".into());
    }

    if peer.channel == ConnectionChannel::LocalSend || peer.port == LOCALSEND_PORT {
        return send_files_via_localsend(app, state, &peer, file_paths).await;
    }

    let url = format!("http://{}:{}/api/v1/upload", peer.ip, peer.port);
    let client = reqwest::Client::new();
    let mut sent_count = 0usize;

    for raw_path in file_paths {
        let path = PathBuf::from(&raw_path);
        let meta = fs::metadata(&path)
            .await
            .map_err(|e| format!("Não foi possível ler '{}': {e}", raw_path))?;
        let total_bytes = meta.len();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "arquivo.bin".to_string());

        let file = File::open(&path)
            .await
            .map_err(|e| format!("Erro ao abrir '{}': {e}", file_name))?;

        let transfer_id = uuid::Uuid::new_v4().to_string();
        let tid_prog = transfer_id.clone();
        let fname_prog = file_name.clone();
        let pname_prog = peer.name.clone();
        let app_prog = app.clone();

        let mut sent_so_far: u64 = 0;
        let stream = futures_util::stream::unfold(
            (file, [0u8; 65_536]),
            move |(mut f, mut buf)| async move {
                use tokio::io::AsyncReadExt;
                match f.read(&mut buf).await {
                    Ok(0) => None,
                    Ok(n) => Some((Ok::<Vec<u8>, std::io::Error>(buf[..n].to_vec()), (f, buf))),
                    Err(e) => Some((Err(e), (f, buf))),
                }
            },
        )
        .map(move |res| {
            if let Ok(ref chunk) = res {
                sent_so_far += chunk.len() as u64;
                let pct = if total_bytes > 0 {
                    ((sent_so_far.saturating_mul(100)) / total_bytes).min(100) as u8
                } else {
                    100
                };
                let _ = app_prog.emit(
                    "sync://transfer-progress",
                    TransferProgressPayload {
                        transfer_id: tid_prog.clone(),
                        file_name: fname_prog.clone(),
                        peer_name: pname_prog.clone(),
                        bytes_done: sent_so_far,
                        bytes_total: total_bytes,
                        percent: pct,
                        direction: "sent".to_string(),
                    },
                );
            }
            res
        });

        let body = reqwest::Body::wrap_stream(stream);
        let file_part = reqwest::multipart::Part::stream_with_length(body, total_bytes)
            .file_name(file_name.clone());

        let form = reqwest::multipart::Form::new()
            .text("sender_name", state.local_name.clone())
            .part("file", file_part);

        let resp = client
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| format!("Falha ao transferir '{}' para {}: {e}", file_name, peer.name))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Erro ao enviar '{}': status {}",
                file_name,
                resp.status()
            ));
        }

        let item = TransferActivity {
            id: transfer_id,
            kind: "file".to_string(),
            title: file_name,
            preview: None,
            size_bytes: total_bytes,
            peer_name: peer.name.clone(),
            direction: "sent".to_string(),
            saved_path: Some(raw_path),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
        };
        record_activity(state, app, item).await;
        sent_count += 1;
    }

    Ok(format!(
        "{} arquivo(s) enviado(s) com sucesso para {}!",
        sent_count, peer.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_dangerous_paths() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("relatorio:2026?.pdf"), "relatorio_2026_.pdf");
    }
}
