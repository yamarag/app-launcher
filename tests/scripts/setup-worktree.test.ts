// @vitest-environment node
import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterEach, beforeEach, expect, test } from "vitest";

const script = resolve(import.meta.dirname, "../../scripts/setup-worktree.sh");

let root: string;
let main: string;
let wt: string;
let binDir: string;

function git(cwd: string, ...args: string[]) {
  execFileSync("git", args, { cwd, stdio: "ignore" });
}

function run(extraPathFirst?: string) {
  const path = [extraPathFirst, binDir].filter(Boolean).join(":");
  return spawnSync("/bin/bash", [script], {
    cwd: wt,
    encoding: "utf8",
    env: { PATH: path, HOME: root, GIT_CONFIG_GLOBAL: "/dev/null" },
  });
}

beforeEach(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), "setup-wt-")));
  main = join(root, "main");
  wt = join(root, "wt");
  binDir = join(root, "bin");
  mkdirSync(main);
  git(main, "init", "-q", "-b", "main");
  git(
    main,
    "-c",
    "user.name=t",
    "-c",
    "user.email=t@example.com",
    "commit",
    "-q",
    "--allow-empty",
    "-m",
    "init",
  );
  git(main, "worktree", "add", "-q", wt, "-b", "feature");
  // 必要最小限のコマンドだけを置いた PATH（mise・bun は含めない）
  mkdirSync(binDir);
  for (const cmd of ["git", "bash", "dirname", "mkdir", "cp", "cat", "sed", "head", "awk", "env"]) {
    const found = execFileSync("/usr/bin/which", [cmd], { encoding: "utf8" }).trim();
    execFileSync("ln", ["-s", found, join(binDir, cmd)]);
  }
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

test("メインのworktreeから .env.local をコピーする", () => {
  writeFileSync(join(main, ".env.local"), "A=1\n");
  const r = run();
  expect(r.status).toBe(0);
  expect(readFileSync(join(wt, ".env.local"), "utf8")).toBe("A=1\n");
});

// 中継役（relay/）は雛形に入れない。足したアプリが、コピーする行とこのテストを足す
test("relay/.dev.vars はコピーせず、案内も出さない", () => {
  mkdirSync(join(main, "relay"));
  writeFileSync(join(main, "relay/.dev.vars"), "B=2\n");
  const r = run();
  expect(r.status).toBe(0);
  expect(existsSync(join(wt, "relay/.dev.vars"))).toBe(false);
  expect(r.stdout).not.toContain("relay");
});

test("worktreeに既にある .env.local は上書きしない", () => {
  writeFileSync(join(main, ".env.local"), "A=main\n");
  writeFileSync(join(wt, ".env.local"), "A=wt\n");
  const r = run();
  expect(r.status).toBe(0);
  expect(readFileSync(join(wt, ".env.local"), "utf8")).toBe("A=wt\n");
});

test("メインに .env.local がなければ、何もせず成功し案内を表示する", () => {
  const r = run();
  expect(r.status).toBe(0);
  expect(r.stdout).toContain(".env.local がありません");
  expect(existsSync(join(wt, ".env.local"))).toBe(false);
});

function loggingTool(dir: string, name: string, log: string) {
  mkdirSync(dir, { recursive: true });
  const file = join(dir, name);
  writeFileSync(file, `#!/bin/bash\necho "${name} $*" >> "${log}"\n`);
  chmodSync(file, 0o755);
}

test("miseもbunも入っていない環境でも失敗せず、両方が見つからないと案内する", () => {
  const r = run();
  expect(r.status).toBe(0);
  expect(r.stdout).toContain("mise が見つかりません");
  expect(r.stdout).toContain("bun が見つかりません");
});

test("miseがあれば mise trust と mise install を、その後 bun install を実行する", () => {
  const fake = join(root, "fake");
  const log = join(root, "calls.log");
  for (const name of ["mise", "bun"]) loggingTool(fake, name, log);
  const r = run(fake);
  expect(r.status).toBe(0);
  expect(readFileSync(log, "utf8").trim().split("\n")).toEqual([
    "mise trust",
    "mise install",
    "mise exec -- bun install",
  ]);
});

test("bunがPATHになくても、miseがあれば mise exec で bun install を実行する", () => {
  const fake = join(root, "fake");
  const log = join(root, "calls.log");
  loggingTool(fake, "mise", log);
  const r = run(fake);
  expect(r.status).toBe(0);
  expect(readFileSync(log, "utf8").trim().split("\n").at(-1)).toBe("mise exec -- bun install");
  expect(r.stdout).not.toContain("bun が見つかりません");
});

test("miseがなくbunがあれば bun install を実行する", () => {
  const fake = join(root, "fake");
  const log = join(root, "calls.log");
  loggingTool(fake, "bun", log);
  const r = run(fake);
  expect(r.status).toBe(0);
  expect(readFileSync(log, "utf8").trim().split("\n")).toEqual(["bun install"]);
});
