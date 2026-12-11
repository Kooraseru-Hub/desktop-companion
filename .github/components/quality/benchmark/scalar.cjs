"use strict";

const label = value => typeof value === "string" && /^[\p{L}\p{N} ._:/+()%–-]{1,64}$/u.test(value);
const positive = n => typeof n === "number" && Number.isFinite(n) && n > 0;

function validateScalar(spec) {
    const {title, unit, reference, panels} = spec;
    if (spec.version !== 3 || spec.kind !== "paired-bars" || ![title,unit,reference].every(label) ||
        !Array.isArray(panels) || panels.length < 1 || panels.length > 4 ||
        panels.some(panel => !label(panel?.name) || !Array.isArray(panel.rows) ||
            panel.rows.length < 1 || panel.rows.length > 24 ||
            new Set(panel.rows.map(row=>row?.name)).size !== panel.rows.length ||
            panel.rows.some(row=> !label(row?.name) || !positive(row.value) || !positive(row.reference) ||
                !positive(row.value / row.reference)))) {
        throw Error("Invalid paired benchmark bar chart");
    }
    return {title, unit, reference, panels};
}

function scalarHeight(panel) {
    return 120 + panel.rows.length * 35;
}

function scalarOption(data, panel, theme, relative = false) {
    const foreground = {fontFamily: theme.fontFamily, fontSize: theme.fontSize, color: theme.foreground};
    const axes = {axisLabel: {color: theme.muted}, nameTextStyle: {color: theme.foreground}};
    const labels = panel.rows.map(row => row.name);
    return {animation:false,backgroundColor:theme.background,textStyle:foreground,aria:{enabled:true},
        title:{text:data.title + " / " + panel.name,left:"center",textStyle:foreground},
        legend:{top:35,textStyle:foreground},
        tooltip:{trigger:"axis",renderMode:"richText",valueFormatter:value=>Number(value.toPrecision(4)).toString()},
        grid:{top:75,bottom:57,left:155,right:28},
        xAxis:{...axes,type:"value",min:0,name:relative?"× paired reference":data.unit,nameGap:28,nameLocation:"middle",
            splitLine:{lineStyle:{color:theme.border}}},
        yAxis:{...axes,type:"category",inverse:true,data:labels,axisLabel:{...axes.axisLabel,overflow:"truncate",width:140}},
        series:[{name:data.reference,type:"bar",barMaxWidth:12,itemStyle:{color:theme.base,
            decal:{symbol:"rect",dashArrayX:[1,0],dashArrayY:[2,2],color:theme.background}},
            data:panel.rows.map(row=>relative?1:row.reference)},
        {name:"Compared library",type:"bar",barMaxWidth:12,itemStyle:{color:theme.candidate},
            data:panel.rows.map(row=>relative?row.value/row.reference:row.value)}],
    };
}

module.exports = {validateScalar, scalarOption, scalarHeight};
