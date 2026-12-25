# ランチャーの本体 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** display-control を一覧に出し、入れる・更新する・前の版に戻す・開くができるランチャーを、Mac と Windows で動かす。

**Architecture:** 状態は Rust が1つだけ持ち、変わるたびに全体を画面へ送る。手順の判断（`installer.rs`）は OS の操作（`Machine`）から切り離し、作り物で試験する。確認・取得・署名の確かめは `tauri-plugin-updater` に任せ、入れ替えだけを OS ごとに書く。

**Tech Stack:** Tauri 2.13、`tauri-plugin-updater` 2.14、`tauri-plugin-single-instance` 2、React 19、TypeScript、Vite、Tailwind CSS 4、Vitest、Bun

**Spec:** `docs/superpowers/specs/2026-11-30-app-launcher-design.md`（見本は `2026-12-24-app-launcher-mockups.html` の B3）

## 進め方

- この計画は設計書の「作る順番」の1だけ。リリースとランチャー自身の更新は、shared-workflows の共通のワークフローに版が付いてから、別の計画にする
- ブランチは `claude/launcher-design` をそのまま使う。途中でプルリクエストを作らず、Task ごとにコミットしてプッシュし、CI を確かめる
- `../display-control` が、設定ファイルと画面の土台の見本（`git show origin/main:<場所>` で読む）。変更はしない
- 持ち主の display-control を閉じる・入れ替える操作は Task 9 だけで、持ち主がよいと言ってから行う。それまでの本物の試験は CI の中だけで行う

## Global Constraints

- 各アプリは、ランチャーがなくても入れられて更新できるまま。display-control には変更を加えない
- 署名はアプリごとの公開鍵で確かめ、署名の中の版も照らす（`requireSignedVersion: true`）。さらに、更新情報の版が、選んだ版と同じことを見る。合わなければ入れない
- 最新の版は `https://github.com/<リポジトリ>/releases/latest/download/latest.json`、版ごとの情報は `https://github.com/<リポジトリ>/releases/download/v<版>/latest.json`、版の一覧は `https://api.github.com/repos/<リポジトリ>/releases?per_page=10`
- 確認は起動の直後、開いている間は1時間ごと、押したとき。勝手に入れない。同時に入れるのは1つだけ
- 時間の上限：確認30秒、取得10分、Mac の終了待ち10秒、Windows のほかのインストーラー待ち60秒、Windows のインストーラー5分
- Mac では強制終了しない。閉じられなければ何も変えずに止める
- 入れた後は、必ず入っている版を読み直して確かめる
- 識別名 `io.github.yamarag.app-launcher`、`productName` は `AppLauncher`。画面に出す名前も同じ、版の番号は `src-tauri/Cargo.toml` だけに書く（`0.1.0`）
- 文言・色・書体は設計書の「画面」のとおり。画面の文言は日本語。色はテーマの値で持つ
- 通信に使う名前（User-Agent）は `app-launcher`。持ち主の名前やアドレスを入れない
- 先にテストを書く。画面は `bun run test --run`、Rust は `mise exec -- cargo test --manifest-path src-tauri/Cargo.toml`

## Review Focus

- 押した後にアプリが自分で更新していた → 何も入れず、表示だけ新しくなる（Task 4）
- インストーラーは成功と言うが、版が変わっていない → 失敗として出し、閉じたアプリは開き直す（Task 4）
- 不具合で公開が取り下げられ、入っている版の方が新しい → 更新を勧めず、前の版を選べる（Task 2、7）
- ネットワークがない・GitHub の回数の上限に当たる → 入っているアプリは開ける。前に分かった版は消えない（Task 6）
- `/Applications` に同じ名前の別のアプリがある、`.app` の名前が変えてある → 別のアプリを上書きせず、名前を変えたものは見つけて同じ場所で入れ替える（Task 5）

## ファイル

| 場所 | 役目 |
| --- | --- |
| `src-tauri/src/catalog.rs` | 管理対象の一覧（公開鍵、識別名） |
| `src-tauri/src/status.rs` | 入っている版・最新の版・避けた版から、状況を決める |
| `src-tauri/src/avoided.rs` | 避けた版の保存（`settings.json`） |
| `src-tauri/src/releases.rs` | 最新の版と版の一覧の確認、取得と署名の確かめ |
| `src-tauri/src/installer.rs` | 入れる手順と、OS の操作の口（`Machine`） |
| `src-tauri/src/machine/{mod,processes,mac,windows}.rs` | OS の操作 |
| `src-tauri/src/launcher.rs` | 状態、確認の時期、コマンド |
| `src/lib/backend.ts`、`src/lib/describe.ts` | Rust との口、文言とボタンの決め方 |
| `src/components/{AppRow,ConfirmDialog,Footer}.tsx`、`src/App.tsx` | 画面 |

