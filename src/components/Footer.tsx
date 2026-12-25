import { checkedText, checkLabel, launcherLabel } from "@/lib/describe";
import { buttonStyle } from "./buttonStyle";

interface Props {
  version: string;
  checkedAt: number | null;
  checking: boolean;
  now: number;
  onCheck: () => void;
}

export default function Footer({ version, checkedAt, checking, now, onCheck }: Props) {
  return (
    <footer className="flex shrink-0 items-center gap-3.5 border-t border-line px-[26px] py-3 text-[13px] text-soft tabular-nums">
      <span className="flex-1">{launcherLabel(version)}</span>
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
