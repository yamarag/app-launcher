/** いちばん下の行に出す、ランチャー自身の更新の文とボタン（設計書の「画面」） */
import type { OwnState } from "./backend";
import { ACTION_LABELS, downloadingText } from "./describe";

/** `action` は、更新中も残す（押せなくするのは部品の役目）。`null` なら何も出さない */
export function describeOwn({ newVersion, job, problem }: OwnState) {
  const update = ACTION_LABELS.update;
  if (job?.kind === "placing") return { text: "更新しています…", action: update };
  if (job) return { text: downloadingText(job.percent), action: update };
  if (problem === "updateFailed") {
    return { text: "更新できませんでした", action: ACTION_LABELS.retry };
  }
  if (newVersion !== null) return { text: `新しい版 ${newVersion}`, action: update };
  if (problem === "checkFailed") return { text: "確かめられませんでした", action: null };
  return null;
}
