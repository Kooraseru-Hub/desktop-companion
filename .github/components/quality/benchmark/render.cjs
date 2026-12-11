"use strict";

const fs = require("node:fs");
const path = require("node:path");
const echarts = require("echarts");
const { read } = require("./result.cjs");
const extra = require("./render-extra.cjs");

const LABELS = { base: "Base", head: "Candidate" };

function option({ result, metricNames, sides }, theme, columns, width) {
    const { gap, panelHeight, fontFamily, fontSize, foreground, muted, border, background } = theme;
    const panelWidth = (width - gap * (columns + 1)) / columns;
    const textStyle = { fontFamily, fontSize, color: foreground };
    const labels = sides.map(side => result.scope === "source" ? "Source" : LABELS[side]);
    const charts = { title: [], grid: [], xAxis: [], yAxis: [], series: [] };
    for (const [index, metric] of metricNames.entries()) {
        const row = Math.floor(index / columns);
        const inRow = Math.min(columns, metricNames.length - row * columns);
        const left = (width - inRow * panelWidth - (inRow - 1) * gap) / 2 + (index % columns) * (panelWidth + gap);
        const top = 42 + row * panelHeight;
        charts.title.push({ text: metric, left, top, textStyle: { ...textStyle, fontSize: fontSize + 2 } });
        charts.grid.push({ left: left + 2, top: top + 43, width: panelWidth - 4, height: panelHeight - 60 });
        charts.xAxis.push({ gridIndex: index, type: "category",
            data: result.trials.map(trial => "Trial " + trial.trial), axisLabel: { ...textStyle, color: muted } });
        charts.yAxis.push({ gridIndex: index, type: "value", splitNumber: 4,
            axisLabel: { ...textStyle, color: muted }, splitLine: { lineStyle: { color: border } } });
        for (const [sideIndex, side] of sides.entries()) {
            const color = theme[side === "base" ? "base" : "candidate"];
            charts.series.push({
                name: labels[sideIndex], type: "bar", xAxisIndex: index, yAxisIndex: index,
                barMaxWidth: 48,
                data: result.trials.map(({ samples }) => samples.find(sample => sample.side === side).metrics[metric]),
                label: { show: panelWidth >= 550, position: "top", ...textStyle, fontSize: fontSize - 2,
                    formatter: ({ value }) => Number(value.toPrecision(3)).toString() },
                itemStyle: { color, ...(side === "head" && sides.length > 1 ? {
                    decal: { symbol: "rect", dashArrayX: [1, 0], dashArrayY: [2, 4], rotation: 0.65, color: background }
                } : {}) },
            });
        }
    }
    return { ...charts, animation: false, backgroundColor: background, textStyle,
        aria: { enabled: true },
        legend: { data: labels, top: 4, textStyle, selectedMode: true },
        tooltip: { trigger: "axis", renderMode: "richText" } };
}

const html = value => String(value).replace(/[&<>"']/g, c =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const json = value => JSON.stringify(value).replaceAll("<", "\\u003c");

function render(directory, theme, layout) {
    const data = read(path.join(directory, "result.json"));
    const { result, metricNames, sides } = data;
    const columns = layout === "grid" ? Math.min(2, metricNames.length) : 1;
    if (!["grid", "full"].includes(layout)) throw Error("Expected benchmark layout grid or full");
    const height = count => Math.ceil(metricNames.length / count) * theme.panelHeight + 50;
    const chart = echarts.init(null, null, { renderer: "svg", ssr: true, width: theme.width, height: height(columns) });
    chart.setOption(option(data, theme, columns, theme.width));
    fs.writeFileSync(path.join(directory, "comparison.svg"), chart.renderToSVGString());
    chart.dispose();

    const rows = result.trials.flatMap(({ trial, samples }) => samples.map(({ side, metrics }) =>
        "<tr><td>" + trial + "</td><td>" + html(result.scope === "source" ? "Source" : LABELS[side]) + "</td>" +
        metricNames.map(metric => "<td>" + metrics[metric] + "</td>").join("") + "</tr>")).join("");
    const title = result.scope === "pr" ? "Paired benchmark results" : "Source benchmark results";
    const revision = result.scope === "pr" ? "Base " + result.base + " · Candidate " + result.head : "Source " + result.head;
    const report = `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>${title}</title>
<style>
body { margin: 24px auto; width: min(calc(100% - 32px), ${theme.width}px); font: ${theme.fontSize}px ${theme.fontFamily}; background: ${theme.background}; color: ${theme.foreground}; }
a { color: ${theme.base}; }
th,td { padding: 6px 10px; text-align: left; border-bottom: 1px solid ${theme.border}; }
p { overflow-wrap: anywhere; }
</style>
<h1>${title}</h1>
<p>${html(result.engine)} · Run ${result.run} · Attempt ${result.attempt}${result.verdict ? " · " + html(result.verdict.state) : ""}</p>
<p>${html(revision)}</p>
<p><a href="result.json" download>Raw measurements</a> · <a href="comparison.svg" download>SVG chart</a></p>
<script src="echarts.min.js"></script>
<div id="chart"></div>
${extra.render(directory, theme)}
<h2>Samples</h2>
<table><thead><tr><th scope="col">Trial</th><th scope="col">Revision</th>${metricNames.map(name => "<th scope=col>" + html(name) + "</th>").join("")}</tr></thead><tbody>${rows}</tbody></table>
<script>
const LABELS = ${json(LABELS)};
const option = ${option.toString()};
const data = ${json(data)};
const theme = ${json(theme)};
const container = document.getElementById("chart");
const chart = echarts.init(container, null, { renderer: "svg", height: 1 });
function resize() {
    const columns = container.clientWidth < 680 ? 1 : ${columns};
    const height = Math.ceil(data.metricNames.length / columns) * theme.panelHeight + 50;
    chart.resize({ height });
    chart.setOption(option(data, theme, columns, container.clientWidth), true);
}
resize();
window.addEventListener("resize", resize);
</script></html>`;
    fs.writeFileSync(path.join(directory, "report.html"), report);
    fs.copyFileSync(require.resolve("echarts/dist/echarts.min.js"), path.join(directory, "echarts.min.js"));
    for (const name of ["LICENSE", "NOTICE"]) {
        const file = path.join(path.dirname(require.resolve("echarts/package.json")), name);
        if (fs.existsSync(file)) fs.copyFileSync(file, path.join(directory, "ECharts-" + name));
    }
}

if (require.main === module) {
    const [, , directory, themeFile, layout = "full"] = process.argv;
    render(directory, JSON.parse(fs.readFileSync(themeFile, "utf8")), layout);
}
module.exports = { option, render };
