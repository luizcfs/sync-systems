import React, { useEffect, useRef, useState } from "react";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import {
  ClipboardCopy,
  Gamepad2,
  Laptop,
  LayoutGrid,
  Monitor,
  Send,
  Smartphone,
  Zap,
} from "lucide-react";
import {
  fetchBootstrap,
  isTauriRuntime,
  pickAndSendFiles,
  pushClipboardToPeer,
  sendDroppedFiles,
  startGameStream,
  subscribeSyncEvents,
  toggleHubWindow,
  wakePeer,
} from "../api";
import type { OsKind, PeerDevice, TransferProgressPayload } from "../types";

function renderOsIcon(os: OsKind) {
  switch (os) {
    case "macos":
      return <Laptop size={16} />;
    case "windows":
      return <Monitor size={16} />;
    case "steamos":
      return <Gamepad2 size={16} />;
    case "android":
      return <Smartphone size={16} />;
    default:
      return <Monitor size={16} />;
  }
}

export const DropletWindow: React.FC = () => {
  const [expanded, setExpanded] = useState(false);
  const [draggingFiles, setDraggingFiles] = useState(false);
  const [peers, setPeers] = useState<PeerDevice[]>([]);
  const [selectedPeerId, setSelectedPeerId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TransferProgressPayload | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const activePeerRef = useRef<string | null>(null);

  useEffect(() => {
    activePeerRef.current = selectedPeerId;
  }, [selectedPeerId]);

  const flashMessage = (msg: string) => {
    setStatusMsg(msg);
    window.setTimeout(() => {
      setStatusMsg((cur) => (cur === msg ? null : cur));
    }, 3400);
  };

  useEffect(() => {
    fetchBootstrap()
      .then((data) => {
        setPeers(data.peers);
        if (data.peers.length > 0) {
          setSelectedPeerId(data.peers[0].id);
        }
      })
      .catch(() => {});

    let cleanupFns: (() => void)[] = [];
    subscribeSyncEvents({
      onPeers: (updated) => {
        setPeers(updated);
        setSelectedPeerId((prev) => prev ?? (updated[0]?.id || null));
      },
      onProgress: (prog) => {
        setProgress(prog);
        if (prog.percent >= 100) {
          window.setTimeout(() => setProgress(null), 1800);
        }
      },
      onToast: (msg) => flashMessage(msg),
    }).then((fns) => {
      cleanupFns = fns;
    });

    // Drag & drop nativo de arquivos do SO direto na Gota!
    let unlistenDrop: (() => void) | null = null;
    if (isTauriRuntime()) {
      getCurrentWindow()
        .onDragDropEvent(async (event) => {
          if (event.payload.type === "enter" || event.payload.type === "over") {
            setDraggingFiles(true);
            setExpanded(true);
          } else if (event.payload.type === "leave") {
            setDraggingFiles(false);
          } else if (event.payload.type === "drop") {
            setDraggingFiles(false);
            const targetId = activePeerRef.current;
            if (targetId && event.payload.paths.length > 0) {
              try {
                const res = await sendDroppedFiles(targetId, event.payload.paths);
                flashMessage(res);
              } catch (err) {
                flashMessage(String(err));
              }
            }
          }
        })
        .then((fn) => {
          unlistenDrop = fn;
        });
    }

    return () => {
      cleanupFns.forEach((fn) => fn());
      if (unlistenDrop) unlistenDrop();
    };
  }, []);

  // Ajusta a altura lógica da janela transparente com folga suficiente p/ sombra suave sem cortes!
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    const targetHeight = expanded ? 186 : 64;
    win.setSize(new LogicalSize(460, targetHeight)).catch(() => {});
  }, [expanded]);

  const onlineCount = peers.filter((p) => p.online).length;
  const ryzenPeer = peers.find((p) => p.mac_address || p.os === "windows");
  const activePeer = peers.find((p) => p.id === selectedPeerId) ?? peers[0];

  const handleQuickClipboard = async () => {
    if (!activePeer) return;
    try {
      const msg = await pushClipboardToPeer(activePeer.id);
      flashMessage(msg);
    } catch (e) {
      flashMessage(String(e));
    }
  };

  const handleQuickSendFile = async () => {
    if (!activePeer) return;
    try {
      const msg = await pickAndSendFiles(activePeer.id);
      if (msg) flashMessage(msg);
    } catch (e) {
      flashMessage(String(e));
    }
  };

  const handleQuickWakeOrStream = async () => {
    const target = ryzenPeer ?? activePeer;
    if (!target) return;
    try {
      if (!target.online && target.mac_address) {
        const msg = await wakePeer(target.mac_address, target.ip);
        flashMessage(msg);
      } else {
        const msg = await startGameStream(target.ip, target.mac_address, "Desktop");
        flashMessage(msg);
      }
    } catch (e) {
      flashMessage(String(e));
    }
  };

  return (
    <div className="droplet-stage">
      <div
        className={`droplet-pill ${expanded ? "is-expanded" : ""} ${
          draggingFiles ? "is-dragging" : ""
        }`}
        onMouseEnter={() => setExpanded(true)}
        onMouseLeave={() => {
          if (!draggingFiles) setExpanded(false);
        }}
        onFocus={() => setExpanded(true)}
      >
        <div className="droplet-compact-row" data-tauri-drag-region>
          <div className="droplet-brand" data-tauri-drag-region>
            <span className="liquid-orb" />
            <span data-tauri-drag-region>
              {progress
                ? `${progress.percent}% • ${progress.file_name}`
                : statusMsg
                ? statusMsg
                : "SyncSystems"}
            </span>
          </div>

          <button
            type="button"
            className="droplet-pill-badge"
            onClick={() => toggleHubWindow(true)}
            title="Abrir Painel Liquid Glass"
          >
            {draggingFiles ? "Solte p/ enviar" : `${onlineCount}/${peers.length} online`}
          </button>
        </div>

        <div className="droplet-expanded-body">
          <div className="droplet-peers-row">
            {peers.slice(0, 4).map((peer) => {
              const isSelected = peer.id === activePeer?.id;
              return (
                <button
                  key={peer.id}
                  type="button"
                  className={`droplet-peer-node ${isSelected ? "is-drop-target" : ""}`}
                  onMouseEnter={() => setSelectedPeerId(peer.id)}
                  onClick={() => setSelectedPeerId(peer.id)}
                  title={`${peer.name} (${peer.ip}) — selecione ou arraste arquivos aqui`}
                >
                  <div style={{ display: "flex", alignItems: "center", gap: 5 }}>
                    {renderOsIcon(peer.os)}
                    <span className={`status-dot ${peer.online ? "online" : "offline"}`} />
                  </div>
                  <span className="droplet-peer-name">{peer.name.split(" ")[0]}</span>
                </button>
              );
            })}
          </div>

          <div className="droplet-quick-actions">
            <button
              type="button"
              className="droplet-mini-btn"
              onClick={handleQuickSendFile}
              disabled={!activePeer}
              title="Enviar arquivo para o dispositivo selecionado"
            >
              <Send size={12} />
              <span>Arquivo</span>
            </button>

            <button
              type="button"
              className="droplet-mini-btn"
              onClick={handleQuickClipboard}
              disabled={!activePeer}
              title="Enviar seu Ctrl+C / Cmd+C atual"
            >
              <ClipboardCopy size={12} />
              <span>Clipboard</span>
            </button>

            <button
              type="button"
              className="droplet-mini-btn"
              onClick={handleQuickWakeOrStream}
              title="Acordar PC via Wake-on-LAN ou iniciar Moonlight"
            >
              <Zap size={12} />
              <span>{ryzenPeer && !ryzenPeer.online ? "WoL Host" : "Stream"}</span>
            </button>

            <button
              type="button"
              className="droplet-mini-btn"
              onClick={() => toggleHubWindow(true)}
              title="Abrir Hub Completo"
            >
              <LayoutGrid size={12} />
              <span>Hub</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
