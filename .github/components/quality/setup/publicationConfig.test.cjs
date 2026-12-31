"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path"),os=require("node:os");
const {validate}=require("./publicationConfig.cjs");
const root=path.resolve(__dirname,"../../../..");
function fixture(t){
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),"publication-schema-"));
 t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
 const publishing=path.join(root,".github/config/publishing");
 fs.mkdirSync(path.join(dir,"schemas/publishing"),{recursive:true});
 for(const [local,src] of [
  ["pages","pages/main.schema.json"],
  ["navigation","pages/navigation.schema.json"],
  ["roblox","roblox/roblox.schema.json"],
  ["devforum","devforum/schemas/devforum.schema.json"],
  ["devforum-seed","devforum/schemas/devforum-seed.schema.json"],
 ])fs.copyFileSync(path.join(publishing,src),path.join(dir,"schemas/publishing",local+".schema.json"));
 fs.mkdirSync(path.join(dir,"config/publishing/roblox"),{recursive:true});
 fs.mkdirSync(path.join(dir,"config/publishing/devforum"),{recursive:true});
 fs.mkdirSync(path.join(dir,"content/devforum/main"),{recursive:true});
 fs.writeFileSync(path.join(dir,"content/devforum/main/topic.md"),"Topic");
 fs.mkdirSync(path.join(dir,"source"),{recursive:true});
 fs.writeFileSync(path.join(dir,"source/Example.luau"),"return {}");
 return {dir,write(kind,id,data){fs.writeFileSync(path.join(dir,"config/publishing",kind,id+".json"),JSON.stringify(data));}};
}
const roblox={$schema:"../../../schemas/publishing/roblox.schema.json",enabled:true,mode:"rehearse",type:"Model",name:"Example",source:"source/Example.luau",assetId:null};
const devforum={$schema:"../../../schemas/publishing/devforum.schema.json",enabled:false,content:"content/devforum/main",destination:null};
test("valid local targets do not require a remote resource",t=>{const f=fixture(t);f.write("roblox","example",roblox);f.write("devforum","main",devforum);assert.doesNotThrow(()=>validate(f.dir,false));});
test("reject invalid live destination, unknown properties and duplicate assets",t=>{const f=fixture(t);f.write("roblox","example",{...roblox,mode:"publish"});assert.throws(()=>validate(f.dir,false),/assetId/);f.write("roblox","example",{...roblox,secret:"no"});assert.throws(()=>validate(f.dir,false),/additional properties/);f.write("roblox","example",{...roblox,mode:"publish",assetId:"123"});f.write("roblox","other",{...roblox,mode:"publish",assetId:"123"});assert.throws(()=>validate(f.dir,false),/duplicate asset/);});
test("actual repository configurations satisfy their contracts",()=>assert.doesNotThrow(()=>validate()));


test("new layout resolves colocated schemas and fails on missing or unsafe inputs",t=>{
 const f=fixture(t);
 const directory=path.join(f.dir,".github/config/publishing");
 fs.mkdirSync(path.dirname(directory),{recursive:true});
 fs.renameSync(path.join(f.dir,"config/publishing"),directory);
 fs.mkdirSync(path.join(directory,"devforum/schemas"));
 fs.copyFileSync(path.join(root,".github/config/publishing/roblox/roblox.schema.json"),path.join(directory,"roblox/roblox.schema.json"));
 fs.copyFileSync(path.join(root,".github/config/publishing/devforum/schemas/devforum.schema.json"),path.join(directory,"devforum/schemas/devforum.schema.json"));
 const model=path.join(directory,"roblox/example.json");
 const write=data=>fs.writeFileSync(model,JSON.stringify(data));
 write({...roblox,$schema:"./roblox.schema.json",metadata:{description:"Fixture"}});
 fs.writeFileSync(path.join(directory,"devforum/example.json"),JSON.stringify({...devforum,$schema:"schemas/devforum.schema.json",
  delivery:{backend:"storage",receiptDirectory:"receipts"}}));
 assert.doesNotThrow(()=>validate(f.dir,false));
 assert.throws(()=>validate(f.dir),/ENOENT.*publishing.*pages/);
 write({...roblox,$schema:"./roblox.schema.json",source:"../outside"});
 assert.throws(()=>validate(f.dir,false),/Invalid repository path|source/);
 write({...roblox,$schema:"./unexpected.schema.json"});
 assert.throws(()=>validate(f.dir,false),/expected \$schema/);
 fs.mkdirSync(path.join(f.dir,"config/reports"));
 assert.throws(()=>validate(f.dir,false),/Conflicting GitHub configuration layouts/);
});

test("offline publisher schema mirrors match the pinned canonical definitions",()=>{
 const managed=path.join(root,"dependencies/managed/packages/ci-packages");
 assert.ok(fs.existsSync(managed),"Load tools.ciPackages before running the publication suite");
 for(const [local, canonical] of [
  ["roblox/roblox.schema.json","roblox/roblox"],
  ["devforum/schemas/devforum.schema.json","devforum/devforum"],
  ["devforum/schemas/devforum-seed.schema.json","devforum/seed"],
 ]){
  assert.deepEqual(fs.readFileSync(path.join(root,".github/config/publishing",local)),
   fs.readFileSync(path.join(managed,canonical+".schema.json")),local);
 }
});
