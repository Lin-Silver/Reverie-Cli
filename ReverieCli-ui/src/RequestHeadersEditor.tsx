import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { useI18n } from "./i18n";
import "./request-headers.css";

type HeaderMode = "keep" | "replace" | "clear";
interface HeaderRow { name: string; value: string }
function validRows(rows: HeaderRow[]): boolean {
  return rows.length > 0 && rows.every(row => /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(row.name) && !/[\r\n\0]/.test(row.value)) && new Set(rows.map(row => row.name.toLowerCase())).size === rows.length;
}

export function RequestHeadersEditor({ change }: {
  change: (headers: Record<string, string> | undefined, valid: boolean) => void;
}) {
  const { t } = useI18n();
  const [mode, setMode] = useState<HeaderMode>("keep");
  const [rows, setRows] = useState<HeaderRow[]>([{ name: "", value: "" }]);
  const [visible, setVisible] = useState(false);
  const valid = validRows(rows);
  const publish = (nextMode: HeaderMode, nextRows: HeaderRow[]) => {
    const nextValid = validRows(nextRows);
    setMode(nextMode); setRows(nextRows);
    change(nextMode === "keep" ? undefined : nextMode === "clear" ? {} : Object.fromEntries(nextRows.map(row => [row.name, row.value])), nextMode !== "replace" || nextValid);
  };
  const edit = (index: number, patch: Partial<HeaderRow>) => publish(mode, rows.map((row, at) => at === index ? { ...row, ...patch } : row));
  return <fieldset className="request-headers-editor">
    <legend>{t("headers.title")}</legend>
    <label><span>{t("headers.operation")}</span><select value={mode} onChange={event => { setVisible(false); publish(event.target.value as HeaderMode, [{ name: "", value: "" }]); }}>
      <option value="keep">{t("headers.keep")}</option><option value="replace">{t("headers.replace")}</option><option value="clear">{t("headers.clear")}</option>
    </select></label>
    {mode === "replace" && <>
      <p>{t("headers.replaceHint")}</p>
      {rows.map((row, index) => <div className="request-headers-row" key={index}>
        <label><span>{t("headers.name", { index: index + 1 })}</span><input autoComplete="off" spellCheck={false} value={row.name} onChange={event => edit(index, { name: event.target.value })} /></label>
        <label><span>{t("headers.value", { index: index + 1 })}</span><input type={visible ? "text" : "password"} autoComplete="off" spellCheck={false} value={row.value} onChange={event => edit(index, { value: event.target.value })} /></label>
        <button type="button" className="secondary-button" aria-label={t("headers.remove", { index: index + 1 })} onClick={() => publish(mode, rows.filter((_, at) => at !== index))}><Trash2 size={14} /></button>
      </div>)}
      <div className="request-headers-actions"><button type="button" className="secondary-button small" onClick={() => publish(mode, [...rows, { name: "", value: "" }])}><Plus size={14} />{t("headers.add")}</button>
        <label className="request-headers-reveal"><input type="checkbox" checked={visible} onChange={event => setVisible(event.target.checked)} />{t("headers.show")}</label></div>
      {!valid && <p role="alert">{t("headers.invalid")}</p>}
    </>}
    {mode === "clear" && <p>{t("headers.clearHint")}</p>}
  </fieldset>;
}
