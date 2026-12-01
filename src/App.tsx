import React from "react";
import { DropletWindow } from "./windows/DropletWindow";
import { HubWindow } from "./windows/HubWindow";

export const App: React.FC = () => {
  const params = new URLSearchParams(window.location.search);
  const windowKind = params.get("window") ?? "hub";

  if (windowKind === "droplet") {
    return <DropletWindow />;
  }

  return <HubWindow />;
};