---

### Task 1: Tauri と画面の土台

**Files:** Create `src-tauri/`（`Cargo.toml`、`build.rs`、`tauri.conf.json`、`capabilities/default.json`、`icons/`、`src/{main,lib}.rs`）、`src/{main.tsx,App.tsx,App.test.tsx,styles.css,test/setup.ts}`、`index.html`、`vite.config.ts`、`tsconfig.{app,node}.json`。Modify `package.json`、`tsconfig.json`、`vitest.config.ts`、`eslint.config.js`、`mise.toml`、`.github/workflows/ci.yml`

**Interfaces — Produces:** クレート `app-launcher`、ライブラリ `app_launcher_lib`、`app_launcher_lib::run()`。窓の名前は `main`

- [ ] **Step 1:** 設定ファイルを display-control にそろえる：`tsconfig*.json`、`vite.config.ts`、`vitest.config.ts`、`eslint.config.js`、`package.json` のスクリプト（`dev`・`build`・`typecheck`・`tauri`）と依存。`@fontsource/*` は `@fontsource/biz-udpgothic` だけ、`cn` は入れない。`mise.toml` に `rust = { version = "1.100.1", components = "rustfmt,clippy" }`
- [ ] **Step 2: 失敗するテスト** `src/App.test.tsx`：`render(<App />)` で `screen.getByRole("main")` がある → `bun run test --run src/App.test.tsx` が落ちる
- [ ] **Step 3:** 一時フォルダの `bun create tauri-app`（React・TypeScript・Bun）から `src-tauri/` を取り込み、次に直す
  - `tauri.conf.json`：`productName`・`identifier`・`build` は上の制約と display-control のとおり。窓は `{ label: "main", title: "AppLauncher", width: 700, height: 240, resizable: false, center: true }`。`csp`・`devCsp` は display-control と同じ。`bundle` は `targets: "all"`、`macOS.signingIdentity: "-"`、`windows.nsis.languages: ["Japanese"]`。`plugins.updater` は `{ "endpoints": [], "requireSignedVersion": true, "pubkey": "" }`（アプリごとに上書きする。ランチャー自身の鍵は次の計画で入れる）
  - `Cargo.toml`：`version = "0.1.0"`、`edition = "2024"`。依存は `tauri` 2.13、`tauri-plugin-updater` 2、`tauri-plugin-single-instance` 2、`serde`、`serde_json`、`semver` 1（`serde`）、`url` 2、`sysinfo` 0.40、`tempfile` 3、`reqwest` 0.13（`default-features = false`、`json`・`rustls-no-provider`）、`rustls` 0.23（`ring`）。Mac だけ `tar` 0.4、`flate2` 1、`plist` 1、`libc`、`objc2-app-kit` 0.3。Windows だけ `winreg` 0.56、`windows-sys` 0.61（`Win32_Storage_FileSystem`）
  - `capabilities/default.json`：窓 `main` に `core:event:allow-listen`、`core:event:allow-unlisten`、`core:window:allow-set-size`
  - `lib.rs`：`single-instance` を最初のプラグインにし、2つ目が開かれたら `main` を `show`・`set_focus` する。続けて `updater`
- [ ] **Step 4:** `src/styles.css` に、設計書の「見た目」の色を `--bg`・`--ink`・`--soft`・`--line`・`--control`・`--go`・`--on-go` として、ライトと `prefers-color-scheme: dark` で持たせ、Tailwind の `@theme inline` に渡す。書体は BIZ UDPGothic の 400・700
- [ ] **Step 5:** `ci.yml` に、`rust` を display-control と同じ3つの OS で足す（`@v1.1.1`）。`windows-installer` のジョブ（`workflow_dispatch` のときだけ）と、手で動かした回を分ける `concurrency` も同じ形で足す
- [ ] **Step 6: 確かめる** 次が全部通る。`bun run tauri dev` で窓が開き、もう1つ起動しても窓は増えない
  ```bash
  bun run lint && bun run typecheck && bun run test --run && bun run build
  mise exec -- cargo fmt --manifest-path src-tauri/Cargo.toml --check
  mise exec -- cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
  mise exec -- cargo test --manifest-path src-tauri/Cargo.toml
  ```
