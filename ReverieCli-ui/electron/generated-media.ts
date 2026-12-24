import { createHash } from 'node:crypto';
import path from 'node:path';
import type { Preview } from './workbench';

type Owner = { root: string; sessionId: string; assistantId?: 'aio' };
export type Original = { path: string; relative_path: string; mime_type: string; byte_length: number; sha256: string };

// Private desktop dependencies. Bind read to the restored Kernel and open to a byte sink.
export interface GeneratedMediaAccess {
  current(): Owner | null;
  read(session: string, relative: string): Promise<[Original, Buffer]>;
  open(mime: string, bytes: Buffer): Promise<string>;
}

const formats = new Map([['png','image/png'], ['jpg','image/jpeg'], ['webp','image/webp'], ['mp4','video/mp4']]);

export function isGeneratedMedia(file: string): boolean {
  return /^media-[a-f0-9]{64}-[0-9]{2}\.(png|jpg|webp|mp4)[. ]*$/i.test(path.basename(file).split(':',1)[0]);
}

export async function generatedFile(access: GeneratedMediaAccess, operation: 'preview' | 'open-editor',
  input: { root: string; sessionId: string; assistantId?: unknown; file: string }): Promise<Preview | {error: string} | undefined> {
  const { root, sessionId, assistantId, file } = input;
  const name = path.basename(path.resolve(root, file));
  if (!isGeneratedMedia(name)) return;
  if (name.includes(':')) throw new Error('Invalid generated media stream.');
  const relative = path.isAbsolute(file) ? path.relative(root, file).split(path.sep).join('/') : file.split(path.sep).join('/');
  const parts = relative.split('/');
  const current = () => {
    const owner = access.current();
    return owner && owner.root === root && owner.sessionId === sessionId && owner.assistantId === assistantId;
  };
  if (!sessionId || !current() || path.isAbsolute(relative) || parts.length < 2 || parts.some(p => !p || p === '.' || p === '..')) {
    throw new Error('Restore the original media session in its workspace.');
  }
  const [artifact, bytes] = await access.read(sessionId, relative);
  const mime = formats.get(path.extname(name).slice(1));
  const video = mime === 'video/mp4';
  if (!current() || !mime || artifact.mime_type !== mime || artifact.relative_path !== relative
    || !path.isAbsolute(artifact.path) || (path.isAbsolute(file) && artifact.path !== file)
    || !Buffer.isBuffer(bytes) || !bytes.length || bytes.length > (video ? 256 : 20) * 1024 * 1024
    || bytes.length !== artifact.byte_length || createHash('sha256').update(bytes).digest('hex') !== artifact.sha256) {
    throw new Error('The original generated file could not be verified.');
  }
  if (operation === 'open-editor') return {error: await access.open(mime, bytes)};
  return {path:artifact.path, relativePath:relative, version:artifact.sha256, kind:video ? 'unsupported' : 'image',
    ...(video ? {} : {url:'data:'+mime+';base64,'+bytes.toString('base64')}),
    size:bytes.length, modifiedAt:'', totalLines:0, offset:0, next:null};
}
