export function observeTerminal(display){
  let received=0,rendered=0;
  const lines=()=>Array.from({length:display.buffer.active.length},(_,index)=>display.buffer.active.getLine(index).translateToString(true));
  return {
    write(bytes){const end=received+=bytes.length;display.write(bytes,()=>{rendered=end;});},
    settled:()=>rendered===received,
    screen:()=>lines().join('\n'),
    viewport(){const buffer=display.buffer.active;return Array.from({length:display.rows},(_,index)=>buffer.getLine(buffer.viewportY+index)?.translateToString(true)||'').join('\n');},
    checkpoint:()=>({offset:received,lines:lines()}),
    freshText(before){
      if(rendered<=before.offset||rendered!==received)return '';
      const current=lines();let start=0,end=current.length,oldEnd=before.lines.length;
      while(start<end&&start<oldEnd&&current[start]===before.lines[start])start++;
      while(end>start&&oldEnd>start&&current[end-1]===before.lines[oldEnd-1]){end--;oldEnd--;}
      return current.slice(start,end).join('\n');
    },
  };
}
