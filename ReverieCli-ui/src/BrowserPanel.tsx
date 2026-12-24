import { Fragment, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, ArrowRight, RefreshCw } from "lucide-react";
import type { PanelTab } from "../electron/desktop-browser";
import { useI18n } from "./i18n";
import { browserTabLabels } from "./browser-tab-labels";
import { formatBrowserActionFailure, formatBrowserPlacementFailure } from "./browser-panel-diagnostic";

type BrowserPanelProps = {root:string;sessionId:string;initialTabId?:string;onSelectedTabChange?:(tabId:string)=>void};
type BrowserPanelAction = "back" | "forward" | "reload" | "close";
type BrowserPanelActionError = {operation: BrowserPanelAction; message: string};
type HistoryAvailability = Pick<PanelTab, "canGoBack" | "canGoForward">;
type HistoryReceipt = HistoryAvailability & {throughListRead: number};

function historyAvailability(receipt: unknown, id: string): HistoryAvailability | undefined {
  if (!Array.isArray(receipt)) return;
  const matches = receipt.filter((row): row is Partial<PanelTab> =>
    row !== null && typeof row === "object" && row.id === id);
  if (matches.length !== 1) return;
  const {canGoBack,canGoForward} = matches[0];
  if (typeof canGoBack === "boolean" && typeof canGoForward === "boolean") return {canGoBack,canGoForward};
}
const pendingControlStyle = { opacity: .45, cursor: "default" } as const;
// Keep the explanatory live region out of the native page placement geometry.
const historyStatusStyle = { position: "absolute", width: 1, height: 1, padding: 0, margin: -1,
  overflow: "hidden", clipPath: "inset(50%)", whiteSpace: "nowrap", border: 0 } as const;

export function BrowserPanel(props: BrowserPanelProps) {
  // A new conversation must never render or place the previous conversation's tabs.
  return <SessionBrowserPanel key={JSON.stringify([props.root,props.sessionId])} {...props}/>;
}

