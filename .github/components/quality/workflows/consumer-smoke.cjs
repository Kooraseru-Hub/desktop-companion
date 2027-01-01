"use strict";
// Exercise real package/branch/release builders in an isolated, hostless Git checkout.
const fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const assert=require("node:assert/strict"),{execFileSync}=require("node:child_process");
const root=path.resolve(__dirname,"../../../..");
const relocated=process.argv.includes("--relocated");
const configRoot=relocated?".github/config":"config";
const configPath=relative=>configRoot+"/"+relative;
const temp=fs.mkdtempSync(path.join(os.tmpdir(),"template-consumer-"));
const fixture=path.join(temp,"workspace");
const {repositoryIdentity}=require("../../governance/branches/build/readmeInventory.cjs");
const owner=repositoryIdentity().split("/")[0];
const repository=owner+"/ci-portability-fixture";
const env={...process.env,GITHUB_REPOSITORY:repository};
function git(cwd,args){return execFileSync("git",args,{cwd,env,encoding:"utf8",timeout:60000});}
function run(command,args){return execFileSync(command,args,{cwd:fixture,env,encoding:"utf8",timeout:240000,stdio:["ignore","pipe","inherit"]});}
function write(relative,value){
 const file=path.join(fixture,relative);
 fs.mkdirSync(path.dirname(file),{recursive:true});
 fs.writeFileSync(file,value);
}
function reset(relative){fs.rmSync(path.join(fixture,relative),{recursive:true,force:true});}
function read(relative){return JSON.parse(fs.readFileSync(path.join(fixture,relative),"utf8"));}
function commit(message) {
 git(fixture,["add","-A"]);
 git(fixture,["-c","user.name=CI fixture","-c","user.email=fixture@example.invalid","-c","commit.gpgsign=false","commit","--no-verify","-m",message]);
}
function relocateConfiguration(){
 const old=path.join(fixture,"config");
 const current=path.join(fixture,configRoot);
 if(fs.existsSync(old))fs.renameSync(old,current);
 const owners={
  pages:"pages/main",
  navigation:"pages/navigation",
  roblox:"roblox/roblox",
  devforum:"devforum/schemas/devforum",
  "devforum-seed":"devforum/schemas/devforum-seed",
 };
 for(const [kind,newName] of Object.entries(owners)){
  const legacy=path.join(fixture,"schemas/publishing",kind+".schema.json");
  const to=configPath("publishing/"+newName+".schema.json");
  if(fs.existsSync(legacy))write(to,fs.readFileSync(legacy));
 }
 for(const [category,file,kind] of [
  ["pages","main.json","pages"],["pages","navigation.json","navigation"],
  ["roblox","example.json","roblox"],["devforum","main.json","devforum"],
 ]){
  const ref=configPath("publishing/"+category+"/"+file);
  if(!fs.existsSync(path.join(fixture,ref)))continue;
  const value=read(ref);
  const schema=configPath("publishing/"+owners[kind]+".schema.json");
  value.$schema=path.posix.relative(path.posix.dirname(ref),schema);
  if(kind==="pages")value.navigation=configPath("publishing/pages/navigation.json");
  write(ref,JSON.stringify(value));
 }
}
function legacyConfiguration(){
 const current=path.join(fixture,".github/config");
 const old=path.join(fixture,"config");
 if(fs.existsSync(old)||!fs.existsSync(current))return;
 fs.renameSync(current,old);
 const owners={
  pages:"pages/main",
  navigation:"pages/navigation",
  roblox:"roblox/roblox",
  devforum:"devforum/schemas/devforum",
  "devforum-seed":"devforum/schemas/devforum-seed",
 };
 for(const [kind,newName] of Object.entries(owners)){
  const from=path.join(old,"publishing/"+newName+".schema.json");
  const to="schemas/publishing/"+kind+".schema.json";
  if(fs.existsSync(from))write(to,fs.readFileSync(from));
 }
 for(const [category,file,kind] of [
  ["pages","main.json","pages"],["pages","navigation.json","navigation"],
  ["roblox","example.json","roblox"],["devforum","main.json","devforum"],
 ]){
  const ref="config/publishing/"+category+"/"+file;
  if(!fs.existsSync(path.join(fixture,ref)))continue;
  const value=read(ref);
  value.$schema=path.posix.relative(path.posix.dirname(ref),"schemas/publishing/"+kind+".schema.json");
  if(kind==="pages")value.navigation="config/publishing/pages/navigation.json";
  write(ref,JSON.stringify(value));
 }
}
function capabilities(targets, enabled) {
 const selected={tests:false,documentation:false,releases:false,branches:false,...enabled};
 const lines=["[github.source_publication]", "targets = "+JSON.stringify(targets),
  "[github.previews]","enabled = false","[ci.capabilities]",
  ...Object.entries(selected).map(([name,value])=>name+" = "+value)];
 write(configPath("targets.toml"),lines.join("\n")+"\n");
 const output=path.join(temp,"outputs");
 fs.writeFileSync(output,"");
 execFileSync("python3",[".github/components/distribution/source-targets.py"],{cwd:fixture,env:{...env,GITHUB_OUTPUT:output}});
 const actual=Object.fromEntries(fs.readFileSync(output,"utf8").trim().split("\n").map(line=>{
  const at=line.indexOf("=");
  return [line.slice(0,at),JSON.parse(line.slice(at+1))];
 }));
 assert.deepEqual(actual,{targets,...selected,previews:false});
 return selected;
}
function completion(selected, override={}) {
 const workflow=fs.readFileSync(path.join(fixture,".github/workflows/build.yml"),"utf8");
 const source=workflow.split("\n  completion:\n")[1].split("\n        run: |\n")[1]
  .split("\n").map(line=>line.slice(10)).join("\n");
 const outcomes=Object.fromEntries(Object.entries(selected).map(([name,value])=>
  [name==="tests"?"test":name,{result:value?"success":"skipped"}]));
 const outputs=Object.fromEntries(Object.entries(selected).map(([name,value])=>[name,String(value)]));
 const needs={matrix:{result:"success",outputs},build:{result:"success"},"publication-rehearsal":{result:"success"},
  ...outcomes,...override};
 return execFileSync("bash",["-c",source],{cwd:fixture,encoding:"utf8",stdio:["ignore","pipe","pipe"],
  env:{...env,RESULTS:JSON.stringify(needs),GITHUB_OUTPUT:path.join(temp,"gate")}});
}
try{
 git(root,["worktree","add","--detach",fixture,"HEAD"]);
 if(relocated)relocateConfiguration();
 else legacyConfiguration();
 // Replace only the disposable checkout's authored inputs; never the real project.
 for(const p of ["source","hosts",configPath("branches"),configPath("publishing/packages"),"releases","content/docs/repository","content/images/badges"])reset(p);
 write("source/Library.luau","--!strict\nreturn table.freeze({ value = 42 })\n");
 write(configPath("branches/main.toml"),'[branch]\nsource = ["source/**"]\n');
 write(configPath("publishing/releases/settings.json"),JSON.stringify({release:{on_existing:"skip",source:"HEAD",assets:["source/Library.luau"],format:"semver",prerelease_identifier:"pre",allow_build_metadata:false}}));
 write("releases/0.1.0/release.json",JSON.stringify({version:"0.1.0",sequence:1,prerelease:false,previous_tag:"beginning",notes:"notes.md"}));
 write("releases/0.1.0/notes.md","Initial fixture release.\n");
 write("content/docs/repository/README.md",'<h1>{{project.name}}</h1>\n<a href="https://github.com/{{project.repository}}/stargazers"><img alt="Stars" src="{{readme.image.stars}}"></a>\n');
 write("content/images/badges/sources.json",JSON.stringify({stars:{label:"stars",slot:"community.2",icon:"lu:Star",github:{label:"stars",metric:"stars"}}}));
 const releaseOnly=capabilities(["releases"],{releases:true});
 commit("Independent release-only consumer");
 const sha=git(fixture,["rev-parse","HEAD"]).trim();
 assert.deepEqual(JSON.parse(run(process.execPath,[".github/components/quality/workflows/native-contract.cjs"])),[]);
 run(process.execPath,["dependencies/packages/core/dependencyLoader/index.ts","--only","luau.lute,tools.ciPackages,workspace.npm"]);
 const lute=path.join(fixture,"dependencies/managed/bin/lute",process.platform==="win32"?"lute.exe":"lute");
 for(const p of ["distribution/packages/build","distribution/releases/build"]){
  process.stdout.write(run(lute,["run",".github/components/"+p+"/run.luau"]));
 }
 assert.deepEqual(read("build/github/packages/index.json").packages,[]);
 const releases=read("build/github/releases/index.json").releases;
 assert.equal(releases.length,1);
 assert.deepEqual(releases[0].assets.map(asset=>asset.name),["Library.luau"]);
 assert.deepEqual(fs.readFileSync(path.join(fixture,releases[0].assets[0].path)),
  fs.readFileSync(path.join(fixture,"source/Library.luau")));
 assert.equal(fs.existsSync(path.join(fixture,"build/github/branches")),false);
 assert.match(completion(releaseOnly),/true/);
 assert.throws(()=>completion(releaseOnly,{releases:{result:"skipped"}}),/releases: skipped/);
 console.log("Release-only fixture "+sha+" staged the single Luau module");

 reset("build/github");
 reset("source");
 write("source/index.js","module.exports = {value:42};\n");
 const plain=capabilities(["branches"],{branches:true});
 commit("Non-Roblox consumer with a generated distribution branch");
 process.stdout.write(run(lute,["run",".github/components/governance/branches/build/run.luau"]));
 assert.match(completion(plain),/true/);
 assert.equal(fs.existsSync(path.join(fixture,"build/github/releases")),false);
 const readme=fs.readFileSync(path.join(fixture,"build/github/branches/main/README.md"),"utf8");
 assert.ok(readme.includes("github.com/"+repository+"/stargazers"));
 assert.ok(readme.includes("/github/"+repository+"/stars.svg"));
 assert.ok(!readme.includes("{{"));
 assert.match(fs.readFileSync(path.join(fixture,"build/github/branches/main/source/index.js"),"utf8"),/module.exports/);

 reset("build/github");
 reset("releases");
 const docs=capabilities(["pages"],{documentation:true});
 const config=read(configPath("publishing/pages/main.json"));
 write(configPath("publishing/pages/main.json"),JSON.stringify({...config,locales:["en"],autoTranslate:false}));
 run(process.execPath,[".github/components/quality/setup/publicationConfig.cjs"]);
 run(process.execPath,[".github/components/documentation/pages/build/run.cjs"]);
 run(process.execPath,["--test",".github/components/documentation/pages/build/routes.test.cjs"]);
 assert.ok(fs.statSync(path.join(fixture,"build/github/pages/index.html")).size>0);
 assert.equal(fs.existsSync(path.join(fixture,"build/github/releases")),false);
 assert.match(completion(docs),/true/);

 reset("build/github");
 const none=capabilities([],{});
 assert.match(completion(none),/true/);
 assert.equal(fs.existsSync(path.join(fixture,"build/github")),false);
 console.log(configRoot+": consumer matrix passed release-only, non-Roblox branch, docs-only and publication-disabled configurations");
}finally{
 if(fs.existsSync(fixture))git(root,["worktree","remove","--force",fixture]);
 fs.rmSync(temp,{recursive:true,force:true});
}
