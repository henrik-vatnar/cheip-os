// Cheip OS Telegram bot (Cloudflare Worker). Paste worker.min.js (same code, shorter) once: every text, command and keyword is in
// tools/telegram-bot/answers.json; devices come from the site (ports.json), pull requests and news from GitHub.
const G="cheipstudio-cmyk/cheip-os",R="https://raw.githubusercontent.com/"+G+"/main/",API="https://api.github.com/repos/"+G+"/",SITE="https://cheipstudio-cmyk.github.io/cheip-os/";
const get=async(u,j=1)=>{const r=await fetch(u,{headers:{"User-Agent":"cheip-bot"},cf:{cacheTtl:600,cacheEverything:true}});return j?r.json():r.text()};
const tg=(e,m,b)=>fetch("https://api.telegram.org/bot"+e.BOT_TOKEN+"/"+m,{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(b)});
const esc=s=>String(s).replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;");
const low=s=>String(s).toLowerCase().replace(/[^a-z0-9]/g,"");
const last=new Map();let cmds="";
async function sec(t){const h=await crypto.subtle.digest("SHA-256",new TextEncoder().encode("cheip:"+t));return[...new Uint8Array(h)].map(b=>b.toString(16).padStart(2,"0")).join("").slice(0,40)}
const devs=async()=>{try{return(await get(SITE+"ports.json")).devices}catch(e){return[]}};
const prs=async()=>{try{return(await get(API+"pulls?state=open&per_page=50")).filter(p=>p.labels.some(l=>l.name=="device")||/^devices?:/i.test(p.title))}catch(e){return[]}};
const line=(A,d)=>(A.marks[d.status]||A.marks.progress)+" <b>"+esc(d.name)+"</b>"+(d.maintainer?" by "+esc(d.maintainer):"");
async function ports(A){
  const D=await devs(),P=await prs();let s="";
  for(const[k,h]of[["ready",A.head.official],["testing",A.head.testing]]){const x=D.filter(d=>d.status==k);if(x.length)s+="<b>"+h+"</b>\n"+x.map(d=>line(A,d)).join("\n")+"\n\n"}
  if(P.length)s+="<b>"+A.head.prs+"</b>\n"+P.map(x=>A.marks.progress+" <a href=\""+x.html_url+"\">"+esc(x.title)+"</a> by "+esc(x.user.login)).join("\n")+"\n\n";
  try{const i=(await get(API+"issues?state=open&labels="+encodeURIComponent("port: in progress")+"&per_page=50")).filter(x=>!x.pull_request);
    if(i.length)s+="<b>"+A.head.announced+"</b>\n"+i.map(x=>"• <a href=\""+x.html_url+"\">"+esc(x.title)+"</a> ("+esc((x.assignee||x.user).login)+")").join("\n")+"\n\n"}catch(e){}
  return s.trim()}
async function device(A,q){
  const D=await devs(),k=low(q),d=D.find(d=>low(d.name).includes(k)||low(d.id)==k||low(d.folder||"")==k);
  if(!d){const p=(await prs()).find(x=>low(x.title).includes(k));return p?A.marks.progress+" <a href=\""+p.html_url+"\">"+esc(p.title)+"</a> by "+esc(p.user.login)+"\n\n"+A.device_pr:A.device_none}
  const f=l=>l.map(x=>A.features[x]||x.replace(/-/g," ")).join(", ");
  return line(A,d)+"\n\n"+(d.works.length?"✅ "+f(d.works)+"\n":"")+(d.missing.length?"⏳ "+f(d.missing)+"\n":"")
    +(d.folder?"📂 <a href=\"https://github.com/"+G+"/tree/main/devices/"+d.folder+"\">"+A.head.folder+"</a>\n":"")+"\n"+(A["device_"+d.status]||A.device_progress)}
