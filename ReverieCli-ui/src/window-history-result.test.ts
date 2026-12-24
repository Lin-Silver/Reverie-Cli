import { describe, expect, it } from 'vitest';
import { groupTranscriptMessages } from './session-utils';
import { parseComputerResult } from './computer-result';

const detail = 'UPSTREAM_SYNTHETIC_DETAIL';
const makeEnvelope = (code: string, command: string) => ({
  version: '2.6', command, ok: false,
  error: { code, message: detail, target: { title: 'PAST_FIXTURE_TITLE' },
    disposition: { delivery: 'not_delivered', retry: 'safe' } },
});
const makeSaved = (envelope: ReturnType<typeof makeEnvelope>) => ({
  success: false, output: '', error: JSON.stringify(envelope), status: 'error', data: envelope,
});
function replay(name: string, content: string) {
  const rows = groupTranscriptMessages([{ role: 'tool', name, tool_call_id: 'fixture-one', content }]);
  const row = rows[0];
  if (row.kind !== 'activity') throw new Error('Expected a restored activity row');
  return row.events[0];
}

describe('restored window observation rejection', () => {
  it.each([
    ['computer_snapshot', 'STALE_WINDOW', 'list-windows'],
    ['computer_find', 'STALE_WINDOW', 'find'],
    ['computer_wait', 'UNKNOWN_WINDOW', 'wait'],
    ['computer_get', 'STALE_REF', 'get'],
    ['computer_is', 'STALE_WINDOW', 'list-windows'],
  ])('keeps canonical %s %s failed after history restore', (tool, code, command) => {
    const content = JSON.stringify(makeSaved(makeEnvelope(code, command)));
    const event = replay(tool, content);
    expect(event).toMatchObject({ status: 'error', success: false, output: content });
    expect(event.data).toBeUndefined();
    expect(event.error).toEqual(JSON.stringify({
      version: '2.6', command, ok: false,
      error: { code, disposition: { delivery: 'not_delivered', retry: 'safe' } },
    }));
    const label = code === 'STALE_WINDOW' ? '窗口引用已失效' : code === 'STALE_REF' ? '控件引用已失效' : '窗口不在当前列表中';
    expect(parseComputerResult(String(event.error))).toMatchObject({ error: true, target: '', label });
    expect(String(event.error)).not.toMatch(/UPSTREAM|PAST_FIXTURE_TITLE/);
  });

  it('does not borrow the earlier title or alter the earlier row', () => {
    const earlier = JSON.stringify({version:'2.6',command:'get',ok:true,data:{window:{title:'EARLIER_TITLE'}}});
    const rejected = JSON.stringify(makeSaved(makeEnvelope('STALE_REF','get')));
    const [row] = groupTranscriptMessages([
      { role: 'tool', name: 'computer_get', tool_call_id: 'earlier', content: earlier },
      { role: 'tool', name: 'computer_get', tool_call_id: 'rejected', content: rejected },
    ]);
    if (row.kind !== 'activity') throw new Error('Expected an activity group');
    expect(row.events[0]).toMatchObject({status:'success',success:true,output:earlier});
    expect(row.events[1]).toMatchObject({status:'error',success:false,output:rejected});
    expect(parseComputerResult(String(row.events[0].output))?.target).toBe('EARLIER_TITLE');
    expect(parseComputerResult(String(row.events[1].error))?.target).toBe('');
    expect(String(row.events[1].error)).not.toMatch(/EARLIER_TITLE|PAST_FIXTURE_TITLE/);
  });

  it('does not use data or a prefixed error as an authoritative saved envelope', () => {
    const valid = makeSaved(makeEnvelope('STALE_REF','get'));
    for (const saved of [
      { ...valid, error: undefined },
      { ...valid, error: 'Error: '+valid.error },
      { ...valid, error: 'not JSON' },
      { ...valid, error: JSON.stringify({ version:'2.6',ok:true,command:'get',data:valid.data }) },
      { ...valid, success: true },
      { ...valid, output: 'unexpected' },
      { ...valid, status: 'unknown' },
    ]) expect(replay('computer_get',JSON.stringify(saved)).error).toBeUndefined();
    expect(replay('computer_get','Error: '+JSON.stringify(valid))).toMatchObject({success:false,status:'error'});
    expect(replay('computer_get','Error: '+JSON.stringify(valid)).error).toBeUndefined();
  });

  it('requires the stored tool owner and exact command/code pair', () => {
    const saved = JSON.stringify(makeSaved(makeEnvelope('STALE_REF','get')));
    for (const name of ['read_file','computer_move','computer_snapshot','COMPUTER_GET','computer_get_extra']) {
      expect(replay(name,saved).error).toBeUndefined();
    }
    for (const [code,command] of [['STALE_REF','snapshot'],['UNKNOWN_WINDOW','get'],['STALE_WINDOW','find'],
      ['NEW_WINDOW_ERROR','get'],['PERMISSION_DENIED','get']]) {
      expect(replay('computer_get',JSON.stringify(makeSaved(makeEnvelope(code,command)))).error).toBeUndefined();
    }
    const mismatched = groupTranscriptMessages([
      {role:'assistant',content:null,tool_calls:[{id:'same',function:{name:'read_file',arguments:'{}'}}]},
      {role:'tool',name:'computer_get',tool_call_id:'same',content:saved}
    ]);
    const row = mismatched.find(item => item.kind === 'activity');
    expect(row?.events[0]).toMatchObject({tool_name:'read_file'});
    expect(row?.events[0].error).toBeUndefined();
  });

  it('does not reinterpret unknown delivery, unsafe retry or foreign protocol', () => {
    const base = makeEnvelope('STALE_REF','get');
    for (const candidate of [
      { ...base, version:'3.0' },
      { ...base, error:{...base.error,disposition:{delivery:'unknown',retry:'unsafe'}} },
      { ...base, error:{...base.error,disposition:{delivery:'not_delivered',retry:'unsafe'}} },
    ]) expect(replay('computer_get',JSON.stringify(makeSaved(candidate))).error).toBeUndefined();
  });
});
