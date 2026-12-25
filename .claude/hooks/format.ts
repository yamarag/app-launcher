// PostToolUse フック。書いたファイルを Prettier で整える。失敗しても作業は止めない。
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { extname } from "node:path";

const TARGETS = new Set([".ts", ".tsx", ".css", ".json", ".md"]);

try {
  const input = JSON.parse(readFileSync(0, "utf8"));
  const file = input?.tool_input?.file_path;
  if (typeof file === "string" && TARGETS.has(extname(file))) {
    spawnSync("bunx", ["prettier", "--write", file], { stdio: "ignore" });
  }
} catch {
  // 整形に失敗しても何もしない
}

process.exit(0);
