import assert from 'node:assert/strict';
import path from 'node:path';
import {createRequire} from 'node:module';
import {stripVTControlCharacters} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';
import test from 'node:test';
import {observeTerminal} from './rust-connectors-tui-output.mjs';

const require=createRequire(import.meta.url),{Terminal}=require(path.resolve('ReverieCli-ui/node_modules/@xterm/headless'));
async function render(output,bytes){output.write(bytes);for(let count=0;!output.settled()&&count<100;count++)await delay(5);assert(output.settled());}

test('cursor-forward spaces form a fresh confirmation label after rendering',async()=>{
  const display=new Terminal({allowProposedApi:true,cols:110,rows:30}),output=observeTerminal(display);
  try{
    const before=output.checkpoint(),bytes='Confirm\x1b[1Cthis\x1b[1Cinspected\x1b[1Coperation';
    assert(!stripVTControlCharacters(bytes).includes('Confirm this inspected operation'));
    output.write(bytes);assert.equal(output.freshText(before),'');
    for(let count=0;!output.settled()&&count<100;count++)await delay(5);
    assert(output.settled());assert(output.freshText(before).includes('Confirm this inspected operation'));
  }finally{display.dispose();}
});

test('old rendered labels and output do not satisfy a new command checkpoint',async()=>{
  const display=new Terminal({allowProposedApi:true,cols:110,rows:4,scrollback:20}),output=observeTerminal(display);
  try{
    await render(output,'Confirm this inspected operation\r\nold discovery_id\r\nline 3\r\nline 4\r\nready');
    const before=output.checkpoint();assert.equal(output.freshText(before),'');
    assert(!output.viewport().includes('Confirm this inspected operation'));
    await render(output,'\r\nnew result');
    assert(!output.freshText(before).includes('Confirm this inspected operation'));
    assert(!output.freshText(before).includes('old discovery_id'));
    assert(output.freshText(before).includes('new result'));
    assert(output.screen().includes('Confirm this inspected operation'));
  }finally{display.dispose();}
});

test('later queued writes must finish before rendered output is fresh',async()=>{
  const display=new Terminal({allowProposedApi:true,cols:110,rows:4}),output=observeTerminal(display);
  try{
    const before=output.checkpoint();output.write('Confirm\x1b[1Cthis');output.write('\x1b[1Cinspected\x1b[1Coperation');
    assert.equal(output.freshText(before),'');
    for(let count=0;!output.settled()&&count<100;count++)await delay(5);
    assert(output.settled());assert(output.freshText(before).includes('Confirm this inspected operation'));
  }finally{display.dispose();}
});
