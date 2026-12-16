import {spawnSync} from 'node:child_process';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {expect, it} from 'vitest';

it('refuses parent repository discovery when a temporary fixture has no Git metadata',()=>{
  const root=mkdtempSync(path.join(tmpdir(),'reverie-git-boundary-'));
  try {
    const reply=spawnSync('git',['rev-parse','--show-toplevel'],{cwd:root,encoding:'utf8',windowsHide:true});
    expect(reply.error).toBeUndefined();
    expect(reply.status).not.toBe(0);
    expect(reply.stdout).toBe('');
    expect(reply.stderr).toMatch(/not a git repository/i);
  } finally {
    rmSync(root,{recursive:true,force:true});
  }
});
