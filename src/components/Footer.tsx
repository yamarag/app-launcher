import type { OwnState } from "@/lib/backend";
import { checkedText, checkLabel, launcherLabel } from "@/lib/describe";
import { describeOwn } from "@/lib/describeOwn";
import { buttonStyle } from "./buttonStyle";
import QuietPercent from "./QuietPercent";

interface Props {
  version: string;
  own: OwnState;
  checkedAt: number | null;
  checking: boolean;
  now: number;
  /** どれかのアプリを入れているか、ランチャーを更新している */
  busy: boolean;
  onUpdate: () => void;
  onCheck: () => void;
}

export default function Footer({
  version,
  own,
  checkedAt,
  checking,
  now,
  busy,
  onUpdate,
  onCheck,
}: Props) {
  const update = describeOwn(own);
  return (
    <footer className="flex shrink-0 items-center gap-3.5 border-t border-line px-[26px] py-3 text-[13px] whitespace-nowrap text-soft tabular-nums">
      <span>{launcherLabel(version)}</span>
      <div
        role="group"
        aria-label="AppLauncher の更新"
        className="flex flex-1 items-center gap-1.5"
      >
        {/* 文がなくても残す。後から足した要素は、読み上げられないことがある */}
        <span aria-live="polite">{update && <QuietPercent text={update.text} />}</span>
        {update?.action && (
          <button
            type="button"
            aria-disabled={busy}
            onClick={() => !busy && onUpdate()}
            className={`px-1.5 py-px font-bold text-go ${buttonStyle}`}
          >
            {update.action}
          </button>
        )}
      </div>
      <span>{checkedText(checkedAt, now)}</span>
      {/* 文が変わっても、時刻の位置が動かない幅にする */}
      <button
        type="button"
        aria-disabled={checking}
        onClick={() => !checking && onCheck()}
        className={`min-w-[9em] px-1.5 py-px text-right ${buttonStyle}`}
      >
        {checkLabel(checking)}
      </button>
    </footer>
  );
}
