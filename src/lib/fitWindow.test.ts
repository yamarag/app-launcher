import { LogicalSize, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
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

/** 倍率 2 の画面の、上から 100 に、設定どおりの高さで開いた窓。使える場所は、上から 25〜825 */
function fakeWindow(innerHeight: number, top = 100) {
  let height = innerHeight * 2;
  let position = new PhysicalPosition(400, top * 2);
  return {
    innerSize: vi.fn(async () => new PhysicalSize(1400, height)),
    outerSize: vi.fn(async () => new PhysicalSize(1400, height)),
    outerPosition: vi.fn(async () => position),
    setSize: vi.fn(async (size: LogicalSize) => void (height = size.height * 2)),
    setPosition: vi.fn(async (next: PhysicalPosition) => void (position = next)),
    center: vi.fn(async () => {}),
  };
}
const screen = async () => ({
  scaleFactor: 2,
  workArea: { position: new PhysicalPosition(0, 50), size: new PhysicalSize(2880, 1600) },
});
const flush = () => new Promise((resolve) => setTimeout(resolve));
const sizes = (window: ReturnType<typeof fakeWindow>) =>
  window.setSize.mock.calls.map(([size]) => [size.width, size.height]);
/** 窓を動かした先（倍率をかける前の値） */
const moves = (window: ReturnType<typeof fakeWindow>) =>
  window.setPosition.mock.calls.map(([{ x, y }]) => [x / 2, y / 2]);

it.each([
  ["Mac は、タイトルバーの分を足す", 151, 32],
  ["中の高さがそのままの OS では、足さない", 119, 0],
])("%s", async (_, inner, titleBar) => {
  const window = fakeWindow(inner);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 140);
  resize(700, 260);
  await flush();
  expect(sizes(window)).toEqual([
    [700, 140 + titleBar],
    [700, 260 + titleBar],
  ]);
});

it("中央に置き直すのは、最初の一度だけ", async () => {
  const window = fakeWindow(151);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 636);
  resize(700, 657);
  await flush();
  expect(window.center).toHaveBeenCalledOnce();
  expect(window.center.mock.invocationCallOrder[0]).toBeGreaterThan(
    window.setSize.mock.invocationCallOrder[0],
  );
});

it("初めから合っていれば、大きさも場所も変えない。後で伸びても、中央に置き直さない", async () => {
  const window = fakeWindow(151);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 119);
  await flush();
  expect(window.setSize).not.toHaveBeenCalled();
  resize(700, 260);
  await flush();
  expect(sizes(window)).toEqual([[700, 292]]);
  expect(window.center).not.toHaveBeenCalled();
});

it("伸びて画面の下にはみ出すときは、その分だけ先に上へずらす。縮んでも戻さない", async () => {
  const window = fakeWindow(151, 650);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 119);
  resize(700, 260);
  await flush();
  // 下の端は 650 + 292 = 942 になるので、使える場所の下の端 825 に合わせる
  expect(moves(window)).toEqual([[200, 533]]);
  expect(window.setPosition.mock.invocationCallOrder[0]).toBeLessThan(
    window.setSize.mock.invocationCallOrder[0],
  );
  resize(700, 119);
  await flush();
  expect(moves(window)).toHaveLength(1);
});

it("伸びてもはみ出さなければ、窓を動かさない", async () => {
  const window = fakeWindow(151, 533);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 119);
  resize(700, 260);
  await flush();
  expect(sizes(window)).toEqual([[700, 292]]);
  expect(moves(window)).toEqual([]);
});

it("人が下にはみ出させて置いた窓は、伸びない限り動かさない", async () => {
  const window = fakeWindow(292, 700);
  const resize = windowSizer(window, { height: 260, scale: 2 }, screen);
  resize(700, 260);
  resize(700, 119);
  await flush();
  expect(moves(window)).toEqual([]);
});

it("上へずらすのは、使える場所の上の端まで", async () => {
  const window = fakeWindow(151);
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
  resize(700, 119);
  resize(700, 900);
  await flush();
  expect(moves(window)).toEqual([[200, 25]]);
});

it("画面の広さが分からなくても、大きさは変える", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const window = fakeWindow(151, 650);
  const monitor = vi.fn(async () => null as Awaited<ReturnType<typeof screen>> | null);
  const resize = windowSizer(window, { height: 119, scale: 2 }, monitor);
  resize(700, 119);
  resize(700, 260);
  await flush();
  monitor.mockRejectedValue("no monitor");
  resize(700, 300);
  await flush();
  expect(sizes(window)).toEqual([
    [700, 151],
    [700, 292],
    [700, 332],
  ]);
  expect(moves(window)).toEqual([]);
  expect(error).toHaveBeenCalledExactlyOnceWith("no monitor");
});

it("タイトルバーの高さを読めなければ、足さずに変える", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const window = fakeWindow(151);
  window.innerSize.mockRejectedValueOnce("no size");
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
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
  window.setSize.mockReturnValueOnce(new Promise<void>((done) => (finish = done)).then());
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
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
  const resize = windowSizer(window, { height: 119, scale: 2 }, screen);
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
