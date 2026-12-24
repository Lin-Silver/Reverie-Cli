import { generatedFile, isGeneratedMedia, type Original } from "./generated-media";
import { openGeneratedMedia } from "./generated-media-window";
import { ViewInstances } from "./view-interactions";
import { app, BrowserWindow, clipboard, dialog, ipcMain, nativeImage, nativeTheme, Notification, protocol, shell, Tray } from "electron";
import { assertCoreAction, assertCoreResponse, normalizeCorePayload } from "./core-actions";
import { spawn } from "node:child_process";
import { appendFile, copyFile, readFile, rm, stat, writeFile } from "node:fs/promises";
import { existsSync, mkdirSync } from "node:fs";
import path from "node:path";
import { createHash, randomUUID } from "node:crypto";
import { pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";
import {
  findRepositoryCoreRoot,
  kernelExecutableName,
  packagedExecutableHome,
  packagedKernelPath,
  packagedRuntimeRoot,
} from "./runtime-paths";
import { resolveKernelSelection, TRUSTED_KERNELS_FILENAME } from "./kernel-resolver";
import { parseDesktopLaunchOptions, resolveDesktopStartupMode } from "./launch-options";
import { normalizeThemePreference, type ThemePreference, windowAppearance } from "./appearance";
import { createWindowTray, showWindow } from "./window-tray";
import { CoreBridge } from "./core-bridge";
import { DesktopBrowser, type BrowserPanelCommand } from "./desktop-browser";
import { createGitBranch, getGitWorkspaceStatus, switchGitBranch } from "./git-workspace";
import { importAttachments, saveClipboardImage, validateAttachments, type ComposerAttachment } from "./attachments";
import { saveSessionExport, type SessionExportRequest } from "./session-export";
import { gitSnapshot, gitPatch, gitMutate, gitCommit, gitPushPlan, gitPush, gitOutput, readPreview, listDirectory, readEditorFile, saveEditorFile, type DiffScope, type PushPlan } from "./workbench";
import { computerImagePreview } from "./computer-image-preview";
import { TerminalManager, TerminalCommandNotStartedError, RunJournal, actions, saveActions, loadGoal, saveGoal, goalInstructions, readJson, atomicJson, type ProjectAction, type Goal, type LocalNotification } from "./session-workspace";
import { isolateTask, incorporateTask } from './task-isolation';
import { verificationEvidence } from './task-verification';
import { AiOHost } from './aio-host';
import { acceptancePrompt, hostResumeContract } from './host-resume';
import { ExecutionCoordinator } from "./execution-coordinator";
import { WorkerPool } from "./worker-pool";
import { createManaged, listManaged, copyPlan, archivePlan, archiveManaged, restoreManaged, workingSnapshot } from "./isolated-workspaces";
import {
  activateWorkspaceInPlace,
  isWorkspaceDirectory,
  pathIsWithin,
  samePath,
} from "./workspace-lifecycle";
import {
  mergeUiPreferences,
  effectiveUiPreferences,
  initializeUiPreferences,
  normalizeUiVariant,
  normalizeUiPreferences,
  uiThemePreference,
  type StoredUiPreferences,
} from "./preferences";
import { VIEW_SCHEME, ViewHost } from "./view-host";
import { attachViewFrameGuards, attachViewSession, createViewGuardLog } from "./view-session";
import { prepareViewResolution } from "./view-resolve";
import { runIsolationProbe } from "./view-isolation-runner";

type JsonRecord = Record<string, unknown>;
type DesktopSettings = {
  projectRoot?: string;
  workspaceRoots?: string[];
  coreAppRoot?: string;
  theme?: ThemePreference;
  ui?: StoredUiPreferences;
};

const desktopStartedAt = Date.now();
const uiRoot = path.resolve(__dirname, "..");
const launchOptions = parseDesktopLaunchOptions(process.argv);

// Generative views are served from their own scheme so they never share the application's
// origin. It is a standard, secure scheme that obeys CSP and cannot fetch or run a service
// worker; privileges must be declared before the app becomes ready.
protocol.registerSchemesAsPrivileged([
  {scheme: "reverie-media", privileges: {standard: true, secure: true, stream: true}},
  {
    scheme: VIEW_SCHEME,
    privileges: {
      standard: true,
      secure: true,
      supportFetchAPI: false,
      corsEnabled: false,
      bypassCSP: false,
      allowServiceWorkers: false,
      stream: false,
    },
  },
]);
const ownsDesktopInstance = launchOptions.tui || app.requestSingleInstanceLock();
if (!ownsDesktopInstance) app.quit();
const outerExecutableDirectory = process.env.PORTABLE_EXECUTABLE_DIR
  || (process.env.APPIMAGE ? path.dirname(process.env.APPIMAGE) : undefined);
const executableHome = packagedExecutableHome(process.execPath, outerExecutableDirectory);
const runtimeRoot = app.isPackaged
  ? packagedRuntimeRoot(executableHome)
  : path.resolve(process.env.REVERIE_DESKTOP_RUNTIME_ROOT || path.join(uiRoot, ".runtime"));
const runtimePaths = {
  root: runtimeRoot,
  userData: path.join(runtimeRoot, "user-data"),
  sessionData: path.join(runtimeRoot, "session-data"),
  cache: path.join(runtimeRoot, "cache"),
  logs: path.join(runtimeRoot, "logs"),
  temp: path.join(runtimeRoot, "temp"),
  crashDumps: path.join(runtimeRoot, "crash-dumps"),
  backgrounds: path.join(runtimeRoot, "backgrounds"),
  views: path.join(runtimeRoot, "views"),
  settings: path.join(runtimeRoot, "desktop-settings.json"),
};

for (const [key, value] of Object.entries(runtimePaths)) {
  if (key !== "settings") {
    awaitDirectory(value);
  }
}

app.setPath("userData", runtimePaths.userData);
app.setPath("sessionData", runtimePaths.sessionData);
app.setPath("cache", runtimePaths.cache);
app.setPath("logs", runtimePaths.logs);
app.setPath("temp", runtimePaths.temp);
app.setPath("crashDumps", runtimePaths.crashDumps);
app.commandLine.appendSwitch("disk-cache-dir", runtimePaths.cache);
process.env.TEMP = runtimePaths.temp;
process.env.TMP = runtimePaths.temp;

function awaitDirectory(directory: string): void {
  mkdirSync(directory, { recursive: true });
}

function internalKernelPath(): string {
  return app.isPackaged
    ? packagedKernelPath(process.execPath)
    : path.resolve(uiRoot, "..", process.env.CARGO_TARGET_DIR || "ReverieCli-rs/target", "release", kernelExecutableName());
}

let activeKernelPath = internalKernelPath();
const viewHost = new ViewHost({ root: runtimePaths.views });
const viewGuardLog = createViewGuardLog();
const knownWorkspaceRoots = new Set<string>();

async function selectKernelPath(preferExternal = true): Promise<string> {
  if (!app.isPackaged) return internalKernelPath();
  const selection = await resolveKernelSelection({
    internalPath: internalKernelPath(),
    externalHome: executableHome,
    manifestPath: path.join(app.getAppPath(), "dist-electron", TRUSTED_KERNELS_FILENAME),
    preferExternal,
  });
  activeKernelPath = selection.path;
  void log(`Kernel selected (${selection.source}): ${selection.path}; ${selection.reason}`);
  return selection.path;
}

function defaultCoreAppRoot(): string {
  if (!app.isPackaged) return path.dirname(internalKernelPath());
  return executableHome;
}

async function log(message: string): Promise<void> {
  const line = `[${new Date().toISOString()}] ${message}\n`;
  await appendFile(path.join(runtimePaths.logs, "desktop.log"), line, "utf8").catch(() => undefined);
}

async function readDesktopSettings(): Promise<DesktopSettings> {
  try {
    const settings = JSON.parse(await readFile(runtimePaths.settings, "utf8")) as DesktopSettings;
    return { ...settings, ui: initializeUiPreferences(settings.ui, true) };
  } catch {
    return { ui: initializeUiPreferences(undefined, existsSync(runtimePaths.settings)) };
  }
}

async function saveDesktopSettings(settings: DesktopSettings): Promise<void> {
  await atomicJson(runtimePaths.settings, settings);
}

let desktopSettingsQueue: Promise<void> = Promise.resolve();

async function mutateDesktopSettings(
  mutate: (settings: DesktopSettings) => DesktopSettings,
): Promise<DesktopSettings> {
  let updated: DesktopSettings = {};
  const operation = desktopSettingsQueue.then(async () => {
    updated = mutate(await readDesktopSettings());
    await saveDesktopSettings(updated);
  });
  desktopSettingsQueue = operation.then(() => undefined, () => undefined);
  await operation;
  return updated;
}

async function updateDesktopSettings(patch: DesktopSettings): Promise<DesktopSettings> {
  return mutateDesktopSettings((settings) => ({ ...settings, ...patch }));
}

const ratsDiscoveryRoots = String(process.env.REVERIE_RATS_DISCOVERY_ROOTS ?? "")
  .split(path.delimiter)
  .map((item) => item.trim())
  .filter(Boolean);
const RATS_PROVIDER_DISCOVERY_ADAPTERS: Record<string, () => string[]> = {
  // The production registry currently has only this verified provider adapter.
  "reverie.engine": () => [
    path.join(executableHome, "ReverieLocal", "RATS", "Services"),
    ...(!app.isPackaged
      ? [path.resolve(uiRoot, "..", "..", "Reverie Engine", "Reverie Engine", "bin", "ReverieLocal", "RATS", "Services")]
      : []),
  ],
};
for (const resolveRoots of Object.values(RATS_PROVIDER_DISCOVERY_ADAPTERS)) {
  ratsDiscoveryRoots.push(...resolveRoots());
}

const bridgeEnvironment = { settingsPath: runtimePaths.settings, tempRoot: runtimePaths.temp, discoveryRoots: ratsDiscoveryRoots, log: (message: string) => { void log(message); } };

function rememberProject(preferences: StoredUiPreferences, projectRoot: string): StoredUiPreferences {
  const resolved = path.resolve(projectRoot);
  const recentProjects = [
    resolved,
    ...preferences.recentProjects.filter((item) => !samePath(item, resolved)),
  ].filter(isWorkspaceDirectory).slice(0, 12);
  return { ...preferences, recentProjects };
}

const PROJECT_DELETION_UNAVAILABLE = "Project data deletion is unavailable in this build. No project records were changed.";

function attachmentRoot(requested?: string): string {
  if (!bridge) throw new Error("Reverie core bridge is not initialized.");
  const root = path.resolve(requested || bridge.getProjectRoot());
  if (!samePath(root, bridge.getProjectRoot()) && !knownWorkspaceRoots.has(root.toLowerCase())) throw new Error("Select this workspace before accessing its files.");
  return root;
}

function attachmentDetails(projectRoot: string, items: ComposerAttachment[]): ComposerAttachment[] {
  return items.map(item => {
    if (item.status !== "ready" || !/\.(png|jpe?g|gif|bmp|webp)$/i.test(item.relativePath)) return item;
    const image = nativeImage.createFromPath(path.join(projectRoot, item.relativePath));
    if (image.isEmpty()) return item;
    const { width, height } = image.getSize();
    return { ...item, width, height, thumbnail: image.resize({ width: 96 }).toDataURL() };
  });
}

function uiPreferencesPayload(preferences: StoredUiPreferences): JsonRecord {
  preferences = effectiveUiPreferences(preferences);
  const backgroundPath = preferences.backgroundPath && existsSync(preferences.backgroundPath)
    ? preferences.backgroundPath
    : "";
  const { backgroundPath: _storedPath, liquidGlassAppearance: _glass, ...rest } = preferences;
  return {
    ...rest,
    backgroundUrl: backgroundPath
      ? pathToFileURL(backgroundPath).href
      : "",
    backgroundName: backgroundPath ? path.basename(backgroundPath) : "",
  };
}

function appearancePayload(): { theme: ThemePreference; resolved: "dark" | "light" } {
  return {
    theme: normalizeThemePreference(nativeTheme.themeSource),
    resolved: nativeTheme.shouldUseDarkColors ? "dark" : "light",
  };
}

function applyWindowAppearance(): void {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const appearance = windowAppearance(nativeTheme.shouldUseDarkColors);
  mainWindow.setBackgroundColor(appearance.backgroundColor);
  if (process.platform === "win32") {
    mainWindow.setTitleBarOverlay({
      color: appearance.overlayColor,
      symbolColor: appearance.symbolColor,
    height: 58,
    });
  }
}

let mainWindow: BrowserWindow | null = null;
let windowTray: Tray | null = null;
let aioHost:AiOHost|null=null;
let quitRequested = false;
let quitDialogOpen = false;
let bridge: CoreBridge | null = null;
let desktopBrowser: DesktopBrowser | null = null;
const terminals = new TerminalManager(message => mainWindow?.webContents.send("core:event", message));
const journal = new RunJournal();
const executors = new Map<string, { worker: CoreBridge; root: string; sessionId: string; runId: string; nativeRunId?: string; interactionId?: string; assistantId?: 'aio' }>();
const compactions = new Map<string, { worker: CoreBridge; root: string; sessionId: string; runId: string; assistantId?: 'aio' }>();
const workerPool = new WorkerPool<CoreBridge>(4, worker => worker.stop("Idle kernel released.", true));
const approvalOwners = new Map<string, string>();
const questionOwners = new Map<string, string>();
const stopBeforeStart = new Set<string>();
const viewInstances = new ViewInstances(interactionId => {
  for (const [leaseId, executor] of executors) {
    if (executor.interactionId !== interactionId || stopBeforeStart.has(leaseId)) continue;
    stopBeforeStart.add(leaseId);
    // A shared bridge can be busy with an unrelated prompt. Before run.started
    // the event handler below owns cancellation of this specific callback.
    if (executor.nativeRunId && executor.worker.hasActivePrompt()) {
      void executor.worker.request("stopPrompt", {
        projectRoot: executor.root, sessionId: executor.sessionId, runId: executor.nativeRunId,
      }).catch(error => log(`View callback stop failed: ${String(error)}`));
    }
  }
});
const coordinator = new ExecutionCoordinator(entries => mainWindow?.webContents.send("core:event", { type: "executors.changed", entries, maximum: 4 }));
const notificationFile = path.join(runtimeRoot, "notifications.json");
let notifications: LocalNotification[] = [];
let notificationMuted = false;
async function publishNotification(projectRoot: string, sessionId: string, runId: string, kind: string, title: string, body: string, assistantId?: 'aio'): Promise<void> {
  const id = `${runId}:${kind}`;
  if (notifications.some(item => item.id === id)) return;
  const item: LocalNotification = { id, projectRoot, sessionId, assistantId, runId, kind, title, body, createdAt: new Date().toISOString(), read: false, osState: notificationMuted ? "muted" : "not requested" };
  notifications.unshift(item); await atomicJson(notificationFile, notifications);
  mainWindow?.webContents.send("core:event", { type: "notification.changed", notification: item });
  if (notificationMuted || (mainWindow?.isFocused() && !mainWindow.isMinimized())) return;
  if (!Notification.isSupported()) { item.osState = "unsupported"; await atomicJson(notificationFile, notifications); return; }
  try {
    const notification = new Notification({ title, body: body.slice(0, 220) });
    item.osState = "requested; OS delivery unconfirmed";
    notification.on("show", () => { item.osState = "shown"; void atomicJson(notificationFile, notifications).catch(error=>log(`Notification save failed: ${String(error)}`)); });
    notification.on("failed", (_event, error) => { item.osState = `failed: ${error}`; void atomicJson(notificationFile, notifications).catch(error=>log(`Notification save failed: ${String(error)}`)); });
    notification.on("click", () => { focusMainWindow(); mainWindow?.webContents.send("core:event", { type: "notification.open", notification: item }); });
    notification.show(); await atomicJson(notificationFile, notifications);
  } catch (error) { item.osState = `failed: ${String(error)}`; await atomicJson(notificationFile, notifications); }
}

if (!launchOptions.tui) {
  app.on("second-instance", (_event, argv, workingDirectory) => {
    const options = parseDesktopLaunchOptions(argv, workingDirectory);
    if (options.projectRoot && isWorkspaceDirectory(options.projectRoot)) {
      if (bridge) {
        void activateWorkspace(options.projectRoot).catch((error) => {
          void log(`Second-instance workspace switch failed: ${error instanceof Error ? error.message : String(error)}`);
        });
      } else {
        void updateDesktopSettings({ projectRoot: options.projectRoot });
      }
    }
    if (mainWindow) showWindow(mainWindow);
  });
}

function localizedUiText(language: StoredUiPreferences["language"], chinese: string, english: string): string {
  return language === "en-US" ? english : chinese;
}

async function requestAppQuit(): Promise<void> {
  if (quitDialogOpen || quitRequested) return;
  const active = coordinator.list();
  const manual = terminals.active();
  if (mainWindow && (active.length || manual.length)) {
    quitDialogOpen = true;
    try {
      showWindow(mainWindow);
      const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
      const result = await dialog.showMessageBox(mainWindow, {
        type: "warning", title: "Reverie",
        message: localizedUiText(preferences.language, "退出会结束后台任务和用户终端。", "Quitting ends background tasks and user terminals."),
        detail: [...active.map(item => `${item.projectRoot}\n${item.sessionId} · ${item.state} · PID ${item.pid || "?"}`), ...manual.map(item => `${item.cwd}\n${item.sessionId} · PID ${item.pid}`)].join("\n\n"),
        buttons: [localizedUiText(preferences.language, "保留运行", "Keep running"), localizedUiText(preferences.language, "退出并结束进程", "Quit and end processes")],
        defaultId: 0, cancelId: 0,
      });
      if (result.response !== 1) return;
    } finally {
      quitDialogOpen = false;
    }
  }
  app.quit();
}

async function activateWorkspace(projectRoot: string): Promise<string> {
  if (!bridge) throw new Error("Reverie core bridge is not initialized.");
  viewInstances.clear();
  viewHost.releaseAll();
  const resolved = await activateWorkspaceInPlace(bridge, projectRoot, async (nextProjectRoot) => {
    knownWorkspaceRoots.add(path.resolve(nextProjectRoot).toLowerCase());
    await mutateDesktopSettings((settings) => ({
      ...settings,
      projectRoot: nextProjectRoot,
      workspaceRoots:[...new Set([...(settings.workspaceRoots || []),nextProjectRoot])],
      ui: rememberProject(normalizeUiPreferences(settings.ui), nextProjectRoot),
    }));
  });
  void log(`Workspace switched in the existing core process: ${resolved}`);
  return resolved;
}

async function createWindow(): Promise<void> {
  const executable = await selectKernelPath(false);
  const settings = await readDesktopSettings();
  nativeTheme.themeSource = uiThemePreference(normalizeUiPreferences(settings.ui), settings.theme);
  const appearance = windowAppearance(nativeTheme.shouldUseDarkColors);
  const repositoryCoreRoot = app.isPackaged ? findRepositoryCoreRoot(executableHome) : null;
  const defaultProjectRoot = app.isPackaged
    ? (repositoryCoreRoot ? path.dirname(repositoryCoreRoot) : executableHome)
    : path.resolve(uiRoot, "..");
  const projectRoot = launchOptions.projectRoot && isWorkspaceDirectory(launchOptions.projectRoot)
    ? path.resolve(launchOptions.projectRoot)
    : settings.projectRoot && isWorkspaceDirectory(settings.projectRoot)
      ? path.resolve(settings.projectRoot)
      : defaultProjectRoot;
  const coreAppRoot =
    settings.coreAppRoot && existsSync(settings.coreAppRoot)
      ? path.resolve(settings.coreAppRoot)
      : defaultCoreAppRoot();
  await mutateDesktopSettings((current) => ({
    ...current,
    projectRoot,
    ui: rememberProject(normalizeUiPreferences(current.ui), projectRoot),
  }));

  mainWindow = new BrowserWindow({
    width: 1500,
    height: 960,
    minWidth: 1080,
    minHeight: 700,
    backgroundColor: appearance.backgroundColor,
    show: false,
    title: "Reverie",
    titleBarStyle: "hidden",
    titleBarOverlay: {
      color: appearance.overlayColor,
      symbolColor: appearance.symbolColor,
      height: 58,
    },
    icon: app.isPackaged
      ? process.platform === "win32"
        ? path.join(process.resourcesPath, "reverie.ico")
        : undefined
      : path.resolve(uiRoot, "..", "ReverieCli-py", "reverie.ico"),
    webPreferences: {
      preload: path.join(__dirname, "preload.js"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      spellcheck: true,
    },
  });

  knownWorkspaceRoots.add(path.resolve(projectRoot).toLowerCase());
  for(const root of [...(settings.workspaceRoots || []),...normalizeUiPreferences(settings.ui).recentProjects])if(isWorkspaceDirectory(root))knownWorkspaceRoots.add(path.resolve(root).toLowerCase());
  const viewOwnerWindow = mainWindow;
  const viewOwnerBridge = bridge = new CoreBridge(projectRoot, coreAppRoot, executable, (message) => {
    // Reserve the host-only top-level marker; native notifications are prompt.event.
    if (message.type !== "desktop.view-bridge-closed" && mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.webContents.send("core:event", message);
    }
  }, bridgeEnvironment);
  viewOwnerBridge.onPassiveViewBridgeClosed = (notice) => {
    if (bridge !== viewOwnerBridge || mainWindow !== viewOwnerWindow || viewOwnerWindow.isDestroyed()) return;
    viewInstances.clear();
    viewHost.releaseAll();
    viewOwnerWindow.webContents.send("core:event", notice);
  };
  desktopBrowser = new DesktopBrowser(mainWindow, bridge, message => { void log(message); });
  void bridge.start().catch((error) => log(`Core startup failed: ${error instanceof Error ? error.message : String(error)}`));

  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//i.test(url)) void shell.openExternal(url);
    return { action: "deny" };
  });
  // Generative-view boundaries apply to the entire session hosting the frames.
  attachViewSession(mainWindow.webContents.session, viewHost, viewGuardLog);
  attachViewFrameGuards(mainWindow.webContents, viewHost, viewGuardLog);
  mainWindow.webContents.on("before-input-event", (_event, input) => {
    if (input.type === "keyDown" && input.key === "Escape" && mainWindow?.webContents.focusedFrame?.url.startsWith("reverie-view:")) {
      mainWindow.webContents.send("core:event", { type: "view.escape" });
    }
  });
  mainWindow.webContents.on("will-navigate", (event, url) => {
    const current = mainWindow?.webContents.getURL() ?? "";
    if (url !== current) {
      event.preventDefault();
      if (/^https?:\/\//i.test(url)) void shell.openExternal(url);
    }
  });
  const retireWindowViews = () => {
    if (mainWindow !== viewOwnerWindow || bridge !== viewOwnerBridge) return;
    viewInstances.clear();
    viewHost.releaseAll();
  };
  mainWindow.webContents.on("render-process-gone", retireWindowViews);
  mainWindow.webContents.on("did-start-navigation", (event, _url, isInPlace, isMainFrame) => {
    if ((event.isMainFrame ?? isMainFrame) && !(event.isSameDocument ?? isInPlace)) retireWindowViews();
  });
  mainWindow.once("ready-to-show", () => mainWindow?.show());
  windowTray?.destroy();
  windowTray = createWindowTray(
    mainWindow, path.join(uiRoot, "dist", "reverie-mark.png"),
    normalizeUiPreferences(settings.ui).language,
    () => quitRequested,
    () => void requestAppQuit().catch(error => log(`Quit confirmation failed: ${String(error)}`)),
    () => {void (async()=>{if(!bridge)return;const state=(await bridge.request('aioState',{assistantId:'aio'})).aio as JsonRecord;if(state.enabled){await bridge.request('aioControl',{assistantId:'aio',changes:{paused:!state.paused}});await aioHost?.controlsChanged();}})().catch(error=>log(`AiO tray control failed: ${String(error)}`));},
  );
  applyWindowAppearance();
  await bridge.request("hello");
  if(!aioHost && bridge.supports("aioState")){
    let judgmentWorker:CoreBridge|null=null;
    let judgmentRoot='';
    let judgmentGeneration=0;
    const request=async(action:string,payload:JsonRecord)=>{if(!bridge)throw new Error('Reverie is closing.');return bridge.request(action,payload);};
    const decide=async(action:string,payload:JsonRecord)=>{
      if(!bridge)throw new Error('Reverie is closing.');const root=bridge.getProjectRoot();
      judgmentRoot=root;const generation=judgmentGeneration;
      const lease=await coordinator.acquire(root,'aio-judgment',true);const key=JSON.stringify([root,'aio-judgment']);let worker:CoreBridge|null=null;
      try{if(generation!==judgmentGeneration)throw new Error('AiO judgment cancelled.');worker=(await workerPool.acquire(key,()=>new CoreBridge(root,bridge!.getCoreAppRoot(),activeKernelPath,()=>{},bridgeEnvironment))).worker;judgmentWorker=worker;if(generation!==judgmentGeneration)throw new Error('AiO judgment cancelled.');await worker.request('initialize',{projectRoot:root,deferPayloads:true});return await worker.request(action,payload);}
      finally{judgmentWorker=null;if(worker)await workerPool.release(key,worker,false);coordinator.release(lease.id);}
    };
    aioHost=new AiOHost(request,decide,(action,payload)=>executeCoreRequest(assertCoreAction(action),payload),()=>[...knownWorkspaceRoots],message=>{if(mainWindow){showWindow(mainWindow);mainWindow.webContents.send('core:event',{type:'aio.open',project_root:message.root,session_id:message.branch,assistant_id:'aio'});}},event=>{void log(JSON.stringify(event));mainWindow?.webContents.send('core:event',event);},async()=>{judgmentGeneration++;coordinator.cancelQueued(judgmentRoot,'aio-judgment');await judgmentWorker?.stop('AiO judgment cancelled.');});
    aioHost.start();
  }

  const devServer = process.env.VITE_DEV_SERVER_URL;
  if (devServer) {
    await mainWindow.loadURL(devServer);
  } else {
    await mainWindow.loadFile(path.join(uiRoot, "dist", "index.html"));
  }
  void recoverBackgroundRuns().catch(error=>log(`Background recovery failed: ${String(error)}`));
}

async function recoverBackgroundRuns(){
  if(!bridge)return;
  for(const root of knownWorkspaceRoots){
    const response=await bridge.request('recoverConversationRuns',{projectRoot:root});
    for(const run of response.runs as JsonRecord[]){
      const request=run.request as JsonRecord;
      if(typeof request.prompt!=="string"||(!request.prompt&&(!Array.isArray(request.attachments)||request.attachments.length===0))){void log(`Queued task ${run.id} has no durable prompt; user review is required.`);continue;}
      void executeCoreRequest(assertCoreAction('runPrompt'),{...request,projectRoot:root,sessionId:run.session_id,configuration:run.configuration,restoredRunId:run.id},request,run).catch(error=>log(`Recovered task ${run.id} failed: ${String(error)}`));
    }
  }
}

ipcMain.handle("core:request", async (_event, rawAction: unknown, rawPayload?: unknown) => {
  if (!bridge) throw new Error("Reverie core bridge is not initialized.");
  if (!mainWindow || _event.sender !== mainWindow.webContents || _event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("Only the trusted top frame may use core IPC.");
  const action = assertCoreAction(rawAction);
  const payload = normalizeCorePayload(rawPayload);
  if(action==='resumePrompt' && payload.assistantId==='aio' && payload.sessionId!=='aio-mainline'){
    if(!aioHost)throw new Error('AiO task recovery is unavailable while the application is closing.');
    return aioHost.resume(payload);
  }
  return executeCoreRequest(action,payload);
});

ipcMain.handle("desktop:browser-panel", (event, root: string, sessionId: string, command: BrowserPanelCommand) => {
  if (!mainWindow || event.sender !== mainWindow.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("Browser panel requires the desktop window.");
  return desktopBrowser?.panel(root, sessionId, command) ?? [];
});

async function executeCoreRequest(action:ReturnType<typeof assertCoreAction>,payload:JsonRecord,restoredRequest?:JsonRecord,restoredRun?:JsonRecord):Promise<JsonRecord> {
  // A read-only deletion preview is not a committed deletion. Until the kernel
  // can commit and attest to it, no destructive project action reaches the core.
  if (action === "deleteProjectData") throw new Error(PROJECT_DELETION_UNAVAILABLE);
  if(!bridge)throw new Error('Reverie core bridge is not initialized.');
  if (action === "wstyleCommand") {
    const root=path.resolve(String(payload.projectRoot || bridge.getProjectRoot()));
    if (coordinator.list().some(item=>samePath(item.projectRoot,root))) throw new Error("Stop this workspace's active runs before executing WStyle commands.");
    const lease=await coordinator.acquire(root,String(payload.sessionId || "wstyle-default"),false,false,false,payload.assistantId==='aio'?'aio':undefined);
    try { return assertCoreResponse(action,await bridge.request(action,{...payload,projectRoot:root})); }
    finally { coordinator.release(lease.id); }
  }
  if (action === "getContextUsage" && payload.sessionId) {
    const root = path.resolve(String(payload.projectRoot || bridge.getProjectRoot()));
    const entry = coordinator.find(root, String(payload.sessionId),payload.assistantId==='aio'?'aio':undefined);
    const executor = entry ? executors.get(entry.id) : undefined;
    if (executor?.worker.hasActivePrompt()) {
      return assertCoreResponse(action, await executor.worker.request(action, { ...payload, liveRead: true }));
    }
  }
  if (action === "releaseView") {
    const id = String(payload.interactionId || "");
    const released = viewInstances.revoke(id);
    if (released?.bindingToken) viewHost.releaseToken(released.bindingToken);
    return { type: "view.released" };
  }
  if (["setViewState", "updateViewModelContext", "callViewTool"].includes(action)) {
    const ref = viewInstances.require(payload);
    if (!samePath(ref.projectRoot, bridge.getProjectRoot())) throw new Error("View workspace is no longer selected.");
    payload.projectRoot = ref.projectRoot;
  }
  if (action === "compactContext") {
    const worker = bridge;
    const root = path.resolve(String(payload.projectRoot || worker.getProjectRoot()));
    const sessionId = String(payload.sessionId || "");
    const assistantId = payload.assistantId === "aio" ? "aio" : undefined;
    const runId = typeof payload.runId === "string" ? payload.runId : randomUUID();
    if (!sessionId || !/^[A-Za-z0-9_-]{1,128}$/.test(runId)) throw new Error("Compacting requires a conversation and valid operation identity.");
    if (compactions.has(runId) || coordinator.find(root, sessionId, assistantId) || [...compactions.values()].some(item => item.sessionId === sessionId && item.assistantId === assistantId && (assistantId === "aio" || samePath(item.root, root)))) throw new Error("A run is already active for this conversation.");
    const operation = { worker, root, sessionId, runId, assistantId } as const;
    compactions.set(runId, operation);
    try {
      return assertCoreResponse(action, await worker.request(action, { ...payload, projectRoot: root, sessionId, runId }, message => {
        const event = message.event;
        if (!event || typeof event !== "object" || Array.isArray(event)) return;
        mainWindow?.webContents.send("core:event", { ...message, event: { ...event, assistant_id: assistantId } });
      }));
    } finally {
      if (compactions.get(runId) === operation) compactions.delete(runId);
    }
  }
  if (["runPrompt", "resumePrompt", "callViewTool"].includes(action)) {
    const admin = bridge; const root = attachmentRoot(String(payload.projectRoot || admin.getProjectRoot()));
    const queuedRun = payload.restoredRunId === undefined ? undefined : restoredRun;
    if(payload.restoredRunId !== undefined){
      const saved=queuedRun?.request as JsonRecord|undefined;
      if(action!=='runPrompt' || payload.freshSession===true || !queuedRun || !saved || !restoredRequest
        || queuedRun.id!==payload.restoredRunId || queuedRun.session_id!==payload.sessionId || queuedRun.state!=='queued'
        || typeof queuedRun.revision!=='number' || !Number.isSafeInteger(queuedRun.revision) || queuedRun.revision<1
        || saved._native_started===true || '_native_recovery_invalidated' in saved
        || !isDeepStrictEqual(saved,restoredRequest) || !queuedRun.configuration
        || payload.configuration!==undefined && !isDeepStrictEqual(payload.configuration,queuedRun.configuration)
        || saved.projectRoot!==undefined && !samePath(String(saved.projectRoot),root)
        || saved.sessionId!==undefined && saved.sessionId!==payload.sessionId
        || saved.runId!==undefined && saved.runId!==queuedRun.id
        || saved.configuration!==undefined && !isDeepStrictEqual(saved.configuration,queuedRun.configuration)
        || saved.assistantId!==payload.assistantId || typeof queuedRun.execution_root!=='string' || !path.isAbsolute(queuedRun.execution_root))throw new Error('The original native queued task and its owner must be loaded before recovery.');
      payload.configuration=queuedRun.configuration;
    }
    if (payload.freshSession === true) {
      if (action !== "runPrompt" || payload.assistantId === "aio") throw new Error("Fresh sessions are supported only for new project prompts.");
      const sourceSessionId = String(payload.sessionId || "");
      const created = await admin.request("createSession", { projectRoot: root, ...(sourceSessionId ? { sourceSessionId } : {}), ...(payload.configuration !== undefined ? { configuration: payload.configuration } : {}) });
      if (created.error) throw new Error(String(created.error));
      const createdId = (created.session as JsonRecord | undefined)?.id;
      if (typeof createdId !== "string" || !createdId) throw new Error("Fresh session creation did not return a conversation identity.");
      payload.sessionId = createdId;
      payload.freshSession = false;
    }
    const sessionId = String(payload.sessionId || "");
    const viewCall = action === "callViewTool";
    const recovery=action==='resumePrompt'?hostResumeContract((await admin.request('listConversationRuns',{projectRoot:root,sessionId,...(payload.assistantId==='aio'?{assistantId:'aio'}:{})})).runs as JsonRecord[],{projectRoot:root,sessionId,assistantId:payload.assistantId}):undefined;
    const resumedReview=recovery?.review;
    if(resumedReview){const saved=recovery!.run.request as JsonRecord;payload.configuration=recovery!.run.configuration;payload.runType=saved.runType;payload.acceptance=saved.acceptance;payload.acceptanceResumeFrom=resumedReview.id;}
    const fixed = viewCall ? null : await admin.request("getConversationConfig",{projectRoot:root,sessionId,summaryOnly:true,...(payload.assistantId==='aio'?{assistantId:'aio'}:{}),...(payload.configuration?{executionConfiguration:payload.configuration}:{})});
    if (fixed?.error) throw new Error(String(fixed.error));
    const ownership=fixed?.ownership as JsonRecord|undefined;
    if(payload.assistantId==='aio' && sessionId!=='aio-mainline' && ownership?.workspace && !samePath(root,String(ownership.workspace)))throw new Error(`This AiO branch belongs to ${ownership.workspace}. Open its original workspace to continue.`);
    if (fixed && !payload.configuration) payload.configuration = fixed.configuration;
    let previousTask:Awaited<ReturnType<RunJournal['list']>>[number]|undefined;
    if(action==='resumePrompt'){
      const previous=recovery?.run;
      const saved=previous?.request as JsonRecord|undefined;
      if(saved?.hostManaged===true){
        if(previous!.session_id!==sessionId || !samePath(root,String(saved.projectRoot)) || saved.assistantId!==payload.assistantId)throw new Error('The original task belongs to a different conversation or workspace.');
        if(!samePath(path.toNamespacedPath(root),path.toNamespacedPath(String(previous!.execution_root)))){
          previousTask=(await journal.list(root)).find(run=>run.id===previous!.id);
          if(!previousTask || previousTask.sessionId!==sessionId || !samePath(previousTask.projectRoot,root) || (previousTask.input as JsonRecord)?.assistantId!==payload.assistantId || !previousTask.executionRoot || !samePath(path.toNamespacedPath(previousTask.executionRoot),path.toNamespacedPath(String(previous!.execution_root))))throw new Error('The original task recovery record is unavailable; verify its retained worktree before continuing.');
        }
      }
    }
    if(queuedRun){
      const previous=(await journal.list(root)).find(run=>run.id===queuedRun.id);
      if(previous && (previous.sessionId!==sessionId || !samePath(previous.projectRoot,root) || (previous.input as JsonRecord)?.assistantId!==payload.assistantId))throw new Error('The queued task journal belongs to a different conversation or workspace.');
      if(previous?.beforeRef && previous.beforeRef!==`refs/reverie/runs/${queuedRun.id}/before`)throw new Error('The original queued task before reference needs review before continuing.');
      if(previous?.taskWorkspaceId || previous?.executionRoot && !samePath(previous.executionRoot,root)){
        if(!previous?.executionRoot || !previous.taskWorkspaceId || previous.beforeRef!==`refs/reverie/runs/${queuedRun.id}/before`
          || !samePath(String(queuedRun.execution_root),root) && !samePath(String(queuedRun.execution_root),previous.executionRoot))throw new Error('The original queued task worktree and byte base need review before continuing.');
        previousTask=previous;
      }else if(!samePath(String(queuedRun.execution_root),root))throw new Error('The original queued task worktree is unavailable; no replacement will be created.');
      if(previous?.beforeRef && !previousTask){
        try{await gitOutput(root,['rev-parse','--verify',`${previous.beforeRef}^{commit}`]);}
        catch{throw new Error('The original queued task before reference is unavailable; review its retained evidence before continuing.');}
      }
    }
    const activeModel = fixed?.active_model ?? (fixed?.models as JsonRecord | undefined)?.active_model;
    const record = await journal.start(root, sessionId, payload, JSON.stringify(activeModel ?? {}),payload.restoredRunId?String(payload.restoredRunId):undefined); payload.runId = record.id; payload.projectRoot = root; payload.hostManaged = true;
    let leaseId = ""; let worker: CoreBridge | null = null;
    const revisionOf=(value:unknown)=>{if(typeof value!=='number' || !Number.isSafeInteger(value) || value<1)throw new Error('The native task revision is unavailable; read its saved state before continuing.');return value;};
    let runRevision=queuedRun?revisionOf(queuedRun.revision):0;
    let finalized=false;
    let runWrites:Promise<void>=Promise.resolve();
    const writeRun=(state:string,result?:JsonRecord,executionRoot?:string)=>{
      if(viewCall)return Promise.resolve();
      runWrites=runWrites.then(async()=>{
        const response=await admin.request('updateConversationRun',{projectRoot:root,sessionId,runId:record.id,revision:runRevision,state,result,executionRoot,...(payload.assistantId==='aio'?{assistantId:'aio'}:{})});
        runRevision=revisionOf(response.revision);
      });
      return runWrites;
    };
    try {
      if(!viewCall && !queuedRun){const queued=await admin.request('queueConversationRun',{projectRoot:root,sessionId,runId:record.id,deferRecoveryBinding:true,configuration:payload.configuration,configurationRevision:fixed!.revision,request:payload,...(payload.assistantId==='aio'?{assistantId:'aio'}:{})});runRevision=revisionOf(queued.revision);}
      const lease = await coordinator.acquire(root, sessionId, payload.runType === "review", !viewCall, !viewCall,payload.assistantId==='aio'?'aio':undefined); leaseId = lease.id;
      for(const previous of resumedReview?[recovery!.run,...(recovery!.abandoned || [])]:[])if(previous.state!=='interrupted')await admin.request('updateConversationRun',{projectRoot:root,sessionId,runId:previous.id,revision:previous.revision,state:'interrupted',...(payload.assistantId==='aio'?{assistantId:'aio'}:{})});
      if(payload.assistantId==='aio'){
        let control=(await admin.request('aioState',{assistantId:'aio'})).aio as JsonRecord;
        const paused=Boolean(control.paused);
        if(paused)await writeRun('paused');
        while(control.enabled && control.paused && !stopBeforeStart.has(lease.id)){
          await new Promise(resolve=>setTimeout(resolve,500));
          control=(await admin.request('aioState',{assistantId:'aio'})).aio as JsonRecord;
        }
        if(!control.enabled || stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
        if(paused)await writeRun('queued');
      }
      if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
      const task = lease.gitCheckout && !lease.readOnly && !viewCall ? await coordinator.incorporate(lease.id,()=>isolateTask(root,record.id,previousTask)) : null;
      if(task){const executionRoot=path.join(task.path,path.relative(task.sourceRoot,root));payload.executionRoot=executionRoot;await journal.update(record.id,{executionRoot,taskWorkspaceId:task.id,beforeRef:`refs/reverie/runs/${record.id}/before`});}
      else if(!viewCall){payload.executionRoot=root;await journal.update(record.id,{executionRoot:root});}
      if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
      payload.goalContext = payload.runType === "review" ? "" : goalInstructions(await loadGoal(root, sessionId));
      if(task)payload.goalContext=[String(payload.goalContext),`This task belongs to workspace ${root}, and executes in the managed isolated directory ${payload.executionRoot}. Resolve requested workspace files relative to that execution directory, including paths originally expressed under ${root}. Work and verify only there. The host incorporates verified task changes into the original workspace afterward; their absence in the original directory before incorporation is expected.`].filter(Boolean).join('\n\n');
      await journal.update(record.id, { goalContext: String(payload.goalContext) });
      const acquired = { worker: admin, reused: true };
      worker = acquired.worker;
      const onEvent = (message: JsonRecord) => {
        const nativeEvent = message.event as JsonRecord;
        if (viewCall && nativeEvent.type === "run.started" && typeof nativeEvent.run_id === "string" && nativeEvent.run_id) {
          const executor = executors.get(lease.id);
          if (executor && !executor.nativeRunId) {
            executor.nativeRunId = nativeEvent.run_id;
            if (stopBeforeStart.has(lease.id)) {
              void executor.worker.request("stopPrompt", { projectRoot: root, sessionId, runId: executor.nativeRunId })
                .catch(error => log(`View callback stop failed: ${String(error)}`));
            }
          }
        }
        const decision = nativeEvent.type === 'user.question' || nativeEvent.type === 'approval.request';
        const event: JsonRecord = { ...nativeEvent, project_root: root, session_id: sessionId, run_id: decision ? nativeEvent.run_id || record.id : record.id,assistant_id:payload.assistantId };
        if(event.type==='run.started')event.prompt_already_saved=nativeEvent.run_id===record.id && payload.promptAlreadySaved===true;
        journal.event(record.id, event);
        if (event.type === "approval.request") { approvalOwners.set(String(event.approval_id), lease.id); void publishNotification(root, sessionId, record.id, `approval:${event.approval_id}`, "Reverie 需要审批 / Approval needed", String(event.command || event.tool || event.message || ""),payload.assistantId==='aio'?'aio':undefined); }
        if (event.type === "user.question") { questionOwners.set(String(event.question_id), lease.id); void publishNotification(root,sessionId,record.id,`question:${event.question_id}`,"Reverie 需要回答 / Answer needed",String(event.question || ""),payload.assistantId==='aio'?'aio':undefined); }
        if (event.type === "run.control") void journal.update(record.id, { state: String(event.state) });
        mainWindow?.webContents.send("core:event", { ...message, event });
      };
      executors.set(lease.id, { worker, root, sessionId, assistantId:payload.assistantId==='aio'?'aio':undefined, runId: record.id, interactionId: viewCall ? String(payload.interactionId) : undefined });
      if (viewCall) mainWindow?.webContents.send("core:event", { type: "prompt.event", event: { type: "view.run", state: "running", project_root: root, session_id: sessionId, run_id: record.id } });
      const preparation = await Promise.allSettled([
        acquired.reused ? Promise.resolve() : worker.request("initialize", { projectRoot: root, executionRoot: payload.executionRoot, deferPayloads: true }),
        !lease.gitCheckout || task || (queuedRun && record.beforeRef) ? Promise.resolve() : workingSnapshot(root, `refs/reverie/runs/${record.id}/before`).then(() => journal.update(record.id,{beforeRef:`refs/reverie/runs/${record.id}/before`})).catch(error => { journal.event(record.id,{type:"snapshot.unavailable",error:String(error)}); }),
      ]);
      for (const result of preparation) if (result.status === "rejected") throw result.reason;
      if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
      await writeRun('queued',undefined,String(payload.executionRoot || root));
      if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
      if(resumedReview){
        await writeRun('verifying');
        if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
      }
      coordinator.pid(lease.id, worker.getPid() || 0); await journal.update(record.id, { state: resumedReview ? "verifying" : "running", pid: worker.getPid() });
      if (stopBeforeStart.has(lease.id)) throw new Error("Run stopped before tools started.");
      if (viewCall) viewInstances.require(payload);
      let response: JsonRecord;
      let keepTabs = false;
      try {
        if (!viewCall) await desktopBrowser?.prepare(root, record.id);
        if (stopBeforeStart.has(lease.id)) throw new Error("Run stopped before tools started.");
        const continued=resumedReview?{...payload,runId:`${record.id}-review`,hostManaged:false,promptAlreadySaved:false,runType:'review',prompt:(resumedReview.request as JsonRecord).prompt}:payload;
        if(resumedReview)executors.get(lease.id)!.nativeRunId=String(continued.runId);
        response = await worker.request(action, continued, onEvent);
        keepTabs = (response.result as JsonRecord | undefined)?.success === true;
      } finally {
        if (!viewCall) desktopBrowser?.finish(record.id, !keepTabs);
      }
      if(!resumedReview)runRevision = Number(response.run_revision ?? runRevision);
      const result = viewCall ? { success: response.status === "success", state: response.status, output_text: response.output, error: response.error } : response.result as JsonRecord;
      const paused = !viewCall && result.state === "interrupted" && stopBeforeStart.has(lease.id);
      let cancelled = !paused && (result.state === "cancelled" || !result.success && stopBeforeStart.has(lease.id));
      let completionState=result.success ? 'completed' : paused ? 'interrupted' : cancelled ? 'cancelled' : 'failed';
      if(resumedReview && !cancelled){
        const evidence=verificationEvidence(result);result.verification=evidence;
        if(!evidence.passed){result.success=false;result.error=`Acceptance needs review: ${evidence.evidence}`;completionState='waiting_user';}
      }else if(result.success && payload.acceptance && !viewCall){
        await journal.update(record.id,{state:'verifying'});
        await writeRun('verifying');
        if(stopBeforeStart.has(lease.id))throw new Error('Run stopped before tools started.');
        const reviewRunId=`${record.id}-review`;
        executors.get(lease.id)!.nativeRunId=reviewRunId;
        const verification=await worker.request('runPrompt',{...payload,runId:reviewRunId,hostManaged:false,promptAlreadySaved:false,runType:'review',prompt:acceptancePrompt(payload.acceptance)},onEvent);
        const reviewed=verification.result as JsonRecord;
        if(reviewed.state==='cancelled' || stopBeforeStart.has(lease.id)){
          cancelled=true;result.success=false;result.state='cancelled';result.error=reviewed.error || 'Run stopped.';completionState='cancelled';
        }else{
          const evidence=verificationEvidence(reviewed);
          result.verification=evidence;
          if(!evidence.passed){result.success=false;result.error=`Acceptance needs review: ${evidence.evidence}`;completionState='waiting_user';}
        }
      }
      if(task)result.execution_root=String(payload.executionRoot);
      if(task && result.success){
        await journal.update(record.id,{state:'waiting_incorporation'});
        await writeRun('waiting_incorporation');
        const incorporation=await coordinator.incorporate(lease.id,()=>incorporateTask(root,task,record.id));
        await journal.update(record.id,{incorporation,afterRef:`refs/reverie/runs/${record.id}/after`});
        if(incorporation.conflicts.length){completionState='waiting_incorporation';result.success=false;result.error=`Task result retained in ${task.path}. Conflicts: ${incorporation.conflicts.join(', ')}`;}
      }else if (!cancelled && !paused && lease.gitCheckout) {
        try { await workingSnapshot(task?.path || root, `refs/reverie/runs/${record.id}/after`); await journal.update(record.id,{afterRef:`refs/reverie/runs/${record.id}/after`}); } catch (error) { journal.event(record.id,{type:"snapshot.unavailable",error:String(error)}); }
      }
      result.completion_state=completionState;
      await journal.finish(record.id, result, completionState);
      await writeRun(completionState,result);
      finalized=true;
      mainWindow?.webContents.send('core:event',{type:'prompt.event',event:{type:'conversation.saved',project_root:root,session_id:sessionId,run_id:record.id,assistant_id:payload.assistantId,state:completionState}});
      if (!cancelled && !paused) await publishNotification(root, sessionId, record.id, result.success ? "completed" : "failed", result.success ? "Reverie 已完成 / Completed" : "Reverie 运行失败 / Failed", String(result.error || result.output_text || "").slice(0,220),payload.assistantId==='aio'?'aio':undefined).catch(error=>log(`Completion notification failed: ${String(error)}`));
      if (viewCall) viewInstances.require(payload);
      return assertCoreResponse(action, response);
    } catch (error) {
      if(finalized)throw error;
      const state=String(error).includes("Queued run cancelled") || (leaseId && stopBeforeStart.has(leaseId)) ? 'cancelled' : 'interrupted';
      await journal.finish(record.id,{error:String(error)},state);
      if(runRevision){runWrites=runWrites.catch(()=>{});await writeRun(state,{error:String(error)});}
      await publishNotification(root,sessionId,record.id,'recovery','Reverie 需要核对 / Needs review',String(error),payload.assistantId==='aio'?'aio':undefined);
      throw error;
    }
    finally { if (viewCall && leaseId) mainWindow?.webContents.send("core:event", { type: "prompt.event", event: { type: "view.run", state: "finished", project_root: root, session_id: sessionId, run_id: record.id } }); if (leaseId) { executors.delete(leaseId); stopBeforeStart.delete(leaseId); coordinator.release(leaseId); for (const [id, owner] of approvalOwners) if (owner === leaseId) approvalOwners.delete(id); for (const [id, owner] of questionOwners) if (owner === leaseId) questionOwners.delete(id); } }
  }
  if (["stopPrompt", "steerPrompt", "pausePrompt", "continuePrompt"].includes(action)) {
    const root = path.resolve(String(payload.projectRoot || bridge.getProjectRoot())); const sessionId = String(payload.sessionId || "");
    if (action === "stopPrompt" && typeof payload.runId === "string") {
      const operation = compactions.get(payload.runId);
      if (operation) {
        if (operation.sessionId !== sessionId || !samePath(operation.root, root) || operation.assistantId !== (payload.assistantId === "aio" ? "aio" : undefined)) throw new Error("Compaction belongs to a different project or conversation.");
        return assertCoreResponse(action, await operation.worker.request(action, { ...payload, projectRoot: operation.root, sessionId: operation.sessionId, runId: operation.runId }));
      }
      const selected = coordinator.find(root, sessionId, payload.assistantId === "aio" ? "aio" : undefined);
      if (!selected || executors.get(selected.id)?.runId !== payload.runId) throw new Error("The selected run is no longer active.");
    }
    if (action === "stopPrompt" && coordinator.cancelQueued(root, sessionId,payload.assistantId==='aio'?'aio':undefined)) return { type: "run.control", state: "cancelled", run_id: "" };
    const entry = coordinator.find(root, sessionId,payload.assistantId==='aio'?'aio':undefined); const executor = entry ? executors.get(entry.id) : undefined;
    if (entry && !executor && action === "stopPrompt") { stopBeforeStart.add(entry.id); return { type:"run.control",state:"stopping",run_id:"" }; }
    if(payload.assistantId==='aio' && entry && !executor)return {type:'run.control',state:action==='pausePrompt'?'paused':'queued',run_id:''};
    if (!entry || !executor) throw new Error("No active run belongs to this project and conversation.");
    if (payload.runId && payload.runId !== executor.runId) throw new Error('The selected run is no longer active.');
    if (action === "stopPrompt") { stopBeforeStart.add(entry.id); if ((executor.interactionId && !executor.nativeRunId) || !executor.worker.hasActivePrompt()) return { type:"run.control",state:"stopping",run_id:executor.runId }; }
    return assertCoreResponse(action, await executor.worker.request(action,{...payload,...(payload.runId || executor.interactionId ? {runId:executor.nativeRunId || executor.runId} : {})}));
  }
  if (action === "resolveApproval" || action === "resolveUserInput") {
    const owners = action === "resolveApproval" ? approvalOwners : questionOwners;
    const identity = String(action === "resolveApproval" ? payload.approvalId : payload.questionId);
    const owner = owners.get(identity);
    const executor = owner ? executors.get(owner) : undefined;
    if (!executor || stopBeforeStart.has(owner!)) throw new Error("Approval expired or its run stopped.");
    if (payload.sessionId && payload.sessionId !== executor.sessionId || payload.projectRoot && !samePath(String(payload.projectRoot),executor.root)) throw new Error("Approval belongs to a different run.");
    if ((payload.assistantId==='aio'?'aio':undefined)!==executor.assistantId) throw new Error('Approval belongs to a different assistant.');
    const response = assertCoreResponse(action, await executor.worker.request(action,payload));
    owners.delete(identity); return response;
  }
  if (action === "getView") {
    // Keep native's selected-session/latest-revision form and original project
    // routing. The active bridge remains the authority for interaction leases.
    const ownerBridge = bridge;
    const ownerProject = ownerBridge.getProjectRoot();
    const {sessionId, viewId, revision, projectRoot} = payload;
    if (typeof viewId !== "string" || !viewId.trim()
        || (sessionId != null && (typeof sessionId !== "string" || !sessionId))
        || (revision != null && (typeof revision !== "number" || !Number.isSafeInteger(revision) || revision < 1))) {
      throw new Error("Invalid view owner or revision.");
    }
    const requestedViewId = viewId.trim();
    // Only use an absolute path as an early hint; the authoritative store root
    // later unifies aliases. Do not reinterpret relative or null native routing.
    const projectHint = projectRoot === undefined ? ownerProject
      : typeof projectRoot === "string" && path.isAbsolute(projectRoot) ? projectRoot : undefined;
    const ticket = viewInstances.reserveRead({viewId:requestedViewId, sessionId:sessionId ?? undefined, revision:revision ?? undefined, projectHint});
    const publication: {owned?: {interactionId:string; bindingToken:string}} = {};
    try {
      await ownerBridge.start();
      const lifecycle = ownerBridge.viewHostLifecycle();
      const ownsBridge = () => {
        const current = ownerBridge.viewHostLifecycle();
        return !!lifecycle && !!current && bridge === ownerBridge && ticket.generation === viewInstances.generation
          && samePath(ownerProject, ownerBridge.getProjectRoot())
          && current.bridgeIncarnation === lifecycle.bridgeIncarnation && current.generation === lifecycle.generation;
      };
      const mayPublish = () => ownsBridge() && viewInstances.isCurrentRead(ticket);
      if (!mayPublish()) throw new Error("View resolution expired before the read.");
      const response = await ownerBridge.request(action, payload);
      if (!mayPublish()) throw new Error("View resolution expired during the read.");
      const reference = await prepareViewResolution(response, async (source) => {
        if (!mayPublish()) throw new Error("View resolution expired before registration.");
        if (source.viewId !== requestedViewId || (sessionId != null && source.sessionId !== sessionId)
            || (revision != null && source.revision !== revision)) {
          throw new Error("Resolved view does not match the requested owner and revision.");
        }
        const storageScope = await viewHost.allowRoot(source.viewsRoot, mayPublish);
        const owner = {projectRoot:ownerProject, storageScope, sessionId:source.sessionId, viewId:source.viewId, revision:source.revision};
        viewInstances.claimRead(ticket, owner);
        const binding = await viewHost.register({
          viewId:owner.viewId, revision:owner.revision, sessionId:owner.sessionId, directory:source.directory, entry:source.entry, mimeType:source.mimeType,
        }, mayPublish, (bindingToken) => {
          // This callback and host publication run in one synchronous turn.
          // Main never returns or accepts an internal binding token through IPC.
          const previous = viewInstances.bindingForSlot(owner);
          const interactionId = viewInstances.commitRead(ticket, { ...owner, bindingToken });
          publication.owned = {interactionId, bindingToken};
          return previous;
        });
        return { url: binding.url, policyId: binding.policyId };
      });
      const bound = publication.owned;
      if (!bound || !ownsBridge() || !viewInstances.ownsBinding(bound.interactionId, bound.bindingToken)) {
        throw new Error("View resolution expired before delivery.");
      }
      return assertCoreResponse(action, { type: "view.resolved", view: { ...reference, interactionId:bound.interactionId, hostLifecycle:lifecycle } });
    } catch (error) {
      // The binding and lease might have been retired or replaced during delivery.
      // Revoke only this publication, never another binding of the same view id.
      if (publication.owned) {
        viewInstances.revoke(publication.owned.interactionId);
        viewHost.releaseToken(publication.owned.bindingToken);
      }
      throw error;
    } finally {
      viewInstances.finishRead(ticket);
    }
  }
  if (["deleteSession", "deleteSessions", "forkSession", "rewindSession", "rollbackCheckpoint"].includes(action)) {
    const root=String(payload.projectRoot || bridge.getProjectRoot()); const sessionId=String(payload.sessionId || "");
    if (coordinator.list().some(item=>samePath(item.projectRoot,root) && (!sessionId || item.sessionId===sessionId)) || terminals.active(root).some(item=>!sessionId || item.sessionId===sessionId)) throw new Error("Stop the affected session runs and terminals before removing or restoring records.");
  }
  // Mirror the native selection rule: background refreshes and earlier
  // transcript pages must not revoke the currently selected view.
  if (action === "getSession" && payload.select !== false && payload.before == null
      && viewInstances.selectSession(String(payload.sessionId || ""))) viewHost.releaseAll();
  if (["initialize", "loadSession", "createSession", "deleteSession", "deleteSessions", "forkSession", "rewindSession"].includes(action)) { viewInstances.clear(); viewHost.releaseAll(); }
  const response = await bridge.request(action, payload);
  if(action==='aioControl'){
    const controlled=await aioHost?.controlsChanged() ?? [];
    const changes=payload.changes as JsonRecord|undefined;
    if(changes && ('paused' in changes || changes.enabled===false))for(const entry of executors.values())if(entry.assistantId==='aio' && !controlled.some(item=>item.sessionId===entry.sessionId && samePath(item.projectRoot,entry.root))){
      const control=changes.enabled===false?'stopPrompt':changes.paused?'pausePrompt':'continuePrompt';
      void entry.worker.request(control,{projectRoot:entry.root,sessionId:entry.sessionId,assistantId:'aio'}).catch(error=>log(`AiO control failed: ${String(error)}`));
    }
  }
  if (action === "initialize") {
    void log(`Desktop initialized in ${Date.now() - desktopStartedAt} ms`);
  }
  return assertCoreResponse(action, response);
}

ipcMain.handle("core:cancel", async (_event, owner?: { projectRoot: string; sessionId: string; runId: string; assistantId?: "aio" }) => {
  if (!mainWindow || _event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("Only the trusted top frame may cancel runs.");
  const entries = coordinator.list();
  const shared = "Stop other conversations before terminating the shared kernel.";
  // Only initialization retries are ownerless. A stale confirmation must never restart the bridge.
  if (owner === undefined) {
    if (entries.length || executors.size || compactions.size) throw new Error(shared);
    await bridge?.restart();
    return;
  }
  if (!owner || typeof owner.projectRoot !== "string" || !path.isAbsolute(owner.projectRoot)
      || typeof owner.sessionId !== "string" || !owner.sessionId || typeof owner.runId !== "string" || !owner.runId
      || (owner.assistantId !== undefined && owner.assistantId !== "aio")) throw new Error("Select a specific session run for forced termination.");
  const entry = coordinator.find(owner.projectRoot, owner.sessionId, owner.assistantId);
  const operation = entry ? executors.get(entry.id) : compactions.get(owner.runId);
  if (!operation || operation.runId !== owner.runId || !samePath(operation.root, owner.projectRoot)
      || operation.sessionId !== owner.sessionId || operation.assistantId !== owner.assistantId) {
    throw new Error("The selected run is no longer active.");
  }
  if (entries.length !== (entry ? 1 : 0) || executors.size + compactions.size !== 1) throw new Error(shared);
  await operation.worker.stop("Forced stop requested; verify incomplete effects.");
});

// Bring the window to the front: restore it if minimized, show it if hidden,
// and take focus. Same sequence the single-instance guard uses at main.ts:418.
function focusMainWindow(): void {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

// Raise a native OS toast in Reverie's name. Gated to the background: when the
// window is focused the user is already looking at the in-app panel/body, so a
// system toast would just be the same thing said three times. The renderer
// decides *when* to call this (it owns the translated copy); main owns *how*.
// Clicking the toast pulls Reverie to the foreground.
function notifyDesktop(title: string, body: string): void {
  if (!Notification.isSupported()) return;
  if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isFocused() && !mainWindow.isMinimized()) return;
  const icon = app.isPackaged
    ? undefined
    : path.resolve(uiRoot, "..", "ReverieCli-py", "reverie.ico");
  try {
    const notification = new Notification({ title, body, icon, silent: false });
    notification.on("click", focusMainWindow);
    notification.show();
  } catch (error) {
    void log(`Notification failed: ${error instanceof Error ? error.message : String(error)}`);
  }
}

ipcMain.handle("desktop:notify", (_event, rawPayload: unknown) => {
  const payload = (rawPayload ?? {}) as { title?: unknown; body?: unknown };
  const title = typeof payload.title === "string" && payload.title.trim() ? payload.title.trim() : "Reverie";
  const body = typeof payload.body === "string" ? payload.body.trim().slice(0, 220) : "";
  if (!body) return;
  notifyDesktop(title, body);
});

ipcMain.handle("desktop:select-workspace", async () => {
  if (!mainWindow || !bridge) return null;
  const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
  const result = await dialog.showOpenDialog(mainWindow, {
    title: localizedUiText(preferences.language, "选择 Reverie 工作区", "Choose a Reverie workspace"),
    defaultPath: bridge.getProjectRoot(),
    properties: ["openDirectory", "createDirectory"],
  });
  if (result.canceled || !result.filePaths[0]) return null;
  return activateWorkspace(result.filePaths[0]);
});

ipcMain.handle("desktop:switch-workspace", async (_event, projectRoot: string) => {
  if (!mainWindow || !bridge) return null;
  return activateWorkspace(String(projectRoot ?? ""));
});

ipcMain.handle("desktop:select-semantic-bundle",async()=>{
  if (!mainWindow) return null;
  const preferences=normalizeUiPreferences((await readDesktopSettings()).ui);
  const result=await dialog.showOpenDialog(mainWindow,{title:localizedUiText(preferences.language,"选择语义资源包目录","Choose a semantic resource bundle"),properties:["openDirectory"]});
  return result.canceled?null:result.filePaths[0]??null;
});

ipcMain.handle("desktop:delete-workspace", async () => {
  // Do not select another project, change preferences or remove attachments.
  throw new Error(PROJECT_DELETION_UNAVAILABLE);
});

ipcMain.handle("desktop:export-session", async (_event, request: SessionExportRequest) => {
  if (!mainWindow || !bridge) throw new Error("Reverie desktop is not initialized.");
  if (typeof request?.projectRoot !== "string" || !request.projectRoot.trim()) throw new Error("A session export requires an explicit project.");
  const parent = mainWindow;
  const projectRoot = attachmentRoot(request?.projectRoot);
  return saveSessionExport({ ...request, projectRoot }, async () => {
    const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
    const result = await dialog.showOpenDialog(parent, {
      title: localizedUiText(preferences.language, "选择会话导出目录（将创建独立子目录）", "Choose an export destination (a new subfolder will be created)"),
      defaultPath: projectRoot,
      properties: ["openDirectory", "createDirectory"],
    });
    return result.canceled ? null : result.filePaths[0] || null;
  }, owner => executeCoreRequest("exportSession", owner));
});

ipcMain.handle("desktop:select-attachment", async (_event, requestedRoot?: string) => {
  if (!mainWindow || !bridge) return null;
  const projectRoot = attachmentRoot(requestedRoot);
  const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
  const result = await dialog.showOpenDialog(mainWindow, {
    title: localizedUiText(preferences.language, "选择要提供给 Reverie 的文件", "Choose a file to provide to Reverie"),
    defaultPath: projectRoot,
    properties: ["openFile"],
  });
  if (result.canceled || !result.filePaths[0]) return null;
  return attachmentDetails(projectRoot, await importAttachments(projectRoot, [result.filePaths[0]]))[0];
});

ipcMain.handle("desktop:import-dropped-files", async (_event, paths: unknown, requestedRoot?: string, copy = false) => {
  if (!bridge || !Array.isArray(paths) || paths.length > 20 || !paths.every((item) => typeof item === "string")) {
    throw new Error("Select up to 20 local files to attach.");
  }
  const projectRoot = attachmentRoot(requestedRoot);
  return attachmentDetails(projectRoot, await importAttachments(projectRoot, paths, copy));
});

ipcMain.handle("desktop:paste-image", async (_event, requestedRoot: string) => {
  const root = attachmentRoot(requestedRoot);
  const item = await saveClipboardImage(root, clipboard.readImage().toPNG());
  return attachmentDetails(root, [item])[0];
});

ipcMain.handle("desktop:retry-attachment", async (_event, requestedRoot: string, item: ComposerAttachment, copy = false) => {
  const root = attachmentRoot(requestedRoot);
  if (!item.sourcePath) throw new Error("请选择文件重新导入 / Select the file again.");
  return attachmentDetails(root, await importAttachments(root, [item.sourcePath], copy))[0];
});

ipcMain.handle("desktop:git-status", async () => bridge ? getGitWorkspaceStatus(bridge.getProjectRoot()) : null);
ipcMain.handle("desktop:workbench", async (_event, operation: string, payload: JsonRecord = {}) => {
  if (!bridge) throw new Error("Core is not initialized.");
  if (operation === "terminals" || operation.startsWith("terminal-") || operation === "action-run") {
    if (!mainWindow || _event.sender !== mainWindow.webContents || _event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("Only the trusted top frame may use user terminals.");
    if (payload.assistantId !== undefined && payload.assistantId !== "aio") throw new Error("Invalid terminal owner.");
  }
  const assistantId = payload.assistantId as "aio" | undefined;
  if (operation === "terminal-run-block") {
    const {projectRoot, sessionId, requestId, language, code} = payload;
    const absoluteRoot = (value:unknown):value is string => typeof value === "string" && path.isAbsolute(value)
      && (process.platform !== "win32" || path.parse(value).root.length > 1) && !value.includes("\0");
    if (!absoluteRoot(projectRoot)
      || typeof sessionId !== "string" || !sessionId.trim() || sessionId.includes("\0")
      || typeof requestId !== "string" || !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(requestId)
      || typeof language !== "string" || !["bash","sh","powershell","cmd","python","javascript"].includes(language)
      || typeof code !== "string" || !code.trim() || code.includes("\0")) throw new Error("Invalid Markdown command or owner.");
    const root = attachmentRoot(projectRoot);
    const owner = {projectRoot:root, sessionId, ...(assistantId ? {assistantId} : {})};
    const admin = bridge;
    const response = assertCoreResponse("getSession", await admin.request("getSession", {...owner, select:false, markRead:false, limit:1}));
    const session = response.session as JsonRecord | undefined;
    const metadata = session?.metadata as JsonRecord | undefined;
    if (admin !== bridge || !mainWindow || _event.sender !== mainWindow.webContents || _event.senderFrame !== mainWindow.webContents.mainFrame
      || session?.id !== sessionId || !absoluteRoot(metadata?.workspace_path)
      || !samePath(path.toNamespacedPath(metadata.workspace_path), path.toNamespacedPath(root)) || (metadata.assistant_id ?? undefined) !== assistantId) throw new Error("Markdown reply owner does not match this workspace and conversation.");
    try {
      return await terminals.runBlock({...owner, requestId, language, code});
    } catch (error) {
      if (error instanceof TerminalCommandNotStartedError) return {
        ...owner, requestId, language, status: "not-started" as const, error: error.message,
      };
      throw error;
    }
  }
  const root = attachmentRoot(String(payload.projectRoot || bridge.getProjectRoot()));
  const sessionId = String(payload.sessionId || "");
  if (["mutate", "commit", "push", "fetch"].includes(operation) && (coordinator.list().some(item=>samePath(item.projectRoot,root)) || terminals.active(root).length)) throw new Error("Wait for the active run and user terminals before changing this repository.");
  if (operation === "executors") return { entries: coordinator.list(), maximum: coordinator.maximum };
  if (operation === "validate-input") return { attachments: await validateAttachments(root,payload.attachments as ComposerAttachment[] || []) };
  if (operation === "worktrees") return { worktrees: await listManaged(root) };
  if (operation === "worktree-copy-plan") return copyPlan(root);
  if (operation === "worktree-create") { if (coordinator.busy(root)) throw new Error("Wait for this checkout's writer before copying or creating a worktree."); return createManaged(root, String(payload.name || ""), String(payload.base || "HEAD"), payload.files as string[] || [], String(payload.version || "")); }
  if (operation === "worktree-archive-plan") return archivePlan(root, String(payload.id || ""));
  if (operation === "worktree-archive") { const plan = await archivePlan(root, String(payload.id || "")); if (coordinator.list().some(item=>samePath(item.projectRoot,plan.workspace.path)) || terminals.active(plan.workspace.path).length) throw new Error("Stop this worktree's runs and terminals before archiving."); if (payload.confirmed !== true) throw new Error("Confirm archive scope first."); return archiveManaged(root, String(payload.id || ""), String(payload.version || ""), payload.preserveIgnored as string[] || [], payload.discardIgnored as string[] || []); }
  if (operation === "worktree-restore") return restoreManaged(root, String(payload.id || ""));
  if (operation === "terminals") return { terminals: await terminals.load(root, sessionId, assistantId), active: terminals.active().length };
  if (operation === "terminal-create") return terminals.create(root, sessionId, String(payload.cwd || "."), undefined, assistantId);
  if (operation === "terminal-write") { terminals.write(String(payload.id || ""), root, sessionId, String(payload.data || ""), assistantId, payload.requestId); return { written: true }; }
  if (operation === "terminal-resize") { terminals.resize(String(payload.id || ""), root, sessionId, Number(payload.cols), Number(payload.rows), assistantId, payload.requestId); return { resized: true }; }
  if (operation === "terminal-read") return terminals.read(String(payload.id || ""), root, sessionId, assistantId, payload.requestId);
  if (operation === "terminal-close") { if (payload.confirmed !== true) throw new Error("Confirm ending the selected terminal and its children."); await terminals.close(String(payload.id || ""), root, sessionId, assistantId, payload.requestId); return { closed: true }; }
  if (operation === "actions") return { actions: await actions(root) };
  if (operation === "save-actions") { await saveActions(root, payload.actions as ProjectAction[]); return { saved: true }; }
  if (operation === "action-run") { if (payload.confirmed !== true) throw new Error("Inspect and confirm the action command before running."); const action = (await actions(root)).find(item => item.id === payload.id); if (!action) throw new Error("Action no longer exists."); return terminals.create(root, sessionId, action.cwd, action, assistantId); }
  if (operation === "goal") return { goal: await loadGoal(root, sessionId) };
  if (operation === "save-goal") { await saveGoal(root, sessionId, payload.goal as Goal | null); return { saved: true }; }
  if (operation === "runs") return { runs: await journal.list(root) };
  if (operation === "run-detail") return journal.detail(root, String(payload.id || ""));
  if (operation === "run-export") return { path: await journal.export(root, String(payload.id || "")) };
  if (operation === "notifications") return { notifications, muted: notificationMuted, supported: Notification.isSupported() };
  if (operation === "notification-read") { notifications = notifications.map(item => item.id === payload.id || payload.all === true ? { ...item, read: true } : item); await atomicJson(notificationFile, notifications); return { notifications }; }
  if (operation === "notification-mute") { notificationMuted = payload.muted === true; await atomicJson(path.join(runtimeRoot,"notification-preferences.json"), {muted:notificationMuted}); return {muted:notificationMuted}; }
  if (operation === "snapshot") return gitSnapshot(root, payload.scope as DiffScope, String(payload.base || ""), String(payload.before || ""), String(payload.after || ""));
  if (operation === "patch") return gitPatch(root, payload as unknown as Parameters<typeof gitPatch>[1]);
  if (operation === "mutate") return gitMutate(root, payload as unknown as Parameters<typeof gitMutate>[1]);
  if (operation === "commit") return gitCommit(root, String(payload.message || ""), String(payload.version || ""));
  if (operation === "push-plan") return gitPushPlan(root, String(payload.remote || ""), String(payload.target || ""));
  if (operation === "push") return gitPush(root, payload.plan as PushPlan, payload.confirmed === true);
  if (operation === "fetch") return { output: await gitOutput(root, ["fetch", "--all", "--prune"]) };
  if (operation === "preview" || operation === "open-editor") {
    const file = String(payload.file || "");
    const relative = path.relative(root, path.resolve(root, file));
    if (isGeneratedMedia(path.resolve(root, file))) {
      if (!mainWindow || _event.sender !== mainWindow.webContents || _event.senderFrame !== mainWindow.webContents.mainFrame
        || !samePath(root, bridge.getProjectRoot()) || typeof payload.sessionId !== "string"
        || (payload.assistantId !== undefined && payload.assistantId !== "aio")) throw new Error("Invalid generated media owner.");
      const admin = bridge;
      const revision = admin.getMediaRevision();
      const active = () => bridge === admin && revision === admin.getMediaRevision() && samePath(root, admin.getProjectRoot());
      const owner = {root, sessionId, assistantId};
      return generatedFile({
        current: () => active() ? owner : null,
        async read(session, relative) {
          const reply = await admin.request("resolveGeneratedMedia", {projectRoot:root, sessionId:session, assistantId, file:relative});
          if (reply.type !== "generated.media" || reply.sessionId !== session || reply.projectRoot !== root
            || reply.assistantId !== (assistantId ?? null) || typeof reply.bytes !== "string" || !reply.artifact)
            throw new Error("Invalid generated media reply.");
          return [reply.artifact as Original, Buffer.from(reply.bytes, "base64")];
        },
        open: (mime, bytes) => openGeneratedMedia(mime, bytes, active),
      }, operation, {...owner, file});
    }
    let preview;
    if (path.isAbsolute(file) && (relative === ".." || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative))) {
      if (payload.assistantId !== undefined && payload.assistantId !== 'aio') throw new Error("Invalid desktop image owner.");
      const assistantId = payload.assistantId as 'aio' | undefined;
      const image = await bridge.request("resolveComputerImage", { projectRoot: root, sessionId, assistantId, file });
      preview = computerImagePreview(image, {sessionId,assistantId});
      if (operation === "open-editor") return {error:"安全快照仅支持应用内预览 / Verified snapshots can only be previewed in the app."};
    } else {
      preview = await readPreview(root, file, Number(payload.offset || 0));
    }
    return operation === "open-editor" ? { error: await shell.openPath(preview.path) } : preview;
  }
  if (operation === "list-directory") return listDirectory(root, String(payload.directory || "."));
  if (operation === "read-file") return readEditorFile(root, String(payload.file || ""));
  if (operation === "save-file") {
    if (coordinator.busy(root)) throw new Error("Wait for the active model run before saving this file.");
    if (typeof payload.text !== "string") throw new Error("Text content is required.");
    return saveEditorFile(root, String(payload.file || ""), payload.text, String(payload.version || ""));
  }
  if (operation === "reviews" || operation === "save-reviews") {
    const owner = createHash("sha256").update(String(payload.sessionId || "new")).digest("hex");
    const directory = path.join(root, ".reverie", "desktop", "reviews"); const file = path.join(directory, `${owner}.json`);
    if (operation === "reviews") { try { return { reviews: JSON.parse(await readFile(file, "utf8")) }; } catch (error) { if ((error as NodeJS.ErrnoException).code === "ENOENT") return { reviews: [] }; throw error; } }
    if (!Array.isArray(payload.reviews)) throw new Error("Invalid review records.");
    awaitDirectory(directory); await writeFile(file, JSON.stringify(payload.reviews, null, 2), "utf8"); return { saved: true };
  }
  throw new Error("Unknown workspace operation.");
});
ipcMain.handle("desktop:git-switch-branch", async (_event, name: unknown, remote: unknown) => {
  if (!bridge || typeof name !== "string" || typeof remote !== "boolean") throw new Error("Invalid branch selection.");
  if (coordinator.list().some(item=>samePath(item.projectRoot,bridge!.getProjectRoot()))) throw new Error("Wait for the active run before switching branches.");
  if (terminals.active(bridge.getProjectRoot()).length) throw new Error("End the workspace terminals before switching branches.");
  return switchGitBranch(bridge.getProjectRoot(), name, remote);
});
ipcMain.handle("desktop:git-create-branch", async (_event, name: unknown) => {
  if (!bridge || typeof name !== "string") throw new Error("Invalid branch name.");
  if (coordinator.list().some(item=>samePath(item.projectRoot,bridge!.getProjectRoot()))) throw new Error("Wait for the active run before switching branches.");
  if (terminals.active(bridge.getProjectRoot()).length) throw new Error("End the workspace terminals before switching branches.");
  return createGitBranch(bridge.getProjectRoot(), name);
});

ipcMain.handle("desktop:select-core-data", async () => {
  if (!mainWindow || !bridge) return null;
  const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
  const result = await dialog.showOpenDialog(mainWindow, {
    title: localizedUiText(preferences.language, "选择 Reverie CLI 数据目录", "Choose the Reverie CLI data folder"),
    defaultPath: bridge.getCoreAppRoot(),
    properties: ["openDirectory", "createDirectory"],
  });
  if (result.canceled || !result.filePaths[0]) return null;
  let coreAppRoot = path.resolve(result.filePaths[0]);
  if (path.basename(coreAppRoot).toLowerCase() === ".reverie") coreAppRoot = path.dirname(coreAppRoot);
  await bridge.stop("Core data directory changed.", true);
  bridge.setCoreAppRoot(coreAppRoot);
  await updateDesktopSettings({ coreAppRoot });
  await bridge.start();
  return coreAppRoot;
});

ipcMain.handle("desktop:paths", async () => ({
  projectRoot: bridge?.getProjectRoot() ?? "",
  kernelPath: activeKernelPath,
  coreAppRoot: bridge?.getCoreAppRoot() ?? defaultCoreAppRoot(),
  runtimeRoot,
  desktopExecutable: process.execPath,
  desktopBuild: await readJson(path.join(app.getAppPath(), "dist-electron", "reverie-build.json"), null),
  pluginStartupEvents: bridge?.getPluginStartupEvents() ?? [],
}));

ipcMain.handle("desktop:appearance", () => appearancePayload());

ipcMain.handle("desktop:set-appearance", async (_event, value: unknown, owner?: unknown) => {
  const theme = normalizeThemePreference(value);
  const updated = await mutateDesktopSettings((settings) => {
    const ui = normalizeUiPreferences(settings.ui);
    const target = owner === undefined ? ui.uiVariant : normalizeUiVariant(owner);
    return target === "liquid-glass"
      ? { ...settings, ui: { ...ui, liquidGlassAppearance: { ...ui.liquidGlassAppearance, theme } } }
      : { ...settings, theme };
  });
  nativeTheme.themeSource = uiThemePreference(normalizeUiPreferences(updated.ui), updated.theme);
  applyWindowAppearance();
  const appearance = appearancePayload();
  mainWindow?.webContents.send("desktop:appearance-changed", appearance);
  return appearance;
});

ipcMain.handle("desktop:ui-preferences", async () => {
  const settings = await readDesktopSettings();
  return uiPreferencesPayload(normalizeUiPreferences(settings.ui));
});

ipcMain.handle("desktop:set-ui-preferences", async (_event, patch: JsonRecord, owner?: unknown) => {
  const safePatch = { ...(patch ?? {}) };
  delete safePatch.backgroundPath;
  delete safePatch.backgroundUrl;
  delete safePatch.backgroundName;
  delete safePatch.liquidGlassAppearance;
  const updated = await mutateDesktopSettings((settings) => ({
    ...settings,
    ui: mergeUiPreferences(settings.ui, safePatch, owner === undefined ? undefined : normalizeUiVariant(owner)),
  }));
  const ui = normalizeUiPreferences(updated.ui);
  if (Object.hasOwn(safePatch, "uiVariant")) {
    nativeTheme.themeSource = uiThemePreference(ui, updated.theme);
    applyWindowAppearance();
    mainWindow?.webContents.send("desktop:appearance-changed", appearancePayload());
  }
  // Pane controls already reconcile their own optimistic, sequenced requests.
  // A full snapshot here can roll back a newer pane request while saving a view.
  const passive: JsonRecord = {};
  if (Object.hasOwn(safePatch, "language")) passive.language = ui.language;
  if (Object.hasOwn(safePatch, "viewPresentations")) passive.viewPresentations = ui.viewPresentations;
  if (Object.keys(passive).length) mainWindow?.webContents.send("core:event", { type: "desktop.preferences", preferences: passive });
  return uiPreferencesPayload(ui);
});

ipcMain.handle("desktop:select-background", async () => {
  if (!mainWindow) return null;
  const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
  const result = await dialog.showOpenDialog(mainWindow, {
    title: localizedUiText(preferences.language, "选择 Reverie 背景图片", "Choose a Reverie background image"),
    properties: ["openFile"],
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "bmp"] }],
  });
  if (result.canceled || !result.filePaths[0]) return null;
  const source = path.resolve(result.filePaths[0]);
  const extension = path.extname(source).toLowerCase() || ".png";
  const owner = preferences.uiVariant;
  const destination = path.join(runtimePaths.backgrounds, `workspace-background-${owner}-${Date.now()}${extension}`);
  if (source.toLowerCase() !== destination.toLowerCase()) {
    await copyFile(source, destination);
  }
  let previousBackgroundPath = "";
  const updated = await mutateDesktopSettings((settings) => {
    const current = normalizeUiPreferences(settings.ui);
    const appearance = effectiveUiPreferences({ ...current, uiVariant: owner });
    previousBackgroundPath = appearance.backgroundPath;
    return {
      ...settings,
      ui: mergeUiPreferences(current, {
        backgroundPreset: "custom",
        backgroundPath: destination,
        backgroundOpacity: appearance.backgroundOpacity < 0.72 ? 0.9 : appearance.backgroundOpacity,
      }, owner),
    };
  });
  if (
    previousBackgroundPath
    && path.dirname(previousBackgroundPath).toLowerCase() === runtimePaths.backgrounds.toLowerCase()
    && previousBackgroundPath.toLowerCase() !== destination.toLowerCase()
    && ![updated.ui?.backgroundPath, updated.ui?.liquidGlassAppearance.backgroundPath].includes(previousBackgroundPath)
  ) {
    await rm(previousBackgroundPath, { force: true }).catch(() => undefined);
  }
  const ui = normalizeUiPreferences(updated.ui);
  return uiPreferencesPayload(ui);
});

ipcMain.handle("desktop:clear-background", async (_event, owner?: unknown) => {
  let backgroundPath = "";
  const updated = await mutateDesktopSettings((settings) => {
    const current = normalizeUiPreferences(settings.ui);
    const target = owner === undefined ? current.uiVariant : normalizeUiVariant(owner);
    backgroundPath = effectiveUiPreferences({ ...current, uiVariant: target }).backgroundPath;
    return { ...settings, ui: mergeUiPreferences(current, { backgroundPreset: target === "liquid-glass" ? "liquid-glass" : "none", backgroundPath: "" }, target) };
  });
  if (
    backgroundPath
    && path.dirname(backgroundPath).toLowerCase() === runtimePaths.backgrounds.toLowerCase()
    && ![updated.ui?.backgroundPath, updated.ui?.liquidGlassAppearance.backgroundPath].includes(backgroundPath)
  ) {
    await rm(backgroundPath, { force: true }).catch(() => undefined);
  }
  const ui = normalizeUiPreferences(updated.ui);
  return uiPreferencesPayload(ui);
});

ipcMain.handle("desktop:reveal", async (_event, target: string) => {
  if (!bridge) return false;
  const resolved = path.resolve(String(target ?? ""));
  const allowedRoots = [bridge.getProjectRoot(), bridge.getCoreAppRoot(), runtimeRoot, path.dirname(activeKernelPath)].map((item) =>
    path.resolve(item),
  );
  if (!allowedRoots.some((root) => pathIsWithin(resolved, root))) return false;
  shell.showItemInFolder(resolved);
  return true;
});

ipcMain.handle("desktop:open-external", async (_event, url: string) => {
  if (!/^https?:\/\//i.test(String(url ?? ""))) return false;
  await shell.openExternal(url);
  return true;
});

const RATS_PROVIDER_PICKERS: Record<string, { chinese: string; english: string; filterName: string }> = {
  // Only the compiled-in providers get bespoke picker copy. User-declared
  // providers are named by the settings file, which this process does not read,
  // so they fall through to the generic picker below.
  "reverie.engine": {
    chinese: "选择 Reverie Engine 可执行文件",
    english: "Choose a Reverie Engine executable",
    filterName: "Reverie Engine",
  },
};

/** A dotted, lowercase provider id — the shape the core's validator accepts. */
const RATS_PROVIDER_ID_PATTERN = /^[a-z][a-z0-9]{1,31}(\.[a-z0-9][a-z0-9_-]{0,31}){1,3}$/;

async function selectRatsProvider(providerId: string): Promise<string | null> {
  if (!mainWindow) return null;
  const normalized = String(providerId ?? "").trim();
  // The core owns which provider ids exist: it holds the compiled-in allowlist
  // *and* the user's definitions, and this process reads neither. Refusing an
  // id here on the strength of a hardcoded map would make a provider the user
  // legitimately defined unregisterable from the GUI, so the check is on shape
  // only. Naming a nonexistent provider fails in the core, where it should.
  if (!RATS_PROVIDER_ID_PATTERN.test(normalized)) {
    throw new Error(`Unsupported RATS provider: ${normalized || "unknown"}`);
  }
  const picker = RATS_PROVIDER_PICKERS[normalized] ?? {
    chinese: `选择 ${normalized} 的可执行文件`,
    english: `Choose an executable for ${normalized}`,
    filterName: normalized,
  };
  const preferences = normalizeUiPreferences((await readDesktopSettings()).ui);
  const result = await dialog.showOpenDialog(mainWindow, {
    title: localizedUiText(preferences.language, picker.chinese, picker.english),
    defaultPath: executableHome,
    properties: ["openFile"],
    filters: process.platform === "win32"
      ? [{ name: picker.filterName, extensions: ["exe"] }]
      : undefined,
  });
  if (result.canceled || !result.filePaths[0]) return null;
  return path.resolve(result.filePaths[0]);
}

ipcMain.handle("desktop:select-rats-provider", async (_event, providerId: unknown) =>
  selectRatsProvider(String(providerId ?? "")),
);

// Deprecated alias retained for packaged renderer compatibility.
ipcMain.handle("desktop:select-rats-engine", async () => selectRatsProvider("reverie.engine"));

async function runTuiFromDesktop(settings: DesktopSettings): Promise<void> {
  const executable = await selectKernelPath(false);
  const projectRoot = launchOptions.projectRoot && isWorkspaceDirectory(launchOptions.projectRoot)
    ? launchOptions.projectRoot
    : settings.projectRoot && isWorkspaceDirectory(settings.projectRoot)
      ? settings.projectRoot
      : process.cwd();
  await new Promise<void>((resolve, reject) => {
    const child = spawn(executable, [projectRoot, ...launchOptions.tuiArgs], {
      cwd: projectRoot,
      windowsHide: false,
      stdio: "inherit",
      env: {
        ...process.env,
        REVERIE_APP_ROOT: settings.coreAppRoot && existsSync(settings.coreAppRoot)
          ? path.resolve(settings.coreAppRoot)
          : defaultCoreAppRoot(),
        REVERIE_DESKTOP_SETTINGS: runtimePaths.settings,
        PYTHONIOENCODING: "utf-8",
        PYTHONUTF8: "1",
      },
    });
    child.once("error", reject);
    child.once("exit", (code) => {
      app.exit(code ?? 1);
      resolve();
    });
  });
}

app.whenReady().then(async () => {
  if (!ownsDesktopInstance) return;
  // Windows attributes a toast to whatever AppUserModelID raised it; without this
  // the notification reads as "electron.app.…" instead of Reverie. Harmless on
  // macOS/Linux, which ignore the id.
  app.setAppUserModelId("ai.reverie.desktop");
  if (launchOptions.isolationProbe) {
    // Verification entry point: a dedicated window and session partition, never the user's.
    const code = await runIsolationProbe({
      uiRoot,
      runtimeRoot,
      reportPath: launchOptions.isolationProbeReport,
    }).catch(error => {
      log(`Isolation probe failed: ${error instanceof Error ? error.stack ?? error.message : String(error)}`);
      process.stdout.write(`isolation probe crashed: ${error instanceof Error ? error.message : String(error)}\n`);
      return 2;
    });
    app.exit(code);
    return;
  }
  const settings = await readDesktopSettings();
  const startupMode = resolveDesktopStartupMode(
    launchOptions,
    normalizeUiPreferences(settings.ui).startupMode,
  );
  notifications = await readJson(notificationFile, []);
  notificationMuted = (await readJson(path.join(runtimeRoot,"notification-preferences.json"), {muted:false})).muted;
  if (startupMode === "tui") {
    await runTuiFromDesktop(settings);
    return;
  }
  await createWindow();
  app.on("activate", async () => {
    if (BrowserWindow.getAllWindows().length === 0) await createWindow();
    else if (mainWindow) showWindow(mainWindow);
  });
});

nativeTheme.on("updated", () => {
  applyWindowAppearance();
  mainWindow?.webContents.send("desktop:appearance-changed", appearancePayload());
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") app.quit();
});

let coreStoppedForQuit = false;
let coreStoppingForQuit = false;
app.on("before-quit", (event) => {
  quitRequested = true;
  if (coreStoppedForQuit) return;
  event.preventDefault();
  if (coreStoppingForQuit) return;
  coreStoppingForQuit = true;
  const activeBridge = bridge;
  aioHost?.stop();
  bridge = null;
  for (const entry of coordinator.list()) if (entry.state === "queued") coordinator.cancelQueued(entry.projectRoot, entry.sessionId,entry.assistantId);
  void Promise.all([activeBridge?.stop("Application is closing.", true, true), terminals.closeAll(), workerPool.close()]).finally(() => {
    coreStoppedForQuit = true;
    app.quit();
  });
});

app.on("will-quit", () => {
  windowTray?.destroy();
  windowTray = null;
});
