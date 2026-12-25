import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { StrictMode } from "react";
import App from "./App";
import type { LauncherState, OwnState } from "./lib/backend";
import { appState, fakeBackend, launcherState, ownState } from "./test/fakeBackend";

const NAME = "ディスプレイ切り替え";
const other = appState({ id: "other", name: "ほかのアプリ" });
const two = launcherState({ apps: [appState(), other] });

async function open(state: LauncherState = launcherState()) {
  const fake = fakeBackend(state);
  const view = render(<App backend={fake.backend} />);
  await act(async () => {});
  return { ...fake, view };
}

const row = (name = NAME) => within(screen.getByRole("listitem", { name }));
const field = (name = NAME) => row(name).getByRole("combobox", { name: `${name}の版` });
const button = (label: string, name = NAME) => row(name).getByRole("button", { name: label });
const pick = (version: string) => fireEvent.change(field(), { target: { value: version } });
const press = (element: HTMLElement) => act(async () => void fireEvent.click(element));
const dialog = <T extends HTMLElement = HTMLElement>() => screen.queryByRole<T>("dialog");
const dialogButton = (label: string) => within(dialog()!).getByRole("button", { name: label });
/** 選んでいる版へ戻すのを、確認まで通して始める */
const goBack = async () => {
  await press(button("この版に戻す"));
  await press(dialogButton("戻す"));
};
const downloading = (percent: number | null) =>
  launcherState({
    apps: [appState({ job: { kind: "downloading", percent } }), other],
  });

it("状態が届くまでは、行もエラーも出さない", () => {
  const { backend } = fakeBackend();
  backend.getState.mockReturnValue(new Promise(() => {}));
  render(<App backend={backend} />);
  expect(screen.getByRole("main")).toBeInTheDocument();
  expect(screen.queryByRole("listitem")).not.toBeInTheDocument();
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
});

it("アプリを1行ずつ、登録の順に出す", async () => {
  await open(two);
  expect(screen.getByRole("heading", { level: 1, name: "AppLauncher" })).toBeInTheDocument();
  expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual([
    NAME,
    "ほかのアプリ",
  ]);
  expect(row().getByText("0.1.1 が入っています。新しい版は 0.2.0")).toHaveAttribute(
    "aria-live",
    "polite",
  );
  expect(field()).toHaveValue("0.2.0");
  expect(row().getByRole("option", { name: "0.2.0（最新）" })).toBeInTheDocument();
  expect(button("更新する")).toBeInTheDocument();
  expect(button("開く")).toBeInTheDocument();
});

it("先に受け取り始めてから状態を聞き、後から届いた古い返事は使わない", async () => {
  const { backend, send } = fakeBackend();
  let reply!: (state: LauncherState) => void;
  backend.getState.mockReturnValue(new Promise((resolve) => (reply = resolve)));
  render(<App backend={backend} />);
  expect(backend.onStateChanged.mock.invocationCallOrder[0]).toBeLessThan(
    backend.getState.mock.invocationCallOrder[0],
  );
  act(() => send(launcherState({ version: "9.9.9" })));
  await act(async () => reply(launcherState()));
  expect(screen.getByText("AppLauncher 9.9.9")).toBeInTheDocument();
});

it("閉じるときは、受け取るのをやめる", async () => {
  const fake = fakeBackend();
  const { unmount } = render(
    <StrictMode>
      <App backend={fake.backend} />
    </StrictMode>,
  );
  await act(async () => {});
  expect(fake.listeners.size).toBe(1);
  unmount();
  expect(fake.listeners.size).toBe(0);
});

it("「更新する」で、選んでいる版を入れる", async () => {
  const { backend } = await open();
  await press(button("更新する"));
  expect(dialog()).not.toBeInTheDocument();
  expect(backend.installVersion).toHaveBeenCalledExactlyOnceWith(
    "display-control",
    "0.2.0",
    "0.1.1",
  );
});

it("「この版に戻す」は、確認してから入れる", async () => {
  const { backend, send } = await open();
  pick("0.1.0");
  const pressed = button("この版に戻す");
  await press(pressed);
  expect(dialog()).toHaveAccessibleName(`${NAME} 0.1.0 に戻しますか？`);
  expect(dialog()).toHaveAccessibleDescription(
    "新しい版で変わった設定やデータを、前の版が読めないことがあります。",
  );
  expect(within(dialog()!).getByText("0.1.0 に戻しますか？")).toBeInTheDocument();
  expect(dialogButton("やめる")).toHaveFocus();
  expect(backend.installVersion).not.toHaveBeenCalled();

  await press(dialogButton("戻す"));
  expect(dialog()).not.toBeInTheDocument();
  expect(backend.installVersion).toHaveBeenCalledExactlyOnceWith(
    "display-control",
    "0.1.0",
    "0.1.1",
  );
  expect(field()).toHaveValue("0.1.0");
  expect(pressed).toHaveFocus();
  // ボタンは入れ始めると消えるので、行に移る
  act(() => send(downloading(null)));
  expect(screen.getByRole("listitem", { name: NAME })).toHaveFocus();
});

