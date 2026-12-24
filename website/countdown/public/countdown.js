// phai-os.monrak.net while it counts down: the clock, the light on the logo, the comments.
"use strict";
const $=i=>document.getElementById(i),two=n=>String(n).padStart(2,"0"),eng=document.documentElement.lang==="en";
// the server's clock, not the visitor's
const at=Date.parse("2026-12-25T00:00:00+07:00"),ahead=(+document.body.dataset.now||Date.now())-Date.now();
let over=0;
// at the hour: look every few seconds (not everyone at once) and go in as soon as the site stands here in this page's place
function enter(){setTimeout(async()=>{try{const r=await fetch(location.href,{cache:"no-store"});if(r.ok&&!(await r.text()).includes("/countdown.js"))return location.reload();}catch(e){}enter();},2000+Math.random()*4000);}
function tick(){const t=Math.max(0,Math.ceil((at-Date.now()-ahead)/1000));
 $("d").textContent=two(Math.floor(t/86400));$("h").textContent=two(Math.floor(t/3600)%24);$("m").textContent=two(Math.floor(t/60)%60);$("s").textContent=two(t%60);
 if(!t&&!over){over=1;$("head").textContent=$("head").dataset.open;enter();}}
tick();setInterval(tick,250);
const jokes=[["🕳️ เจอรูใหม่อีก 😑","🕳️ Found another hole 😑"],["☕ เจ้านายไปกินกาแฟ","☕ The boss went for coffee"],["🤖 AI แคปจอให้ สวยกว่าคนแคป","🤖 AI takes better screenshots than people"],["🍺 เจ้านายไปกินเบียร์","🍺 The boss went for a beer"],["😴 เจ้านายหลับ (ตีสี่)","😴 The boss is asleep (4 am)"],["⏰ เจ้านายตื่น!","⏰ The boss is up!"],["🧱 kernel 42%... (ยังอยู่)","🧱 kernel 42%... (still)"]];let j=0;
function joke(){const li=document.createElement("li");li.textContent=jokes[j++%jokes.length][+eng];$("now").append(li);while($("now").children.length>5)$("now").firstChild.remove();}
for(let i=0;i<5;i++)joke();setInterval(joke,3500);

// a computer that cannot draw it at twenty pictures a second gets the still grove, then a still light too
let rest=false;
function watch(){if(document.hidden)return setTimeout(watch,3000);let n=0;const t0=performance.now();(function f(){n++;const d=performance.now()-t0;if(d<3000)return requestAnimationFrame(f);if(document.hidden||n/d*1000>=20)return;
 if(back.src.includes("/grove.webp")){back.src=back.dataset.still;setTimeout(watch,1500);}else rest=true;})();}
// the grove moves once the page is up: not on a small screen, not for one who asks for less motion or less data
const back=document.querySelector("#back img");back.dataset.still=back.src;
if(innerWidth>700&&!matchMedia("(prefers-reduced-motion: reduce)").matches&&!(navigator.connection&&navigator.connection.saveData))addEventListener("load",()=>{const m=new Image();m.onload=()=>{back.src=m.src;setTimeout(watch,2000);};m.src=back.dataset.moving;});

