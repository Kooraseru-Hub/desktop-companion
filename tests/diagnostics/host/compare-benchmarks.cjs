// Compare within-run quantiles across balanced, paired benchmark rounds.
const fs = require('node:fs');
const path = require('node:path');

const [directory, roundCount, requestedSeconds] = process.argv.slice(2);
const rounds = Number(roundCount);
const seconds = Number(requestedSeconds);
const checks = [
  { mode: 'idle', quantile: 0.50, budgetPercent: 2 },
  { mode: 'telemetry', quantile: 0.95, budgetPercent: 5 },
];

function quantile(values, fraction) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.max(0, Math.ceil(fraction * sorted.length) - 1)];
}

function rendererSamples(round, mode) {
  const profile = JSON.parse(fs.readFileSync(path.join(directory, `${round}-${mode}.json`)));
  if (profile.dropped || profile.unit !== 'nanoseconds' || !profile.samples.length)
    throw new Error(`Missing or truncated profile for ${round}/${mode}`);
  const from = profile.samples[0][0] + 5e9;
  const to = from + seconds * 1e9;
  if (profile.samples.at(-1)[0] < to - 0.2e9)
    throw new Error(`Incomplete measurement window for ${round}/${mode}`);
  const samples = profile.samples.filter(([at]) => at >= from && at < to).map(([, us]) => us);
  if (samples.length < seconds * 20) throw new Error(`Too few renderer updates for ${round}/${mode}`);
  return samples;
}

function bootstrap(pairs) {
  let state = 0x413fe42a;
  function index(length) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return (state >>> 0) % length;
  }
  const values = Array.from({ length: 10000 }, () =>
    quantile(pairs.map(() => pairs[index(pairs.length)]), 0.5));
  return [quantile(values, 0.025), quantile(values, 0.975)];
}

const full = rounds >= 6 && seconds >= 60;
try {
  const results = checks.map(({ mode, quantile: q, budgetPercent }) => {
    const pairs = Array.from({ length: rounds }, (_, round) => {
      const control = quantile(rendererSamples(round, 'disabled'), q);
      const measured = quantile(rendererSamples(round, mode), q);
      return 100 * (measured / control - 1);
    });
    const [lower, upper] = bootstrap(pairs);
    return {
      mode, quantile: q, budgetPercent, pairs, medianOverheadPercent: quantile(pairs, 0.5),
      interval95Percent: [lower, upper],
      verdict: !full ? 'smoke' : upper <= budgetPercent ? 'pass' : lower > budgetPercent ? 'fail' : 'inconclusive',
    };
  });
  const report = { rounds, seconds, full, results };
  fs.writeFileSync(path.join(directory, 'comparison.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify(report));
  if (full && results.some(result => result.verdict !== 'pass')) process.exitCode = 1;
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
