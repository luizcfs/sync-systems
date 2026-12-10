import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  ArrowUpCircle,
  Battery,
  BatteryCharging,
  CheckCircle2,
  ClipboardCopy,
  ClipboardList,
  Download,
  FileText,
  FolderOpen,
  Gamepad2,
  Laptop,
  Monitor,
  Moon,
  Power,
  Radio,
  RefreshCw,
  Repeat,
  Send,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Tv,
  Wifi,
  Zap,
} from "lucide-react";
import {
  checkForUpdates,
  exitApp,
  fetchBootstrap,
  installStreamingComponent,
  isTauriRuntime,
  openDownloadsFolder,
  openReleaseUrl,
  probeStreamingHost,
  pushClipboardToPeer,
  refreshEcosystem,
  sendRemotePower,
  setAutoClipboardSync,
  startGameStream,
  subscribeSyncEvents,
  wakePeer,
} from "../api";
import {
  focusFirstGamepadElement,
  isDirection,
  useGamepadNavigation,
} from "../hooks/useGamepadNavigation";
import type { GamepadButton } from "../hooks/useGamepadNavigation";
import type {
  BootstrapPayload,
  ConnectionChannel,
  OsKind,
  PeerDevice,
  PowerAction,
  RemoteHostProbe,
  StreamingReadiness,
  TransferActivity,
  UpdateInfo,
} from "../types";

/* ==========================================================================
   Constantes & tipos
   ========================================================================== */

type GamingTab = "launch" | "ecosystem" | "clipboard";
type StreamMode = "Desktop" | "Steam Big Picture" | "__OPEN_UI__";
type HostStatus = "ready" | "awake" | "off";
type LaunchPhase = "idle" | "probing" | "waking" | "launching" | "launched" | "error";

interface LaunchState {
  phase: LaunchPhase;
  message: string;
  hostIp: string | null;
  startedAt: number;
}

const TAB_ORDER: readonly GamingTab[] = ["launch", "ecosystem", "clipboard"];

const STREAM_MODES: ReadonlyArray<{ id: StreamMode; title: string; subtitle: string }> = [
  { id: "Desktop", title: "Desktop", subtitle: "Área de trabalho 16:10" },
  { id: "Steam Big Picture", title: "Steam Big Picture", subtitle: "Controle nativo no Deck" },
  { id: "__OPEN_UI__", title: "Abrir Moonlight", subtitle: "Parear PIN / escolher app" },
];

const IDLE_LAUNCH: LaunchState = { phase: "idle", message: "", hostIp: null, startedAt: 0 };

const SUNSHINE_PORT = 47989;
const WAKE_TIMEOUT_MS = 35_000;
const PROBE_INTERVAL_MS = 1_500;
const HOST_PROBE_REFRESH_MS = 6_000;
const INPUT_LOCK_MS = 10_000;
const EXIT_AFTER_LAUNCH_MS = 2_500;
const TOAST_MS = 3_800;

const PREF_CLOSE_AFTER_LAUNCH = "syncsystems.gaming.closeAfterLaunch";
const PREF_STREAM_MODE = "syncsystems.gaming.streamMode";
const PREF_HOST_ID = "syncsystems.gaming.hostId";

/* ==========================================================================
   Helpers puros
   ========================================================================== */

function readPref(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writePref(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    /* storage indisponível: preferências ficam só em memória */
  }
}

function isStreamMode(value: string | null): value is StreamMode {
  return value === "Desktop" || value === "Steam Big Picture" || value === "__OPEN_UI__";
}

const sleep = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));

function isHostCandidate(p: PeerDevice): boolean {
  return p.os === "windows" || p.sunshine_running || Boolean(p.mac_address);
}

function osLabel(os: OsKind): string {
  switch (os) {
    case "macos":
      return "macOS";
    case "windows":
      return "Windows 11";
    case "steamos":
      return "SteamOS";
    case "android":
      return "Android • LocalSend";
    case "linux":
      return "Linux";
    default:
      return "Sistema Remoto";
  }
}

function osIcon(os: OsKind, size = 20) {
  switch (os) {
    case "macos":
      return <Laptop size={size} />;
    case "steamos":
      return <Gamepad2 size={size} />;
    case "android":
      return <Smartphone size={size} />;
    default:
      return <Monitor size={size} />;
  }
}