it.each([
  ["「やめる」", () => press(dialogButton("やめる"))],
  ["Esc", () => act(async () => void fireEvent(dialog()!, new Event("cancel")))],
  ["ブラウザが閉じた知らせ", () => act(async () => dialog<HTMLDialogElement>()!.close())],
])("%s では入れず、押したボタンに戻る", async (_, cancel) => {
  const { backend } = await open();
  pick("0.1.0");
  const pressed = button("この版に戻す");
  await press(pressed);
  await cancel();
  expect(dialog()).not.toBeInTheDocument();
  expect(backend.installVersion).not.toHaveBeenCalled();
  expect(pressed).toHaveFocus();
});

it("開発中の二重の実行でも、確認はすぐに閉じない", async () => {
  const fake = fakeBackend();
  render(
    <StrictMode>
      <App backend={fake.backend} />
    </StrictMode>,
  );
  await act(async () => {});
  pick("0.1.0");
  await press(button("この版に戻す"));
  expect(dialog()).toBeInTheDocument();
});

it("確認の外を押しても、閉じない", async () => {
  await open();
  pick("0.1.0");
  await press(button("この版に戻す"));
  await press(dialog()!);
  expect(dialog()).toBeInTheDocument();
});

it("戻すのに失敗した後の「もう一度」でも、確認する", async () => {
  const failed = appState({ problem: "downloadFailed", tried: "0.1.0" });
  const { backend } = await open(launcherState({ apps: [failed] }));
  await press(button("もう一度"));
  expect(backend.installVersion).not.toHaveBeenCalled();
  await press(dialogButton("戻す"));
  expect(backend.installVersion).toHaveBeenCalledExactlyOnceWith(
    "display-control",
    "0.1.0",
    "0.1.1",
  );
});

it("更新に失敗した後の「もう一度」と、「入れる」では、確認しない", async () => {
  const failed = appState({ problem: "downloadFailed", tried: "0.2.0" });
  const missing = appState({
    id: "other",
    name: "ほかのアプリ",
    installed: null,
    situation: "notInstalled",
  });
  const { backend } = await open(launcherState({ apps: [failed, missing] }));
  await press(button("もう一度"));
  fireEvent.change(field("ほかのアプリ"), { target: { value: "0.1.0" } });
  await press(button("入れる", "ほかのアプリ"));
  expect(dialog()).not.toBeInTheDocument();
  expect(backend.installVersion.mock.calls).toEqual([
    ["display-control", "0.2.0", "0.1.1"],
    ["other", "0.1.0", null],
  ]);
});

it.each([
  ["入っている版が変わった", launcherState({ apps: [appState({ installed: "0.2.0" }), other] })],
  [
    "その版が選べなくなった",
    launcherState({ apps: [appState({ versions: ["0.2.0", "0.1.1"] }), other] }),
  ],
  [
    "この PC 向けの版がなくなった",
    launcherState({ apps: [appState({ situation: "unsupported" }), other] }),
  ],
  [
    "ほかのアプリを入れ始めた",
    launcherState({
      apps: [appState(), appState({ ...other, job: { kind: "downloading", percent: 0 } })],
    }),
  ],
])("%sら、確認は入れずに閉じて、後でまた出ることもない", async (_, next) => {
  const { backend, send } = await open(two);
  pick("0.1.0");
  await press(button("この版に戻す"));
  await act(async () => send(next));
  expect(dialog()).not.toBeInTheDocument();
  act(() => send(two));
  expect(dialog()).not.toBeInTheDocument();
  expect(backend.installVersion).not.toHaveBeenCalled();
});

it("確認を閉じたときにボタンがなくなっていれば、行に移る", async () => {
  const { send } = await open();
  pick("0.1.0");
  await press(button("この版に戻す"));
  const gone = appState({ installed: "0.1.0", situation: "heldBack" });
  await act(async () => send(launcherState({ apps: [gone] })));
  expect(screen.getByRole("listitem", { name: NAME })).toHaveFocus();
});

