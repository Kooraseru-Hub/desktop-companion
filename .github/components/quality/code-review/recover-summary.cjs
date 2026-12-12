"use strict";
const fs=require("node:fs");
const {github}=require("../workflows/retry-read.cjs");
const {resolve}=require("./resolve.cjs");
const SHA=/^[a-f0-9]{40}$/;
const NUMBER=/^[1-9][0-9]{0,14}$/;
function recover(event,env,get){
    const repository=env.GITHUB_REPOSITORY,defaultBranch=event.repository?.default_branch;
    if(!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repository||"")||event.repository?.full_name!==repository||!defaultBranch)
        throw Error("Invalid summary repository");
    const root="repos/"+repository;
    if(env.GITHUB_EVENT_NAME==="pull_request_target"){
        const pr=event.pull_request;
        if(!NUMBER.test(String(pr?.number))||pr.base?.repo?.full_name!==repository||pr.base?.ref!==defaultBranch||!SHA.test(pr.head?.sha||""))
            throw Error("Invalid summary intake");
        return {pr:String(pr.number),sha:pr.head.sha,status:"pending",run:""};
    }
    if(env.GITHUB_EVENT_NAME!=="workflow_dispatch"||env.GITHUB_REF!=="refs/heads/"+defaultBranch||!NUMBER.test(env.RECOVERY_PR||""))
        throw Error("Summary recovery requires a trusted default-branch dispatch");
    const number=env.RECOVERY_PR,pr=get(root+"/pulls/"+number);
    if(String(pr.number)!==number||pr.state!=="open"||pr.base?.repo?.full_name!==repository||pr.base?.ref!==defaultBranch||!SHA.test(pr.head?.sha||""))
        throw Error("PR is not an open target on the default branch");
    const run=env.RECOVERY_RUN||"";
    if(!run)return {pr:number,sha:pr.head.sha,status:"pending",run:""};
    if(!NUMBER.test(run))throw Error("Invalid CI run ID");
    const record=get(root+"/actions/runs/"+run);
    if(String(record.id)!==run||record.head_sha!==pr.head.sha||record.status!=="completed"||!["success","failure"].includes(record.conclusion))
        throw Error("CI run does not represent the current PR head");
    const matched=resolve({action:"completed",repository:event.repository,workflow_run:{id:record.id,run_attempt:record.run_attempt}},"open",get,repository);
    if(!matched||matched.pr!==number||matched.sha!==pr.head.sha)throw Error("CI run does not belong to this PR");
    return {pr:number,sha:pr.head.sha,status:record.conclusion,run};
}
module.exports={recover};
if(require.main===module){
    try{
        const get=endpoint=>JSON.parse(github(["api","--method","GET",endpoint],{encoding:"utf8",timeout:30000,maxBuffer:16*1024*1024}));
        const data=recover(JSON.parse(fs.readFileSync(process.env.GITHUB_EVENT_PATH,"utf8")),process.env,get);
        for(const [key,value] of Object.entries(data))fs.appendFileSync(process.env.GITHUB_OUTPUT,key+"="+value+"\n");
    }catch(error){console.error(error.message);process.exitCode=1;}
}
