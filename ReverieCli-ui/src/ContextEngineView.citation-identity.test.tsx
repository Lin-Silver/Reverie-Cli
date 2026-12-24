// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {useState} from 'react';
import {ContextEngineView,DEFAULT_CONTEXT_DRAFT,type ContextResourceDraft} from './ContextEngineView';
import {I18nProvider} from './i18n';
import type {WorkspaceState} from './types';

afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const root='fixture/citation-identity';
const message='Citation metadata incomplete: index revision or file SHA-256 unavailable.';
const oldHash='a'.repeat(64),newHash='B'.repeat(64),badHash='invalid-short-digest';
const workspace={backend:'rust',available:true,ready:true,indexing:false,revision:12,files:3,symbols:5,
  progress:100,label:'Ready',automatic_retrieval:true};
type Citation={file_path:string;start_line?:unknown;end_line?:unknown;content:string;content_hash?:unknown;revision?:unknown;symbol?:unknown;sources?:unknown};
function cite(file:string,content:string,fields:Pick<Citation,'content_hash'|'revision'|'start_line'|'end_line'|'symbol'|'sources'>={}):Citation{
  return {file_path:file,start_line:4,end_line:9,content,sources:['lexical'],...fields};
}
async function setup(backend='rust'){
  let results:Citation[]=[];
  const request=vi.fn(async(action:string,payload:{projectRoot?:string})=>{
    if(payload.projectRoot!==root)throw Error('Unexpected synthetic project');
    if(action==='getContextStatus')return {type:'context.status',context_engine:{...workspace,backend}};
    if(action==='getSemanticResources')return {type:'context.resources',semantic:{status:'resource_not_installed',available:false,
      revision:0,active:null,models:{},records:[],operations:[],inventory_errors:[],error:''}};
    if(action==='listSettings')return {type:'settings',settings:{items:[{key:'auto_index',value:false}]}};
    if(action==='getLspStatus')return {type:'lsp.status',project_root:root,runtime:{project_root:root},servers:[]};
    if(action==='queryContext')return {type:'context.results',context_engine:{...workspace,backend},
      retrieval:{strategy:'basic',semantic_unavailable:'disabled_for_query'},results};
    throw Error('Unexpected synthetic action '+action);
  });
  vi.stubGlobal('reverie',{platform:'win32',request,onEvent:()=>()=>{}});
  function Harness(){
    const [draft,setDraft]=useState<ContextResourceDraft>({...DEFAULT_CONTEXT_DRAFT,query:'fixed search',strategy:'basic'});
    const [engine,setEngine]=useState<WorkspaceState['context_engine']>();
    return <I18nProvider language="en-US"><ContextEngineView projectRoot={root} engine={engine} draft={draft} updateDraft={setDraft}
      updateEngine={(next,resolve)=>setEngine(current=>resolve?resolve(current):next)}/></I18nProvider>;
  }
  render(<Harness/>);
  await screen.findByText('Indexed');
  const search=within(screen.getByRole('heading',{name:'Search workspace evidence'}).closest('section')!);
  const query=async(next:Citation[])=>{results=next;await act(async()=>fireEvent.click(search.getByRole('button',{name:'Retrieve'})));};
  const card=(file:string)=>within(search.getByText(file+':4–9',{exact:true}).closest('details')!);
  return {search,query,card,queries:()=>request.mock.calls.filter(([action])=>action==='queryContext').length};
}