it("確認が出ている間は、窓を 260px より低くしない", async () => {
  await open();
  const content = screen.getByRole("main").parentElement!;
  expect(content).not.toHaveClass("min-h-[260px]");
  pick("0.1.0");
  await press(button("この版に戻す"));
  expect(content).toHaveClass("min-h-[260px]");
  await press(dialogButton("やめる"));
  expect(content).not.toHaveClass("min-h-[260px]");
});

it("一覧が入りきらないときだけ、一覧をキーボードで選べる", async () => {
  const { send } = await open();
  const main = screen.getByRole("main");
  expect(main).not.toHaveAttribute("tabindex");
  vi.spyOn(main, "scrollHeight", "get").mockReturnValue(800);
  vi.spyOn(main, "clientHeight", "get").mockReturnValue(400);
  act(() => send(two));
  expect(main).toHaveAttribute("tabindex", "0");
});

it("「開く」で開く。入っていなければ出さない", async () => {
  const { backend, send } = await open();
  await press(button("開く"));
  expect(backend.openApp).toHaveBeenCalledExactlyOnceWith("display-control");
  act(() =>
    send(launcherState({ apps: [appState({ installed: null, situation: "notInstalled" })] })),
  );
  expect(row().queryByRole("button", { name: "開く" })).not.toBeInTheDocument();
  expect(button("入れる")).toBeInTheDocument();
});

it("取得中は、選ぶ欄と「開く」と、ほかの行の主なボタンが押せない", async () => {
  const { backend, send } = await open(two);
  act(() => send(downloading(62)));

  expect(field()).toBeDisabled();
  expect(button("開く")).toHaveAttribute("aria-disabled", "true");
  expect(row().queryByRole("button", { name: "更新する" })).not.toBeInTheDocument();
  expect(button("更新する", "ほかのアプリ")).toHaveAttribute("aria-disabled", "true");
  expect(field("ほかのアプリ")).toBeEnabled();
  expect(button("開く", "ほかのアプリ")).not.toHaveAttribute("aria-disabled", "true");

  await press(button("開く"));
  await press(button("更新する", "ほかのアプリ"));
  expect(backend.openApp).not.toHaveBeenCalled();
  expect(backend.installVersion).not.toHaveBeenCalled();
});

it("割合は読み上げない", async () => {
  await open(downloading(62));
  expect(row().getByText("62%")).toHaveAttribute("aria-hidden", "true");
});

it("版を選んだ後に状態が届いても、選んだ版が残る", async () => {
  const { send } = await open();
  pick("0.1.0");
  act(() => send(launcherState({ checking: true })));
  expect(field()).toHaveValue("0.1.0");
});

it("入れ終わると、初めの版に戻る", async () => {
  const { send } = await open();
  pick("0.1.0");
  await goBack();
  act(() => send(downloading(null)));
  expect(field()).toHaveValue("0.1.0");
  act(() =>
    send(
      launcherState({
        apps: [appState({ installed: "0.1.0", situation: "heldBack" })],
      }),
    ),
  );
  expect(field()).toHaveValue("0.1.0");
  act(() => send(launcherState()));
  expect(field()).toHaveValue("0.2.0");
});

it("入れ替えの途中で入っている版が変わっても、入れている版を出し続ける", async () => {
  const { send } = await open();
  pick("0.1.0");
  await goBack();
  const placed = appState({ installed: "0.1.0", job: { kind: "placing" } });
  act(() => send(launcherState({ apps: [placed] })));
  expect(field()).toHaveValue("0.1.0");
});

it("入れるのに失敗して終わったら、入れようとした版にする", async () => {
  const { send } = await open();
  act(() => send(downloading(10)));
  const failed = appState({ problem: "downloadFailed", tried: "0.1.0" });
  act(() => send(launcherState({ apps: [failed] })));
  expect(field()).toHaveValue("0.1.0");
  expect(button("もう一度")).toBeInTheDocument();
});

it("作業が終わったら、選んだのを忘れる", async () => {
  const { send } = await open();
  pick("0.1.0");
  act(() => send(downloading(10)));
  act(() => send(launcherState()));
  expect(field()).toHaveValue("0.2.0");
});

it("押せないものは、薄くせずに色で見せる", async () => {
  const { send } = await open(two);
  act(() => send(launcherState({ ...downloading(62), checking: true })));
  const controls = [
    field(),
    button("開く"),
    button("更新する", "ほかのアプリ"),
    screen.getByRole("button", { name: "確かめています…" }),
  ];
  for (const control of controls) {
    expect(control.className).not.toMatch(/disabled:opacity-(?!100)/);
    expect(control.className).toMatch(/disabled:text-soft/);
  }
});

