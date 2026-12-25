import { useCallback, useId, useRef } from "react";
import displayControl from "@/assets/apps/display-control.svg?no-inline";
import type { AppState } from "@/lib/backend";
import {
  ACTION_LABELS,
  action,
  describe,
  OPEN_LABEL,
  shownVersion,
  VERSIONS_FAILED,
  versionLabel,
} from "@/lib/describe";
import { buttonStyle } from "./buttonStyle";

const ICONS: Record<string, string | undefined> = { "display-control": displayControl };

/** 読み上げが割合を何度も読まないように、数字だけを隠す */
function quietPercent(text: string) {
  return text.split(/(\d+%)/).map((part, index) =>
    index % 2 ? (
      <span key={index} aria-hidden="true">
        {part}
      </span>
    ) : (
      part
    ),
  );
}

interface Props {
  app: AppState;
  checking: boolean;
  /** どれかのアプリを入れている */
  busy: boolean;
  picked: string | undefined;
  onPick: (version: string) => void;
  /** `button` は押したボタン。確認の後で戻る先にする */
  onInstall: (version: string, button: HTMLButtonElement) => void;
  onOpen: () => void;
}

export default function AppRow({ app, checking, busy, picked, onPick, onInstall, onOpen }: Props) {
  const heading = useId();
  const row = useRef<HTMLLIElement>(null);
  // 入れ始めると主なボタンは消える。そこにフォーカスがあれば、行に残して場所を見失わないようにする。
  // スクリプトで移すと、ブラウザはマウスで押した後でも枠を出すことがある。そのときは
  // `in-data-mouse`（`App.tsx` が付ける印）で枠を消す
  const keepPlace = useCallback((button: HTMLButtonElement) => {
    return () => {
      if (document.activeElement === button) row.current?.focus();
    };
  }, []);
  const version = shownVersion(app, picked);
  const main = action(app, version);
  const working = app.job !== null;
  const icon = ICONS[app.id];

  return (
    <li
      ref={row}
      tabIndex={-1}
      aria-labelledby={heading}
      className="relative grid grid-cols-[40px_minmax(0,1fr)_118px_112px_52px] items-center gap-x-4 gap-y-0.5 border-b border-line py-3 last:border-b-0 focus-visible:outline-hidden focus-visible:after:pointer-events-none focus-visible:after:absolute focus-visible:after:-inset-x-2.5 focus-visible:after:inset-y-1 focus-visible:after:rounded-md focus-visible:after:border-3 focus-visible:after:border-ink in-data-mouse:after:hidden"
    >
      <span
        className={`col-start-1 row-span-2 row-start-1 size-[34px] ${app.installed === null ? "opacity-35" : ""}`}
      >
        {icon && <img src={icon} alt="" width={34} height={34} />}
      </span>
      <h2 id={heading} className="col-start-2 row-start-1 text-base leading-[1.6] font-bold">
        {app.name}
      </h2>
      <p
        aria-live="polite"
        className="col-start-2 row-start-2 min-h-[21px] text-[13px] text-soft tabular-nums"
      >
        {quietPercent(describe(app, checking))}
      </p>
      {version !== null && (
        <select
          aria-label={`${app.name}の版`}
          value={version}
          disabled={working}
          onChange={(event) => onPick(event.target.value)}
          className="col-start-3 row-span-2 row-start-1 min-w-0 rounded-md border border-control bg-bg px-2 py-1.5 text-[14px] text-ink tabular-nums focus-visible:outline-3 focus-visible:outline-offset-2 focus-visible:outline-ink disabled:border-line disabled:text-soft disabled:opacity-100"
        >
          {app.versions.map((option) => (
            <option key={option} value={option}>
              {versionLabel(app, option)}
            </option>
          ))}
          {app.versionsFailed && <option disabled>{VERSIONS_FAILED}</option>}
        </select>
      )}
      {main && version !== null && (
        <button
          ref={keepPlace}
          type="button"
          aria-disabled={busy}
          onClick={(event) => !busy && onInstall(version, event.currentTarget)}
          className={`col-start-4 row-span-2 row-start-1 bg-go py-2 font-bold text-on-go aria-disabled:bg-transparent aria-disabled:ring-1 aria-disabled:ring-line aria-disabled:ring-inset ${buttonStyle}`}
        >
          {ACTION_LABELS[main]}
        </button>
      )}
      {app.installed !== null && (
        <button
          type="button"
          aria-disabled={working}
          onClick={() => !working && onOpen()}
          className={`col-start-5 row-span-2 row-start-1 py-2 font-bold text-go ${buttonStyle}`}
        >
          {OPEN_LABEL}
        </button>
      )}
    </li>
  );
}
