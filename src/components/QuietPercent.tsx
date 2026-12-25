/** 読み上げが割合を何度も読まないように、数字だけを隠す */
export default function QuietPercent({ text }: { text: string }) {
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
