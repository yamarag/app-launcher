import { LogicalSize, PhysicalSize } from "@tauri-apps/api/dpi";
import { fitWindow, windowSizer } from "./fitWindow";

let resized: () => void;

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resized = callback;
      }
      observe() {}
    },
  );
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** 中身の高さを決める。返す関数で変える */
function fakeHeight(content: HTMLElement, height: number) {
  const rect = vi.spyOn(content, "getBoundingClientRect");
  const set = (next: number) => void rect.mockReturnValue({ height: next } as DOMRect);
  set(height);
  return set;
}

it("高さの端数は切り上げる。足りないと、ページがわずかに送れてしまう", () => {
  const content = document.createElement("div");
  fakeHeight(content, 120.39);
  vi.spyOn(content, "offsetHeight", "get").mockReturnValue(120);
  vi.spyOn(content, "offsetWidth", "get").mockReturnValue(700);
  const setSize = vi.fn();
  fitWindow(content, setSize);
  expect(setSize).toHaveBeenLastCalledWith(700, 121);
});

it("中身の大きさが変わるか、窓が前に出るたびに、窓の大きさを合わせる", () => {
  const content = document.createElement("div");
  const height = fakeHeight(content, 108);
  vi.spyOn(content, "offsetWidth", "get").mockReturnValue(700);
  const setSize = vi.fn();
  fitWindow(content, setSize);

  resized();
  expect(setSize).toHaveBeenLastCalledWith(700, 108);
  height(400);
  window.dispatchEvent(new Event("focus"));
  expect(setSize).toHaveBeenLastCalledWith(700, 400);
});

it("中身がまだない間は、窓の大きさを変えない", () => {
  const content = document.createElement("div");
  fakeHeight(content, 0);
  const setSize = vi.fn();
  fitWindow(content, setSize);
  resized();
  expect(setSize).not.toHaveBeenCalled();
});

it("中身が、いまの画面の使える高さを超えないようにする", () => {
  const content = document.createElement("div");
  const available = vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(900);
  fitWindow(content, () => {});
  expect(content.style.getPropertyValue("--screen-height")).toBe("900px");

  available.mockReturnValue(600);
  window.dispatchEvent(new Event("focus"));
  expect(content.style.getPropertyValue("--screen-height")).toBe("600px");
});

/** 倍率 2 の画面で、設定どおりの高さで開いた窓 */
function fakeWindow(innerHeight: number) {
  return {
    innerSize: vi.fn(async () => new PhysicalSize(1400, innerHeight * 2)),
    setSize: vi.fn<(size: LogicalSize) => Promise<void>>(async () => {}),
    center: vi.fn(async () => {}),
  };
}
const flush = () => new Promise((resolve) => setTimeout(resolve));
const sizes = (window: ReturnType<typeof fakeWindow>) =>
  window.setSize.mock.calls.map(([size]) => [size.width, size.height]);

it.each([
  ["Mac は、タイトルバーの分を足す", 151, 32],
  ["中の高さがそのままの OS では、足さない", 119, 0],
])("%s", async (_, inner, titleBar) => {
  const window = fakeWindow(inner);
  const resize = windowSizer(window, { height: 119, scale: 2 });
  resize(700, 119);
  resize(700, 260);
  await flush();
  expect(sizes(window)).toEqual([
    [700, 119 + titleBar],
    [700, 260 + titleBar],
  ]);
});

it("中央に置き直すのは、最初の一度だけ", async () => {
  const window = fakeWindow(151);
  const resize = windowSizer(window, { height: 119, scale: 2 });
  resize(700, 636);
  resize(700, 657);
  await flush();
  expect(window.center).toHaveBeenCalledOnce();
  expect(window.center.mock.invocationCallOrder[0]).toBeGreaterThan(
    window.setSize.mock.invocationCallOrder[0],
  );
});

it("タイトルバーの高さを読めなければ、足さずに変える", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const window = fakeWindow(151);
  window.innerSize.mockRejectedValue("no size");
  const resize = windowSizer(window, { height: 119, scale: 2 });
  resize(700, 119);
  resize(700, 260);
  await flush();
  expect(sizes(window)).toEqual([
    [700, 119],
    [700, 260],
  ]);
  expect(error).toHaveBeenCalledExactlyOnceWith("no size");
});

it("前の変更が済んでから次を始め、最後の大きさが残る", async () => {
  const window = fakeWindow(119);
  let finish!: () => void;
  window.setSize.mockReturnValueOnce(new Promise((done) => (finish = done)));
  const resize = windowSizer(window, { height: 119, scale: 2 });
  resize(700, 260);
  resize(700, 120);
  await flush();
  expect(sizes(window)).toEqual([[700, 260]]);
  finish();
  await flush();
  expect(sizes(window)).toEqual([
    [700, 260],
    [700, 120],
  ]);
});

it("変更に一度失敗しても、次は変える", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const window = fakeWindow(119);
  window.setSize.mockRejectedValueOnce("no resize");
  const resize = windowSizer(window, { height: 119, scale: 2 });
  resize(700, 260);
  resize(700, 120);
  await flush();
  expect(sizes(window)).toEqual([
    [700, 260],
    [700, 120],
  ]);
  expect(error).toHaveBeenCalledExactlyOnceWith("no resize");
  expect(window.center).toHaveBeenCalledOnce();
});
