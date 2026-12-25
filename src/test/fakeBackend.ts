import type { Backend, LauncherState } from "@/lib/backend";
import { launcherState } from "@/preview/sample";

export { appState, launcherState, ownState } from "@/preview/sample";

/** Rust につながらない `Backend`。状態の変化は `send` で起こす */
export function fakeBackend(state: LauncherState = launcherState()) {
  const listeners = new Set<(state: LauncherState) => void>();
  const backend = {
    getState: vi.fn<Backend["getState"]>(async () => state),
    checkNow: vi.fn<Backend["checkNow"]>(async () => {}),
    installVersion: vi.fn<Backend["installVersion"]>(async () => {}),
    openApp: vi.fn<Backend["openApp"]>(async () => {}),
    updateLauncher: vi.fn<Backend["updateLauncher"]>(async () => {}),
    refreshInstalled: vi.fn<Backend["refreshInstalled"]>(async () => {}),
    onStateChanged: vi.fn<Backend["onStateChanged"]>((listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    }),
  } satisfies Backend;
  const send = (next: LauncherState) => listeners.forEach((listener) => listener(next));
  return { backend, send, listeners };
}
