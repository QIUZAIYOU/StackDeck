const port=Number(process.env.QA_PORT||9228);
let list; for(let i=0;i<60;i++){try{list=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json();if(list.some(t=>t.type==="page"))break;}catch(_){}await new Promise(r=>setTimeout(r,250));}
const page=list.find(t=>t.type==="page"); const ws=new WebSocket(page.webSocketDebuggerUrl); let id=0; const pending=new Map(); let closed=false;
const send=(method,params={})=>new Promise((res)=>{const i=++id;pending.set(i,{res,method});ws.send(JSON.stringify({id:i,method,params}));});
ws.addEventListener("message",e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id).res(m.result||m.error);pending.delete(m.id);}});
ws.addEventListener("close",()=>{closed=true;for(const x of pending.values())x.res({closed:true});pending.clear();});
await new Promise(r=>ws.addEventListener("open",r)); await send("Runtime.enable"); await send("Page.enable");
const ev=async x=>{if(closed)return {closed:true};const r=await Promise.race([send("Runtime.evaluate",{expression:x,awaitPromise:true,returnByValue:true}),new Promise(res=>setTimeout(()=>res({timeout:true}),3000))]);return r?.result?.value??r;};
await send("Page.navigate",{url:"http://tauri.localhost/settings.html"}); await new Promise(r=>setTimeout(r,3600));
console.log("current",JSON.stringify(await ev("window.__TAURI__.core.invoke('get_update_state')")));
console.log("clickCheck",JSON.stringify(await ev("(()=>{const b=document.querySelector('[data-update-action=check]'); if(!b)return false;b.click();return true})()")));
let available=false;
for(let i=0;i<30;i++){await new Promise(r=>setTimeout(r,500));const u=await ev("({region:document.querySelector('#update-region')?.innerText.slice(0,260),install:!!document.querySelector('[data-update-action=install]')})");if(i%3===0)console.log("ui",JSON.stringify(u));if(u&&u.install){available=true;console.log("UI_SHOWS_AVAILABLE");break;}if(closed)break;}
if(available){
  console.log("clickInstall",JSON.stringify(await ev("(()=>{const b=document.querySelector('[data-update-action=install]');b.click();return true})()")));
  for(let i=0;i<30;i++){await new Promise(r=>setTimeout(r,350));const s=await ev("window.__TAURI__.core.invoke('get_update_state')");if(i%2===0||!s||s.closed)console.log("state",JSON.stringify(s));if(!s||s.closed||s.phase==="installing"||s.error)break;}
}
ws.close();
