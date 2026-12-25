# app-launcher

アプリの名前は AppLauncher。自作アプリをまとめて入れて、最新に保つランチャー（Mac・Windows）。一覧で「入っているか、今の版、最新の版」を見て、入れる・更新する・前の版に戻す・開くができる。

各アプリは、ランチャーがなくても入れられて、自分で更新もできる。ランチャーは、各アプリが GitHub Releases に置いている更新情報（`latest.json`）を読むだけで、各アプリはランチャーのことを知らない。最初の管理対象は [display-control](https://github.com/yamarag/display-control)。

最初のリリース（`v0.1.0`）はまだ出していない。出すまでは、自分でビルドして使う。

- 設計書：[docs/superpowers/specs/2026-11-30-app-launcher-design.md](docs/superpowers/specs/2026-11-30-app-launcher-design.md)（中身の正本）
- 実装計画：[docs/superpowers/plans/2026-12-24-app-launcher.md](docs/superpowers/plans/2026-12-24-app-launcher.md)（本体）、[docs/superpowers/plans/2026-12-25-release-and-self-update.md](docs/superpowers/plans/2026-12-25-release-and-self-update.md)（リリースとランチャー自身の更新）

## 使い方

一覧の1行が1つのアプリ。名前の下に、入っている版と最新の版などの状況が出る。右には、版を選ぶ欄、主なボタン、「開く」が並ぶ。

- 入っていないアプリは「入れる」、新しい版があれば「更新する」を押す
- 版を選ぶ欄で、入れる版を選べる。新しい方から10件のリリースのうち、この PC 向けのファイルがある版が出る。一覧を読めなかったときは、「前の版を読めませんでした」と添える
- 今より前の版を選ぶと、ボタンが「この版に戻す」になる。押すと確認が出る。新しい版で変わった設定やデータを、前の版が読めないことがある
- 最新より前の版を入れると、そのときの最新の版が最新である間は、更新を勧めない。別の版が最新になれば（直した版が出たなど）、また勧める。アプリ自身の更新の案内は、止められない
- 「開く」は、入っているアプリを開く
- 失敗したときは、理由がその行に出る。入れるのに失敗したときは「もう一度」を押せる
- 最新の版は、起動した直後と、開いている間は1時間ごとに確かめる。「今すぐ確かめる」でいつでも確かめられる
- 窓を閉じるとランチャーは終わる（常駐しない）。入れ替えている間は閉じられない

ランチャーを使わずに入れたアプリや、アプリ自身が更新した版も、窓を前に出すと表示に反映される。見るのは、Mac は「アプリケーション」（`/Applications`）の直下、Windows はユーザーごとのアンインストール情報に登録された場所だけ。

## PC に対して行うこと

アプリを入れ替えるのは、ボタンを押したときだけ。自動では入れない。同時に入れるのは1つ。

1. 選んだ版のファイルを取得し、そのアプリの公開鍵で署名を確かめ、版の番号も照らす。合わなければ入れない
2. アプリが動いていれば閉じる
   - Mac：終了を頼み、10秒待つ。閉じなければ強制終了せず、何も変えずに止める
   - Windows：そのアプリのインストーラーが閉じる。応じないアプリは、強制的に閉じられる
3. 入れ替える
   - Mac：`/Applications` の `.app` を置き換える（入っていなければ、そこに置く）。macOS に止められたら、システム設定の「プライバシーとセキュリティ」の「アプリの管理」で AppLauncher を許可する
   - Windows：そのアプリのインストーラーを画面なしで動かす。管理者の許可は要らない
4. 入った版を確かめ、初めから動いていたアプリは開き直す

アンインストールはしない。

## ランチャー自身の更新

ランチャーの新しい版は、いちばん下の行に「新しい版」と出る。確かめるのは、アプリの最新の版と同じとき。

- 「更新する」を押すと、取得して署名を確かめ、入れ替えて開き直す。押すまでは何も入れない。Windows では、入れ替えの間、ランチャーが閉じてインストーラーの進み具合が出る
- アプリを入れている間は始められない。ランチャーを更新している間は、アプリを入れられない
- Mac で、ランチャーを置いた場所に書く権限がないときは、管理者のパスワードを求められる
- Windows で途中で失敗すると、ランチャーは閉じたままになる。開き直すか、リリースから入れ直す
- ランチャーを前の版に戻すボタンはない。戻すときは、[リリース](https://github.com/yamarag/app-launcher/releases)から前の版を取って入れ直す

## 入れ方

`v0.1.0` を出すまでは、下の「自分でビルドする」で入れる。

### Mac

1. [最新のリリース](https://github.com/yamarag/app-launcher/releases/latest)から `app-launcher_<版>_universal.app.tar.gz` をダウンロードして開く。Intel と Apple シリコンのどちらも同じファイル
2. できた AppLauncher を「アプリケーション」に入れる
3. 「アプリケーション」の中から開く。Apple の正式な署名がないので、最初は止められる。「システム設定」の「プライバシーとセキュリティ」で「このまま開く」を選ぶ

### Windows

1. [最新のリリース](https://github.com/yamarag/app-launcher/releases/latest)から `app-launcher_<版>_x64-setup.exe` をダウンロードして開く
2. コード署名をしていないので、警告が出ることがある。「詳細情報」から「実行」を選ぶ。管理者の許可は要らない

### 自分でビルドする

「手元で動かす」の準備をしてから、使う OS で次を実行する。mise のほかに、[Tauri の前提のページ](https://v2.tauri.app/start/prerequisites/)にあるものと、Windows では `bash`（Git for Windows に入っているものなど。`bun install` がスクリプトの実行に使う）が要る。

```bash
# Mac：src-tauri/target/release/bundle/macos/ にできる AppLauncher.app を「アプリケーション」に入れる
bun run tauri build --bundles app
# Windows：src-tauri/target/release/bundle/nsis/ にできるインストーラーを開く
bun run tauri build --bundles nsis
```

Windows のインストーラーは CI でも作れる。終わった回のページの「Artifacts」から `windows-installer` をダウンロードする（GitHub へのログインが要る。30日で消える）。Windows のコード署名はしていないので、開くときに警告が出ることがある。

```bash
gh workflow run ci.yml --ref <ブランチ>
```

## リポジトリの中身

| 場所                            | 中身                                                                                                                                                                     |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `CLAUDE.md`、`AGENTS.md`        | AIエージェントへの指示と、Codex（自動レビュー）が読むレビューの観点                                                                                                      |
| `DESIGN.md`                     | デザインの決め方と、このアプリの決まり。画面を作るときに読む                                                                                                             |
| `.claude/`                      | Claude Code の設定とフック（秘密情報のファイルとロックファイルの編集、`bun test` を止める。編集後に Prettier で整える）                                                  |
| `.githooks/`、`scripts/`        | コミットの前に gitleaks で秘密情報を調べる git のフック（`bun install` で登録）、worktree の準備（`setup-worktree.sh`）                                                  |
| `src/`                          | 画面（React・TypeScript・Vite・Tailwind）。テストは隣の `*.test.ts(x)`、開発用の表示は `src/preview/`                                                                    |
| `src-tauri/`                    | Tauri 2 の Rust 側。管理対象の一覧は `src/catalog.rs`、実物のアプリを使う試験は `tests/real_install.rs`                                                                  |
| `tests/scripts/`                | フックとスクリプトのテスト                                                                                                                                               |
| `.github/workflows/ci.yml`      | [shared-workflows](https://github.com/yamarag/shared-workflows) の `web`・`secrets`・`rust`（Linux・Mac・Windows）を呼ぶ。手で動かすと、Windows 用のインストーラーも作る |
| `.github/workflows/release.yml` | shared-workflows の `release-tauri` を呼ぶ。`v*` のタグでリリースの下書きを作り、それ以外では使い捨ての鍵で練習する                                                      |
| `.github/dependabot.yml`        | GitHub Actions（shared-workflows のバージョンを含む）を月1回更新する                                                                                                     |

技術を足したら、この表に足す。

## 手元で動かす

[mise](https://mise.jdx.dev/) を入れてから、リポジトリ直下で次を実行する。`mise.toml` のバージョンの道具が入り、`bun install` はコミットの前に gitleaks で秘密情報を調べる git のフック（`.githooks/pre-commit`）も登録する。

```bash
mise trust
mise install
bun install
```

別の worktree で作業するときは、代わりに最初に `scripts/setup-worktree.sh` を実行する（メインの worktree から `.env.local` をコピーし、ツールと依存を入れる）。

アプリは次で起動する。

```bash
bun run tauri dev
```

こうして起動したランチャーも、ボタンを押すと、その PC に入っているアプリを本当に入れ替える。

画面の状態ごとの見た目は、ブラウザで確かめられる。何も取得せず、何も入れない。`bun run dev` を実行して、`http://localhost:1420/?preview=latest&rows=3` のように開く。`preview` は状態の名前（`src/preview/previewBackend.ts` の `PREVIEW_STATES`）、`rows` は行の数。

## 手元でのチェック

CI と同じことを手元で行う。技術を足したら、ここに足す。

```bash
bun run lint
bun run typecheck
bun run test --run
bun run build
mise exec -- cargo fmt --manifest-path src-tauri/Cargo.toml --check
mise exec -- cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
mise exec -- cargo test --manifest-path src-tauri/Cargo.toml
```

実物のアプリを入れて試す試験（`src-tauri/tests/real_install.rs`）は、CI でだけ走る。手元の `cargo test` では、何もせずに終わる。

## リリースを出す

最初に一度だけ、署名の鍵などの準備が要る（[#11](https://github.com/yamarag/app-launcher/issues/11)）。

1. `src-tauri/Cargo.toml` の `version` を上げ、`mise exec -- cargo check --manifest-path src-tauri/Cargo.toml` で `Cargo.lock` も直して、main に入れる。版の番号はここだけにある。最初の版は、今の `0.1.0` のまま出す
2. main のそのコミットに、同じ番号のタグ（`v0.1.0` など）を付けてプッシュする
3. CI がビルドと署名をして、GitHub Releases に下書きを作る
4. 下書きを確かめて公開する。公開すると、入れてあるランチャーに更新が届く

付けたタグは直さない。間違えたら次の番号を出す。
