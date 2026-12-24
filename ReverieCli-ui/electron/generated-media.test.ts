import {createHash} from 'node:crypto';
import path from 'node:path';
import {expect,it,vi} from 'vitest';
import {generatedFile,type GeneratedMediaAccess} from './generated-media';

const root = path.resolve('project');
const file = 'out/media-' + 'a'.repeat(64) + '-01.png';
const owner = {root,sessionId:'selected'};
const bytes = Buffer.from('original');
const artifact = {path:path.resolve(root,file),relative_path:file,mime_type:'image/png',
  byte_length:bytes.length,sha256:createHash('sha256').update(bytes).digest('hex')};

it('checks the current session again after loading the original',async()=>{
  const open = vi.fn(async()=> '');
  let current = owner;
  const access: GeneratedMediaAccess = {
    current:()=>current,open,
    async read(){current={root,sessionId:'other'};return [artifact,bytes];}
  };
  await expect(generatedFile(access,'open-editor',{...owner,file})).rejects.toThrow();
  expect(open).not.toHaveBeenCalled();
});

it('opens the verified buffer and rejects same-size edits',async()=>{
  const open = vi.fn(async()=> '');
  const snapshot = Buffer.from(bytes);
  const access: GeneratedMediaAccess = {current:()=>owner,open,async read(){return [artifact,snapshot];}};
  await generatedFile(access,'open-editor',{...owner,file});
  expect(open).toHaveBeenCalledWith('image/png',bytes);
  snapshot[0]^=1;
  await expect(generatedFile(access,'open-editor',{...owner,file})).rejects.toThrow();
  expect(open).toHaveBeenCalledTimes(1);
});

it('does not fall through to ordinary file handling for a Windows stream alias',async()=>{
  const access: GeneratedMediaAccess = {current:()=>owner,async open(){return '';},async read(){throw Error('invalid');}};
  await expect(generatedFile(access,'preview',{...owner,file:file+'::$DATA'})).rejects.toThrow();
});
