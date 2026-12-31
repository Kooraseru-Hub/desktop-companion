// A single persistent consumer avoids periodic CLI process creation during timing.
const { connect } = require('./mcp-session.cjs');
const { setTimeout: delay } = require('node:timers/promises');

async function run(binary, target, minimumSeconds) {
  const client = await connect(binary);
  let after = 0;
  let streamId;
  try {
    ({ streamId } = await client.call('telemetry_open', {
      target, events: ['rendererUpdate', 'submitted', 'presented'], capacity: 4096,
    }));
    const start = performance.now();
    for (;;) {
      try {
        const read = await client.call('telemetry_read', { target, streamId, after, limit: 200, waitMs: 0 });
        if (read.dropped) throw new Error(`Lost ${read.dropped} telemetry events`);
        after = read.nextAfter;
      } catch (error) {
        if (error.code !== 'unavailable' || performance.now() - start < minimumSeconds * 1000) throw error;
        streamId = undefined;
        break;
      }
      await delay(350);
    }
    if (!after) throw new Error('No telemetry events were collected');
    console.log(JSON.stringify({ deliveredThrough: after, elapsedMs: performance.now() - start }));
  } finally {
    if (streamId) {
      try { await client.call('telemetry_close', { target, streamId }); }
      catch (error) { if (error.code !== 'unavailable') console.error(error); }
    }
    await client.close();
  }
}

run(process.argv[2], process.argv[3], Number(process.argv[4])).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
