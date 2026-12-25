#!/usr/bin/env bash
# gitのフック（.githooks/）を登録する。core.hooksPath はすべてのworktreeで共有され、
# 相対パスなので、それぞれのworktreeの .githooks/ が使われる。
# gitのリポジトリの外（パッケージとして入れたときなど）では何もしない。
set -euo pipefail

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  exit 0
fi

git config core.hooksPath .githooks
