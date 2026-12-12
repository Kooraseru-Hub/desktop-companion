"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");
const {empiricalCdf, validateDistribution, distributionOption} = require("./distribution.cjs");
const spec = {version: 2, kind: "ecdf", title: "Reliable round trip", unit: "ms",
    series: [{name: "Candidate", samples: [80, 50, 50]}, {name: "Source", samples: [50, 50, 80]},
        {name: "Control", samples: [52, 55]}], focus: ["Candidate", "Source"], baseline: "Source"};

test("ties collapse into a right-continuous jump without discarding observations", () => {
    assert.deepEqual(empiricalCdf(spec.series[0].samples, 1, 50, 80), [[50, 0], [50, 2 / 3], [80, 1], [80, 1]]);
});

test("overlapping samples share coordinates and the preview focuses selected series", () => {
    const data = validateDistribution(spec);
    const theme = {foreground: "#eeeeee", background: "#111111"};
    const colors = ["#aabbcc", "#ccbb00", "#000099"];
    const preview = distributionOption(data, theme, colors, {staticPreview: true});
    assert.equal(preview.series.length, 2);
    assert.deepEqual(preview.series[0].data, preview.series[1].data);
    assert.equal(preview.xAxis.name, "ms");
    assert.equal(preview.xAxis.scale, true);
    const interactive = distributionOption(data, theme, colors, {relative: true, baseline: "Control", log: true});
    assert.equal(interactive.series.length, 3);
    assert.equal(interactive.series[0].data[0][0], 50 / 53.5);
    assert.equal(interactive.xAxis.name, "× median of Control (log scale)");
    assert.equal(interactive.xAxis.type, "log");
    assert.ok(interactive.dataZoom.length);
});

test("rejects missing baselines, duplicate names, and invalid samples", () => {
    assert.throws(() => validateDistribution({...spec, baseline: "Other"}), /baseline/);
    assert.throws(() => validateDistribution({...spec, series: [spec.series[0], spec.series[0]]}), /baseline/);
    assert.throws(() => validateDistribution({...spec, series: [{name: "Candidate", samples: [0]}, spec.series[1]]}), /distribution/);
});
