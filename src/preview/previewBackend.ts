/**
 * 開発用の表示（`?preview=<状態>&rows=<行の数>&own=<ランチャー自身の状態>&checked=old`）で使う、
 * Rust につながらない `Backend`。`checked=old` は、前の日に確かめたことにする。
 * 何も取得せず、何も入れない。本番のビルドには入らない。
 */
import type { AppState, Backend, LauncherState, OwnState } from "@/lib/backend";
import { appState, launcherState, ownState } from "./sample";

const notInstalled: Partial<AppState> = { installed: null, situation: "notInstalled" };
const unsupported: Partial<AppState> = {
  installed: null,
  latest: null,
  versions: [],
  situation: "unsupported",
};
const unknown: Partial<AppState> = { latest: null, situation: "unknown" };
const failed = (problem: AppState["problem"], tried: string | null = "0.2.0") => ({
  problem,
  tried,
});

/** 1行目に出す状態の名前と中身（設計書の「画面」の2つの表） */
export const PREVIEW_STATES: Record<string, Partial<AppState>> = {
  "not-installed": notInstalled,
  "update-available": {},
  latest: { installed: "0.2.0", situation: "latest" },
  "held-back": { situation: "heldBack" },
  downloading: { job: { kind: "downloading", percent: 62 } },
  "downloading-unknown-size": { job: { kind: "downloading", percent: null } },
  placing: { job: { kind: "placing" } },
  unsupported,
  "unsupported-installed": { ...unsupported, installed: "0.1.1" },
  "newer-than-latest": {
    installed: "0.2.0",
    latest: "0.1.1",
    versions: ["0.2.0", "0.1.1"],
    situation: "newerThanLatest",
  },
  checking: unknown,
  "check-failed": failed("checkFailed", null),
  "check-failed-unknown": { ...unknown, ...failed("checkFailed", null) },
  "check-failed-not-installed": {
    ...unknown,
    installed: null,
    versions: [],
    ...failed("checkFailed", null),
  },
  "versions-failed": { versions: ["0.2.0"], versionsFailed: true },
  "download-failed": failed("downloadFailed"),
  "bad-signature": failed("badSignature"),
  "close-failed": failed("closeFailed"),
  "not-allowed": failed("notAllowed"),
  "place-failed": failed("placeFailed"),
  "open-failed": failed("openFailed", null),
  "go-back-failed": failed("downloadFailed", "0.1.0"),
};

/** いちばん下の行に出す、ランチャー自身の状態の名前と中身 */
export const PREVIEW_OWN: Record<string, Partial<OwnState>> = {
  new: { newVersion: "0.2.0" },
  downloading: { newVersion: "0.2.0", job: { kind: "downloading", percent: 62 } },
  placing: { newVersion: "0.2.0", job: { kind: "placing" } },
  failed: { newVersion: "0.2.0", problem: "updateFailed" },
  "check-failed": { problem: "checkFailed" },
};

/** 2行目より後の作り物 */
function otherApp(index: number): AppState {
  const changes = [
    { installed: "0.2.0", situation: "latest" },
    {},
    notInstalled,
  ] satisfies Partial<AppState>[];
  return appState({
    id: `sample-${index}`,
    name: `見本のアプリ ${index + 1}`,
    ...changes[(index - 1) % changes.length],
  });
}

/** 知らない状態の名前は `update-available` に、`own` は新しい版がないことにする */
export function previewState(search: string, now: number): LauncherState {
  const params = new URLSearchParams(search);
  const name = params.get("preview") ?? "";
  const checkedAt = new Date(now);
  if (params.get("checked") === "old") checkedAt.setDate(checkedAt.getDate() - 1);
  const rows = Math.max(1, Number(params.get("rows")) || 1);
  return launcherState({
    apps: [
      appState(PREVIEW_STATES[name]),
      ...Array.from({ length: rows - 1 }, (_, index) => otherApp(index + 1)),
    ],
    own: ownState(PREVIEW_OWN[params.get("own") ?? ""]),
    checkedAt: checkedAt.setHours(15, 20, 0, 0),
    checking: name === "checking",
  });
}

/** ボタンを押すと、取得中や確認中の見た目になったまま止まる。読み込み直すと戻る */
export function previewBackend(search: string): Backend {
  let state = previewState(search, Date.now());
  const listeners = new Set<(state: LauncherState) => void>();
  const change = async (next: Partial<LauncherState>) => {
    state = { ...state, ...next };
    listeners.forEach((listener) => listener(state));
  };
  return {
    getState: async () => state,
    checkNow: () => change({ checking: true }),
    installVersion: (id) =>
      change({
        apps: state.apps.map((app) =>
          app.id === id ? { ...app, problem: null, job: { kind: "downloading", percent: 0 } } : app,
        ),
      }),
    openApp: async () => {},
    updateLauncher: () => change({ own: ownState(PREVIEW_OWN.downloading) }),
    refreshInstalled: async () => {},
    onStateChanged: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
}
