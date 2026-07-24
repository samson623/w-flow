import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import { getCurrentWindow } from "@tauri-apps/api/window";

if (getCurrentWindow().label === "hud") {
  document.documentElement.classList.add("hud-window");
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>
);