function channelLabel(channel: ConnectionChannel): string {
  switch (channel) {
    case "lan_mdns":
      return "LAN Auto-Discovery";
    case "local_send":
      return "LocalSend v2";
    case "tailscale":
      return "Tailscale";
    default:
      return "Host Fixo / WoL";
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function tabLabel(tab: GamingTab, peerCount: number): string {
  switch (tab) {
    case "launch":
      return "Moonlight Launch";
    case "ecosystem":
      return `Ecossistema (${peerCount})`;
    case "clipboard":
      return "Clipboard & Recebidos";
  }
}

function tabIcon(tab: GamingTab) {
  switch (tab) {
    case "launch":
      return <Gamepad2 size={16} />;
    case "ecosystem":
      return <Laptop size={16} />;
    case "clipboard":
      return <ClipboardList size={16} />;
  }
}

const ButtonGlyph: React.FC<{ label: "A" | "B" | "X" | "Y" }> = ({ label }) => (
  <span className={`gm-glyph gm-glyph-${label.toLowerCase()}`} aria-hidden="true">
    {label}
  </span>
);

/* ==========================================================================
   Componente
   ========================================================================== */

export interface GamingWindowProps {
  /** Quando fornecido, mostra o botão para voltar ao HubWindow (Modo Desktop). */
  onExitGamingMode?: () => void;
}

export const GamingWindow: React.FC<GamingWindowProps> = ({ onExitGamingMode }) => {
  const shellRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLElement | null>(null);

  const [tab, setTab] = useState<GamingTab>("launch");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [gamingLaunch, setGamingLaunch] = useState(false);
  const [localDevice, setLocalDevice] = useState<PeerDevice | null>(null);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [activities, setActivities] = useState<TransferActivity[]>([]);
  const [streaming, setStreaming] = useState<StreamingReadiness | null>(null);
  const [autoClipSync, setAutoClipSync] = useState(false);

  const [selectedHostId, setSelectedHostId] = useState<string | null>(() => readPref(PREF_HOST_ID));
  const [streamMode, setStreamMode] = useState<StreamMode>(() => {
    const stored = readPref(PREF_STREAM_MODE);
    return isStreamMode(stored) ? stored : "Steam Big Picture";
  });
  const [closeAfterLaunch, setCloseAfterLaunch] = useState(false);
  const [probe, setProbe] = useState<RemoteHostProbe | null>(null);
  const [probeNonce, setProbeNonce] = useState(0);

  const [launch, setLaunch] = useState<LaunchState>(IDLE_LAUNCH);
  const [lockUntil, setLockUntil] = useState(0);
  const [clock, setClock] = useState(() => Date.now());
  const [confirmExitOpen, setConfirmExitOpen] = useState(false);
  const [powerModalPeer, setPowerModalPeer] = useState<PeerDevice | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [exitScheduled, setExitScheduled] = useState(false);
  const [toast, setToast] = useState<string | null>(null);

  const launchTokenRef = useRef(0);
  const closeAfterLaunchRef = useRef(closeAfterLaunch);
  closeAfterLaunchRef.current = closeAfterLaunch;
  const prefsInitializedRef = useRef(false);
  const toastTimerRef = useRef<number | null>(null);
  const lockTimerRef = useRef<number | null>(null);
  const exitTimerRef = useRef<number | null>(null);

  const inputLocked = lockUntil > 0;
  const launchBusy =
    launch.phase === "probing" || launch.phase === "waking" || launch.phase === "launching";

  /* ----------------------------- utilidades ----------------------------- */

  const notify = useCallback((msg: string) => {
    setToast(msg);
    if (toastTimerRef.current !== null) window.clearTimeout(toastTimerRef.current);
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, TOAST_MS);
  }, []);

  const applyBootstrap = useCallback((data: BootstrapPayload) => {
    setLocalDevice(data.local_device);
    setPeers(data.peers);
    setActivities(data.activities);
    setStreaming(data.streaming);
    setAutoClipSync(data.settings.auto_clipboard_sync);
    setGamingLaunch(data.gaming_mode);

    if (!prefsInitializedRef.current) {
      prefsInitializedRef.current = true;
      const stored = readPref(PREF_CLOSE_AFTER_LAUNCH);
      // Ligado por padrão quando o processo foi aberto no Gaming Mode real (gamescope).
      setCloseAfterLaunch(stored === null ? data.gaming_mode : stored === "1");
    }
  }, []);

  /* ------------------------- carga & eventos ---------------------------- */

  useEffect(() => {
    let alive = true;
    let unlisteners: (() => void)[] = [];

    fetchBootstrap()
      .then((data) => {
        if (alive) applyBootstrap(data);
      })
      .catch((e: unknown) => {
        if (alive) notify(String(e));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });

    checkForUpdates()
      .then((info) => {
        if (alive) setUpdateInfo(info);
      })
      .catch(() => undefined);

    subscribeSyncEvents({
      onPeers: setPeers,
      onActivities: setActivities,
      onToast: notify,
      onSettings: (s) => setAutoClipSync(s.auto_clipboard_sync),
    })
      .then((fns) => {
        if (alive) unlisteners = fns;
        else fns.forEach((fn) => fn());
      })
      .catch(() => undefined);

    return () => {
      alive = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [applyBootstrap, notify]);

  // Limpeza global de timers + cancelamento de qualquer fluxo Smart Wake pendente.
  useEffect(() => {
    return () => {
      launchTokenRef.current += 1;
      for (const ref of [toastTimerRef, lockTimerRef, exitTimerRef]) {
        if (ref.current !== null) window.clearTimeout(ref.current);
        ref.current = null;
      }
    };
  }, []);

  /* --------------------------- host selecionado ------------------------- */

  const hostCandidates = useMemo(() => peers.filter(isHostCandidate), [peers]);
  const selectedHost: PeerDevice | null =
    hostCandidates.find((p) => p.id === selectedHostId) ?? hostCandidates[0] ?? null;
  const hostIp = selectedHost?.ip ?? null;
  const hostProbe = probe && hostIp && probe.ip === hostIp ? probe : null;

  const hostStatus: HostStatus = !selectedHost
    ? "off"
    : (hostProbe ? hostProbe.sunshine_http_open : selectedHost.sunshine_running && selectedHost.online)
    ? "ready"
    : selectedHost.online || hostProbe?.reachable === true
    ? "awake"
    : "off";

  // Sonda periódica leve do Host (pausada durante o fluxo de lançamento e com a janela oculta).
  useEffect(() => {
    if (!hostIp || launchBusy || inputLocked) return;
    let alive = true;
    const run = async () => {
      if (document.hidden) return;
      try {
        const result = await probeStreamingHost(hostIp);
        if (alive) setProbe(result);
      } catch {
        /* host inalcançável: mantém último estado */
      }
    };
    void run();
    const id = window.setInterval(() => void run(), HOST_PROBE_REFRESH_MS);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [hostIp, launchBusy, inputLocked, probeNonce]);

  // Relógio para barra de progresso / contagem da trava anti double-input.
  const needsClock = launch.phase === "waking" || inputLocked;
  useEffect(() => {
    if (!needsClock) return;
    setClock(Date.now());
    const id = window.setInterval(() => setClock(Date.now()), 250);
    return () => window.clearInterval(id);
  }, [needsClock]);

  const selectHost = (peer: PeerDevice) => {
    setSelectedHostId(peer.id);
    writePref(PREF_HOST_ID, peer.id);
    setProbe(null);
  };

  const chooseStreamMode = (mode: StreamMode) => {
    setStreamMode(mode);
    writePref(PREF_STREAM_MODE, mode);
  };

  const toggleCloseAfterLaunch = () => {
    setCloseAfterLaunch((cur) => {
      const next = !cur;
      writePref(PREF_CLOSE_AFTER_LAUNCH, next ? "1" : "0");
      return next;
    });
  };

  /* ------------------------ Smart Wake & Launch ------------------------- */

  const engageInputLock = () => {
    if (lockTimerRef.current !== null) window.clearTimeout(lockTimerRef.current);
    setLockUntil(Date.now() + INPUT_LOCK_MS);
    lockTimerRef.current = window.setTimeout(() => {
      lockTimerRef.current = null;
      setLockUntil(0);
      setLaunch((cur) => (cur.phase === "launched" ? IDLE_LAUNCH : cur));
    }, INPUT_LOCK_MS);
  };

  const failLaunch = (token: number, hostIpForBar: string, message: string) => {
    if (token !== launchTokenRef.current) return;
    setLaunch({ phase: "error", message, hostIp: hostIpForBar, startedAt: Date.now() });
    notify(message);
  };

  const launchMoonlight = async (host: PeerDevice, mode: StreamMode, token: number) => {
    const modeTitle = STREAM_MODES.find((m) => m.id === mode)?.title ?? mode;
    setLaunch({
      phase: "launching",
      message:
        mode === "__OPEN_UI__"
          ? "Abrindo Moonlight para pareamento..."
          : `Sunshine pronto! Abrindo Moonlight • ${modeTitle}...`,
      hostIp: host.ip,
      startedAt: Date.now(),
    });
    try {
      const msg = await startGameStream(host.ip, null, mode);
      if (token !== launchTokenRef.current) return;
      // Pausa a leitura do Gamepad por 10s: o Moonlight assume o controle dentro do gamescope.
      engageInputLock();
      setLaunch({ phase: "launched", message: msg, hostIp: host.ip, startedAt: Date.now() });
      notify(msg);
      if (closeAfterLaunchRef.current) {
        if (exitTimerRef.current !== null) window.clearTimeout(exitTimerRef.current);
        setExitScheduled(true);
        exitTimerRef.current = window.setTimeout(() => {
          exitTimerRef.current = null;
          void exitApp();
        }, EXIT_AFTER_LAUNCH_MS);
      }
    } catch (e) {
      failLaunch(token, host.ip, String(e));
    }
  };

  const handleSmartLaunch = async () => {
    if (!selectedHost || launchBusy || inputLocked) return;
    const host = selectedHost;
    const mode = streamMode;
    const token = ++launchTokenRef.current;

    if (mode === "__OPEN_UI__") {
      await launchMoonlight(host, mode, token);
      return;
    }

    setLaunch({
      phase: "probing",
      message: `Verificando Sunshine em ${host.name}...`,
      hostIp: host.ip,
      startedAt: Date.now(),
    });

    let first: RemoteHostProbe;
    try {
      first = await probeStreamingHost(host.ip);
    } catch (e) {
      failLaunch(token, host.ip, String(e));
      return;
    }
    if (token !== launchTokenRef.current) return;
    setProbe(first);

    if (first.sunshine_http_open || first.sunshine_webui_open) {
      await launchMoonlight(host, mode, token);
      return;
    }

    if (!host.mac_address && !first.reachable) {
      failLaunch(
        token,
        host.ip,
        `${host.name} não respondeu e não tem MAC cadastrado para Wake-on-LAN (configure no Modo Desktop).`
      );
      return;
    }

    if (host.mac_address) {
      try {
        notify(await wakePeer(host.mac_address, host.ip));
      } catch (e) {
        failLaunch(token, host.ip, String(e));
        return;
      }
      if (token !== launchTokenRef.current) return;
    }

    const startedAt = Date.now();
    setClock(startedAt);
    setLaunch({
      phase: "waking",
      message: host.mac_address
        ? "Acordando Host... Aguardando Sunshine ficar pronto"
        : "Host ligado • Aguardando Sunshine ficar pronto",
      hostIp: host.ip,
      startedAt,
    });

    while (Date.now() - startedAt < WAKE_TIMEOUT_MS) {
      await sleep(PROBE_INTERVAL_MS);
      if (token !== launchTokenRef.current) return;
      let result: RemoteHostProbe | null = null;
      try {
        result = await probeStreamingHost(host.ip);
      } catch {
        result = null;
      }
      if (token !== launchTokenRef.current) return;
      if (result) {
        setProbe(result);
        if (result.sunshine_http_open || result.sunshine_webui_open) {
          await launchMoonlight(host, mode, token);
          return;
        }
      }
    }

    failLaunch(
      token,
      host.ip,
      `Sunshine/Apollo não respondeu em ${host.ip}:${SUNSHINE_PORT} após ${WAKE_TIMEOUT_MS / 1000}s.`
    );
  };

  const cancelLaunch = () => {
    launchTokenRef.current += 1;
    const wasActive = launch.phase !== "idle" && launch.phase !== "error";
    if (exitTimerRef.current !== null) {
      window.clearTimeout(exitTimerRef.current);
      exitTimerRef.current = null;
      notify("Encerramento automático cancelado.");
    } else if (wasActive) {
      notify("Smart Wake & Launch cancelado.");
    }
    setExitScheduled(false);
    setLaunch(IDLE_LAUNCH);
  };

  /* ------------------------------ ações --------------------------------- */

  const handleRefresh = async () => {
    if (busy) return;
    setBusy(true);
    notify("Escaneando a rede local...");
    try {
      const data = await refreshEcosystem();
      applyBootstrap(data);
      setProbeNonce((n) => n + 1);
      notify(`Rede sincronizada • ${data.peers.length} sistema(s) encontrados.`);
    } catch (e) {
      notify(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleWake = async (peer: PeerDevice | null) => {
    if (!peer) {
      notify("Nenhum host selecionado para Wake-on-LAN.");
      return;
    }
    if (!peer.mac_address) {
      notify(`${peer.name} não tem MAC cadastrado (configure no Modo Desktop).`);
      return;
    }
    try {
      notify(await wakePeer(peer.mac_address, peer.ip));
    } catch (e) {
      notify(String(e));
    }
  };

  const handlePushClipboard = async (peer: PeerDevice) => {
    try {
      notify(await pushClipboardToPeer(peer.id));
    } catch (e) {
      notify(String(e));
    }
  };

  const handleToggleAutoClip = async () => {
    try {
      const updated = await setAutoClipboardSync(!autoClipSync);
      setAutoClipSync(updated.auto_clipboard_sync);
      notify(
        updated.auto_clipboard_sync
          ? "Auto-Sync de Clipboard ATIVADO entre sistemas online."
          : "Auto-Sync de Clipboard pausado."
      );
    } catch (e) {
      notify(String(e));
    }
  };

  const handleOpenDownloads = async () => {
    try {
      notify(await openDownloadsFolder());
    } catch (e) {
      notify(String(e));
    }
  };

  const handleCopyText = async (text: string) => {
    try {
      if (isTauriRuntime()) await writeText(text);
      else await navigator.clipboard.writeText(text);
      notify("Texto copiado para o clipboard local!");
    } catch (e) {
      notify(String(e));
    }
  };

  const handleInstallMoonlight = async () => {
    try {
      notify(await installStreamingComponent("moonlight"));
    } catch (e) {
      notify(String(e));
    }
  };

  const handleExit = async () => {
    setConfirmExitOpen(false);
    if (!isTauriRuntime()) {
      notify("[Preview] Sair para a Steam só encerra o app dentro do Tauri.");
      return;
    }
    try {
      await exitApp();
    } catch (e) {
      notify(String(e));
    }
  };

  const handlePowerAction = async (peer: PeerDevice, action: PowerAction) => {
    setPowerModalPeer(null);
    try {
      notify(await sendRemotePower(peer.id, action));
      setProbeNonce((n) => n + 1);
    } catch (e) {
      notify(String(e));
    }
  };

  const cycleTab = (delta: number) => {
    setTab((cur) => {
      const idx = TAB_ORDER.indexOf(cur);
      return TAB_ORDER[(idx + delta + TAB_ORDER.length) % TAB_ORDER.length];
    });
  };

  /** Peer em contexto p/ o botão X: o card focado (data-peer-id) ou o Host selecionado. */
  const resolveContextPeer = (): PeerDevice | null => {
    const active = document.activeElement;
    if (active instanceof HTMLElement) {
      const id = active.closest<HTMLElement>("[data-peer-id]")?.dataset.peerId;
      if (id) {
        const found = peers.find((p) => p.id === id);
        if (found) return found;
      }
    }
    return selectedHost;
  };

  /* -------------------------- controle / teclado ------------------------ */

  const handleButton = (button: GamepadButton): boolean => {
    if (confirmExitOpen) {
      if (button === "a" || button === "start") void handleExit();
      else if (button === "b") setConfirmExitOpen(false);
      return true; // modal: nenhum outro botão vaza para a tela de trás
    }
    if (powerModalPeer) {
      if (button === "b") {
        setPowerModalPeer(null);
        return true;
      }
      return isDirection(button) || button === "a" ? false : true;
    }
    switch (button) {
      case "l1":
        cycleTab(-1);
        return true;
      case "r1":
        cycleTab(1);
        return true;
      case "b":
        if (launch.phase !== "idle" || exitScheduled) cancelLaunch();
        else if (tab !== "launch") setTab("launch");
        return true;
      case "x":
        void handleWake(resolveContextPeer());
        return true;
      case "y":
        void handleRefresh();
        return true;
      case "start":
        setConfirmExitOpen(true);
        return true;
      case "select":
        return true;
      default:
        return isDirection(button) || button === "a" ? false : true;
    }
  };

  const gamepad = useGamepadNavigation({
    enabled: !inputLocked,
    rootRef: shellRef,
    onButton: handleButton,
  });

  // Ao trocar de aba (ou terminar a carga), leva o foco para o 1º item útil do painel.
  useEffect(() => {
    if (loading) return;
    const id = window.requestAnimationFrame(() => {
      const panel = panelRef.current;
      if (!panel) return;
      const active = document.activeElement;
      if (active instanceof HTMLElement && panel.contains(active)) return;
      focusFirstGamepadElement(panel);
    });
    return () => window.cancelAnimationFrame(id);
  }, [tab, loading]);

  /* ------------------------------ derivados ----------------------------- */

  const otherSystems = peers.filter((p) => p.id !== selectedHost?.id);
  const receivedActivities = activities.filter((a) => a.direction === "received").slice(0, 30);
  const lockRemainingSec = inputLocked ? Math.max(0, Math.ceil((lockUntil - clock) / 1000)) : 0;
  const wakeElapsedSec =
    launch.phase === "waking"
      ? Math.min(WAKE_TIMEOUT_MS / 1000, Math.max(0, Math.floor((clock - launch.startedAt) / 1000)))
      : 0;

  const statusLabel =
    hostStatus === "ready"
      ? `Pronto para Jogar${hostProbe?.latency_ms != null ? ` • ${hostProbe.latency_ms} ms` : ""}`
      : hostStatus === "awake"
      ? "Host Ligado • Sunshine Parado"
      : `Host Desligado / Standby${selectedHost?.mac_address ? " • WoL Pronto" : ""}`;

  const primaryLabel =
    streamMode === "__OPEN_UI__"
      ? "Abrir Moonlight (Parear PIN)"
      : hostStatus === "ready"
      ? "Jogar Agora"
      : hostStatus === "awake"
      ? "Aguardar Sunshine e Abrir Moonlight"
      : selectedHost?.mac_address
      ? "Acordar Host e Abrir Moonlight"
      : "Tentar Conectar ao Host";

  const progressPercent =
    launch.phase === "waking"
      ? Math.min(100, ((clock - launch.startedAt) / WAKE_TIMEOUT_MS) * 100)
      : launch.phase === "probing"
      ? 8
      : launch.phase === "error"
      ? 100
      : 100;

  const progressText = (() => {
    switch (launch.phase) {
      case "waking":
        return `${launch.message} (${wakeElapsedSec}s/${WAKE_TIMEOUT_MS / 1000}s)`;
      case "launched":
        return exitScheduled
          ? `${launch.message} • Encerrando SyncSystems para liberar o controle...`
          : `${launch.message} • Controle pausado por ${lockRemainingSec}s (anti double-input)`;
      default:
        return launch.message;
    }
  })();

  const guardLabel = inputLocked
    ? `Pausada • ${lockRemainingSec}s`
    : gamepad.paused
    ? "Pausada • 2º plano"
    : "Ativa";

  /* ------------------------------- render -------------------------------- */

  const renderLaunchTab = () => (
    <div className="gm-launch-grid">
      <section className="gm-card gm-hero" aria-label="Host de jogos">
        {selectedHost ? (
          <>
            <div className="gm-hero-head">
              <div className="gm-avatar lg">{osIcon(selectedHost.os, 26)}</div>
              <div className="gm-hero-title">
                <div className="gm-row">
                  <h1>{selectedHost.name}</h1>
                  <span className="gm-chip">Host Principal</span>
                </div>
                <p>
                  {osLabel(selectedHost.os)} • {selectedHost.sunshine_variant ?? "Sunshine / Apollo"}
                </p>
              </div>
              <div className="gm-hero-badges">
                <span className={`gm-state-pill ${hostStatus}`}>
                  <span className="gm-led" aria-hidden="true" />
                  {statusLabel}
                </span>
                <span className="gm-chip">
                  <Radio size={12} />
                  Porta {SUNSHINE_PORT} • {hostProbe?.sunshine_http_open ? "Aberta" : "Aguardando"}
                </span>
              </div>
            </div>

            <div className="gm-info-grid">
              <div className="gm-info">
                <span>Endereço Local</span>
                <code>
                  {selectedHost.ip}:{selectedHost.port}
                </code>
              </div>
              <div className="gm-info">
                <span>Wake-on-LAN MAC</span>
                <code>{selectedHost.mac_address ?? "Não cadastrado"}</code>
              </div>
              <div className="gm-info">
                <span>Descoberta</span>
                <code>{channelLabel(selectedHost.channel)}</code>
              </div>
            </div>

            {hostCandidates.length > 1 && (
              <div className="gm-host-switcher" role="radiogroup" aria-label="Escolher Host">
                {hostCandidates.map((h) => (
                  <button
                    key={h.id}
                    type="button"
                    role="radio"
                    aria-checked={h.id === selectedHost.id}
                    className={`gm-host-chip ${h.id === selectedHost.id ? "active" : ""}`}
                    data-gamepad-focusable="true"
                    data-peer-id={h.id}
                    onClick={() => selectHost(h)}
                  >
                    <span className={`status-dot ${h.online ? "online" : "offline"}`} />
                    {h.name}
                  </button>
                ))}
              </div>
            )}

            <div className="gm-stack">
              <p className="gm-section-label">Destino do Moonlight ao conectar</p>
              <div className="gm-mode-grid" role="radiogroup" aria-label="Perfil de stream">
                {STREAM_MODES.map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    role="radio"
                    aria-checked={streamMode === m.id}
                    className={`gm-mode ${streamMode === m.id ? "active" : ""}`}
                    data-gamepad-focusable="true"
                    onClick={() => chooseStreamMode(m.id)}
                  >
                    <span className="gm-mode-icon">
                      {m.id === "Desktop" ? (
                        <Monitor size={18} />
                      ) : m.id === "Steam Big Picture" ? (
                        <Gamepad2 size={18} />
                      ) : (
                        <Tv size={18} />
                      )}
                    </span>
                    <span className="gm-mode-text">
                      <strong>{m.title}</strong>
                      <small>{m.subtitle}</small>
                    </span>
                    {streamMode === m.id && <CheckCircle2 size={16} className="gm-mode-check" />}
                  </button>
                ))}
              </div>
            </div>

            <button
              type="button"
              role="switch"
              aria-checked={closeAfterLaunch}
              className="gm-toggle-row"
              data-gamepad-focusable="true"
              onClick={toggleCloseAfterLaunch}
            >
              <span className="gm-toggle-text">
                <strong>Encerrar SyncSystems após abrir o Moonlight</strong>
                <small>Entrega 100% da tela e do controle ao Moonlight dentro do gamescope</small>
              </span>
              <span className={`gm-switch ${closeAfterLaunch ? "on" : ""}`}>
                {closeAfterLaunch ? "SIM" : "NÃO"}
              </span>
            </button>

            {streaming && !streaming.client_installed && (
              <div className="gm-install-callout">
                <div>
                  <strong>Moonlight não encontrado neste dispositivo</strong>
                  <small>{streaming.install_hint_client}</small>
                </div>
                <button
                  type="button"
                  className="gm-big-btn amber"
                  data-gamepad-focusable="true"
                  onClick={handleInstallMoonlight}
                >
                  <Download size={18} />
                  <span>Instalar Moonlight (Flathub)</span>
                </button>
              </div>
            )}

            <div className="gm-action-row">
              <button
                type="button"
                className={`gm-big-btn primary ${launchBusy || inputLocked ? "is-busy" : ""}`}
                data-gamepad-focusable="true"
                data-gamepad-autofocus="true"
                aria-busy={launchBusy}
                onClick={() => void handleSmartLaunch()}
              >
                <ButtonGlyph label="A" />
                <span>{launchBusy ? "Conectando..." : primaryLabel}</span>
              </button>
              <button
                type="button"
                className="gm-pill-btn lg"
                data-gamepad-focusable="true"
                disabled={!selectedHost.mac_address}
                onClick={() => void handleWake(selectedHost)}
              >
                <ButtonGlyph label="X" />
                <span>Apenas WoL</span>
              </button>
              {hostStatus !== "off" &&
                selectedHost.os !== "android" &&
                selectedHost.channel !== "local_send" && (
                  <button
                    type="button"
                    className="gm-pill-btn lg"
                    data-gamepad-focusable="true"
                    onClick={() => setPowerModalPeer(selectedHost)}
                  >
                    <Moon size={16} />
                    <span>Energia PC</span>
                  </button>
                )}
              <button
                type="button"
                className="gm-icon-btn"
                data-gamepad-focusable="true"
                aria-label="Sair para a Steam"
                title="Sair para a Steam"
                onClick={() => setConfirmExitOpen(true)}
              >
                <Power size={20} />
              </button>
            </div>
          </>
        ) : (
          <div className="gm-empty">
            <Monitor size={36} />
            <h1>{loading ? "Carregando ecossistema..." : "Nenhum Host de jogos encontrado"}</h1>
            <p>
              Abra o SyncSystems no PC com Sunshine/Apollo na mesma rede, ou cadastre o IP e o MAC
              do Host no Modo Desktop para usar Wake-on-LAN.
            </p>
            <div className="gm-row">
              <button
                type="button"
                className="gm-big-btn primary"
                data-gamepad-focusable="true"
                data-gamepad-autofocus="true"
                onClick={() => void handleRefresh()}
                disabled={busy}
              >
                <ButtonGlyph label="Y" />
                <span>{busy ? "Escaneando..." : "Escanear Rede"}</span>
              </button>
              {onExitGamingMode && !gamingLaunch && (
                <button
                  type="button"
                  className="gm-pill-btn lg"
                  data-gamepad-focusable="true"
                  onClick={onExitGamingMode}
                >
                  <Monitor size={16} />
                  <span>Abrir Modo Desktop</span>
                </button>
              )}
            </div>
          </div>
        )}
      </section>

      <aside className="gm-side">
        <section className="gm-card gm-others">
          <div className="gm-card-head">
            <h2>Outros Sistemas</h2>
            <span className="gm-muted">
              {otherSystems.length + (localDevice ? 1 : 0)} dispositivos
            </span>
          </div>
          <div className="gm-peer-list">
            {otherSystems.map((p) => (
              <button
                key={p.id}
                type="button"
                className="gm-peer-row"
                data-gamepad-focusable="true"
                data-peer-id={p.id}
                onClick={() => (isHostCandidate(p) ? selectHost(p) : setTab("ecosystem"))}
              >
                <span className="gm-peer-icon">{osIcon(p.os, 18)}</span>
                <span className="gm-peer-text">
                  <strong>{p.name}</strong>
                  <code>
                    {p.ip}:{p.port}
                    {p.channel === "local_send" ? " • LocalSend" : ""}
                  </code>
                </span>
                <span className={`gm-chip ${p.online ? "emerald" : ""}`}>
                  <span className={`status-dot ${p.online ? "online" : "offline"}`} />
                  {p.online ? "Ativo" : "Standby"}
                </span>
              </button>
            ))}
            {localDevice && (
              <div className="gm-peer-row is-local">
                <span className="gm-peer-icon">{osIcon(localDevice.os, 18)}</span>
                <span className="gm-peer-text">
                  <strong>{localDevice.name} (Este dispositivo)</strong>
                  <code>
                    {localDevice.ip}:{localDevice.port} • {osLabel(localDevice.os)}
                  </code>
                </span>
                <span className="gm-chip">{gamingLaunch ? "Gamescope" : "Local"}</span>
              </div>
            )}
          </div>
        </section>

        <section className="gm-card gm-guard" aria-label="Proteção contra double-input">
          <span className="gm-avatar">
            <ShieldCheck size={18} />
          </span>
          <span className="gm-guard-text">
            <strong>Proteção Double-Input</strong>
            <small>Pausa a leitura do Gamepad ao abrir o Moonlight</small>
          </span>
          <span className={`gm-chip ${guardLabel === "Ativa" ? "emerald" : "amber"}`}>{guardLabel}</span>
        </section>
      </aside>
    </div>
  );

  const renderEcosystemTab = () => (
    <section className="gm-eco-grid" aria-label="Dispositivos do ecossistema">
      {peers.length === 0 && (
        <div className="gm-card gm-empty span-all">
          <Wifi size={34} />
          <h1>{loading ? "Carregando..." : "Procurando dispositivos na rede..."}</h1>
          <p>Abra o SyncSystems nos outros sistemas (ou o LocalSend no Android) na mesma Wi-Fi.</p>
          <button
            type="button"
            className="gm-big-btn primary"
            data-gamepad-focusable="true"
            onClick={() => void handleRefresh()}
            disabled={busy}
          >
            <ButtonGlyph label="Y" />
            <span>{busy ? "Escaneando..." : "Escanear Rede Agora"}</span>
          </button>
        </div>
      )}
      {peers.map((peer) => (
        <article key={peer.id} className="gm-card gm-device" data-peer-id={peer.id}>
          <div className="gm-device-head">
            <span className="gm-avatar">{osIcon(peer.os, 20)}</span>
            <span className="gm-device-title">
              <strong>{peer.name}</strong>
              <code>
                {peer.ip}:{peer.port}
              </code>
            </span>
            <span className={`gm-chip ${peer.online ? "emerald" : ""}`}>
              <span className={`status-dot ${peer.online ? "online" : "offline"}`} />
              {peer.online ? "Online" : "Standby"}
            </span>
          </div>
          <div className="gm-meta">
            <span className="gm-chip">{osLabel(peer.os)}</span>
            <span className="gm-chip">{channelLabel(peer.channel)}</span>
            {peer.latency_ms !== null && <span className="gm-chip">Ping {peer.latency_ms} ms</span>}
            {peer.battery_percent !== null && (
              <span className="gm-chip">
                {peer.charging ? <BatteryCharging size={12} /> : <Battery size={12} />}
                {peer.battery_percent}%
              </span>
            )}
            {peer.sunshine_running && <span className="gm-chip emerald">Sunshine Ativo</span>}
          </div>
          <div className="gm-device-actions">
            <button
              type="button"
              className="gm-pill-btn"
              data-gamepad-focusable="true"
              onClick={() => void handlePushClipboard(peer)}
            >
              <Send size={15} />
              <span>Enviar Clipboard</span>
            </button>
            {peer.mac_address && (
              <button
                type="button"
                className="gm-pill-btn"
                data-gamepad-focusable="true"
                onClick={() => void handleWake(peer)}
              >
                <Zap size={15} />
                <span>Acordar (WoL)</span>
              </button>
            )}
            {peer.online && peer.os !== "android" && peer.channel !== "local_send" && (
              <button
                type="button"
                className="gm-pill-btn"
                data-gamepad-focusable="true"
                onClick={() => setPowerModalPeer(peer)}
              >
                <Moon size={15} />
                <span>Energia</span>
              </button>
            )}
            {isHostCandidate(peer) && peer.id !== selectedHost?.id && (
              <button
                type="button"
                className="gm-pill-btn"
                data-gamepad-focusable="true"
                onClick={() => {
                  selectHost(peer);
                  setTab("launch");
                }}
              >
                <Gamepad2 size={15} />
                <span>Usar como Host</span>
              </button>
            )}
          </div>
        </article>
      ))}
    </section>
  );

  const renderClipboardTab = () => (
    <div className="gm-clip-grid">
      <section className="gm-card gm-stack">
        <div className="gm-card-head">
          <h2>Clipboard</h2>
          <Repeat size={18} />
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={autoClipSync}
          className="gm-toggle-row big"
          data-gamepad-focusable="true"
          data-gamepad-autofocus="true"
          onClick={() => void handleToggleAutoClip()}
        >
          <span className="gm-toggle-text">
            <strong>Auto-Sync Clipboard</strong>
            <small>Sincroniza automaticamente textos copiados entre sistemas online</small>
          </span>
          <span className={`gm-switch ${autoClipSync ? "on" : ""}`}>{autoClipSync ? "ON" : "OFF"}</span>
        </button>
        <button
          type="button"
          className="gm-big-btn"
          data-gamepad-focusable="true"
          onClick={() => void handleOpenDownloads()}
        >
          <FolderOpen size={18} />
          <span>Abrir Pasta Downloads</span>
        </button>
        {updateInfo?.update_available && (
          <div className="gm-update-callout">
            <div>
              <strong>SyncSystems v{updateInfo.latest_version} disponível</strong>
              <small className="gm-muted">
                Versão atual: v{updateInfo.current_version} • Baixe no GitHub Releases
              </small>
            </div>
            <button
              type="button"
              className="gm-pill-btn"
              data-gamepad-focusable="true"
              onClick={() => {
                void openReleaseUrl(updateInfo.download_url ?? updateInfo.release_url).catch((e) =>
                  notify(String(e))
                );
              }}
            >
              <ArrowUpCircle size={15} />
              <span>Abrir Release</span>
            </button>
          </div>
        )}
        <p className="gm-muted">
          Arquivos recebidos ficam em <code>Downloads/SyncSystems</code>. Aperte <ButtonGlyph label="A" /> em
          um texto recebido para copiá-lo no clipboard deste dispositivo.
        </p>
      </section>

      <section className="gm-card gm-stack gm-received">
        <div className="gm-card-head">
          <h2>Recebidos Recentes</h2>
          <span className="gm-muted">{receivedActivities.length} itens</span>
        </div>
        {receivedActivities.length === 0 ? (
          <p className="gm-muted">Nada recebido nesta sessão ainda.</p>
        ) : (
          <div className="gm-activity-list">
            {receivedActivities.map((act) => {
              const isText = act.kind === "clipboard" && act.preview !== null;
              return (
                <button
                  key={act.id}
                  type="button"
                  className="gm-activity-row"
                  data-gamepad-focusable="true"
                  onClick={() => {
                    if (isText && act.preview !== null) void handleCopyText(act.preview);
                    else void handleOpenDownloads();
                  }}
                >
                  <span className="gm-peer-icon">
                    {act.kind === "power" ? (
                      <Power size={17} />
                    ) : isText ? (
                      <ClipboardCopy size={17} />
                    ) : (
                      <FileText size={17} />
                    )}
                  </span>
                  <span className="gm-peer-text">
                    <strong>{act.title}</strong>
                    <small>
                      {act.preview ?? formatBytes(act.size_bytes)} • {act.peer_name} • {act.timestamp}
                    </small>
                  </span>
                  <span className="gm-activity-hint">
                    <ButtonGlyph label="A" />
                    {act.kind === "power" ? "Energia" : isText ? "Copiar" : "Abrir Pasta"}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );

  return (
    <div
      ref={shellRef}
      className="gm-shell"
      data-os={localDevice?.os ?? "unknown"}
      data-fullscreen={gamingLaunch ? "true" : "false"}
    >
      <header className="gm-header">
        <div className="gm-brand" data-tauri-drag-region>
          <Sparkles size={18} color="#56ccf2" />
          <strong data-tauri-drag-region>SyncSystems</strong>
          <span className="gm-brand-sub" data-tauri-drag-region>
            • Deck Mode
          </span>
        </div>

        <div className="gm-drag-spacer" data-tauri-drag-region />

        <nav className="gm-tabs" aria-label="Seções do Modo Gaming">
          <button
            type="button"
            className="gm-shoulder"
            aria-label="Aba anterior (L1)"
            onClick={() => cycleTab(-1)}
          >
            L1
          </button>
          <div className="gm-tab-track" role="tablist">
            {TAB_ORDER.map((t) => (
              <button
                key={t}
                type="button"
                role="tab"
                aria-selected={tab === t}
                className={`gm-tab ${tab === t ? "active" : ""}`}
                data-gamepad-focusable="true"
                onClick={() => setTab(t)}
              >
                {tabIcon(t)}
                <span>{tabLabel(t, peers.length)}</span>
              </button>
            ))}
          </div>
          <button
            type="button"
            className="gm-shoulder"
            aria-label="Próxima aba (R1)"
            onClick={() => cycleTab(1)}
          >
            R1
          </button>
        </nav>

        <div className="gm-drag-spacer" data-tauri-drag-region />

        <div className="gm-header-actions">
          {localDevice && (
            <div className="gm-status-pill" title={`${localDevice.name} • ${localDevice.ip}`}>
              {localDevice.battery_percent !== null && (
                <>
                  {localDevice.charging ? (
                    <BatteryCharging size={15} color="#34d399" />
                  ) : (
                    <Battery size={15} color="#34d399" />
                  )}
                  <span>{localDevice.battery_percent}%</span>
                  <span className="gm-sep" aria-hidden="true" />
                </>
              )}
              <Wifi size={14} />
              <code className="gm-hide-narrow">{localDevice.ip}</code>
            </div>
          )}
          <button
            type="button"
            className="gm-pill-btn"
            data-gamepad-focusable="true"
            disabled={busy}
            onClick={() => void handleRefresh()}
            title="Escanear rede local (Y)"
          >
            <RefreshCw size={15} className={busy ? "gm-spin" : undefined} />
            <span>{busy ? "Escaneando" : "Atualizar"}</span>
          </button>
          {onExitGamingMode && !gamingLaunch && (
            <button
              type="button"
              className="gm-pill-btn icon"
              data-gamepad-focusable="true"
              onClick={onExitGamingMode}
              title="Voltar ao Modo Desktop"
              aria-label="Voltar ao Modo Desktop"
            >
              <Monitor size={16} />
            </button>
          )}
        </div>
      </header>

      <main ref={panelRef} className="gm-main">
        {tab === "launch" && renderLaunchTab()}
        {tab === "ecosystem" && renderEcosystemTab()}
        {tab === "clipboard" && renderClipboardTab()}
      </main>

      {launch.phase !== "idle" && (
        <section className={`gm-progress ${launch.phase}`} role="status" aria-live="polite">
          <span className="gm-progress-icon">
            <Zap size={20} />
          </span>
          <div className="gm-progress-body">
            <div className="gm-progress-text">
              <strong>{progressText}</strong>
              {launch.hostIp && (
                <code>
                  {launch.hostIp}:{SUNSHINE_PORT}
                </code>
              )}
            </div>
            <div className="gm-progress-track">
              <div className="gm-progress-fill" style={{ width: `${progressPercent}%` }} />
            </div>
          </div>
          <button
            type="button"
            className="gm-pill-btn"
            data-gamepad-focusable="true"
            onClick={cancelLaunch}
          >
            <ButtonGlyph label="B" />
            <span>{launch.phase === "error" || launch.phase === "launched" ? "Fechar" : "Cancelar"}</span>
          </button>
        </section>
      )}

      <footer className="gm-footer">
        <div className="gm-legend">
          <span>
            <ButtonGlyph label="A" /> Confirmar
          </span>
          <span>
            <ButtonGlyph label="B" /> Voltar / Cancelar
          </span>
          <span>
            <ButtonGlyph label="X" /> Wake-on-LAN
          </span>
          <span>
            <ButtonGlyph label="Y" /> Escanear Rede
          </span>
          <span>
            <kbd className="gm-kbd">L1</kbd>
            <kbd className="gm-kbd">R1</kbd> Trocar Aba
          </span>
          <span>
            <kbd className="gm-kbd">Start</kbd> Sair
          </span>
        </div>
        <div className="gm-legend-right">
          <Gamepad2 size={15} />
          <span>
            {gamepad.connected ? "Controle conectado" : "D-Pad • Touch • Teclado"}
            {gamepad.paused ? " • leitura pausada" : ""}
          </span>
        </div>
      </footer>

      {toast && (
        <div className="liquid-toast gm-toast" role="status" aria-live="polite">
          {toast}
        </div>
      )}

      {confirmExitOpen && (
        <div className="gm-overlay" role="alertdialog" aria-modal="true" aria-labelledby="gm-exit-title">
          <div className="gm-card gm-exit-card">
            <Power size={30} />
            <h2 id="gm-exit-title">Sair para a Steam?</h2>
            <p className="gm-muted">
              O SyncSystems será encerrado por completo. Transferências em andamento serão
              interrompidas.
            </p>
            <div className="gm-row">
              <button
                type="button"
                className="gm-big-btn primary"
                data-gamepad-focusable="true"
                autoFocus
                onClick={() => void handleExit()}
              >
                <ButtonGlyph label="A" />
                <span>Sair</span>
              </button>
              <button
                type="button"
                className="gm-pill-btn lg"
                data-gamepad-focusable="true"
                onClick={() => setConfirmExitOpen(false)}
              >
                <ButtonGlyph label="B" />
                <span>Cancelar</span>
              </button>
            </div>
          </div>
        </div>
      )}

      {powerModalPeer && (
        <div
          className="gm-overlay"
          role="alertdialog"
          aria-modal="true"
          aria-labelledby="gm-power-title"
        >
          <div className="gm-card gm-exit-card">
            <Moon size={30} />
            <h2 id="gm-power-title">Energia • {powerModalPeer.name}</h2>
            <p className="gm-muted">
              Escolha como encerrar a sessão em {powerModalPeer.ip}. Em Suspensão, o Wake-on-LAN
              continua pronto para acordar na hora.
            </p>
            <div className="gm-stack" style={{ width: "100%" }}>
              <button
                type="button"
                className="gm-big-btn primary"
                data-gamepad-focusable="true"
                autoFocus
                onClick={() => void handlePowerAction(powerModalPeer, "sleep")}
              >
                <Moon size={18} />
                <span>Suspender {powerModalPeer.name} (Recomendado)</span>
              </button>
              <button
                type="button"
                className="gm-big-btn danger"
                data-gamepad-focusable="true"
                onClick={() => void handlePowerAction(powerModalPeer, "shutdown")}
              >
                <Power size={18} />
                <span>Desligar {powerModalPeer.name}</span>
              </button>
              <button
                type="button"
                className="gm-pill-btn lg"
                data-gamepad-focusable="true"
                onClick={() => setPowerModalPeer(null)}
              >
                <ButtonGlyph label="B" />
                <span>Cancelar</span>
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
