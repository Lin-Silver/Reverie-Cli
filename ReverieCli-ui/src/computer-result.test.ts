import { describe, expect, it } from 'vitest';
import { parseComputerResult } from './computer-result';

describe('desktop delivery display', () => {
  it('keeps an uncertain error distinct from failure before delivery', () => {
    const result = parseComputerResult('Error: ' + JSON.stringify({version:'2.6',ok:false,command:'click',error:{code:'TIMEOUT',disposition:{delivery:'delivery_uncertain',retry:'unsafe'}}}));
    expect(result?.label).toBe('操作结果不确定');
    expect(result?.retry).toBe('unsafe');
  });
  it.each([
    ['unknown', 'unsafe', '操作结果不确定'],
    ['not_delivered', 'safe', '未发送操作'],
  ])('reports %s as a failure without carrying over the previous target', (delivery, retry, label) => {
    const previous = parseComputerResult(JSON.stringify({
      version: '2.6', command: 'get', ok: true,
      data: { target: { title: 'Previous synthetic window' } },
    }));
    expect(previous?.target).toBe('Previous synthetic window');

    const failure = parseComputerResult(JSON.stringify({
      version: '2.6', command: 'focus', ok: false,
      error: {
        code: 'FIXTURE_REJECTION',
        message: 'Synthetic failure response',
        disposition: { delivery, retry },
      },
    }));
    expect(failure).toMatchObject({ label, target: '', retry, error: true });
  });

  it('shows an image path without treating successful capture as verified action', () => {
    const result = parseComputerResult(JSON.stringify({version:'2.6',ok:true,command:'screenshot',data:{path:'G:/project/screen.png',image_id:'img-1'}}) + '\nMedia: G:/project/screen.png');
    expect(result?.path).toBe('G:/project/screen.png');
    expect(result?.label).toBe('已获取界面信息');
  });
  it('ignores ordinary non-desktop tool output', () => expect(parseComputerResult('saved')).toBeNull());
});

describe('window-list and desktop diagnostic summaries', () => {
  const list = (data?: unknown) => parseComputerResult(JSON.stringify({
    version: '2.6', command: 'list-windows', ok: true, data,
  }));
  const failed = (command: string, code: string, extra: Record<string, unknown> = {}) =>
    parseComputerResult('Error: ' + JSON.stringify({
      version: '2.6', command, ok: false,
      error: { code, disposition: { delivery: 'not_delivered', retry: 'safe' }, ...extra },
    }));

  it('distinguishes an empty window list from a counted list', () => {
    expect(list([])).toMatchObject({ label: '未发现窗口', windowCount: 0, error: false });
    expect(list([{ id: 'w-1', pid: 2, title: 'Synthetic A' }, { id: 'w-2', pid: 3, title: 'Synthetic B' }]))
      .toMatchObject({ label: '已找到 {count} 个窗口', windowCount: 2, error: false, target: '' });
  });

  it('never presents malformed or absent list data as zero windows', () => {
    for (const data of [undefined, null, {}, { length: 0 }, { windows: [] }, [null], [{}], [{ id: '', pid: 2 }], [{ id: 'w-1', pid: '2' }]]) {
      const result = list(data);
      expect(result?.windowCount).toBeUndefined();
      expect(result).toEqual({ label: '未收到窗口列表', target: '', retry: '', error: false });
    }
  });

  it('hides unverified details from a malformed successful list receipt', () => {
    expect(list({ target: { title: 'stale title' }, path: 'stale.png', disposition: { delivery: 'delivered_verified', retry: 'safe' } })).toEqual({ label: '未收到窗口列表', target: '', retry: '', error: false });
  });

  it('keeps non-window receipts and foreign protocol/mode shapes out of window counts', () => {
    for (const command of ['list-displays', 'list-apps', 'status', 'LIST-WINDOWS', 'list-window', 'random']) {
      const result = parseComputerResult(JSON.stringify({ version: '2.6', command, ok: true, data: [] }));
      expect(result?.windowCount).toBeUndefined();
    }
    expect(parseComputerResult(JSON.stringify({ version: '3.0', command: 'list-windows', ok: true, data: [] }))).toBeNull();
    expect(parseComputerResult(JSON.stringify({ version: '2.6', command: 'list-windows', ok: 'true', data: [] }))).toBeNull();
  });

  it('gives registered diagnostic engine failures a fixed summary without upstream text or paths', () => {
    for (const command of ['status', 'list-windows', 'computer_status', 'computer_list_windows']) {
      const result = failed(command, 'ENGINE_UNAVAILABLE', {
        message: 'UPSTREAM_TEST_MESSAGE', target: { title: 'UPSTREAM_TEST_TITLE' }, path: 'UPSTREAM_TEST_PATH.png',
      });
      expect(result).toMatchObject({ label: '桌面引擎暂不可用', target: '', retry: 'safe', error: true });
      expect(result?.path).toBeUndefined();
      expect(result?.windowCount).toBeUndefined();
      expect(JSON.stringify(result)).not.toContain('UPSTREAM_TEST_');
    }
  });

  it('does not turn stale, permission, unknown or unrelated failures into engine failures', () => {
    for (const code of ['PERMISSION_DENIED', 'UNKNOWN_WINDOW', 'SOME_NEW_FAILURE', 'engine_unavailable', 'NO_CODE']) {
      const result = failed('list-windows', code);
      expect(result).toMatchObject({ label: '未发送操作', retry: 'safe', error: true });
      expect(result?.windowCount).toBeUndefined();
    }
    expect(failed('computer_focus', 'ENGINE_UNAVAILABLE')?.label).toBe('未发送操作');
    expect(failed('status-more', 'ENGINE_UNAVAILABLE')?.label).toBe('未发送操作');
    expect(parseComputerResult(JSON.stringify({ version: '2.6', command: 'status', ok: true, data: { code: 'ENGINE_UNAVAILABLE' } }))?.label)
      .toBe('已获取界面信息');
  });
});

