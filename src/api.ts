import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  BootstrapPayload,
  PeerDevice,
  PinnedPeerConfig,
  RemoteHostProbe,
  TransferActivity,
  TransferProgressPayload,
} from "./types";

export const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const MOCK_BOOTSTRAP: BootstrapPayload = {
  local_device: {
    id: "local-preview",
    name: "MacBook Air",
    ip: "macbook.local",
    port: 53319,
    os: "macos",
    channel: "lan_mdns",
    online: true,
    latency_ms: 0,
    battery_percent: 92,
    charging: true,
    mac_address: null,
    sunshine_running: false,
    sunshine_variant: null,
    moonlight_installed: false,
    last_seen_epoch: Date.now() / 1000,
  },
  peers: [
    {
      id: "preset-windows-host",
      name: "Desktop Gaming Host",
      ip: "gaming-pc.local",
      port: 53319,
      os: "windows",
      channel: "pinned_host",
      online: true,
      latency_ms: 3,
      battery_percent: null,
      charging: null,
      mac_address: "00:53:00:12:34:56",
      sunshine_running: false,
      sunshine_variant: null,
      moonlight_installed: false,
      last_seen_epoch: Date.now() / 1000,
    },
    {
      id: "preset-steamdeck-oled",
      name: "Steam Deck OLED",
      ip: "steamdeck.local",
      port: 53319,
      os: "steamos",
      channel: "lan_mdns",
      online: false,
      latency_ms: null,
      battery_percent: 78,
      charging: false,
      mac_address: null,
      sunshine_running: false,
      sunshine_variant: null,
      moonlight_installed: true,
      last_seen_epoch: 0,
    },
    {
      id: "preset-android",
      name: "Android (LocalSend)",
      ip: "android.local",
      port: 53317,
      os: "android",
      channel: "local_send",
      online: true,
      latency_ms: 8,
      battery_percent: 84,
      charging: false,
      mac_address: null,
      sunshine_running: false,
      sunshine_variant: null,
      moonlight_installed: true,
      last_seen_epoch: Date.now() / 1000,
    },
  ],
  activities: [],
  streaming: {
    local_os: "macos",
    host_installed: false,
    host_variant: null,
    host_running: false,
    web_ui_port: 47990,
    client_installed: false,
    client_binary_path: null,
    install_hint_host: "winget install -e --id LizardByte.Sunshine",
    install_hint_client: "brew install --cask moonlight",
  },
  android_tools: {
    kdeconnect_installed: false,
    adb_installed: false,
    scrcpy_installed: false,
    openmtp_installed: false,
  },
};

export async function fetchBootstrap(): Promise<BootstrapPayload> {
  if (!isTauriRuntime()) return MOCK_BOOTSTRAP;
  return invoke<BootstrapPayload>("get_bootstrap_state");
}

export async function refreshEcosystem(): Promise<BootstrapPayload> {
  if (!isTauriRuntime()) return MOCK_BOOTSTRAP;
  return invoke<BootstrapPayload>("refresh_ecosystem");
}

export async function wakePeer(mac: string, ip?: string): Promise<string> {
  if (!isTauriRuntime()) return `⚡ [Preview] Magic Packet enviado para ${mac}`;
  return invoke<string>("wake_peer", { mac, ip: ip ?? null });
}

export async function probeStreamingHost(ip: string): Promise<RemoteHostProbe> {
  if (!isTauriRuntime()) {
    return {
      ip,
      reachable: true,
      sunshine_http_open: false,
      sunshine_https_open: false,
      sunshine_webui_open: false,
      latency_ms: 4,
    };
  }
  return invoke<RemoteHostProbe>("probe_streaming_host", { ip });
}

export async function startGameStream(
  ip: string,
  mac?: string | null,
  appName?: string
): Promise<string> {
  if (!isTauriRuntime()) return `🎮 [Preview] Stream iniciado em ${ip}`;
  return invoke<string>("start_game_stream", {
    ip,
    mac: mac ?? null,
    appName: appName ?? "Desktop",
  });
}

export async function installStreamingComponent(component: "sunshine" | "moonlight"): Promise<string> {
  if (!isTauriRuntime()) return `[Preview] Instalador de ${component} acionado.`;
  return invoke<string>("install_streaming_component", { component });
}

export async function pushClipboardToPeer(peerId: string, text?: string): Promise<string> {
  if (!isTauriRuntime()) return `📋 [Preview] Clipboard enviado!`;
  return invoke<string>("push_clipboard_to_peer", {
    peerId,
    text: text ?? null,
  });
}

export async function pickAndSendFiles(peerId: string): Promise<string | null> {
  if (!isTauriRuntime()) return `📤 [Preview] Arquivo enviado!`;
  const selected = await open({
    multiple: true,
    title: "Selecionar arquivos para enviar via SyncSystems",
  });
  if (!selected) return null;
  const paths = Array.isArray(selected) ? selected : [selected];
  if (paths.length === 0) return null;
  return invoke<string>("send_files_to_peer", { peerId, paths });
}

export async function sendDroppedFiles(peerId: string, paths: string[]): Promise<string> {
  if (!isTauriRuntime()) return `📤 [Preview] ${paths.length} arquivo(s) enviado(s)!`;
  return invoke<string>("send_files_to_peer", { peerId, paths });
}

export async function savePinnedPeer(peer: PinnedPeerConfig): Promise<PeerDevice[]> {
  if (!isTauriRuntime()) return MOCK_BOOTSTRAP.peers;
  return invoke<PeerDevice[]>("save_pinned_peer", { peer });
}

export async function runAndroidTool(action: string, ip?: string): Promise<string> {
  if (!isTauriRuntime()) return `[Preview] Ação Android '${action}' acionada.`;
  return invoke<string>("run_android_tool", { action, ip: ip ?? null });
}

export async function toggleHubWindow(forceOpen?: boolean): Promise<void> {
  if (!isTauriRuntime()) {
    const url = new URL(window.location.href);
    url.searchParams.set("window", "hub");
    window.location.href = url.toString();
    return;
  }
  return invoke<void>("toggle_hub_window", { forceOpen: forceOpen ?? null });
}

export async function subscribeSyncEvents(handlers: {
  onPeers?: (peers: PeerDevice[]) => void;
  onActivities?: (items: TransferActivity[]) => void;
  onProgress?: (prog: TransferProgressPayload) => void;
  onToast?: (msg: string) => void;
}): Promise<UnlistenFn[]> {
  if (!isTauriRuntime()) return [];
  const unlistens: UnlistenFn[] = [];

  if (handlers.onPeers) {
    unlistens.push(
      await listen<PeerDevice[]>("sync://peers-updated", (ev) => handlers.onPeers!(ev.payload))
    );
  }
  if (handlers.onActivities) {
    unlistens.push(
      await listen<TransferActivity[]>("sync://activities-updated", (ev) =>
        handlers.onActivities!(ev.payload)
      )
    );
  }
  if (handlers.onProgress) {
    unlistens.push(
      await listen<TransferProgressPayload>("sync://transfer-progress", (ev) =>
        handlers.onProgress!(ev.payload)
      )
    );
  }
  if (handlers.onToast) {
    unlistens.push(await listen<string>("sync://toast", (ev) => handlers.onToast!(ev.payload)));
  }

  return unlistens;
}
