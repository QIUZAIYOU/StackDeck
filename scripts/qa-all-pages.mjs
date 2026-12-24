const port=Number(process.env.QA_PORT||9230);
let list;for(let i=0;i<80;i++){try{list=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json();if(list.some(t=>t.type==="page"))break;}catch(_){}await new Promise(r=>setTimeout(r,250));}
const page=list.find(t=>t.type==="page");const ws=new WebSocket(page.webSocketDebuggerUrl);let id=0;const pending=new Map();
const send=(method,params={})=>new Promise(res=>{const i=++id;pending.set(i,res);ws.send(JSON.stringify({id:i,method,params}));});
ws.addEventListener("message",e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id)(m.result||m.error);pending.delete(m.id);}});
await new Promise(r=>ws.addEventListener("open",r));await send("Runtime.enable");await send("Page.enable");
const ev=async x=>(await send("Runtime.evaluate",{expression:x,awaitPromise:true,returnByValue:true})).result?.value;
const pages=["all","uninstall","installers","migrate","drivers","updates","install","capture","sources","discover","activity","history","settings"];
for(const name of pages){
  await send("Page.navigate",{url:"http://tauri.localhost/"+name+".html"});
  await new Promise(r=>setTimeout(r,120));
  const early=await ev("({booting:document.documentElement.hasAttribute('data-booting'), bootVisible:!!document.querySelector('#sd-boot')&&getComputedStyle(document.querySelector('#sd-boot')).display!=='none'})");
  let done=false;for(let i=0;i<120;i++){const b=await ev("document.documentElement.hasAttribute('data-booting')");if(b===false){done=true;break;}await new Promise(r=>setTimeout(r,200));}
  const info=await ev("({title:document.title,meta:document.querySelector('.topmeta')?.textContent||'',h1:document.querySelector('.page-inner h1')?.textContent||'',rows:document.querySelectorAll('.soft-list .soft,.gh-card,.panel-body .detect-row').length,empty:!!document.querySelector('.state-card'),text:document.querySelector('.page-inner')?.innerText.slice(0,150)||'',err:[...document.querySelectorAll('#sd-boot strong')].map(x=>x.textContent).join('')})");
  console.log(name,JSON.stringify({early,done,...info}));
}
ws.close();
