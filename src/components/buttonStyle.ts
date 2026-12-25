/**
 * 押せないボタンは `aria-disabled` にする。`disabled` は、フォーカスを外してしまう。
 * 薄くすると文もフォーカスの枠も読みにくくなるので、控えめな色にする
 */
export const buttonStyle =
  "rounded-md whitespace-nowrap cursor-pointer aria-disabled:cursor-default aria-disabled:text-soft " +
  "focus-visible:outline-3 focus-visible:outline-offset-2 focus-visible:outline-ink";
