"use strict";
const fs=require("node:fs");
const path=require("node:path");
const ROOT=path.resolve(__dirname,"../../../..");
const Ajv=require(path.join(ROOT,"dependencies/managed/npm/node_modules/ajv/dist/2020")).default;
const contracts=[
  ["config/publishing/devforum",name=>name.endsWith(".seed.json")?"devforum-seed":"devforum"],
  ["config/publishing/roblox",()=>"roblox"]
];
function validate(root=ROOT, documentation=true) {
  const ajv=new Ajv({strict:true,strictRequired:false,allErrors:true});
  const compiled=new Map(), destinations=new Set();
  function inside(relative) {
    const resolved=fs.realpathSync(path.resolve(root,relative));
    if(!resolved.startsWith(fs.realpathSync(root)+path.sep))throw Error("Path outside repository: "+relative);
    return resolved;
  }
  const pagesFile="config/publishing/pages/main.json";
  if(documentation && fs.existsSync(path.join(root,pagesFile))){
    const page=JSON.parse(fs.readFileSync(inside(pagesFile),"utf8"));
    const check=ajv.compile(JSON.parse(fs.readFileSync(inside("schemas/publishing/pages.schema.json"),"utf8")));
    if(!check(page))throw Error("pages: "+ajv.errorsText(check.errors,{separator:"; "}));
    for(const key of ["directory","images","theme","navigation"])inside(page[key]);
    const navigation=JSON.parse(fs.readFileSync(inside(page.navigation),"utf8"));
    const navCheck=ajv.compile(JSON.parse(fs.readFileSync(inside("schemas/publishing/navigation.schema.json"),"utf8")));
    if(!navCheck(navigation))throw Error("navigation: "+ajv.errorsText(navCheck.errors,{separator:"; "}));
  }
  for(const [directory,contract] of contracts) {
    const dir=path.join(root,directory);
    if(!fs.existsSync(dir))continue;
    for(const name of fs.readdirSync(dir).filter(n=>n.endsWith(".json")).sort()){
      if(!/^[a-z][a-z0-9_-]*(?:\.seed)?\.json$/.test(name))throw Error("Invalid configuration filename: "+name);
      const file=directory+"/"+name,kind=contract(name),schemaPath="schemas/publishing/"+kind+".schema.json";
      const config=JSON.parse(fs.readFileSync(inside(file),"utf8"));
      const schemaRef=path.relative(path.dirname(file),schemaPath).split(path.sep).join("/");
      if(config.$schema!==schemaRef)throw Error(file+": expected $schema "+schemaRef);
      if(!compiled.has(kind))compiled.set(kind,ajv.compile(JSON.parse(fs.readFileSync(inside(schemaPath),"utf8"))));
      const check=compiled.get(kind);
      if(!check(config))throw Error(file+": "+ajv.errorsText(check.errors,{separator:"; "}));
      if(config.enabled===false)continue;
      if(kind==="devforum"){
        if(!fs.statSync(inside(config.content+"/topic.md")).isFile())throw Error(file+": missing topic.md");
        if(config.destination){
          if(!Number.isSafeInteger(config.destination.topicId)||!Number.isSafeInteger(config.destination.postId))throw Error(file+": unsafe topic identifier");
          const key="devforum:"+config.destination.topicId;
          if(destinations.has(key))throw Error(file+": duplicate topic");destinations.add(key);
        }
      } else if(kind==="roblox" && config.enabled) {
        inside(config.source);
        if(config.assetId!==null){
          if(BigInt(config.assetId)>BigInt(Number.MAX_SAFE_INTEGER))throw Error(file+": asset ID outside current publisher range");
          const key="roblox:"+config.assetId;
          if(destinations.has(key))throw Error(file+": duplicate asset");destinations.add(key);
        }
      }
    }
  }
}
if(require.main===module){try{validate(ROOT,process.env.CI_DOCUMENTATION!=="false");console.log("Publication configuration validated");}catch(error){console.error(error.message);process.exitCode=1;}}
module.exports={validate};
