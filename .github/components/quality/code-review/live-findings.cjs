"use strict";
const {createHash}=require("node:crypto");
const marker="<!-- template-live-review:v1:";
const severity={error:0,warning:1,information:2};
function safePath(file){
    return typeof file==="string"&&file.length>0&&file.length<=1024&&!/[\x00-\x1f\x7f\\]/.test(file)&&!file.startsWith("/")&&!file.split("/").some(p=>!p||p==="."||p==="..");
}
function rightLines(patch){
    const lines=new Set();let line=null;
    for(const entry of patch.split("\n")){
        const hunk=/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(entry);
        if(hunk)line=Number(hunk[1]);
        else if(line!==null&&(entry.startsWith("+")||entry.startsWith(" ")))lines.add(line++);
    }
    return lines;
}
function inventory(findings){
    const all=new Map();
    for(const item of findings){
        if(!item||item.fixture||item.infrastructure||!safePath(item.file)||!Number.isSafeInteger(item.line)||item.line<1||
            typeof item.source!=="string"||typeof item.message!=="string"||!Object.hasOwn(severity,item.severity))continue;
        const text=(item.source+" ["+item.severity+"]\n"+item.message)
            .replace(/[\x00-\x1f\x7f`~\u202a-\u202e\u2066-\u2069]/g,c=>c==="\n"?"\n":" ").slice(0,2000);
        const key=createHash("sha256").update(JSON.stringify([item.file,item.line,text])).digest("hex");
        all.set(key,{path:item.file,line:item.line,side:"RIGHT",body:"<!-- template-review:"+key+" -->\n~~~text\n"+text+"\n~~~",text,severity:item.severity});
    }
    return [...all.entries()].sort(([,a],[,b])=>severity[a.severity]-severity[b.severity]||a.path.localeCompare(b.path)||a.line-b.line||a.text.localeCompare(b.text));
}
function split(findings,files){
    const lines=new Map(files.filter(f=>typeof f.patch==="string").map(f=>[f.filename,rightLines(f.patch)]));
    const inline=new Map(),outside=[],fileFindings=new Map();
    const changed=new Set(files.filter(f=>f.status!=="removed").map(f=>f.filename));
    for(const [key,item] of inventory(findings)){
        if(lines.get(item.path)?.has(item.line)){
            const {text,severity,...comment}=item;inline.set(key,comment);
        }else if(changed.has(item.path)){
            if(!fileFindings.has(item.path))fileFindings.set(item.path,[]);
            fileFindings.get(item.path).push(item);
        }else outside.push(item);
    }
    // Group findings outside visible hunks into native file-level review threads.
    for(const [path,items] of fileFindings){
        let rows=[],length=0;
        const flush=()=>{
            if(!rows.length)return;
            const text=rows.join("\n\n");
            const key=createHash("sha256").update(JSON.stringify([path,"FILE",text])).digest("hex");
            inline.set(key,{path,subject_type:"file",body:"<!-- template-review:"+key+" -->\n~~~text\n"+text+"\n~~~"});
            rows=[];length=0;
        };
        for(const item of items){
            const row="Line "+item.line+": "+item.text;
            if(length+row.length+2>55000)flush();
            rows.push(row);length+=row.length+2;
        }
        flush();
    }
    return {inline,outside};
}
const escape=value=>String(value).replace(/[&<>"']/g,c=>"&#"+c.charCodeAt(0)+";").replace(/[\r\n]/g," ");
function pages(items,repository,sha){
    if(!items.length)return [];
    const prefix="## Code review – findings outside the PR diff\n\nCurrent revision: ["+sha.slice(0,12)+"](https://github.com/"+repository+"/commit/"+sha+")\n\n";
    const output=[];let body=prefix;
    for(const item of items){
        const url="https://github.com/"+repository+"/blob/"+sha+"/"+item.path.split("/").map(encodeURIComponent).join("/")+"#L"+item.line;
        const row="- <a href=\""+escape(url)+"\"><code>"+escape(item.path)+":"+item.line+"</code></a> – "+escape(item.text)+"\n";
        if(body.length+row.length>58000){output.push(body);body=prefix;}
        body+=row;
    }
    output.push(body);
    return output.map((body,i)=>marker+i+" -->\n"+body);
}
function pageSlot(comment,slug){
    if(comment?.user?.type!=="Bot"||comment.user.login?.toLowerCase()!==slug.toLowerCase()+"[bot]"||!Number.isSafeInteger(comment.id))return null;
    const match=/^<!-- template-live-review:v1:(0|[1-9]\d*) -->\n/.exec(comment.body||"");
    return match?Number(match[1]):null;
}
function pagePlan(desired,existing,slug){
    const slots=new Map(),remove=[];
    for(const comment of existing){
        const slot=pageSlot(comment,slug);
        if(slot===null)continue;
        if(slot>=desired.length||slots.has(slot))remove.push(comment.id);
        else slots.set(slot,comment);
    }
    return {write:desired.flatMap((body,i)=>slots.get(i)?.body===body?[]:[{id:slots.get(i)?.id,body}]),remove};
}
module.exports={safePath,rightLines,inventory,split,pages,pageSlot,pagePlan};
