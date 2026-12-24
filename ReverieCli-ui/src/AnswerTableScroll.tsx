import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useI18n } from "./i18n";

type Props = {
  children: ReactNode;
  label?: string;
  labelledBy?: string;
  describedBy?: string;
};

/** Shared passive horizontal overflow disclosure for ordinary and rich reply tables. */
export function AnswerTableScroll({ children, label, labelledBy, describedBy }: Props) {
  const region = useRef<HTMLDivElement>(null);
  const hintId = useId();
  const { language } = useI18n();
  const [overflow, setOverflow] = useState(false);

  useLayoutEffect(() => {
    const element = region.current;
    if (!element) return;
    let active = true;
    const measure = () => {
      if (!active) return;
      // A hidden/unmeasured element cannot establish that its table overflows.
      const visible = element.clientWidth;
      setOverflow(visible > 0 && element.scrollWidth > visible);
    };
    measure();
    const observer = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(measure);
    observer?.observe(element);
    const table = element.querySelector("table");
    if (table) observer?.observe(table);
    const view = element.ownerDocument.defaultView;
    view?.addEventListener("resize", measure);
    return () => {
      active = false;
      observer?.disconnect();
      view?.removeEventListener("resize", measure);
    };
  }, [children]);

  const description = [describedBy, overflow ? hintId : undefined].filter(Boolean).join(" ") || undefined;
  return <>
    {overflow && <p className="answer-table-scroll-hint" id={hintId}>{language === "zh-CN"
      ? "表格超出当前显示宽度，可横向滚动查看完整内容。"
      : "The table extends beyond the available width. Scroll horizontally to read its full contents."}</p>}
    <div ref={region} className="answer-table-scroll" role="region" aria-label={label}
      aria-labelledby={labelledBy} aria-describedby={description} tabIndex={0}>{children}</div>
  </>;
}
