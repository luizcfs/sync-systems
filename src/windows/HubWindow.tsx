import React, { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  Activity,
  BatteryCharging,
  CheckCircle2,
  ClipboardCopy,
  Download,
  ExternalLink,
  FolderOpen,
  Gamepad2,
  Laptop,
  Monitor,
  Plus,
  RefreshCw,
  Repeat,
  Send,
  Settings2,
  Smartphone,
  Sparkles,
  Trash2,
  Tv,
  Wifi,
  XCircle,
  Zap,
} from "lucide-react";
import {
  deletePeer,
  fetchBootstrap,
  installStreamingComponent,
  isTauriRuntime,
  openDownloadsFolder,
  openSunshinePinPage,
  pickAndSendFiles,
  probeStreamingHost,
  pushClipboardToPeer,
  refreshEcosystem,
  runAndroidTool,
  savePinnedPeer,
  setAutoClipboardSync,
  startGameStream,
  subscribeSyncEvents,
  toggleHubWindow,
  wakePeer,
} from "../api";
import type {
  AndroidToolsStatus,
  OsKind,
  PeerDevice,
  RemoteHostProbe,
  StreamingReadiness,
  TransferActivity,
  TransferProgressPayload,
} from "../types";

type ActiveTab = "devices" | "streaming" | "activity";

function osBadgeLabel(os: OsKind): string {
  switch (os) {
    case "macos":
      return "macOS • Apple Silicon";
    case "windows":
      return "Windows 11";
    case "steamos":
      return "SteamOS • Deck OLED";
    case "android":
      return "Android • LocalSend";
    case "linux":
      return "Linux";
    default:
      return "Sistema Remoto";
  }
}

