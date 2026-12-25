import type { AppState } from "@/lib/backend";
import { appState } from "@/test/fakeBackend";
import {
  ACTION_LABELS,
  action,
  checkedText,
  compareVersions,
  describe as statusText,
  initialVersion,
  shownVersion,
  versionLabel,
} from "./describe";

const notInstalled: Partial<AppState> = { installed: null, situation: "notInstalled" };
const latest: Partial<AppState> = { installed: "0.2.0", situation: "latest" };
const heldBack: Partial<AppState> = { situation: "heldBack" };
const newer: Partial<AppState> = {
  installed: "0.2.0",
  latest: "0.1.1",
  versions: ["0.2.0", "0.1.1"],
  situation: "newerThanLatest",
};
const unsupported: Partial<AppState> = {
  installed: null,
  latest: null,
  versions: [],
  situation: "unsupported",
};
const unknown: Partial<AppState> = { latest: null, situation: "unknown" };
const unknownNotInstalled: Partial<AppState> = { ...unknown, installed: null, versions: [] };

const failed = (problem: AppState["problem"], tried: string | null = "0.2.0") => ({
  problem,
  tried,
});

type Row = [
  name: string,
  app: Partial<AppState>,
  text: string,
  first: string | null,
  button: keyof typeof ACTION_LABELS | null,
];

// prettier-ignore
const situations: Row[] = [
  ["入っていない",           notInstalled, "入っていません。最新は 0.2.0",                        "0.2.0", "install"],
  ["新しい版がある",         {},           "0.1.1 が入っています。新しい版は 0.2.0",              "0.2.0", "update"],
  ["最新",                   latest,       "0.2.0 最新です",                                      "0.2.0", null],
  ["前の版にとどめている",   heldBack,     "0.1.1 にとどめています。新しい版は 0.2.0",            "0.1.1", null],
  ["取得中",                 { job: { kind: "downloading", percent: 62 } },   "取得しています 62%", "0.2.0", null],
  ["取得中で割合が不明",     { job: { kind: "downloading", percent: null } },  "取得しています…",    "0.2.0", null],
  ["入れ替え中",             { job: { kind: "placing" } },                    "入れ替えています…",  "0.2.0", null],
  ["この PC 向けの版がない", unsupported,  "この PC 向けの版はありません",                        null,    null],
  ["版がないが、入っている", { ...unsupported, installed: "0.1.1" }, "この PC 向けの版はありません", null,    null],
  ["公開の方が古い",         newer,        "0.2.0 が入っています。公開されている最新は 0.1.1",    "0.2.0", null],
  ["分からない",             unknown,      "0.1.1 が入っています。最新の版を確かめられませんでした", "0.1.1", null],
  ["分からないが、選べる版はある", { ...unknownNotInstalled, versions: ["0.1.1", "0.1.0"] }, "最新の版を確かめられませんでした", "0.1.1", "install"],
  ["分からず、入っていない", unknownNotInstalled, "最新の版を確かめられませんでした",             null,    null],
];

// prettier-ignore
const failures: Row[] = [
  ["確かめられない",     failed("checkFailed", null), "0.1.1 が入っています。最新の版を確かめられませんでした", "0.2.0", "update"],
  ["確かめられず、入っていない", { ...notInstalled, ...failed("checkFailed", null) }, "最新の版を確かめられませんでした", "0.2.0", "install"],
  ["取得できない",       failed("downloadFailed"),    "取得できませんでした",                                 "0.2.0", "retry"],
  ["署名か版が合わない", failed("badSignature"),      "署名が合わないので、入れませんでした",                 "0.2.0", "retry"],
  ["閉じられない",       failed("closeFailed"),       "閉じられませんでした。アプリを終了してから、もう一度", "0.2.0", "retry"],
  ["macOS に止められた", failed("notAllowed"),        "macOS に止められました。システム設定の「プライバシーとセキュリティ」の「アプリの管理」で、AppLauncher を許可してください", "0.2.0", "retry"],
  ["入れ替えられない",   failed("placeFailed"),       "入れられませんでした",                                 "0.2.0", "retry"],
  ["開けない",           failed("openFailed", null),  "開けませんでした",                                     "0.2.0", "update"],
  ["前の版に失敗",       failed("downloadFailed", "0.1.0"), "取得できませんでした",                           "0.1.0", "retry"],
];

