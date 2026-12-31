// Analyze the compositor recording after timed input and capture have finished.
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

function readFrames(directory, name) {
  const metadata = fs.readFileSync(path.join(directory, name + '.frames'), 'utf8').trim();
  const raw = path.join(directory, name + '.rgb');
  const rgb = fs.existsSync(raw) ? fs.readFileSync(raw) : execFileSync('ffmpeg', [
    '-nostdin', '-v', 'error', '-i', path.join(directory, name + '.mkv'),
    '-fps_mode', 'passthrough', '-f', 'rawvideo', '-pix_fmt', 'rgb24', 'pipe:1',
  ], { maxBuffer: 128 * 1024 * 1024 });
  let offset = 0;
  const frames = metadata.split('\n').filter(Boolean).map((line, number) => {
    const [sequence, pts, receivedUsec, width, height] = line.split(' ').map(Number);
    if (sequence !== number || width !== 960 || height !== 600 || !Number.isSafeInteger(pts) ||
        !Number.isSafeInteger(receivedUsec) || offset + width * height * 3 > rgb.length) {
      throw new Error(`Invalid compositor frame metadata: ${line}`);
    }
    const pixels = rgb.subarray(offset, offset + width * height * 3);
    offset += pixels.length;
    return { pts, receivedUsec, width, height, pixels };
  });
  if (!frames.length || offset !== rgb.length) throw new Error(`Incomplete ${name} recording`);
  return frames;
}

function kneePatches(frame, window, actor) {
  const centers = [];
  for (const side of [-1, 1]) {
    let n = 0;
    let sumX = 0;
    let sumY = 0;
    for (let y = window.top - 59; y <= window.top - 26; y++) {
      const from = Math.round(actor.x + (side < 0 ? -38 : 6));
      const to = Math.round(actor.x + (side < 0 ? -6 : 38));
      for (let x = from; x <= to; x++) {
        const index = (y * frame.width + x) * 3;
        const [r, g, b] = frame.pixels.subarray(index, index + 3);
        if (r > 210 && g > 155 && r > g + 8 && g > b + 8) {
          n++;
          sumX += x;
          sumY += y;
        }
      }
    }
    if (n < 80) return null;
    centers.push([sumX / n, sumY / n]);
  }
  return centers;
}

function landmarks(frame) {
  const window = { left: Infinity, right: -1, top: Infinity, bottom: -1 };
  const actor = { left: Infinity, right: -1, top: Infinity, bottom: -1, count: 0, x: 0, y: 0 };
  const mask = new Uint8Array(frame.width * frame.height);
  for (let index = 0; index < mask.length; index++) {
    const r = frame.pixels[index * 3];
    const g = frame.pixels[index * 3 + 1];
    const b = frame.pixels[index * 3 + 2];
    const x = index % frame.width;
    const y = Math.floor(index / frame.width);
    const green = r < 15 && g > 220 && b >= 25 && b < 80;
    if (!green && Math.max(r, g, b) <= 65) continue;
    const bounds = green ? window : actor;
    bounds.left = Math.min(bounds.left, x);
    bounds.right = Math.max(bounds.right, x);
    bounds.top = Math.min(bounds.top, y);
    bounds.bottom = Math.max(bounds.bottom, y);
    if (!green) {
      mask[index] = 1;
      actor.count++;
      actor.x += x;
      actor.y += y;
    }
  }
  if (window.right - window.left !== 419 || window.bottom - window.top !== 234 ||
      actor.count < 2000) return null;
  actor.x /= actor.count;
  actor.y /= actor.count;
  actor.height = actor.bottom - actor.top + 1;
  return { window, actor, mask, knees: kneePatches(frame, window, actor) };
}

function poseOverlap(reference, current, width, height) {
  const dx = Math.round(current.actor.x - reference.actor.x);
  const dy = Math.round(current.actor.y - reference.actor.y);
  let common = 0;
  for (let y = reference.actor.top; y <= reference.actor.bottom; y++) {
    for (let x = reference.actor.left; x <= reference.actor.right; x++) {
      if (x + dx < 0 || x + dx >= width || y + dy < 0 || y + dy >= height) continue;
      if (reference.mask[y * width + x] && current.mask[(y + dy) * width + x + dx]) common++;
    }
  }
  return common / (reference.actor.count + current.actor.count - common);
}

