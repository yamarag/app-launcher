# AIエージェント向けの案内

画面は Tauri v2（中の処理は Rust、`src-tauri/`）と React・TypeScript・Vite・Tailwind CSS 4（`src/`）。データの置き場所（Supabase など）や中継役（Cloudflare Workers など）は使っていない。足すときは、このファイル（この段落、テストの表、技術ごとの節）を直す。

公開リポジトリなので、接続情報や秘密情報は入れない。持ち主のパスワードを代わりに入力しない。

## 先に読むもの

- 設計書：`docs/superpowers/specs/`。実装計画：`docs/superpowers/plans/`。中身の正本は設計書
- 画面を作るときは `DESIGN.md` も読む
- 設計書にない判断は、勝手に進めず、人に相談してから決める

## ツールとテスト

- Node.js・Bun・gitleaks（技術を足したら、その道具も。Rust、Supabase CLI など）のバージョンは `mise.toml` と `mise.lock` で管理する。勝手に上げない。上げるときは相談して `mise upgrade`
- パッケージ管理はBun（`bun install`、`bun run <script>`、`bunx`）。ロックファイルは `bun.lock` だけ。npm・pnpm・yarnは使わない
- 先にテストを書き、落ちるのを確かめてから実装する
- テストは必ず `bun run test` で走らせる（1回だけなら `bun run test --run`）。`bun test` はBun内蔵の別のテストランナーが動くので使わない
- CIは `.github/workflows/ci.yml` から shared-workflows の共通ワークフローを正確なバージョン（`@v1.2.0` など）で呼ぶ。`release.yml` も同じバージョンにそろえる（そろっているかはテストが確かめる）。`package.json` の `lint`・`typecheck`・`test`・`build` はCIが使うので、名前を変えたり消したりしない。Supabase や中継役を足したら、そのジョブが使うスクリプト（`test:integration`、中継役のフォルダの `typecheck`・`test`）も同じ扱い（呼ぶ側の約束は shared-workflows の README）

| 種類                             | コマンド                                                       |
| -------------------------------- | -------------------------------------------------------------- |
| 単体（画面・フック・スクリプト） | `bun run test --run`                                           |
| Rust                             | `mise exec -- cargo test --manifest-path src-tauri/Cargo.toml` |

技術を足したら、その種類のテスト（結合、データベース、中継役、Rust など）の行を足す。書き方は game-collection の `CLAUDE.md` が見本。

ほかに `bun run lint`、`bun run typecheck`、`bun run format` がある。Rust は `mise exec -- cargo fmt --manifest-path src-tauri/Cargo.toml --check` と `mise exec -- cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` も通す。アプリは `bun run tauri dev` で起動する。こうして起動したランチャーも、ボタンを押すと、その PC に入っているアプリを本当に入れ替える。画面の見た目だけなら、`bun run dev` とブラウザの `?preview=<状態>`（`src/preview/`）を使う。

### 実物のアプリを使う試験

`src-tauri/tests/real_install.rs` は、実物のアプリを入れ、閉じ、入れ替える。CI でだけ走らせる。入っているアプリを置き換えるため、使い捨ての PC が要る。

- 走るのは、環境変数 `GITHUB_ACTIONS` がちょうど `true` で、`RUNNER_ENVIRONMENT` がちょうど `github-hosted` のときだけ（自分で用意したランナーは使い捨てではないので、走らせない）。それ以外では、飛ばしたことをログに出し、何もせずに終わる。手元の PC でこれらの変数を設定しない
- プッシュで動く CI の `rust` は、Mac では display-control を入れ、更新し、戻す。Windows では入れて、動いている上からもう一度入れる
- `gh workflow run ci.yml --ref <ブランチ>` で手で動かすと、`windows-installer` のジョブが加わる。Windows のインストーラーを作り、ランチャーを別の名前と2つの版でビルドした試験用のアプリで、更新と前の版へ戻すことを試す

## 管理対象を足す

