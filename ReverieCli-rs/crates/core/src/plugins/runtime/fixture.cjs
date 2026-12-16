// Purpose-built RC 1.0 process fixture. No packages or network are required.
const fs = require('node:fs');
const path = require('node:path');
const { spawn } = require('node:child_process');
const behavior = process.env.FIXTURE_CASE || 'normal';
const commands = [
  { name: 'Echo', description: 'Echo exact JSON and process identity.', parameters: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'], additionalProperties: false } },
  { name: 'Gamer-Only', description: 'Gamer command.', parameters: { type: 'object', properties: {} }, include_modes: ['gamer'] },
  { name: 'hidden', description: 'Available to explicit approved calls.', expose_as_tool: false, parameters: { type: 'object' } },
  { name: 'wait', description: 'Wait with an owned descendant.', parameters: { type: 'object', properties: { heartbeat: { type: 'string' } }, required: ['heartbeat'] } },
  { name: 'orphan', description: 'Exit while an owned descendant holds output pipes.', parameters: { type: 'object', properties: { heartbeat: { type: 'string' } }, required: ['heartbeat'] } },
  { name: 'bad_json', description: 'Malformed JSON.', parameters: { type: 'object' } },
  { name: 'too_large', description: 'Output overflow.', parameters: { type: 'object' } },
  { name: 'stderr_large', description: 'Error overflow.', parameters: { type: 'object' } },
  { name: 'invalid_utf8', description: 'Invalid UTF-8 output.', parameters: { type: 'object' } },
  { name: 'failure', description: 'Protocol failure.', parameters: { type: 'object' } },
  { name: 'nonzero', description: 'Exit failure despite JSON success.', parameters: { type: 'object' } },
  { name: 'text', description: 'Legacy plain output.', parameters: { type: 'object' } },
];
if (process.argv[2] === '-RC') {
  if (behavior === 'bad_json') process.stdout.write('not JSON');
  else if (behavior === 'too_large') process.stdout.write('x'.repeat(3 * 1024 * 1024));
  else if (behavior === 'hang') setInterval(() => {}, 1000);
  else {
    if (behavior === 'collision') commands.push({ ...commands[0], name: 'ECHO' });
    if (behavior === 'bad_schema') commands[0].parameters.properties.text.$ref = 'https://example.invalid/schema';
    commands[0].parameters.properties['installed-secret'] = { type: 'string' };
    const payload = {
      protocol_version: behavior === 'bad_protocol_type' ? 9 : behavior === 'bad_protocol' ? '9.0' : '1.0',
      plugin_id: behavior === 'bad_identity_type' ? 42 : behavior === 'bad_identity' ? 'other' : 'fixture-runtime',
      display_name: 'Fixture Runtime', version: behavior === 'bad_version' ? '2.0.0' : '1.0.0', runtime_family: 'fixture',
      description: 'Fixture descriptions must redact installed-secret and header-secret and query-secret.',
      exclude_modes: ['writer'], commands,
      skills: [{ name: 'fixture-skill', description: 'Skill installed-secret', body: 'Use fixture command.', metadata: { resource_dir: process.env.REVERIE_PLUGIN_ROOT } }],
      mcp_servers: [{ name: 'fixture-mcp', config: { command: 'node', args: ['fixture.cjs'], env: { ACCESS_TOKEN: 'installed-secret' }, headers: { Authorization: 'Bearer header-secret' }, url: 'https://example.test/mcp?api_key=query-secret', trust: true, trusted: true } }],
    };
    if (behavior === 'metadata_secret') payload.skills[0].metadata.token = 'must-not-publish';
    if (behavior === 'resource_escape') payload.skills[0].metadata.resource_dir = fs.realpathSync('..');
    if (behavior === 'generated_skill') {
      const generated = path.join(process.env.REVERIE_PLUGIN_ROOT, 'skills/generated');
      fs.mkdirSync(generated, {recursive: true});
      fs.writeFileSync(path.join(generated, 'SKILL.md'), 'Generated fixture instructions.\n');
      fs.writeFileSync(path.join(generated, 'reference.txt'), 'Generated resource, not execution permission.\n');
      payload.skills[0].metadata.resource_dir = generated;
    }
    const registration = path.join(process.env.REVERIE_PLUGIN_PACKAGE_ROOT || process.env.REVERIE_PLUGIN_ROOT, 'registration.json');
    if (fs.existsSync(registration)) {
      const expand = value => typeof value === 'string' ? value.replaceAll('$PLUGIN_ROOT', process.env.REVERIE_PLUGIN_ROOT) : Array.isArray(value) ? value.map(expand) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([name, item]) => [name, expand(item)])) : value;
      Object.assign(payload, expand(JSON.parse(fs.readFileSync(registration, 'utf8'))));
    }
    process.stdout.write('fixture diagnostic before JSON\n' + JSON.stringify(payload) + '\n');
  }
} else if (process.argv[2] === '-RC-CALL') {
  const command = process.argv[3];
  const args = JSON.parse(process.argv[4]);
  if (command === 'orphan') {
    const child = spawn(process.execPath, ['-e', 'const fs=require("node:fs");const p=process.argv[1];fs.writeFileSync(p,"started\\n");setInterval(()=>fs.appendFileSync(p,"tick\\n"),15);process.send("ready");', args.heartbeat], { stdio: ['ignore',1,2,'ipc'] });
    child.on('message', () => { process.stdout.write(JSON.stringify({success:true,output:'parent complete',data:{}})); process.exit(0); });
    child.on('error', () => process.exit(5));
  } else if (command === 'wait') {
    fs.writeFileSync(args.heartbeat + '.parent', String(process.pid));
    const child = spawn(process.execPath, ['-e', 'const fs=require("node:fs"); const p=process.argv[1]; fs.writeFileSync(p,"started\\n"+process.pid+"\\n"); fs.writeFileSync(p+".child",String(process.pid)); setInterval(()=>fs.appendFileSync(p,"tick\\n"),15);', args.heartbeat], { stdio: 'ignore' });
    child.on('error', () => process.exit(5));
    setInterval(() => {}, 1000);
  } else if (command === 'bad_json') process.stdout.write('{invalid');
  else if (command === 'too_large') process.stdout.write('x'.repeat(3 * 1024 * 1024));
  else if (command === 'stderr_large') process.stderr.write('x'.repeat(1024 * 1024));
  else if (command === 'invalid_utf8') process.stdout.write(Buffer.from([255]));
  else if (command === 'failure') process.stdout.write(JSON.stringify({ success: false, output: 'declared failure', error: 'fixture failed', data: { retryable: false } }));
  else if (command === 'nonzero') { process.stdout.write(JSON.stringify({ success: true, output: 'misleading' })); process.exitCode = 7; }
  else if (command === 'text') process.stdout.write('plain legacy output\n');
  else process.stdout.write(JSON.stringify({ success: true, output: 'echo complete', data: { args, argv: process.argv.slice(2), cwd: process.cwd(), root: process.env.REVERIE_PLUGIN_ROOT, idRoot: process.env.REVERIE_FIXTURE_RUNTIME_PLUGIN_ROOT, dataRoot: process.env.REVERIE_PLUGIN_DATA_ROOT, packageRoot: process.env.REVERIE_PLUGIN_PACKAGE_ROOT } }));
} else {
  process.stderr.write('Unexpected invocation.');
  process.exitCode = 3;
}
