//! The look of the pages (docs/blueprint.md 2.6, the owner 2026-12-02: "เหมือนหยดน้ำ ของ apple และ
//! theme สีเขียวดำ"): modern green-black-glass admin console floating over a misty bamboo forest.
//! Every panel, card, and menu is a frosted emerald-tinted glass surface with a 12px corner radius,
//! soft layered shadows, hairline top highlight, and crisp thin dividers. On the status page,
//! `#facts` transforms into a responsive dashboard grid highlighting uptime, memory, and load.
//! A button is the slim water-drop shared across Phai screens (`phai-surface`'s `modern::drop_button`),
//! kept strictly on one line at 375px / 100% / 200%. Pure CSS works with no JavaScript; `glass.js`
//! (WebGL, where available) adds the live bamboo grove with optical depth-of-field and lens refraction.

pub const STYLE: &str = r#":root{
--g:#2bff8a;
--g2:#00c46a;
--g-soft:rgba(43,255,138,.12);
--g-line:rgba(120,255,180,.20);
--ink:#ecfff4;
--dim:rgba(218,248,230,.72);
--muted:rgba(205,240,221,.68);
--line:rgba(255,255,255,.09);
--bg-glass:linear-gradient(160deg,rgba(255,255,255,.11) 0%,rgba(6,28,16,.58) 38%,rgba(4,18,10,.72) 100%);
--bg-glass-gl:linear-gradient(160deg,rgba(255,255,255,.11) 0%,rgba(5,22,12,.48) 42%,rgba(3,14,8,.62) 100%);
--shadow:0 14px 38px rgba(0,0,0,.52),0 2px 8px rgba(0,0,0,.32);
--rim:inset 0 1px 0 rgba(255,255,255,.32),inset 0 -1px 0 rgba(0,0,0,.38),inset 1px 0 0 rgba(255,255,255,.09),inset 0 0 24px rgba(43,255,138,.05);
--radius:12px
}
*{box-sizing:border-box}
html{background:#010904;color-scheme:dark}
body{margin:0;min-height:100vh;font-family:system-ui,'Noto Sans Thai','Leelawadee UI',Tahoma,-apple-system,sans-serif;font-size:17px;line-height:1.55;color:var(--ink);background:transparent;padding-bottom:108px;-webkit-font-smoothing:antialiased;text-rendering:optimizeLegibility}

/* Layered bamboo forest fallback (CSS + local grove.svg; zero external assets) */
.sky{position:fixed;inset:0;z-index:-2;pointer-events:none;background:
radial-gradient(52% 42% at 22% 8%,rgba(43,255,138,.28),transparent 68%),
radial-gradient(46% 38% at 84% 88%,rgba(0,175,92,.24),transparent 70%),
linear-gradient(180deg,rgba(2,14,8,.30) 0%,rgba(2,16,9,.22) 45%,rgba(1,8,4,.68) 100%),
url(/phai/grove.svg) center/cover no-repeat,#010904;
animation:drift 46s ease-in-out infinite alternate}
.sky::after{content:"";position:fixed;inset:0;pointer-events:none;background:
linear-gradient(118deg,transparent 14%,rgba(130,255,190,.07) 24%,transparent 36%),
linear-gradient(116deg,transparent 46%,rgba(80,255,160,.05) 54%,transparent 64%)}
@keyframes drift{from{transform:scale(1.03) translate3d(0,0,0)}to{transform:scale(1.07) translate3d(-1.4%,.8%,0)}}
@media (prefers-reduced-motion:reduce){.sky{animation:none;transform:none}}
.gl .sky{display:none}
#glass3d{position:fixed;inset:0;width:100vw;height:100vh;z-index:-1;pointer-events:none}

/* Frosted emerald glass surfaces */
.glass,.card,table,.qr,fieldset,.panel,nav,.brand,.sign,input[name=pin],input[name=hostname],.bar{
background:var(--bg-glass);
-webkit-backdrop-filter:blur(18px) saturate(165%) brightness(1.04);
backdrop-filter:blur(18px) saturate(165%) brightness(1.04);
border:1px solid rgba(175,255,212,.14);
box-shadow:var(--rim),var(--shadow)}
.gl .glass,.gl .card,.gl table,.gl .qr,.gl fieldset,.gl .panel,.gl nav,.gl .brand,.gl .sign,.gl input[name=pin],.gl input[name=hostname],.gl .bar{
background:var(--bg-glass-gl);
-webkit-backdrop-filter:blur(10px) saturate(140%);
backdrop-filter:blur(10px) saturate(140%)}
@supports not ((backdrop-filter:blur(1px)) or (-webkit-backdrop-filter:blur(1px))){
.glass,.card,table,.qr,fieldset,.panel,nav,.brand,.sign,input[name=pin],input[name=hostname],.bar{
background:rgba(7,26,16,.93)}}

/* Reusable dashboard card */
.card{border-radius:var(--radius);padding:16px 18px;margin:1em 0;transition:border-color .18s ease,transform .18s ease}
.card:hover{border-color:rgba(120,255,180,.28)}

/* Top header bar */
header{display:flex;align-items:center;justify-content:space-between;gap:10px;padding:14px 16px 0;max-width:62em;margin:0 auto}
.brand,.sign,.sign button{white-space:nowrap;flex-shrink:0}
.brand{display:flex;align-items:center;gap:8px;padding:6px 16px 6px 8px;border-radius:999px;color:var(--ink);text-decoration:none;transition:border-color .18s ease}
.brand:hover{border-color:var(--g-line)}
.brand img{display:block;flex:none;border-radius:8px}
.brand b{font-size:1.05em;font-weight:650;letter-spacing:.01em;text-shadow:0 0 14px rgba(43,255,138,.45)}
.sign{display:inline-flex;align-items:center;margin:0;padding:7px 14px;border-radius:999px;color:var(--ink);text-decoration:none;font-size:.88em;font-weight:500;line-height:1.2;transition:border-color .18s ease,background .18s ease}
.sign:hover{border-color:var(--g-line)}
.sign button{all:unset;cursor:pointer;display:inline-flex;align-items:center;line-height:1.2;white-space:nowrap}
.sign.here{color:var(--g);border-color:rgba(43,255,138,.36)}

/* Floating navigation capsule (mobile bottom, desktop top) */
nav{position:fixed;left:50%;bottom:14px;transform:translateX(-50%);z-index:10;display:flex;align-items:center;gap:3px;padding:5px;border-radius:999px;max-width:calc(100vw - 16px);overflow-x:auto;scrollbar-width:none;-webkit-overflow-scrolling:touch}
nav::-webkit-scrollbar{display:none}
nav a{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:2px;flex:0 0 auto;padding:7px 13px 6px;border-radius:999px;color:var(--dim);text-decoration:none;font-size:.73em;font-weight:500;line-height:1.15;white-space:nowrap;transition:color .16s ease,background .16s ease}
nav a:hover{color:var(--ink);background:rgba(255,255,255,.06)}
nav a .i{margin:0}
nav a.here{color:#baffd7;background:linear-gradient(180deg,rgba(43,255,138,.28),rgba(0,180,92,.14));box-shadow:inset 0 1px 0 rgba(255,255,255,.32),0 0 14px rgba(43,255,138,.22);border:1px solid rgba(43,255,138,.26)}

/* Main content container */
main{max-width:60em;margin:0 auto;padding:18px 16px 28px}
h1{font-size:1.5em;font-weight:700;letter-spacing:-.01em;margin:.25em 0 .45em;color:var(--ink);text-shadow:0 2px 14px rgba(0,0,0,.45)}
h2{font-size:1.18em;font-weight:650;margin:1.5em 0 .5em;color:var(--ink);padding-bottom:.3em;border-bottom:1px solid var(--line)}
h3{font-size:1.02em;font-weight:600;margin:1.15em 0 .35em;color:var(--ink)}
p{margin:.55em 0}

/* Status verdict headline */
.big{display:flex;align-items:center;gap:.28em;font-size:2.45em;font-weight:750;margin:.12em 0;line-height:1.18}
.ok{color:#45ffa0;text-shadow:0 0 22px rgba(43,255,138,.55),0 1px 2px rgba(0,0,0,.6)}
.ok .i,.good .i,.phai-label.success .i{filter:drop-shadow(0 0 10px rgba(43,255,138,.65))}
.warn{color:#ffcb66;text-shadow:0 0 20px rgba(255,180,60,.48)}
.why{color:#ffcb66;font-weight:600;margin:0}
#fine,#warn,#words{display:flex;align-items:center;gap:.28em;font-size:min(2.35em,11.5vw);font-weight:750;margin:.18em 0 .22em;line-height:1.2}
#fine{color:#49ffa2;text-shadow:0 0 24px rgba(43,255,138,.50),0 2px 10px rgba(0,0,0,.55)}
#warn,#why{color:#ffcb66;text-shadow:0 0 18px rgba(255,180,60,.45)}
#fine svg,#warn svg{margin:0;width:1.08em;height:1.08em;flex:none;filter:drop-shadow(0 0 10px rgba(43,255,138,.62))}
#warn svg{filter:drop-shadow(0 0 10px rgba(255,190,70,.65))}
#why{font-weight:600;margin:0 0 .6em;font-size:.98em}

/* Tables & dashboard KPI cards */
table{width:100%;border-collapse:separate;border-spacing:0;border-radius:var(--radius);overflow:hidden;margin:1em 0;font-variant-numeric:tabular-nums}
th,td{text-align:left;padding:.68em .95em;border-bottom:1px solid var(--line);vertical-align:top}
tr:last-child th,tr:last-child td{border-bottom:0}
th{color:var(--dim);font-weight:500;width:40%;white-space:nowrap}
th .i{color:var(--g);filter:drop-shadow(0 0 5px rgba(43,255,138,.45))}
td{color:var(--ink)}

/* Status page (#facts): CSS-only modern dashboard card grid without altering HTML */
table#facts{display:block;background:none;border:0;box-shadow:none;-webkit-backdrop-filter:none;backdrop-filter:none;overflow:visible;margin:.85em 0 1.2em}
table#facts tbody{display:grid;grid-template-columns:1fr;gap:10px}
table#facts tr{display:flex;flex-direction:column;justify-content:center;gap:4px;padding:13px 16px;border-radius:var(--radius);background:var(--bg-glass);border:1px solid rgba(175,255,212,.14);box-shadow:var(--rim),var(--shadow);-webkit-backdrop-filter:blur(16px) saturate(160%);backdrop-filter:blur(16px) saturate(160%);transition:border-color .16s ease}
.gl table#facts tr{background:var(--bg-glass-gl);-webkit-backdrop-filter:blur(10px) saturate(140%);backdrop-filter:blur(10px) saturate(140%)}
table#facts tr:hover{border-color:rgba(120,255,180,.30)}
table#facts th,table#facts td{display:block;width:auto;border:0;padding:0}
table#facts th{display:flex;align-items:center;gap:2px;font-size:.80em;font-weight:500;color:var(--dim);letter-spacing:.01em}
table#facts td{font-size:1.03em;font-weight:600;color:var(--ink);font-variant-numeric:tabular-nums;overflow-wrap:anywhere}
/* Highlight the 3 primary KPI rows from status.rs: เปิดมาแล้ว (4), หน่วยความจำ (5), ภาระเครื่อง (6) */
table#facts tr:nth-child(4),table#facts tr:nth-child(5),table#facts tr:nth-child(6){
background:linear-gradient(155deg,rgba(43,255,138,.14) 0%,rgba(6,32,18,.64) 55%,rgba(3,16,9,.78) 100%);
border-color:rgba(80,255,160,.26);padding:15px 17px}
table#facts tr:nth-child(4) td,table#facts tr:nth-child(5) td,table#facts tr:nth-child(6) td{
font-size:1.08em;font-weight:700;color:#e6fff1;letter-spacing:-.01em}
@media (min-width:680px){
table#facts tbody{grid-template-columns:repeat(6,1fr);gap:12px}
table#facts tr:nth-child(1),table#facts tr:nth-child(2),table#facts tr:nth-child(3){grid-column:span 2}
table#facts tr:nth-child(4),table#facts tr:nth-child(5),table#facts tr:nth-child(6){grid-column:span 2;min-height:94px;justify-content:center}
table#facts tr:nth-child(7){grid-column:1 / -1;flex-direction:row;align-items:center;justify-content:space-between;padding:11px 16px}
table#facts tr:nth-child(7) td{font-size:.95em;color:var(--dim);font-weight:500}
}
@supports not ((backdrop-filter:blur(1px)) or (-webkit-backdrop-filter:blur(1px))){
table#facts tr{background:rgba(7,26,16,.93)}}

/* QR card */
.qr{display:flex;flex-direction:column;gap:.7em;align-items:center;text-align:center;width:max-content;max-width:100%;margin:1.1em auto;border-radius:var(--radius);padding:18px 22px}
.qr img,#qr{flex:none;background:#fff;padding:8px;border-radius:10px;box-shadow:0 8px 24px rgba(0,0,0,.42),0 0 0 1px rgba(43,255,138,.28)}
#qr{display:block;margin:1.2em auto .55em}
.qr p{min-width:0;margin:0;overflow-wrap:anywhere}

/* Labels & helper text */
.phai-label.center{text-align:center;margin:.18em 0}
.phai-label.dim{color:var(--dim);font-size:.88em}
.phai-label.mono{font-family:ui-monospace,Consolas,monospace;font-size:.95em;letter-spacing:.08em}
.note,.phai-label.muted{color:var(--dim);font-size:.85em}
small{color:var(--muted)}
.bad,.phai-label.danger{color:#ff9494;font-weight:600;text-shadow:0 0 14px rgba(255,80,80,.35)}
.good,.phai-label.success{color:#45ffa0;font-weight:600;text-shadow:0 0 14px rgba(43,255,138,.40)}
#note{display:block;margin:.75em 0 .2em}
#note:has(+#thanks){display:inline;margin:0 .5em 0 0}
#thanks{display:inline-flex;vertical-align:middle}
#cert_print{font-family:ui-monospace,Consolas,monospace;font-size:.80em;line-height:1.4;margin:.15em 0 .6em;overflow-wrap:anywhere}
#cert_how{font-size:.84em;line-height:1.55;margin:0 0 .9em}

/* Forms & panels */
form{margin:1em 0}
form.inline{display:inline;margin:0}
form.row{display:flex;flex-wrap:wrap;gap:.45em;align-items:center}
label{display:block;margin:.68em 0;color:var(--ink)}
.panel,fieldset{border-radius:var(--radius);padding:.9em 1.15em;margin:1em 0}
legend{color:var(--dim);font-size:.88em;padding:0 .45em;font-weight:500}
.label{color:var(--dim);font-size:.84em;margin-bottom:.2em}
.pick{padding:.35em 0}
.phai-form .phai-edit{display:block}
.phai-form .phai-edit input{width:100%;max-width:30em}
ul.phai-list{list-style:none;padding:0;margin:.35em 0}
ul.phai-list li{padding:.42em 0;border-bottom:1px solid var(--line)}
ul.phai-list li:last-child{border-bottom:0}
.phai-form select{max-width:100%}
input[type=radio],input[type=checkbox]{accent-color:var(--g);transform:scale(1.2);margin-right:.45em;vertical-align:middle}
input[name=pin],input[name=hostname]{font:inherit;font-size:1.35em;padding:.42em .8em;width:100%;max-width:12em;border-radius:10px;color:var(--ink);letter-spacing:.12em;outline:none}
input[name=pin]:focus,input[name=hostname]:focus{border-color:rgba(43,255,138,.62);box-shadow:inset 0 1px 0 rgba(255,255,255,.35),0 0 0 3px rgba(43,255,138,.24),0 0 20px rgba(43,255,138,.28)}
main input:not([type=hidden]):not([type=radio]):not([type=checkbox]):not([name=pin]):not([name=hostname]),main select{
font:inherit;padding:.4em .82em;border-radius:9px;color:var(--ink);background:rgba(2,14,8,.56);border:1px solid rgba(175,255,212,.18);outline:none;min-width:0;max-width:100%;transition:border-color .15s ease,box-shadow .15s ease}
main select option{background:#052414;color:var(--ink)}
main textarea{display:block;width:100%;max-width:30em;min-height:5.5em;margin:.25em 0 .85em;font:inherit;font-size:.9em;padding:.52em .82em;border-radius:10px;color:var(--ink);background:rgba(2,14,8,.58);border:1px solid var(--line);outline:none;resize:vertical;overflow-wrap:anywhere}
main textarea:focus,main input:focus,main select:focus{border-color:rgba(43,255,138,.58);box-shadow:0 0 0 3px rgba(43,255,138,.18)}

/* Water-drop buttons (strict single-line everywhere) */
main button,a.button{
font:inherit;font-size:.95em;font-weight:550;line-height:1.25;padding:.44em 1.25em;margin:.35em .4em .35em 0;border-radius:999px;cursor:pointer;color:var(--ink);text-decoration:none;
display:inline-flex;align-items:center;justify-content:center;gap:.3em;white-space:nowrap;flex-shrink:0;max-width:100%;
background:linear-gradient(180deg,rgba(16,185,129,.52),rgba(8,140,94,.42));
-webkit-backdrop-filter:blur(4px) saturate(150%);backdrop-filter:blur(4px) saturate(150%);
border:1px solid rgba(180,255,215,.26);
box-shadow:inset 0 1px 0 rgba(255,255,255,.42),inset 0 -1px 0 rgba(0,0,0,.28),0 2px 6px rgba(0,0,0,.32);
transition:background .15s ease,border-color .15s ease,transform .1s ease}
main button:hover,a.button:hover{background:linear-gradient(180deg,rgba(20,205,142,.64),rgba(10,158,106,.52));border-color:rgba(160,255,205,.42)}
main button:active,a.button:active{transform:scale(.97)}
main button .i,a.button .i{margin:0}
main button.danger{background:linear-gradient(180deg,rgba(255,90,90,.12),rgba(140,20,20,.10));color:#ff9b9b;border-color:rgba(255,150,150,.32)}
main button.danger:hover{background:linear-gradient(180deg,rgba(255,90,90,.24),rgba(180,35,35,.18));border-color:rgba(255,170,170,.48)}
main button.flat{background:rgba(255,255,255,.04);box-shadow:inset 0 1px 0 rgba(255,255,255,.12);border-color:rgba(255,255,255,.16);padding:.3em .95em;font-size:.88em}
main button.flat:hover{background:rgba(255,255,255,.10);border-color:rgba(180,255,215,.30)}
main button.link{display:inline-flex;align-items:center;justify-content:center;gap:.35em;margin:.8em auto .35em;background:none;box-shadow:none;-webkit-backdrop-filter:none;backdrop-filter:none;border:0;padding:.25em .5em;color:var(--accent,#45ffa0);text-decoration:underline;text-underline-offset:3px;font-size:.94em;white-space:nowrap}
main button.link:hover{color:#c2ffdf}
main button#cert{display:flex;width:fit-content}
main button.tiny{padding:.18em .42em;margin:0 .45em 0 .1em;border:none;background:rgba(255,255,255,.06);box-shadow:none}
main button.tiny:hover{background:rgba(43,255,138,.18)}
td.one{white-space:nowrap}
td.acts{white-space:nowrap;text-align:right}

/* Progress bar */
.bar{height:1.15em;border-radius:999px;overflow:hidden;padding:3px}
.bar div{height:100%;border-radius:999px;background:linear-gradient(90deg,#00b05a,#45ff9b);box-shadow:0 0 14px rgba(43,255,138,.55);transition:width .35s ease}
progress{width:100%;height:14px;border-radius:999px;accent-color:var(--g);background:rgba(2,14,8,.6)}

a{color:#7affb8;text-underline-offset:3px}
a:hover{color:#c2ffdf}
.i{vertical-align:-.19em;margin-right:.32em;flex:none}

/* Desktop navigation at top */
@media (min-width:760px){
body{padding-bottom:24px}
header{padding:16px 20px 10px}
nav{position:static;transform:none;margin:0 auto 4px;width:max-content;gap:3px;padding:5px 6px}
nav a{flex-direction:row;gap:5px;padding:7px 11px;font-size:.80em}
main{padding:16px 20px 32px}
}
@media (min-width:980px){
nav{gap:4px}
nav a{gap:6px;padding:7px 14px;font-size:.82em}
}

/* Mobile & 375px single-line ergonomics */
@media (max-width:640px){
body{font-size:16px}
header{padding:12px 12px 0;gap:8px}
.brand{padding:5px 12px 5px 6px;gap:6px}
.brand b{font-size:.98em}
.sign{padding:6px 11px;font-size:.82em}
main{padding:14px 12px 20px}
nav{padding:4px;gap:0;width:max-content;max-width:calc(100vw - 10px)}
nav a{padding:6px 4px 5px;font-size:.66em}
table.cards,table.cards tbody,table.cards tr,table.cards td{display:block;width:auto}
table.cards tr:first-child{display:none}
table.cards tr{padding:.55em 0;border-bottom:1px solid var(--line)}
table.cards td{border:none;padding:.15em .8em}
td.acts{text-align:left;white-space:normal}
}
@media (max-width:480px){
.qr img,#qr{width:128px;height:128px}
th,td{padding:.56em .75em}
main button,a.button{padding:.42em 1.0em}
}
@media (max-width:340px){
nav a{padding:8px 10px}
nav a span{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}
table.phai-list,table.phai-list tbody,table.phai-list tr,table.phai-list th,table.phai-list td{display:block;width:auto}
table.phai-list th,table.phai-list td{border:0;padding:.12em .7em}
table.phai-list tr{padding:.42em 0;border-bottom:1px solid var(--line)}
table.phai-list tr:last-child{border-bottom:0}
}
"#;