- [ ] **Step 7:** `CLAUDE.md` の冒頭とテストの表に、画面の技術と Rust を書く。コミット `feat: add the Tauri app and its window`、プッシュして CI の全ジョブが通るのを確かめる

### Task 2: 管理対象の一覧と、状況の決め方

**Files:** Create `src-tauri/src/{catalog,status,avoided}.rs`。Modify `src-tauri/src/lib.rs`

**Interfaces — Produces:**

```rust
// catalog.rs
pub struct ManagedApp { pub id: &'static str, pub name: &'static str, pub repo: &'static str,
                        pub pubkey: &'static str, pub mac: MacApp, pub windows: WindowsApp }
pub struct MacApp { pub bundle_id: &'static str, pub bundle_name: &'static str }
pub struct WindowsApp { pub uninstall_key: &'static str, pub exe_name: &'static str }
pub static CATALOG: &[ManagedApp];
pub fn find(id: &str) -> Option<&'static ManagedApp>;
impl ManagedApp { pub fn latest_url(&self) -> Url; pub fn version_url(&self, version: &Version) -> Url; pub fn releases_url(&self) -> Url }
// status.rs
pub enum Latest { Unknown, Unsupported, Known(Version) }
pub enum Situation { NotInstalled, UpdateAvailable, Latest, HeldBack, NewerThanLatest, Unsupported, Unknown } // camelCase で画面へ
pub fn situation(installed: Option<&Version>, latest: &Latest, avoided: Option<&Version>) -> Situation;
// avoided.rs — {"avoided": {"display-control": "0.2.0"}}
pub struct Avoided { /* path と BTreeMap<String, Version> */ }
impl Avoided { pub fn load(path: PathBuf) -> Self; pub fn get(&self, id: &str) -> Option<&Version>;
               pub fn set(&mut self, id: &str, version: Option<Version>) -> io::Result<()> }
```

- [ ] **Step 1: 失敗するテスト**
  - `the_catalog_knows_display_control`：`latest_url()` が `https://github.com/yamarag/display-control/releases/latest/download/latest.json`、`version_url(0.1.1)` が `…/releases/download/v0.1.1/latest.json`、`releases_url()` が `https://api.github.com/repos/yamarag/display-control/releases?per_page=10`
  - `every_public_key_can_be_read`：全部の `pubkey` を base64 で戻すと、2行目が `RW` で始まる。`id` に重なりがない
  - `situation` の表（入っている版／最新／避けた版 → 状況）：

    | 入っている | 最新 | 避けた | 状況 |
    | --- | --- | --- | --- |
    | なし | 0.2.0 | なし | `NotInstalled` |
    | 0.1.1 | 0.2.0 | なし | `UpdateAvailable` |
    | 0.2.0 | 0.2.0 | 0.2.0 | `Latest` |
    | 0.1.1 | 0.2.0 | 0.2.0 | `HeldBack` |
    | 0.1.1 | 0.3.0 | 0.2.0 | `UpdateAvailable` |
    | 0.1.1 | 0.1.2 | 0.2.0 | `UpdateAvailable`（避けた版が取り下げられ、直した版が出た） |
    | 0.2.0 | 0.1.1 | なし | `NewerThanLatest` |
    | 0.9.0 | 0.10.0 | なし | `UpdateAvailable` |
    | 0.1.1 か なし | `Unsupported` | なし | `Unsupported` |
    | 0.1.1 か なし | `Unknown` | なし | `Unknown` |

  - `avoided_survives_a_restart`：`set` して `load` し直すと同じ。`set(id, None)` で消える
  - `a_broken_file_means_nothing_is_avoided`：中身が `{` のファイルと、ないファイルで `get` が `None`
- [ ] **Step 2:** 落ちるのを確かめる → 実装する。`pubkey` は display-control の `src-tauri/tauri.conf.json` から写す。`Avoided::set` は、同じフォルダの一時ファイルに書いてから置き換える
- [ ] **Step 3:** テストが通るのを確かめ、コミット `feat: add the catalog and decide what each app needs`

### Task 3: 確認と取得

**Files:** Create `src-tauri/src/releases.rs`、`src-tauri/tests/fixtures/`（試験用の鍵で署名した小さなファイルと公開鍵、`latest.json` の見本）。Modify `src-tauri/Cargo.toml`（dev: `tauri` の `test`）

**Interfaces:**
- Consumes: `ManagedApp`、`Latest`
- Produces:

```rust
pub enum FetchProblem { Unreachable, Unsupported, BadSignature }
pub async fn latest(app: &AppHandle<R>, managed: &ManagedApp) -> Result<Latest, FetchProblem>; // Unsupported は Ok(Latest::Unsupported)
/// 新しい順。この PC 向けのファイルがある版だけ。`known` は、起動している間に分かった版ごとの答え
pub async fn versions(app: &AppHandle<R>, managed: &ManagedApp, known: &Mutex<BTreeMap<Version, bool>>) -> Result<Vec<Version>, FetchProblem>;
pub async fn download(app: &AppHandle<R>, managed: &ManagedApp, version: &Version, progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, FetchProblem>;
fn release_versions(body: &[GithubRelease]) -> Vec<Version>;   // 純粋な部分
fn fetch_problem(error: &tauri_plugin_updater::Error) -> FetchProblem;
```

- [ ] **Step 1: 失敗するテスト**
  - `drafts_and_prereleases_are_left_out`：`v0.3.0`（下書き）・`v0.2.1`（試験版）・`v0.10.0`・`v0.2.0`・`nightly` から `[0.10.0, 0.2.0]`
  - `a_file_for_another_computer_is_not_offered`：`TargetsNotFound` → `Unsupported`
  - `a_changed_file_is_refused`：手元の HTTP サーバー（標準の `TcpListener`、テストの中で立てる）から、1バイト変えたファイルを配ると `BadSignature`
  - `another_apps_key_is_refused`：別の公開鍵では `BadSignature`
  - `an_old_file_with_a_new_number_is_refused`：署名の中が `0.1.0` のファイルを `0.2.0` と言うと `BadSignature`
  - `the_real_file_is_returned`：正しいものは中身がそのまま返り、`progress` の最後の合計が長さと同じ
  - `an_unreachable_server_is_told_apart`：閉じたポートで `Unreachable`
- [ ] **Step 2:** 落ちるのを確かめる → 実装する
  - `updater_builder().endpoints(..).pubkey(..).version_comparator(|_, _| true).timeout(30秒)` で `check()` し、返った `Update` の `version` が、求めた版と同じことも見る（違えば `BadSignature`）。取得は `timeout = 10分` にして `download`。`install` は呼ばない
  - 試験で手元のサーバーを使えるように、URL の作り方（`ManagedApp` の3つ）を差し替えられる引数にする。`http` を許すのは試験だけ
  - 版の一覧は `reqwest` で読む。ヘッダーは `User-Agent: app-launcher` と `Accept: application/vnd.github+json`。使う前に `rustls` の `ring` を既定にする（プラグインと同じやり方）
- [ ] **Step 3:** テストが通るのを確かめ、コミット `feat: look up releases and download verified files`

### Task 4: 入れる手順

**Files:** Create `src-tauri/src/installer.rs`

**Interfaces — Produces:**

```rust
pub struct Installed { pub version: Version, pub path: PathBuf } // Mac は .app、Windows は実行ファイル
pub enum InstallProblem { CloseFailed, NotAllowed, PlaceFailed } // NotAllowed は macOS に止められたとき
pub enum Outcome { Placed, ChangedMeanwhile }
pub enum Closing { Closed, ByInstaller, Refused } // ByInstaller は、入れ替えるときにインストーラーが閉じる
pub trait Machine: Send + Sync {
    type Prepared: Send;
    fn installed(&self, app: &ManagedApp) -> Option<Installed>;
    fn prepare(&self, app: &ManagedApp, version: &Version, package: &[u8]) -> Result<Self::Prepared, InstallProblem>;
    /// アプリ側のインストーラーが動いていれば待つ。待ちきれなければ false。Mac はいつも true
    fn wait_for_other_installer(&self, app: &ManagedApp) -> bool;
    fn is_running(&self, installed: &Installed) -> bool;
    /// Mac は終了を頼んで待つ。Windows は何もせずに ByInstaller
    fn close(&self, installed: &Installed) -> Closing;
    fn place(&self, app: &ManagedApp, installed: Option<&Installed>, prepared: Self::Prepared) -> Result<(), InstallProblem>;
    fn open(&self, installed: &Installed, in_background: bool) -> io::Result<()>;
}
/// `from` は、押したときに入っていた版
pub fn install<M: Machine>(machine: &M, app: &ManagedApp, from: Option<&Version>, version: &Version, package: &[u8]) -> Result<Outcome, InstallProblem>;
```

