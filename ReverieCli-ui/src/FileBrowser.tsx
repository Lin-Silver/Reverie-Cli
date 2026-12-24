import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { ChevronRight, FileText, Folder, FolderOpen, RefreshCw, Save } from "lucide-react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import type { DirectoryListing, EditorFile, Preview } from "../electron/workbench";
import { useI18n } from "./i18n";
import { parseFileLink } from "./file-links";
import { formatFilePreviewMetadata } from "./file-preview-metadata";

const PdfPreview = lazy(() => import("./PdfPreview").then(module => ({ default: module.PdfPreview })));
const drafts = new Map<string, { version: string; text: string }>();
type PendingFileOpen = { path: string; line: number; previewGeneration: number };

function moveEditorCaret(editor: HTMLTextAreaElement, line: number) {
  // The textarea includes unsaved edits and has the browser’s normalized newlines.
  const lines = editor.value.split("\n");
  const index = Number.isSafeInteger(line) ? Math.max(0, Math.min(lines.length - 1, line - 1)) : 0;
  const position = lines.slice(0, index).reduce((sum, part) => sum + part.length + 1, 0);
  editor.setSelectionRange(position, position);
  editor.scrollTop = Math.max(0, index - 3) * 22;
}

function isolatedHtml(text: string): string {
  const parsed = new DOMParser().parseFromString(text, "text/html");
  parsed.querySelectorAll("script,iframe,object,embed,link,meta,base,form").forEach(node => node.remove());
  parsed.querySelectorAll("*").forEach(node => {
    for (const attribute of [...node.attributes]) if (attribute.name.startsWith("on") || ["href", "action", "formaction", "srcdoc"].includes(attribute.name) || attribute.name === "src" && !attribute.value.startsWith("data:image/")) node.removeAttribute(attribute.name);
  });
  return `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">${parsed.documentElement.outerHTML}`;
}