async function news(A,v){
  const c=await get(R+"CHANGELOG.md",0),parts=c.split(/^## /m).slice(1),p=(v&&parts.find(x=>x.startsWith(v)))||parts[0];if(!p)return"";
  const[h,...b]=p.split("\n");return"🆕 <b>Cheip OS "+esc(h.trim())+"</b>\n\n"+esc(b.join("\n").trim().slice(0,2400)).replace(/^- /gm,"• ")}
async function fill(A,s,t){
  const v=(t.match(/\d+\.\d+\.\d+/)||[])[0],D=s.includes("{official}")?await devs():[];
  const r={official:()=>D.filter(d=>d.status=="ready").map(d=>esc(d.name)).join(", "),ports:()=>ports(A),news:()=>news(A,v),
    version:async()=>(await get(R+"STABLE",0)).trim(),commands:()=>A.commands.map(c=>"/"+c[0]+" · "+c[1]).join("\n")};
  for(const k in r)if(s.includes("{"+k+"}"))s=s.split("{"+k+"}").join(await r[k]());return s}
export default{async fetch(q,e){
  const u=new URL(q.url);const pm=u.pathname.match(/^\/ports\/([a-z0-9-]+(?:-boot\.img|-manifest\.json|-\d{4}\.gz))$/);if(pm){const h={"Access-Control-Allow-Origin":"*","Access-Control-Allow-Methods":"GET","Cache-Control":"public, max-age=600"};if(q.method=="OPTIONS")return new Response(null,{headers:h});const r=await fetch("https://github.com/"+G+"/releases/download/ports/"+pm[1],{headers:{"User-Agent":"cheip-bot"},cf:{cacheTtl:600,cacheEverything:true}});for(const k of["content-type","content-length"]){const v=r.headers.get(k);if(v)h[k]=v}return new Response(r.body,{status:r.status,headers:h})}if(!e.BOT_TOKEN)return new Response("BOT_TOKEN missing");const S=await sec(e.BOT_TOKEN);
  const A=await get(R+"tools/telegram-bot/answers.json"),menu=()=>tg(e,"setMyCommands",{commands:A.commands.map(c=>({command:c[0],description:c[1]}))});
  if(u.pathname=="/setup"){const r=await tg(e,"setWebhook",{url:u.origin+"/hook",secret_token:S,allowed_updates:["message"]});await menu();
    return new Response((await r.json()).ok?"Bot ready":"Setup failed")}
  if(u.pathname!="/hook"||q.headers.get("X-Telegram-Bot-Api-Secret-Token")!=S)return new Response("Cheip OS bot");
  const m=(await q.json().catch(()=>({}))).message;if(!m)return new Response("ok");
  if(JSON.stringify(A.commands)!=cmds){cmds=JSON.stringify(A.commands);await menu()}
  const say=t=>t&&tg(e,"sendMessage",{chat_id:m.chat.id,text:t.slice(0,4000),parse_mode:"HTML",reply_to_message_id:m.message_id,disable_web_page_preview:true});
  if(m.new_chat_members){const n=m.new_chat_members.filter(x=>!x.is_bot).map(x=>esc(x.first_name)).join(", ");if(n)await say(await fill(A,A.welcome.replace("{name}",n),""));return new Response("ok")}
  const t=(m.text||m.caption||"").trim(),c=t.match(/^\/([a-z]+)(?:@\w+)?\s*(.*)$/is);
  if(c){const k=c[1].toLowerCase()=="start"?"help":c[1].toLowerCase(),arg=c[2].trim();
    if(k=="device"&&arg)await say(await device(A,arg));else if(typeof A[k]=="string")await say(await fill(A,A[k],arg));return new Response("ok")}
  if(!(t.includes("?")||new RegExp(A.question,"i").test(t))||t.length<6)return new Response("ok");
  for(const[k,re]of A.rules)if(new RegExp(re,"i").test(t)){const id=m.chat.id+k;if(Date.now()-(last.get(id)||0)<9e5)break;last.set(id,Date.now());await say(await fill(A,A[k],t));break}
  return new Response("ok")}};
