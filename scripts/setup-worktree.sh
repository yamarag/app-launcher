#!/usr/bin/env bash
# 新しいworktreeの準備。メインのworktreeから接続情報（.env.local）をコピーし、ツールと依存を入れる。
# 既存のファイルは上書きしない。ツールが見つからなくても失敗にしない。
set -euo pipefail

here="$(git rev-parse --show-toplevel)"
main="$(git worktree list --porcelain | awk '/^worktree /{sub(/^worktree /, ""); print; exit}')"

copy_if_missing() {
  local rel="$1"
  if [ -e "$here/$rel" ]; then
    echo "$rel は既にあるので、そのままにします。"
  elif [ "$main" = "$here" ]; then
    echo "ここがメインのworktreeです。$rel はコピーしません。"
  elif [ -f "$main/$rel" ]; then
    mkdir -p "$(dirname "$here/$rel")"
    cp "$main/$rel" "$here/$rel"
    echo "$rel をメインのworktreeからコピーしました。"
  else
    echo "メインのworktreeに $rel がありません。README の手順で作ってください。"
  fi
}

copy_if_missing ".env.local"
# 中継役（relay/）を足したら、ここに copy_if_missing "relay/.dev.vars" を足す（README の「雛形から作った後にやること」）

cd "$here"

if command -v mise >/dev/null 2>&1; then
  mise trust
  mise install
  # PATH に bun がなくても動くよう、mise の Bun で実行する
  mise exec -- bun install
else
  echo "mise が見つかりません。mise を入れてから、もう一度実行してください。"
  if command -v bun >/dev/null 2>&1; then
    bun install
  else
    echo "bun が見つかりません。mise install で入れてから、もう一度実行してください。"
  fi
fi
