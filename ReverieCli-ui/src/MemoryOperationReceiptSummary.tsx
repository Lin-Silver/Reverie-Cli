import {useI18n} from './i18n';

function record(value:unknown):Record<string,unknown>|null {
  return value!==null&&typeof value==='object'&&!Array.isArray(value)?value as Record<string,unknown>:null;
}
function field(row:Record<string,unknown>|null,key:string):unknown {
  return row&&Object.hasOwn(row,key)?row[key]:undefined;
}
function count(value:unknown, minimum:number):value is number {
  return typeof value==='number'&&Number.isSafeInteger(value)&&value>=minimum;
}

/** Describes only fields of an already-returned receipt. It is not a new
 * verification, persistence check, or a decision about an operation. */
export function MemoryOperationReceiptSummary({receipt}:{receipt:unknown}) {
  const {language}=useI18n(),english=language==='en-US';
  const row=record(receipt);
  if(!row)return null;
  const correction=Object.hasOwn(row,'changed'),deletion=Object.hasOwn(row,'deleted');
  // Import and other receipt displays retain their existing raw-only format.
  if(!correction&&!deletion)return null;
  const revision=field(row,'native_revision'),changed=field(row,'changed'),deleted=field(row,'deleted'),hard=field(row,'hard');
  const ambiguous=(correction&&deletion)||Object.hasOwn(row,'receipt');
  const returnedItem=field(row,'item'),item=record(returnedItem);
  const itemId=field(item,'id'),itemVersion=field(item,'version');
  return <section aria-label={english?'Returned memory operation details':'记忆操作返回详情'}>
    <p>{english?'This is the kernel’s returned receipt only; the result has not been verified by an independent read.':'这仅是内核返回的回执，尚未通过独立读取核实结果。'}</p>
    <p>{count(revision,0)?(english?'Returned native revision: ':'内核返回原生版本：')+revision
      :english?'Returned native revision is unconfirmed.':'内核返回原生版本未确认。'}</p>
    {ambiguous?<p>{english?'The receipt type is inconsistent; refer to the raw receipt only.':'回执类型不一致；请仅参考原始回执。'}</p>
    :correction?<>{changed===true&&item?<>
      <p>{english?'The kernel reports a replacement memory was returned.':'内核报告已返回替换记忆。'}</p>
      <p>{typeof itemId==='string'&&itemId.trim()?(english?'Returned replacement memory ID: ':'返回的替换记忆 ID：')+itemId
        :english?'Replacement memory ID is unconfirmed.':'替换记忆 ID 未确认。'}</p>
      <p>{count(itemVersion,1)?(english?'Returned replacement memory version: ':'返回的替换记忆版本：')+itemVersion
        :english?'Replacement memory version is unconfirmed.':'替换记忆版本未确认。'}</p>
    </>:changed===false&&returnedItem===null?<p>{english?'The kernel reports no replacement memory was returned.':'内核报告未返回替换记忆。'}</p>
    :(changed===true&&returnedItem===null||changed===false&&returnedItem!==undefined)?<p>{english?'The correction receipt fields disagree; refer to the raw receipt only.':'纠正回执字段不一致；请仅参考原始回执。'}</p>
    :<p>{english?'The returned correction result is unconfirmed.':'内核返回的纠正结果未确认。'}</p>}</>
    :<>
      <p>{deleted===true?(english?'The kernel reports deleted=true.':'内核报告 deleted=true。')
        :deleted===false?(english?'The kernel reports deleted=false.':'内核报告 deleted=false。')
        :english?'The returned deletion result is unconfirmed.':'内核返回的删除结果未确认。'}</p>
      <p>{hard===true?(english?'Returned deletion mode: hard deletion.':'内核返回的删除模式：硬删除。')
        :hard===false?(english?'Returned deletion mode: soft deletion.':'内核返回的删除模式：软删除。')
        :english?'Returned deletion mode is unconfirmed.':'内核返回的删除模式未确认。'}</p>
      {hard===true&&<p>{english?'Hard deletion does not establish secure erasure.':'硬删除不代表安全擦除。'}</p>}
    </>}
  </section>;
}