it('labels a same-query retry with incomplete Rust citation metadata without borrowing prior identity',async()=>{
  const f=await setup();
  await f.query([cite('route.md','First excerpt',{content_hash:oldHash,revision:12})]);
  expect(f.card('route.md').getByText(oldHash)).toBeTruthy();
  expect(f.search.queryByText(message)).toBeNull();
  await f.query([cite('route.md','Retried excerpt',{content_hash:badHash})]);
  expect(f.card('route.md').getByText('Retried excerpt')).toBeTruthy();
  expect(f.card('route.md').getByText(message)).toBeTruthy();
  expect(f.search.queryByText(badHash)).toBeNull();
  expect(f.search.queryByText(oldHash)).toBeNull();
  expect(f.search.queryByText(/Index revision #12/)).toBeNull();
  expect(f.queries()).toBe(2);
  await f.query([cite('route.md','Fresh valid excerpt',{content_hash:newHash,revision:12})]);
  expect(f.card('route.md').getByText('Fresh valid excerpt')).toBeTruthy();
  expect(f.card('route.md').getByText(newHash)).toBeTruthy();
  expect(f.card('route.md').getByText(/Index revision #12/)).toBeTruthy();
  expect(f.search.queryByText(message)).toBeNull();
  expect(f.queries()).toBe(3);
});

it('keeps valid fields while marking only the individual incomplete Rust citations',async()=>{
  const f=await setup();
  await f.query([cite('missing-sha.md','Missing digest',{revision:12}),
    cite('bad-revision.md','String revision',{content_hash:oldHash,revision:'12'}),
    cite('good.md','Both fields',{content_hash:newHash,revision:12})]);
  expect(f.card('missing-sha.md').getByText(message)).toBeTruthy();
  expect(f.card('missing-sha.md').getByText(/Index revision #12/)).toBeTruthy();
  expect(f.card('bad-revision.md').getByText(message)).toBeTruthy();
  expect(f.card('bad-revision.md').getByText(oldHash)).toBeTruthy();
  expect(f.card('bad-revision.md').queryByText(/Index revision #12/)).toBeNull();
  expect(f.card('good.md').queryByText(message)).toBeNull();
  expect(f.card('good.md').getByText(newHash)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('does not impose the Rust citation identity label on a legacy result',async()=>{
  const f=await setup('legacy');
  await f.query([cite('legacy.md','Legacy output',{content_hash:badHash})]);
  expect(f.card('legacy.md').getByText('Legacy output')).toBeTruthy();
  expect(f.card('legacy.md').getByText(badHash)).toBeTruthy();
  expect(f.search.queryByText(message)).toBeNull();
  expect(f.queries()).toBe(1);
});

const unknownRange='Source line range unavailable.';

it.each([
  ['zero',0,9],
  ['reversed',9,4],
  ['numeric-string','4',9],
  ['fractional',4.5,9],
  ['missing-end',4,undefined],
  ['out-of-native-range',4294967296,4294967296],
])('does not present an invalid citation line interval as a source coordinate: %s',async(_case,start_line,end_line)=>{
  const f=await setup();
  await f.query([cite('route.md','First excerpt',{content_hash:oldHash,revision:12})]);
  expect(f.card('route.md').getByText(oldHash)).toBeTruthy();
  await f.query([cite('route.md','Retried excerpt',{start_line,end_line,content_hash:newHash,revision:12})]);
  const summary=f.search.getByText(/^route\.md/).closest('summary')!;
  const cited=within(summary.closest('details')!);
  expect(within(summary).getByText(unknownRange)).toBeTruthy();
  expect(within(summary).getByText('route.md',{exact:true})).toBeTruthy();
  expect(within(summary).queryByText(/^route\.md:/)).toBeNull();
  expect(cited.getByText('Retried excerpt')).toBeTruthy();
  expect(cited.getByText(newHash)).toBeTruthy();
  expect(cited.queryByText(oldHash)).toBeNull();
  expect(cited.getByText(/Index revision #12/)).toBeTruthy();
  expect(f.queries()).toBe(2);
});

it('retains an inclusive single-line interval for a file with a Unicode path and original text',async()=>{
  const f=await setup();
  await f.query([cite('资料/潮汐🌙.md','核对原文 🌊',{start_line:12,end_line:12,content_hash:oldHash,revision:12})]);
  const summary=f.search.getByText('资料/潮汐🌙.md:12–12',{exact:true}).closest('summary')!;
  expect(within(summary.closest('details')!).getByText('核对原文 🌊')).toBeTruthy();
  expect(f.search.queryByText(unknownRange)).toBeNull();
  expect(f.queries()).toBe(1);
});

it('shows the actual indexed configuration symbol with each otherwise identical source excerpt',async()=>{
  const f=await setup();
  await f.query([
    cite('settings.yml','    timeout: 30',{start_line:12,end_line:12,content_hash:oldHash,revision:12,
      symbol:'settings.render.timeout'}),
    cite('settings.yml','    timeout: 30',{start_line:31,end_line:31,content_hash:oldHash,revision:12,
      symbol:'settings.audio.timeout'}),
  ]);
  const config=(line:number)=>within(f.search.getByText('settings.yml:'+line+'–'+line,{exact:true}).closest('details')!);
  expect(config(12).getByText('Indexed symbol or section: settings.render.timeout')).toBeTruthy();
  expect(config(31).getByText('Indexed symbol or section: settings.audio.timeout')).toBeTruthy();
  expect(config(12).getByText('timeout: 30')).toBeTruthy();
  expect(config(31).getByText(oldHash)).toBeTruthy();
  expect(f.queries()).toBe(1);
});

it('replaces a returned document section on manual requery, and does not invent missing labels',async()=>{
  const f=await setup();
  await f.query([cite('manual.md','Keep the original receipt.',{content_hash:newHash,revision:12,symbol:'manual.重新验证 🌙'})]);
  expect(f.card('manual.md').getByText('Indexed symbol or section: manual.重新验证 🌙')).toBeTruthy();
  await f.query([
    cite('manual.md','A lexical excerpt without its title.',{content_hash:newHash,revision:12,symbol:null}),
    cite('settings.toml','configured = true',{content_hash:oldHash,revision:12,symbol:'  '}),
    cite('legacy.txt','No typed symbol',{content_hash:oldHash,revision:12,symbol:{unexpected:'synthetic-marker'}}),
    cite('notes.txt','No symbol field',{content_hash:oldHash,revision:12}),
  ]);
  expect(f.card('manual.md').getByText('A lexical excerpt without its title.')).toBeTruthy();
  expect(f.card('settings.toml').getByText('configured = true')).toBeTruthy();
  expect(f.search.queryByText(/Indexed symbol or section:|synthetic-marker/)).toBeNull();
  expect(f.queries()).toBe(2);
});

const unknownSources='Citation source labels unavailable or incomplete.';

it.each([['omitted',undefined],['null',null],['string','lexical'],['empty',[]]])('keeps citation evidence visible without inventing source tags for %s provenance',async(_case,sources)=>{
  const f=await setup();
  await f.query([cite('fixture.md','Original excerpt',{content_hash:oldHash,revision:12,sources:['lexical','semantic']})]);
  expect(f.card('fixture.md').getByText(/lexical.*semantic/)).toBeTruthy();
  await f.query([cite('fixture.md','Retried original excerpt',{content_hash:newHash,revision:12,sources})]);
  const card=f.card('fixture.md');
  expect(card.getByText('Retried original excerpt')).toBeTruthy();
  expect(card.getByText(unknownSources)).toBeTruthy();
  expect(card.getByText('Index revision #12')).toBeTruthy();
  expect(card.getByText(newHash)).toBeTruthy();
  expect(card.queryByText(/lexical|semantic|l · e · x/)).toBeNull();
  expect(f.queries()).toBe(2);
});

it('keeps only actual string source labels and marks a mixed malformed source list',async()=>{
  const f=await setup();
  await f.query([cite('fixture.md','Original excerpt',{content_hash:oldHash,revision:12,sources:['lexical',null,{},'  ','semantic']}),
    cite('valid.md','Other excerpt',{content_hash:newHash,revision:12,sources:['lexical','semantic']})]);
  expect(f.card('fixture.md').getByText(unknownSources)).toBeTruthy();
  expect(f.card('fixture.md').getByText('lexical · semantic · Index revision #12')).toBeTruthy();
  expect(f.card('valid.md').getByText('lexical · semantic · Index revision #12')).toBeTruthy();
  expect(f.card('valid.md').queryByText(unknownSources)).toBeNull();
  expect(f.queries()).toBe(1);
});