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

it("中身の大きさが変わるか、窓が前に出るたびに、窓の大きさを合わせる", () => {
  const content = document.createElement("div");
  const height = vi.spyOn(content, "offsetHeight", "get").mockReturnValue(108);
  vi.spyOn(content, "offsetWidth", "get").mockReturnValue(700);
  const setSize = vi.fn();
  fitWindow(content, setSize);

  resized();
  expect(setSize).toHaveBeenLastCalledWith(700, 108);
  height.mockReturnValue(400);
  window.dispatchEvent(new Event("focus"));
  expect(setSize).toHaveBeenLastCalledWith(700, 400);
});

it("中身がまだない間は、窓の大きさを変えない", () => {
  const content = document.createElement("div");
  vi.spyOn(content, "offsetHeight", "get").mockReturnValue(0);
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
