"use strict";
const test=require("node:test"),assert=require("node:assert/strict");
const {reviewBase}=require("./review.cjs");
const {commentsFor,submitComments,reconcile,deleteComment,owned}=require("./publish.cjs");
const Live=require("./live-findings.cjs");
const file="source/Example.luau",files=[{filename:file,patch:"@@ -2,3 +2,4 @@\n context\n-old\n+new\n+extra\n context"}];
const finding={file,line:3,source:"Luau",severity:"error",message:"Invalid type"};
test("whole-tree findings use native line or file threads and retain unchanged-file findings in CI",()=>{
    const other={...finding,file:"source/Unchanged.luau",line:91};
    const result=Live.split([finding,finding,{...finding,line:2},other,{...finding,line:99},{...finding,fixture:true},{...finding,infrastructure:true},{...finding,file:"../private"}],files);
    assert.equal(result.inline.size,3);assert.equal(result.outside.length,1);
    assert.equal(result.outside[0].path,other.file);
    const fileThread=[...result.inline.values()].find(item=>item.subject_type==="file");
    assert.equal(fileThread.path,file);assert.match(fileThread.body,/Line 99: Luau/);
    assert.equal(fileThread.line,undefined);assert.equal(fileThread.side,undefined);
    const grouped=Live.split([{...finding,line:99},{...finding,line:100}],files);
    assert.equal(grouped.inline.size,1);
    assert.match([...grouped.inline.values()][0].body,/Line 100:/);
});
test("stale and resolved bot-only findings are deleted, human discussions preserved",()=>{
    const desired=commentsFor([finding],files),item=[...desired.values()][0];
    const thread=(id,overrides={})=>({id,path:file,line:3,diffSide:"RIGHT",isOutdated:false,isResolved:false,
      comments:{totalCount:1,nodes:[{body:item.body,author:{__typename:"Bot",login:"example-hub"}}]},...overrides});
    const existing=[thread("current"),thread("duplicate"),thread("outdated",{isOutdated:true,line:null}),
      thread("resolved",{isResolved:true}),thread("human",{comments:{totalCount:1,nodes:[{body:item.body,author:{__typename:"User",login:"example-hub"}}]}}),
      thread("discussion",{line:4,comments:{totalCount:2,nodes:[{body:item.body,author:{__typename:"Bot",login:"example-hub"}}]}})];
    assert.deepEqual(reconcile(desired,existing,true,files,"example-hub"),{comments:[],remove:["duplicate","outdated","resolved"]});
    assert.deepEqual(reconcile(desired,existing,false,files,"example-hub").remove,[]);
    assert.equal(reconcile(desired,[thread("closed",{isResolved:true})],true,files,"example-hub").comments.length,1);
    assert.equal(owned(existing[4],"example-hub"),false);
});
test("file threads are reconciled natively and resolved findings remain actionable",()=>{
    const desired=commentsFor([{...finding,line:99}],files),item=[...desired.values()][0];
    const thread={id:"file",path:file,line:null,subjectType:"FILE",isOutdated:false,isResolved:false,
      comments:{totalCount:1,nodes:[{body:item.body,author:{__typename:"Bot",login:"example-hub"}}]}};
    assert.deepEqual(reconcile(desired,[thread],true,files,"example-hub"),{comments:[],remove:[]});
    const human={...thread,isResolved:true,comments:{...thread.comments,totalCount:2}};
    assert.deepEqual(reconcile(desired,[human],true,files,"example-hub"),{comments:[item],remove:[]});
});
test("rolling pages remove fixed findings and duplicate pages without touching other comments",()=>{
    const bot=(id,slot,body="old")=>({id,user:{type:"Bot",login:"example-hub[bot]"},body:"<!-- template-live-review:v1:"+slot+" -->\n"+body});
    const existing=[bot(1,0),bot(2,1),bot(3,0),{...bot(4,0),user:{type:"User",login:"example-hub[bot]"}}];
    const desired=["<!-- template-live-review:v1:0 -->\nnew"];
    assert.deepEqual(Live.pagePlan(desired,existing,"example-hub"),{write:[{id:1,body:desired[0]}],remove:[2,3]});
    assert.deepEqual(Live.pagePlan([],existing,"example-hub").remove,[1,2,3]);
});
test("review deletions are explicit and not retried blindly",()=>{
    const calls=[];deleteComment("repos/owner/repo/pulls/comments",123,"token",(...args)=>calls.push(args));
    assert.deepEqual(calls,[[["api","--method","DELETE","repos/owner/repo/pulls/comments/123"],undefined,"token"]]);
    assert.throws(()=>deleteComment("endpoint",0,"token",()=>{}),/Invalid/);
    let count=0;assert.throws(()=>deleteComment("endpoint",1,"token",()=>{count++;throw Error("HTTP 503")}),/503/);assert.equal(count,1);
});
test("findings are posted as individual native comments without a review summary",()=>{
    const sha="a".repeat(40),comments=[{path:file,line:3,side:"RIGHT",body:"line finding"},{path:file,subject_type:"file",body:"file finding"}],posted=[];
    submitComments(comments,()=>true,sha,payload=>posted.push(payload));
    assert.deepEqual(posted,comments.map(comment=>({...comment,commit_id:sha})));
    assert.ok(posted.every(payload=>!Object.hasOwn(payload,"event")&&!Object.hasOwn(payload,"comments")));
    const stale=[];submitComments(comments,()=>stale.length===0,sha,payload=>stale.push(payload));assert.equal(stale.length,1);
    const empty=[];submitComments([],()=>true,sha,payload=>empty.push(payload));assert.deepEqual(empty,[]);
    assert.equal(reviewBase({CI_ORIGIN_EVENT:"pull_request",CI_DEFAULT_BRANCH:"source"}),"source");
    assert.throws(()=>reviewBase({CI_ORIGIN_EVENT:"pull_request"}),/missing its default branch/);
});

test("new head replaces old bot-only threads before republishing; reruns reuse current threads",()=>{
    const desired=commentsFor([finding],files),item=[...desired.values()][0];
    const sha="a".repeat(40),old="b".repeat(40);
    const thread=(id,oid,totalCount=1)=>({id,path:file,line:3,diffSide:"RIGHT",isOutdated:false,isResolved:false,
      comments:{totalCount,nodes:[{body:item.body,originalCommit:{oid},author:{__typename:"Bot",login:"example-hub"}}]}});
    assert.deepEqual(reconcile(desired,[thread("old",old),thread("human",old,2)],true,files,"example-hub",sha),{comments:[item],remove:["old"]});
    assert.deepEqual(reconcile(desired,[thread("old",old),thread("current",sha)],true,files,"example-hub",sha),{comments:[],remove:["old"]});
    assert.deepEqual(reconcile(desired,[thread("old",old)],false,files,"example-hub",sha).remove,[]);
});
