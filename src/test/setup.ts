import "@testing-library/jest-dom/vitest";

// jsdom には `showModal` と `close` がないので、`open` の出し入れと `close` の知らせだけをまねる。
// Node.js の環境で動くテストには、この型がない
if (typeof HTMLDialogElement !== "undefined") {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    if (!this.open) return;
    this.open = false;
    queueMicrotask(() => this.dispatchEvent(new Event("close")));
  };
}
