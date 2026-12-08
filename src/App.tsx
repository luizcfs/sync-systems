import React, { useEffect, useState } from "react";
import { getGamingModeFlag } from "./api";
import { DropletWindow } from "./windows/DropletWindow";
import { GamingWindow } from "./windows/GamingWindow";
import { HubWindow } from "./windows/HubWindow";

type MainView = "hub" | "gaming";

function persistViewInUrl(view: MainView): void {
  try {
    const url = new URL(window.location.href);
    url.searchParams.set("window", view);
    window.history.replaceState(null, "", url.toString());
  } catch {
    /* URL não editável: alternância continua funcionando só em memória */
  }
}

/**
 * Janela principal ("hub" no tauri.conf.json): alterna em tempo de execução entre o
 * HubWindow (Modo Desktop) e o GamingWindow (Console Hub / Steam Deck Gaming Mode).
 */
const MainWindow: React.FC<{ initialView: MainView | null }> = ({ initialView }) => {
  const [view, setView] = useState<MainView | null>(initialView);

  useEffect(() => {
    if (initialView !== null) return;
    let cancelled = false;
    getGamingModeFlag()
      .then((gaming) => {
        if (!cancelled) setView(gaming ? "gaming" : "hub");
      })
      .catch(() => {
        if (!cancelled) setView("hub");
      });
    return () => {
      cancelled = true;
    };
  }, [initialView]);

  const switchTo = (next: MainView) => {
    persistViewInUrl(next);
    setView(next);
  };

  // Consulta ao backend é instantânea; evita "piscar" o Hub antes do GamingWindow no gamescope.
  if (view === null) return null;

  if (view === "gaming") {
    return <GamingWindow onExitGamingMode={() => switchTo("hub")} />;
  }
  return <HubWindow onEnterGamingMode={() => switchTo("gaming")} />;
};

export const App: React.FC = () => {
  const params = new URLSearchParams(window.location.search);
  const windowKind = params.get("window") ?? "hub";

  if (windowKind === "droplet") {
    return <DropletWindow />;
  }

  return <MainWindow initialView={windowKind === "gaming" ? "gaming" : null} />;
};
