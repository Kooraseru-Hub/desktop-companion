"use strict";
const {configEntry,entry}=require("../setup/config-path.cjs");
const {validate,recordNames}=require("../setup/publicationConfig.cjs");
const fs=require("node:fs"),path=require("node:path"),assert=require("node:assert/strict");
const {execFileSync}=require("node:child_process");
const packages=path.resolve("dependencies/managed/packages/ci-packages");
const run=(file,args)=>execFileSync(process.execPath,[file,...args],{encoding:"utf8",stdio:["ignore","pipe","inherit"],timeout:120000,env:{PATH:process.env.PATH,HOME:process.env.HOME,GITHUB_REPOSITORY:process.env.GITHUB_REPOSITORY}});
// The same publisher commands used in production, without --publish.
if(process.env.CI_DOCUMENTATION!=="false")
 assert.ok(fs.statSync("build/rehearsal/pages/index.html").size>0,"Missing staged Pages index");
if(process.env.CI_RELEASES!=="false")
 console.log(run(path.join(packages,"releases/publish.mjs"),["--index","build/github/releases/index.json","--repository",process.env.GITHUB_REPOSITORY]));
if(process.env.CI_BRANCHES!=="false")
 console.log(run(path.join(packages,"repository/branches.mjs"),["--directory","build/github/branches","--repository",process.env.GITHUB_REPOSITORY,"--default-branch",process.env.GITHUB_BASE_REF||"source"]));
validate(process.cwd(),false);
for(const target of ["roblox","devforum"]){
 const directory=configEntry(process.cwd(),"publishing/"+target,"directory",true);
 if(!directory)continue;
 for(const name of recordNames(directory).filter(name=>!name.endsWith(".seed.json"))){
  const config=JSON.parse(fs.readFileSync(entry(process.cwd(),path.relative(process.cwd(),path.join(directory,name)).split(path.sep).join("/"),"file"),"utf8"));
  if(!config.enabled)continue;
  if(target==="roblox"){
   const {readTree,encode}=require(path.join(packages,"roblox/model.cjs"));
   const {inspect}=require(path.join(packages,"roblox/publish.cjs"));
   const sha=execFileSync("git",["rev-parse","HEAD"],{encoding:"utf8"}).trim();
   const bytes=encode(readTree(sha,config.source,config.name));
   assert.ok(bytes.length>0&&bytes.length<=20*1024*1024,"Invalid Roblox model size");
   if(config.assetId!==null)inspect(bytes,config.assetId,config.name);
  }else{
   const {rawImages}=require(path.join(packages,"devforum/post.cjs"));
   rawImages(fs.readFileSync(path.join(config.content,"topic.md"),"utf8"));
  }
  console.log("Rehearsed "+target+"/"+name);
 }
}
console.log("Publication artifacts and offline adapters verified; no external writes attempted");