- [ ] **Step 1: 失敗するテスト**（呼ばれた順を記録する作り物の `Machine` で）
  - `a_running_app_is_closed_replaced_and_opened_again`：順が `prepare, wait, installed, is_running, close, installed, is_running, place, installed, open(background)`、結果は `Placed`
  - `an_app_that_was_not_running_stays_closed`：`close` も `open` も呼ばない
  - `a_new_app_is_placed_without_closing_anything`：`from` が `None`
  - `nothing_is_closed_when_the_file_is_not_usable`：`prepare` が失敗 → `PlaceFailed`、`close` を呼ばない
  - `an_app_that_updated_itself_is_left_alone`：`from` が 0.1.1 で、読むと 0.2.0 → `ChangedMeanwhile`、`close` も `place` も呼ばない
  - `an_update_that_finished_while_closing_is_kept`：`close` の後に読むと 0.2.0 で、動いていない → `place` を呼ばず、`open` して `ChangedMeanwhile`
  - `an_app_that_comes_back_is_not_replaced`：`close` の後、版は同じでまた動いている → `CloseFailed`、`place` を呼ばない
  - `an_app_that_does_not_close_is_left_alone`：`close` が `Refused` → `CloseFailed`、`place` を呼ばない
  - `an_app_its_installer_closes_is_replaced_while_running`：`close` が `ByInstaller` で、まだ動いている → 版だけを読み直して `place` に進み、`open` して `Placed`
  - `an_app_that_is_still_running_is_not_opened_twice`：`ByInstaller` で `place` が失敗し、アプリは動いたまま → `PlaceFailed`、`open` を呼ばない
  - `an_installer_that_changes_nothing_is_a_failure`：`place` は成功、読むと 0.1.1 のまま → `PlaceFailed`、動いていなければ `open` する
  - `a_failed_replacement_opens_the_app_again`：`place` が `PlaceFailed` と `NotAllowed` のどちらで失敗しても、その理由を返し、`open` する
  - `another_installer_that_never_ends_stops_here`：`wait` が false → `PlaceFailed`、`close` を呼ばない
- [ ] **Step 2:** 落ちるのを確かめる → 実装する。`open` の失敗は結果を変えない（標準エラーに出す）
- [ ] **Step 3:** テストが通るのを確かめ、コミット `feat: decide the steps of an install`

### Task 5: OS の操作

**Files:** Create `src-tauri/src/machine/{mod,processes,mac,windows}.rs`、`src-tauri/tests/real_install.rs`

**Interfaces:**
- Consumes: `Machine`、`installer::install`、`CATALOG`
- Produces: `pub struct ThisMachine`（`impl Machine`、`ThisMachine::new()`）。Linux では、何も入っておらず、入れるのは必ず失敗する形にする（CI のビルドのため）
- `processes.rs`：`pub fn pids_of(exe: &Path) -> Vec<u32>`、`pub fn is_any_running(name: impl Fn(&str) -> bool) -> bool`（`sysinfo`）

- [ ] **Step 1: 失敗するテスト（Mac、一時フォルダを `/Applications` の代わりに渡す）** `MacMachine::in_folder(PathBuf)` で場所を替えられるようにする
  - `finds_the_app_even_when_renamed`、`ignores_apps_with_another_identifier`、`prefers_the_usual_name`、`ignores_a_broken_info_plist`
  - `replaces_the_app_where_it_was_found`：名前を変えた `.app` が、同じ名前のまま新しい版になる。一時フォルダに何も残らない
  - `does_not_overwrite_another_app_with_the_same_name`：`PlaceFailed` で、元の中身が残る
  - `refuses_a_package_with_another_identifier_or_version`、`refuses_a_package_with_two_apps`、`refuses_a_package_that_escapes_its_folder`（`../` を含む tar）：どれも `prepare` が失敗
- [ ] **Step 2: 実装する（Mac）**
  - `prepare`：`tar`・`flate2` で展開。場所は、`/Applications` と同じボリュームなら一時フォルダ、違えば `/Applications` の中の一時フォルダ
  - `place`：入っていれば `renamex_np` の `RENAME_SWAP`、なければ `RENAME_EXCL`。`PermissionDenied` なら `NotAllowed`、ほかは `PlaceFailed`。管理者のパスワードは求めない
  - `close`：`.app` の中の実行ファイル（`CFBundleExecutable`）の `pids_of` を、`NSRunningApplication::runningApplicationWithProcessIdentifier` で引いて `terminate()`。その後 0.1秒ごとに `pids_of` を見て、10秒で諦める
  - `open`：`/usr/bin/open`、裏で開くときは `-g`
