import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Rust の `LauncherState` など（`src-tauri/src/launcher/book.rs`）と同じ形 */
export type Situation =
  | "notInstalled"
  | "updateAvailable"
  | "latest"
  /** 最新より前の版に戻したので、更新を勧めない */
  | "heldBack"
  /** 入っている版の公開が取り下げられた */
  | "newerThanLatest"
  | "unsupported"
  | "unknown";

export type Job = { kind: "downloading"; percent: number | null } | { kind: "placing" };

export type Problem =
  | "checkFailed"
  | "downloadFailed"
  | "badSignature"
  | "closeFailed"
  | "notAllowed"
  | "placeFailed"
  | "openFailed";

export interface AppState {
  id: string;
  name: string;
  installed: string | null;
  latest: string | null;
  /** 選べる版。新しい順 */
  versions: string[];
  /** 前の版の全部か一部を読めなかったので、`versions` に足りない */
  versionsFailed: boolean;
  situation: Situation;
  job: Job | null;
  problem: Problem | null;
  /** 入れるのに失敗した版 */
  tried: string | null;
}

/** ランチャー自身の更新（`src-tauri/src/launcher/own.rs`） */
export interface OwnState {
  /** 入れられる新しい版 */
  newVersion: string | null;
  job: Job | null;
  problem: "checkFailed" | "updateFailed" | null;
}

export interface LauncherState {
  apps: AppState[];
  /** ランチャーの版 */
  version: string;
  own: OwnState;
  /** 全部のアプリの最新の版が最後に分かった時刻（1970年からのミリ秒） */
  checkedAt: number | null;
  checking: boolean;
}

/** Rust のコマンドとイベントの窓口 */
export interface Backend {
  getState(): Promise<LauncherState>;
  /** 始めるだけで返る。結果は `onStateChanged` に届く（下の4つも同じ） */
  checkNow(): Promise<void>;
  /** `installed` は画面に出ていた入っている版。実際と違っていたら、何も入れない */
  installVersion(id: string, version: string, installed: string | null): Promise<void>;
  openApp(id: string): Promise<void>;
  /** ランチャー自身を更新する。うまくいくと、ランチャーが開き直る */
  updateLauncher(): Promise<void>;
  refreshInstalled(): Promise<void>;
  /** 受け取るのをやめる関数を返す */
  onStateChanged(cb: (s: LauncherState) => void): () => void;
}

/** 受け取りの登録。済む前に状態を聞くと、返事の後の変化を取りこぼすことがある */
let registered: Promise<unknown> = Promise.resolve();

export const tauriBackend: Backend = {
  getState: () => registered.then(() => invoke("get_state")),
  checkNow: () => invoke("check_now"),
  installVersion: (id, version, installed) => invoke("install_version", { id, version, installed }),
  openApp: (id) => invoke("open_app", { id }),
  updateLauncher: () => invoke("update_launcher"),
  refreshInstalled: () => invoke("refresh_installed"),
  onStateChanged: (cb) => {
    let active = true;
    const listening = listen<LauncherState>("state-changed", ({ payload }) => {
      if (active) cb(payload);
    });
    // 登録できなくても、今の状態は聞く
    registered = listening.catch(console.error);
    return () => {
      active = false;
      // 登録の失敗は、上で記録した
      void listening.then(
        (unlisten) => unlisten(),
        () => {},
      );
    };
  },
};
