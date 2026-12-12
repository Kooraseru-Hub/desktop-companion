"use strict";

const fs = require("node:fs");
const SHA = /^[a-f0-9]{40}$/;
const ID = /^[1-9][0-9]{0,19}$/;
const METRIC = /^[a-z][a-z0-9_.-]{0,39}$/;
const STATES = ["pass", "regression", "inconclusive"];

function validate(result, expected = {}) {
    if (!result || result.version !== 1 || !SHA.test(result.head) || !ID.test(result.run) ||
        !ID.test(result.attempt) || !/^[\w.-]+\/[\w.-]+$/.test(result.repository) ||
        !/^[\w .-]{1,100}$/.test(result.engine) || !Number.isFinite(Date.parse(result.started)) ||
        !Array.isArray(result.trials) || !result.trials.length || result.trials.length > 100 ||
        !Object.entries(expected).every(([key, value]) => result[key] === value))
        throw Error("Invalid benchmark result identity");

    const paired = result.scope === "pr";
    if (paired ? !SHA.test(result.base) || !ID.test(result.pr) || !STATES.includes(result.verdict?.state) :
        result.scope !== "source") throw Error("Invalid benchmark result scope");
    const sides = paired ? ["base", "head"] : ["head"];
    const metricNames = Object.keys(result.trials[0]?.samples?.[0]?.metrics ?? {}).sort();
    if (!metricNames.length || metricNames.length > 24 || !metricNames.every(name => METRIC.test(name)))
        throw Error("Invalid benchmark metric names");
    const validSample = sample => sample?.metrics && Object.keys(sample.metrics).sort().join() === metricNames.join() &&
        Object.values(sample.metrics).every(value => typeof value === "number" && Number.isFinite(value) && value > 0);
    for (const [index, trial] of result.trials.entries()) {
        if (trial?.trial !== index + 1 || !Array.isArray(trial.samples) || trial.samples.length !== sides.length ||
            !sides.every(side => trial.samples.filter(sample => sample?.side === side && validSample(sample)).length === 1))
            throw Error("Invalid benchmark samples in trial " + (index + 1));
    }
    return { result, metricNames, sides };
}

function median(values) {
    const sorted = [...values].sort((a, b) => a - b);
    const middle = Math.floor(sorted.length / 2);
    return sorted.length % 2 ? sorted[middle] : sorted[middle - 1] / 2 + sorted[middle] / 2;
}

function measurements({ result, metricNames }) {
    return metricNames.map(metric => {
        const ratios = result.trials.map(({ samples }) =>
            samples.find(sample => sample.side === "head").metrics[metric] /
            samples.find(sample => sample.side === "base").metrics[metric]);
        const byOrder = side => ratios.filter((_, i) => result.trials[i].samples[0].side === side);
        return { metric, ratio: median(ratios), baseFirst: median(byOrder("base")), headFirst: median(byOrder("head")) };
    });
}

function read(file, expected) {
    return validate(JSON.parse(fs.readFileSync(file, "utf8")), expected);
}
module.exports = { read, validate, median, measurements };