describe('read-only control lookup summaries', () => {
  const lookup = (data?: unknown, command = 'find') =>
    parseComputerResult(JSON.stringify({ version: '2.6', command, ok: true, data }));

  it('reports no matching controls only for an explicit empty matches array', () => {
    expect(lookup({ matches: [] })).toMatchObject({
      label: '未找到匹配的控件', error: false, target: '', retry: '',
    });
  });

  it('does not report a completed lookup when the successful reply lacks a result list', () => {
    for (const data of [undefined, null, 'invalid', [], {}, { matches: null }, { matches: { length: 0 } }]) {
      expect(lookup(data)).toMatchObject({
        label: '未收到控件查询结果', error: false, target: '', retry: '',
      });
    }
  });

  it('keeps the prior nonempty lookup display without inspecting or counting its rows', () => {
    const result = lookup({ matches: [{ ref_id: 'fixture-1' }], target: { title: 'Existing fixture target' } });
    expect(result).toEqual({
      label: '已获取界面信息', error: false, target: 'Existing fixture target', retry: '', path: undefined,
    });
  });

  it('preserves delivery failure labels and does not turn a failed reply into a successful summary', () => {
    for (const [delivery, retry, label] of [
      ['unknown', 'unsafe', '操作结果不确定'], ['not_delivered', 'safe', '未发送操作'],
    ]) {
      const result = parseComputerResult(JSON.stringify({
        version: '2.6', command: 'find', ok: false,
        error: { code: 'FIXTURE_REJECTION', disposition: { delivery, retry } },
      }));
      expect(result).toMatchObject({ label, error: true, retry, target: '' });
    }
    expect(parseComputerResult(JSON.stringify({ version: '2.6', command: 'find', ok: false }))).toBeNull();
  });

  it('leaves similarly named, unrelated and unsupported replies unchanged', () => {
    for (const command of ['find-extra', 'get', 'status', 'snapshot']) {
      expect(lookup({ matches: [] }, command)?.label).toBe('已获取界面信息');
    }
    expect(lookup([], 'list-windows')).toMatchObject({ label: '未发现窗口', windowCount: 0 });
    expect(parseComputerResult(JSON.stringify({ version: '3.0', command: 'find', ok: true, data: { matches: [] } }))).toBeNull();
  });
});

describe('stale window reference summary', () => {
  const reply = (command: string, delivery = 'not_delivered', retry = 'safe') =>
    parseComputerResult(JSON.stringify({
      version: '2.6', ok: false, command,
      error: {
        code: 'STALE_WINDOW',
        disposition: { delivery, retry },
        target: { title: 'OLDER_SYNTHETIC_TITLE' },
        message: 'UPSTREAM_SYNTHETIC_TEXT',
      },
    }));

  it('explains the read-only reference rejection without presenting an earlier target', () => {
    for (const command of ['list-windows', 'snapshot', 'find', 'wait']) {
      expect(reply(command)).toEqual({
        label: '窗口引用已失效', target: '', retry: 'safe', error: true,
      });
    }
  });

  it('preserves the original summary for unrelated commands and noncanonical delivery', () => {
    expect(reply('unrelated-status')?.label).toBe('未发送操作');
    expect(reply('list-windows', 'unknown', 'unsafe')?.label).toBe('操作结果不确定');
    expect(reply('list-windows', 'not_delivered', 'unsafe')?.label).toBe('未发送操作');
  });
});

describe('read-only reference rejection copy', () => {
  const reply = (command: string, code: string, delivery = 'not_delivered', retry = 'safe') =>
    parseComputerResult(JSON.stringify({version:'2.6',ok:false,command,error:{
      code, disposition:{delivery,retry}, target:{title:'MOCK_PREVIOUS_TITLE'},
      path:'mock-old.png', message:'MOCK_UPSTREAM_ERROR',
    }}));
  it.each([
    ['get','STALE_REF','控件引用已失效'],
    ['is','STALE_REF','控件引用已失效'],
    ['snapshot','UNKNOWN_WINDOW','窗口不在当前列表中'],
    ['find','UNKNOWN_WINDOW','窗口不在当前列表中'],
    ['wait','UNKNOWN_WINDOW','窗口不在当前列表中'],
  ])('describes %s %s without exposing previous details', (command,code,label) => {
    expect(reply(command,code)).toEqual({label,target:'',retry:'safe',error:true});
  });
  it('does not reinterpret unrelated commands or noncanonical delivery', () => {
    expect(reply('snapshot','STALE_REF')?.label).toBe('未发送操作');
    expect(reply('get','UNKNOWN_WINDOW')?.label).toBe('未发送操作');
    expect(reply('get','STALE_REF','unknown','unsafe')?.label).toBe('操作结果不确定');
    expect(reply('get','STALE_REF','not_delivered','unsafe')?.label).toBe('未发送操作');
  });
});