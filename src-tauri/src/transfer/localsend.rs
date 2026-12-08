use crate::discovery::{upsert_discovered_peer, AppState, LocalSendAnnouncementDto};
use crate::models::{
    ConnectionChannel, OsKind, PeerDevice, TransferActivity, TransferProgressPayload,
    LOCALSEND_PORT,
};
use crate::transfer::{downloads_sync_dir, record_activity, sanitize_filename};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
struct LocalSendCtx {
    app: AppHandle,
    state: Arc<AppState>,
    sessions: Arc<RwLock<HashMap<String, UploadSession>>>,
}

#[derive(Clone)]
struct UploadSession {
    sender_alias: String,
    files: HashMap<String, SessionFileEntry>,
}

#[derive(Clone)]
struct SessionFileEntry {
    file_name: String,
    size: u64,
    token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSendFileDto {
    pub id: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    pub size: u64,
    #[serde(rename = "fileType")]
    pub file_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrepareUploadRequestDto {
    pub info: LocalSendAnnouncementDto,
    pub files: HashMap<String, LocalSendFileDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrepareUploadResponseDto {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub files: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct UploadQueryParams {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "fileId")]
    pub file_id: String,
    pub token: String,
}

fn local_info_dto(state: &AppState) -> LocalSendAnnouncementDto {
    LocalSendAnnouncementDto {
        alias: state.local_name.clone(),
        version: "2.1".to_string(),
        device_model: Some("SyncSystems".to_string()),
        device_type: Some("desktop".to_string()),
        fingerprint: state.local_id.clone(),
        port: Some(LOCALSEND_PORT),
        protocol: Some("http".to_string()),
        download: Some(false),
        announce: None,
    }
}

/// Inicia receptor HTTP compatível com LocalSend v2 na porta 53317 para receber fotos, vídeos e textos
/// diretamente do app LocalSend no Galaxy S25 Ultra sem precisar instalar LocalSend nos PCs!
pub fn spawn_localsend_server(app: AppHandle, state: Arc<AppState>) {
    let ctx = LocalSendCtx {
        app,
        state,
        sessions: Arc::new(RwLock::new(HashMap::new())),
    };

    tauri::async_runtime::spawn(async move {
        let router = Router::new()
            .route("/api/localsend/v2/info", get(ls_get_info))
            .route("/api/localsend/v1/info", get(ls_get_info))
            .route("/api/localsend/v2/register", post(ls_register))
            .route("/api/localsend/v2/prepare-upload", post(ls_prepare_upload))
            .route("/api/localsend/v2/upload", post(ls_upload))
            .route("/api/localsend/v2/cancel", post(ls_cancel))
            .layer(DefaultBodyLimit::disable())
            .layer(CorsLayer::permissive())
            .with_state(ctx);

        let bind_addr = format!("0.0.0.0:{LOCALSEND_PORT}");
        if let Ok(listener) = tokio::net::TcpListener::bind(&bind_addr).await {
            let _ = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await;
        }
    });
}

async fn ls_get_info(State(ctx): State<LocalSendCtx>) -> Json<LocalSendAnnouncementDto> {
    Json(local_info_dto(&ctx.state))
}

async fn ls_register(
    State(ctx): State<LocalSendCtx>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    Json(dto): Json<LocalSendAnnouncementDto>,
) -> Json<LocalSendAnnouncementDto> {
    let os = match dto.device_type.as_deref() {
        Some("mobile") => OsKind::Android,
        _ => OsKind::Unknown,
    };
    upsert_discovered_peer(
        &ctx.state,
        &ctx.app,
        dto.fingerprint,
        dto.alias,
        addr.ip().to_string(),
        dto.port.unwrap_or(LOCALSEND_PORT),
        os,
        ConnectionChannel::LocalSend,
        dto.protocol,
    )
    .await;
    Json(local_info_dto(&ctx.state))
}

async fn ls_prepare_upload(
    State(ctx): State<LocalSendCtx>,
    Json(req): Json<PrepareUploadRequestDto>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    // Caso especial do protocolo LocalSend v2: envio rápido de texto/link (preview preenchido em 1 único item text/plain)
    if req.files.len() == 1 {
        if let Some(single) = req.files.values().next() {
            if single.file_type.starts_with("text/plain") {
                if let Some(ref text_msg) = single.preview {
                    if !text_msg.trim().is_empty() {
                        *ctx.state.last_observed_clipboard.write().await = text_msg.clone();
                        let _ = ctx.app.clipboard().write_text(text_msg.clone());
                        let preview: String = text_msg.chars().take(120).collect();
                        record_activity(
                            &ctx.state,
                            &ctx.app,
                            TransferActivity {
                                id: uuid::Uuid::new_v4().to_string(),
                                kind: "clipboard".to_string(),
                                title: format!("Texto de {}", req.info.alias),
                                preview: Some(preview),
                                size_bytes: text_msg.len() as u64,
                                peer_name: req.info.alias.clone(),
                                direction: "received".to_string(),
                                saved_path: None,
                                timestamp: Local::now().format("%H:%M:%S").to_string(),
                            },
                        )
                        .await;
                        let _ = ctx.app.emit(
                            "sync://toast",
                            format!("📱 Texto recebido de {} e copiado!", req.info.alias),
                        );
                        return Ok(StatusCode::NO_CONTENT.into_response());
                    }
                }
            }
        }
    }

    let session_id = uuid::Uuid::new_v4().to_string();
    let mut token_map = HashMap::new();
    let mut file_entries = HashMap::new();

    for (file_id, f) in req.files {
        let token = uuid::Uuid::new_v4().to_string();
        token_map.insert(file_id.clone(), token.clone());
        file_entries.insert(
            file_id,
            SessionFileEntry {
                file_name: f.file_name,
                size: f.size,
                token,
            },
        );
    }

    ctx.sessions.write().await.insert(
        session_id.clone(),
        UploadSession {
            sender_alias: req.info.alias,
            files: file_entries,
        },
    );

    Ok((
        StatusCode::OK,
        Json(PrepareUploadResponseDto {
            session_id,
            files: token_map,
        }),
    )
        .into_response())
}

async fn ls_upload(
    State(ctx): State<LocalSendCtx>,
    Query(q): Query<UploadQueryParams>,
    body: Body,
) -> Result<StatusCode, (StatusCode, String)> {
    let (sender_alias, entry) = {
        let sessions = ctx.sessions.read().await;
        let sess = sessions
            .get(&q.session_id)
            .ok_or_else(|| (StatusCode::FORBIDDEN, "Sessão inválida".to_string()))?;
        let file_entry = sess
            .files
            .get(&q.file_id)
            .cloned()
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "fileId desconhecido".to_string()))?;
        if file_entry.token != q.token {
            return Err((StatusCode::FORBIDDEN, "Token inválido".to_string()));
        }
        (sess.sender_alias.clone(), file_entry)
    };

