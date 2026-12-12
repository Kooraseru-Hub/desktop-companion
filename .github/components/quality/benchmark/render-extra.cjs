"use strict";

const fs = require("node:fs");
const path = require("node:path");
const echarts = require("echarts");
const {validateScalar, scalarOption, scalarHeight} = require("./scalar.cjs");
const {validateDistribution, empiricalCdf, distributionOption} = require("./distribution.cjs");

const label = value => typeof value === "string" && /^[\p{L}\p{N} ._:/+×()%–-]{1,45}$/u.test(value);

function validate(spec) {
    const {version, categories, series, panels, seriesColors} = spec ?? {};
    if (version !== 1 || !Array.isArray(categories) || categories.length < 1 || categories.length > 8 ||
        !categories.every(label) || new Set(categories).size !== categories.length ||
        !Array.isArray(series) || series.length < 2 || series.length > 32 || !series.every(label) ||
        new Set(series).size !== series.length ||
        (seriesColors !== undefined && (!Array.isArray(seriesColors) || seriesColors.length !== series.length ||
            seriesColors.some(color => color !== null && (typeof color !== "string" || !/^#[a-f0-9]{6}$/i.test(color))))) ||
        !Array.isArray(panels) || panels.length < 1 || panels.length > 2 ||
        panels.some(panel => !label(panel?.title) || !Array.isArray(panel.values) || panel.values.length !== series.length ||
            panel.values.some(row => !Array.isArray(row) || row.length !== categories.length ||
                row.some(n => typeof n !== "number" || !Number.isFinite(n) || n <= 0)))) {
        throw Error("Invalid additional benchmark chart");
    }
    return {categories, series, panels, seriesColors};
}

function seriesPalette(data, theme) {
    const equation = theme.seriesPalette;
    const reference = theme.candidate.toLowerCase();
    const used = new Set([reference]);
    const colors = [reference, ...data.series.slice(1).map((_, index) => {
        const preferred = data.seriesColors?.[index + 1]?.toLowerCase();
        if (!preferred || used.has(preferred)) return null;
        used.add(preferred);
        return preferred;
    })];
    const {hueStart, hueStep, saturation, lightness} = equation;
    let offset = 0;
    return colors.map(color => {
        if (color) return color;
        for (; offset < 360; offset++) {
            const hue = (hueStart + offset * hueStep) % 360;
            const l = lightness[offset % lightness.length] / 100;
            const a = (saturation / 100) * Math.min(l, 1 - l);
            const rgb = [0,8,4].map(n => {
                const k = (n + hue / 30) % 12;
                const channel = l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
                return Math.round(255 * channel).toString(16).padStart(2, "0");
            });
            const generated = "#" + rgb.join("");
            if (!used.has(generated)) {
                offset++;
                used.add(generated);
                return generated;
            }
        }
        throw Error("Benchmark color equation exhausted");
    });
}

function legendHeight(series, width, fontSize) {
    let rows = 1, rowWidth = 0;
    for (const name of series) {
        const item = Math.min(width, 44 + name.length * fontSize * 0.65);
        if (rowWidth + item > width && rowWidth > 0) {
            rows++;
            rowWidth = 0;
        }
        rowWidth += item;
    }
    return rows * (fontSize + 12) + 24;
}

function option(data, theme, width) {
    const textStyle = {fontFamily: theme.fontFamily, fontSize: theme.fontSize, color: theme.foreground};
    const chart = {title: [], grid: [], xAxis: [], yAxis: [], series: []};
    const colors = seriesPalette(data, theme);
    const above = legendHeight(data.series, width, theme.fontSize);
    data.panels.forEach((panel, i) => {
        const top = above + i * theme.panelHeight;
        chart.title.push({text: panel.title, left: "center", top, textStyle});
        chart.grid.push({left: 58, right: theme.gap, top: top + 37, height: theme.panelHeight - 104});
        chart.xAxis.push({gridIndex: i, type: "category", data: data.categories,
            axisLabel: {...textStyle, interval: 0, rotate: width < 720 ? 25 : 0}});
        chart.yAxis.push({gridIndex: i, type: "value", min: 0, splitNumber: 4,
            axisLabel: {...textStyle, color: theme.muted, formatter: "{value}×"},
            splitLine: {lineStyle: {color: theme.border}}});
        data.series.forEach((name, index) => {
            chart.series.push({type: "bar", name, xAxisIndex: i, yAxisIndex: i, data: panel.values[index],
                barMaxWidth: 32,
                itemStyle: {color: colors[index], ...(index ? {decal: {symbol: index % 2 ? "rect" : "circle",
                    dashArrayX: index % 2 ? [1,0] : [3,3], dashArrayY: [2,3 + index % 4],
                    rotation: (index % 5) * Math.PI / 5, color: theme.background}} : {})},
                label: {show: width >= 800 && data.series.length <= 8, position: "top", color: theme.foreground, fontSize: theme.fontSize - 2,
                    formatter: ({value}) => Number(value.toFixed(2)) + "×"}});
        });
    });
    return {...chart, animation: false, backgroundColor: theme.background, textStyle, aria: {enabled: true},
        legend: {data: data.series, top: 8, textStyle}, tooltip: {trigger: "axis", renderMode: "richText"}};
}

const safeJson = value => JSON.stringify(value).replaceAll("<", "\\u003c");

function renderDistribution(directory, spec, theme) {
    const data = validateDistribution(spec);
    const colors = seriesPalette({series: data.series.map(row => row.name)}, theme);
    const height = Math.max(theme.panelHeight, 360);
    const chart = echarts.init(null, null, {renderer: "svg", ssr: true, width: theme.width, height});
    try {
        chart.setOption(distributionOption(data, theme, colors, {staticPreview: true}));
        fs.writeFileSync(path.join(directory, "comparison-extra.svg"), chart.renderToSVGString());
    } finally {
        chart.dispose();
    }
    return `<h2>Empirical cumulative distribution</h2>
<p>Each step shows the fraction of observations at or below that value. Select series in the legend. <a href="comparison-extra.svg" download>Download focused SVG</a>.</p>
<label>Units <select id="distribution-units"><option value="absolute">Absolute</option><option value="relative">Relative to baseline median</option></select></label>
<label>Baseline <select id="distribution-baseline"></select></label>
<label><input type="checkbox" id="distribution-log"> Logarithmic axis</label>
<div id="distribution-chart" style="height:${height + 70}px"></div>
<script>
(() => {
const empiricalCdf = ${empiricalCdf.toString()};
const distributionOption = ${distributionOption.toString()};
const data = ${safeJson(data)};
const theme = ${safeJson(theme)};
const colors = ${safeJson(colors)};
const units = document.getElementById("distribution-units");
const baseline = document.getElementById("distribution-baseline");
const log = document.getElementById("distribution-log");
const chart = echarts.init(document.getElementById("distribution-chart"), null, {renderer: "svg"});
for (const row of data.series) baseline.add(new Option(row.name, row.name));
baseline.value = data.baseline;
function update() {
    const relative = units.value === "relative";
    baseline.disabled = !relative;
    chart.setOption(distributionOption(data, theme, colors, {relative, log: log.checked, baseline: baseline.value}));
}
for (const control of [units, baseline, log]) control.addEventListener("change", update);
window.addEventListener("resize", () => chart.resize());
update();
})();
</script>`;
}

function renderScalar(directory, spec, theme) {
    const data = validateScalar(spec);
    const focus = data.panels[0];
    const chart = echarts.init(null, null, {renderer:"svg",ssr:true,width:theme.width,height:scalarHeight(focus)});
    try {
        chart.setOption(scalarOption(data,focus,theme));
        fs.writeFileSync(path.join(directory,"comparison-extra.svg"),chart.renderToSVGString());
    } finally {
        chart.dispose();
    }
    return `<h2>Paired workload timings</h2>
<p>Each library shares a row with its measured reference. <a href="comparison-extra.svg" download>Download focused SVG</a>.</p>
<label>Operation <select id="scalar-metric"></select></label>
<label><input type="checkbox" id="scalar-relative"> Relative to paired reference</label>
<div id="scalar-chart"></div>
<script>
(() => {
const scalarHeight = ${scalarHeight.toString()};
const scalarOption = ${scalarOption.toString()};
const data = ${safeJson(data)};
const theme = ${safeJson(theme)};
const metric = document.getElementById("scalar-metric");
const relative = document.getElementById("scalar-relative");
const container = document.getElementById("scalar-chart");
const chart = echarts.init(container,null,{renderer:"svg",height:scalarHeight(data.panels[0])});
for (const [index,panel] of data.panels.entries()) metric.add(new Option(panel.name,String(index)));
function update() {
    const panel = data.panels[Number(metric.value)];
    chart.resize({height:scalarHeight(panel)});
    chart.setOption(scalarOption(data,panel,theme,relative.checked),true);
}
metric.addEventListener("change",update);
relative.addEventListener("change",update);
window.addEventListener("resize",()=>chart.resize());
update();
})();
</script>`;
}

function render(directory, theme) {
    const input = path.join(directory, "comparison-extra.json");
    if (!fs.existsSync(input)) return "";
    const spec = JSON.parse(fs.readFileSync(input,"utf8"));
    if (spec?.version === 2) return renderDistribution(directory, spec, theme);
    if (spec?.version === 3) return renderScalar(directory, spec, theme);
    const data = validate(spec);
    const panelsHeight = data.panels.length * theme.panelHeight;
    const height = panelsHeight + legendHeight(data.series, theme.width, theme.fontSize);
    const chart = echarts.init(null, null, {renderer: "svg", ssr: true, width: theme.width, height});
    try {
        chart.setOption(option(data, theme, theme.width));
        fs.writeFileSync(path.join(directory,"comparison-extra.svg"),chart.renderToSVGString());
    } finally {
        chart.dispose();
    }
    return `<h2>Additional benchmark comparison</h2>
<p>Ratios relative to the matched reference. Lower time is better. <a href="comparison-extra.svg" download>Download SVG</a>.</p>
<div id="extra-chart"></div>
<script>
(() => {
const container = document.getElementById("extra-chart");
const chart = echarts.init(container, null, {renderer: "svg", height: ${height}});
const seriesPalette = ${seriesPalette.toString()};
const legendHeight = ${legendHeight.toString()};
const option = ${option.toString()};
const data = ${safeJson(data)};
const theme = ${safeJson(theme)};
function resize() {
    const width = container.clientWidth;
    chart.resize({width, height: ${panelsHeight} + legendHeight(data.series, width, theme.fontSize)});
    chart.setOption(option(data, theme, width), true);
}
resize();
window.addEventListener("resize",resize);
})();
</script>`;
}

if (require.main === module) {
    const [, , directory, themeFile] = process.argv;
    const theme = JSON.parse(fs.readFileSync(themeFile,"utf8"));
    const fragment = render(directory,theme);
    if (!fragment) throw Error("Expected comparison-extra.json for the standalone chart");
    fs.copyFileSync(require.resolve("echarts/dist/echarts.min.js"),path.join(directory,"echarts.min.js"));
    for (const name of ["LICENSE","NOTICE"]) {
        const file=path.join(path.dirname(require.resolve("echarts/package.json")),name);
        if (fs.existsSync(file)) fs.copyFileSync(file,path.join(directory,"ECharts-"+name));
    }
    const head="<meta charset=utf-8><meta name=viewport content=width=device-width>"+
        "<title>Benchmark comparisons</title>"+
        "<style>body{margin:24px auto;width:min(94%,1200px);font:15px system-ui;background:#0d1117;color:#e6edf3}a{color:#58a6ff}</style>"+
        "<script src=echarts.min.js></script>";
    fs.writeFileSync(path.join(directory,"report.html"),"<!doctype html><html lang=en>"+head+fragment+"</html>");
}

module.exports = {option, render, validate, seriesPalette};
