"use strict";
const test=require("node:test"),assert=require("node:assert/strict");
const {sync:send}=require("./summary.cjs");
const theme=require("../../../../tests/ci/fixtures/badge-theme.json");
const sync=(context,request)=>send({...context,theme},request);
const repository="owner/repo",sha="a".repeat(40),pr="42",marker="<!-- template-ci:documentation-preview:v1 -->";
function fixture(){
 const comments=[],writes=[];
 const request=async(method,url,body)=>{
  if(method==="GET"&&url.includes("/pulls/"))return {state:"open",head:{sha},base:{repo:{full_name:repository}}};
  if(method==="GET"&&url.includes("/artifacts"))return [{artifacts:[{name:"documentation",expired:false}]}];
  if(method==="GET"&&url.includes("/actions/runs/"))return [{jobs:[{name:"documentation",conclusion:"failure"},{name:"validate",conclusion:"success"}]}];
  if(method==="GET")return comments;
  writes.push(method);
  if(method==="POST")comments.push({id:2,user:{id:41898282},body:body.body});
  else comments.find(x=>x.id===2).body=body.body;
 };
 return {comments,writes,request};
}
test("one bot comment from intake to validated preview",async()=>{
 const f=fixture(),base={repository,sha,pr};
 await sync({...base,status:"pending"},f.request);
 assert.match(f.comments[0].body,/Pending validation/);
 f.comments[0].body=marker+"\n**Website:** [Open preview](https://pr-42.example.pages.dev/owner/repo/)\n**Revision:** ["+sha.slice(0,12)+"](https://github.com/"+repository+"/commit/"+sha+")";
 await sync({...base,status:"success",run:"123"},f.request);
 assert.match(f.comments[0].body,/Open preview/);
 assert.match(f.comments[0].body,/## Validation/);
 assert.doesNotMatch(f.comments[0].body,/## Benchmarks/);
 assert.doesNotMatch(f.comments[0].body,/^### |gradient=|split=true/m);
 assert.equal((f.comments[0].body.match(/#artifacts/g)||[]).length,1);
 await sync({...base,status:"pending"},f.request);
 assert.deepEqual(f.writes,["POST","PATCH"]);
});
test("never reuse stale preview or change human comment",async()=>{
 const f=fixture();
 f.comments.push({id:1,user:{id:9},body:marker});
 await sync({repository,sha,pr,status:"failure",run:"123"},f.request);
 assert.equal(f.comments[0].body,marker);
 assert.doesNotMatch(f.comments[1].body,/pages\.dev/);
 assert.match(f.comments[1].body,/Address failed checks/);
 assert.match(f.comments[1].body,/Failed jobs: `documentation`/);
});


test("a failed deployment never advertises a previously confirmed preview as current",()=>{
 const {render}=require("./summary.cjs");
 const body=render({repository,sha,status:"success",run:"123",preview:"https://pr-42.example.pages.dev/owner/repo/",previewResult:"failure",theme});
 assert.match(body,/Deployment failed/);
 assert.doesNotMatch(body,/pages\.dev|#artifacts/);
 assert.match(body,/## Required actions/);
});


test("App owns the summary and safely migrates only marked Actions comments",async()=>{
 const appSlug="kooraseru-hub",legacyToken="legacy",readToken="read",writes=[];
 const comments=[
  {id:1,user:{id:41898282},body:marker+"\n**Revision:** ["+sha.slice(0,12)+"](https://github.com/"+repository+"/commit/"+sha+")\n<!-- **CI:** Passed -->"},
  {id:2,user:{login:appSlug+"[bot]",type:"User"},body:marker}
 ];
 const request=async(method,url,body,paginated,token)=>{
  if(method==="GET"&&url.includes("/pulls/"))return {state:"open",head:{sha},base:{repo:{full_name:repository}}};
  if(method==="GET"&&url.includes("/actions/runs/")){assert.equal(token,readToken);return [{jobs:[],artifacts:[]}];}
  if(method==="GET")return comments.slice();
  writes.push([method,token]);
  if(method==="POST"){const result={id:3,user:{login:appSlug+"[bot]",type:"Bot"},body:body.body};comments.push(result);return result;}
  if(method==="DELETE"){assert.match(url,/comments\/1$/);comments.splice(comments.findIndex(c=>c.id===1),1);return null;}
  if(method==="PATCH"){assert.match(url,/comments\/3$/);comments.find(c=>c.id===3).body=body.body;return {};}
  throw Error("Unexpected request");
 };
 const context={repository,sha,pr,appSlug,legacyToken,readToken};
 await sync({...context,status:"pending"},request);
 assert.match(comments.find(c=>c.id===3).body,/CI:\*\* Passed/);
 await sync({...context,status:"success",run:"123"},request);
 await sync({...context,status:"pending"},request);
 assert.deepEqual(writes,[["POST",undefined],["DELETE","legacy"],["PATCH",undefined]]);
 assert.ok(comments.some(c=>c.id===2));
});
