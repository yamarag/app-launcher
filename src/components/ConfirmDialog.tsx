import { useEffect, useId, useRef } from "react";
import { CANCEL_LABEL, CONFIRM_LABEL, GO_BACK_WARNING, goBackTitle } from "@/lib/describe";
import { buttonStyle } from "./buttonStyle";

interface Props {
  appName: string;
  /** 戻す先の版 */
  version: string;
  /** 押したボタン。閉じたら、そこへ戻る */
  opener: HTMLElement;
  onCancel: () => void;
  onConfirm: () => void;
}

/** 前の版に戻す確認。外を押しても閉じない */
export default function ConfirmDialog({ appName, version, opener, onCancel, onConfirm }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [name, title, warning] = [useId(), useId(), useId()];

  useEffect(() => {
    const element = dialog.current!;
    const row = opener.closest("li");
    element.showModal();
    cancel.current!.focus();
    return () => {
      element.close();
      // ボタンがなくなっていれば、その行に戻る
      if (opener.isConnected) opener.focus();
      else row?.focus();
    };
  }, [opener]);

  return (
    <dialog
      ref={dialog}
      // どのアプリのことかは、読み上げの名前にだけ足す
      aria-labelledby={`${name} ${title}`}
      aria-describedby={warning}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      // ブラウザが閉じることもある。開発中の二重の実行で閉じて開き直した分は、数えない
      onClose={() => !dialog.current?.open && onCancel()}
      className="m-auto w-[380px] rounded-xl border border-line bg-bg p-5 text-ink backdrop:bg-shade"
    >
      <span id={name} hidden>
        {appName}
      </span>
      <h2 id={title} className="text-base font-bold">
        {goBackTitle(version)}
      </h2>
      <p id={warning} className="mt-2 text-[14px]">
        {GO_BACK_WARNING}
      </p>
      <div className="mt-4 flex justify-end gap-3">
        <button
          ref={cancel}
          type="button"
          onClick={onCancel}
          className={`min-w-[7em] py-2 font-bold ring-1 ring-control ring-inset ${buttonStyle}`}
        >
          {CANCEL_LABEL}
        </button>
        <button
          type="button"
          onClick={onConfirm}
          className={`min-w-[7em] bg-go py-2 font-bold text-on-go ${buttonStyle}`}
        >
          {CONFIRM_LABEL}
        </button>
      </div>
    </dialog>
  );
}
