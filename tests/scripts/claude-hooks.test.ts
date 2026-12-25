// @vitest-environment node
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { expect, test } from "vitest";

const hooks = resolve(import.meta.dirname, "../../.claude/hooks");

function runHook(name: string, input: unknown) {
  return spawnSync("bun", [resolve(hooks, `${name}.ts`)], {
    input: typeof input === "string" ? input : JSON.stringify(input),
    encoding: "utf8",
  });
}

const edit = (file_path: string, tool_name = "Edit") => ({ tool_name, tool_input: { file_path } });
const bash = (command: string) => ({ tool_name: "Bash", tool_input: { command } });

test.each([".env.local", "relay/.dev.vars", "bun.lock", "mise.lock", ".env.production.local"])(
  "%s の編集は止める（終了コード2）",
  (path) => {
    const r = runHook("guard", edit(path));
    expect(r.status).toBe(2);
    expect(r.stderr).not.toBe("");
  },
);

test.each(["Write", "MultiEdit"])("%s でも止める", (tool) => {
  expect(runHook("guard", edit("/abs/path/.env.local", tool)).status).toBe(2);
});

test("src/App.tsx の編集は通す（終了コード0）", () => {
  expect(runHook("guard", edit("src/App.tsx")).status).toBe(0);
});

test(".env.example の編集は通す", () => {
  expect(runHook("guard", edit(".env.example")).status).toBe(0);
});

test.each(["bun test", "bun test foo", "cd x && bun test"])("`%s` は止める", (command) => {
  expect(runHook("guard", bash(command)).status).toBe(2);
});

test.each(["bun run test", "bun run test --run", "bun run test:integration"])(
  "`%s` は通す",
  (command) => {
    expect(runHook("guard", bash(command)).status).toBe(0);
  },
);

test("`bun test` は止め、`bun run test` は通す", () => {
  expect(runHook("guard", bash("bun test")).status).toBe(2);
  expect(runHook("guard", bash("bun run test")).status).toBe(0);
});

const phrase = "bun test";

test.each([
  `git log --grep='${phrase}'`,
  `echo "${phrase}"`,
  `git commit -m "docs: never use ${phrase}"`,
  `cat > notes.md <<'EOF'\n${phrase} is not used\nEOF`,
])("引用符やヒアドキュメントの中だけなら通す: %j", (command) => {
  expect(runHook("guard", bash(command)).status).toBe(0);
});

test.each([`git commit -m "$(cat <<'EOF'\nfeat: x\n\nnever use ${phrase}\nEOF\n)"`])(
  "コミットメッセージのヒアドキュメントの中だけなら通す: %j",
  (command) => {
    expect(runHook("guard", bash(command)).status).toBe(0);
  },
);

test.each([`out="$(${phrase} 2>&1)"`, `echo "\`${phrase}\`"`])(
  "二重引用符の中でもコマンド置換なら止める: %j",
  (command) => {
    expect(runHook("guard", bash(command)).status).toBe(2);
  },
);

test.each([`echo ok && ${phrase}`, `cat > notes.md <<'EOF'\nhello\nEOF\n${phrase}`])(
  "引用符やヒアドキュメントの外にあれば止める: %j",
  (command) => {
    expect(runHook("guard", bash(command)).status).toBe(2);
  },
);

test.each(["", "not json", "{}"])("壊れた入力（%j）では止めない", (input) => {
  expect(runHook("guard", input).status).toBe(0);
});

test("format.ts は対象外のファイルや壊れた入力でも終了コード0", () => {
  expect(runHook("format", edit("image.png")).status).toBe(0);
  expect(runHook("format", "garbage").status).toBe(0);
  expect(runHook("format", edit("/nonexistent/file.ts")).status).toBe(0);
});
