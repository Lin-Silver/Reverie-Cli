import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { createHash, randomUUID } from "node:crypto";
import { copyFile, mkdir, readFile, realpath, readdir, writeFile, unlink } from "node:fs/promises";
import path from "node:path";
import { within } from "./attachments";
import { gitOutput } from "./workbench";
import { atomicJson, readJson } from "./session-workspace";

const exec=promisify(execFile);
export interface ManagedWorkspace { id:string;name:string;path:string;parentRoot:string;base:string;head:string;state:"active"|"archived";createdAt:string;snapshotRef?:string;archivePath?:string;ignoredFiles?:string[];ignoredVersions?:Record<string,string>;copiedFiles?:string[] }
export interface ArchivePlan { workspace:ManagedWorkspace;version:string;head:string;changes:string;ignored:string[];files:string[] }
const hash=(value:string|Buffer)=>createHash("sha256").update(value).digest("hex");
const manifest=(root:string)=>path.join(root,".reverie","desktop","worktrees.json");
async function rootPath(root:string){const list=await gitOutput(root,["worktree","list","--porcelain"]);const primary=list.split("\n").find(line=>line.startsWith("worktree "));return realpath(primary ? primary.slice(9) : (await gitOutput(root,["rev-parse","--show-toplevel"])).trim());}
export async function listManaged(root:string):Promise<ManagedWorkspace[]>{return readJson(manifest(await rootPath(root)),[]);}
async function exclude(root:string){const file=path.resolve(root,(await gitOutput(root,["rev-parse","--git-path","info/exclude"])).trim());let previous="";try{previous=await readFile(file,"utf8");}catch(error){if((error as NodeJS.ErrnoException).code!=="ENOENT")throw error;}const added=["/.reverie/worktrees/","/.reverie/worktree-archives/","/.reverie/desktop/"].filter(value=>!previous.split(/\r?\n/).includes(value));if(added.length){await mkdir(path.dirname(file),{recursive:true});await writeFile(file,`${previous}\n${added.join("\n")}\n`);}}
export async function ensureManaged(parentRoot:string,id:string):Promise<ManagedWorkspace>{const root=await rootPath(parentRoot);const item=(await listManaged(root)).find(entry=>entry.id===id);if(!item)throw new Error("This directory is not a registered Reverie worktree.");const managed=path.join(root,".reverie","worktrees");if(path.dirname(path.resolve(item.path)).toLowerCase()!==managed.toLowerCase())throw new Error("Worktree path is outside the managed directory.");if(item.state==="active"){const actual=await realpath(item.path);if(actual.toLowerCase()!==path.resolve(item.path).toLowerCase() || !within(await realpath(managed),actual))throw new Error("Managed worktree was replaced by a symlink.");}return item;}
async function refuseNested(root:string):Promise<void>{const submodules=(await gitOutput(root,["ls-files","--stage"])).split("\n").filter(line=>line.startsWith("160000 "));if(submodules.length)throw new Error("Worktrees with submodules cannot be archived.");async function walk(directory:string){for(const entry of await readdir(directory,{withFileTypes:true})){if(entry.name===".git" && directory!==root)throw new Error(`Embedded Git repository: ${directory}`);if(entry.isSymbolicLink())throw new Error(`Preserve or remove the symlink explicitly before archiving: ${path.join(directory,entry.name)}`);if(entry.isDirectory() && entry.name!==".git")await walk(path.join(directory,entry.name));}}await walk(root);}
async function fingerprint(root:string,files:string[]):Promise<string>{const entries:string[]=[];for(const file of [...files].sort()){const target=path.resolve(root,file);if(!within(root,target))throw new Error("File is outside the managed worktree.");try{const actual=await realpath(target);if(!within(root,actual))throw new Error("File target is outside the worktree.");entries.push(`${file}\0${hash(await readFile(target))}`);}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")entries.push(`${file}\0deleted`);else throw error;}}return hash(entries.join("\0"));}
const recentSnapshots = new Map<string, { head: string; tree: string; commit: string }>();
export async function workingSnapshot(root:string,ref:string):Promise<string>{
  if(!/^refs\/reverie\/(runs|archives)\/[\w/-]+$/.test(ref))throw new Error("Invalid private snapshot ref.");
  await exclude(root);const directory=path.join(root,".reverie","desktop","snapshots");await mkdir(directory,{recursive:true});const index=path.join(directory,`${randomUUID()}.index`);const env={...process.env,GIT_INDEX_FILE:index,GIT_AUTHOR_NAME:"Reverie local snapshot",GIT_AUTHOR_EMAIL:"snapshot@local.invalid",GIT_COMMITTER_NAME:"Reverie local snapshot",GIT_COMMITTER_EMAIL:"snapshot@local.invalid"};
  const git=async(args:string[])=>{const result=await exec("git",process.platform==="win32"?["-c","core.longpaths=true",...args]:args,{cwd:root,env,windowsHide:true,maxBuffer:128*1024*1024,timeout:120000});return result.stdout.trim();};
  let head="";try{head=await git(["rev-parse","--verify","HEAD"]);}catch{/* unborn repository */}
  try{await git(head?["read-tree","HEAD"]:["read-tree","--empty"]);await git(["add","-A","--","."]);const tree=await git(["write-tree"]);
    // Each run still scans current bytes and retains its own recovery ref. When
    // both content and parent are unchanged, reuse the existing Git object.
    const previous=recentSnapshots.get(root);
    const commit=previous?.tree===tree && previous.head===head ? previous.commit : await git(["commit-tree",tree,...(head?["-p",head]:[]),"-m","Reverie recoverable local snapshot"]);
    await git(["update-ref",ref,commit]);recentSnapshots.set(root,{head,tree,commit});return commit;
  }finally{await unlink(index).catch(error=>{if((error as NodeJS.ErrnoException).code!=="ENOENT")throw error;});}
}
export async function createManaged(projectRoot:string,name:string,base:string,copiedFiles:string[]=[],expectedVersion=""):Promise<ManagedWorkspace>{
  const root=await rootPath(projectRoot);if(!/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(name) || /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(name))throw new Error("Use a short worktree name containing letters, numbers, hyphens or underscores.");
  const commit=(await gitOutput(root,["rev-parse","--verify",`${base || "HEAD"}^{commit}`])).trim();const id=randomUUID();const target=path.join(root,".reverie","worktrees",name);await exclude(root);await mkdir(path.dirname(target),{recursive:true});
  if(copiedFiles.length){const plan=await copyPlan(root);if(!expectedVersion || plan.version!==expectedVersion || copiedFiles.some(file=>!plan.files.includes(file)))throw new Error("Selected copy files changed. Review the scope again.");}
  const item:ManagedWorkspace={id,name,path:target,parentRoot:root,base,head:commit,state:"active",createdAt:new Date().toISOString(),copiedFiles};await gitOutput(root,["worktree","add","--detach",target,commit]);
  // Register immediately after Git succeeds, so a failed copy remains recoverable.
  await atomicJson(manifest(root),[...(await listManaged(root)),item]);
  if(copiedFiles.length && (await copyPlan(root)).version!==expectedVersion)throw new Error("Copy scope changed while Git created the directory. The registered worktree was retained.");
  for(const file of copiedFiles){if(file.split(/[\\/]/).some(part=>part===".git" || part===".reverie"))throw new Error("Managed metadata and secrets are not copied into new worktrees.");const source=path.resolve(root,file);const destination=path.resolve(target,file);if(!within(root,source) || !within(target,destination))throw new Error("Copy scope escaped the selected workspace.");try{if(!within(root,await realpath(source)))throw new Error("Copy scope escaped the selected workspace.");await mkdir(path.dirname(destination),{recursive:true});await copyFile(source,destination);if(hash(await readFile(source))!==hash(await readFile(destination)))throw new Error(`Copied file did not match: ${file}`);}catch(error){if((error as NodeJS.ErrnoException).code!=="ENOENT")throw error;await unlink(destination).catch(error=>{if((error as NodeJS.ErrnoException).code!=="ENOENT")throw error;});}}
  if(copiedFiles.length && (await copyPlan(root)).version!==expectedVersion)throw new Error("Copy scope changed during copying. The registered worktree was retained.");
  return item;
}
export async function copyPlan(root:string):Promise<{files:string[];version:string;sourceRoot:string}>{root=await rootPath(root);const changed=(await gitOutput(root,["diff","HEAD","--name-only","-z"])).split("\0").filter(Boolean);const untracked=(await gitOutput(root,["ls-files","--others","--exclude-standard","-z"])).split("\0").filter(Boolean);const files=[...new Set([...changed,...untracked])].filter(file=>!file.split(/[\\/]/).some(part=>part===".git" || part===".reverie"));return {files,version:await fingerprint(root,files),sourceRoot:root};}
export async function archivePlan(root:string,id:string):Promise<ArchivePlan>{const item=await ensureManaged(root,id);if(item.state!=="active")throw new Error("Worktree is already archived.");await refuseNested(item.path);const [head,changes,tracked,untracked,ignored]=await Promise.all([gitOutput(item.path,["rev-parse","HEAD"]),gitOutput(item.path,["status","--porcelain=v1"]),gitOutput(item.path,["ls-files","-z"]),gitOutput(item.path,["ls-files","--others","--exclude-standard","-z"]),gitOutput(item.path,["ls-files","--others","--ignored","--exclude-standard","-z"])]);const ignoredFiles=ignored.split("\0").filter(Boolean);const files=[...new Set([...tracked.split("\0"),...untracked.split("\0"),...ignoredFiles].filter(Boolean))];return {workspace:item,head:head.trim(),changes,ignored:ignoredFiles,files,version:await fingerprint(item.path,files)};}
export async function archiveManaged(root:string,id:string,expectedVersion:string,preserveIgnored:string[],discardIgnored:string[]):Promise<ManagedWorkspace>{
  root=await rootPath(root);const plan=await archivePlan(root,id);const item=plan.workspace;if(plan.version!==expectedVersion)throw new Error("Archive contents changed. Review the plan again.");
  if(preserveIgnored.some(file=>discardIgnored.includes(file)) || plan.ignored.some(file=>!preserveIgnored.includes(file) && !discardIgnored.includes(file)) || preserveIgnored.some(file=>!plan.ignored.includes(file)) || discardIgnored.some(file=>!plan.ignored.includes(file)))throw new Error("Choose preserve or discard for every ignored file.");
  const archivePath=path.join(root,".reverie","worktree-archives",id);await mkdir(archivePath,{recursive:true});const ref=`refs/reverie/archives/${id}`;const snapshot=await workingSnapshot(item.path,ref);await atomicJson(path.join(archivePath,"plan.json"),plan);
  const contents:Array<{file:string;version:string}>=[];
  for(const file of plan.files.filter(file=>!plan.ignored.includes(file))){const source=path.resolve(item.path,file);const destination=path.resolve(archivePath,"bytes",file);if(!within(archivePath,destination))throw new Error("Archive file escaped managed storage.");let bytes:Buffer;try{bytes=await readFile(source);}catch(error){if((error as NodeJS.ErrnoException).code==="ENOENT")continue;throw error;}await mkdir(path.dirname(destination),{recursive:true});await writeFile(destination,bytes);const version=hash(bytes);if(hash(await readFile(destination))!==version)throw new Error(`Archive byte verification failed: ${file}`);contents.push({file,version});}
  await atomicJson(path.join(archivePath,"contents.json"),contents);
  const ignoredVersions:Record<string,string>={};
  for(const file of preserveIgnored){const source=path.resolve(item.path,file);const destination=path.resolve(archivePath,"ignored",file);if(!within(archivePath,destination) || !within(item.path,await realpath(source)))throw new Error("Ignored file escaped archive scope.");await mkdir(path.dirname(destination),{recursive:true});const version=hash(await readFile(source));await copyFile(source,destination);if(hash(await readFile(destination))!==version)throw new Error(`Archive copy verification failed: ${file}`);ignoredVersions[file]=version;}
  if(await fingerprint(item.path,plan.files)!==plan.version)throw new Error("Files changed during archival. The worktree and snapshot were retained.");
  // The private ref now retains the original commit ancestry and working bytes.
  // Detach only this worktree's HEAD, then make its index match that same tree.
  await gitOutput(item.path,["update-ref","--no-deref","HEAD",snapshot]);await gitOutput(item.path,["read-tree",snapshot]);
  if((await gitOutput(item.path,["status","--porcelain=v1","--untracked-files=all"])).trim())throw new Error("Worktree is still dirty; refusing removal. Recovery snapshot is retained.");
  await gitOutput(root,["worktree","remove","--",item.path]);
  const archived:ManagedWorkspace={...item,state:"archived",snapshotRef:ref,archivePath,ignoredFiles:preserveIgnored,ignoredVersions,head:snapshot};await atomicJson(manifest(root),(await listManaged(root)).map(entry=>entry.id===id?archived:entry));return archived;
}
export async function restoreManaged(root:string,id:string):Promise<ManagedWorkspace>{root=await rootPath(root);const item=await ensureManaged(root,id);if(item.state!=="archived" || !item.snapshotRef || !item.archivePath)throw new Error("No archived snapshot is available.");const expected=path.join(root,".reverie","worktree-archives",id);if(path.resolve(item.archivePath).toLowerCase()!==expected.toLowerCase())throw new Error("Archive path is outside managed storage.");const commit=(await gitOutput(root,["rev-parse","--verify",`${item.snapshotRef}^{commit}`])).trim();
  const contents=await readJson<Array<{file:string;version:string}>>(path.join(expected,"contents.json"),[]);
  const files=contents.map(entry=>({...entry,source:path.resolve(expected,"bytes",entry.file)}));
  for(const file of item.ignoredFiles || []){const source=path.resolve(expected,"ignored",file);if(!within(expected,await realpath(source)))throw new Error("Restored bytes escaped managed storage.");files.push({file,version:item.ignoredVersions?.[file] || hash(await readFile(source)),source});}
  // Validate all saved bytes before Git creates a destination or changes its registration.
  for(const entry of files){if(!within(expected,await realpath(entry.source)) || !within(item.path,path.resolve(item.path,entry.file)))throw new Error("Restored bytes escaped managed storage.");if(hash(await readFile(entry.source))!==entry.version)throw new Error(`Archived file changed: ${entry.file}`);}
  await gitOutput(root,["worktree","add","--detach",item.path,commit]);
  const restored:ManagedWorkspace={...item,state:"active",head:commit};await atomicJson(manifest(root),(await listManaged(root)).map(entry=>entry.id===id?restored:entry));
  for(const entry of files){const target=path.resolve(item.path,entry.file);const bytes=await readFile(entry.source);if(hash(bytes)!==entry.version)throw new Error(`Archived file changed: ${entry.file}`);await mkdir(path.dirname(target),{recursive:true});await writeFile(target,bytes);if(hash(await readFile(target))!==entry.version)throw new Error(`Restore byte verification failed: ${entry.file}`);}
  return restored;
}
