// Exercises MCP against the same running renderer used by installed-live-client.sh.
const assert = require('node:assert/strict');
const { connect } = require('./host/mcp-session.cjs');

async function main(binary, target, characterId, mode) {
  const { request, call, close } = await connect(binary);
  try {
    const { tools } = await request('tools/list', {});
    assert(tools.some(tool => tool.name === 'character_inspect'));
    const character = await call('character_inspect', { target, characterId });
    assert(character.sample.rendererUpdate > 0);
    const session = await call('control_begin', { target });
    await call('animation_play', { controlSessionId: session.controlSessionId, characterId, clipId: 'bundled:idle', loop: true });
    const conflict = await request('tools/call', { name: 'control_begin', arguments: { target } });
    assert(conflict.isError);
    assert.equal(conflict.structuredContent.error.code, 'leaseConflict');
    const active = await call('animation_inspect', { target, characterId });
    assert.equal(active.source, 'override');
    if (mode === 'sharedWorld') {
      // Wait beyond the initial TTL without issuing controls. The MCP adapter must renew it.
      await new Promise(resolve => setTimeout(resolve, 16_000));
      await call('animation_playback', {
        controlSessionId: session.controlSessionId, characterId, command: { type: 'pause' },
      });
    }
    const release = await call('control_end', { controlSessionId: session.controlSessionId });
    assert(release.restoredKeys.includes(`character/${characterId}/animation`));
    const restored = await call('animation_inspect', { target, characterId });
    assert.equal(restored.source, 'normal');
  } finally {
    await close();
  }
}

main(process.argv[2], process.argv[3], process.argv[4], process.argv[5]).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
