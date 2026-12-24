// Resource production only. The first-party application never invokes Python or downloads models implicitly.
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import {Readable} from 'node:stream';
import {pipeline} from 'node:stream/promises';
import {pathToFileURL} from 'node:url';
import {checkOrtFiles, checkPinnedOrtFiles, verifiedOrtInputs} from './ort-files.mjs';
import {verifiedIntelOrtInputs} from './ort-macos-intel.mjs';

const packageDigest='7e35fdb4f5adb62f01e60798e2e5ed05108f5fbbe1cca03fbcc37903cf7c5e3b';
const nugetSource='https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg';

async function hash(file,algorithm='sha256',gitBlob=false) {
  const digest=crypto.createHash(algorithm);if(gitBlob) digest.update(`blob ${(await fsp.stat(file)).size}\0`);
  for await(const bytes of fs.createReadStream(file)) digest.update(bytes);
  return digest.digest('hex');
}

export function parseFetchArgs(argv, env = process.env) {
  const positional=[];
  let intelOrtReceipt;
  let intelOrtSha256;
  let intelOrtFlagProvided=false;
  for(let i=0;i<argv.length;i++) {
    const arg=argv[i];
    if(arg==='--intel-ort-receipt') {
      if(i+1>=argv.length) throw Error('Missing value for --intel-ort-receipt');
      intelOrtReceipt=argv[++i];
      intelOrtFlagProvided=true;
    } else if(arg.startsWith('--intel-ort-receipt=')) {
      intelOrtReceipt=arg.slice('--intel-ort-receipt='.length);
      intelOrtFlagProvided=true;
    } else if(arg==='--intel-ort-sha256') {
      if(i+1>=argv.length) throw Error('Missing value for --intel-ort-sha256');
      intelOrtSha256=argv[++i];
      intelOrtFlagProvided=true;
    } else if(arg.startsWith('--intel-ort-sha256=')) {
      intelOrtSha256=arg.slice('--intel-ort-sha256='.length);
      intelOrtFlagProvided=true;
    } else if(arg.startsWith('--')) {
      throw Error(`Unknown option: ${arg}`);
    } else {
      positional.push(arg);
    }
  }
  if(!intelOrtReceipt && env.REVERIE_INTEL_ORT_RECEIPT) intelOrtReceipt=env.REVERIE_INTEL_ORT_RECEIPT;
  if(!intelOrtSha256 && env.REVERIE_INTEL_ORT_SHA256) intelOrtSha256=env.REVERIE_INTEL_ORT_SHA256;
  return {
    directoryArgument: positional[0],
    ortPackageArgument: positional[1],
    ortExtractedArgument: positional[2],
    extraPositionalCount: Math.max(0, positional.length - 3),
    positionalCount: positional.length,
    intelOrtReceipt,
    intelOrtSha256,
    intelOrtFlagProvided,
  };
}

export async function resolveOrtRuntime(runtimeId, parsed) {
  if(runtimeId==='osx-x64') {
    if(!parsed.directoryArgument || parsed.positionalCount > 1) {
      throw Error('Usage (darwin/x64): node scripts/resources/fetch-semantic-models.mjs <new-output-directory> --intel-ort-receipt <intel-ort.json> --intel-ort-sha256 <sha256>');
    }
    if(!parsed.intelOrtReceipt || !parsed.intelOrtSha256) {
      throw Error('ORT target osx-x64 requires a verified Intel ORT receipt (--intel-ort-receipt / REVERIE_INTEL_ORT_RECEIPT) and pinned SHA-256 (--intel-ort-sha256 / REVERIE_INTEL_ORT_SHA256).');
    }
    const {files, provenance}=verifiedIntelOrtInputs(path.resolve(parsed.intelOrtReceipt), parsed.intelOrtSha256);
    return {
      ortInputs: files,
      runtimeProvenance: provenance,
      verifyCopied: copied => checkPinnedOrtFiles(provenance.files, copied),
    };
  }
  if(parsed.intelOrtFlagProvided) {
    throw Error(`Intel ORT receipt options are only valid for darwin/x64 (osx-x64), not ${runtimeId}`);
  }
  if(!parsed.directoryArgument||!parsed.ortPackageArgument||!parsed.ortExtractedArgument||parsed.extraPositionalCount>0) {
    throw Error('Usage: node scripts/resources/fetch-semantic-models.mjs <new-output-directory> <ORT-1.31.0.nupkg> <extracted-ORT-directory>');
  }
  const ortPackage=path.resolve(parsed.ortPackageArgument), extracted=path.resolve(parsed.ortExtractedArgument);
  if(await hash(ortPackage)!==packageDigest) throw Error('ORT package SHA-256 mismatch');
  const ortInputs=await verifiedOrtInputs(extracted,runtimeId);
  return {
    ortInputs,
    runtimeProvenance: {source:nugetSource, sha256:packageDigest},
    verifyCopied: copied => checkOrtFiles(runtimeId, copied),
  };
}

