"use strict";
const fs=require("node:fs"),path=require("node:path"),assert=require("node:assert/strict");
const {spawnSync}=require("node:child_process");
const root=path.resolve(__dirname,"../../../..");
const YAML=require(path.join(root,"dependencies/managed/npm/node_modules/yaml"));
const read=file=>YAML.parse(fs.readFileSync(file,"utf8"),{uniqueKeys:true});
function validate(workflows,lock,readAction){
 const errors=[];
 for(const [file,w] of Object.entries(workflows)){
  const jobs=w.jobs||{};
  function queue(spec){
   if(!spec||typeof spec!=="object")return;
   if(spec.queue!==undefined&&!['single','max'].includes(spec.queue))errors.push(file+": invalid concurrency queue");
   if(spec.queue==='max'&&spec['cancel-in-progress']!==undefined&&spec['cancel-in-progress']!==false)errors.push(file+": max queue cannot cancel writers");
  }
  queue(w.concurrency);
  if(!Object.keys(jobs).length)errors.push(file+": no jobs");
  if(!Object.hasOwn(lock.workflows||{},file))errors.push(file+": workflow not enrolled in actions.lock");
  const entries=new Set(lock.workflows?.[file]||[]);
  function action(use,chain=[]){
   if(typeof use!=="string"){errors.push(file+": invalid uses");return;}
   if(use.startsWith("./")||use.startsWith("$/")){
    const relative=use.slice(2);
    if(chain.includes(relative)){errors.push(file+": recursive action "+relative);return;}
    try{for(const s of readAction(relative)?.runs?.steps||[])if(s.uses)action(s.uses,[...chain,relative]);}catch(e){errors.push(file+": "+e.message);}
    return;
   }
   const m=/^([^/]+\/[^/@]+)(?:\/[^@]+)?@([a-f0-9]{40})$/i.exec(use);
   if(!m){errors.push(file+": unpinned action "+use);return;}
   const key=m[1].toLowerCase()+"@"+m[2].toLowerCase();
   if(!entries.has(key)||lock.dependencies?.[key]?.commit!=="sha1-"+m[2].toLowerCase())errors.push(file+": missing or invalid lock entry "+key);
  }
  function visit(id,ancestors=[]){
   if(ancestors.includes(id)){errors.push(file+": cyclic job dependency "+id);return;}
   const job=jobs[id];if(!job){errors.push(file+": missing dependency "+id);return;}
   for(const dep of [].concat(job.needs||[]))visit(dep,[...ancestors,id]);
  }
  for(const [id,job] of Object.entries(jobs)){
   visit(id);
   queue(job.concurrency);
   if(job.uses){
    if(job.uses.startsWith("./")){
     const target=job.uses.slice(2);
     if(!workflows[target]?.on?.workflow_call && !Object.hasOwn(workflows[target]?.on||{},"workflow_call"))errors.push(file+": invalid reusable workflow "+target);
    }else if(!/@[a-f0-9]{40}$/i.test(job.uses))errors.push(file+": unpinned reusable workflow "+job.uses);
   }
   for(const s of job.steps||[])if(s.uses)action(s.uses);
  }
 }
 if(errors.length)throw Error(errors.join("\n"));
}
// GitHub requires static SHA references for remote uses; those are verified by
// actions.lock. Runtime first-party tools must instead use the managed loader,
// or an admitted run's immutable component ref supplied by the caller.
function validateManagedSources(workflows,manifest){
 if(!manifest.dependencies?.["tools.ciPackages"])return;
 const errors=[];
 for(const [file,w] of Object.entries(workflows))for(const job of Object.values(w.jobs||{}))for(const step of job.steps||[]){
  const action=/^Kooraseru-Hub\/CI-Packages\/[^@]+@([a-f0-9]{40})$/i.exec(step.uses||"");
  if(action&&action[1]!==manifest.dependencies["tools.ciPackages"].options?.commit)
   errors.push(file+": CI-Packages action revision differs from tools.ciPackages");
  const repository=String(step.with?.repository||"").toLowerCase();
  if(repository==="kooraseru-hub/ci-packages")errors.push(file+": runtime CI-Packages checkout must use tools.ciPackages");
  if(/^kooraseru-hub\/(template|\.github)$/.test(repository)&&/^[a-f0-9]{40}$/i.test(String(step.with?.ref||"")))
   errors.push(file+": unmanaged first-party checkout SHA");
  if(typeof step.run==="string"&&/https:\/\/raw\.githubusercontent\.com\/Kooraseru-Hub\/\.github\/[a-f0-9]{40}\/config\/benchmark-theme\.json/i.test(step.run))
   errors.push(file+": benchmark theme must use tools.benchmarkTheme");
 }
 if(errors.length)throw Error(errors.join("\n"));
}
function main(){
 const dir=path.join(root,".github/workflows"),workflows={};
 for(const name of fs.readdirSync(dir).filter(n=>/\.ya?ml$/.test(n)))workflows[".github/workflows/"+name]=read(path.join(dir,name));
 validateManagedSources(workflows,JSON.parse(fs.readFileSync(path.join(root,"dependencies/dependencies.json"),"utf8")));
 validate(workflows,read(path.join(dir,"actions.lock")),relative=>{
  const base=path.resolve(root,relative);if(!base.startsWith(root+path.sep))throw Error("Invalid local action path");
  const file=["action.yml","action.yaml"].map(n=>path.join(base,n)).find(fs.existsSync);if(!file)throw Error("Missing local action "+relative);return read(file);
 });
 // Syntax-check bash scripts even in publication-only jobs. Expressions are
 // substituted with inert placeholders; runtime semantics remain covered by tests.
 for(const [file,w] of Object.entries(workflows))for(const job of Object.values(w.jobs||{})){
  if(job["runs-on"]!=="ubuntu-latest")continue;
  for(const step of job.steps||[]){
   if(typeof step.run!=="string"||!["bash","sh",undefined].includes(step.shell))continue;
   const source=step.run.replace(/\$\{\{[\s\S]*?\}\}/g,"fixture");
   const result=spawnSync("bash",["-n"],{input:source,encoding:"utf8"});
   if(result.status!==0)throw Error(file+": "+(step.name||step.id||"script")+": "+result.stderr);
  }
 }
 console.log("All workflow lock entries, local action dependencies, job graphs and Ubuntu shell syntax verified");
}
module.exports={validate,validateManagedSources};
if(require.main===module)main();