    let dest_dir = downloads_sync_dir();
    fs::create_dir_all(&dest_dir)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let safe_name = sanitize_filename(&entry.file_name);
    let save_path = dest_dir.join(&safe_name);
    let mut out_file = File::create(&save_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        out_file
            .write_all(&chunk)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        written += chunk.len() as u64;

        let pct = if entry.size > 0 {
            ((written.saturating_mul(100)) / entry.size).min(100) as u8
        } else {
            100
        };
        let _ = ctx.app.emit(
            "sync://transfer-progress",
            TransferProgressPayload {
                transfer_id: q.session_id.clone(),
                file_name: safe_name.clone(),
                peer_name: sender_alias.clone(),
                bytes_done: written,
                bytes_total: entry.size.max(written),
                percent: pct,
                direction: "received".to_string(),
            },
        );
    }

    out_file
        .flush()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    record_activity(
        &ctx.state,
        &ctx.app,
        TransferActivity {
            id: uuid::Uuid::new_v4().to_string(),
            kind: "file".to_string(),
            title: safe_name.clone(),
            preview: None,
            size_bytes: written,
            peer_name: sender_alias.clone(),
            direction: "received".to_string(),
            saved_path: Some(save_path.to_string_lossy().to_string()),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
        },
    )
    .await;

    let _ = ctx.app.emit(
        "sync://toast",
        format!("📱 Arquivo '{}' recebido de {}", safe_name, sender_alias),
    );

    Ok(StatusCode::OK)
}

async fn ls_cancel(State(ctx): State<LocalSendCtx>, Query(q): Query<HashMap<String, String>>) -> StatusCode {
    if let Some(sid) = q.get("sessionId") {
        ctx.sessions.write().await.remove(sid);
    }
    StatusCode::OK
}

fn candidate_schemes(peer: &PeerDevice) -> [&'static str; 2] {
    if peer.protocol.as_deref() == Some("http") {
        ["http", "https"]
    } else {
        ["https", "http"]
    }
}

