"use strict";
const {configEntry,explicitEntry}=require("../setup/config-path.cjs");
const fs=require("node:fs"),path=require("node:path");
function esc(v){return String(v??"").replace(/—/g,"–").replace(/ · /g,", ").replace(/·/g,",").replace(/[&<>|"`\[\]\\*_]/g,c=>"&#"+c.charCodeAt(0)+";").replace(/[\r\n\t]+/g," ");}

function attr(v){return String(v??"").replace(/—/g,"–").replace(/ · /g,", ").replace(/·/g,",").replace(/[&<>"']/g,c=>"&#"+c.charCodeAt(0)+";");}

const Badge=require("./badges.cjs");
function badge(style,label,detail,kind,icon,href){
 const slot=style.slots[kind]||kind;
 const url=Badge.url(style.organization,{label,value:detail,slot,icon});
 const image='<img alt="'+attr([label,detail].filter(Boolean).join(": "))+'" src="'+attr(url)+'">';
 if(!href)return image;
 if(!/^https:\/\/(?:github\.com|create\.roblox\.com|devforum\.roblox\.com)(?:\/|$)/.test(href))throw Error("Unsafe report URL");
 return '<a href="'+attr(href)+'">'+image+'</a>';
}

function centered(content){return '<div align="center">\n  '+content+'\n</div>';}
function table(headers,rows){
 const cells=(tag,values)=>"  <tr>"+values.map((v,i)=>"<"+tag+' align="'+(tag==="td"&&(i===0||headers[i]==="Details")?"left":"center")+'">'+v+"</"+tag+">").join("")+"</tr>";
 return '<div align="center">\n<table align="center">\n<thead>\n'+cells("th",headers)+'\n</thead>\n<tbody>\n'+rows.map(row=>cells("td",row)).join("\n")+'\n</tbody>\n</table>\n</div>';
}
function actions(items){const content=items.filter(Boolean).join("\n  ");return content?"\n\n"+centered(content):"";}
function render(config,style,template,{repository,runId,sha,needs,jobs=[],artifacts=[],quality={},details={},links={},example=false}){
 const base="https://github.com/"+repository+"/actions/runs/"+runId;
 const states=new Set(["success","failure","skipped","cancelled"]);
 const rows=[],alerts=[],notes=[];
 const nav=(items=[],kind="info")=>items.map(x=>links[x.target]?badge(style,x.label,x.detail,style.targets[x.target]||kind,x.logo,links[x.target]):"").filter(Boolean).join(" ");
 const status=(kind,detail)=>badge(style,"status",style.labels[kind]||kind,kind,style.icons[kind]);
 const jobLink=j=>Number.isSafeInteger(j.id)?badge(style,"logs","what happened",j.conclusion==="failure"?"logs":"info","githubactions",base+"/job/"+j.id):"";
 for(const [id,entry] of Object.entries(needs)){
  if(!states.has(entry.result))throw Error("Unknown job result");
  const spec=config.jobs?.[id]||{label:id,jobName:id};
  const related=jobs.filter(j=>j.name===spec.jobName||j.name.startsWith(spec.jobName+" / "));
  const actual=related.filter(j=>states.has(j.conclusion));
  const candidates=actual.length?actual:[{name:spec.label,conclusion:entry.result}];
  for(const job of candidates){
   let kind=job.conclusion;
   const failed=(job.steps||[]).filter(s=>s.conclusion==="failure").map(s=>s.name);
   let detail=failed.length?failed.join("; "):kind==="skipped"?"prerequisite or target not selected":"";
   const log=jobLink(job);
   rows.push([esc(job.name),status(kind),esc(detail||"–")]);
   if(job.conclusion==="failure"||job.conclusion==="cancelled"){
    const spec=config.repairs?.[job.name]||{};
    let message=spec.failure||"Inspect the failed step and correct its cause before retrying.";
    let title=job.name+(failed.length?": "+failed.join(", "):"");
    let type="CAUTION";
    alerts.push("> [!"+type+"]\n> **"+esc(title)+"**\n>\n> "+message+actions([nav(spec.links,"warning"),log]));
   }
  }
 }
 const qrows=[];
 if(config.quality)for(const [name,label] of [["code-review-findings","Code review"],["rules-audit-findings","Rules audit"]]){
   const q=quality[name];
   if(!q||q.version!==1||!Array.isArray(q.diagnostics)){qrows.push([label,"unavailable","–","–"]);continue;}
   const actual=q.diagnostics.filter(x=>x&&!x.fixture),count=s=>actual.filter(x=>x.severity===s).length;
   qrows.push([label,count("error"),count("warning"),count("information")]);
   if(actual.length){
    const items=actual.slice(0,10).map(x=>"> - "+esc(x.file)+":"+esc(x.line)+" "+esc(x.message));
    const remaining=actual.length>10?[">","> See artifacts for remaining findings."]:[];
    notes.push(["> [!NOTE]","> **"+label+"**",">",...items,...remaining].join("\n"));
   }
 }
 const failed=Object.values(needs).some(x=>x.result==="failure"),cancelled=Object.values(needs).some(x=>x.result==="cancelled");
 const warn=alerts.some(a=>a.startsWith("> [!WARNING]"));
 const outcome=failed?"failure":cancelled?"cancelled":warn?"warning":!Object.values(needs).some(x=>x.result==="success")?"skipped":"success";
 const header=[badge(style,"status",style.labels[outcome],outcome,style.icons[outcome]),badge(style,"actions","what happened","info","githubactions",base),...(artifacts.some(a=>a&&!a.expired)?[badge(style,"artifacts","the evidence","artifacts","lu:Package",base+"#artifacts")]:[])].join("\n  ");
 const body=[example?"> [!NOTE]\n> Layout example (not a live publication result).":"","> Source: [`"+esc(sha.slice(0,12))+"`](https://github.com/"+repository+"/commit/"+sha+")","","## Execution","",table(["Job","Status","Details"],rows),"",alerts.length?"## Required actions\n\n"+alerts.join("\n\n"):"","",config.quality?"## Code review\n\n"+table(["Check","Errors","Warnings","Info"],qrows)+"\n":"",...notes.map(x=>"\n"+x)].join("\n").trim();
 return template.replace(/\{\{(title|subtitle|badges|body)\}\}/g,(_,k)=>({title:attr(config.title),subtitle:attr(config.subtitle||repository.split("/")[1]),badges:header,body})[k]).replace(/—/g,"–").replace(/ · /g,", ").replace(/·/g,",");
}
async function main(){
 const e=process.env,config=JSON.parse(fs.readFileSync(explicitEntry(process.cwd(),e.REPORT_CONFIG),"utf8")),needs=JSON.parse(e.REPORT_RESULTS);
 const style=JSON.parse(fs.readFileSync(configEntry(process.cwd(),"reports/style.json"),"utf8"));style.organization=await Badge.load(e.GITHUB_REPOSITORY);const template=fs.readFileSync(configEntry(process.cwd(),"reports/execution.md"),"utf8");
 const {collect,collectArtifacts,readQuality}=require(path.resolve("dependencies/managed/packages/ci-packages/reporting/report.cjs"));
 const context={repository:e.GITHUB_REPOSITORY,runId:e.GITHUB_RUN_ID,attempt:e.GITHUB_RUN_ATTEMPT,sha:e.GITHUB_SHA,api:e.GITHUB_API_URL,token:e.GH_TOKEN};
 let jobs=[],artifacts=[];
 try{jobs=await collect(context);}catch{console.warn("Job details unavailable");}
 try{artifacts=(await collectArtifacts(context)).artifacts;}catch{console.warn("Artifact inventory unavailable");}
 const quality=config.quality?readQuality(artifacts,context):{};
 const base="https://github.com/"+e.GITHUB_REPOSITORY;
 const links={publish:base+"/actions/workflows/manual.yml",preview:base+"/actions/workflows/manual.yml",maintenance:base+"/actions/workflows/manual.yml",settings:base+"/settings/environments"};
 fs.appendFileSync(e.GITHUB_STEP_SUMMARY,render(config,style,template,{...context,needs,jobs,artifacts,quality,links}));
}
module.exports={render,badge};
if(require.main===module)main().catch(error=>{console.error(error.message);process.exitCode=1;});
