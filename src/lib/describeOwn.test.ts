import type { OwnState } from "./backend";
import { describeOwn } from "./describeOwn";

const none: OwnState = { newVersion: null, job: null, problem: null };
const offered: OwnState = { ...none, newVersion: "0.2.0" };

it.each<[string, OwnState, ReturnType<typeof describeOwn>]>([
  ["新しい版がない", none, null],
  ["新しい版がある", offered, { text: "新しい版 0.2.0", action: "更新する" }],
  [
    "取得中",
    { ...offered, job: { kind: "downloading", percent: 62 } },
    { text: "取得しています 62%", action: "更新する" },
  ],
  [
    "取得中で、大きさが分からない",
    { ...offered, job: { kind: "downloading", percent: null } },
    { text: "取得しています…", action: "更新する" },
  ],
  [
    "入れ替え中",
    { ...offered, job: { kind: "placing" } },
    { text: "更新しています…", action: "更新する" },
  ],
  [
    "更新に失敗した",
    { ...offered, problem: "updateFailed" },
    { text: "更新できませんでした", action: "もう一度" },
  ],
  [
    "確かめられなかった",
    { ...none, problem: "checkFailed" },
    { text: "確かめられませんでした", action: null },
  ],
  [
    "確かめられなかったが、前に見つけた版がある",
    { ...offered, problem: "checkFailed" },
    { text: "新しい版 0.2.0", action: "更新する" },
  ],
])("%s", (_, own, expected) => {
  expect(describeOwn(own)).toEqual(expected);
});