一覧はランチャーに内蔵しているので、足した後はランチャーの新しい版が要る。足せるのは、`v<版>` のタグのリリースに、署名に版が入った更新情報（`latest.json`）を置き、Mac は `.app` を1つだけ含む `.app.tar.gz`、Windows は Tauri の NSIS インストーラー（ユーザーごとに入る）を出すアプリ。

`src-tauri/src/catalog.rs` の `CATALOG` の最後に足す（最初のアプリを display-control として使うテストがある）。並びは画面の行の順。値は、そのアプリのリポジトリの設定から取る。

| 値                      | 出どころ                                                                                                                      |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `id`                    | 番号代わりの名前（例：`display-control`）。`settings.json` のキーになるので、後で変えない                                     |
| `name`                  | 画面に出す名前                                                                                                                |
| `repo`                  | GitHub の `owner/repository`                                                                                                  |
| `pubkey`                | そのアプリの `src-tauri/tauri.conf.json` の `plugins.updater.pubkey` と同じもの。ほかの場所（リリースや配布物）からは取らない |
| `mac.bundle_id`         | 同じファイルの `identifier`                                                                                                   |
| `mac.bundle_name`       | 同じファイルの `productName` に `.app` を付けたもの                                                                           |
| `windows.uninstall_key` | `productName`                                                                                                                 |
| `windows.exe_name`      | インストールされる実行ファイルの名前（`mainBinaryName`。なければ `src-tauri/Cargo.toml` のパッケージ名に `.exe`）             |

ほかに次を行う。

- 絵の SVG を `src/assets/apps/<id>.svg` に置き、`src/components/AppRow.tsx` で `?no-inline` を付けて読み込んで `ICONS` に足す
- テストを足す：`catalog.rs` のテストに、そのアプリの値と URL の確認を足す（公開鍵が読めることと `id` の重なりは、全部のアプリを調べるテストがある）。`src-tauri/tests/real_install.rs` に実物の試験を足す。新しい `#[test]` にはせず、OS ごとに1つある、実物を入れる `#[test]` から呼ぶ（同時に動かさないため）。`src-tauri/src/launcher/mod.rs` のテストは `CATALOG` をそのまま使うので、落ちたら直す
- 設計書の「管理対象の登録」に足す。データを持つアプリは、Windows での閉じ方（インストーラーが強制的に閉じることがある）を、足す前に見直す

## worktree

新しいworktreeを作ったら、最初に `scripts/setup-worktree.sh` を実行する。メインのworktreeから `.env.local` を（なければ）コピーし、`mise trust`、`mise install`、`mise exec -- bun install` を行う。

## 技術を足したとき

Supabase や中継役を足したら、game-collection の `CLAUDE.md` の「Supabase」「中継役（`relay/`）」の節を見本に、このファイルに節を足す（手元の Supabase を worktree で共有するか、設定ファイルの場所、中継役の秘密情報の置き場所 など）。

## リリース

出し方は `README.md` の「リリースを出す」、作りは設計書の「リリース」と「ランチャー自身の更新」。

- **タグを付けるのも、下書きを公開するのも、持ち主の依頼があったときだけ行う。** 公開すると、入れてあるランチャーに更新が届くため。付けたタグは、付け直さない
- 版の番号は `src-tauri/Cargo.toml` の `version` だけで決める。`tauri.conf.json` に `version` を足さない
- 更新用の署名の秘密鍵とパスワードは、GitHub の `release` 環境の Secrets と持ち主だけが持つ。中身を聞かない、表示しない
- `tauri.conf.json` の `plugins.updater` の `pubkey` と `endpoints` を変えると、入れてあるランチャーが更新を受け取れなくなる。`createUpdaterArtifacts` は書かない（ワークフローが付ける。書くと、鍵のない手元のビルドが失敗する）
- リリースの中身（ビルド・署名の確かめ・下書き）は shared-workflows の `release-tauri.yml` にあり、直すときは shared-workflows で直して新しい版を出す。このリポジトリの `release.yml` を変えてブランチにプッシュすると、使い捨ての鍵で練習が走る。`tauri.conf.json` や `src-tauri/Cargo.toml` だけを変えたときは走らないので、`gh workflow run release.yml --ref <ブランチ>` で動かす（`release.yml` が main に入ってから使える）
- 更新を手元で試すときは、別の識別名（`identifier`）と使い捨ての鍵、手元のサーバーを使う。`http` を使えるのは `--debug` のビルドだけ

