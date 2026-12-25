import { LogicalSize, type PhysicalSize } from "@tauri-apps/api/dpi";

/**
 * 窓の高さを中身に合わせ続ける。画面に収まらない高さの分は、中身が `--screen-height` を基にした
 * 上限を持ち、自分の中で送れるようにする（display-control の同じ名前のファイルが元）。
 */
export function fitWindow(content: HTMLElement, setSize: (width: number, height: number) => void) {
  const fit = () => {
    content.style.setProperty("--screen-height", `${window.screen.availHeight}px`);
    // `offsetHeight` は端数を切り捨てるので、窓が中身より低くなり、ページがわずかに送れてしまう
    const height = Math.ceil(content.getBoundingClientRect().height);
    // 状態が届く前は中身がない。窓は設定の大きさのままにする
    if (height > 0) setSize(content.offsetWidth, height);
  };
  fit();
  new ResizeObserver(fit).observe(content);
  // 前と違う画面で開くことがある
  window.addEventListener("focus", fit);
}

interface SizedWindow {
  innerSize(): Promise<PhysicalSize>;
  setSize(size: LogicalSize): Promise<void>;
  center(): Promise<void>;
}

/**
 * `fitWindow` に渡す、本物の窓の大きさの変え方。大きさを変える前に作る。
 *
 * Tauri の Mac の窓は中身の場所がタイトルバーの下まで広がっていて、`setSize` の高さに
 * タイトルバーが含まれる。そこで、窓の高さと画面の高さ（`viewport`）の差を足す。
 * Windows では差がない。
 *
 * 最初に合わせた後は、中央に置き直す。行が多いと、下の端が画面の外に出るため。
 */
export function windowSizer(window: SizedWindow, viewport: { height: number; scale: number }) {
  const titleBar = window
    .innerSize()
    .then((size) => Math.max(0, Math.round(size.height / viewport.scale) - viewport.height))
    .catch((error) => {
      console.error(error);
      return 0;
    });
  let centered = false;
  // 続けて呼ばれても、呼ばれた順に変えて、最後の大きさを残す
  let last = Promise.resolve();
  return (width: number, height: number) => {
    last = last
      .then(async () => {
        await window.setSize(new LogicalSize(width, height + (await titleBar)));
        if (centered) return;
        centered = true;
        await window.center();
      })
      .catch(console.error);
  };
}