- [ ] **Step 3: 失敗するテスト（Windows）**
  - `the_quotes_around_the_folder_are_removed`：`"C:\a b"` → `C:\a b`、引用符がなければそのまま
  - `reads_the_version_of_a_program`：`%SystemRoot%\System32\notepad.exe` の版が読める。ないファイルは `None`
  - `arguments_depend_on_whether_it_is_installed`：入っていなければ `["/S"]`、入っていれば `["/S", "/UPDATE"]`
  - `knows_the_apps_own_installer`：`ディスプレイ切り替え-0.2.0-installer.exe` は当たり、`display-control_0.2.0_x64-setup.exe` と `別のアプリ-0.2.0-installer.exe` は外れ
- [ ] **Step 4: 実装する（Windows）**
  - `installed`：`winreg` で設計書の登録を読み、実行ファイルの `VS_FIXEDFILEINFO`（`GetFileVersionInfoW`・`VerQueryValueW`）の先頭3つを版にする
  - `prepare`：一時フォルダに `<表示名>-<版>-installer.exe` として書く（時間切れの後にもう一度押したとき、残っているインストーラーを `wait_for_other_installer` が待てるように、アプリ自身の更新と同じ形の名前にする）。`place`：`std::process::Command` で動かし、0.2秒ごとに終わりを見て5分で諦める（諦めても、インストーラーは止めない）。終わりの番号が 0 でなければ `PlaceFailed`
  - `open`：実行ファイルを、そのフォルダを作業フォルダにして動かす。待たない。そのアプリのインストーラーがまだ動いていれば、開かずにエラーを返す（入れ替えの途中のファイルを開かない）
- [ ] **Step 5: 本物の試験** `tests/real_install.rs`：環境変数 `GITHUB_ACTIONS` が `true` でなければ、何もせずに終わる。公開されている display-control を使い、取得と署名の確かめは Task 3 の `releases::download` で行う
  - Mac：0.1.1 を入れる → 開く → 0.2.0 にする（動いているので閉じて開き直す）→ 0.1.1 に戻す。それぞれ `installed` の版と、`is_running` が期待どおり
  - Windows：0.2.0 を入れる → 開く → もう一度 0.2.0 を `place` する（`/S /UPDATE`）→ 版が 0.2.0 のまま、閉じられている
- [ ] **Step 6: Windows で更新と、前の版へ戻す試験** `ci.yml` の `windows-installer` のジョブ（手で動かしたときだけ）に足す。`bun run tauri build --bundles nsis --config <JSON>` で、`productName` が `AppLauncherTest`、識別名が `io.github.yamarag.app-launcher.test`、版が `0.0.1` と `0.0.2` の2つを作り、場所を環境変数 `TEST_INSTALLERS` で `real_install.rs` に渡す。0.0.1 を入れる → 開く → 0.0.2 にする → 0.0.1 に戻す。それぞれ版が合い、`installer::install` が開き直している。環境変数がなければ、この試験は何もしない
- [ ] **Step 7:** 手元のテストが通るのを確かめ、コミット `feat: install and replace apps on macOS and Windows`。プッシュして、CI の Mac と Windows で本物の試験が**動いて**通ったことを、ログの出力（入れた版）で確かめる。`gh workflow run ci.yml --ref claude/launcher-design` で、Step 6 も通す

### Task 6: 状態とコマンド

**Files:** Create `src-tauri/src/launcher.rs`。Modify `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: Task 2〜5 の全部
- Produces（画面へ。JSON は camelCase）：

```rust
pub struct LauncherState { pub apps: Vec<AppState>, pub version: String, pub checked_at: Option<u64>, pub checking: bool } // checked_at は 1970年からのミリ秒
pub struct AppState { pub id: String, pub name: String, pub installed: Option<String>, pub latest: Option<String>,
    pub versions: Vec<String>,      // 選べる版。新しい順
    pub versions_failed: bool, pub situation: Situation, pub job: Option<Job>, pub problem: Option<Problem>,
    pub tried: Option<String> }     // 失敗したときに入れようとした版
