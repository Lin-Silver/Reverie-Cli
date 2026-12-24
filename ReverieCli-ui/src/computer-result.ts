export type ComputerResult = { label: string; target: string; retry: string; path?: string; error: boolean; windowCount?: number };

export function parseComputerResult(text: string): ComputerResult | null {
  try {
    const value = JSON.parse(text.replace(/^Error:\s*/, '').split('\nMedia:')[0]);
    if (value.version !== '2.6' || typeof value.ok !== 'boolean') return null;
    const data = value.ok ? value.data : value.error;
    if (value.ok && value.command === 'list-windows') {
      const validRows = Array.isArray(data) && data.every(row => row && typeof row.id === 'string'
        && row.id.trim() !== '' && Number.isSafeInteger(row.pid) && row.pid > 0);
      if (!validRows) return { label: '未收到窗口列表', target: '', retry: '', error: false };
    }
    let findLabel: string | undefined;
    if (value.ok && value.command === 'find') {
      const matches = data?.matches;
      findLabel = !Array.isArray(matches) ? '未收到控件查询结果'
        : matches.length === 0 ? '未找到匹配的控件' : undefined;
    }
    if (!data || typeof data !== 'object') {
      return findLabel ? { label: findLabel, target: '', retry: '', error: false } : null;
    }
    if (!value.ok && data.code === 'STALE_WINDOW'
        && ['list-windows', 'snapshot', 'find', 'wait'].includes(value.command)
        && data.disposition?.delivery === 'not_delivered' && data.disposition.retry === 'safe') {
      return { label: '窗口引用已失效', target: '', retry: 'safe', error: true };
    }
    if (!value.ok && data.disposition?.delivery === 'not_delivered' && data.disposition.retry === 'safe') {
      if (data.code === 'STALE_REF' && ['get', 'is'].includes(value.command)) {
        return { label: '控件引用已失效', target: '', retry: 'safe', error: true };
      }
      if (data.code === 'UNKNOWN_WINDOW' && ['snapshot', 'find', 'wait'].includes(value.command)) {
        return { label: '窗口不在当前列表中', target: '', retry: 'safe', error: true };
      }
    }
    if (!value.ok && data.code === 'ENGINE_UNAVAILABLE'
        && ['status', 'list-windows', 'computer_status', 'computer_list_windows'].includes(value.command)) {
      const retry = data.disposition?.retry;
      return { label: '桌面引擎暂不可用', target: '', retry: retry === 'safe' || retry === 'unsafe' ? retry : '', error: true };
    }
    const windowCount = value.ok && value.command === 'list-windows' ? data.length : undefined;
    const disposition = data.disposition || data.after_action?.disposition;
    const labels: Record<string, string> = {
      delivered_verified: '已验证操作效果', delivered_unverified: '已发送，尚未验证',
      delivery_uncertain: '操作结果不确定', unknown: '操作结果不确定', not_delivered: '未发送操作',
    };
    const observation = /^(status|permissions|list-|snapshot|find|get$|is$|screenshot|wait|clipboard-get)/.test(value.command || '');
    const label = windowCount === 0 ? '未发现窗口' : windowCount !== undefined ? '已找到 {count} 个窗口'
      : labels[disposition?.delivery] || findLabel || (value.ok ? (observation ? '已获取界面信息' : '操作已返回，需验证效果') : '执行失败');
    const target = data.window?.title || data.target?.title || data.surfaces?.[0]?.title || data.target?.ref || data.target?.window_id || data.target?.kind || data.app || '';
    return { label, target: String(target), retry: String(disposition?.retry || ''),
      path: typeof data.path === 'string' && /\.png$/i.test(data.path) ? data.path : undefined, error: !value.ok,
      ...(windowCount === undefined ? {} : { windowCount }) };
  } catch { return null; }
}