it("一覧は、点を消しても一覧と読まれる", async () => {
  await open();
  expect(screen.getByRole("list")).toHaveAttribute("role", "list");
});

it("この PC 向けの版がなければ、選んだ版や失敗した版が残っていても、欄を出さない", async () => {
  const { send } = await open();
  pick("0.1.0");
  const unsupported = appState({ situation: "unsupported", tried: "0.2.0" });
  act(() => send(launcherState({ apps: [unsupported] })));
  expect(row().queryByRole("combobox")).not.toBeInTheDocument();
  expect(row().queryByRole("button", { name: "もう一度" })).not.toBeInTheDocument();
  expect(button("開く")).toBeInTheDocument();
});

it("押した主なボタンが入れ始めて消えたら、行にフォーカスを移す", async () => {
  const { send } = await open(two);
  button("更新する").focus();
  await press(button("更新する"));
  act(() => send(downloading(1)));
  const item = screen.getByRole("listitem", { name: NAME });
  expect(item).toHaveFocus();
  expect(item).toHaveAttribute("tabindex", "-1");
});

// 本物の枠は jsdom では出ないので、枠を消すクラスが効く場所にあるかを見る
it.each([
  ["マウスで押したら、移した行に枠を出さない", { detail: 1 }, null, false],
  ["キーボードで押したら、移した行に枠を出す", { detail: 0 }, null, true],
  ["マウスの後でキーを使ったら、移した行に枠を出す", { detail: 1 }, { key: "Tab" }, true],
])("%s", async (_, click, key, ring) => {
  const { send } = await open();
  pick("0.1.0");
  await act(async () => void fireEvent.click(button("この版に戻す"), click));
  await act(async () => void fireEvent.click(dialogButton("戻す"), click));
  if (key) fireEvent.keyDown(button("この版に戻す"), key);
  act(() => send(downloading(null)));
  const item = screen.getByRole("listitem", { name: NAME });
  expect(item).toHaveFocus();
  expect(item).toHaveClass("in-data-mouse:after:hidden");
  expect(item.matches("[data-mouse] *")).toBe(!ring);
});

it("フォーカスがほかにあれば、入れ始めても動かさない", async () => {
  const { send } = await open(two);
  const check = screen.getByRole("button", { name: "今すぐ確かめる" });
  check.focus();
  act(() => send(downloading(1)));
  expect(check).toHaveFocus();
});

it("「もう一度」の間も、入れている版を出し続ける", async () => {
  const failed = appState({ problem: "downloadFailed", tried: "0.1.0" });
  const { send, backend } = await open(launcherState({ apps: [failed] }));
  await press(button("もう一度"));
  await press(dialogButton("戻す"));
  expect(backend.installVersion).toHaveBeenCalledExactlyOnceWith(
    "display-control",
    "0.1.0",
    "0.1.1",
  );
  act(() => send(downloading(0)));
  expect(field()).toHaveValue("0.1.0");
});

it("入っている版が変わるか、選んだ版がなくなると、選んだのを忘れる", async () => {
  const { send } = await open();
  pick("0.1.0");
  act(() => send(launcherState({ apps: [appState({ versions: ["0.2.0", "0.1.1"] })] })));
  expect(field()).toHaveValue("0.2.0");
  act(() => send(launcherState()));
  expect(field()).toHaveValue("0.2.0");

  pick("0.1.0");
  const updated = appState({ installed: "0.2.0", situation: "latest" });
  act(() => send(launcherState({ apps: [updated] })));
  expect(field()).toHaveValue("0.2.0");
});

it("状態が変わっても、残るボタンからフォーカスを動かさない", async () => {
  const { send } = await open(two);
  const openButton = button("開く");
  openButton.focus();
  act(() => send(downloading(1)));
  expect(button("開く")).toBe(openButton);
  expect(openButton).toHaveFocus();
});

it("選ぶものがなければ、選ぶ欄を出さない", async () => {
  await open(
    launcherState({
      apps: [appState({ installed: null, latest: null, versions: [], situation: "unsupported" })],
    }),
  );
  expect(row().queryByRole("combobox")).not.toBeInTheDocument();
  expect(row().queryByRole("button")).not.toBeInTheDocument();
});

it("絵がないアプリも、名前で見分けられる", async () => {
  await open(two);
  expect(screen.getByRole("listitem", { name: NAME }).querySelector("img")).toHaveAttribute(
    "alt",
    "",
  );
  expect(screen.getByRole("listitem", { name: "ほかのアプリ" }).querySelector("img")).toBeNull();
});

