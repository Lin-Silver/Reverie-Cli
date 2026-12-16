import {useCallback,useEffect,useRef,useState} from 'react';
import {createPortal} from 'react-dom';
import {RefreshCw} from 'lucide-react';
import type {LspServerReview,LspStatus} from './core-protocol';
import {useDialogFocus} from './dialog-focus';
import {useI18n} from './i18n';

const authorizationLabels:Record<string,string>={missing_executable:'未找到可执行文件',approval_invalidated:'身份已变更，授权失效',untrusted:'未信任',disabled:'已信任，未启用',approved:'已授权'};
const runtimeLabels:Record<string,string>={configured:'等待首次查询',starting:'正在启动',ready:'已就绪',failed:'启动或连接失败',closed:'已关闭',retiring:'正在停止',disabled:'已停用',untrusted:'未信任',missing_executable:'未找到可执行文件',needs_configuration:'需要配置语言映射'};
function LspIdentity({server}:{server:LspServerReview}) {
  const {t}=useI18n();
  return <dl className="lsp-identity">
    <div><dt>{t('命令')}</dt><dd><code>{server.command}</code></dd></div>
    <div><dt>{t('参数')}</dt><dd><code>{JSON.stringify(server.args)}</code></dd></div>
    <div><dt>{t('工作目录')}</dt><dd><code>{server.cwd||server.project_root}</code></dd></div>
    <div><dt>{t('环境变量名')}</dt><dd>{server.env_keys.join(', ')||'—'}</dd></div>
    <div><dt>{t('可执行文件')}</dt><dd><code>{server.executable||'—'}</code><code>{server.executable_sha256||'—'}</code></dd></div>
    <div><dt>{t('配置摘要')}</dt><dd><code>{server.configuration_sha256}</code></dd></div>
    {server.argument_files.map(file=><div key={file.path}><dt>{t('参数文件')}</dt><dd><code>{file.path}</code><code>{file.sha256}</code></dd></div>)}
    <div><dt>{t('固定身份')}</dt><dd><code>{server.identity_sha256}</code></dd></div>
  </dl>;
}
function TrustReview({server,cancel,confirm}:{server:LspServerReview;cancel:()=>void;confirm:()=>void}) {
  const {t}=useI18n(),ref=useRef<HTMLFormElement>(null),[acknowledged,setAcknowledged]=useState(false);
  useDialogFocus(ref,cancel);
  return createPortal(<div className="modal-backdrop"><form ref={ref} className="modal lsp-review" role="alertdialog" aria-modal="true" aria-labelledby="lsp-review-title" onSubmit={event=>{event.preventDefault();if(acknowledged)confirm();}}>
    <h2 id="lsp-review-title">{t('信任语言服务')} · {server.server_id}</h2><p>{t('信任仅绑定当前项目、配置与可执行身份；启用需要单独操作。')}</p>
    <LspIdentity server={server}/><label><input type="checkbox" checked={acknowledged} onChange={event=>setAcknowledged(event.target.checked)}/>{t('我已审阅命令与固定身份')}</label>
    <div className="context-actions"><button type="button" className="secondary-button" onClick={cancel}>{t('取消')}</button><button type="submit" className="primary-button" disabled={!acknowledged}>{t('确认信任')}</button></div>
  </form></div>,document.body);
}
export function LspManager({projectRoot}:{projectRoot:string}) {
  const {t}=useI18n(),[status,setStatus]=useState<LspStatus|null>(null),[error,setError]=useState(''),[loading,setLoading]=useState(true),[pending,setPending]=useState(false),[review,setReview]=useState<LspServerReview|null>(null);
  const generation=useRef(0),owner=useRef(projectRoot),busy=useRef(false);owner.current=projectRoot;
  const refresh=useCallback(async()=>{
    const sequence=++generation.current;setLoading(true);
    try {const result=await window.reverie.request('getLspStatus',{projectRoot});if(owner.current===projectRoot&&generation.current===sequence)setStatus(result);}
    catch(failure){if(owner.current===projectRoot&&generation.current===sequence)setError(failure instanceof Error?failure.message:String(failure));}
    finally{if(owner.current===projectRoot&&generation.current===sequence)setLoading(false);}
  },[projectRoot]);
  useEffect(()=>{owner.current=projectRoot;setStatus(null);setError('');setReview(null);setPending(false);void refresh();return()=>{owner.current='';generation.current++;};},[projectRoot,refresh]);
  useEffect(()=>window.reverie.onEvent(message=>{const event=message.event;if(event&&typeof event==='object'&&'type' in event&&String(event.type).startsWith('lsp.')&&'project_root' in event&&event.project_root===status?.project_root)void refresh();}),[refresh,status?.project_root]);
  const change=async(server:LspServerReview,field:'trusted'|'enabled',value:boolean)=>{
    if(busy.current)return;
    const root=projectRoot;busy.current=true;setPending(true);setError('');setReview(null);generation.current++;
    try {
      const identity={projectRoot:root,serverId:server.server_id,identitySha256:server.identity_sha256,authorizationRevision:server.authorization_revision};
      const result=field==='trusted'?await window.reverie.request('setLspTrust',{...identity,trusted:value}):await window.reverie.request('setLspEnabled',{...identity,enabled:value});
      if(owner.current===root)setStatus(result);
    } catch(failure) {if(owner.current===root){setError(failure instanceof Error?failure.message:String(failure));await refresh();}}
    finally{busy.current=false;if(owner.current===root)setPending(false);}
  };
  const runtime=status?.runtime.servers||[];
  return <section className="context-section lsp-manager" aria-label={t('语言服务')}>
    <div className="lsp-heading"><h2>{t('语言服务')}</h2><button type="button" className="secondary-button" disabled={loading||pending} onClick={()=>{setError('');void refresh();}}><RefreshCw size={14}/>{t('刷新语言服务')}</button></div>
    <p>{t('本地语言服务需要明确审阅、信任和启用；不会自动安装程序。')}</p>
    {loading&&<p role="status">{t('正在加载…')}</p>}{pending&&<p role="status">{t('正在更新语言服务…')}</p>}{error&&<p role="alert" className="context-notice error">{error}</p>}
    {!loading&&status?.servers.length===0&&<p>{t('未配置本地语言服务。')}</p>}
    <div className="lsp-servers">{status?.servers.map(server=>{
      const current=runtime.find(item=>item.id===server.server_id);
      return <article key={server.server_id} aria-label={server.server_id}><div className="lsp-heading"><h3>{server.server_id}</h3><span>{t(authorizationLabels[server.status]||server.status)}</span></div>
        <p>{t('运行状态')} · {t(runtimeLabels[current?.status||'']||current?.status||'—')}</p>{current?.error&&<p role="alert" className="context-notice error">{current.error}</p>}
        <details><summary>{t('命令与身份详情')}</summary><LspIdentity server={server}/></details>
        <div className="context-actions">{!server.trusted?<button type="button" className="secondary-button" disabled={pending||loading||server.status==='missing_executable'} onClick={()=>setReview(server)}>{t('审阅并信任')}</button>:<>
          <button type="button" className="secondary-button" disabled={pending||loading} onClick={()=>void change(server,'enabled',!server.enabled)}>{t(server.enabled?'停用':'在项目中启用')}</button>
          <button type="button" className="secondary-button" disabled={pending||loading} onClick={()=>void change(server,'trusted',false)}>{t('撤销信任')}</button></>}</div>
      </article>;
    })}{runtime.filter(item=>item.origin==='plugin').map(item=><article key={item.id} aria-label={item.name}><h3>{item.name}</h3><p>{t('由插件的固定版本信任与启用状态管理。')}</p><p>{t('运行状态')} · {t(runtimeLabels[item.status]||item.status)}</p>{item.error&&<p role="alert" className="context-notice error">{item.error}</p>}</article>)}</div>
    {review&&<TrustReview key={review.identity_sha256} server={review} cancel={()=>setReview(null)} confirm={()=>void change(review,'trusted',true)}/>}
  </section>;
}
