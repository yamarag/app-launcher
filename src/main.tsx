import { isTauri } from "@tauri-apps/api/core";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { tauriBackend, type Backend } from "./lib/backend";
import { fitWindow, windowSizer } from "./lib/fitWindow";
import "./styles.css";

const root = document.getElementById("root")!;

function start(backend: Backend) {
  createRoot(root).render(
    <StrictMode>
      <App backend={backend} />
    </StrictMode>,
  );
  // 幅は中身が決める
  root.style.width = "max-content";
  // ブラウザで開いた開発用の表示には、大きさを変える窓がない
  const resize = isTauri()
    ? windowSizer(
        getCurrentWindow(),
        { height: innerHeight, scale: devicePixelRatio },
        currentMonitor,
      )
    : () => {};
  fitWindow(root, resize);
}

// `?preview=<状態>` は開発中だけ（`src/preview/`）。本番のビルドでは、この分かれ道ごと消える
if (import.meta.env.DEV && new URLSearchParams(window.location.search).has("preview")) {
  void import("./preview/previewBackend").then(({ previewBackend }) =>
    start(previewBackend(window.location.search)),
  );
} else {
  start(tauriBackend);
}
