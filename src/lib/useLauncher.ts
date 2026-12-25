import { useCallback, useEffect, useState } from "react";
import type { Backend, LauncherState } from "./backend";
import { keptPicks, type Picks } from "./picks";

interface View {
  state: LauncherState | null;
  picks: Picks;
  /** 状態を受け取った時刻。確かめた時刻が今日かどうかを、これで決める */
  receivedAt: number;
}

/** Rust が持つ状態と、画面だけが持つ「選んだ版」 */
export function useLauncher(backend: Backend) {
  const [{ state, picks, receivedAt }, setView] = useState<View>({
    state: null,
    picks: {},
    receivedAt: 0,
  });

  useEffect(() => {
    let active = true;
    let heard = false;
    const receive = (next: LauncherState) => {
      const receivedAt = Date.now();
      setView((view) => ({
        state: next,
        picks: keptPicks(view.state, next, view.picks),
        receivedAt,
      }));
    };
    const stop = backend.onStateChanged((next) => {
      heard = true;
      receive(next);
    });
    backend.getState().then((first) => {
      // 返事より後の状態が、もう届いていることがある
      if (active && !heard) receive(first);
    }, console.error);
    return () => {
      active = false;
      stop();
    };
  }, [backend]);

  // ランチャーを使わずに入れたり消したりしても、戻ってきたら分かるようにする
  useEffect(() => {
    const refresh = () => void backend.refreshInstalled().catch(console.error);
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [backend]);

  const pick = useCallback(
    (id: string, version: string) =>
      setView((view) => ({ ...view, picks: { ...view.picks, [id]: version } })),
    [],
  );

  return { state, picks, receivedAt, pick };
}
