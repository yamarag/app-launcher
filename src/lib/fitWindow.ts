import { LogicalSize, PhysicalPosition, type PhysicalSize } from "@tauri-apps/api/dpi";
import type { Monitor } from "@tauri-apps/api/window";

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
  outerSize(): Promise<PhysicalSize>;
  outerPosition(): Promise<PhysicalPosition>;
  setSize(size: LogicalSize): Promise<void>;
  setPosition(position: PhysicalPosition): Promise<void>;
  center(): Promise<void>;
}

/** 窓がある画面。`workArea` は、メニューバーやタスクバーを除いた場所 */
type Screen = Pick<Monitor, "scaleFactor" | "workArea">;

/**
 * `fitWindow` に渡す、本物の窓の大きさの変え方。大きさを変える前に作る。
 *
 * Tauri の Mac の窓は中身の場所がタイトルバーの下まで広がっていて、`setSize` の高さに
 * タイトルバーが含まれる。そこで、窓の高さと画面の高さ（`viewport`）の差を足す。
 * Windows では差がない。
 *
 * 最初に合わせて大きさが変わったときは、中央に置き直す。行が多いと、下の端が画面の外に出るため。
 * その後は、伸びて下にはみ出す分だけ、上へずらす。
 */
export function windowSizer(
  window: SizedWindow,
  viewport: { height: number; scale: number },
  currentScreen: () => Promise<Screen | null>,
) {
  const titleBar = window
    .innerSize()
    .then((size) => Math.max(0, Math.round(size.height / viewport.scale) - viewport.height))
    .catch((error) => {
      console.error(error);
      return 0;
    });

  /** 今の高さから `height` に伸ばすと画面の下にはみ出すなら、先に上へずらす */
  const makeRoom = async (screen: Screen, current: PhysicalSize, height: number) => {
    const grows = Math.round(height * screen.scaleFactor) - current.height;
    if (grows <= 0) return;
    const [{ x, y }, outer] = await Promise.all([window.outerPosition(), window.outerSize()]);
    const top = screen.workArea.position.y;
    const highest = top + screen.workArea.size.height - (outer.height + grows);
    if (y > highest) await window.setPosition(new PhysicalPosition(x, Math.max(top, highest)));
  };

  let first = true;
  const change = async (width: number, contentHeight: number) => {
    const height = contentHeight + (await titleBar);
    const [screen, current] = await Promise.all([currentScreen(), window.innerSize()]).catch(
      (error) => {
        console.error(error);
        return [null, null];
      },
    );
    if (screen && current) {
      // 1px 未満の違いは、倍率をかけたときの端数
      const difference = current.height - height * screen.scaleFactor;
      if (Math.abs(difference) < 1) {
        first = false;
        return;
      }
      if (!first) await makeRoom(screen, current, height).catch(console.error);
    }
    await window.setSize(new LogicalSize(width, height));
    if (!first) return;
    first = false;
    await window.center();
  };

  // 続けて呼ばれても、呼ばれた順に変えて、最後の大きさを残す
  let last = Promise.resolve();
  return (width: number, height: number) => {
    last = last.then(() => change(width, height)).catch(console.error);
  };
}
