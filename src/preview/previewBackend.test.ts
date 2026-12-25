import { previewState } from "./previewBackend";

it("状態の名前と行の数を、住所から決める", () => {
  const state = previewState("?preview=latest&rows=3", 0);
  expect(state.apps.map((app) => app.situation)).toEqual(["latest", "latest", "updateAvailable"]);
  expect(new Set(state.apps.map((app) => app.id)).size).toBe(3);
  expect(previewState("?preview=latest", 0).apps).toHaveLength(1);
});
