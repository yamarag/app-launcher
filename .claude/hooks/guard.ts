// PreToolUse フック。止める場合は終了コード2と理由（標準エラー）を返す。
import { readFileSync } from "node:fs";
import { basename } from "node:path";

const PROTECTED_FILES = [
  /^\.env\.local$/,
  /^\.env\..+\.local$/,
  /^\.dev\.vars$/,
  /^bun\.lock$/,
  /^mise\.lock$/,
];
const FILE_TOOLS = new Set(["Edit", "Write", "MultiEdit"]);

// 引用符の中とヒアドキュメントの本文に書いただけの文字列は、実行されないので無視する。
function stripQuotedText(command: string): string {
  return command
    .replace(/(?<!<)(<<-?\s*(['"]?)(\w+)\2[^\n]*)\n[\s\S]*?\n\t*\3(?=\n|$)/g, "$1")
    .replace(/'[^']*'|"(?:\\.|[^"\\])*"/g, (segment) =>
      segment.startsWith('"') && /\$\(|`/.test(segment) ? segment : "",
    );
}

function block(reason: string): never {
  console.error(reason);
  process.exit(2);
}

let input: { tool_name?: unknown; tool_input?: { file_path?: unknown; command?: unknown } } = {};
try {
  input = JSON.parse(readFileSync(0, "utf8"));
} catch {
  process.exit(0);
}

const tool = input?.tool_name;
const args = input?.tool_input;

if (typeof tool === "string" && FILE_TOOLS.has(tool) && typeof args?.file_path === "string") {
  const name = basename(args.file_path);
  if (PROTECTED_FILES.some((pattern) => pattern.test(name))) {
    block(
      `${name} は直接編集しません。接続情報は人が管理します。ロックファイルは Bun と mise のコマンドで更新します。`,
    );
  }
}

if (
  tool === "Bash" &&
  typeof args?.command === "string" &&
  /(^|[^\w-])bun\s+test(?![\w:-])/.test(stripQuotedText(args.command))
) {
  block(
    "`bun test` は Bun 内蔵の別のテストランナーが動くので使いません。`bun run test` を使ってください。",
  );
}

process.exit(0);
