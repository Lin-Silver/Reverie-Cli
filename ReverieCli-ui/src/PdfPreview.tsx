import { useEffect, useId, useRef, useState } from "react";
import { getDocument, GlobalWorkerOptions } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { useI18n } from "./i18n";

GlobalWorkerOptions.workerSrc=workerUrl;
type PdfPreviewProps={url:string;page:number;onPage:(page:number)=>void};
export function PdfPreview(props:PdfPreviewProps) {
  const [zoom,setZoom]=useState(1);
  // A new source must not show the previous PDF's page count or rendered pixels.
  return <PdfPreviewDocument key={props.url} {...props} zoom={zoom} onZoom={setZoom}/>;
}

function PdfPreviewDocument({url,page,onPage,zoom,onZoom}:PdfPreviewProps&{zoom:number;onZoom:(zoom:number)=>void}) {
  const {t,language}=useI18n();const canvas=useRef<HTMLCanvasElement>(null);
  const english = language === "en-US";
  const zoomPercentId = useId();
  const zoomPercent = `${Math.round(zoom*100)}%`;
  const zoomOutLabel = english ? "Zoom out of PDF" : "缩小 PDF 页面";
  const zoomResetLabel = english ? `${zoomPercent} · Reset PDF zoom to 100%` : `${zoomPercent} · 将 PDF 缩放重置为 100%`;
  const zoomInLabel = english ? "Zoom in on PDF" : "放大 PDF 页面";
  const [pages,setPages]=useState(0);const [error,setError]=useState("");const [loading,setLoading]=useState(true);
  useEffect(()=>{
    let cancelled=false;
    setLoading(true);setError("");
    // Capture the canvas owned by this page/zoom generation before any await.
    const element=canvas.current;
    let loadingTask:ReturnType<typeof getDocument>;
    try {
      const bytes=Uint8Array.from(atob(url.slice(url.indexOf(",")+1)),char=>char.charCodeAt(0));
      loadingTask=getDocument({data:bytes,enableXfa:false});
    } catch(failure) {
      setError(String(failure));setLoading(false);
      return;
    }
    void loadingTask.promise.then(async pdf=>{
      if(cancelled)return;
      setPages(pdf.numPages);
      const number=Math.max(1,Math.min(pdf.numPages,page));
      if(number!==page){onPage(number);return;}
      const current=await pdf.getPage(number);
      if(!element||cancelled)return;
      const viewport=current.getViewport({scale:1.25*zoom});
      element.width=viewport.width;element.height=viewport.height;
      await current.render({canvas:element,viewport}).promise;
      if(!cancelled)setLoading(false);
    }).catch(failure=>{if(!cancelled){setError(String(failure));setLoading(false);}});
    return()=>{cancelled=true;void loadingTask.destroy().catch(()=>{});};
  },[url,page,zoom,onPage]);
  return <div className="pdf-preview" aria-busy={loading}>
    <div className="workbench-toolbar">
      <button type="button" disabled={page<=1} onClick={()=>onPage(page-1)}>{t("上一页")}</button><span>{page} / {pages || "?"}</span>
      <button type="button" disabled={page>=pages} onClick={()=>onPage(page+1)}>{t("下一页")}</button>
      <button type="button" aria-label={zoomOutLabel} aria-describedby={zoomPercentId} title={zoomOutLabel} onClick={()=>onZoom(Math.max(.25,zoom-.25))}>−</button>
      <button type="button" aria-label={zoomResetLabel} title={zoomResetLabel} onClick={()=>onZoom(1)}><span id={zoomPercentId}>{zoomPercent}</span></button>
      <button type="button" aria-label={zoomInLabel} aria-describedby={zoomPercentId} title={zoomInLabel} onClick={()=>onZoom(Math.min(4,zoom+.25))}>+</button>
    </div>
    {loading && <p role="status">{t("正在加载")}</p>}
    {error && <p role="alert" className="persistent-error">{error}</p>}
    {/* Distinct canvas nodes prevent an in-flight render from repainting a newer page. */}
    <canvas key={`${page}:${zoom}`} ref={canvas} aria-label={`${t("PDF 页")} ${page}`} hidden={loading||Boolean(error)} style={{display:loading||error?"none":undefined}} />
  </div>;
}
