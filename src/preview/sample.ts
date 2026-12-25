/** テストと開発用の表示で使う、作り物の状態 */
import type { AppState, LauncherState, OwnState } from "@/lib/backend";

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

/** 新しい版がないランチャー */
export function ownState(changes: Partial<OwnState> = {}): OwnState {
  return { newVersion: null, job: null, problem: null, ...changes };
}

export function launcherState(changes: Partial<LauncherState> = {}): LauncherState {
  return {
    apps: [appState()],
    version: "0.1.0",
    own: ownState(),
    checkedAt: null,
    checking: false,
    ...changes,
  };
}
