# リリースとランチャー自身の更新 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** タグから署名つきのリリースの下書きができ、入れてあるランチャーが、いちばん下の行のボタンで自分を更新できるようにする。

**Architecture:** リリースは shared-workflows v1.2.0 の `release-tauri.yml` を呼ぶだけにする。ランチャー自身の更新の状態は、一覧と同じ `Book` に入れ、アプリを入れるのと同時に始まらないようにする。確認・取得・署名の確かめ・入れ替えは `tauri-plugin-updater` に任せる。

**Tech Stack:** Tauri 2.13、`tauri-plugin-updater` 2.14、React 19、TypeScript、Vitest、Bun、GitHub Actions（shared-workflows v1.2.0）

**Spec:** `docs/superpowers/specs/2026-11-30-app-launcher-design.md` の「ランチャー自身の更新」「リリース」と、「画面」のいちばん下の行の表

## 進め方

- 設計書の「作る順番」の2だけ。ブランチは `claude/awesome-dewdney-9affb2`。途中でプルリクエストを作らず、Task ごとにコミットしてプッシュし、CI を確かめる
- 見本は `../display-control`（`git show origin/main:.github/workflows/release.yml` など）。変更はしない
- 別のセッションが #2 と #5〜#8 を直している。`installer.rs`、`machine/`、`fitWindow.ts`、`tauri.conf.json` の窓の大きさと、`releases.rs`・`book.rs`・`describe.ts` の今ある関数の動きは変えない。新しいものは、できるだけ新しいファイルか、ファイルの終わりに足す
- 持ち主の準備は [#11](https://github.com/yamarag/app-launcher/issues/11)。公開鍵が要るのは Task 6 から。Task 1〜5 は、なくても進められる
- タグは付けない。最初のタグ（`v0.1.0`）は、マージの後に持ち主が依頼する

## Global Constraints

- 更新情報の場所：`https://github.com/yamarag/app-launcher/releases/latest/download/latest.json`
- `requireSignedVersion` は `true` のまま。公開鍵は AppLauncher 専用で、`CATALOG` のどの鍵とも違う。秘密鍵とパスワードは、聞かない・読まない・書かない
- `createUpdaterArtifacts` は `tauri.conf.json` に書かない（ワークフローが付ける。書くと、鍵のない手元のビルドが失敗する）
- 版の番号は `src-tauri/Cargo.toml` だけに書く。`0.1.0` のまま変えない
- shared-workflows の呼び出しは、コメントの行も含めて全部 `@v1.2.0`
- 押したときだけ入れる。時間の上限は、確認30秒、取得10分（アプリと同じ定数）
- 本番のビルドでは `https` だけ（`https_only()` を通す）。User-Agent は `app-launcher`
- 文言は設計書の表のとおり：「新しい版 0.2.0」「更新する」「取得しています 62%」「更新しています…」「更新できませんでした」「もう一度」「確かめられませんでした」
- 先にテストを書く。画面は `bun run test --run`、Rust は `mise exec -- cargo test --manifest-path src-tauri/Cargo.toml`

## Review Focus

- 更新を見つけた後、押す前にその版が取り下げられた → 何も入れず、文とボタンが消える（Task 3）
- アプリを入れている間に「更新する」を押す、またはその逆 → 後から押した方は始まらない（Task 3、4）
- Mac で入れ替えている間に ⌘Q → 入れ替えが済んだらすぐ終わる。60秒待たされず、開き直しもしない（Task 3）
- 自動の確認が失敗した（リリースがまだない、ネットワークがない） → 何も出ない。前に見つけた新しい版は残る（Task 3）
- 日付つきの時刻と「更新できませんでした」が同時に出る → 700px の中で重ならず、はみ出さない（Task 4）

## ファイル

| 場所 | 役目 |
| --- | --- |
| `.github/workflows/release.yml`（新） | タグで下書き、それ以外は練習 |
| `tests/scripts/release-workflow.test.ts`（新） | いつ下書きを出すか。呼び出しの版がそろっているか |
| `src-tauri/src/releases.rs` | ランチャー自身の新しい版の確認と取得（足すだけ） |
| `src-tauri/src/launcher/own.rs`（新） | ランチャー自身の更新の状態と、更新の部品の口（`SelfUpdater`） |
| `src-tauri/src/launcher/{book,mod}.rs` | 上の状態を `Book` に入れ、手順とコマンドを足す |
| `src/lib/describeOwn.ts`（新）、`src/components/Footer.tsx` | いちばん下の行の文とボタン |

---

### Task 1: リリースのワークフロー

**Files:** Create `.github/workflows/release.yml`、`tests/scripts/release-workflow.test.ts`。Modify `.github/workflows/ci.yml`、`src-tauri/tauri.conf.json`（`plugins.updater.endpoints` だけ）、`src-tauri/src/lib.rs`

- [ ] **Step 1: 失敗するテスト** `release-workflow.test.ts`。display-control の同じ名前のファイルから、`publish` の式を取り出して評価するテストを写す（`push`＋`tag` だけ `true`、`push`＋`branch`・`workflow_dispatch`＋`branch`・`workflow_dispatch`＋`tag` は `false`）。加えて次を足す

  ```ts
  it("shared-workflows の呼び出しは、コメントの行も同じ版", () => {
    const versions = [ci, workflow].flatMap((text) =>
      [...text.matchAll(/yamarag\/shared-workflows\/\S+@(\S+)/g)].map((match) => match[1]),
    );
    expect(versions).toHaveLength(6); // ci.yml の5つ（2つはコメント）と release.yml
    expect(new Set(versions).size).toBe(1);
  });
  ```

- [ ] **Step 2: 失敗するテスト** `lib.rs` の `tests` に `the_launcher_looks_for_its_own_releases`：`context::<MockRuntime>().config().plugins.0["updater"]` の `endpoints` が、上の場所1つだけ、`requireSignedVersion` が `true`、`createUpdaterArtifacts` が既定のまま
- [ ] **Step 3:** 両方が落ちるのを確かめる
- [ ] **Step 4:** `release.yml` を display-control の `origin/main` から写し、`name` だけ `app-launcher` にする（`builds`・`permissions`・`concurrency`・`secrets` は同じ）。`ci.yml` の `@v1.1.1` を5つとも `@v1.2.0` にする。`endpoints` に場所を書く
- [ ] **Step 5:** テストが通るのを確かめ、コミット `ci: release with shared-workflows v1.2.0`。プッシュして、CI と、`release.yml` の練習（`check`・Mac と Windows の `build`・`collect` が成功、`draft` は飛ばされる）を確かめる。`collect` のログの `latest.json` に `darwin-x86_64`・`darwin-aarch64`・`windows-x86_64` があり、ファイル名が設計書の表と同じ

### Task 2: 自身の新しい版の確認と取得

**Files:** Modify `src-tauri/src/releases.rs`

**Interfaces — Produces:**

```rust
/// 今の版より新しい、この PC 向けの版。なければ None（この PC 向けのファイルがないときも None）
pub async fn find_own<R: Runtime>(app: &AppHandle<R>) -> Result<Option<(Version, Update)>, FetchProblem>;
/// 署名と版を確かめたものだけを返す
pub async fn download_own(update: &Update, progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, FetchProblem>;
```

- [ ] **Step 1: 失敗するテスト**（今ある `Server`・`app()`・試験用の鍵を使う。場所と鍵を渡せる中の関数 `find_own_from(app, pubkey: &str, url: Url)` に対して）
  - `a_newer_launcher_is_found_and_downloaded`：0.2.0 を配ると `Some(0.2.0)`、`download_own` が `NEW_FILE` を返し、`progress` の最後の合計が長さと同じ（`app()` の版は 0.1.0）
  - `the_same_or_an_older_launcher_is_no_update`：0.1.0 を配ると `Ok(None)`
  - `a_launcher_for_another_computer_is_no_update`：`publish_for_another_computer("0.2.0")` で `Ok(None)`
  - `a_launcher_signed_for_another_version_is_refused`：`OLD_FILE` と `OLD_SIGNATURE` を 0.2.0 と言うと、`download_own` が `BadSignature`
  - `a_launcher_without_a_release_is_a_failed_check`：404 で `Err(Unreachable)`
- [ ] **Step 2:** 落ちるのを確かめる → 実装する。`updater_builder()` の共通の設定（User-Agent、`https_only`、30秒）を1つの関数に出し、今の `check` と分け合う。`find_own` は場所・鍵・版の比べ方を `tauri.conf.json` とプラグインの既定に任せる。取得は `timeout = DOWNLOAD_TIMEOUT`
- [ ] **Step 3:** 今あるテストも含めて通るのを確かめ、コミット `feat: look up and download the launcher's own update`

### Task 3: 状態と手順

**Files:** Create `src-tauri/src/launcher/own.rs`。Modify `src-tauri/src/launcher/{book,mod}.rs`、`src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `releases::{find_own, download_own}`、`book::Job`
- Produces:

```rust
// own.rs
#[serde(rename_all = "camelCase")]
pub struct OwnState { pub new_version: Option<String>, pub job: Option<Job>, pub problem: Option<OwnProblem> }
#[serde(rename_all = "camelCase")]
pub enum OwnProblem { CheckFailed, UpdateFailed }
pub trait SelfUpdater: Send + Sync {
    type Update: Send;
    fn find_own(&self) -> Result<Option<(Version, Self::Update)>, FetchProblem>;
    fn download_own(&self, update: &Self::Update, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, FetchProblem>;
    /// Windows では、成功すると返らずにランチャーが終わる
    fn install_own(&self, update: Self::Update, package: Vec<u8>) -> Result<(), tauri_plugin_updater::Error>;
    fn restart(&self);
}
// book.rs — LauncherState に `pub own: OwnState` を足す
impl Book {
    pub fn own_checked(&mut self, newer: Option<Version>);          // 確認の答え。更新中は無視する
    pub fn begin_own_update(&mut self) -> bool;                     // 新しい版がない、更新中、アプリを入れている間は false
    pub fn own_found(&mut self, newer: Option<Version>) -> bool;    // 押した後の取り直し。None なら作業を終えて false
    pub fn own_received(&mut self, bytes: u64, total: Option<u64>);
    pub fn start_placing_own(&mut self) -> bool;                    // 終わりかけなら false
    pub fn own_update_failed(&mut self);
    pub fn own_update_placed(&mut self) -> bool;                    // 終わりかけなら false（開き直さない）
}
// mod.rs — `impl<S: Source + SelfUpdater, M: Machine> Launcher<S, M>`
pub fn update_launcher(&self);        // コマンド `update_launcher()` から、別のスレッドで呼ぶ
```

- [ ] **Step 1: 失敗するテスト（`book.rs`）**
  - `a_newer_launcher_is_offered`：`own_checked(Some(0.2.0))` で `new_version == "0.2.0"`。`own_checked(None)` で消える
  - `only_a_check_that_was_asked_for_tells_about_the_launcher`：答えがないまま `finish_check` すると、自動なら `problem` は `None`、押したときは `CheckFailed`。どちらも `new_version` は残る。次の答えで `CheckFailed` は消える
  - `the_time_of_the_check_does_not_need_the_launcher`：アプリの答えだけそろえば `checked_at` が進む
  - `the_launcher_and_an_app_are_never_updated_together`：`begin_install` の後の `begin_own_update` は false、`begin_own_update` の後の `begin_install` は false。どちらも、終われば true になる
  - `a_withdrawn_launcher_is_not_installed`：`begin_own_update` の後 `own_found(None)` が false、`OwnState` が初めと同じになる
  - `a_newer_find_replaces_the_offer`：`own_found(Some(0.3.0))` で `new_version == "0.3.0"`、`job` は `Downloading`
  - `a_check_during_the_update_changes_nothing`：更新中の `own_checked(None)` と、押した確認の失敗で、`own` が変わらない
  - `a_failed_update_can_be_tried_again`：`UpdateFailed` で `new_version` は残り、`begin_own_update` が true になって `problem` が消える。失敗の後に別の版が見つかっても `UpdateFailed` は消え、同じ版なら残る
  - `the_launcher_stays_open_only_while_it_is_replaced`：`Downloading` では `may_quit()` が true。`Placing` では false。`own_update_placed` の後は、`job` は `Placing` のままで `may_quit()` が true
  - `the_state_has_the_shape_the_window_expects`（今あるもの）に `"own": {"newVersion": null, "job": null, "problem": null}` を足す
- [ ] **Step 2: 失敗するテスト（`mod.rs`）** `FakeSource` に `SelfUpdater` を持たせ、呼ばれた順を記録する
  - `the_launcher_is_replaced_and_restarted`：順が `find, download, install, restart`
  - `nothing_is_restarted_when_the_replacement_fails`：`install_own` が失敗 → `UpdateFailed`、`restart` を呼ばない。`download_own` が `BadSignature` のときは `install` も呼ばない
  - `a_panic_ends_the_update_of_the_launcher`：`download_own` が panic しても `UpdateFailed` になり、もう一度押せる
  - `the_settings_are_saved_before_the_launcher_is_replaced`：避けた版がある状態で更新すると、`install_own` が呼ばれた時点で `settings.json` にある（Windows では、その後の終わり方を通らないため）
  - `quitting_waits_for_the_replacement_and_does_not_restart`：`install_own` の途中で `before_exit(LONG)` を呼ぶと、入れ替えが終わってすぐ返り、`restart` は呼ばれない
- [ ] **Step 3:** 落ちるのを確かめる → 実装する
  - `is_placing` に、ランチャー自身の `Placing`（`own_update_placed` の前まで）を含める
  - `change` は、画面に見える状態が同じでも `changed.notify_all()` を呼ぶ。`own_update_placed` は画面の状態を変えないので、今のままだと `before_exit` が60秒待ち続ける
  - `check` の中で、アプリの確認と並べて `find_own` を1つのスレッドで行う
  - `GitHub` の `SelfUpdater`：`find_own` は `tauri::is_dev()` なら `Ok(None)`。`install_own` は `update.install(package)`、`restart` は `AppHandle::request_restart()`。失敗の理由は標準エラーに出す
  - コマンド `update_launcher` を `lib.rs` に登録する
- [ ] **Step 4:** テストが通るのを確かめ、コミット `feat: let the launcher update itself`

### Task 4: いちばん下の行

**Files:** Create `src/lib/describeOwn.ts`、`src/lib/describeOwn.test.ts`。Modify `src/lib/backend.ts`、`src/lib/backend.test.ts`、`src/components/Footer.tsx`、`src/App.tsx`、`src/App.test.tsx`、`src/preview/{sample,previewBackend}.ts`、`src/preview/previewBackend.test.ts`、`src/test/fakeBackend.ts`、`DESIGN.md`

**Interfaces — Produces:**

```ts
// backend.ts — LauncherState に own: OwnState、Backend に updateLauncher(): Promise<void>（invoke("update_launcher")）
export interface OwnState { newVersion: string | null; job: Job | null; problem: "checkFailed" | "updateFailed" | null }
// describeOwn.ts
export function describeOwn(own: OwnState): { text: string; action: "更新する" | "もう一度" | null } | null;
```

- [ ] **Step 1: 失敗するテスト** `describeOwn.test.ts`：設計書の表の全行。加えて、`percent` が `null` なら「取得しています…」、`checkFailed` でも `newVersion` があれば「新しい版 0.2.0」と「更新する」
- [ ] **Step 2: 失敗するテスト** `App.test.tsx`
  - 新しい版があると、いちばん下に文とボタンが出て、押すと `updateLauncher` を1回呼ぶ。ないときは、ボタンが「今すぐ確かめる」だけ
  - アプリの `job` がある間、「更新する」は `aria-disabled` で、押しても呼ばない
  - ランチャーの `job` がある間、「更新する」と行の主なボタンは `aria-disabled`、「開く」は押せる。ボタンは消えず、フォーカスが残る
  - ランチャーの `job` が始まると、前の版に戻す確認は閉じる
- [ ] **Step 3:** 落ちるのを確かめる → 実装する。`busy` に `own.job` を含める。文は `aria-live="polite"`、割合は行と同じく読み上げから外す（`quietPercent` を `AppRow` と分け合う）。ボタンは `buttonStyle` と `text-go`
- [ ] **Step 4:** 開発用の表示に `&own=<new|downloading|placing|failed|check-failed>` と `&checked=old`（日付つきの時刻）を足し、テストも足す
- [ ] **Step 5: 目で確かめる** `own` の全部の状態を、ライトとダークの両方で見る。`own=failed&checked=old` で、文が折り返さず、重ならず、700px に収まる。収まらなければ、日付つきの時刻だけ「に確かめました」を省き、設計書にも書く
- [ ] **Step 6:** `DESIGN.md` に、`own` の見方と「いちばん下の行の色は、押せる『更新する』だけに付ける」を書く。テストが通るのを確かめ、コミット `feat: offer the launcher's own update in the footer`

### Task 5: 本物の入れ替えを Mac で試す

**Files:** Modify 設計書（「確かめ方」に結果の表を足す）。ほかはスクラッチパッドだけで、コミットしない

持ち主の Mac で、別の名前の試験用のアプリの窓を開く。持ち主の display-control には触らない（行のボタンを押さない）。

- [ ] **Step 1:** スクラッチパッドに使い捨ての鍵を作り、`bun run tauri build --debug --bundles app --config <JSON>` で2つの版を作る。`productName` は `AppLauncherTest`、`identifier` は `io.github.yamarag.app-launcher.test`、`version` は `0.0.1` と `0.0.2`、`endpoints` は `http://localhost:8123/latest.json`、`pubkey` は使い捨てのもの、`createUpdaterArtifacts` は `true`。`http` を使えるのは `--debug` だけなので、これを付ける
- [ ] **Step 2:** 0.0.2 の `.app.tar.gz` と、その署名を書いた `latest.json` を手元のサーバーで配り、スクラッチパッドに置いた 0.0.1 を開いて「更新する」を押す
- [ ] **Step 3: 確かめる** 「新しい版 0.0.2」が出る → 開き直されて「AppLauncher 0.0.2」と出る。`.app` の `CFBundleShortVersionString` が `0.0.2`。窓が前に出る。動いているのは1つだけ。1バイト変えたファイルでは「更新できませんでした」と出て、0.0.1 のまま
- [ ] **Step 4:** 試験用のアプリを終了し、サーバーを止め、試験用のアプリと `~/Library` の下にできた `io.github.yamarag.app-launcher.test` のフォルダを消す。結果を設計書に書き、コミット `docs: record the trial of the self-update`

### Task 6: 公開鍵

**Files:** Modify `src-tauri/tauri.conf.json`（`plugins.updater.pubkey` だけ）、`src-tauri/src/lib.rs`

持ち主が [#11](https://github.com/yamarag/app-launcher/issues/11) を済ませて、公開鍵を渡してから行う。

- [ ] **Step 1: 失敗するテスト** `lib.rs` に `the_launcher_has_a_key_of_its_own`：`pubkey` を base64 で戻して `minisign_verify::PublicKey::decode` で読める。`CATALOG` のどの `pubkey` とも違う → 空なので落ちる
- [ ] **Step 2:** 渡された公開鍵を書き、通るのを確かめる
- [ ] **Step 3: 準備を読み取って確かめる**（値は読まない）
  ```bash
  gh api repos/yamarag/app-launcher/environments/release/deployment-branch-policies --jq '.branch_policies[] | {name, type}'   # v* / tag だけ
  gh secret list --env release                                                                                                 # 2つの名前
  gh secret list                                                                                                               # リポジトリ全体には、ない
  gh api repos/yamarag/app-launcher/rulesets --jq '.[] | {name, target, enforcement}'                                          # tag / active
  ```
  足りないものがあれば、#11 のどの手順かを持ち主に伝える
- [ ] **Step 4:** コミット `feat: accept only updates signed for the launcher`

### Task 7: 案内と、プルリクエスト

**Files:** Modify `README.md`、`CLAUDE.md`、設計書（食い違いがあれば）

- [ ] **Step 1:** `README.md`
  - 冒頭の「リリースはまだない」と実装計画の行を、今の状態に直す
  - 「入れ方」：Mac と Windows のそれぞれで、[最新のリリース](https://github.com/yamarag/app-launcher/releases/latest)のどのファイルを取り、初めて開くときの警告をどう進めるか。`v0.1.0` を公開するまではリリースがないことと、自分でビルドする方法も残す
  - 「ランチャー自身の更新」と「リリースを出す」（設計書の「リリース」の1〜4）を足す。「リポジトリの中身」の表に `release.yml` を足す
- [ ] **Step 2:** `CLAUDE.md`
  - 見本の `@v1.1.1` を `@v1.2.0` に直し、`release.yml` も同じ版にそろえることを書く
  - 「リリース」の節を足す：版は `src-tauri/Cargo.toml` だけ。タグは持ち主の依頼があってから付け、付け直さない。`createUpdaterArtifacts` を `tauri.conf.json` に書かない。`pubkey` と `endpoints` を変えると、入れてあるランチャーに更新が届かなくなる。`tauri.conf.json` や `Cargo.toml` を変えたら `gh workflow run release.yml --ref <ブランチ>` で練習する（`release.yml` が main に入ってから使える）
- [ ] **Step 3:** 公開した版どうしの更新を確かめるイシューを作る：`v0.1.0` を Mac と Windows に入れておき、次の版を公開したら「更新する」で上がり、開き直され、「避けた版」が残ることを見る。設計書の「持ち主に頼むこと」から示す
- [ ] **Step 4:** コミット `docs: say how to release and update the launcher`。`codex review --base main` を1回行い、指摘を1件ずつ判断する。続けて全体の最終レビュー
- [ ] **Step 5:** `git fetch` して main を取り込む。別のセッションの変更（#2、#5〜#8）とぶつかったら、両方の意図を残す。`README.md` の「手元でのチェック」の全部を走らせる
- [ ] **Step 6:** finishing-a-development-branch で「プッシュしてプルリクエストを作る」を選ぶ。CI、Codex の自動レビュー、コンフリクトまで対応してから報告する。マージは依頼を待つ。`v0.1.0` のタグは付けない
