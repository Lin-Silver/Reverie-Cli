import fs from 'node:fs';
const behavior = process.argv[2];
let incoming = Buffer.alloc(0);
const send = value => {
  const body = Buffer.from(JSON.stringify(value));
  process.stdout.write(Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`), body]));
};
process.stdin.on('data', chunk => {
  incoming = Buffer.concat([incoming, chunk]);
  while (true) {
    const end = incoming.indexOf('\r\n\r\n');
    if (end < 0) return;
    const length = Number(/Content-Length: (\d+)/i.exec(incoming.subarray(0, end).toString())[1]);
    if (incoming.length < end + 4 + length) return;
    const message = JSON.parse(incoming.subarray(end + 4, end + 4 + length));
    incoming = incoming.subarray(end + 4 + length);
    fs.appendFileSync(process.env.LSP_HEALTH_AUDIT, JSON.stringify({method: message.method, pid: process.pid}) + '\n');
    if (message.method === 'initialize') { if (behavior !== 'hang') send({jsonrpc: '2.0', id: message.id, result: {capabilities: {positionEncoding: behavior === 'invalid' ? 'utf-8' : 'utf-16'}}}); }
    else if (message.method === 'shutdown') send({jsonrpc: '2.0', id: message.id, result: null});
    else if (message.method === 'exit') process.exit(0);
    else if (message.method !== 'initialized') throw new Error('Unexpected business method: ' + message.method);
  }
});
