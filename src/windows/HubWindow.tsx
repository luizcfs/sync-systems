import React, { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  Activity,
  BatteryCharging,
  CheckCircle2,
  ClipboardCopy,
  Download,
  Gamepad2,
  Laptop,
  Monitor,
  Plus,
  RefreshCw,
  Send,
  Smartphone,
  Sparkles,
  Tv,
  Wifi,
  XCircle,
  Zap,
} from "lucide-react";
import {
  fetchBootstrap,
  installStreamingComponent,
  isTauriRuntime,
  pickAndSendFiles,
  probeStreamingHost,
  pushClipboardToPeer,
  refreshEcosystem,
  runAndroidTool,
  savePinnedPeer,
  startGameStream,
  subscribeSyncEvents,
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
      return "Android • One UI";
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

export const HubWindow: React.FC = () => {
  const [tab, setTab] = useState<ActiveTab>("devices");
  const [localDevice, setLocalDevice] = useState<PeerDevice | null>(null);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [activities, setActivities] = useState<TransferActivity[]>([]);
  const [streaming, setStreaming] = useState<StreamingReadiness | null>(null);
  const [androidTools, setAndroidTools] = useState<AndroidToolsStatus | null>(null);
  const [hostProbe, setHostProbe] = useState<RemoteHostProbe | null>(null);
  const [progress, setProgress] = useState<TransferProgressPayload | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Estado do modal nativo <dialog> para adicionar/editar peer & MAC Wake-on-LAN
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const [formName, setFormName] = useState("Desktop Gaming Host");
  const [formIp, setFormIp] = useState("gaming-pc.local");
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

      const streamTargetIp =
        data.local_device.os === "windows"
          ? "127.0.0.1"
          : data.peers.find((p) => p.os === "windows")?.ip || "gaming-pc.local";
      const probe = await probeStreamingHost(streamTargetIp);
      setHostProbe(probe);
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
    }).then((fns) => {
      cleanups = fns;
    });

    // Fallback de light-dismiss por coordenadas p/ <dialog> conforme Modern Web Guidance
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
      const targetIp =
        data.local_device.os === "windows"
          ? "127.0.0.1"
          : data.peers.find((p) => p.os === "windows")?.ip || "gaming-pc.local";
      setHostProbe(await probeStreamingHost(targetIp));
      notify("Ecossistema sincronizado!");
    } catch (e) {
      notify(String(e));
    } finally {
      setBusy(false);
    }
  };

  const openAddPeerModal = (prefill?: PeerDevice) => {
    if (prefill) {
      setFormName(prefill.name);
      setFormIp(prefill.ip);
      setFormPort(String(prefill.port));
      setFormOs(prefill.os);
      setFormMac(prefill.mac_address ?? "");
    }
    dialogRef.current?.showModal();
  };

  const handleSavePeer = async (ev: React.FormEvent) => {
    ev.preventDefault();
    try {
      const id = `peer-${formIp.replace(/[^a-zA-Z0-9]/g, "-")}`;
      const updated = await savePinnedPeer({
        id,
        name: formName.trim() || formIp,
        ip: formIp.trim(),
        port: Number(formPort) || 53319,
        os: formOs,
        mac_address: formMac.trim() ? formMac.trim() : null,
      });
      setPeers(updated);
      dialogRef.current?.close();
      notify(`Dispositivo ${formName} salvo!`);
    } catch (e) {
      notify(String(e));
    }
  };

  const gamingHost = peers.find((p) => p.os === "windows" || p.mac_address) ?? {
    id: "preset-windows-host",
    name: "Desktop Gaming Host",
    ip: "gaming-pc.local",
    mac_address: null as string | null,
    online: localDevice?.os === "windows",
  };

  return (
    <div className="hub-shell" data-os={localDevice?.os ?? "unknown"}>
      {/* Barra superior estilo macOS Liquid Glass */}
      <header className="hub-titlebar" data-tauri-drag-region>
        <div className="traffic-lights">
          <button
            type="button"
            className="traffic-dot close"
            aria-label="Fechar painel"
            onClick={() => isTauriRuntime() && getCurrentWindow().hide()}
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
          <div style={{ marginLeft: 10, display: "flex", alignItems: "center", gap: 7 }} data-tauri-drag-region>
            <Sparkles size={15} color="#56ccf2" />
            <strong style={{ fontSize: 13.5, letterSpacing: "-0.01em" }} data-tauri-drag-region>
              SyncSystems
            </strong>
          </div>
        </div>

        <nav className="hub-tabs" aria-label="Seções principais">
          <button
            type="button"
            className={`hub-tab ${tab === "devices" ? "active" : ""}`}
            onClick={() => setTab("devices")}
          >
            <Wifi size={14} />
            <span>Sistemas ({peers.length + 1})</span>
          </button>
          <button
            type="button"
            className={`hub-tab ${tab === "streaming" ? "active" : ""}`}
            onClick={() => setTab("streaming")}
          >
            <Tv size={14} />
            <span>Sunshine & Moonlight</span>
          </button>
          <button
            type="button"
            className={`hub-tab ${tab === "activity" ? "active" : ""}`}
            onClick={() => setTab("activity")}
          >
            <Activity size={14} />
            <span>Clipboard & Android</span>
          </button>
        </nav>

        <div className="hub-toolbar-actions">
          <button
            type="button"
            className="glass-pill-btn"
            onClick={() => openAddPeerModal()}
            title="Adicionar ou editar IP e MAC Wake-on-LAN"
          >
            <Plus size={14} />
            <span>Host / WoL</span>
          </button>
          <button
            type="button"
            className="glass-pill-btn"
            onClick={handleManualRefresh}
            disabled={busy}
            title="Atualizar status da rede"
          >
            <RefreshCw size={14} />
            <span>{busy ? "Sincronizando..." : "Atualizar"}</span>
          </button>
        </div>
      </header>

      <main className="hub-content">
        {/* Banner deste sistema local */}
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
                  {localDevice.battery_percent !== null && ` • Bateria ${localDevice.battery_percent}%`}
                </p>
              </div>
            </div>

            {progress && (
              <div className="chip amber">
                Transferindo {progress.file_name}: {progress.percent}% (
                {formatBytes(progress.bytes_done)})
              </div>
            )}
          </section>
        )}

        {/* ABA 1: DISPOSITIVOS DO ECOSSISTEMA */}
        {tab === "devices" && (
          <section className="devices-grid" aria-label="Dispositivos conectados">
            {peers.map((peer) => (
              <article key={peer.id} className="droplet-card">
                <div className="card-header">
                  <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
                    <div className="os-avatar">{osIcon(peer.os)}</div>
                    <div>
                      <h2 style={{ fontSize: 15, fontWeight: 600 }}>{peer.name}</h2>
                      <p style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                        {osBadgeLabel(peer.os)} • <code>{peer.ip}</code>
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
                      ? "mDNS Zero-Config"
                      : peer.channel === "local_send"
                      ? "LocalSend v2"
                      : "IP Direto / Cross-Subnet"}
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
                    <span>Enviar Arquivo</span>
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
                    <span>Mandar Clipboard</span>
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
                      <span>Wake-on-LAN</span>
                    </button>
                  )}

                  {peer.os === "android" && (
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
                      <span>Espelhar scrcpy</span>
                    </button>
                  )}

                  <button
                    type="button"
                    className="glass-pill-btn"
                    onClick={() => openAddPeerModal(peer)}
                  >
                    <span>Configurar</span>
                  </button>
                </div>
              </article>
            ))}
          </section>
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
                    Verifica se o Host RTX 3060 e o Cliente atual estão prontos para transmitir em
                    baixa latência.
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
                        : `Não instalado — sugestão: ${streaming.install_hint_host}`
                      : hostProbe?.sunshine_http_open || hostProbe?.sunshine_webui_open
                      ? "Portas 47989/47990 respondendo prontas para stream!"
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
                      ? `Instalado em: ${streaming.client_binary_path}`
                      : `Ausente — comando: ${streaming.install_hint_client}`}
                  </p>
                </div>
                {streaming.client_installed ? (
                  <CheckCircle2 size={20} color="#34d399" />
                ) : (
                  <XCircle size={20} color="#fbbf24" />
                )}
              </div>

              <div className="card-actions" style={{ marginTop: 6 }}>
                <button
                  type="button"
                  className="glass-pill-btn primary"
                  onClick={async () => {
                    try {
                      const msg = await startGameStream(
                        hostProbe?.ip ?? gamingHost.ip,
                        gamingHost.mac_address,
                        "Desktop"
                      );
                      notify(msg);
                    } catch (e) {
                      notify(String(e));
                    }
                  }}
                >
                  <Gamepad2 size={14} />
                  <span>⚡ Acordar Host & Iniciar Stream</span>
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
                    <code>{gamingHost.ip}</code>. Você pode acordar o host direto do Mac ou do Steam
                    Deck antes de abrir um jogo.
                  </>
                ) : (
                  <>
                    Cadastre o MAC Address do seu PC Host no botão <strong>+ Host / WoL</strong>{" "}
                    (salvo apenas localmente em <code>~/.syncsystems/peers.json</code>) para
                    ligá-lo remotamente com 1 clique.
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
              <h2 style={{ fontSize: 15.5, fontWeight: 600 }}>
                Transferências & Área de Transferência
              </h2>
              {activities.length === 0 ? (
                <p style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                  Nenhuma transferência nesta sessão ainda. Arraste um arquivo sobre a{" "}
                  <strong>Gota no topo da tela</strong> ou clique em <em>Mandar Clipboard</em> em
                  qualquer sistema! Os arquivos recebidos caem direto em{" "}
                  <code>Downloads/SyncSystems</code>.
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
              <h2 style={{ fontSize: 15.5, fontWeight: 600 }}>Ponte Galaxy S25 Ultra (Android)</h2>
              <p style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Integrações externas leves detectadas neste computador para conversar com seu S25
                Ultra sem pesar no armazenamento:
              </p>

              <div className="meta-chips">
                <span className="chip emerald">LocalSend Multicast: Ativo Nativo</span>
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
                {localDevice?.os === "macos" && (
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

      {/* Modal nativo <dialog> acessível (Modern Web Guidance) */}
      <dialog ref={dialogRef} className="liquid-dialog" aria-labelledby="peer-dialog-title">
        <h1 id="peer-dialog-title" style={{ fontSize: 16, marginBottom: 14 }}>
          Configurar Dispositivo / Wake-on-LAN
        </h1>
        <form onSubmit={handleSavePeer}>
          <div className="field-group">
            <label htmlFor="peer-name">Nome do Sistema</label>
            <input
              id="peer-name"
              className="glass-input"
              value={formName}
              onChange={(e) => setFormName(e.target.value)}
              required
              autoFocus
            />
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "1fr 110px", gap: 10 }}>
            <div className="field-group">
              <label htmlFor="peer-ip">IP ou Hostname (.local / Tailscale)</label>
              <input
                id="peer-ip"
                className="glass-input"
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

          <div style={{ display: "grid", gridTemplateColumns: "150px 1fr", gap: 10 }}>
            <div className="field-group">
              <label htmlFor="peer-os">Plataforma</label>
              <select
                id="peer-os"
                className="glass-input"
                value={formOs}
                onChange={(e) => setFormOs(e.target.value as OsKind)}
              >
                <option value="windows">Windows 11</option>
                <option value="macos">macOS</option>
                <option value="steamos">SteamOS (Deck)</option>
                <option value="android">Android</option>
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

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 8 }}>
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
        </form>
      </dialog>
    </div>
  );
};
