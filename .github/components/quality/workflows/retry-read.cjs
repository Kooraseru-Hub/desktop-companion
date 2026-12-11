"use strict";
const {execFileSync}=require("node:child_process");
const sleep=ms=>Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,ms);
function transient(error){
    const detail=String(error.stderr||"")+" "+String(error.message||"");
    if(/HTTP (?:400|401|403|404|409|422)\b/i.test(detail))return false;
    return ["ETIMEDOUT","ECONNRESET","EAI_AGAIN","ECONNREFUSED"].includes(error.code)||
        /HTTP (?:408|429|500|502|503|504)\b|temporary failure|connection reset|TLS handshake timeout|i\/o timeout|unexpected EOF/i.test(detail);
}
// Retrying a read is safe. Mutations must reconcile remote state on a later run;
// a timeout is not evidence that the server rejected a write.
function retryRead(operation,{wait=sleep,attempts=4,notify=()=>console.warn("::warning::Transient GitHub read failure; retrying")}={}){
    for(let i=0;i<attempts;i++){
        try{return operation();}
        catch(error){
            if(i===attempts-1||!transient(error))throw error;
            notify();wait(1000*2**i);
        }
    }
    throw Error("Invalid read retry budget");
}
function github(args,options,exec=execFileSync){
    // Call sites must specify the method. GraphQL queries may explicitly opt in separately.
    const methodIndex=args.indexOf("--method");
    const operation=()=>exec("gh",args,options);
    return methodIndex>=0&&args[methodIndex+1]==="GET"?retryRead(operation):operation();
}
module.exports={transient,retryRead,github};