function percentile(values, fraction) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.ceil(sorted.length * fraction) - 1];
}

function readJsonLines(directory, file) {
  return fs.readFileSync(path.join(directory, file), 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse);
}

function evaluate(directory) {
  const standingFrame = readFrames(directory, 'standing')[0];
  const seatedFrame = readFrames(directory, 'seated')[0];
  const standing = landmarks(standingFrame);
  const seated = landmarks(seatedFrame);
  if (!standing || !seated) throw new Error('Window and character must both be visible in the baseline recordings');
  const failures = [];
  const heightRatio = seated.actor.height / standing.actor.height;
  // Per-character mode can occlude the boots at the window edge. Both renderers
  // must show the condensed torso and the pair of raised knee patches.
  const seatMatchesWindowEdge = seated.actor.top < seated.window.top - 100 &&
    seated.actor.bottom >= seated.window.top - 3 && seated.actor.bottom < seated.window.top + 90;
  if (heightRatio > 0.86 || !seatMatchesWindowEdge || !seated.knees)
    failures.push('The visible seated pose did not show a shortened silhouette and raised knees at the window edge');

  const offsets = [seated.actor.x - seated.window.left, seated.actor.y - seated.window.top];
  const frames = readFrames(directory, 'movement');
  const observed = frames.map(frame => {
    const landmarksForFrame = landmarks(frame);
    if (!landmarksForFrame) return null;
    const { actor, window } = landmarksForFrame;
    return {
      receivedUsec: frame.receivedUsec,
      pts: frame.pts,
      windowX: window.left,
      actorX: actor.x,
      errorPx: Math.hypot(actor.x - window.left - offsets[0], actor.y - window.top - offsets[1]),
      seatedOverlap: poseOverlap(seated, landmarksForFrame, frame.width, frame.height),
      kneeDeviationPx: seated.knees && landmarksForFrame.knees ? Math.max(...landmarksForFrame.knees.map(([x, y], index) =>
        Math.hypot(x - actor.x - (seated.knees[index][0] - seated.actor.x),
          y - actor.y - (seated.knees[index][1] - seated.actor.y)))) : null,
    };
  });
  if (observed.some(frame => frame === null)) failures.push('A compositor frame lost the visible fixture or actor');
  const input = fs.readFileSync(path.join(directory, 'movement-input.txt'), 'utf8').trim().split('\n')
    .map(line => line.split(' '));
  const moves = input.filter(([, type]) => type === 'move');
  const origin = Number(moves.shift()[2]);
  if (moves.length !== 16) failures.push('Expected 16 native move commands');
  const usable = observed.filter(Boolean);
  const transitions = [];
  for (const [i, [when, , x]] of moves.entries()) {
    const at = Number(when);
    const before = i + 1 < moves.length ? Number(moves[i + 1][0]) : at + 105000;
    const target = seated.window.left + Number(x) - origin;
    const interval = usable.filter(frame => frame.receivedUsec >= at && frame.receivedUsec < before);
    const moved = interval.find(frame => frame.windowX === target);
    const correct = interval.find(frame => frame.windowX === target && frame.errorPx <= 3);
    transitions.push({
      target, observations: interval.length,
      recoveryMs: correct ? (correct.receivedUsec - at) / 1000 : null,
      visibleLagMs: moved && correct ? (correct.pts - moved.pts) / 1000000 : null,
    });
    if (interval.length < 2 || !correct || correct.receivedUsec - at > 100000)
      failures.push(`Move ${i + 1} to x=${target} had insufficient observations or did not recover within 100 ms`);
  }
  const endpoint = Number(moves.at(-1)?.[0]);
  const active = usable.filter(frame => frame.receivedUsec >= Number(moves[0]?.[0]) &&
    frame.receivedUsec <= endpoint + 105000);
  const maximumDeviationPx = Math.max(...active.map(frame => frame.errorPx));
  const settledFraction = active.filter(frame => frame.errorPx <= 3).length / active.length;
  const minimumSeatedOverlap = Math.min(...active.map(frame => frame.seatedOverlap));
  const frameGapMs = Math.max(...active.slice(1).map((frame, index) => (frame.pts - active[index].pts) / 1000000));
  if (!active.length || maximumDeviationPx > 12 || settledFraction < 0.95)
    failures.push('Window-relative tracking exceeded the deviation or settled-frame budget');
  const maxKneeDeviationPx = active.every(frame => frame.kneeDeviationPx !== null) ?
    Math.max(...active.map(frame => frame.kneeDeviationPx)) : null;
  if (minimumSeatedOverlap < 0.93 || maxKneeDeviationPx === null || maxKneeDeviationPx > 3)
    failures.push('The visible seated silhouette or raised knees changed during movement');
  if (frameGapMs > 60 || !active.length) failures.push('The recording has a gap during movement');
  const behavior = readJsonLines(directory, 'behavior.jsonl');
  if (behavior.length < 16 || behavior.some(record => !record.ok || record.result.supportState !== 'seated' || record.result.source !== 'normal'))
    failures.push('The normal runtime behavior did not stay seated');
  const telemetry = readJsonLines(directory, 'telemetry.jsonl');
  const records = telemetry.flatMap(page => page.result?.records ?? []);
  const presentations = records.filter(record => record.event === 'presented' && record.sample.presentationTime && record.sample.submission !== null);
  if (telemetry.some(page => !page.ok || page.result.dropped) || presentations.length < 16 || records.some(record => record.event === 'runtimeError'))
    failures.push('Presentation telemetry was incomplete or the runtime reported an error');
  const byRevision = new Map();
  for (const { sample } of presentations) {
    if (sample.capturedAtUnixMs * 1000 < Number(moves[0]?.[0]) ||
        sample.capturedAtUnixMs * 1000 > endpoint + 105000 ||
        byRevision.has(sample.windowRevision) || !sample.windowTiming || !sample.submittedMonotonicNs) continue;
    const stage = sample.windowTiming;
    const measured = (start, end) => start != null && end != null && Number(end) >= Number(start)
      ? (Number(end) - Number(start)) / 1e6 : null;
    byRevision.set(sample.windowRevision, {
      revision: sample.windowRevision,
      sourceToBridgeMs: stage.compositorPublishedUnixMs != null && stage.bridgeReceivedUnixMs != null
        ? stage.bridgeReceivedUnixMs - stage.compositorPublishedUnixMs : null,
      rendererQueueMs: measured(stage.rendererAcceptedMonotonicNs, stage.rendererConsumedMonotonicNs),
      renderAndSubmitMs: measured(stage.rendererConsumedMonotonicNs, sample.submittedMonotonicNs),
      submitToFeedbackMs: measured(sample.submittedMonotonicNs, sample.monotonicNs),
    });
  }
  const windowPipeline = [...byRevision.values()];
  const pipelineP95Ms = Object.fromEntries(['sourceToBridgeMs', 'rendererQueueMs', 'renderAndSubmitMs', 'submitToFeedbackMs'].map(key => {
    const durations = windowPipeline.map(row => row[key]).filter(value => value !== null);
    return [key, durations.length ? percentile(durations, 0.95) : null];
  }));
  return {
    passed: failures.length === 0, source: 'KWin/PipeWire compositor output', space: 'monitorPhysicalPx',
    heightRatio, seatMatchesWindowEdge, maximumDeviationPx, settledFraction, minimumSeatedOverlap, maxKneeDeviationPx, frameGapMs,
    seatedSamples: behavior.length, presentations: presentations.length,
    p95DeviationPx: percentile(active.map(frame => frame.errorPx), 0.95),
    maxRecoveryMs: transitions.every(step => step.recoveryMs !== null) ? Math.max(...transitions.map(step => step.recoveryMs)) : null,
    transitions, observations: observed, windowPipeline, pipelineP95Ms, failures,
  };
}

const directory = process.argv[2];
try {
  const report = evaluate(directory);
  fs.writeFileSync(path.join(directory, 'tracking.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify({ ...report, observations: report.observations.length, transitions: report.transitions.length, windowPipeline: report.windowPipeline.length }));
  if (!report.passed) process.exitCode = 1;
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
