const { spawn } = require('node:child_process');
const readline = require('node:readline');

async function connect(binary) {
  const child = spawn(binary, ['debug', 'mcp'], { stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = readline.createInterface({ input: child.stdout });
  const pending = new Map();
  let next = 0;
  let shutdown;
  const exited = new Promise(resolve => {
    function stop(error) {
      shutdown = error;
      for (const handler of pending.values()) handler(error);
      resolve();
    }
    child.once('error', stop);
    child.once('exit', (code, signal) => stop(new Error(`MCP exited: ${code ?? signal}`)));
  });
  child.stdin.on('error', error => {
    shutdown = error;
    for (const handler of pending.values()) handler(error);
  });
  lines.on('line', line => {
    const message = JSON.parse(line);
    pending.get(message.id)?.(null, message);
  });
  function request(method, params) {
    return new Promise((resolve, reject) => {
      if (shutdown) return reject(shutdown);
      const id = ++next;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`MCP timeout: ${method}`));
      }, 6_000);
      pending.set(id, (error, message) => {
        clearTimeout(timer);
        pending.delete(id);
        if (error || message.error) reject(error ?? new Error(JSON.stringify(message.error)));
        else resolve(message.result);
      });
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
    });
  }
  async function close() {
    lines.close();
    child.stdin.end();
    const deadline = setTimeout(() => child.kill(), 4_000);
    await exited;
    clearTimeout(deadline);
  }
  async function call(name, args) {
    const response = await request('tools/call', { name, arguments: args });
    if (!response.structuredContent?.ok) {
      const fault = response.structuredContent?.error;
      const error = new Error(fault?.message ?? JSON.stringify(response));
      error.code = fault?.code;
      throw error;
    }
    return response.structuredContent.result;
  }
  try {
    await request('initialize', {
      protocolVersion: '2025-11-25',
      capabilities: {},
      clientInfo: { name: 'desktop-companion-diagnostics-tests', version: '1' },
    });
    child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n');
  } catch (error) {
    await close();
    throw error;
  }
  return { request, call, close };
}

module.exports = { connect };