## 秘密情報

- 秘密情報はコミットしない。`.env.local`、`.env.*.local`、`.dev.vars` は `.gitignore` に入れてある。見本は `.env.example`
- 画面側に出る変数（Vite なら `VITE_` で始まるもの）には、公開してよい値（Supabase の URL と公開用のキー など）だけを置く。秘密キーは画面側に入れない

## git

- コミットの前に `git config user.email` が公開用アドレス（`4836069+yamarag@users.noreply.github.com`）であることを確かめる。違えば直す
- GitHubのWeb画面での操作（ファイル編集、プルリクエストのマージボタン）はしない。Web画面での操作はアカウント本来のアドレスで記録され、公開リポジトリに残るため
- mainへ直接コミットしない。mainへは、持ち主の「マージ依頼」を受けて、手元でプルリクエストのブランチをマージしてプッシュする（下の「プルリクエストとCodexのレビュー」）
- コミットの前に、gitのフック（`.githooks/pre-commit`）がgitleaksでステージした変更に秘密情報がないか調べる。見つかったらコミットは止まる。`--no-verify` で飛ばさない。フックは `bun install`（または `scripts/setup-worktree.sh`）で `core.hooksPath` に登録され、すべてのworktreeで効く
- gitleaksの誤検知を許すときは、該当行の `gitleaks:allow` か `.gitleaks.toml` の allowlist を使う。`.gitleaksignore`（コミットごとの指紋）は使わない。CIの `secrets` はマージコミットの差分も調べるので、手元でマージすると同じ行がマージコミットの指紋で再び見つかり、mainのCIが失敗するため

## プルリクエストとCodexのレビュー

プルリクエストを作ると、Codex（ChatGPTのコードレビュー）が自動で1回レビューする。

- 途中でプルリクエストを作らない（下書きも作らない）。途中のCIの確認は、ブランチをプッシュして `gh run watch` などで見る（CIは `push` でも動く）。実装計画にも、途中でプルリクエストを作る手順を入れない
- 作業が終わったら、superpowersの finishing-a-development-branch では「プッシュしてプルリクエストを作る」を選ぶ（「手元でマージする」は選ばない。プルリクエストができず、自動レビューが走らないため）。マージは、プルリクエストを作った後の「マージ依頼」で行う
- マージ依頼
  - CIが通り、Codexの指摘への対応が済んだら、持ち主がマージしてよいかを判断し、このリポジトリのセッションに「マージして」と依頼する
  - 依頼を受けたら、`git config user.email` が公開用アドレスであることを確かめてから、手元で main にマージ（`git merge --no-ff <ブランチ>`）してプッシュする。プルリクエストの中身が main に入ると、GitHubがそのプルリクエストを自動で「マージ済み」にする
  - プッシュしてプルリクエストが「マージ済み」になったのを確かめたら、リモートの作業ブランチが残っていれば消す。リポジトリの「Automatically delete head branches」は手元でマージした場合も効くので、ふつうはすでに消えている。エラーを出さないよう、残っているときだけ消す：`if git ls-remote --exit-code --heads origin <ブランチ> >/dev/null; then git push origin --delete <ブランチ>; fi`。すでに消えていたことは、持ち主に報告しない
  - 依頼がないうちはマージしない。CIが通った、レビューが済んだ、などを理由に自分の判断でマージしない
- 手元のCodex CLIでmainとの差分をレビューする（`codex review --base main`）。計画が複数のフェーズに分かれているときはフェーズの区切りで、どの計画でもClaudeの最終レビューの前に1回行う（最終レビューの後には入れない）。実装計画にも、この手順を入れる
  - 指摘は1件ずつ、直すかどうかを判断する
  - 直すもの：直して、手元のテストを走らせ直してからコミットする
  - 直さないもの：プルリクエストの説明の「Codexの指摘で直さなかったもの」に、指摘の要約と理由を書く
