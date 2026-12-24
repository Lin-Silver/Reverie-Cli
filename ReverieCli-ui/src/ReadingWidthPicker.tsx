import { useRef, type KeyboardEvent } from "react";
import { useI18n } from "./i18n";
import type { MessageWidthPreference } from "./preferences";

type WidthOption = { id: MessageWidthPreference; label: string };

export function ReadingWidthPicker({ value, options, onChange }: {
  value: MessageWidthPreference;
  options: readonly WidthOption[];
  onChange: (id: MessageWidthPreference) => void;
}) {
  const { t } = useI18n();
  const buttons = useRef<Array<HTMLButtonElement | null>>([]);
  function move(event: KeyboardEvent<HTMLButtonElement>, from: number) {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
        event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    const count = options.length;
    let to: number;
    switch (event.key) {
      case "ArrowLeft": case "ArrowUp": to = (from + count - 1) % count; break;
      case "ArrowRight": case "ArrowDown": to = (from + 1) % count; break;
      case "Home": to = 0; break;
      case "End": to = count - 1; break;
      case "Enter":
        if (event.repeat) event.preventDefault();
        return;
      default: return;
    }
    event.preventDefault();
    if (event.repeat || to === from) return;
    buttons.current[to]?.focus();
    onChange(options[to].id);
  }
  return <div className="segmented-control" role="radiogroup" aria-label={t("回答宽度")}>
    {options.map((option, i) => <button type="button" key={option.id} role="radio"
      ref={node => { buttons.current[i] = node; }} aria-checked={option.id === value}
      tabIndex={option.id === value ? 0 : -1} className={option.id === value ? "active" : ""}
      onKeyDown={event => move(event, i)} onClick={() => onChange(option.id)}>{t(option.label)}</button>)}
  </div>;
}
