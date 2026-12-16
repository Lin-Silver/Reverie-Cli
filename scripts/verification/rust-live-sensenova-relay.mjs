import fs from 'node:fs';
import http from 'node:http';

// Test-only relay: all upstream traffic is pinned to the maintainer-authorized service.
// Key values remain in memory; evidence contains header names and authentication checks only.
export async function startSenseNovaRelay(evidencePath) {
  const key = process.env.SENSENOVA_API_KEY;
  if (!key) throw Error('The authorized SENSENOVA_API_KEY reference is unavailable.');
  const records = [], controllers = new Set();
  const sanitized = value => JSON.parse(JSON.stringify(value, (_name, item) =>
    typeof item === 'string' ? item.replaceAll(key, '[REDACTED]') : item));
  const save = () => fs.writeFileSync(evidencePath, JSON.stringify(sanitized(records), null, 2) + '\n');
  const server = http.createServer(async (request, response) => {
    const controller = new AbortController(); controllers.add(controller);
    const record = {number: records.length + 1, started: new Date().toISOString(), method: request.method,
      path: request.url, upstream: 'https://token.sensenova.cn/v1/messages', state: 'receiving'};
    const responseChunks = [];
    records.push(record);
    response.on('close', () => {if (!response.writableFinished) controller.abort();});
    try {
      if (request.method !== 'POST' || request.url !== '/v1/messages') throw Error('Unexpected live SenseNova route; no upstream request was sent.');
      if (request.headers.authorization !== `Bearer ${key}` || request.headers['x-api-key']) throw Error('Native SenseNova must send the authorized Bearer reference and omit x-api-key.');
      record.authentication = {scheme: 'Bearer', named_environment_matches: true, x_api_key_absent: true};
      record.header_names = Object.keys(request.headers).sort();
      const bytes = []; for await (const chunk of request) bytes.push(chunk);
      const body = Buffer.concat(bytes); record.request = JSON.parse(body.toString('utf8'));
      if (record.request.model !== 'sensenova-6.8-flash') throw Error('Unexpected live model; no upstream request was sent.');
      record.state = 'sent'; save();
      const headers = Object.fromEntries(Object.entries(request.headers).filter(([name]) => ![
        'host', 'connection', 'content-length', 'transfer-encoding', 'accept-encoding', 'keep-alive',
      ].includes(name)));
      const upstream = await fetch('https://token.sensenova.cn/v1/messages', {method: 'POST', headers, body,
        signal: controller.signal, redirect: 'error'});
      record.status = upstream.status;
      response.writeHead(upstream.status, {'content-type': upstream.headers.get('content-type') || 'application/json'});
      record.response_bytes = 0;
      for await (const chunk of upstream.body) {
        responseChunks.push(Buffer.from(chunk));
        record.response_bytes += chunk.length;
        if (!response.write(chunk)) await new Promise((resolve, reject) => {
          const drained = () => {response.off('close', closed); resolve();};
          const closed = () => {response.off('drain', drained); reject(Error('Native request cancelled.'));};
          response.once('drain', drained); response.once('close', closed);
        });
      }
      record.state = 'complete'; response.end();
    } catch (error) {
      record.state = controller.signal.aborted ? 'cancelled' : 'failed';
      record.error = String(error.message).replaceAll(key, '[REDACTED]');
      if (!response.headersSent) {response.writeHead(502, {'content-type': 'application/json'}); response.end(JSON.stringify({error: {message: record.error}}));}
      else response.destroy();
    } finally {
      if (responseChunks.length) record.response_raw_utf8 = Buffer.concat(responseChunks).toString('utf8');
      record.finished = new Date().toISOString(); controllers.delete(controller); save();
    }
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const origin = `http://127.0.0.1:${server.address().port}`;
  process.env.NO_PROXY = [process.env.NO_PROXY, '127.0.0.1', 'localhost'].filter(Boolean).join(',');
  return {origin, records, sanitized, async close() {
    for (const controller of controllers) controller.abort();
    await new Promise(resolve => {server.close(resolve); server.closeAllConnections();}); save();
  }};
}