// comments: the newest first, thirty at a time. Words are only ever put in as text.
const list=$("list"),when=ms=>new Date(+ms).toLocaleString(eng?"en-GB":"th-TH",{day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"});
for(const w of list.querySelectorAll("time"))w.textContent=when(w.dataset.at);
const cheers={boss:["🧑‍💻 เชียร์เจ้านาย","🧑‍💻 Cheers for the boss"],ai:["🤖 เชียร์ AI","🤖 Cheers for the AI"]};
function row(k){const box=document.createElement("div"),w=document.createElement("time"),p=document.createElement("p");box.className="said";box.dataset.id=k.id;w.textContent=when(k.at);p.textContent=k.say;if(cheers[k.side]){const i=document.createElement("i");i.textContent=cheers[k.side][+eng];box.append(i);}box.append(w,p);return box;}
function score(s){const most=Math.max(s.boss,s.ai,1);for(const w of["boss","ai"]){$(w).max=most;$(w).value=s[w];$(w+"n").textContent=s[w].toLocaleString();}}
// the comments that came since, put on top; a page left behind by more than thirty starts again from the newest
function fresh(s){score(s);const first=list.firstElementChild,top=first?+first.dataset.id:0,come=s.items.filter(k=>k.id>top);if(come.length===s.items.length&&first){list.replaceChildren(...come.map(row));count(s.count,s.more);}else{list.prepend(...come.map(row));count(s.count,first?undefined:s.more);}}
// the others' cheers move the bars: asked for now and then, only while the page is looked at
async function look(){if(!document.hidden&&!$("send").disabled){try{const r=await fetch("/comments");if(r.ok&&!$("send").disabled)fresh(await r.json());}catch(e){}}setTimeout(look,15000+Math.random()*10000);}
setTimeout(look,15000+Math.random()*10000);
function count(n,more){$("count").textContent=n?n.toLocaleString()+(eng?(n===1?" comment":" comments"):" ความเห็น"):"";if(more!==undefined)$("more").hidden=!more;}
count(+list.dataset.count,list.dataset.more==="true");
$("more").onclick=async()=>{const m=$("more"),last=list.lastElementChild;m.disabled=true;try{const r=await fetch("/comments?before="+(last?last.dataset.id:""));if(!r.ok)throw 0;const s=await r.json();for(const k of s.items)list.append(row(k));count(s.count,s.more);score(s);}catch(e){$("told").textContent=eng?"Could not load more. Please try again.":"โหลดเพิ่มไม่ได้ ลองใหม่อีกครั้งนะครับ";}m.disabled=false;};
$("f").onsubmit=async e=>{e.preventDefault();const f=$("f"),b=$("send"),told=$("told");if(!$("say").value.trim()||b.disabled)return;b.disabled=true;told.textContent=eng?"Sending…":"กำลังส่ง…";
 try{const r=await fetch(f.getAttribute("action"),{method:"POST",headers:{"X-Say":"1"},body:new URLSearchParams(new FormData(f))});if(!r.ok)throw 0;const a=await r.json();told.textContent=a.words;
  if(a.ok){$("say").value="";fresh(a.said);list.scrollTop=0;}}
 catch(x){told.textContent=eng?"Could not send. Your words are still here, please try again.":"ส่งไม่ได้ ข้อความยังอยู่ ลองใหม่อีกครั้งนะครับ";}b.disabled=false;};

const c=$("grove"),g=c.getContext("2d"),still=matchMedia("(prefers-reduced-motion: reduce)").matches;let W,H;
function size(){W=c.width=innerWidth;H=c.height=innerHeight;}
const fly=Array.from({length:26},(_,i)=>({x:(i*.618)%1,y:(i*.377)%1,p:i*1.7,c:["255,225,120","92,240,143","255,120,130","90,220,240"][i%4]}));
function flies(t){for(const f of fly){const x=((f.x+Math.sin(t/7000+f.p)*.05)*W),y=((f.y+Math.cos(t/9000+f.p)*.06)*H),a=.25+.6*Math.pow(Math.sin(t/1300+f.p),2),q=g.createRadialGradient(x,y,0,x,y,9);if(Math.abs(x-W/2)<230&&y+scrollY<430)continue;q.addColorStop(0,`rgba(${f.c},${a})`);q.addColorStop(1,`rgba(${f.c},0)`);g.fillStyle=q;g.fillRect(x-9,y-9,18,18);}}
// light from outside, its source never seen, passes slowly over the logo: it falls on the ring and the canes, the shadow on the other side
const mk=$("mark"),P1=document.querySelectorAll(".p1"),P2=document.querySelectorAll(".p2");
function lamps(t){const a=-1.57+Math.sin(t/3800-.9)*1.15,b=1.57+Math.sin(t/5200)*.9,r=158,x=Math.cos(a)*r,y=Math.sin(a)*r,u=Math.cos(b)*150,v=Math.sin(b)*150;
 for(const p of P1){p.setAttribute("x",120+x);p.setAttribute("y",120+y);}for(const p of P2){p.setAttribute("x",120+u);p.setAttribute("y",120+v);}
 $("shade").setAttribute("transform",`translate(${-x*.075} ${-y*.075})`);
 const c=mk.style;c.setProperty("--dx",50+x*.28+"%");c.setProperty("--dy",50+y*.28+"%");c.setProperty("--x",50+x*.13+"%");c.setProperty("--y",50+y*.13+"%");}
lamps(0);
let last=0,n=0;function run(t){if(rest)return;if(t-last>40){last=t;g.clearRect(0,0,W,H);flies(t);if(n++%2&&scrollY<420)lamps(t);}requestAnimationFrame(run);}
addEventListener("resize",size);size();if(!still)requestAnimationFrame(run);
