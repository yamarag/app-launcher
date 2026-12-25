import { previewState } from "./previewBackend";

it("状態の名前と行の数を、住所から決める", () => {
  const state = previewState("?preview=latest&rows=3", 0);
  expect(state.apps.map((app) => app.situation)).toEqual(["latest", "latest", "updateAvailable"]);
  expect(new Set(state.apps.map((app) => app.id)).size).toBe(3);
  expect(previewState("?preview=latest", 0).apps).toHaveLength(1);
});

it("ランチャー自身の更新と、前の日に確かめた時刻も、住所から決める", () => {
  const now = new Date(2026, 11, 25, 9, 0).getTime();
  expect(previewState("", now).own.newVersion).toBeNull();
  const state = previewState("?preview=latest&own=failed&checked=old", now);
  expect(state.own).toEqual({ newVersion: "0.2.0", job: null, problem: "updateFailed" });
  expect(new Date(state.checkedAt!).getDate()).toBe(24);
});