it("前の版を読めなければ、選ぶ欄の最後にそう出す", async () => {
  await open(launcherState({ apps: [appState({ versionsFailed: true })] }));
  const options = row().getAllByRole("option");
  expect(options.at(-1)).toHaveTextContent("前の版を読めませんでした");
  expect(options.at(-1)).toBeDisabled();
});

it("窓に戻ると、入っている版を読み直す", async () => {
  const { backend } = await open();
  expect(backend.refreshInstalled).not.toHaveBeenCalled();
  await act(async () => void fireEvent.focus(window));
  expect(backend.refreshInstalled).toHaveBeenCalledOnce();
});

it("いちばん下に、版と確かめた時刻と「今すぐ確かめる」を出す", async () => {
  const checkedAt = new Date().setHours(15, 20, 0, 0);
  const { backend, send } = await open(launcherState({ checkedAt }));
  const footer = screen.getByRole("contentinfo");
  expect(footer).toHaveTextContent("AppLauncher 0.1.015:20 に確かめました今すぐ確かめる");

  const check = screen.getByRole("button", { name: "今すぐ確かめる" });
  await press(check);
  expect(backend.checkNow).toHaveBeenCalledOnce();

  check.focus();
  act(() => send(launcherState({ checkedAt, checking: true })));
  expect(screen.getByRole("button", { name: "確かめています…" })).toBe(check);
  expect(check).toHaveAttribute("aria-disabled", "true");
  expect(check).toHaveFocus();
  await press(check);
  expect(backend.checkNow).toHaveBeenCalledOnce();
});

/** ランチャー自身の新しい版が出ている */
const offered = (changes: Partial<OwnState> = {}, app = appState()) =>
  launcherState({ apps: [app], own: ownState({ newVersion: "0.2.0", ...changes }) });
const ownUpdate = () => within(screen.getByRole("group", { name: "AppLauncher の更新" }));

it("ランチャーの新しい版を、いちばん下から入れる", async () => {
  const { backend, send } = await open();
  expect(within(screen.getByRole("contentinfo")).getAllByRole("button")).toHaveLength(1);

  act(() => send(offered()));
  expect(ownUpdate().getByText("新しい版 0.2.0")).toHaveAttribute("aria-live", "polite");
  await press(ownUpdate().getByRole("button", { name: "更新する" }));
  expect(backend.updateLauncher).toHaveBeenCalledOnce();
});

it("アプリを入れている間は、ランチャーを更新できない", async () => {
  const job = { kind: "downloading", percent: null } as const;
  const { backend } = await open(offered({}, appState({ job })));
  const update = ownUpdate().getByRole("button", { name: "更新する" });
  expect(update).toHaveAttribute("aria-disabled", "true");
  await press(update);
  expect(backend.updateLauncher).not.toHaveBeenCalled();
});

it("ランチャーを更新している間は、アプリを入れられず、開くことはできる", async () => {
  const { backend, send } = await open(offered());
  const update = ownUpdate().getByRole("button", { name: "更新する" });
  update.focus();
  act(() => send(offered({ job: { kind: "downloading", percent: 62 } })));

  expect(ownUpdate().getByRole("button")).toBe(update);
  expect(update).toHaveFocus();
  expect(update).toHaveAttribute("aria-disabled", "true");
  await press(update);
  expect(backend.updateLauncher).not.toHaveBeenCalled();
  expect(ownUpdate().getByText("62%")).toHaveAttribute("aria-hidden", "true");

  expect(button("更新する")).toHaveAttribute("aria-disabled", "true");
  await press(button("更新する"));
  expect(backend.installVersion).not.toHaveBeenCalled();
  await press(button("開く"));
  expect(backend.openApp).toHaveBeenCalledOnce();
});

it("ランチャーの更新が始まると、前の版に戻す確認は閉じる", async () => {
  const { send } = await open(offered());
  pick("0.1.0");
  await press(button("この版に戻す"));
  expect(dialog()).toBeInTheDocument();
  act(() => send(offered({ job: { kind: "placing" } })));
  expect(dialog()).not.toBeInTheDocument();
});

it("コマンドや状態の取得の失敗は、記録するだけにする", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const { backend } = fakeBackend();
  backend.getState.mockRejectedValue("no state");
  backend.refreshInstalled.mockRejectedValue("no refresh");
  render(<App backend={backend} />);
  await act(async () => void fireEvent.focus(window));
  expect(error).toHaveBeenCalledWith("no state");
  expect(error).toHaveBeenCalledWith("no refresh");
  expect(screen.getByRole("main")).toHaveTextContent(/^AppLauncher$/);
  error.mockRestore();
});
