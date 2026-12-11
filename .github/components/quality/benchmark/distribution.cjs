"use strict";

const MAX_SAMPLES = 16384;
const label = value => typeof value === "string" && /^[\p{L}\p{N} ._:/+()%–-]{1,64}$/u.test(value);

function validateDistribution(spec) {
    const {title, unit, series, focus, baseline} = spec;
    if (spec.version !== 2 || spec.kind !== "ecdf" || !label(title) || !label(unit) ||
        !Array.isArray(series) || series.length < 2 || series.length > 32 ||
        series.some(row => !label(row?.name) || !Array.isArray(row.samples) ||
            row.samples.length < 1 || row.samples.length > MAX_SAMPLES ||
            row.samples.some(value => !Number.isFinite(value) || value <= 0)) ||
        series.reduce((count, row) => count + row.samples.length, 0) > 65536) {
        throw Error("Invalid benchmark distribution");
    }
    const names = new Set(series.map(row => row.name));
    if (names.size !== series.length || !names.has(baseline) ||
        !Array.isArray(focus) || focus.length < 2 || focus.length > 6 ||
        new Set(focus).size !== focus.length || focus.some(name => !names.has(name))) {
        throw Error("Invalid distribution baseline or preview series");
    }
    return {title, unit, series, focus, baseline};
}

function empiricalCdf(samples, divisor, lower, upper) {
    const sorted = [...samples].sort((a, b) => a - b);
    const points = [[lower / divisor, 0]];
    for (let i = 0; i < sorted.length; i++) {
        if (sorted[i + 1] !== sorted[i]) points.push([sorted[i] / divisor, (i + 1) / sorted.length]);
    }
    points.push([upper / divisor, 1]);
    return points;
}

function distributionOption(data, theme, colors, {staticPreview = false, relative = false, log = false, baseline = data.baseline} = {}) {
    const rows = data.series.filter(row => !staticPreview || data.focus.includes(row.name));
    const reference = [...data.series.find(row => row.name === baseline).samples].sort((a, b) => a - b);
    const middle = (reference.length - 1) / 2;
    const divisor = relative ? (reference[Math.floor(middle)] + reference[Math.ceil(middle)]) / 2 : 1;
    const samples = rows.flatMap(row => row.samples);
    const lower = samples.reduce((bound, value) => Math.min(bound, value), Infinity);
    const upper = samples.reduce((bound, value) => Math.max(bound, value), 0);
    const axis = relative ? "× median of " + baseline : data.unit;
    const textStyle = {fontFamily: theme.fontFamily, fontSize: theme.fontSize, color: theme.foreground};
    const axisStyle = {axisLabel: {color: theme.muted}, nameTextStyle: {color: theme.foreground},
        splitLine: {lineStyle: {color: theme.border}}};
    return {
        animation: false, backgroundColor: theme.background, textStyle, aria: {enabled: true},
        title: {text: data.title, left: "center", textStyle},
        legend: {type: staticPreview ? "plain" : "scroll", top: 32, textStyle, pageTextStyle: textStyle,
            pageIconColor: theme.foreground, width: "92%"},
        tooltip: {trigger: "item", renderMode: "richText", valueFormatter: value => Number(value.toPrecision(5)).toString()},
        grid: {top: 83, bottom: staticPreview ? 68 : 104, left: 82, right: 32},
        xAxis: {...axisStyle, type: log ? "log" : "value", scale: true, nameLocation: "middle", nameGap: 32,
            name: axis + (log ? " (log scale)" : "")},
        yAxis: {...axisStyle, type: "value", min: 0, max: 1, name: "Fraction of observations", nameLocation: "middle", nameGap: 53,
            axisLabel: {...axisStyle.axisLabel, formatter: value => Math.round(value * 100) + "%"}},
        dataZoom: staticPreview ? [] : [{type: "inside"}, {type: "slider", bottom: 12, textStyle}],
        series: rows.map(row => {
            const index = data.series.indexOf(row);
            const color = colors[index];
            return {name: row.name, type: "line", step: "end", showSymbol: false, itemStyle: {color},
                lineStyle: {color, width: 2, type: ["solid", "dashed", "dotted"][index % 3]},
                emphasis: {focus: "series"}, data: empiricalCdf(row.samples, divisor, lower, upper)};
        }),
    };
}

module.exports = {validateDistribution, empiricalCdf, distributionOption};
