# app-launcher

アプリの名前は AppLauncher。自作アプリをまとめて入れて、最新に保つランチャー（Mac・Windows）。一覧で「入っているか、今の版、最新の版」を見て、入れる・更新する・開くができる。

各アプリは、ランチャーがなくても入れられて、自分で更新もできる。ランチャーは、各アプリが GitHub Releases に置いている更新情報（`latest.json`）を読むだけで、各アプリはランチャーのことを知らない。最初の管理対象は [display-control](https://github.com/yamarag/display-control)。

いまは設計の段階で、まだ動くものはない。

- 設計書：[docs/superpowers/specs/2026-11-30-app-launcher-design.md](docs/superpowers/specs/2026-11-30-app-launcher-design.md)（中身の正本）
- 実装計画：[docs/superpowers/plans/2026-12-24-app-launcher.md](docs/superpowers/plans/2026-12-24-app-launcher.md)（本体。リリースとランチャー自身の更新は、共通のワークフローができてから別に書く）

| 場所                       | 中身                                                                                                                               |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `CLAUDE.md`、`AGENTS.md`   | AIエージェントへの指示と、Codex（自動レビュー）が読むレビューの観点                                                                |
| `DESIGN.md`                | デザインの決め方と、このアプリの決まり。画面を作るときに読む                                                                       |
| `.claude/`                 | Claude Code の設定とフック（秘密情報のファイルとロックファイルの編集、`bun test` を止める。編集後に Prettier で整える）            |
| `.githooks/`、`scripts/`   | コミットの前に gitleaks で秘密情報を調べる git のフック（`bun install` で登録）、worktree の準備（`setup-worktree.sh`）            |
| `tests/scripts/`           | フックとスクリプトのテスト                                                                                                         |
| `.github/workflows/ci.yml` | [shared-workflows](https://github.com/yamarag/shared-workflows) の `web`・`secrets` を呼ぶ。ほかのジョブは技術を足したら有効にする |
| `.github/dependabot.yml`   | GitHub Actions（shared-workflows のバージョンを含む）を月1回更新する                                                               |

技術を足したら、この表に足す。

## 手元で動かす

[mise](https://mise.jdx.dev/) を入れてから、リポジトリ直下で次を実行する。`mise.toml` のバージョンの道具が入り、`bun install` はコミットの前に gitleaks で秘密情報を調べる git のフック（`.githooks/pre-commit`）も登録する。

```bash
mise trust
mise install
bun install
```

別の worktree で作業するときは、代わりに最初に `scripts/setup-worktree.sh` を実行する（メインの worktree から `.env.local` をコピーし、ツールと依存を入れる）。

## 手元でのチェック

CI と同じことを手元で行う。技術を足したら、ここに足す。

```bash
bun run lint
bun run typecheck
bun run test --run
bun run build
```

## 雛形から作った後にやること

1〜4（雛形の取り込み、ツールと依存、名前の置き換え、持ち主に頼む作業のイシュー）は済んだ。残りを上から順に行い、終わったらこの節を消す。

5. 設計する：superpowers の進め方で、目的、画面の技術、データの置き場所（Supabase など）、中継役の要否、デザインを決め、設計書に書く。デザインは `DESIGN.md` の決め方（frontend-design の方針）に沿い、決まりを `DESIGN.md` に書く
6. Tauri を足す
   - 一時フォルダで、公式の作り方（`bun create tauri-app`。画面は選んだ技術のテンプレート、パッケージ管理は Bun）で作る
   - `src/`・`src-tauri/`・`index.html`・画面の設定ファイル（`vite.config.ts`、画面用の `tsconfig` など）と、`package.json` の依存・スクリプトを取り込む。`package.json` のスクリプト名（`lint`・`typecheck`・`test`・`build`）は CI が使うので変えず、`build` を本物のビルドにする
   - `tsconfig.json`・`eslint.config.js`・`vitest.config.ts` は、今の Node.js 用の設定（フックとテスト）を残して、画面用の設定を足す。`typecheck`（と `build` の中の型チェック）が画面のコードも調べるようにする（例：ルートの `tsconfig.json` から画面用と Node.js 用の設定を参照し、`tsc -b` で両方を調べる。game-collection が見本）。ESLint の対象（今は `**/*.ts`）と vitest の `include`（今は `tests/**/*.test.ts`）にも、画面のコード（`src/`、`.tsx`）を足す。足さないと、CI が通っても画面のコードが調べられない
   - `mise.toml` に Rust（`components = "rustfmt,clippy"`）を足し、`.github/workflows/ci.yml` の `rust` を有効にする（`tauri.conf.json` の `frontendDist` は `bun run build` の出力を指す）
   - `CLAUDE.md` の冒頭とテストの表（Rust）、この README の表とチェックを直す
7. Supabase・中継役を足すとき：shared-workflows の README の「呼ぶ側の約束」に合わせ、game-collection（`supabase/`・`tests/integration/`・`relay/`、`CLAUDE.md` の「Supabase」「中継役」の節）を見本にする
   - `mise.toml`（Supabase CLI）、`.github/workflows/ci.yml` のジョブ（`supabase`・`worker`）、`package.json`（`test:integration`、`workspaces`）、`.env.example`
   - 中継役なら、`scripts/setup-worktree.sh` に `relay/.dev.vars` のコピーを足し、`tests/scripts/setup-worktree.test.ts` も直す
   - `CLAUDE.md` の節とテストの表、この README の表とチェック
8. このアプリならではのレビューの観点があれば、`AGENTS.md` の `## Code Review Rules` に足す（足し方は `CLAUDE.md` の「レビューの観点」）
