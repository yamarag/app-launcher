import { tauriBackend } from "./backend";

const { invoke, listen } = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

beforeEach(() => {
  invoke.mockReset().mockResolvedValue(undefined);
  listen.mockReset();
});

const settle = () => new Promise((done) => setTimeout(done));

it("受け取りの登録が済んでから状態を聞き、やめた後は呼ばない", async () => {
  const unlisten = vi.fn();
  let register!: (stop: () => void) => void;
  listen.mockReturnValue(new Promise((done) => (register = done)));
  const listener = vi.fn();

  const stop = tauriBackend.onStateChanged(listener);
  void tauriBackend.getState();
  await settle();
  expect(listen).toHaveBeenCalledWith("state-changed", expect.any(Function));
  expect(invoke).not.toHaveBeenCalled();

  register(unlisten);
  await settle();
  expect(invoke).toHaveBeenCalledWith("get_state");

  const receive = listen.mock.calls[0][1];
  receive({ payload: "first" });
  stop();
  receive({ payload: "second" });
  await settle();
  expect(listener).toHaveBeenCalledExactlyOnceWith("first");
  expect(unlisten).toHaveBeenCalledOnce();
});

it("コマンドの名前と引数", async () => {
  await tauriBackend.checkNow();
  await tauriBackend.installVersion("display-control", "0.2.0", "0.1.1");
  await tauriBackend.installVersion("display-control", "0.2.0", null);
  await tauriBackend.openApp("display-control");
  await tauriBackend.updateLauncher();
  await tauriBackend.refreshInstalled();
  expect(invoke.mock.calls).toEqual([
    ["check_now"],
    ["install_version", { id: "display-control", version: "0.2.0", installed: "0.1.1" }],
    ["install_version", { id: "display-control", version: "0.2.0", installed: null }],
    ["open_app", { id: "display-control" }],
    ["update_launcher"],
    ["refresh_installed"],
  ]);
});