#[serde(tag = "kind")] pub enum Job { Downloading { percent: Option<u8> }, Placing }
pub enum Problem { CheckFailed, DownloadFailed, BadSignature, CloseFailed, NotAllowed, PlaceFailed, OpenFailed }
pub struct Book { /* 純粋な状態。時計・通信・OS を持たない */ }
pub fn is_due(last_check: Option<SystemTime>, now: SystemTime) -> bool; // 1時間
```

コマンド：`get_state() -> LauncherState`、`check_now()`、`install_version(id, version)`、`open_app(id)`、`refresh_installed()`。状態が変わるたびに `state-changed`（中身は `LauncherState`）。取得の進み具合は、数字が変わったときだけ送る

- [ ] **Step 1: 失敗するテスト（`Book`）**
  - `one_install_at_a_time`：進んでいる間、別のアプリの `begin_install` も false
  - `a_version_that_is_not_offered_cannot_be_installed`：`versions` にない版は false
  - `a_failed_check_keeps_what_was_known`：最新 0.2.0 の後に失敗しても `latest` は 0.2.0。自動の失敗は `problem` を変えず、押したときの失敗は `CheckFailed`
  - `a_first_failed_check_is_told`：一度も分かっていなければ、`situation` が `Unknown`
  - `only_the_latest_is_offered_when_the_list_fails`：`versions == ["0.2.0"]`、`versions_failed`。前に読めた一覧があれば、それを残す
  - `the_installed_version_can_always_be_picked`：一覧にない 0.0.9 が入っていれば、`versions` の正しい位置に入る
  - `an_older_version_avoids_the_latest`：最新が 0.2.0 のとき、0.2.0 から 0.1.1 へ戻す、何もないところに 0.1.1 を入れる、0.1.0 から 0.1.1 に上げる、のどれでも、入れ終えると避けた版が 0.2.0、`situation` は `HeldBack`。失敗したときは避けた版を変えない
  - `reaching_the_latest_forgets_what_was_avoided`：その後 0.2.0 が入ると（ランチャーでもアプリ自身でも）、避けた版は消える
  - `a_problem_goes_away_when_trying_again`：`begin_install` で `problem` と `tried` が消える。`ChangedMeanwhile` でも `problem` は出ない
  - `checks_every_hour`：`None` → true、59分 → false、60分 → true、時計が戻って未来 → true
  - `the_state_has_the_shape_the_window_expects`：`get_state` の JSON 全体を1つ書いて比べる
- [ ] **Step 2:** 落ちるのを確かめる → 実装する。入れる仕事は専用のスレッドで行い、主スレッドを待たせない。確認の仕事は1分ごとに `is_due` を見る。`Placing` の間は、窓の `CloseRequested` と `RunEvent::ExitRequested` を止める。Mac の ⌘Q やログアウトは `ExitRequested` を通らないので、`RunEvent::Exit` で、入れ替えが終わるのを60秒まで待つ
- [ ] **Step 3:** テストが通るのを確かめ、コミット `feat: keep the state and run installs`

### Task 7: 一覧の画面

**Files:** Create `src/lib/{backend,describe}.ts`、`src/lib/describe.test.ts`、`src/components/{AppRow,Footer}.tsx`、`src/test/fakeBackend.ts`、`src/assets/apps/display-control.svg`。Modify `src/App.tsx`、`src/App.test.tsx`

**Interfaces:**
- Consumes: Task 6 の JSON とコマンド
- Produces:

```ts
export interface Backend { getState(): Promise<LauncherState>; checkNow(): Promise<void>; installVersion(id: string, version: string): Promise<void>;
  openApp(id: string): Promise<void>; refreshInstalled(): Promise<void>; onStateChanged(cb: (s: LauncherState) => void): () => void }
