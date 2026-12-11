"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");
const {validateScalar,scalarOption} = require("./scalar.cjs");
const spec = {version:3,kind:"paired-bars",title:"Mixed payload",unit:"ns/op",reference:"Networker",
    panels:[{name:"Encode",rows:[{name:"Warp",value:25,reference:20},{name:"Satset",value:31,reference:40}]}]};

test("absolute bars preserve zero and each experiment's matched reference", () => {
    const data=validateScalar(spec);
    const abs=scalarOption(data,data.panels[0],{});
    assert.equal(abs.xAxis.min,0);
    assert.equal(abs.xAxis.name,"ns/op");
    assert.deepEqual(abs.series.map(row=>row.data),[[20,40],[25,31]]);
    const rel=scalarOption(data,data.panels[0],{},true);
    assert.deepEqual(rel.series.map(row=>row.data),[[1,1],[1.25,0.775]]);
});

test("validate zero, negative and missing matched reference values", () => {
    for (const reference of [0,-1,undefined]) {
        assert.throws(()=>validateScalar({...spec,panels:[{name:"Encode",rows:[{name:"Warp",value:25,reference}]}]}),
            /Invalid paired benchmark/);
    }
});
