/** 押せないボタンは `aria-disabled` にする。`disabled` は、フォーカスを外してしまう */
export const buttonStyle =
  "rounded-md whitespace-nowrap cursor-pointer aria-disabled:cursor-default aria-disabled:opacity-40 " +
  "focus-visible:outline-3 focus-visible:outline-offset-2 focus-visible:outline-ink";
