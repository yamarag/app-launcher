/** 画面の文言と、選ぶ欄・ボタンの決め方（設計書の「画面」） */
import type { AppState, Problem } from "./backend";

export type Action = "install" | "update" | "goBack" | "retry";

export const ACTION_LABELS: Record<Action, string> = {
  install: "入れる",
  update: "更新する",
  goBack: "この版に戻す",
  retry: "もう一度",
};
export const OPEN_LABEL = "開く";
/** 前の版に戻す確認 */
export const goBackTitle = (version: string) => `${version} に戻しますか？`;
export const GO_BACK_WARNING = "新しい版で変わった設定やデータを、前の版が読めないことがあります。";
export const CANCEL_LABEL = "やめる";
export const CONFIRM_LABEL = "戻す";
export const VERSIONS_FAILED = "前の版を読めませんでした";

/** `CheckFailed` は、入っている版で文が変わるので、`describe` で作る */
const PROBLEMS: Record<Exclude<Problem, "checkFailed">, string> = {
  downloadFailed: "取得できませんでした",
  badSignature: "署名が合わないので、入れませんでした",
  closeFailed: "閉じられませんでした。アプリを終了してから、もう一度",
  notAllowed:
    "macOS に止められました。システム設定の「プライバシーとセキュリティ」の「アプリの管理」で、AppLauncher を許可してください",
  placeFailed: "入れられませんでした",
  openFailed: "開けませんでした",
};

/** `major.minor.patch` を数で比べる。`a` が新しければ正、同じなら 0 */
export function compareVersions(a: string, b: string): number {
  const numbers = (version: string) => version.split(".").map((part) => parseInt(part, 10));
  const [left, right] = [numbers(a), numbers(b)];
  return left[0] - right[0] || left[1] - right[1] || left[2] - right[2];
}

/** `percent` は、サーバーが大きさを言わなければ `null` */
export function downloadingText(percent: number | null): string {
  return percent === null ? "取得しています…" : `取得しています ${percent}%`;
}

/** 状態の文 */
export function describe(app: AppState, checking: boolean): string {
  const { installed, latest, job, problem, situation } = app;
  if (job?.kind === "placing") return "入れ替えています…";
  if (job) return downloadingText(job.percent);

  const rechecking = situation === "unknown" && checking;
  if (problem && problem !== "checkFailed") return PROBLEMS[problem];
  if (problem === "checkFailed" || situation === "unknown") {
    const text = rechecking ? "最新の版を確かめています…" : "最新の版を確かめられませんでした";
    return installed === null ? text : `${installed} が入っています。${text}`;
  }

  switch (situation) {
    case "notInstalled":
      return `入っていません。最新は ${latest}`;
    case "updateAvailable":
      return `${installed} が入っています。新しい版は ${latest}`;
    case "latest":
      return `${installed} 最新です`;
    case "heldBack":
      return `${installed} にとどめています。新しい版は ${latest}`;
    case "newerThanLatest":
      return `${installed} が入っています。公開されている最新は ${latest}`;
    case "unsupported":
      return "この PC 向けの版はありません";
  }
}

/** 入れるのに失敗して、もう一度選べる版 */
function failedVersion({ tried, versions }: AppState): string | null {
  return tried !== null && versions.includes(tried) ? tried : null;
}

/** 選ぶ欄の初め。`null` なら欄を出さない */
export function initialVersion(app: AppState): string | null {
  if (app.situation === "unsupported") return null;
  const failed = failedVersion(app);
  if (failed !== null) return failed;
  switch (app.situation) {
    case "notInstalled":
    case "updateAvailable":
      return app.latest;
    case "latest":
    case "heldBack":
    case "newerThanLatest":
      return app.installed;
    case "unknown":
      // 最新かどうかは分からなくても、読めた版は入れられる
      return app.installed ?? app.versions[0] ?? null;
  }
}

/** 選ぶ欄に出す版。欄を出さないときは、選んだ版があっても `null` */
export function shownVersion(app: AppState, picked: string | undefined): string | null {
  return app.situation === "unsupported" ? null : (picked ?? initialVersion(app));
}

/** 主なボタン。`null` なら出さない */
export function action(app: AppState, picked: string | null): Action | null {
  if (app.job || picked === null) return null;
  if (picked === failedVersion(app)) return "retry";
  if (app.installed === null) return "install";
  const difference = compareVersions(picked, app.installed);
  if (difference === 0) return null;
  return difference > 0 ? "update" : "goBack";
}

export function versionLabel(app: AppState, version: string): string {
  return version === app.latest ? `${version}（最新）` : version;
}

export function launcherLabel(version: string): string {
  return `AppLauncher ${version}`;
}

/** 時刻は、この PC の時間帯の24時間表記。今日でなければ、日付を付ける */
export function checkedText(checkedAt: number | null, now: number): string | null {
  if (checkedAt === null) return null;
  const date = new Date(checkedAt);
  const time = `${date.getHours()}:${String(date.getMinutes()).padStart(2, "0")}`;
  const today = date.toDateString() === new Date(now).toDateString();
  // 日付も「に確かめました」も付けると、ランチャーの更新の文と並んだときに窓からはみ出す
  return today ? `${time} に確かめました` : `${date.getMonth() + 1}月${date.getDate()}日 ${time}`;
}

export function checkLabel(checking: boolean): string {
  return checking ? "確かめています…" : "今すぐ確かめる";
}
