// @vitest-environment node
import { expect, it } from "vitest";
import base from "../src-tauri/tauri.conf.json";
import windows from "../src-tauri/tauri.windows.conf.json";

it("Windows の窓は、初めの高さだけが違う。Mac の高さは、タイトルバー（32px）を含む", () => {
  // Tauri は配列をまとめて置き換えるので、Windows の設定にも窓の全部を書いている
  const [window] = base.app.windows;
  expect(windows).toEqual({
    $schema: base.$schema,
    app: { windows: [{ ...window, height: window.height - 32 }] },
  });
});
