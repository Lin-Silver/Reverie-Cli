import {createHash} from 'node:crypto';
import type {Preview} from './workbench';

export interface ComputerImageOwner {sessionId:string;assistantId?:string;runId?:string}

export function computerImagePreview(value:unknown,owner:ComputerImageOwner):Preview {
  const fail=()=>{throw new Error('Desktop image snapshot could not be verified.');};
  if(!value || typeof value!=='object' || !owner.sessionId) return fail();
  const image=value as Record<string,unknown>;
  const maximum=20*1024*1024;
  if(image.type!=='computer.image' || typeof image.path!=='string' || !image.path || image.mime_type!=='image/png'
    || image.session_id!==owner.sessionId || image.assistant_id!==(owner.assistantId ?? null)
    || typeof image.run_id!=='string' || !image.run_id.trim() || owner.runId!==undefined && image.run_id!==owner.runId
    || typeof image.byte_length!=='number' || !Number.isSafeInteger(image.byte_length) || image.byte_length<8 || image.byte_length>maximum
    || typeof image.sha256!=='string' || !/^[a-f0-9]{64}$/.test(image.sha256)
    || typeof image.image_base64!=='string' || image.image_base64.length!==Math.ceil(image.byte_length/3)*4
    || !/^[A-Za-z0-9+/]*={0,2}$/.test(image.image_base64)) return fail();
  const bytes=Buffer.from(image.image_base64,'base64');
  if(bytes.length!==image.byte_length || bytes.toString('base64')!==image.image_base64
    || !bytes.subarray(0,8).equals(Buffer.from([137,80,78,71,13,10,26,10]))
    || createHash('sha256').update(bytes).digest('hex')!==image.sha256) return fail();
  return {path:image.path,relativePath:image.path,version:image.sha256,kind:'image',url:`data:image/png;base64,${image.image_base64}`,
    size:bytes.length,modifiedAt:'',totalLines:0,offset:0,next:null,snapshot:true};
}
