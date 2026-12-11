"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const {select,trusted,updateModel}=require("./external.cjs");
test("external records are opt-in and selected by validated identity",t=>{
 const root=fs.mkdtempSync(path.join(os.tmpdir(),"publication-records-"));t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
 const dir=path.join(root,"config/publishing/roblox");fs.mkdirSync(dir,{recursive:true});
 const write=(name,enabled)=>fs.writeFileSync(path.join(dir,name+".json"),JSON.stringify({enabled}));
 write("example",false);assert.throws(()=>select("roblox","",root),/enabled/);
 write("library",true);assert.equal(select("roblox","",root).name,"library");
 assert.throws(()=>select("roblox","../library",root),/basename/);
 write("another",true);assert.throws(()=>select("roblox","",root),/exactly one/);
 assert.equal(select("roblox","library",root).name,"library");
});
test("only protected default-branch manual dispatch can publish",()=>{
 const env={GITHUB_ACTIONS:"true",GITHUB_EVENT_NAME:"workflow_dispatch",GITHUB_REF:"refs/heads/source",CI_DEFAULT_BRANCH:"source",GITHUB_SHA:"a".repeat(40)};
 trusted(env);for(const change of [{GITHUB_EVENT_NAME:"pull_request"},{GITHUB_REF:"refs/heads/other"},{ACT:"true"}])assert.throws(()=>trusted({...env,...change}),/trusted/);
});
function fixture(){
 let saved=null,init=false,calls=0;
 const journal={latest:async()=>init?{}:null,initialize:async()=>{init=true;},file:()=>({read:async()=>saved,write:async(record,expected)=>{assert.equal(expected,saved?.sha??null);saved={record,sha:String(Number(saved?.sha||0)+1)};return saved;}})};
 const publisher={inspect:()=>({assetId:"42",expectedName:"Library",sha256:"a".repeat(64)}),publish:async(_,{onOperation})=>{calls++;await onOperation({operation:"operations/fixture",previousRevision:"1"});return {revision:"2",operation:"operations/fixture"};}};
 const config={mode:"publish",assetId:"42",name:"Library"},context={commit:"b".repeat(40),run:"123"};
 return {journal,publisher,config,context,get saved(){return saved},get calls(){return calls}};
}
test("verified model content is not uploaded twice",async()=>{
 const f=fixture();const args=[f.journal,f.publisher,Buffer.alloc(0),f.config,f.context,"key"];
 assert.equal((await updateModel(...args)).outcome,"verified");
 assert.equal(f.saved.record.status,"verified");
 assert.equal((await updateModel(...args)).outcome,"unchanged-receipt");assert.equal(f.calls,1);
});
test("an ambiguous model write retains a durable reservation and stops subsequent uploads",async()=>{
 const f=fixture();f.publisher.publish=async()=>{throw Error("lost response");};
 const args=[f.journal,f.publisher,Buffer.alloc(0),f.config,f.context,"key"];
 await assert.rejects(updateModel(...args),/lost response/);assert.equal(f.saved.record.status,"pending");
 await assert.rejects(updateModel(...args),/Unresolved model reservation/);
});
