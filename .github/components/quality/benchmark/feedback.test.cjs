"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");
const {current} = require("./feedback.cjs");

test("trusted benchmark feedback binds to the live accepted branch", () => {
    const context = {base:"a".repeat(40), head:"b".repeat(40), repository:"owner/repo"};
    const repo = {full_name:context.repository};
    const pull = {state:"open", draft:false, base:{sha:"c".repeat(40),ref:"source",repo},
        head:{sha:context.head,repo}};
    const live = {object:{sha:context.base}};
    assert.equal(current(pull,live,context,"source"),true);
    assert.equal(current(pull,{object:{sha:pull.base.sha}},context,"source"),false);
    assert.equal(current({...pull,draft:true},live,context,"source"),false);
});
