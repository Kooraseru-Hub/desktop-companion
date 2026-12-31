"use strict";
const {configEntry,entry}=require("../../quality/setup/config-path.cjs");
const {validate,recordNames}=require("../../quality/setup/publicationConfig.cjs");
const fs=require("node:fs"),path=require("node:path");
const {createHash}=require("node:crypto");
const {execFileSync}=require("node:child_process");
const check=(ok,message)=>{if(!ok)throw Error(message);};
const hash=bytes=>createHash("sha256").update(bytes).digest("hex");
const hex=/^[a-f0-9]{64}$/;
const id=/^[a-z][a-z0-9_-]*$/;
const root=path.resolve(__dirname,"../../../..");

function select(target,requested,workspace=root){
 check(["roblox","devforum"].includes(target),"Unknown external target");
 check(!requested||id.test(requested),"Expected a publication record basename");
 const directory=configEntry(workspace,"publishing/"+target,"directory");
 const names=recordNames(directory).filter(name=>!name.endsWith(".seed.json"));
 const records=names.map(file=>{
  const location=entry(workspace,path.relative(workspace,path.join(directory,file)).split(path.sep).join("/"),"file");
  check(fs.lstatSync(location).isFile(),"Expected a regular publication record: "+file);
  return {name:file.slice(0,-5),config:JSON.parse(fs.readFileSync(location,"utf8"))};
 });
 const selected=requested?records.find(r=>r.name===requested):records.filter(r=>r.config.enabled===true);
 const record=Array.isArray(selected)?(selected.length===1?selected[0]:null):selected;
 check(record&&record.config.enabled===true,"Select exactly one enabled "+target+" record (set record to its filename without .json)");
 return record;
}
function trusted(env){
 check(env.GITHUB_ACTIONS==="true"&&env.ACT!=="true"&&env.GITHUB_EVENT_NAME==="workflow_dispatch"&&env.CI_DEFAULT_BRANCH&&env.GITHUB_REF==="refs/heads/"+env.CI_DEFAULT_BRANCH&&/^[a-f0-9]{40}$/.test(env.GITHUB_SHA),"Live publication requires a trusted default-branch dispatch");
}
function current(env){
 trusted(env);
 check(/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(env.GITHUB_REPOSITORY)&&env.GH_TOKEN,"Missing repository read credential");
 const ref=execFileSync("gh",["api","repos/"+env.GITHUB_REPOSITORY+"/git/ref/heads/"+encodeURIComponent(env.CI_DEFAULT_BRANCH),"--jq",".object.sha"],{encoding:"utf8",timeout:30000,env}).trim();
 check(ref===env.GITHUB_SHA,"Default branch advanced; dispatch publication from its current head");
}
async function updateModel(journal,publisher,bytes,config,context,key){
 const plan=publisher.inspect(bytes,config.assetId,config.name);
 check(key&&!/[\r\n]/.test(key),"Missing Roblox organization API key");
 check(config.mode==="publish","Enable publish mode in the selected model record");
 // A new repository has no legacy state. Existing journals are never replaced.
 if(!await journal.latest())await journal.initialize({},null);
 const state=journal.file("roblox/assets/"+config.assetId+".json");
 const previous=await state.read();
 if(previous){
  const r=previous.record;
  check(r.version===1&&r.assetId===config.assetId&&r.expectedName===config.name,"Existing model receipt identity or format differs; reconcile state");
  check(r.status==="verified","Unresolved model reservation; inspect Roblox and reconcile the journal before retrying");
  if(r.sha256===plan.sha256)return {outcome:"unchanged-receipt",receipt:r};
 }
 const reservation={version:1,...plan,status:"pending",commit:context.commit,run:context.run};
 let saved=await state.write(reservation,previous?.sha??null);
 const result=await publisher.publish(bytes,{assetId:config.assetId,expectedName:config.name,key,confirm:true,onOperation:async operation=>{
  saved=await state.write({...reservation,...operation},saved.sha);
 }});
 const verified={...reservation,...result,status:"verified"};
 await state.write(verified,saved.sha);
 return {outcome:"verified",receipt:verified};
}
async function main(env=process.env){
 validate(root,false);
 const target=env.EXTERNAL_TARGET,mode=env.EXTERNAL_MODE,record=select(target,env.EXTERNAL_RECORD);
 check(["rehearse","publish"].includes(mode),"Invalid publication mode");
 if(mode==="publish")current(env);
 const sha=env.GITHUB_SHA||execFileSync("git",["rev-parse","HEAD"],{encoding:"utf8"}).trim();
 const config=record.config,packages=path.join(root,"dependencies/managed/packages/ci-packages");
 fs.mkdirSync(path.join(root,"build/external"),{recursive:true});
 let result;
 if(target==="roblox"){
  const {readTree,encode}=require(path.join(packages,"roblox/model.cjs"));
  const publisher=require(path.join(packages,"roblox/publish.cjs"));
  const model=encode(readTree(sha,config.source,config.name));
  check(model.length<=20*1024*1024,"Model exceeds supported upload size");
  fs.writeFileSync(path.join(root,"build/external/model.rbxm"),model);
  if(mode==="rehearse"){
   if(config.assetId!==null)publisher.inspect(model,config.assetId,config.name);
   result={outcome:"rehearsal",record:record.name,commit:sha,assetId:config.assetId,sha256:hash(model),bytes:model.length};
  }else{
   check(config.assetId&&config.mode==="publish","Adopt an existing model asset ID and select publish mode");
   const {withJournal}=require(path.join(packages,"storage/journal.cjs"));
   result=await withJournal(env.GITHUB_REPOSITORY,j=>updateModel(j,publisher,model,config,{commit:sha,run:env.GITHUB_RUN_ID},env.ROBLOX_API_KEY),env);
  }
 }else{
  check(config.destination,"Configure an existing public DevForum first post");
  const raw=fs.readFileSync(path.join(root,config.content,"topic.md"),"utf8");
  const {createPublisher,rawImages,digest}=require(path.join(packages,"devforum/post.cjs"));
  rawImages(raw);
  const publisher=createPublisher(config,env.DEVFORUM_USER_API_KEY,env.DEVFORUM_USER_API_CLIENT_ID);
  if(mode==="rehearse"){
   const existing=await publisher.inspect();
   result={outcome:"rehearsal",record:record.name,commit:sha,candidateDigest:digest(raw),snapshot:existing.digest};
  }else{
   check(hex.test(env.EXTERNAL_SNAPSHOT||""),"Approve the exact snapshot from a DevForum rehearsal");
   check(env.DEVFORUM_USER_API_KEY&&env.DEVFORUM_USER_API_CLIENT_ID,"Missing DevForum organization credentials");
   const existing=await publisher.prepare();
   check(existing.digest===env.EXTERNAL_SNAPSHOT,"DevForum post changed since rehearsal; review a fresh snapshot");
   result={outcome:"verified",record:record.name,commit:sha,...await publisher.publish(raw,existing.digest)};
  }
 }
 fs.writeFileSync(path.join(root,"build/external/result.json"),JSON.stringify(result,null,2)+"\n");
 console.log(JSON.stringify(result));
}
if(require.main===module)main().catch(error=>{console.error(error.message);process.exitCode=1;});
module.exports={select,trusted,updateModel};
