const port=Number(process.env.QA_PORT||9226);
let list; for(let i=0;i<50;i++){try{list=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json();if(list.some(t=>t.type==="page"))break;}catch(_){}await new Promise(r=>setTimeout(r,250));}
const page=list.find(t=>t.type==="page"); const ws=new WebSocket(page.webSocketDebuggerUrl); let id=0; const pending=new Map();
const send=(method,params={})=>new Promise(res=>{const i=++id;pending.set(i,res);ws.send(JSON.stringify({id:i,method,params}));});
ws.addEventListener("message",e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id)(m.result||m.error);pending.delete(m.id);}});
await new Promise(r=>ws.addEventListener("open",r)); await send("Runtime.enable"); await send("Page.enable");
const ev=async x=>(await send("Runtime.evaluate",{expression:x,awaitPromise:true,returnByValue:true})).result?.value;
await send("Page.navigate",{url:"http://tauri.localhost/settings.html"}); await new Promise(r=>setTimeout(r,2500));
console.log("initial",JSON.stringify(await ev("window.__TAURI__.core.invoke('get_update_state')")));
console.log("check",JSON.stringify(await ev("window.__TAURI__.core.invoke('check_for_update',{manual:true})")));
console.log("settings",JSON.stringify(await ev("window.__TAURI__.core.invoke('get_settings').then(r=>r.settings.update)")));
console.log("savePrefs",JSON.stringify(await ev("window.__TAURI__.core.invoke('set_update_preferences',{autoCheck:true,autoDownload:true,intervalHours:12})")));
console.log("stored",JSON.stringify(await ev("window.__TAURI__.core.invoke('get_settings').then(r=>r.settings.update)")));
console.log("restore",JSON.stringify(await ev("window.__TAURI__.core.invoke('set_update_preferences',{autoCheck:true,autoDownload:false,intervalHours:24}).then(r=>r.ok)")));
await new Promise(r=>setTimeout(r,600));
console.log("ui",JSON.stringify(await ev("({region:document.querySelector('#update-region').innerText.slice(0,240),about:document.querySelector('#about').innerText.includes('v0.10.0'),nav:[...document.querySelectorAll('.side-link')].map(x=>x.textContent.trim()).slice(-2)})")));
ws.close();
