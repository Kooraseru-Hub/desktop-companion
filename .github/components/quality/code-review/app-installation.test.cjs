"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),{generateKeyPairSync}=require("node:crypto");
const {inspect}=require("./app-installation.cjs");
const key=generateKeyPairSync("rsa",{modulusLength:2048}).privateKey.export({type:"pkcs8",format:"pem"});
test("read-only App introspection distinguishes installed permissions and discovers actual client ID",async()=>{
 let requests=0;
 const result=await inspect({issuer:"123",key,repository:"owner/repo",request:async(url,opts)=>{
  requests++;assert.match(opts.headers.Authorization,/^Bearer /);assert.equal(opts.redirect,"error");
  return Response.json(url.endsWith("/app")?{id:123,slug:"example",client_id:"Iv1.example"}:{app_id:123,app_slug:"example",permissions:{pull_requests:"read",contents:"read"}});
 }});
 assert.equal(requests,2);assert.equal(result.clientId,"Iv1.example");assert.equal(result.canReview,false);
});
test("missing and invalid App credentials are distinct",async()=>{
 await assert.rejects(inspect({}),/CREDENTIAL_MISSING/);
 await assert.rejects(inspect({issuer:"123",key,repository:"owner/repo",request:async()=>new Response(null,{status:401})}),/AUTHENTICATION_FAILED/);
});