async function main() {
  const platform={win32:'windows',linux:'linux',darwin:'macos'}[process.platform];
  const architecture={x64:'x86_64',arm64:'aarch64'}[process.arch];
  const runtimeId={win32:{x64:'win-x64'},linux:{x64:'linux-x64'},darwin:{arm64:'osx-arm64',x64:'osx-x64'}}[process.platform]?.[process.arch];
  if(!platform||!architecture||!runtimeId) throw Error('Unsupported target platform');
  const parsed=parseFetchArgs(process.argv.slice(2), process.env);
  const {ortInputs, runtimeProvenance, verifyCopied}=await resolveOrtRuntime(runtimeId, parsed);
  const directory=path.resolve(parsed.directoryArgument);
  if(fs.existsSync(path.join(directory,'manifest.json'))) throw Error('Output already contains a completed manifest; select a new output directory.');
  await fsp.mkdir(directory,{recursive:true});
  const files={}; const downloads=[];
  async function record(name) {const file=path.join(directory,name);files[name]={bytes:(await fsp.stat(file)).size,sha256:await hash(file)};}
  async function download(repository,revision,entry,target) {
    const destination=path.join(directory,target);await fsp.mkdir(path.dirname(destination),{recursive:true});
    if(!fs.existsSync(destination)) {
      const url=`https://huggingface.co/${repository}/resolve/${revision}/${entry.path}?download=true`;
      console.log(JSON.stringify({downloading:target,expected_bytes:entry.size}));
      const temporary=`${destination}.part-${crypto.randomUUID()}`;
      if(entry.size>=64*1024*1024) {
        const prefix=path.basename(destination)+'.part-';
        const previous=(await fsp.readdir(path.dirname(destination),{withFileTypes:true})).filter(file=>file.isFile()&&file.name.startsWith(prefix));
        const partials=await Promise.all(previous.map(async file=>({file:path.join(path.dirname(destination),file.name),bytes:(await fsp.stat(path.join(path.dirname(destination),file.name))).size})));
        const seed=partials.filter(file=>file.bytes>0&&file.bytes<entry.size).sort((a,b)=>b.bytes-a.bytes)[0];
        if(seed) await fsp.copyFile(seed.file,temporary,fs.constants.COPYFILE_EXCL); else await fsp.writeFile(temporary,'',{flag:'wx'});
        let start=(await fsp.stat(temporary)).size;
        while(start<entry.size) {
          const end=Math.min(entry.size-1,start+8*1024*1024-1);
          const response=await fetch(`${url}&reverie_range=${start}-${end}`,{headers:{Range:`bytes=${start}-${end}`,'Accept-Encoding':'identity'},signal:AbortSignal.timeout(120000)});
          if(response.status!==206||response.headers.get('content-range')!==`bytes ${start}-${end}/${entry.size}`||!response.body) throw Error(`Range identity mismatch for ${entry.path} at ${start}`);
          await pipeline(Readable.fromWeb(response.body),fs.createWriteStream(temporary,{flags:'a'}));
          if((await fsp.stat(temporary)).size!==end+1) throw Error(`Range length mismatch for ${entry.path}`);
          start=end+1;console.log(JSON.stringify({received:target,bytes:start,total:entry.size}));
        }
      } else {
        const response=await fetch(url,{signal:AbortSignal.timeout(120000)});if(!response.ok||!response.body) throw Error(`Download ${entry.path}: HTTP ${response.status}`);
        await pipeline(Readable.fromWeb(response.body),fs.createWriteStream(temporary,{flags:'wx'}));
      }
      if((await fsp.stat(temporary)).size!==entry.size) throw Error(`Download size mismatch: ${entry.path}`);
      if(entry.lfs ? await hash(temporary)!==entry.lfs.oid : await hash(temporary,'sha1',true)!==entry.oid) throw Error(`Fixed source identity mismatch: ${entry.path}`);
      await fsp.rename(temporary,destination);
    }
    await record(target);
    if(files[target].bytes!==entry.size||(entry.lfs ? files[target].sha256!==entry.lfs.oid : await hash(destination,'sha1',true)!==entry.oid)) throw Error(`Existing download identity mismatch: ${entry.path}`);
    downloads.push({repository,revision,source:entry.path,target,git_blob:entry.oid,lfs_sha256:entry.lfs?.oid??null,...files[target]});
    console.log(JSON.stringify({downloaded:target,...files[target]}));
  }
  const models=[
    {role:'embedding',id:'intfloat/multilingual-e5-small',revision:'614241f622f53c4eeff9890bdc4f31cfecc418b3',prefix:'onnx/'},
    {role:'reranker',id:'BAAI/bge-reranker-base',revision:'2cfc18c9415c912f9d8155881c133215df768a70',prefix:''},
  ];
  for(const model of models) {
    const url=`https://huggingface.co/api/models/${model.id}/tree/${model.revision}?recursive=true&expand=true`;
    const response=await fetch(url);if(!response.ok) throw Error(`Fixed model tree: ${response.status}`);
    const entries=await response.json();
    for(const name of ['model.onnx','tokenizer.json','config.json','special_tokens_map.json','tokenizer_config.json','README.md']) {
      const source=name==='model.onnx'?'onnx/model.onnx':name==='README.md'?'README.md':`${model.prefix}${name}`;
      const entry=entries.find(entry=>entry.path===source&&entry.type==='file');if(!entry) throw Error(`Fixed source has no ${source}`);
      await download(model.id,model.revision,entry,name==='README.md'?`licenses/${model.role}-model-card.md`:`${model.role}/${name}`);
    }
  }
  const runtimeDirectory=path.join(directory,'runtime');
  await fsp.mkdir(runtimeDirectory,{recursive:true});
  if(!(await fsp.lstat(runtimeDirectory)).isDirectory()||(await fsp.readdir(runtimeDirectory)).length) throw Error('ORT runtime output must be an empty directory');
  const licenses=['licenses/embedding-model-card.md','licenses/reranker-model-card.md'];
  const copied={};
  for(const {name,source,target} of ortInputs) {
    await fsp.copyFile(source,path.join(directory,target),fs.constants.COPYFILE_EXCL);
    await record(target);
    copied[name]=files[target].sha256;
    if(target.startsWith('licenses/')) licenses.push(target);
  }
  // The extraction or verified build directory may have changed during model downloads. Bind the actual output bytes.
  verifyCopied(copied);
  const library={win32:'onnxruntime.dll',linux:'libonnxruntime.so',darwin:'libonnxruntime.dylib'}[process.platform];
  if(!files[`runtime/${library}`]) throw Error('ORT runtime library is missing');
  const model=({role,id,revision})=>({id,revision,onnx:`${role}/model.onnx`,tokenizer_directory:role,max_length:512,precision:'fp32'});
  const manifest={schema:'reverie.semantic-resource.v1',version:'e5-bge-fp32-control-v1',platform,architecture,dimensions:384,runtime:{version:'1.31.0',api_version:24,library:`runtime/${library}`},
    embedding:model(models[0]),reranker:model(models[1]),files,licenses,provenance:{created_at:new Date().toISOString(),model_license_metadata:'MIT',
      runtime:runtimeProvenance,downloads,
      purpose:'Official FP32 control resources. Generic INT8 production and quality comparison are separate; this control is not the default INT8 release.'}};
  const manifestPath=path.join(directory,'manifest.json');await fsp.writeFile(manifestPath,JSON.stringify(manifest,null,2)+'\n',{flag:'wx'});
  console.log(JSON.stringify({directory,manifest_sha256:await hash(manifestPath),bytes:Object.values(files).reduce((sum,file)=>sum+file.bytes,0)}));
}

if(process.argv[1] && import.meta.url===pathToFileURL(path.resolve(process.argv[1])).href) {
  await main();
}
