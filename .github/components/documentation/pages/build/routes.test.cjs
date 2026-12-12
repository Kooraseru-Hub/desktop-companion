"use strict";
const fs=require("node:fs"),path=require("node:path"),test=require("node:test"),assert=require("node:assert/strict");
const root=path.resolve(__dirname,"../../../../.."),output=path.join(root,"build/github/pages");
const config=require(path.join(root,"config/publishing/pages/main.json"));
const navigation=require(path.resolve(root,config.navigation));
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