export function describe(app: AppState, checking: boolean): string;               // 状態の文
export function initialVersion(app: AppState): string | null;                     // 選ぶ欄の初め
export function action(app: AppState, picked: string | null): "install" | "update" | "goBack" | "retry" | null;
export const ACTION_LABELS = { install: "入れる", update: "更新する", goBack: "この版に戻す", retry: "もう一度" };
```

- [ ] **Step 1: 失敗するテスト** `describe.test.ts`：設計書の「画面」の2つの表の全行を、文・選ぶ欄の初め・ボタンで確かめる。加えて
  - `NewerThanLatest` →「0.2.0 が入っています。公開されている最新は 0.1.1」、初めは 0.2.0
  - `Unknown` で入っている →「0.1.1 が入っています。最新の版を確かめられませんでした」、入っていない →「最新の版を確かめられませんでした」
  - `Unknown` で確かめている途中（`checking`）は、同じ文の後ろが「最新の版を確かめています…」になる
  - 0.9.0 が入っていて 0.10.0 を選ぶと `update`（文字の順で比べない）
  - 失敗の後に別の版を選ぶと、`retry` ではなく、その版に合うボタンになる
- [ ] **Step 2: 失敗するテスト** `App.test.tsx`（`fakeBackend` で）
  - 「更新する」を押すと `installVersion("display-control", "0.2.0")`。取得中は、選ぶ欄と「開く」と、ほかの行の主なボタンが押せない
  - 版を選んだ後に `state-changed` が届いても、選んだ版が残る。入れ終わると、初めの版に戻る
  - 窓に `focus` が来ると `refreshInstalled` を呼ぶ
  - 「今すぐ確かめる」で `checkNow`、`checking` の間は「確かめています…」で押せない
  - `versionsFailed` のとき、選ぶ欄の最後に、選べない「前の版を読めませんでした」がある
- [ ] **Step 3:** 落ちるのを確かめる → 実装する。選ぶ欄は `<select>`（名前は「ディスプレイ切り替えの版」）、最新の版には「（最新）」を付ける。出さないボタンの場所は空けておく。状態の文は `aria-live="polite"` で、割合は読み上げから外す。版の比べ方は `major.minor.patch` の数字
- [ ] **Step 4:** テストが通るのを確かめ、コミット `feat: show the apps and their versions`

### Task 8: 戻す確認と、窓の仕上げ

**Files:** Create `src/components/ConfirmDialog.tsx`、`src/lib/fitWindow.ts`、`src/lib/fitWindow.test.ts`、`src-tauri/icons/`（ランチャーの絵）。Modify `src/App.tsx`、`src/App.test.tsx`、`src/main.tsx`、`DESIGN.md`

- [ ] **Step 1: 失敗するテスト** `App.test.tsx`
  - 「この版に戻す」を押すと、設計書の「前の版に戻す」の文言で確認が出て、まだ `installVersion` を呼ばない。「戻す」で呼び、「やめる」と Esc では呼ばない。閉じると、押したボタンに戻る
  - 「更新する」では確認を出さない。戻すのに失敗した後の「もう一度」では出す（ボタンの名前ではなく、版の比べ方で決める）
- [ ] **Step 2:** 落ちるのを確かめる → `<dialog>` の `showModal()` で作る。初めに選ばれているのは「やめる」
- [ ] **Step 3:** `fitWindow` を display-control から写し、幅 700px、高さは中身に合わせて画面の8割まで。超えたら一覧の中だけを送る。確認が出ている間は、窓を 260px より低くしない
- [ ] **Step 4:** ランチャーの絵を作り（見本の色 `#00735c` の角丸に、白い一覧の3行）、`bun run tauri icon` で書き出す
- [ ] **Step 5: 目で確かめる** `Backend` を作り物に替えた開発用の表示（`?preview=<状態>`、開発中だけ）で、設計書の表の全部の状態を、ライトとダークの両方で撮り、見本と比べる。1本・3本・8本で崩れない。キーボードだけで全部押せて、選んでいる場所が見える
- [ ] **Step 6:** 決まりを `DESIGN.md` の「このアプリの決まり」に書く。コミット `feat: confirm going back and fit the window`

### Task 9: 通しの確認と、プルリクエスト

**Files:** Modify `README.md`、`CLAUDE.md`、`AGENTS.md`、設計書（確かめた結果）

- [ ] **Step 1:** `README.md` に、使い方・入れ方（リリースはまだない）・手元で動かす・チェックを書き、「雛形から作った後にやること」を消す。`CLAUDE.md` に、本物の試験は CI だけで動くこと、管理対象の足し方、公開鍵の出どころを書く。`AGENTS.md` の観点に「署名か版の確かめを通らずに入れる道ができる変更」「ほかのアプリの `.app` や登録を、識別名を確かめずに変える変更」を足す
- [ ] **Step 2:** 持ち主に、動いている display-control を閉じて入れ替えてよいかを聞く。よければ、`bun run tauri build --bundles app` で作ったランチャーで、0.1.1 → 0.2.0 → 0.1.1 → 0.2.0 と入れ替え、設定（ショートカット）が残ること、メニューバーに戻ること、OS の警告が出ないことを確かめる。結果を設計書に書く
- [ ] **Step 3:** Windows での確認をイシューにする：`gh workflow run ci.yml --ref claude/launcher-design` で作ったインストーラーで入れ、display-control 0.2.0 が「最新です」と出る、開ける、アンインストールしてから「入れる」で入る。次の版が出たら更新も確かめる
- [ ] **Step 4:** `codex review --base main` を1回行い、指摘を1件ずつ判断する。続けて全体の最終レビュー
- [ ] **Step 5:** 全部のチェックを走らせ、finishing-a-development-branch で「プッシュしてプルリクエストを作る」を選ぶ。CI、Codex の自動レビュー、コンフリクトまで対応してから報告する。マージは依頼を待つ
