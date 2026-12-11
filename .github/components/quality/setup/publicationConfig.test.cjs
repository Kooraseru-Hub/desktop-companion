"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path"),os=require("node:os");
const {validate}=require("./publicationConfig.cjs");
const root=path.resolve(__dirname,"../../../..");
function fixture(t){
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),"publication-schema-"));
 t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
 fs.cpSync(path.join(root,"schemas/publishing"),path.join(dir,"schemas/publishing"),{recursive:true});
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
test("valid local targets do not require a remote resource",t=>{const f=fixture(t);f.write("roblox","example",roblox);f.write("devforum","main",devforum);assert.doesNotThrow(()=>validate(f.dir));});
test("reject invalid live destination, unknown properties and duplicate assets",t=>{const f=fixture(t);f.write("roblox","example",{...roblox,mode:"publish"});assert.throws(()=>validate(f.dir),/assetId/);f.write("roblox","example",{...roblox,secret:"no"});assert.throws(()=>validate(f.dir),/additional properties/);f.write("roblox","example",{...roblox,mode:"publish",assetId:"123"});f.write("roblox","other",{...roblox,mode:"publish",assetId:"123"});assert.throws(()=>validate(f.dir),/duplicate asset/);});
test("actual repository configurations satisfy their contracts",()=>assert.doesNotThrow(()=>validate()));