describe.each([
  ["状況", situations],
  ["失敗", failures],
])("%s", (_, rows) => {
  it.each(rows)("%s", (_name, changes, text, first, button) => {
    const app = appState(changes);
    expect(statusText(app, false)).toBe(text);
    expect(initialVersion(app)).toBe(first);
    expect(action(app, initialVersion(app))).toBe(button);
  });
});

it("ボタンの文", () => {
  expect(ACTION_LABELS).toEqual({
    install: "入れる",
    update: "更新する",
    goBack: "この版に戻す",
    retry: "もう一度",
  });
});

it("分からないまま確かめている途中は、確かめていると出す", () => {
  const checking = "最新の版を確かめています…";
  expect(statusText(appState(unknown), true)).toBe(`0.1.1 が入っています。${checking}`);
  expect(statusText(appState(unknownNotInstalled), true)).toBe(checking);
  expect(statusText(appState({ ...unknown, problem: "checkFailed" }), true)).toBe(
    `0.1.1 が入っています。${checking}`,
  );
  // 分かっているものは、確かめている途中でも変えない
  expect(statusText(appState(latest), true)).toBe("0.2.0 最新です");
});

it("選んだ版で、ボタンが変わる", () => {
  expect(action(appState(), "0.1.0")).toBe("goBack");
  expect(action(appState(), "0.1.1")).toBeNull();
  expect(action(appState(), "0.2.0")).toBe("update");
  expect(action(appState(notInstalled), "0.1.0")).toBe("install");
  expect(action(appState(), null)).toBeNull();
});

it("版は、文字の順ではなく番号で比べる", () => {
  expect(action(appState({ installed: "0.9.0" }), "0.10.0")).toBe("update");
  expect(compareVersions("0.10.0", "0.9.0")).toBeGreaterThan(0);
  expect(compareVersions("1.0.0", "0.99.99")).toBeGreaterThan(0);
  expect(compareVersions("0.1.2", "0.1.10")).toBeLessThan(0);
  expect(compareVersions("0.1.0", "0.1.0")).toBe(0);
});

it("失敗の後に別の版を選ぶと、その版に合うボタンになる", () => {
  const app = appState(failed("downloadFailed"));
  expect(action(app, "0.1.0")).toBe("goBack");
  expect(action(app, "0.1.1")).toBeNull();
  expect(action(app, "0.2.0")).toBe("retry");
});

it("失敗した版がもう選べないときは、状況の表のとおり", () => {
  const app = appState(failed("downloadFailed", "0.3.0"));
  expect(initialVersion(app)).toBe("0.2.0");
  expect(action(app, "0.2.0")).toBe("update");
});

it("版がなければ、選んだ版が残っていても欄を出さない", () => {
  const app = appState({ situation: "unsupported", tried: "0.2.0" });
  expect(initialVersion(app)).toBeNull();
  expect(shownVersion(app, "0.1.0")).toBeNull();
  expect(shownVersion(appState(), "0.1.0")).toBe("0.1.0");
  expect(shownVersion(appState(), undefined)).toBe("0.2.0");
});

it("最新の版に印を付ける", () => {
  expect(versionLabel(appState(), "0.2.0")).toBe("0.2.0（最新）");
  expect(versionLabel(appState(), "0.1.1")).toBe("0.1.1");
});

it("確かめた時刻は24時間表記で、ほかの日なら日付を付ける", () => {
  const at = (month: number, day: number, hour: number, minute: number) =>
    new Date(2026, month - 1, day, hour, minute).getTime();
  const now = at(12, 25, 18, 0);
  expect(checkedText(at(12, 25, 15, 20), now)).toBe("15:20 に確かめました");
  expect(checkedText(at(12, 25, 0, 5), now)).toBe("0:05 に確かめました");
  expect(checkedText(at(12, 24, 15, 20), now)).toBe("12月24日 15:20 に確かめました");
  expect(checkedText(null, now)).toBeNull();
});
