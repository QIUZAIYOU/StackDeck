const port=process.env.QA_PORT||9225;
let list; for(let i=0;i<40;i++){try{list=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json();if(list.some(t=>t.type==="page"))break;}catch(_){}await new Promise(r=>setTimeout(r,250));}
const page=list.find(t=>t.type==="page"); const ws=new WebSocket(page.webSocketDebuggerUrl); let id=0;const pending=new Map();
const send=(method,params={})=>new Promise(res=>{const i=++id;pending.set(i,res);ws.send(JSON.stringify({id:i,method,params}));});
ws.addEventListener("message",e=>{const m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){pending.get(m.id)(m.result||m.error);pending.delete(m.id);}});
await new Promise(r=>ws.addEventListener("open",r));
const ev=async x=>(await send("Runtime.evaluate",{expression:x,awaitPromise:true,returnByValue:true})).result?.value;
await new Promise(r=>setTimeout(r,3500));
console.log("before",JSON.stringify(await ev("({note:document.querySelector('#mode-note').textContent,go:document.querySelector('#go-label').textContent,path:document.querySelector('#path').value})")));
console.log("click",JSON.stringify(await ev("(()=>{document.querySelector('#go').click();return true})()")));
let last=""; for(let i=0;i<180;i++){ await new Promise(r=>setTimeout(r,500)); const s=await ev("({welcome:!document.querySelector('#view-welcome').hidden,progress:!document.querySelector('#view-progress').hidden,finish:!document.querySelector('#view-finish').hidden,error:!document.querySelector('#view-error').hidden,title:document.querySelector('#progress-title').textContent,caption:document.querySelector('#progress-caption').textContent,pct:document.querySelector('#percent').textContent,err:document.querySelector('#error-message').textContent,done:document.querySelector('#done-path').textContent})"); const key=JSON.stringify(s); if(key!==last && (i%4===0 || s.finish || s.error)){ console.log("state",key); last=key; } if(s.finish||s.error){ console.log("RESULT",s.finish?"finish":"error"); break; } }
ws.close();
