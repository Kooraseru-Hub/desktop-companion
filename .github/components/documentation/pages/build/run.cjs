"use strict";
const {configEntry,entry}=require("../../../quality/setup/config-path.cjs");
const fs=require("node:fs"),path=require("node:path"),{spawnSync}=require("node:child_process");
const root=path.resolve(__dirname,"../../../../..");
const config=require(configEntry(root,"publishing/pages/main.json"));
entry(root,config.images,"directory");
entry(root,config.theme,"file");
const staged=path.join(root,"build/documentation/content"),source=entry(root,config.directory,"directory");
fs.rmSync(staged,{recursive:true,force:true});
fs.mkdirSync(path.dirname(staged),{recursive:true});
fs.cpSync(source,staged,{recursive:true,filter:p=>p!==path.join(source,"repository")});
const appGuide=path.join(staged,"app");
const hasAppGuide=fs.existsSync(path.join(appGuide,"index.md"));
if(!["index.md","index.mdx"].some(file=>fs.existsSync(path.join(staged,file)))){
 const title=JSON.stringify(config.title);
 const description=JSON.stringify(`Documentation and release information for ${config.title}.`);
 const guide=hasAppGuide?"[App guide](./app/)\n\n":"";
 fs.writeFileSync(path.join(staged,"index.md"),
  `---\ntitle: ${title}\ndescription: ${description}\n---\n\n${guide}[Release notes](./release-notes/)\n`);
}

function stageNavigation() {
 const original=path.resolve(root,config.navigation);
 if(!hasAppGuide)return original;
 const {parse}=require(path.join(root,"dependencies/managed/npm/node_modules/yaml"));
 const navigation=JSON.parse(fs.readFileSync(original,"utf8"));
 const groups=[];
 for(const section of fs.readdirSync(appGuide,{withFileTypes:true}).filter(entry=>entry.isDirectory())){
  const topics=[];
  for(const file of fs.readdirSync(path.join(appGuide,section.name),{withFileTypes:true})){
   if(!file.isFile()||!file.name.endsWith(".md"))continue;
   const source=fs.readFileSync(path.join(appGuide,section.name,file.name),"utf8");
   const frontMatter=source.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/);
   const order=frontMatter?parse(frontMatter[1])?.sidebar?.order:undefined;
   if(!Number.isInteger(order))throw Error("App guide topic needs sidebar.order: "+section.name+"/"+file.name);
   const slug=file.name==="index.md"?section.name:section.name+"/"+file.name.slice(0,-3);
   topics.push({page:"app/"+slug,order});
  }
  topics.sort((a,b)=>a.order-b.order||a.page.localeCompare(b.page,"en"));
  if(topics.length){
   const label=section.name[0].toUpperCase()+section.name.slice(1).replaceAll("-"," ");
   groups.push({label,children:topics.map(({page})=>({page})),order:topics[0].order});
  }
 }
 groups.sort((a,b)=>a.order-b.order||a.label.localeCompare(b.label,"en"));
 navigation.items.push({label:"App guide",children:[{page:"app",label:"Guide home"},...groups.map(({label,children})=>({label,group:false,children}))]});
 const generated=path.join(path.dirname(staged),"navigation.json");
 fs.writeFileSync(generated,JSON.stringify(navigation,null,2)+"\n");
 return generated;
}
const releaseDirectory=path.join(root,"releases"),releasePage=path.join(staged,"release-notes");
if(fs.existsSync(releasePage))throw Error("release-notes is generated from releases/");
fs.mkdirSync(releasePage,{recursive:true});
const releases=fs.existsSync(releaseDirectory)?fs.readdirSync(releaseDirectory,{withFileTypes:true}).filter(e=>e.isDirectory()).map(e=>{
 const record=JSON.parse(fs.readFileSync(path.join(releaseDirectory,e.name,"release.json"),"utf8"));
 if(record.version!==e.name||!/^[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?$/.test(record.version)||record.notes!=="notes.md"||!Number.isSafeInteger(record.sequence))throw Error("Invalid release record");
 return record;
}).sort((a,b)=>b.sequence-a.sequence):[];
const notes=releases.map(r=>"## "+r.version+"\n\n"+fs.readFileSync(path.join(releaseDirectory,r.version,r.notes),"utf8").replace(/^(#{1,5}) /gm,"$1# ")).join("\n\n");
fs.writeFileSync(path.join(releasePage,"index.md"),"---\ntitle: Release notes\ndescription: Authored release history.\n---\n\n"+(notes||"No releases have been authored yet.")+"\n");
const env={...process.env,DOCS_ROOT:root,DOCS_DIRECTORY:path.relative(root,staged),DOCS_IMAGES:config.images,DOCS_THEME:config.theme,DOCS_NAVIGATION:path.relative(root,stageNavigation()),DOCS_TITLE:config.title,DOCS_LOCALES:config.locales.join(","),DOCS_AUTO_TRANSLATE:String(config.autoTranslate===true),DOCS_OUTPUT:"build/github/pages"};
const loader=path.join(root,"dependencies/packages/core/dependencyLoader/index.ts");
const result=spawnSync(process.execPath,[loader,"--only","tools.documentation","--exec","tools.documentation",...process.argv.slice(2)],{cwd:root,env,stdio:"inherit",windowsHide:true});
if(result.error)throw result.error;
process.exitCode=result.status??1;
