import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {test} from 'node:test';
import {anchors,check,defaultPaths,prose} from './check-docs.mjs';

test('Unicode duplicate headings and explicit anchors ignore fenced examples',()=>{
  const text='# 中文 `API`\n# 中文 API\n<a id="explicit"></a>\n```md\n# hidden\n[missing](bad.md)\n```';
  assert.deepEqual([...anchors(text)],['explicit','中文-api','中文-api-1']);
  assert(!prose(text).includes('[missing]'));
});

test('offline links distinguish missing files, bad anchors, traversal and local build artifacts',()=>{
  const directory=path.resolve('.runtime/rust-3.0/doc-check-tests');fs.mkdirSync(directory,{recursive:true});
  const root=fs.mkdtempSync(path.join(directory,'case-'));const file=path.join(root,'README.md');
  fs.writeFileSync(file,'# title\n[ok](#title)\n[bad](#missing)\n[path](missing.md)\n[out](../outside.md)\n[build](.runtime/artifact.zip)\n[external](https://example.invalid)\n');
  const report=check([file],root);
  assert.equal(report.local_links,5);assert.deepEqual(report.errors.map(error=>error.reason),['missing heading anchor','missing file','outside repository']);
  assert.equal(report.local_artifact_references.length,1);
});

test('quoted historical Markdown retains inner fences without becoming active links or anchors',()=>{
  const body='````text\n# Old\n[retired](gone.md)\n```js\nexample()\n```\n<a id="retired"></a>\n[old](gone-again.md)\n````\n# Current\n[active](missing.md)\n';
  const visible=prose(body);
  assert(!visible.includes('gone.md'));
  assert(!visible.includes('gone-again.md'));
  assert(visible.includes('[active](missing.md)'));
  assert.deepEqual([...anchors(body)],['current']);
});

test('default navigation checks task history while preserving exact preimage files as data',()=>{
  const directory=path.resolve('.runtime/rust-3.0/doc-check-tests');fs.mkdirSync(directory,{recursive:true});
  const root=fs.mkdtempSync(path.join(directory,'inventory-'));
  for(const name of ['docs/README.md','tasks/history/old.md','tasks/check/before/README.md','tasks/rust-3.0/README.md','Plan.md']){
    const target=path.join(root,name);fs.mkdirSync(path.dirname(target),{recursive:true});fs.writeFileSync(target,'# text\n');
  }
  const names=defaultPaths(root).map(file=>path.relative(root,file).split(path.sep).join('/'));
  assert(names.includes('tasks/history/old.md'));
  assert(names.includes('tasks/rust-3.0/README.md'));
  assert(names.includes('Plan.md'));
  assert(!names.includes('tasks/check/before/README.md'));
});