export function FileBrowser({ root, sessionId, assistantId, running, requested, onDraft }: {
  root: string; sessionId?: string; assistantId?: 'aio'; running: boolean; requested: { path: string; line: number; sequence: number } | null; onDraft: (value: string) => void;
}) {
  const { t, language } = useI18n();
  // A locale change must not restart a pending preview; translate its eventual diagnostic in the current language.
  const errorLanguage = useRef(language);
  errorLanguage.current = language;
  const [directories, setDirectories] = useState<Record<string, DirectoryListing>>({});
  const [expanded, setExpanded] = useState(new Set(["."]));
  const [loading, setLoading] = useState(new Set<string>());
  const [preview, setPreview] = useState<Preview | null>(null);
  const [document, setDocument] = useState<EditorFile | null>(null);
  const [text, setText] = useState("");
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [editorNote, setEditorNote] = useState("");
  const [notice, setNotice] = useState("");
  const [line, setLine] = useState(1);
  const [zoom, setZoom] = useState(1);
  const [pending, setPendingView] = useState<PendingFileOpen | null>(null);
  const pendingOpen = useRef<PendingFileOpen | null>(null);
  const setPending = useCallback((value: PendingFileOpen | null) => {
    pendingOpen.current = value;
    setPendingView(value);
  }, []);
  const sequence = useRef(0); const mounted = useRef(true); const saving = useRef(false);
  // React's previous keyboard handler can still run before a batched preview state update.
  const openingPreview = useRef<number | null>(null);
  const writableDocument = useRef<EditorFile | null>(null);
  const source = useRef<HTMLTextAreaElement>(null);
  const previewBody = useRef<HTMLDivElement>(null);
  const dirty = Boolean(document && text !== document.text);
  const draftKey = document ? `${root}\0${document.relativePath}` : "";
  const latest = useRef({ dirty, text, document }); latest.current = { dirty, text, document };
  // A successful save updates an editable revision, not the confirmed preview owner.
  const displayedPreviewGeneration = useRef<number | null>(null);
  const queuePendingOpen = useCallback((path: string, line: number) => {
    const previewGeneration = displayedPreviewGeneration.current;
    const activeDocument = latest.current.document;
    if (previewGeneration !== null && activeDocument && writableDocument.current === activeDocument) {
      setPending({ path, line, previewGeneration });
    }
  }, [setPending]);
  const isCurrentPending = (decision: PendingFileOpen) =>
    pendingOpen.current === decision && displayedPreviewGeneration.current === decision.previewGeneration;
  const currentDecision = pending && isCurrentPending(pending) ? pending : null;
  const call = useCallback(<T,>(operation: string, payload: Record<string, unknown> = {}) => window.reverie.workbench(operation, { ...payload, projectRoot: root, sessionId, assistantId }) as Promise<T>, [root,sessionId,assistantId]);
  const directoryOwner = useRef(call);
  directoryOwner.current = call;
  const directoryReads = useRef(new Map<string, symbol>());
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; sequence.current++; directoryReads.current.clear(); }; }, []);
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => { if (drafts.size) { event.preventDefault(); event.returnValue = ""; } };
    window.addEventListener("beforeunload", warn); return () => window.removeEventListener("beforeunload", warn);
  }, []);
  const loadDirectory = useCallback(async (directory: string) => {
    if (!mounted.current || directoryOwner.current !== call) return;
    const ticket = Symbol(directory);
    directoryReads.current.set(directory, ticket);
    const ownsRead = () => mounted.current && directoryOwner.current === call && directoryReads.current.get(directory) === ticket;
    setLoading(current => new Set(current).add(directory));
    try {
      const listing = await call<DirectoryListing>("list-directory", { directory });
      if (ownsRead()) setDirectories(current => ({ ...current, [directory]: listing }));
    } catch (cause) { if (ownsRead()) setError(String(cause instanceof Error ? cause.message : cause)); }
    finally {
      if (ownsRead()) {
        directoryReads.current.delete(directory);
        setLoading(current => { const next = new Set(current); next.delete(directory); return next; });
      }
    }
  }, [call]);
  useEffect(() => { void loadDirectory("."); }, [loadDirectory]);
  const open = useCallback(async (path: string, start = 1, offset?: number) => {
    if (saving.current || !mounted.current || directoryOwner.current !== call) return;
    const request = ++sequence.current;
    const ownsPreview = () => mounted.current && directoryOwner.current === call && request === sequence.current;
    openingPreview.current = request; setBusy(true); setError(""); setNotice(""); setEditorNote("");
    try {
      let value = await call<Preview>("preview", { file: path, offset: offset ?? 0 });
      if (!ownsPreview()) return;
      let editable: EditorFile | null = null; let note = "";
      if (["text", "markdown", "html"].includes(value.kind)) {
        try { editable = await call<EditorFile>("read-file", { file: value.relativePath }); }
        catch (cause) { note = cause instanceof Error ? cause.message : String(cause); }
      }
      if (!ownsPreview()) return;
      // A source reference is not a manual page turn. If a read-only source line
      // is beyond the first page, use the existing preview operation once for
      // that exact line of the same file and verify the returned identity.
      if (offset === undefined && !editable && value.kind === "text" && !value.snapshot &&
          Number.isSafeInteger(start) && Number.isSafeInteger(value.totalLines) && start <= value.totalLines &&
          typeof value.next === "number" && Number.isSafeInteger(value.next) && start > value.next && start > 1) {
        const located = await call<Preview>("preview", { file: path, offset: start - 1 });
        if (!ownsPreview()) return;
        if (!value.relativePath || !value.version || located.relativePath !== value.relativePath || located.version !== value.version ||
            located.kind !== "text" || located.snapshot || located.offset !== start - 1 ||
            located.totalLines !== value.totalLines || typeof located.text !== "string") {
          throw new Error(errorLanguage.current === "zh-CN"
            ? "文件已变更，或无法确认请求的源代码行。请重新加载文件后重试。"
            : "The file changed or the requested source line could not be confirmed. Reload the file and try again.");
        }
        value = located;
      }
      const key = `${root}\0${value.relativePath}`;
      let draft = drafts.get(key);
      if (editable && draft?.text === editable.text) { drafts.delete(key); draft = undefined; }
      const nextDocument = editable ? { ...editable, version: draft?.version ?? editable.version } : null;
      writableDocument.current = nextDocument;
      displayedPreviewGeneration.current = request;
      if (pendingOpen.current && pendingOpen.current.previewGeneration !== request) setPending(null);
      setPreview(value); setDocument(nextDocument);
      setText(draft?.text ?? editable?.text ?? ""); setEditing(Boolean(editable && (value.kind === "text" || draft)));
      setEditorNote(note); setLine(start); setZoom(1);
      requestAnimationFrame(() => {
        if (!ownsPreview() || displayedPreviewGeneration.current !== request) return;
        if (source.current && nextDocument && writableDocument.current === nextDocument) moveEditorCaret(source.current, start);
        else if (offset === undefined && !nextDocument && value.kind === "text") {
          const pane = previewBody.current;
          const selected = pane?.querySelector<HTMLElement>(".source-line.selected");
          if (pane && selected) pane.scrollTop = Math.max(0, pane.scrollTop + selected.getBoundingClientRect().top - pane.getBoundingClientRect().top - 3 * 22);
        }
      });
    } catch (cause) { if (ownsPreview()) setError(cause instanceof Error ? cause.message : String(cause)); }
    finally {
      if (mounted.current && openingPreview.current === request) { openingPreview.current = null; setBusy(false); }
    }
  }, [call, root, setPending]);
  const select = useCallback((path: string, start?: number) => {
    if (saving.current) return;
    if (latest.current.dirty) {
      if (latest.current.document?.relativePath === path) {
        setLine(start ?? 1);
        if (source.current) {
          if (start !== undefined) moveEditorCaret(source.current, start);
          source.current.focus();
        }
      } else queuePendingOpen(path, start ?? 1);
    }
    else void open(path, start);
  }, [open, queuePendingOpen]);
  useEffect(() => { if (requested) select(requested.path, requested.line); }, [requested, select]);
  const save = async (): Promise<boolean> => {
    if (!document || !dirty || busy || running || saving.current || openingPreview.current !== null || writableDocument.current !== document) return false;
    saving.current = true; setBusy(true); setError(""); const submitted = text; const request = sequence.current;
    const ownsSave = () => mounted.current && request === sequence.current && writableDocument.current === document;
    try {
      const saved = await call<EditorFile>("save-file", { file: document.relativePath, text: submitted, version: document.version });
      if (!ownsSave()) return false;
      const acknowledged = { ...saved };
      writableDocument.current = acknowledged;
      setDocument(acknowledged);
      if (latest.current.text === submitted) drafts.delete(draftKey);
      else drafts.set(draftKey, { version: saved.version, text: latest.current.text });
      setNotice(t("文件已保存"));
      window.dispatchEvent(new CustomEvent("reverie:file-saved", { detail: { root, path: saved.relativePath } }));
      return latest.current.text === submitted;
    } catch (cause) { if (ownsSave()) setError(cause instanceof Error ? cause.message : String(cause)); return false; }
    finally { saving.current = false; if (mounted.current && request === sequence.current) setBusy(false); }
  };
  const discard = () => {
    if (!document || saving.current || openingPreview.current !== null || writableDocument.current !== document) return false;
    const reset = { ...document };
    writableDocument.current = reset;
    drafts.delete(draftKey); setDocument(reset); setText(reset.text);
    return true;
  };
  const nodes = (directory: string, depth = 0): React.ReactNode => <ul role={depth ? "group" : "tree"} aria-label={depth ? undefined : t("工作区文件")}>
    {directories[directory]?.entries.map(entry => <li key={entry.path} role="none">
      <button type="button" role="treeitem" aria-expanded={entry.directory ? expanded.has(entry.path) : undefined} aria-selected={!entry.directory && preview?.relativePath === entry.path} disabled={entry.outside} title={entry.outside ? t("链接指向工作区之外，无法打开") : entry.path} className={preview?.relativePath === entry.path ? "active" : ""} style={{ paddingLeft: 8 + depth * 14 }} onKeyDown={event => {
        if (event.defaultPrevented || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        const item = event.currentTarget;
        const row = item.parentElement;
        if (event.key === "ArrowRight") {
          event.preventDefault();
          if (!entry.directory) return;
          if (!expanded.has(entry.path)) item.click();
          else row?.querySelector<HTMLButtonElement>(':scope > ul[role="group"] > li > button[role="treeitem"]:not(:disabled)')?.focus();
        } else if (event.key === "ArrowLeft") {
          event.preventDefault();
          if (entry.directory && expanded.has(entry.path)) item.click();
          else {
            const group = row?.parentElement;
            if (group?.getAttribute("role") === "group") group.parentElement?.querySelector<HTMLButtonElement>(':scope > button[role="treeitem"]:not(:disabled)')?.focus();
          }
        } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
          event.preventDefault();
          const items = [...(item.closest(".file-explorer")?.querySelectorAll<HTMLButtonElement>('button[role="treeitem"]:not(:disabled)') ?? [])];
          const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : items.indexOf(item) + (event.key === "ArrowDown" ? 1 : -1);
          items[next]?.focus();
        }
      }} onClick={() => {
        if (!entry.directory) { select(entry.path); return; }
        setExpanded(current => { const next = new Set(current); if (next.has(entry.path)) next.delete(entry.path); else next.add(entry.path); return next; });
        if (!directories[entry.path] && !loading.has(entry.path)) void loadDirectory(entry.path);
      }}>
        {entry.directory ? <><ChevronRight size={12} className={expanded.has(entry.path) ? "expanded" : ""} />{expanded.has(entry.path) ? <FolderOpen size={14} /> : <Folder size={14} />}</> : <><span className="tree-indent" /><FileText size={14} /></>}
        <span>{entry.name}</span>{loading.has(entry.path) && <RefreshCw size={12} className="spin" />}
      </button>
      {entry.directory && expanded.has(entry.path) && nodes(entry.path, depth + 1)}
    </li>)}
    {directories[directory]?.truncated && <li role="none" className="tree-note">{t("目录条目超过 2000 项，请缩小目录")}</li>}
    {directories[directory] && !directories[directory].entries.length && <li role="none" className="tree-note">{t("空目录")}</li>}
  </ul>;

  return <div className="file-browser" onKeyDown={event => { if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") { event.preventDefault(); void save(); } }}>
    <aside className="file-explorer" aria-label={t("文件资源管理器")}><header><strong>{t("文件")}</strong><button type="button" aria-label={t("刷新文件列表")} onClick={() => { setError(""); for (const directory of expanded) void loadDirectory(directory); }}><RefreshCw size={13} /></button></header>{nodes(".")}</aside>
    <div className="file-editor-pane">
      {error && <div className="persistent-error" role="alert">{error}</div>}
      {notice && <div className="composer-status" role="status">{notice}</div>}
      {preview ? <>
        <header className="file-editor-header"><strong title={preview.relativePath}>{preview.relativePath}</strong>{dirty && <span className="unsaved-indicator">{t("未保存")}</span>}{busy && <RefreshCw size={13} className="spin" />}
          {document && <button type="button" disabled={busy || !dirty || running} title={running ? t("任务运行期间暂不可保存") : "Ctrl+S"} onClick={() => void save()}><Save size={13} />{t("保存文件")}</button>}
        </header>
        <div className="workbench-toolbar file-editor-tools">
          {document && <button type="button" aria-pressed={editing} onClick={() => setEditing(!editing)}>{t(editing ? "预览" : "编辑文件")}</button>}
          <button type="button" disabled={busy} onClick={() => dirty ? queuePendingOpen(preview.relativePath, line) : void open(preview.relativePath, line, preview.offset)}>{t("重新加载")}</button>
          <button type="button" disabled={preview.snapshot} title={preview.snapshot ? t("安全快照仅支持应用内预览") : undefined} onClick={() => void call<{ error: string }>("open-editor", { file: preview.relativePath }).then(result => { if (result.error) setError(result.error); }).catch(cause => setError(String(cause)))}>{t("系统打开")}</button>
          {preview.kind === "image" && <><button type="button" onClick={() => setZoom(Math.max(.1, zoom - .25))}>−</button><span>{Math.round(zoom * 100)}%</span><button type="button" onClick={() => setZoom(Math.min(8, zoom + .25))}>+</button></>}
          <small>{document ? `UTF-8 · ${document.newline.toUpperCase()}` : formatFilePreviewMetadata(preview, language)}</small>
        </div>
        {editorNote && <p className="editor-note" role="status">{editorNote}</p>}
        {editing && document ? <textarea ref={source} className="file-text-editor" aria-label={t("文件编辑内容")} spellCheck={false} wrap="off" value={text} onChange={event => { const value = event.target.value; setText(value); if (value === document.text) drafts.delete(draftKey); else drafts.set(draftKey, { version: document.version, text: value }); }} /> : <div ref={previewBody} className="file-preview">
          {preview.kind === "image" ? <img src={preview.url} alt={preview.relativePath} style={{ width: `${zoom * 100}%`, maxWidth: "none" }} /> : preview.kind === "pdf" ? <Suspense fallback={<p role="status">{t("正在加载")}</p>}><PdfPreview url={preview.url!} page={line} onPage={setLine} /></Suspense> : preview.kind === "html" ? <iframe title={preview.relativePath} sandbox="" srcDoc={isolatedHtml(document ? text : preview.text || "")} /> : preview.kind === "markdown" ? <div className="markdown"><ReactMarkdown remarkPlugins={[remarkGfm]} urlTransform={value => parseFileLink(value) || /^https?:\/\//i.test(value) ? value : ""} components={{ a: ({ href, children }) => <a href={href} onClick={event => { event.preventDefault(); if (!href) return; const link = parseFileLink(href); if (link) select(/^(?:[A-Za-z]:|[\\/])/.test(link.path) ? link.path : preview.relativePath.replace(/[^/\\]+$/, "") + link.path, link.line); else if (/^https?:\/\//i.test(href)) void window.reverie.openExternal(href); }}>{children}</a>, img: ({ alt }) => <span>{alt || t("图片")}</span> }}>{document ? text : preview.text || ""}</ReactMarkdown></div> : preview.kind === "unsupported" ? <p>{t("此格式可使用系统打开")}</p> : <div className="source-lines">{(document ? text : preview.text)?.split("\n").map((value, index) => <div className={`source-line ${index + preview.offset + 1 === line ? "selected" : ""}`} key={index}><button type="button" onClick={() => onDraft(`${preview.relativePath}:${index + preview.offset + 1}\n${value}\n${t("请检查这一行")}`)}>{index + preview.offset + 1}</button><code>{value}</code></div>)}</div>}
        </div>}
        {!document && preview.offset > 0 && <button type="button" onClick={() => void open(preview.relativePath, line, Math.max(0, preview.offset - 2000))}>{t("上一块")}</button>}
        {!document && preview.next !== null && <button type="button" onClick={() => void open(preview.relativePath, line, preview.next!)}>{t("下一块")}</button>}
      </> : <div className="workbench-empty"><FileText size={24} /><strong>{t("选择一个文件")}</strong><span>{t("展开左侧目录，点击文件即可查看或编辑。")}</span></div>}
    </div>
    {currentDecision && <div className="workbench-confirm" role="alertdialog" aria-label={t("文件尚未保存")} onKeyDown={event => { if (event.key === "Escape" && isCurrentPending(currentDecision)) { event.stopPropagation(); setPending(null); } }}>
      <h3>{t("文件尚未保存")}</h3><p>{t("保存当前修改后再打开，或者放弃修改。")}</p>
      <button type="button" autoFocus onClick={() => { if (isCurrentPending(currentDecision)) setPending(null); }}>{t("取消")}</button>
      <button type="button" disabled={busy} onClick={() => {
        if (!isCurrentPending(currentDecision) || !discard()) return;
        setPending(null); void open(currentDecision.path, currentDecision.line);
      }}>{t("放弃修改")}</button>
      <button type="button" disabled={busy || running} onClick={() => {
        const next = currentDecision;
        if (!isCurrentPending(next)) return;
        void save().then(success => {
          // Dismissing the dialog retracts navigation, not a save already submitted.
          if (!success || !isCurrentPending(next)) return;
          setPending(null);
          void open(next.path, next.line);
        });
      }}>{t("保存并打开")}</button>
    </div>}
  </div>;
}
