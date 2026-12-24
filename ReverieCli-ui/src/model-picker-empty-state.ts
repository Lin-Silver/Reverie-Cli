import type {ModelSource} from './types';

type PickerReceipt=Pick<ModelSource,'id'|'models'|'catalog_status'|'catalog_live'|'catalog_stale'>;

/** Called only when the filtered list has no rows. Never probes a provider. */
export function modelPickerEmptyLabel(source:PickerReceipt|undefined,refreshing:boolean):string {
  if(source?.id!=='opencode')return '没有匹配的模型';
  if(!Array.isArray(source.models))return '结果未确认';
  if(source.models.length)return '没有匹配的模型';
  if(refreshing)return '正在加载…';
  // opencode::source always emits these three fields together. Other source
  // families have different cache states and must not use this interpretation.
  const {catalog_status:status,catalog_live:live,catalog_stale:stale}=source;
  if(status==='unavailable'&&live===false&&stale===false)return 'provider.opencodeUnavailable';
  if(status==='live'&&live===true&&stale===false)return '目录为空';
  if(status==='stale'&&live===false&&stale===true)return 'provider.opencodeStale';
  return '结果未确认';
}
