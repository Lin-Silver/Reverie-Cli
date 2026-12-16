import {createHash} from 'node:crypto';
import {describe,expect,it} from 'vitest';
import {computerImagePreview} from './computer-image-preview';

const bytes=Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl6GGcAAAAASUVORK5CYII=','base64');
const snapshot=()=>({type:'computer.image',path:'C:/owner/computer-use/img-0123456789abcdef0123456789abcdef.png',mime_type:'image/png',image_base64:bytes.toString('base64'),sha256:createHash('sha256').update(bytes).digest('hex'),byte_length:bytes.length,session_id:'session-owned',run_id:'native-run',assistant_id:null});
const owner={sessionId:'session-owned'};
describe('same-read Computer Use image preview',()=>{
  it('displays the verified bytes without reopening the legacy path',()=>{
    const value=snapshot();value.path='Z:/a/path/that/does/not/exist.png';
    const result=computerImagePreview(value,owner);
    expect(result.kind).toBe('image');expect(result.url).toBe('data:image/png;base64,'+value.image_base64);
    expect(result.size).toBe(bytes.length);expect(result.version).toBe(value.sha256);
  });
  it.each(['byte_length','sha256','mime_type','image_base64','session_id','run_id','assistant_id'] as const)('rejects a missing %s field',key=>{
    const value:Record<string,unknown>=snapshot();delete value[key];expect(()=>computerImagePreview(value,owner)).toThrow();
  });
  it('rejects corrupt bytes, noncanonical encoding, foreign owners and oversized envelopes',()=>{
    for(const patch of [{byte_length:bytes.length+1},{sha256:'0'.repeat(64)},{image_base64:bytes.toString('base64')+'!'},{session_id:'foreign'},{assistant_id:'aio'},{run_id:''},{mime_type:'image/svg+xml'},{byte_length:20*1024*1024+1}])expect(()=>computerImagePreview({...snapshot(),...patch},owner)).toThrow();
    expect(()=>computerImagePreview(snapshot(),{sessionId:''})).toThrow();
    expect(()=>computerImagePreview(snapshot(),{...owner,runId:'different-run'})).toThrow();
  });
  it('binds an explicitly selected AiO owner',()=>{
    expect(computerImagePreview({...snapshot(),assistant_id:'aio'},{...owner,assistantId:'aio'}).url).toContain(bytes.toString('base64'));
    expect(()=>computerImagePreview(snapshot(),{...owner,assistantId:'aio'})).toThrow();
  });
  it('rejects a coherent digest for non-PNG bytes',()=>{
    const invalid=Buffer.from('not a PNG image');
    expect(()=>computerImagePreview({...snapshot(),image_base64:invalid.toString('base64'),byte_length:invalid.length,sha256:createHash('sha256').update(invalid).digest('hex')},owner)).toThrow();
  });
});
