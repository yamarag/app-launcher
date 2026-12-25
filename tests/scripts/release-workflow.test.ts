// @vitest-environment node
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const read = (name: string) =>
  readFileSync(resolve(import.meta.dirname, "../../.github/workflows", name), "utf8");
const ci = read("ci.yml");
const release = read("release.yml");

describe("下書きを出すか、練習だけにするか", () => {
  const expression = release.match(/^ {6}publish: \$\{\{(.+)\}\}$/m)?.[1];
  const publishes = (event_name: string, ref_type: string) =>
    new Function("github", `return ${expression}`)({ event_name, ref_type });

  it("手で動かせる", () => {
    expect(release).toMatch(/^ {2}workflow_dispatch:$/m);
  });

  it.each([
    ["push", "tag", true],
    ["push", "branch", false],
    ["workflow_dispatch", "branch", false],
    ["workflow_dispatch", "tag", false],
  ])("%s（%s）で下書きを出す：%s", (event, ref, expected) => {
    expect(publishes(event, ref)).toBe(expected);
  });
});

it("shared-workflows の呼び出しは、コメントの行も同じ版", () => {
  const versions = [ci, release].flatMap((text) =>
    [...text.matchAll(/yamarag\/shared-workflows\/\S+@(\S+)/g)].map((match) => match[1]),
  );
  // ci.yml の5つ（2つはコメント）と release.yml
  expect(versions).toHaveLength(6);
  expect(new Set(versions).size).toBe(1);
});