/// Envia texto / clipboard para um dispositivo Android rodando LocalSend v2.
pub async fn send_text_via_localsend(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer: &PeerDevice,
    text: &str,
) -> Result<String, String> {
    let mut files = HashMap::new();
    files.insert(
        "clip-0".to_string(),
        LocalSendFileDto {
            id: "clip-0".to_string(),
            file_name: "clipboard.txt".to_string(),
            size: text.len() as u64,
            file_type: "text/plain".to_string(),
            preview: Some(text.to_string()),
        },
    );

    let req_body = PrepareUploadRequestDto {
        info: local_info_dto(state),
        files,
    };

    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let mut last_err = String::new();
    for scheme in candidate_schemes(peer) {
        let url = format!("{scheme}://{}:{}/api/localsend/v2/prepare-upload", peer.ip, peer.port);
        match client.post(&url).json(&req_body).send().await {
            Ok(resp) if resp.status().is_success() || resp.status() == StatusCode::NO_CONTENT => {
                let preview: String = text.chars().take(120).collect();
                record_activity(
                    state,
                    app,
                    TransferActivity {
                        id: uuid::Uuid::new_v4().to_string(),
                        kind: "clipboard".to_string(),
                        title: format!("Texto enviado p/ {}", peer.name),
                        preview: Some(preview),
                        size_bytes: text.len() as u64,
                        peer_name: peer.name.clone(),
                        direction: "sent".to_string(),
                        saved_path: None,
                        timestamp: Local::now().format("%H:%M:%S").to_string(),
                    },
                )
                .await;
                return Ok(format!("📱 Texto enviado para {} via LocalSend!", peer.name));
            }
            Ok(resp) => {
                last_err = format!("LocalSend respondeu status {}", resp.status());
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    Err(format!(
        "Não foi possível entregar ao LocalSend em {} ({}:{}): abra o app LocalSend no celular ({last_err})",
        peer.name, peer.ip, peer.port
    ))
}

/// Envia arquivos em streaming para um dispositivo Android rodando LocalSend v2.
pub async fn send_files_via_localsend(
    app: &AppHandle,
    state: &Arc<AppState>,
    peer: &PeerDevice,
    file_paths: Vec<String>,
) -> Result<String, String> {
    let mut files_meta = HashMap::new();
    let mut ordered = Vec::new();

    for (idx, raw_path) in file_paths.iter().enumerate() {
        let p = PathBuf::from(raw_path);
        let meta = fs::metadata(&p)
            .await
            .map_err(|e| format!("Erro ao ler '{}': {e}", raw_path))?;
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("file_{idx}.bin"));
        let fid = format!("file-{idx}");
        files_meta.insert(
            fid.clone(),
            LocalSendFileDto {
                id: fid.clone(),
                file_name: fname.clone(),
                size: meta.len(),
                file_type: "application/octet-stream".to_string(),
                preview: None,
            },
        );
        ordered.push((fid, fname, p, meta.len()));
    }

    let prep_req = PrepareUploadRequestDto {
        info: local_info_dto(state),
        files: files_meta,
    };

    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(60)) // Tempo p/ aceitar no celular se PIN/confirmação estiver ativo
        .build()
        .map_err(|e| e.to_string())?;

    let mut active_scheme = None;
    let mut prep_resp: Option<PrepareUploadResponseDto> = None;
    let mut last_err = String::new();

    for scheme in candidate_schemes(peer) {
        let url = format!("{scheme}://{}:{}/api/localsend/v2/prepare-upload", peer.ip, peer.port);
        match client.post(&url).json(&prep_req).send().await {
            Ok(resp) if resp.status().is_success() => {
                let parsed = resp
                    .json::<PrepareUploadResponseDto>()
                    .await
                    .map_err(|e| format!("Resposta inválida do LocalSend: {e}"))?;
                active_scheme = Some(scheme);
                prep_resp = Some(parsed);
                break;
            }
            Ok(resp) => {
                last_err = format!("Transferência recusada ou status {}", resp.status());
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    let (Some(scheme), Some(session)) = (active_scheme, prep_resp) else {
        return Err(format!(
            "Falha ao iniciar envio LocalSend para {} (verifique se o LocalSend está aberto na tela do celular): {}",
            peer.name, last_err
        ));
    };

    for (fid, fname, path, total_bytes) in ordered {
        let Some(token) = session.files.get(&fid) else {
            continue;
        };
        let file = File::open(&path)
            .await
            .map_err(|e| format!("Erro ao abrir '{}': {e}", fname))?;

        let tid_prog = session.session_id.clone();
        let fname_prog = fname.clone();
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

        let upload_url = format!(
            "{scheme}://{}:{}/api/localsend/v2/upload?sessionId={}&fileId={}&token={}",
            peer.ip, peer.port, session.session_id, fid, token
        );

        let resp = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| e.to_string())?
            .post(&upload_url)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", total_bytes)
            .body(reqwest::Body::wrap_stream(stream))
            .send()
            .await
            .map_err(|e| format!("Erro durante upload de '{}': {e}", fname))?;

        if !resp.status().is_success() {
            return Err(format!("LocalSend retornou {} para '{}'", resp.status(), fname));
        }

        record_activity(
            state,
            app,
            TransferActivity {
                id: uuid::Uuid::new_v4().to_string(),
                kind: "file".to_string(),
                title: fname,
                preview: None,
                size_bytes: total_bytes,
                peer_name: peer.name.clone(),
                direction: "sent".to_string(),
                saved_path: Some(path.to_string_lossy().to_string()),
                timestamp: Local::now().format("%H:%M:%S").to_string(),
            },
        )
        .await;
    }

    Ok(format!(
        "📱 {} arquivo(s) entregue(s) em {} via LocalSend!",
        file_paths.len(),
        peer.name
    ))
}