function SessionBrowserPanel({root,sessionId,initialTabId="",onSelectedTabChange}: BrowserPanelProps) {
  const {t,language} = useI18n();
  const staleListId = useId();
  const historyStatusId = useId();
  const [tabs,setTabs] = useState<PanelTab[]>([]), [selected,setSelected] = useState(initialTabId);
  const [listError,setListError] = useState(""), [placementError,setPlacementError] = useState<string | null>(null);
  const [firstPlacementPending,setFirstPlacementPending] = useState(false);
  const [actionErrors,setActionErrors] = useState<ReadonlyMap<string, BrowserPanelActionError>>(() => new Map());
  const [listLoading,setListLoading] = useState(true);
  const [listNeedsRetry,setListNeedsRetry] = useState(false);
  const [hasConfirmedList,setHasConfirmedList] = useState(false);
  const retryList = useRef<(() => void) | null>(null);
  const retryListButton = useRef<HTMLButtonElement>(null);
  const backControl = useRef<HTMLButtonElement>(null);
  const forwardControl = useRef<HTMLButtonElement>(null);
  const reloadControl = useRef<HTMLButtonElement>(null);
  const [focusedHistory, setFocusedHistory] = useState<"back" | "forward" | "reload" | null>(null);
  const keyboardHistoryFocus = useRef<{
    tabId: string; action: symbol; direction: "back" | "forward"; button: HTMLButtonElement; listAtStart: number;
  } | null>(null);
  const listRetryFocus = useRef<HTMLButtonElement | null>(null);
  const listFailureFocus = useRef<HTMLParagraphElement | null>(null);
  const listTransitionFocus = useRef<HTMLSelectElement | HTMLParagraphElement | null>(null);
  const latestAction = useRef(new Map<string, symbol>());
  const confirmedListRevision = useRef(0);
  const startedListRevision = useRef(0);
  const [receiptHistory,setReceiptHistory] = useState<ReadonlyMap<string, HistoryReceipt>>(() => new Map());
  const displayedTab = useRef<string | undefined>(undefined);
  const pendingNavigation = useRef(new Set<string>());
  const [pendingHistory, setPendingHistory] = useState<ReadonlySet<string>>(() => new Set());
  const trackNavigation = (id: string, pending: boolean) => {
    // The ref prevents same-tick repeats; the snapshot keeps the focused controls honest.
    if (pending) pendingNavigation.current.add(id);
    else pendingNavigation.current.delete(id);
    setPendingHistory(new Set(pendingNavigation.current));
  };
  const pendingClose = useRef(new Map<string, symbol>());
  const [pendingCloseIds,setPendingCloseIds] = useState<ReadonlySet<string>>(() => new Set());
  const pendingCloseFocus = useRef<{tabId: string; action: symbol; button: HTMLButtonElement; ready: boolean} | null>(null);
  const tabToolbar = useRef<HTMLDivElement>(null);
  const toolbarEmptyFocus = useRef<HTMLButtonElement | null>(null);
  const tabPicker = useRef<HTMLSelectElement>(null);
  const emptyStatus = useRef<HTMLParagraphElement>(null);
  const slot = useRef<HTMLDivElement>(null);
  const tab = tabs.find(item => item.id === selected) ?? tabs[0];
  useEffect(() => {
    let live = true, sequence = 0, reading = false;
    const refresh = async (manual = false) => {
      if (manual && reading) return;
      // Newer list reads retire the previous reply's focus intent.
      toolbarEmptyFocus.current = null;
      reading = true;
      const current = ++sequence;
      const startedRead = ++startedListRevision.current;
      listFailureFocus.current = null;
      setListLoading(true);
      setListError("");
      try {
        const items = await window.reverie.browserPanel(root,sessionId,{operation:"list"});
        if (live && sequence === current) {
          const present = new Set(items.map(item => item.id));
          confirmedListRevision.current++;
          const keyboard = keyboardHistoryFocus.current;
          if (keyboard && startedRead > keyboard.listAtStart && displayedTab.current === keyboard.tabId
            && latestAction.current.get(keyboard.tabId) === keyboard.action
            && document.activeElement === keyboard.button) {
            const availability = historyAvailability(items,keyboard.tabId);
            const exhausted = availability && (keyboard.direction === "back" ? !availability.canGoBack : !availability.canGoForward);
            if (exhausted) {
              keyboardHistoryFocus.current = null;
              // The list already determines the new disabled state; avoid losing keyboard focus.
              setFocusedHistory("reload");
              if (reloadControl.current) {
                reloadControl.current.disabled = false;
                reloadControl.current.focus({preventScroll:true});
              }
            }
          }
          setReceiptHistory(previous => {
            if (!previous.size) return previous;
            // A read already started before the receipt can still update the list,
            // but cannot supersede its newer history flags for a remaining tab.
            const keep = [...previous].filter(([id,history]) => present.has(id) && startedRead <= history.throughListRead);
            return keep.length === previous.size ? previous : new Map(keep);
          });
          // Losing a tab ends its diagnostic lifetime, including unfinished replies.
          for (const id of latestAction.current.keys()) if (!present.has(id)) latestAction.current.delete(id);
          setActionErrors(previous => {
            if (!previous.size) return previous;
            const keep = [...previous].filter(([id]) => present.has(id));
            return keep.length === previous.size ? previous : new Map(keep);
          });
          const closing = pendingCloseFocus.current;
          if (closing) {
            if (items.some(item => item.id === closing.tabId)) closing.ready = false;
            else if (closing.ready || (displayedTab.current === closing.tabId && document.activeElement === closing.button)) {
              // Check focus before committing the list, when the last Close button can still exist.
              closing.ready = true;
            } else pendingCloseFocus.current = null;
          }
          // Keep a focused Retry mounted until the latest read actually succeeds.
          listRetryFocus.current = document.activeElement === retryListButton.current ? retryListButton.current : null;
          // A passive list update can replace the focused selector or empty state.
          const replaced = items.length ? emptyStatus.current : tabPicker.current;
          listTransitionFocus.current = document.activeElement === replaced ? replaced : null;
          const active = document.activeElement;
          toolbarEmptyFocus.current = items.length === 0 && tabPicker.current?.options.length === 1
            && active instanceof HTMLButtonElement && tabToolbar.current?.contains(active)
            && active !== pendingCloseFocus.current?.button ? active : null;
          setListNeedsRetry(false);
          // An absent ID from a confirmed list cannot jump back into selection later.
          setSelected(id => present.has(id) ? id : "");
          setTabs(items);
          setHasConfirmedList(true);
        }
      } catch (failure) {
        if (live && sequence === current) {
          // This error can replace the same status that the user was focused on.
          const previous = emptyStatus.current;
          listFailureFocus.current = document.activeElement === previous ? previous : null;
          setListError(String(failure));
          setListNeedsRetry(true);
        }
      } finally {
        if (live && sequence === current) {
          reading = false;
          setListLoading(false);
        }
      }
    };
    retryList.current = () => { void refresh(true); };
    void refresh();
    const off = window.reverie.onEvent(message => { if (message.type === "browser.tabsChanged") void refresh(); });
    return () => { retryList.current = null; toolbarEmptyFocus.current = null; live = false; off(); };
  },[root,sessionId]);
  useLayoutEffect(() => {
    if (listNeedsRetry) return;
    const previous = listRetryFocus.current;
    listRetryFocus.current = null;
    if (!previous) return;
    const active = document.activeElement;
    if (active === previous || (active === document.body && !previous.isConnected)) {
      (tabPicker.current ?? emptyStatus.current)?.focus({preventScroll: true});
    }
  },[listNeedsRetry]);
  useLayoutEffect(() => {
    if (!listNeedsRetry || listLoading) return;
    const previous = listFailureFocus.current;
    listFailureFocus.current = null;
    if (previous && !previous.isConnected && document.activeElement === document.body) {
      retryListButton.current?.focus({preventScroll: true});
    }
  },[listNeedsRetry,listLoading]);
  useLayoutEffect(() => {
    const previous = toolbarEmptyFocus.current;
    if (!previous || listLoading) return;
    toolbarEmptyFocus.current = null;
    if (!listNeedsRetry && tabs.length === 0 && !previous.isConnected && document.activeElement === document.body) {
      emptyStatus.current?.focus({preventScroll: true});
    }
  },[tabs,listLoading,listNeedsRetry]);
  const tabId = tab?.id;
  useLayoutEffect(() => {
    // Remember only the effective displayed tab, never an ID waiting on the initial read.
    if (tabId !== undefined || (!listLoading && !listNeedsRetry)) onSelectedTabChange?.(tabId ?? "");
  },[tabId,listLoading,listNeedsRetry,onSelectedTabChange]);
  useLayoutEffect(() => {
    displayedTab.current = tabId;
    return () => { displayedTab.current = undefined; };
  },[tabId]);
  useLayoutEffect(() => {
    const previous = listTransitionFocus.current;
    listTransitionFocus.current = null;
    if (previous && !previous.isConnected && document.activeElement === document.body) {
      (tabPicker.current ?? emptyStatus.current)?.focus({preventScroll: true});
    }
    // A successful IPC request alone does not change which tab the controls target.
    let closed = false;
    for (const id of pendingClose.current.keys()) {
      if (!tabs.some(item => item.id === id)) {
        pendingClose.current.delete(id);
        closed = true;
      }
    }
    if (closed) setPendingCloseIds(new Set(pendingClose.current.keys()));
    const closing = pendingCloseFocus.current;
    if (!closing?.ready) return;
    pendingCloseFocus.current = null;
    const active = document.activeElement;
    // Do not move focus if the user went to another control before the list committed.
    if (active === closing.button || (active === document.body && !closing.button.isConnected)) {
      (tabPicker.current ?? emptyStatus.current)?.focus({preventScroll: true});
    }
  },[tabs]);
  const closeBusy = tabId !== undefined && pendingCloseIds.has(tabId);
  const historyBusy = closeBusy || Boolean(tab && (tab.busy || pendingHistory.has(tab.id)));
  const history = tabId === undefined ? tab : receiptHistory.get(tabId) ?? tab;
  const keepBackFocus = focusedHistory === "back" || (backControl.current !== null && document.activeElement === backControl.current);
  const keepForwardFocus = focusedHistory === "forward" || (forwardControl.current !== null && document.activeElement === forwardControl.current);
  const keepReloadFocus = focusedHistory === "reload" || (reloadControl.current !== null && document.activeElement === reloadControl.current);

  const tabAction = (operation: BrowserPanelAction, closeButton?: HTMLButtonElement, keyboardHistoryButton?: HTMLButtonElement) => {
    if (!tab) return;
    const id = tab.id;
    const navigates = operation !== "close";
    // Keep new actions off this tab until Close fails or the list removes it.
    if (pendingClose.current.has(id)) return;
    if (navigates && (tab.busy || pendingNavigation.current.has(id)
      || (operation === "back" && !history?.canGoBack) || (operation === "forward" && !history?.canGoForward))) return;
    const current = Symbol();
    const listAtStart = confirmedListRevision.current;
    if (navigates) trackNavigation(id, true);
    else {
      pendingClose.current.set(id, current);
      setPendingCloseIds(new Set(pendingClose.current.keys()));
    }
    latestAction.current.set(id, current);
    if ((operation === "back" || operation === "forward") && keyboardHistoryButton
      && document.activeElement === keyboardHistoryButton) {
      keyboardHistoryFocus.current = {tabId:id,action:current,direction:operation,button:keyboardHistoryButton,
        listAtStart:startedListRevision.current};
    }
    if (operation === "close" && closeButton && document.activeElement === closeButton) {
      pendingCloseFocus.current = {tabId: id, action: current, button: closeButton, ready: false};
    }
    setActionErrors(previous => {
      if (!previous.has(id)) return previous;
      const next = new Map(previous);
      next.delete(id);
      return next;
    });
    void (async () => {
      try {
        const reply = await window.reverie.browserPanel(root,sessionId,{operation,tab:id});
        if (navigates && displayedTab.current === id && latestAction.current.get(id) === current
          && confirmedListRevision.current === listAtStart) {
          // A committed list already seen during this action takes precedence.
          const availability = historyAvailability(reply,id);
          if (availability) {
            const exhausted = operation === "back" ? !availability.canGoBack
              : operation === "forward" && !availability.canGoForward;
            // Transfer a retained keyboard focus before disabling its direction.
            if (exhausted && keyboardHistoryButton && document.activeElement === keyboardHistoryButton) {
              setFocusedHistory("reload");
              if (reloadControl.current) {
                reloadControl.current.disabled = false;
                reloadControl.current.focus({preventScroll:true});
              }
            }
            const throughListRead = startedListRevision.current;
            setReceiptHistory(previous => new Map(previous).set(id,{...availability,throughListRead}));
          }
        }
      }
      catch (failure) {
        if (pendingClose.current.get(id) === current) {
          pendingClose.current.delete(id);
          setPendingCloseIds(new Set(pendingClose.current.keys()));
        }
        if (pendingCloseFocus.current?.action === current && !pendingCloseFocus.current.ready) {
          pendingCloseFocus.current = null;
        }
        // Keep an already displayed diagnostic with its tab; ignore failures that finish away from it.
        if (displayedTab.current === id && latestAction.current.get(id) === current) {
          const detail = {operation, message: String(failure)};
          setActionErrors(previous => new Map(previous).set(id, detail));
        }
      } finally {
        if (keyboardHistoryFocus.current?.action === current) keyboardHistoryFocus.current = null;
        if (latestAction.current.get(id) === current) latestAction.current.delete(id);
        if (navigates) trackNavigation(id, false);
      }
    })();
  };
  useLayoutEffect(() => {
    setPlacementError(null);
    setFirstPlacementPending(false);
    const element = slot.current;
    if (!element || !tabId) return;
    let live = true, sequence = 0, firstPlacementSettled = false;
    const settle = () => {
      firstPlacementSettled = true;
      setFirstPlacementPending(false);
    };
    const place = () => {
      const current = ++sequence;
      const rect = element.getBoundingClientRect(), x = Math.ceil(rect.left), y = Math.ceil(rect.top);
      const width = Math.floor(Math.min(innerWidth,rect.right))-x, height = Math.floor(Math.min(innerHeight,rect.bottom))-y;
      if (width<1 || height<1 || x<0 || y<0) {
        setFirstPlacementPending(false);
        void window.reverie.browserPanel(root,sessionId,{operation:"hide"}).catch(() => {}); return;
      }
      // A selected tab can be listed before its initial display is acknowledged.
      if (!firstPlacementSettled) setFirstPlacementPending(true);
      void window.reverie.browserPanel(root,sessionId,{operation:"show",tab:tabId,bounds:{x,y,width,height}})
        .then(() => { if (live && sequence === current) { settle(); setPlacementError(null); } },
          failure => { if (live && sequence === current) { settle(); setPlacementError(String(failure ?? "")); } });
    };
    const observer = new ResizeObserver(place);
    observer.observe(element); window.addEventListener("resize",place); window.addEventListener("scroll",place,true); place();
    return () => {
      live = false; observer.disconnect();
      window.removeEventListener("resize",place); window.removeEventListener("scroll",place,true);
      void window.reverie.browserPanel(root,sessionId,{operation:"hide"}).catch(() => {});
    };
  },[root,sessionId,tabId]);
  const listFailure = !listLoading && listNeedsRetry ? (listError.trim() ? listError : t("执行失败")) : "";
  const selectedError = tabId === undefined ? undefined : actionErrors.get(tabId);
  const actionFailure = formatBrowserActionFailure(selectedError, t("执行失败"), t("重新加载"));
  const placementFailure = formatBrowserPlacementFailure(placementError, selectedError?.message,
    language === "en-US" ? "The browser view could not be shown. No error details were returned." : "浏览器视图显示失败；未返回错误详情。");
  // List, selected action and selected placement can fail independently. Deduplicate only identical host details.
  const errors = [...new Set([actionFailure, listFailure, placementFailure].filter(Boolean))];
  const staleListDescription = hasConfirmedList && listNeedsRetry
    ? tabs.length === 0
      ? language === "en-US" ? "The last confirmed tab list was empty. The current list is unconfirmed." : "\u4e0a\u6b21\u786e\u8ba4\u7684\u6807\u7b7e\u5217\u8868\u4e3a\u7a7a\u3002\u5f53\u524d\u5217\u8868\u5c1a\u672a\u786e\u8ba4\u3002"
      : language === "en-US" ? "Showing the last confirmed tab list." : "\u663e\u793a\u4e0a\u6b21\u6210\u529f\u8bfb\u53d6\u7684\u6807\u7b7e\u5217\u8868\u3002"
    : "";
  const historyDescription = historyBusy
    ? language === "en-US" ? "Back, Forward and Reload are currently unavailable on this tab." : "当前标签页暂不能后退、前进或重新加载。"
    : "";
  const historyDescribedBy = historyDescription ? historyStatusId : undefined;
  const pickerDescribedBy = [staleListDescription ? staleListId : "", historyDescribedBy].filter(Boolean).join(" ") || undefined;
  const tabPickerLabel = t("浏览器标签页");
  const tabLabels = browserTabLabels(tabs, tabPickerLabel);
  return <div className="browser-panel">
    {errors.length > 0 && <p role="alert">
      {errors.map((detail, index) => <Fragment key={detail}>{index > 0 && <br/>}{detail}</Fragment>)}
    </p>}
    {listNeedsRetry && <div className="workbench-toolbar">
      <button type="button" ref={retryListButton} aria-disabled={listLoading || undefined} style={listLoading ? pendingControlStyle : undefined} aria-describedby={staleListDescription ? staleListId : undefined}
        onClick={() => retryList.current?.()}>{t("重试")} · {tabPickerLabel}</button>
      {staleListDescription && <span id={staleListId}>{staleListDescription}</span>}
    </div>}
    {tab ? <><div ref={tabToolbar} className="workbench-toolbar">
      <span id={historyStatusId} aria-live="polite" aria-atomic="true" style={historyStatusStyle}>{historyDescription}</span>
      {/* A transient busy state must not blur the keyboard-focused history button. */}
      <button type="button" ref={backControl} aria-label={t("后退")} title={t("后退")} disabled={!history?.canGoBack || (historyBusy && !keepBackFocus)} aria-disabled={historyBusy || undefined} aria-describedby={historyDescribedBy} style={historyBusy ? pendingControlStyle : undefined} onFocus={() => setFocusedHistory("back")} onBlur={() => setFocusedHistory(current => current === "back" ? null : current)} onClick={event => tabAction("back",undefined,event.detail===0?event.currentTarget:undefined)}><ArrowLeft size={16}/></button>
      <button type="button" ref={forwardControl} aria-label={t("前进")} title={t("前进")} disabled={!history?.canGoForward || (historyBusy && !keepForwardFocus)} aria-disabled={historyBusy || undefined} aria-describedby={historyDescribedBy} style={historyBusy ? pendingControlStyle : undefined} onFocus={() => setFocusedHistory("forward")} onBlur={() => setFocusedHistory(current => current === "forward" ? null : current)} onClick={event => tabAction("forward",undefined,event.detail===0?event.currentTarget:undefined)}><ArrowRight size={16}/></button>
      <button type="button" ref={reloadControl} aria-label={t("重新加载")} title={t("重新加载")} disabled={historyBusy && !keepReloadFocus} aria-disabled={historyBusy || undefined} aria-describedby={historyDescribedBy} style={historyBusy ? pendingControlStyle : undefined} onFocus={() => setFocusedHistory("reload")} onBlur={() => setFocusedHistory(current => current === "reload" ? null : current)} onClick={() => tabAction("reload")}><RefreshCw size={16}/></button>
      <select ref={tabPicker} aria-label={tabPickerLabel} aria-describedby={pickerDescribedBy} title={tabLabels[tabs.indexOf(tab)]} value={tab.id} onChange={event => {
        if (event.target.value !== tab.id) {
          pendingCloseFocus.current = null;
          keyboardHistoryFocus.current = null;
        }
        setSelected(event.target.value);
      }}>
        {tabs.map((item, index) => <option key={item.id} value={item.id}>{tabLabels[index]}</option>)}
      </select>
      <button type="button" aria-disabled={closeBusy || undefined} style={closeBusy ? pendingControlStyle : undefined}
        onKeyDown={event => {
          // Do not interpret a held activation key as a new Close on the next tab.
          if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
        }}
        onClick={event => tabAction("close",event.currentTarget)}>{t("关闭标签页")}</button>
    </div><div className="browser-page-slot" ref={slot}>
      {firstPlacementPending && <div className="workbench-loading" role="status">{t("正在加载视图…")}</div>}
    </div></> : listFailure ? null
      : <p ref={emptyStatus} className="workbench-empty" role="status" tabIndex={-1}>{t(listLoading ? "正在加载…" : "此会话尚无浏览器标签页。")}</p>}
  </div>;
}
