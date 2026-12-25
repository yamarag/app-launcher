import type { LauncherState } from "./backend";

/** 選んだ版（アプリの id ごと） */
export type Picks = Record<string, string>;

/**
 * 状態が変わった後も残す選択。そのアプリの作業が終わるか、入っている版が変わるか、
 * 選んだ版が選べなくなったら忘れる。
 */
export function keptPicks(before: LauncherState | null, after: LauncherState, picks: Picks): Picks {
  const kept: Picks = {};
  for (const app of after.apps) {
    const version = picks[app.id];
    const previous = before?.apps.find(({ id }) => id === app.id);
    if (version === undefined || !previous) continue;
    const ended = previous.job !== null && app.job === null;
    // 入れている間は、入っている版が先に変わる。忘れるのは、作業が終わるとき
    const changed = app.job === null && previous.installed !== app.installed;
    if (ended || changed || !app.versions.includes(version)) continue;
    kept[app.id] = version;
  }
  return kept;
}