- プルリクエストでのCodexの指摘も、1件ずつ判断する
  - 直すもの：直して、手元のテストを走らせ直し、コミット・プッシュする。そのコメントに、直したことと該当のコミットを返信する
  - 直さないもの：そのコメントに理由を返信する。説明の「Codexの指摘で直さなかったもの」にすでにある指摘なら、そこを示す
  - 大きく直したときや、アクセス制御などの大事なところを直したときだけ、`@codex review` で1回だけ頼み直す
- プルリクエストを作ったら、報告を終える前に次を済ませる。「結果が出たら対応します」で報告を終えない
  - Codex の自動レビューが終わる（数分）のを待ち、上のとおり指摘に1件ずつ対応する（直すものは直してコメントに返信、直さないものは理由をコメントに返信）。前に「直さない」とした理由が、その後の変化（別のプルリクエストが main に入った など）で成り立たなくなっていないかも見直す
  - main とのコンフリクトがないかを確かめ（`gh pr view <番号> --json mergeable`）、あれば main を取り込んで解消し、テストと CI を通し直す

### レビューの観点（`AGENTS.md`）

Codexは `CLAUDE.md` ではなく `AGENTS.md` を読む。`AGENTS.md` はレビューの観点（`## Code Review Rules`）だけを置き、作業の決まりはこのファイルに書く。

- アプリごとの観点は、`AGENTS.md` の共通の観点の後に「次も重大な問題（P1）として扱う」として足す
- 観点に書くのは、見逃すと重大になるもの（秘密情報の漏れ、アクセス制御の穴など）だけ。書き方・型・テストの失敗（CIが止める）、`bun run test` のような作業の決まり（このファイルの役目）、設計書どおりかの確認（`/code-review` の役目）は入れない

## CI の結果

- プッシュしたら、そのプッシュで動いた CI が終わるのを待って結果を見る
- 失敗していたら、ログから原因を調べて直し、もう一度プッシュして通るまで続ける。失敗を伝えるだけで終わらせたり、失敗したまま次の作業に進んだりしない
- GitHub 側の障害や、持ち主の設定が要るものなど、自分では直せない原因のときは、そう伝えて判断を仰ぐ

## 頼まれたこと以外に必要なことが見つかったとき

- それがないと今のプルリクエストが完成しない（目的を果たせない、CI が通らない など）なら、そのプルリクエストに含める
- そうでないもの（新しく考える必要が出てきたこと、別の改善、後回しにする不具合など）は含めず、このリポジトリのイシューに上げて、持ち主にイシューを作ったことを伝える
- 持ち主に頼む作業（本物のキーでの確認、手作業の設定 など）も、最後の報告に書くだけにせずイシューにして、報告ではそのイシューを示す
- 既存のイシューに書き足す前に、そのイシューが開いているか、直すプルリクエストがあるか（閉じたイシューの「Closed by」や、本文に `Closes #番号` を含むプルリクエスト）を確かめる。直すプルリクエストがあれば、その変更が今の件を扱っているか、自分のブランチにその修正が入っているか（main を取り込んで走らせ直す）を確かめる
  - 修正で扱われていれば、書き足さない（自分のブランチが古かっただけ）
  - 扱われていなければ、閉じたイシューには書き足さず、新しいイシューを作る。閉じた後の書き足しは、誰も対応しないため

## `.claude/` のフック

`.claude/settings.json` に登録したフック（TypeScript。mise の Bun で実行するので、PATH に bun がなくても動く）が次を行う。

- `guard.ts`（編集・実行の前）：次を止める
  - `.env.local`、`.env.*.local`、`.dev.vars` の編集。接続情報は人が管理する
  - `bun.lock`、`mise.lock` の編集。ロックファイルはBunとmiseのコマンドで更新する
  - `bun test` の実行。`bun run test` を使う（引用符の中やヒアドキュメントに書いただけのものは止めない）
- `format.ts`（編集・書き込みの後）：`.ts`、`.tsx`、`.css`、`.json`、`.md` のファイルをPrettierで整える。失敗しても止まらない
