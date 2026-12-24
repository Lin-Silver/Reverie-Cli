
type Row = Record<string, unknown>;
export type CorrectionView =
  | {status:'none'}
  | {status:'unavailable'}
  | {status:'verified';before:{version:number;content:string;tags:string[]|null};after:{version:number;content:string;tags:string[]|null};
     effectiveAt:string;evidence:{type:'memory_corrected';timestamp:string}};

const unavailable = ():CorrectionView => ({status:'unavailable'});
const object = (x:unknown):Row|null => x !== null && typeof x === 'object' && !Array.isArray(x) ? x as Row : null;
const text = (x:unknown):x is string => typeof x === 'string' && x.length > 0;
const version = (x:unknown):x is number => typeof x === 'number' && Number.isSafeInteger(x) && x > 0;
const list = (x:unknown):x is string[] => Array.isArray(x) && x.every(text) && new Set(x).size === x.length;

// Stored tags preserve their representation (including order and repeated tags).
// A missing or malformed field is unknown rather than an empty tag list.
function storedTags(value:unknown):string[]|null {
  if(!Array.isArray(value))return null;
  const tags=[...value];
  return tags.every((tag):tag is string=>typeof tag==='string')?tags:null;
}
function instant(x:unknown):bigint|null {
  if (!text(x) || x.length > 40) return null;
  const m=/^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)(?:\.(\d{1,9}))?(Z|[+-]\d\d:\d\d)$/.exec(x);
  if (!m) return null;
  const [,year,mo,day,hr,min,sec,fraction='',zone]=m;
  const base=Date.parse(year+'-'+mo+'-'+day+'T'+hr+':'+min+':'+sec+'Z');
  if (!Number.isFinite(base) || new Date(base).toISOString().slice(0,19)!==x.slice(0,19)) return null;
  const hours=zone==='Z'?0:Number(zone.slice(1,3)), minutes=zone==='Z'?0:Number(zone.slice(4,6));
  if(hours>23 || minutes>59 || zone==='-00:00') return null;
  const offset=(hours*60+minutes)*(zone[0]==='-'?-1:1);
  return BigInt(base-offset*60000)*1000000n+BigInt(fraction.padEnd(9,'0'));
}

/** Derive only a display projection from the already-authorized native
 * management reply. The caller supplies the bound host-returned canonical
 * project root and must drop stale replies on project/selection changes. */
export function selectedCorrection(reply:unknown,projectRoot:string,selectedId:string):CorrectionView {
  const envelope=object(reply);
  const memory=object(envelope?.memory), snapshot=object(memory?.snapshot);
  if (envelope?.type!=='memory.management'||!text(projectRoot)||!text(selectedId)||memory?.project_root!==projectRoot
    ||memory.native_available!==true||snapshot?.native_payloads_returned_as_stored!==true
    ||snapshot.native_model_projection_applied!==false||!version(snapshot.native_revision)
    ||!Array.isArray(snapshot.native_items)) return unavailable();

  const find=(id:string)=>snapshot.native_items instanceof Array
    ? snapshot.native_items.filter((value:unknown)=>object(value)?.id===id).map(object) : [];
  const selection=find(selectedId);
  const after=selection[0];
  if(selection.length!==1||!after||after.scope!=='project'||after.status!=='active'||!version(after.version)
    ||!list(after.supersedes)||!text(after.type)||!text(after.provenance)||!after.provenance.trim()
    ||after.superseded_by!==''||after.valid_to!=='')return unavailable();
  const owner=object(after.metadata)?.workspace_id;
  if(!text(owner))return unavailable();
  if(after.supersedes.length===0)
    return after.provenance!=='explicit_correction' && after.version===1 ? {status:'none'} : unavailable();
  const successorLinks=after.supersedes;
  const predecessor=successorLinks.at(-1);
  if(!predecessor||successorLinks.includes(selectedId))return unavailable();
  const candidates=find(predecessor), before=candidates[0];
  if(candidates.length!==1||!before||before.scope!=='project'||object(before.metadata)?.workspace_id!==owner
    ||before.superseded_by!==selectedId||before.status!=='superseded'||before.type!==after.type
    ||!version(before.version)||before.version+1!==after.version||after.provenance!=='explicit_correction'
    ||!text(before.content)||!text(after.content)||before.content.length>16000||after.content.length>16000
    ||!list(before.source_event_ids)||!list(after.source_event_ids)||!Array.isArray(after.evidence))return unavailable();

  // A native correction copies the predecessor's ordered IDs, then appends its ID.
  // The inherited IDs must agree, but their records need not be present in this reply.
  if(!list(before.supersedes)||before.supersedes.length!==successorLinks.length-1
    ||before.supersedes.some((id,index)=>id!==successorLinks[index]))return unavailable();

  const prior=instant(before.valid_from), close=instant(before.valid_to), effective=instant(after.valid_from);
  if(prior===null||effective===null||close!==effective||prior>=effective||!text(after.valid_from))return unavailable();
  const events=object(snapshot.linked_events);
  if(!events || after.source_event_ids.length>128 || before.source_event_ids.length>128 || after.evidence.length>128) return unavailable();
  const source=new Set(after.source_event_ids), old=new Set(before.source_event_ids);
  if([...old].some(k=>!source.has(k)))return unavailable();
  const proofs=after.evidence.map(object).filter(proof=>proof?.event_type==='memory_corrected'
    &&text(proof.event_id)&&source.has(proof.event_id)&&!old.has(proof.event_id));
  if(proofs.length!==1)return unavailable();
  const proof=proofs[0], id=proof?.event_id;
  if(!proof||!text(id)||!Object.hasOwn(events,id))return unavailable();
  const event=object(events[id]), eventInstant=instant(event?.timestamp);
  if(event?.id!==id||event.workspace_id!==owner||event.event_type!=='memory_corrected'
    ||object(event.payload)?.memory_id!==predecessor||eventInstant===null
    ||instant(proof.timestamp)!==eventInstant||eventInstant>effective||!text(event.timestamp))return unavailable();
  return {status:'verified',before:{version:before.version,content:before.content,tags:storedTags(before.tags)},
    after:{version:after.version,content:after.content,tags:storedTags(after.tags)},effectiveAt:after.valid_from,
    evidence:{type:'memory_corrected',timestamp:event.timestamp}};
}