function osIcon(os: OsKind) {
  switch (os) {
    case "macos":
      return <Laptop size={20} />;
    case "windows":
      return <Monitor size={20} />;
    case "steamos":
      return <Gamepad2 size={20} />;
    case "android":
      return <Smartphone size={20} />;
    default:
      return <Monitor size={20} />;
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export interface HubWindowProps {
  /** Alterna a janela principal para o Modo Gaming (Console Hub) sem reiniciar o app. */
  onEnterGamingMode?: () => void;
}

export const HubWindow: React.FC<HubWindowProps> = ({ onEnterGamingMode }) => {
  const [tab, setTab] = useState<ActiveTab>("devices");
  const [localDevice, setLocalDevice] = useState<PeerDevice | null>(null);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [activities, setActivities] = useState<TransferActivity[]>([]);
  const [streaming, setStreaming] = useState<StreamingReadiness | null>(null);
  const [androidTools, setAndroidTools] = useState<AndroidToolsStatus | null>(null);
  const [hostProbe, setHostProbe] = useState<RemoteHostProbe | null>(null);
  const [progress, setProgress] = useState<TransferProgressPayload | null>(null);
  const [autoClipSync, setAutoClipSync] = useState(false);
  const [streamTargetApp, setStreamTargetApp] = useState("Desktop");
  const [toast, setToast] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Modal nativo <dialog> preservando editingPeerId para editar sem duplicar!
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const [editingPeerId, setEditingPeerId] = useState<string | null>(null);
  const [formName, setFormName] = useState("Desktop Gaming Host");
  const [formIp, setFormIp] = useState("");
  const [formPort, setFormPort] = useState("53319");
  const [formOs, setFormOs] = useState<OsKind>("windows");
  const [formMac, setFormMac] = useState("");

  const notify = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => {
      setToast((cur) => (cur === msg ? null : cur));
    }, 3800);
  };

  const loadInitial = async () => {
    setBusy(true);
    try {
      const data = await fetchBootstrap();
      setLocalDevice(data.local_device);
      setPeers(data.peers);
      setActivities(data.activities);
      setStreaming(data.streaming);
      setAndroidTools(data.android_tools);
      setAutoClipSync(data.settings.auto_clipboard_sync);

      const winPeer = data.peers.find((p) => p.os === "windows" || p.sunshine_running);
      const streamTargetIp =
        data.local_device.os === "windows"
          ? "127.0.0.1"
          : winPeer?.ip || "gaming-pc.local";
      if (streamTargetIp !== "gaming-pc.local") {
        setHostProbe(await probeStreamingHost(streamTargetIp));
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    loadInitial();

    let cleanups: (() => void)[] = [];
    subscribeSyncEvents({
      onPeers: setPeers,
      onActivities: setActivities,
      onProgress: (p) => {
        setProgress(p);
        if (p.percent >= 100) {
          window.setTimeout(() => setProgress(null), 1600);
        }
      },
      onToast: notify,
      onSettings: (s) => setAutoClipSync(s.auto_clipboard_sync),
    }).then((fns) => {
      cleanups = fns;
    });

    const dlg = dialogRef.current;
    if (dlg) {
      let pressedOutside = false;
      const isOutside = (ev: PointerEvent) => {
        const r = dlg.getBoundingClientRect();
        return (
          ev.clientX < r.left ||
          ev.clientX > r.right ||
          ev.clientY < r.top ||
          ev.clientY > r.bottom
        );
      };
      const onDown = (ev: PointerEvent) => {
        pressedOutside = isOutside(ev);
      };
      const onUp = (ev: PointerEvent) => {
        if (pressedOutside && isOutside(ev) && dlg.open) {
          dlg.close();
        }
      };
      dlg.addEventListener("pointerdown", onDown);
      dlg.addEventListener("pointerup", onUp);
      return () => {
        cleanups.forEach((fn) => fn());
        dlg.removeEventListener("pointerdown", onDown);
        dlg.removeEventListener("pointerup", onUp);
      };
    }

    return () => {
      cleanups.forEach((fn) => fn());
    };
  }, []);

  const handleManualRefresh = async () => {
    setBusy(true);
    try {
      const data = await refreshEcosystem();
      setLocalDevice(data.local_device);
      setPeers(data.peers);
      setStreaming(data.streaming);
      setAndroidTools(data.android_tools);
      setAutoClipSync(data.settings.auto_clipboard_sync);
      const winPeer = data.peers.find((p) => p.os === "windows" || p.sunshine_running);
      const targetIp =
        data.local_device.os === "windows" ? "127.0.0.1" : winPeer?.ip || "";
      if (targetIp) {
        setHostProbe(await probeStreamingHost(targetIp));
      }
      notify("Rede escaneada e sincronizada!");
    } catch (e) {
      notify(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleAutoClipboard = async () => {
    try {
      const next = !autoClipSync;
      const updated = await setAutoClipboardSync(next);
      setAutoClipSync(updated.auto_clipboard_sync);
      notify(
        updated.auto_clipboard_sync
          ? "🔄 Auto-Sync de Ctrl+C / Cmd+C ATIVADO entre sistemas online!"
          : "Auto-Sync de Clipboard pausado (modo manual com 1 clique)."
      );
    } catch (e) {
      notify(String(e));
    }
  };

  const openAddPeerModal = (prefill?: PeerDevice) => {
    if (prefill) {
      setEditingPeerId(prefill.id);
      setFormName(prefill.name);
      setFormIp(prefill.ip);
      setFormPort(String(prefill.port));
      setFormOs(prefill.os);
      setFormMac(prefill.mac_address ?? "");
    } else {
      setEditingPeerId(null);
      setFormName("");
      setFormIp("");
      setFormPort("53319");
      setFormOs("windows");
      setFormMac("");
    }
    dialogRef.current?.showModal();
  };

  const handleSavePeer = async (ev: React.FormEvent) => {
    ev.preventDefault();
    try {
      const id =
        editingPeerId ?? `peer-${formIp.trim().replace(/[^a-zA-Z0-9]/g, "-")}`;
      const updated = await savePinnedPeer({
        id,
        name: formName.trim() || formIp.trim(),
        ip: formIp.trim(),
        port: Number(formPort) || (formOs === "android" ? 53317 : 53319),
        os: formOs,
        mac_address: formMac.trim() ? formMac.trim() : null,
      });
      setPeers(updated);
      dialogRef.current?.close();
      notify(`Dispositivo ${formName || formIp} salvo!`);
    } catch (e) {
      notify(String(e));
    }
  };

  const handleDeletePeer = async (peer: PeerDevice) => {
    try {
      const updated = await deletePeer(peer.id);
      setPeers(updated);
      if (dialogRef.current?.open) {
        dialogRef.current.close();
      }
      notify(`Dispositivo '${peer.name}' removido.`);
    } catch (e) {
      notify(String(e));
    }
  };

  const gamingHost = peers.find((p) => p.os === "windows" || p.mac_address || p.sunshine_running) ?? {
    id: "preset-windows-host",
    name: "Desktop Gaming Host",
    ip: localDevice?.os === "windows" ? localDevice.ip : "gaming-pc.local",
    mac_address: null as string | null,
    online: localDevice?.os === "windows",
  };

  return (
    <div className="hub-shell" data-os={localDevice?.os ?? "unknown"}>
      <header className="hub-titlebar">
        <div className="traffic-lights">
          <button
            type="button"
            className="traffic-dot close"
            aria-label="Fechar painel"
            onClick={() => toggleHubWindow(false)}
          />
          <button
            type="button"
            className="traffic-dot minimize"
            aria-label="Minimizar painel"
            onClick={() => isTauriRuntime() && getCurrentWindow().minimize()}
          />
          <button
            type="button"
            className="traffic-dot expand"
            aria-label="Maximizar painel"
            onClick={() => isTauriRuntime() && getCurrentWindow().toggleMaximize()}
          />
          <div
            style={{ marginLeft: 10, display: "flex", alignItems: "center", gap: 7 }}
            data-tauri-drag-region
          >
            <Sparkles size={15} color="#56ccf2" />
            <strong style={{ fontSize: 13.5, letterSpacing: "-0.01em" }} data-tauri-drag-region>
              SyncSystems
            </strong>
          </div>
        </div>

        <div className="hub-drag-spacer" data-tauri-drag-region />

        <nav className="hub-tabs" aria-label="Seções principais">
          <button
            type="button"
            className={`hub-tab ${tab === "devices" ? "active" : ""}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={() => setTab("devices")}
          >
            <Wifi size={14} />
            <span>Sistemas ({peers.length + 1})</span>
          </button>
          <button
            type="button"
            className={`hub-tab ${tab === "streaming" ? "active" : ""}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={() => setTab("streaming")}
          >
            <Tv size={14} />
            <span>Sunshine & Moonlight</span>
          </button>
          <button
            type="button"
            className={`hub-tab ${tab === "activity" ? "active" : ""}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={() => setTab("activity")}
          >
            <Activity size={14} />
            <span>Clipboard & Android</span>
          </button>
        </nav>

        <div className="hub-drag-spacer" data-tauri-drag-region />

        <div className="hub-toolbar-actions">
          {onEnterGamingMode && (
            <button
              type="button"
              className="glass-pill-btn"
              onClick={onEnterGamingMode}
              title="Entrar no Modo Gaming (Console Hub p/ Controle)"
              aria-label="Entrar no Modo Gaming"
            >
              <Gamepad2 size={14} />
            </button>
          )}
          <button
            type="button"
            className="glass-pill-btn"
            onClick={() => openAddPeerModal()}
            title="Adicionar novo dispositivo ou MAC Wake-on-LAN"
          >
            <Plus size={14} />
            <span>Host / WoL</span>
          </button>
          <button
            type="button"
            className="glass-pill-btn"
            onClick={handleManualRefresh}
            disabled={busy}
            title="Escanear sub-rede local /24 e atualizar status"
          >
            <RefreshCw size={14} />
            <span>{busy ? "Escaneando..." : "Atualizar"}</span>
          </button>
        </div>
      </header>

      <main className="hub-content">
        {/* Banner deste sistema local + Switch rápido de Auto-Sync Clipboard */}
        {localDevice && (
          <section className="local-banner" aria-label="Este sistema">
            <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
              <div className="os-avatar">{osIcon(localDevice.os)}</div>
              <div>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <strong style={{ fontSize: 14.5 }}>{localDevice.name} (Este dispositivo)</strong>
                  <span className="chip emerald">Ativo • Porta {localDevice.port}</span>
                </div>
                <p style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                  {osBadgeLabel(localDevice.os)} • IP Local <code>{localDevice.ip}</code>
                  {localDevice.battery_percent !== null &&
                    ` • Bateria ${localDevice.battery_percent}%`}
                </p>
              </div>
            </div>

            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              {progress && (
                <div className="chip amber">
                  {progress.file_name}: {progress.percent}% ({formatBytes(progress.bytes_done)})
                </div>
              )}

              <button
                type="button"
                className={`glass-pill-btn ${autoClipSync ? "emerald-active" : ""}`}
                onClick={handleToggleAutoClipboard}
                title="Sincronizar automaticamente qualquer Ctrl+C / Cmd+C copiado entre seus sistemas online"
              >
                <Repeat size={13} />
                <span>Auto-Sync Ctrl+C: {autoClipSync ? "ON" : "OFF"}</span>
              </button>
            </div>
          </section>
        )}

        {/* ABA 1: DISPOSITIVOS DO ECOSSISTEMA */}
        {tab === "devices" && (
          <>
            {peers.length === 0 ? (
              <section className="droplet-card" style={{ alignItems: "center", padding: 28 }}>
                <h2 style={{ fontSize: 15.5, fontWeight: 600 }}>
                  Procurando dispositivos na sua rede...
                </h2>
                <p
                  style={{
                    fontSize: 12.5,
                    color: "var(--text-secondary)",
                    textAlign: "center",
                    maxWidth: 520,
                  }}
                >
                  Abra o <strong>SyncSystems</strong> nos outros computadores (ou o app gratuito{" "}
                  <strong>LocalSend</strong> no seu Galaxy S25 Ultra na mesma Wi-Fi) e clique em{" "}
                  <em>Escanear Rede</em>, ou adicione um IP/MAC fixo para Wake-on-LAN.
                </p>
                <div style={{ display: "flex", gap: 10, marginTop: 6 }}>
                  <button
                    type="button"
                    className="glass-pill-btn primary"
                    onClick={handleManualRefresh}
                    disabled={busy}
                  >
                    <RefreshCw size={14} />
                    <span>{busy ? "Escaneando /24..." : "Escanear Rede Agora"}</span>
                  </button>
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={() => openAddPeerModal()}
                  >
                    <Plus size={14} />
                    <span>Adicionar Host / Wake-on-LAN</span>
                  </button>
                </div>
              </section>
            ) : (
              <section className="devices-grid" aria-label="Dispositivos conectados">
                {peers.map((peer) => (
                  <article key={peer.id} className="droplet-card">
                    <div className="card-header">
                      <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
                        <div className="os-avatar">{osIcon(peer.os)}</div>
                        <div>
                          <h2 style={{ fontSize: 15, fontWeight: 600 }}>{peer.name}</h2>
                          <p style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                            {osBadgeLabel(peer.os)} • <code>{peer.ip}:{peer.port}</code>
                          </p>
                        </div>
                      </div>

                      <span className={`chip ${peer.online ? "emerald" : ""}`}>
                        <span className={`status-dot ${peer.online ? "online" : "offline"}`} />
                        {peer.online
                          ? `Online${peer.latency_ms !== null ? ` • ${peer.latency_ms}ms` : ""}`
                          : "Offline / Standby"}
                      </span>
                    </div>

                    <div className="meta-chips">
                      <span className="chip">
                        Canal:{" "}
                        {peer.channel === "lan_mdns"
                          ? "LAN Auto-Discovery"
                          : peer.channel === "local_send"
                          ? "LocalSend v2 (Android)"
                          : "Host Fixo / WoL"}
                      </span>
                      {peer.mac_address && <span className="chip">MAC {peer.mac_address}</span>}
                      {peer.battery_percent !== null && (
                        <span className="chip">
                          <BatteryCharging size={12} />
                          {peer.battery_percent}%
                        </span>
                      )}
                      {peer.sunshine_running && <span className="chip emerald">Sunshine Ativo</span>}
                    </div>

                    <div className="card-actions">
                      <button
                        type="button"
                        className="glass-pill-btn primary"
                        onClick={async () => {
                          try {
                            const res = await pickAndSendFiles(peer.id);
                            if (res) notify(res);
                          } catch (e) {
                            notify(String(e));
                          }
                        }}
                      >
                        <Send size={13} />
                        <span>Arquivo</span>
                      </button>

                      <button
                        type="button"
                        className="glass-pill-btn"
                        onClick={async () => {
                          try {
                            notify(await pushClipboardToPeer(peer.id));
                          } catch (e) {
                            notify(String(e));
                          }
                        }}
                      >
                        <ClipboardCopy size={13} />
                        <span>Clipboard</span>
                      </button>

                      {peer.mac_address && (
                        <button
                          type="button"
                          className="glass-pill-btn"
                          onClick={async () => {
                            try {
                              notify(await wakePeer(peer.mac_address!, peer.ip));
                            } catch (e) {
                              notify(String(e));
                            }
                          }}
                        >
                          <Zap size={13} />
                          <span>WoL</span>
                        </button>
                      )}

                      {peer.os === "android" && androidTools?.scrcpy_installed && (
                        <button
                          type="button"
                          className="glass-pill-btn"
                          onClick={async () => {
                            try {
                              notify(await runAndroidTool("scrcpy", peer.ip));
                            } catch (e) {
                              notify(String(e));
                            }
                          }}
                        >
                          <Smartphone size={13} />
                          <span>scrcpy</span>
                        </button>
                      )}

                      <button
                        type="button"
                        className="glass-pill-btn"
                        onClick={() => openAddPeerModal(peer)}
                        title="Editar IP, Nome ou MAC Address"
                      >
                        <Settings2 size={13} />
                      </button>

                      <button
                        type="button"
                        className="glass-pill-btn danger"
                        onClick={() => handleDeletePeer(peer)}
                        title={`Remover ${peer.name}`}
                        aria-label={`Remover ${peer.name}`}
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </article>
                ))}
              </section>
            )}
          </>
        )}

        {/* ABA 2: VALIDADOR E LAUNCHER SUNSHINE/APOLLO + MOONLIGHT */}
        {tab === "streaming" && streaming && (
          <section className="stream-grid" aria-label="Diagnóstico de Game Streaming">
            <div className="droplet-card">
              <div className="card-header">
                <div>
                  <h2 style={{ fontSize: 16, fontWeight: 600 }}>
                    Validador Sunshine / Apollo ↔ Moonlight
                  </h2>
                  <p style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 3 }}>
                    Valida prontidão do Host e inicia o stream (ou abre a tela de pareamento de
                    PIN).
                  </p>
                </div>
              </div>

              <div className="CheckRow">
                <div>
                  <strong style={{ fontSize: 13 }}>
                    1. Host de Captura ({gamingHost.name} • {hostProbe?.ip ?? gamingHost.ip})
                  </strong>
                  <p style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    {streaming.local_os === "windows"
                      ? streaming.host_installed
                        ? `${streaming.host_variant} instalado localmente`
                        : `Não instalado — comando: ${streaming.install_hint_host}`
                      : hostProbe?.sunshine_http_open || hostProbe?.sunshine_webui_open
                      ? "Sunshine/Apollo online nas portas 47989/47990!"
                      : "Sunshine/Apollo não detectado nas portas 47989/47990 do Host"}
                  </p>
                </div>
                {hostProbe?.sunshine_http_open || streaming.host_running ? (
                  <CheckCircle2 size={20} color="#34d399" />
                ) : (
                  <XCircle size={20} color="#fbbf24" />
                )}
              </div>

              <div className="CheckRow">
                <div>
                  <strong style={{ fontSize: 13 }}>
                    2. Cliente Moonlight neste sistema ({localDevice?.name})
                  </strong>
                  <p style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    {streaming.client_installed
                      ? `Pronto: ${streaming.client_binary_path}`
                      : `Ausente — comando: ${streaming.install_hint_client}`}
                  </p>
                </div>
                {streaming.client_installed ? (
                  <CheckCircle2 size={20} color="#34d399" />
                ) : (
                  <XCircle size={20} color="#fbbf24" />
                )}
              </div>

              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <label htmlFor="stream-mode" style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                  Modo ao iniciar:
                </label>
                <select
                  id="stream-mode"
                  className="glass-input"
                  style={{ width: "auto", padding: "5px 10px", fontSize: 12 }}
                  value={streamTargetApp}
                  onChange={(e) => setStreamTargetApp(e.target.value)}
                >
                  <option value="Desktop">Desktop Completo</option>
                  <option value="Steam Big Picture">Steam Big Picture</option>
                  <option value="__OPEN_UI__">Apenas Abrir Moonlight (Parear PIN)</option>
                </select>
              </div>

              <div className="card-actions" style={{ marginTop: 4 }}>
                <button
                  type="button"
                  className="glass-pill-btn primary"
                  onClick={async () => {
                    try {
                      const msg = await startGameStream(
                        hostProbe?.ip ?? gamingHost.ip,
                        gamingHost.mac_address,
                        streamTargetApp
                      );
                      notify(msg);
                    } catch (e) {
                      notify(String(e));
                    }
                  }}
                >
                  <Gamepad2 size={14} />
                  <span>
                    {streamTargetApp === "__OPEN_UI__"
                      ? "Abrir Moonlight"
                      : "⚡ Acordar Host & Iniciar Stream"}
                  </span>
                </button>

                <button
                  type="button"
                  className="glass-pill-btn"
                  onClick={async () => {
                    try {
                      const targetIp =
                        localDevice?.os === "windows"
                          ? "localhost"
                          : hostProbe?.ip ?? gamingHost.ip;
                      notify(await openSunshinePinPage(targetIp));
                    } catch (e) {
                      notify(String(e));
                    }
                  }}
                  title="Abrir painel Web do Sunshine para digitar o PIN de 4 dígitos do Moonlight"
                >
                  <ExternalLink size={13} />
                  <span>Painel PIN Sunshine (:47990)</span>
                </button>

                {!streaming.client_installed && (
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={async () => {
                      try {
                        notify(await installStreamingComponent("moonlight"));
                      } catch (e) {
                        notify(String(e));
                      }
                    }}
                  >
                    <Download size={14} />
                    <span>Instalar Moonlight (1-Clique)</span>
                  </button>
                )}

                {streaming.local_os === "windows" && !streaming.host_installed && (
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={async () => {
                      try {
                        notify(await installStreamingComponent("sunshine"));
                      } catch (e) {
                        notify(String(e));
                      }
                    }}
                  >
                    <Download size={14} />
                    <span>Instalar Sunshine (winget)</span>
                  </button>
                )}
              </div>
            </div>

            <div className="droplet-card">
              <h2 style={{ fontSize: 15, fontWeight: 600 }}>Wake-on-LAN • {gamingHost.name}</h2>
              <p style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                {gamingHost.mac_address ? (
                  <>
                    MAC configurado localmente: <code>{gamingHost.mac_address}</code> em{" "}
                    <code>{gamingHost.ip}</code>. Ligue o PC direto do Mac ou do Steam Deck com 1
                    clique.
                  </>
                ) : (
                  <>
                    Cadastre o MAC Address do seu PC Host no botão <strong>+ Host / WoL</strong>{" "}
                    (salvo localmente em <code>~/.syncsystems/peers.json</code>) para ligá-lo
                    remotamente.
                  </>
                )}
              </p>

              <div className="meta-chips">
                <span className={`chip ${hostProbe?.reachable ? "emerald" : ""}`}>
                  Host {hostProbe?.reachable ? "Respondendo na LAN" : "Desligado / Em Espera"}
                </span>
                {hostProbe?.latency_ms !== null && hostProbe?.latency_ms !== undefined && (
                  <span className="chip">Ping {hostProbe.latency_ms} ms</span>
                )}
              </div>

              <div className="card-actions">
                <button
                  type="button"
                  className="glass-pill-btn primary"
                  disabled={!gamingHost.mac_address}
                  onClick={async () => {
                    if (!gamingHost.mac_address) return;
                    try {
                      notify(await wakePeer(gamingHost.mac_address, gamingHost.ip));
                    } catch (e) {
                      notify(String(e));
                    }
                  }}
                >
                  <Zap size={14} />
                  <span>Disparar Magic Packet Agora</span>
                </button>
                {!gamingHost.mac_address && (
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={() => openAddPeerModal()}
                  >
                    <span>Configurar MAC</span>
                  </button>
                )}
              </div>
            </div>
          </section>
        )}

        {/* ABA 3: ATIVIDADE RECENTE & PONTE ANDROID S25 ULTRA */}
        {tab === "activity" && (
          <section className="stream-grid" aria-label="Histórico e integrações Android">
            <div className="droplet-card">
              <div className="card-header">
                <h2 style={{ fontSize: 15.5, fontWeight: 600 }}>
                  Transferências & Área de Transferência
                </h2>
                <button
                  type="button"
                  className="glass-pill-btn"
                  onClick={async () => {
                    try {
                      await openDownloadsFolder();
                    } catch (e) {
                      notify(String(e));
                    }
                  }}
                >
                  <FolderOpen size={13} />
                  <span>Abrir Pasta</span>
                </button>
              </div>

              {activities.length === 0 ? (
                <p style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                  Nenhuma transferência nesta sessão ainda. Ative o{" "}
                  <strong>Auto-Sync Ctrl+C</strong> acima para sincronizar textos copiados
                  automaticamente, ou arraste qualquer arquivo sobre a{" "}
                  <strong>Gota no topo da tela</strong>!
                </p>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  {activities.map((act) => (
                    <div key={act.id} className="CheckRow">
                      <div style={{ overflow: "hidden" }}>
                        <strong style={{ fontSize: 12.5 }}>
                          {act.direction === "received" ? "📥 " : "📤 "}
                          {act.title}
                        </strong>
                        <p
                          style={{
                            fontSize: 11.5,
                            color: "var(--text-secondary)",
                            whiteSpace: "nowrap",
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                          }}
                        >
                          {act.preview ?? formatBytes(act.size_bytes)} • {act.timestamp}
                        </p>
                      </div>
                      {act.preview && (
                        <button
                          type="button"
                          className="glass-pill-btn"
                          onClick={async () => {
                            await writeText(act.preview!);
                            notify("Texto copiado!");
                          }}
                        >
                          <ClipboardCopy size={12} />
                          <span>Copiar</span>
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </div>

            <div className="droplet-card">
              <h2 style={{ fontSize: 15.5, fontWeight: 600 }}>Ponte Android (Galaxy S25 Ultra)</h2>
              <p style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                O SyncSystems agora fala o protocolo <strong>LocalSend v2 completo</strong>{" "}
                (envio e recebimento na porta <code>53317</code>)! Basta instalar o app gratuito{" "}
                <strong>LocalSend</strong> na Play Store do S25 Ultra conectado na mesma Wi-Fi —
                ele aparece automaticamente em <em>Sistemas</em> e também enxerga seus PCs!
              </p>

              <div className="meta-chips">
                <span className="chip emerald">LocalSend v2 TX/RX: Integrado Nativo</span>
                <span className={`chip ${androidTools?.kdeconnect_installed ? "emerald" : ""}`}>
                  KDE Connect: {androidTools?.kdeconnect_installed ? "Instalado" : "Opcional"}
                </span>
                <span className={`chip ${androidTools?.scrcpy_installed ? "emerald" : ""}`}>
                  scrcpy + ADB: {androidTools?.scrcpy_installed ? "Pronto" : "Opcional"}
                </span>
                {localDevice?.os === "macos" && (
                  <span className={`chip ${androidTools?.openmtp_installed ? "emerald" : ""}`}>
                    OpenMTP USB: {androidTools?.openmtp_installed ? "Instalado" : "Opcional"}
                  </span>
                )}
              </div>

              <div className="card-actions">
                {androidTools?.kdeconnect_installed && (
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={async () => {
                      try {
                        notify(await runAndroidTool("kdeconnect"));
                      } catch (e) {
                        notify(String(e));
                      }
                    }}
                  >
                    <span>Abrir KDE Connect</span>
                  </button>
                )}
                {localDevice?.os === "macos" && androidTools?.openmtp_installed && (
                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={async () => {
                      try {
                        notify(await runAndroidTool("openmtp"));
                      } catch (e) {
                        notify(String(e));
                      }
                    }}
                  >
                    <span>Abrir OpenMTP (USB)</span>
                  </button>
                )}
              </div>
            </div>
          </section>
        )}
      </main>

      {toast && (
        <div className="liquid-toast" role="status" aria-live="polite">
          {toast}
        </div>
      )}

      <dialog ref={dialogRef} className="liquid-dialog" aria-labelledby="peer-dialog-title">
        <h1 id="peer-dialog-title" style={{ fontSize: 16, marginBottom: 14 }}>
          {editingPeerId ? "Editar Dispositivo" : "Adicionar Dispositivo / Wake-on-LAN"}
        </h1>
        <form onSubmit={handleSavePeer}>
          <div className="field-group">
            <label htmlFor="peer-name">Nome do Sistema</label>
            <input
              id="peer-name"
              className="glass-input"
              placeholder="Ex: PC Gaming RTX / Galaxy S25 Ultra"
              value={formName}
              onChange={(e) => setFormName(e.target.value)}
              required
              autoFocus
            />
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "1fr 110px", gap: 10 }}>
            <div className="field-group">
              <label htmlFor="peer-ip">IP na Rede (ou Tailscale)</label>
              <input
                id="peer-ip"
                className="glass-input"
                placeholder="Ex: 192.168.0.10"
                value={formIp}
                onChange={(e) => setFormIp(e.target.value)}
                required
              />
            </div>
            <div className="field-group">
              <label htmlFor="peer-port">Porta</label>
              <input
                id="peer-port"
                className="glass-input"
                value={formPort}
                onChange={(e) => setFormPort(e.target.value)}
                required
              />
            </div>
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "160px 1fr", gap: 10 }}>
            <div className="field-group">
              <label htmlFor="peer-os">Plataforma</label>
              <select
                id="peer-os"
                className="glass-input"
                value={formOs}
                onChange={(e) => {
                  const nextOs = e.target.value as OsKind;
                  setFormOs(nextOs);
                  if (nextOs === "android" && formPort === "53319") {
                    setFormPort("53317");
                  } else if (nextOs !== "android" && formPort === "53317") {
                    setFormPort("53319");
                  }
                }}
              >
                <option value="windows">Windows 11</option>
                <option value="macos">macOS</option>
                <option value="steamos">SteamOS (Deck)</option>
                <option value="android">Android (LocalSend)</option>
                <option value="linux">Linux</option>
              </select>
            </div>
            <div className="field-group">
              <label htmlFor="peer-mac">MAC Address (p/ Wake-on-LAN)</label>
              <input
                id="peer-mac"
                className="glass-input"
                placeholder="AA:BB:CC:DD:EE:FF"
                value={formMac}
                onChange={(e) => setFormMac(e.target.value)}
              />
            </div>
          </div>

          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              gap: 8,
              marginTop: 10,
            }}
          >
            <div>
              {editingPeerId && (
                <button
                  type="button"
                  className="glass-pill-btn danger"
                  onClick={() => {
                    const found = peers.find((p) => p.id === editingPeerId);
                    if (found) handleDeletePeer(found);
                  }}
                >
                  <Trash2 size={13} />
                  <span>Excluir</span>
                </button>
              )}
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <button
                type="button"
                className="glass-pill-btn"
                onClick={() => dialogRef.current?.close()}
              >
                Cancelar
              </button>
              <button type="submit" className="glass-pill-btn primary">
                Salvar Sistema
              </button>
            </div>
          </div>
        </form>
      </dialog>
    </div>
  );
};
