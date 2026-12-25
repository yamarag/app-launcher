import { useEffect, useState, type RefObject } from "react";

/** 中身があふれて、送れるようになっているか。`changed` が変わるたびに測り直す */
export function useOverflows(ref: RefObject<HTMLElement | null>, changed: unknown): boolean {
  const [overflows, setOverflows] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => setOverflows(element.scrollHeight > element.clientHeight);
    measure();
    // jsdom にはない
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, changed]);
  return overflows;
}
