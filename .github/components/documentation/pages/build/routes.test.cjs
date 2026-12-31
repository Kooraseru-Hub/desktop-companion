"use strict";
const {configEntry}=require("../../../quality/setup/config-path.cjs");
const fs=require("node:fs"),path=require("node:path"),test=require("node:test"),assert=require("node:assert/strict");
const root=path.resolve(__dirname,"../../../../.."),output=path.join(root,"build/github/pages");
const config=require(configEntry(root,"publishing/pages/main.json"));
const guide=path.resolve(root,config.directory,"app");
const hasGuide=fs.existsSync(path.join(guide,"index.md"));
const navigation=require(hasGuide?path.join(root,"build/documentation/navigation.json"):path.resolve(root,config.navigation));
const read=route=>fs.readFileSync(path.join(output,route,"index.html"),"utf8");
function pages(items) {
 return items.flatMap(item=>[...(item.page?[item.page]:[]),...pages(item.children||[])]);
}
test("authored navigation and generated release notes exist in each locale",()=>{
 const routes=new Set(["index","release-notes",...pages(navigation.items)]);
 for(const locale of config.locales){
  const base=locale===config.locales[0]?"":locale.toLowerCase()+"/";
  for(const route of routes)assert.match(read(base+(route==="index"?"":route)),/docs-project-brand/);
 }
 assert.equal(fs.existsSync(path.join(output,"repository","README","index.html")),false);
});

test("the landing page links to every authored app guide topic through its navigation",()=>{
 if(!hasGuide)return;
 const guideRoutes=["app"];
 for(const section of fs.readdirSync(guide,{withFileTypes:true}).filter(entry=>entry.isDirectory())){
  for(const file of fs.readdirSync(path.join(guide,section.name),{withFileTypes:true})){
   if(!file.isFile()||!file.name.endsWith(".md"))continue;
   const slug=file.name==="index.md"?section.name:section.name+"/"+file.name.slice(0,-3);
   guideRoutes.push("app/"+slug);
  }
 }
 const links=pages(navigation.items);
 for(const route of guideRoutes){
  assert.equal(links.filter(link=>link===route).length,1,route);
 }
 assert.match(read(""),/<a [^>]*href="[^"]*\/app\/"[^>]*>App guide<\/a>/);
});
