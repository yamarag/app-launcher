import type { AppState, Backend, LauncherState } from "@/lib/backend";

/** 0.1.1 が入っていて、0.2.0 に更新できる display-control */
export function appState(changes: Partial<AppState> = {}): AppState {
  return {
    id: "display-control",
    name: "ディスプレイ切り替え",
    installed: "0.1.1",
    latest: "0.2.0",
    versions: ["0.2.0", "0.1.1", "0.1.0"],
    versionsFailed: false,
    situation: "updateAvailable",
    job: null,
    problem: null,
    tried: null,
    ...changes,
  };
}

export function launcherState(changes: Partial<LauncherState> = {}): LauncherState {
  return {
    apps: [appState()],
    version: "0.1.0",
    checkedAt: null,
    checking: false,
    ...changes,
  };
}

/** Rust につながらない `Backend`。状態の変化は `send` で起こす */
export function fakeBackend(state: LauncherState = launcherState()) {
  const listeners = new Set<(state: LauncherState) => void>();
  const backend = {
    getState: vi.fn<Backend["getState"]>(async () => state),
    checkNow: vi.fn<Backend["checkNow"]>(async () => {}),
    installVersion: vi.fn<Backend["installVersion"]>(async () => {}),
    openApp: vi.fn<Backend["openApp"]>(async () => {}),
    refreshInstalled: vi.fn<Backend["refreshInstalled"]>(async () => {}),
    onStateChanged: vi.fn<Backend["onStateChanged"]>((listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    }),
  } satisfies Backend;
  const send = (next: LauncherState) => listeners.forEach((listener) => listener(next));
  return { backend, send, listeners };
}
