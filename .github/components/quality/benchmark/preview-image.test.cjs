"use strict";

const assert=require("node:assert/strict");
const fs=require("node:fs/promises");
const path=require("node:path");
const test=require("node:test");
const {publishValidated}=require("./preview-image.cjs");

const context={repository:"Example/Repo",repositoryId:"77",pr:"49",head:"a".repeat(40),run:"84",attempt:"1"};
const image='<svg width="10"></svg>';
const prefix="https://r77-bench-pr-49.sample.pages.dev/Example/Repo/";
const relative=context.head+"/84-1/comparison.svg";

test("publish a validated standalone chart without exposing fixture or evidence",async()=>{
    const sizes=[];
    const url=await publishValidated(context,{"comparison.svg":image},async(alias,dir)=>{
        assert.equal(alias,"r77-bench-pr-49");
        assert.deepEqual((await fs.readdir(dir)).sort(),[context.head,"index.html"].sort());
        assert.deepEqual(await fs.readdir(path.join(dir,context.head,"84-1")),["comparison.svg"]);
        assert.equal(await fs.readFile(path.join(dir,relative),"utf8"),image);
        return prefix;
    },async url=>{
        sizes.push(url);
        return new Response(image,{headers:{"content-type":"image/svg+xml"}});
    });
    assert.equal(url,prefix+relative);
    assert.deepEqual(sizes,[url]);
});

test("reject arbitrary file names, active markup, and unsafe identity before deploy",async()=>{
    const deploy=async()=>assert.fail("invalid input must not deploy");
    await assert.rejects(publishValidated(context,{"comparison.svg":image,"receipt.json":"{}"},deploy),/inventory/);
    await assert.rejects(publishValidated(context,{"comparison.svg":"<svg width=\"10\"><script/></svg>"},deploy),/static/);
    await assert.rejects(publishValidated({...context,head:"../escape"},{"comparison.svg":image},deploy),/inventory/);
});
