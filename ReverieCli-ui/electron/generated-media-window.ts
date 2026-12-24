import { BrowserWindow } from "electron";
import { randomUUID } from "node:crypto";

// The viewer only receives verified bytes in a private in-memory session.
export async function openGeneratedMedia(mime: string, bytes: Buffer, active: () => boolean): Promise<string> {
  const win = new BrowserWindow({
    show: false, autoHideMenuBar: true,
    webPreferences: {partition: "media-" + randomUUID(), sandbox: true, contextIsolation: true, nodeIntegration: false},
  });
  const protocol = win.webContents.session.protocol;
  const url = "reverie-media://preview/original";
  win.webContents.setWindowOpenHandler(() => ({action:"deny"}));
  win.webContents.on("will-navigate", event => event.preventDefault());
  protocol.handle("reverie-media", request => {
    if (!active()) return new Response(null, {status:403});
    if (request.url === url + "/player") {
      return new Response('<!doctype html><title>Reverie</title><body style="margin:0;background:#111"><video controls playsinline preload="auto" style="width:100%;height:100vh" src="/original"></video>', {
        headers: {"Content-Type":"text/html", "Content-Security-Policy":"default-src 'none'; media-src 'self'; style-src 'unsafe-inline'"},
      });
    }
    if (request.url !== url) return new Response(null, {status:404});
    const range = request.headers.get("range")?.match(/^bytes=(\d+)-(\d*)$/);
    const start = range ? Number(range[1]) : 0;
    const end = Math.min(range?.[2] ? Number(range[2]) : bytes.length - 1, bytes.length - 1);
    if (start > end) return new Response(null, {status:416});
    const headers = new Headers({"Content-Type":mime, "Cache-Control":"no-store", "Accept-Ranges":"bytes",
      "Content-Length":String(end-start+1), "X-Content-Type-Options":"nosniff"});
    if (range) headers.set("Content-Range", "bytes " + start + "-" + end + "/" + bytes.length);
    return new Response(new Uint8Array(bytes.subarray(start,end+1)), {status:range ? 206 : 200, headers});
  });
  win.once("closed", () => protocol.unhandle("reverie-media"));
  try {
    await win.loadURL(mime === "video/mp4" ? url + "/player" : url);
    if (!active()) throw new Error("Media session changed during open.");
    win.showInactive();
    return "";
  } catch (error) {
    if (!win.isDestroyed()) win.destroy();
    throw error;
  }
}
