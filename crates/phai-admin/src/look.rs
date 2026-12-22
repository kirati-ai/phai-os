//! The look of the pages (docs/blueprint.md 2.6, the owner 2026-12-02: "เหมือนหยดน้ำ ของ apple และ
//! theme สีเขียวดำ"): water-drop glass on black with emerald light. Glass needs something behind it
//! to bend, so the page's sky is black with slow green glows; every panel and the menu is a
//! floating capsule of clear glass with a bright rim on top and a darker one below. A button is
//! the drop of water every Phai screen has (phai-surface's `modern::drop_button`; the owner,
//! 2026-12-06: "เปลี่ยน ทั้ง project ให้เป้นปุ่มเดียวกัน"): slim, clear, a light along its top, emerald in
//! the water for the page's action, no glow; a danger button clear water with red words. This is all CSS
//! and works with no JavaScript; `glass.js` (WebGL, where the device has it) adds the moving light
//! and the refraction. Old phones without backdrop blur get solid dark-green glass instead.

pub const STYLE: &str = r#":root{--g:#2bff8a;--g2:#00c46a;--ink:#eafff3;--dim:rgba(225,255,236,.62);--line:rgba(255,255,255,.08)}
*{box-sizing:border-box}
html{background:#000}
body{margin:0;min-height:100vh;font-family:system-ui,'Noto Sans Thai','Leelawadee UI',Tahoma,sans-serif;font-size:18px;line-height:1.6;color:var(--ink);background:transparent;padding-bottom:120px}
.sky{position:fixed;inset:-25%;z-index:-2;pointer-events:none;background:
radial-gradient(38% 32% at 18% 14%,rgba(30,255,140,.50),transparent 70%),
radial-gradient(34% 30% at 86% 26%,rgba(0,210,115,.40),transparent 70%),
radial-gradient(52% 42% at 62% 92%,rgba(0,150,75,.55),transparent 70%),
radial-gradient(24% 20% at 36% 58%,rgba(140,255,200,.20),transparent 70%),
url(/phai/grove.svg) center/cover no-repeat,#000;
animation:drift 40s ease-in-out infinite alternate}
@keyframes drift{from{transform:translate3d(0,0,0) rotate(0)}to{transform:translate3d(-4%,3%,0) rotate(4deg)}}
@media (prefers-reduced-motion:reduce){.sky{animation:none}}
.gl .sky{display:none}
.gl .glass,.gl table,.gl .qr,.gl fieldset,.gl .panel,.gl nav,.gl .brand,.gl .sign,.gl input[name=pin],.gl input[name=hostname],.gl .bar{background:linear-gradient(165deg,rgba(255,255,255,.13) 0%,rgba(0,0,0,.18) 40%,rgba(0,0,0,.30) 75%,rgba(40,255,140,.06) 100%);-webkit-backdrop-filter:blur(4px) saturate(125%);backdrop-filter:blur(4px) saturate(125%)}
#glass3d{position:fixed;inset:0;width:100vw;height:100vh;z-index:-1;pointer-events:none}
.glass,table,.qr,fieldset,.panel,nav,.brand,.sign,input[name=pin],input[name=hostname],.bar{
background:linear-gradient(165deg,rgba(255,255,255,.17) 0%,rgba(255,255,255,.05) 38%,rgba(255,255,255,.03) 62%,rgba(140,255,200,.09) 100%);
-webkit-backdrop-filter:blur(16px) saturate(190%) brightness(1.08);backdrop-filter:blur(16px) saturate(190%) brightness(1.08);
border:1px solid rgba(255,255,255,.16);
box-shadow:inset 0 1.5px 0 rgba(255,255,255,.5),inset 0 -1px 0 rgba(0,0,0,.4),inset 1px 0 0 rgba(255,255,255,.12),inset 0 0 26px rgba(43,255,138,.08),0 14px 40px rgba(0,0,0,.6),0 0 0 .5px rgba(43,255,138,.18)}
@supports not ((backdrop-filter:blur(1px)) or (-webkit-backdrop-filter:blur(1px))){
.glass,table,.qr,fieldset,.panel,nav,.brand,.sign,input[name=pin],input[name=hostname],.bar{background:rgba(14,40,26,.94)}}
header{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:.6em;padding:14px 16px 0}.brand b,.sign,.sign button{white-space:nowrap}
.brand{display:flex;align-items:center;gap:.45em;padding:6px 16px 6px 8px;border-radius:999px;color:var(--ink);text-decoration:none}
.brand b{font-size:1.15em;letter-spacing:.02em;text-shadow:0 0 14px rgba(43,255,138,.6)}
.sign{display:flex;align-items:center;margin:0;padding:6px 14px;border-radius:999px;color:var(--ink);text-decoration:none;font-size:.9em}
.sign button{all:unset;cursor:pointer;display:flex;align-items:center}
.sign.here{color:var(--g)}
nav{position:fixed;left:50%;bottom:16px;transform:translateX(-50%);z-index:5;display:flex;gap:2px;padding:6px;border-radius:999px;max-width:calc(100vw - 20px)}
nav a{display:flex;flex-direction:column;align-items:center;gap:1px;padding:7px 14px 5px;border-radius:999px;color:var(--dim);text-decoration:none;font-size:.72em;white-space:nowrap}
nav a .i{margin:0}
nav a.here{color:var(--g);background:radial-gradient(120% 140% at 50% 0%,rgba(43,255,138,.30),rgba(43,255,138,.10));box-shadow:inset 0 1px 0 rgba(255,255,255,.35),0 0 18px rgba(43,255,138,.30);text-shadow:0 0 10px rgba(43,255,138,.7)}
main{max-width:40em;margin:0 auto;padding:18px 16px}
h1{font-size:1.45em;font-weight:650;color:var(--ink);text-shadow:0 0 18px rgba(43,255,138,.35)}
.big{display:flex;align-items:center;gap:.25em;font-size:2.8em;font-weight:750;margin:.15em 0;line-height:1.15}
.ok{color:#3dff97;text-shadow:0 0 22px rgba(43,255,138,.75),0 0 2px #b7ffd8}
.ok .i,.good .i,.phai-label.success .i{filter:drop-shadow(0 0 10px rgba(43,255,138,.8))}
.warn{color:#ffc65c;text-shadow:0 0 20px rgba(255,180,60,.6)}
.why{color:#ffc65c;font-weight:600;margin:0}#fine,#warn,#words{display:flex;align-items:center;gap:.25em;font-size:min(2.8em,15vw);font-weight:750;margin:.15em 0;line-height:1.15}#fine{color:#3dff97;text-shadow:0 0 22px rgba(43,255,138,.75),0 0 2px #b7ffd8}#warn,#why{color:#ffc65c;text-shadow:0 0 20px rgba(255,180,60,.6)}#fine svg,#warn svg{width:1.15em;height:1.15em;flex:none;filter:drop-shadow(0 0 10px rgba(43,255,138,.8))}#why{font-weight:600;margin:0;font-size:1em}#qr{display:block;margin:1.2em auto .6em;background:#fff;padding:8px;border-radius:8px;box-shadow:0 0 24px rgba(43,255,138,.35)}.phai-label.center{text-align:center;margin:.15em 0}.phai-label.dim{color:var(--dim);font-size:.9em}#note{display:block;margin:.6em 0 .2em}#note:has(+#thanks){display:inline;margin:0 .4em 0 0}#thanks{display:inline-flex}
table{width:100%;border-collapse:separate;border-spacing:0;border-radius:12px;overflow:hidden;margin:1em 0}
th,td{text-align:left;padding:.62em .95em;border-bottom:1px solid var(--line);vertical-align:top}
tr:last-child th,tr:last-child td{border-bottom:0}
th{color:var(--dim);font-weight:500;width:42%}
th .i{color:var(--g);filter:drop-shadow(0 0 6px rgba(43,255,138,.6))}
.qr{display:flex;flex-direction:column;gap:.7em;align-items:center;text-align:center;width:max-content;max-width:100%;box-sizing:border-box;margin:1em auto;border-radius:12px;padding:16px 20px}
.qr img{flex:none;background:#fff;padding:8px;border-radius:8px;box-shadow:0 0 24px rgba(43,255,138,.35)}
.qr p{min-width:0;margin:0;overflow-wrap:anywhere}
th{white-space:nowrap}
@media (max-width:480px){.qr img,#qr{width:118px;height:118px}th,td{padding:.55em .75em}body{font-size:17px}}@media (max-width:300px){table.phai-list,table.phai-list tbody,table.phai-list tr,table.phai-list th,table.phai-list td{display:block;width:auto}table.phai-list th,table.phai-list td{border:0;padding:.1em .7em}table.phai-list tr{padding:.4em 0;border-bottom:1px solid var(--line)}table.phai-list tr:last-child{border-bottom:0}}
.note,.phai-label.muted{color:var(--dim);font-size:.85em}small{color:var(--dim)}
.bad,.phai-label.danger{color:#ff8a8a;font-weight:600;text-shadow:0 0 16px rgba(255,80,80,.45)}
.good,.phai-label.success{color:#3dff97;font-weight:600;text-shadow:0 0 16px rgba(43,255,138,.55)}
form{margin:1em 0}label{display:block;margin:.7em 0}
.panel{border-radius:12px;padding:.75em 1.15em;margin:1em 0}.label{color:var(--dim);font-size:.85em;margin-bottom:.15em}
.pick{padding:.35em 0}.phai-form .phai-edit{display:block}.phai-form .phai-edit input{width:100%;max-width:30em;box-sizing:border-box}ul.phai-list{list-style:none;padding:0;margin:.3em 0}ul.phai-list li{padding:.35em 0}.phai-form select{max-width:100%}input[type=radio],input[type=checkbox]{accent-color:var(--g);transform:scale(1.25);margin-right:.4em}
input[name=pin],input[name=hostname]{font:inherit;font-size:1.4em;padding:.4em .8em;width:100%;max-width:12em;border-radius:10px;color:var(--ink);letter-spacing:.15em;outline:none}
input[name=pin]:focus,input[name=hostname]:focus{border-color:rgba(43,255,138,.6);box-shadow:inset 0 1.5px 0 rgba(255,255,255,.4),0 0 0 3px rgba(43,255,138,.28),0 0 24px rgba(43,255,138,.45)}
main button{font:inherit;font-size:1em;font-weight:500;padding:.42em 1.5em;margin:.4em .4em .4em 0;border-radius:999px;cursor:pointer;color:var(--ink);
background:linear-gradient(180deg,rgba(16,185,129,.50),rgba(16,185,129,.38));
-webkit-backdrop-filter:blur(2px) saturate(150%);backdrop-filter:blur(2px) saturate(150%);border:1px solid rgba(255,255,255,.22);
box-shadow:inset 0 1px 0 rgba(255,255,255,.45),inset 0 -1px 0 rgba(0,0,0,.25),0 1px 2px rgba(0,0,0,.35),0 3px 8px rgba(0,0,0,.25);
display:inline-flex;align-items:center}
main button:hover{background:linear-gradient(180deg,rgba(16,185,129,.62),rgba(16,185,129,.48))}
main button:active{transform:scale(.97)}
main button.danger{background:linear-gradient(180deg,rgba(255,255,255,.07),rgba(255,255,255,.03));color:#ff8a8a;border-color:rgba(255,160,160,.30)}
main button.flat{background:none;box-shadow:none;border-color:rgba(255,255,255,.14);padding:.25em .9em;font-size:.9em}
main button.flat:hover{background:rgba(255,255,255,.08)}
main button.link{display:flex;align-items:center;gap:.35em;margin:1em auto .3em;background:none;box-shadow:none;border:0;padding:.2em .4em;color:var(--accent,#3dff97);text-decoration:underline;text-underline-offset:3px;font-size:1em;white-space:nowrap}
main button.link:hover{color:#b7ffd8}
#cert_print{font-family:ui-monospace,Consolas,monospace;font-size:.82em;line-height:1.35;margin:.1em 0 .6em}#cert_how{font-size:.85em;line-height:1.5;margin:0 0 .8em}
main button.tiny{padding:.1em .35em;margin:0 .5em 0 .1em;border:none}main button.tiny .i{margin:0}
main button,td.one{white-space:nowrap}td.acts{white-space:nowrap;text-align:right}
@media (max-width:340px){nav a{padding:8px 10px}nav a span{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}}
@media (max-width:640px){nav{width:max-content}nav a{flex:0 1 auto;min-width:0;padding:6px 5px 5px;white-space:nowrap;text-align:center;line-height:1.15;font-size:.66em}table.cards,table.cards tbody,table.cards tr,table.cards td{display:block;width:auto}table.cards tr:first-child{display:none}
table.cards tr{padding:.5em 0;border-bottom:1px solid var(--line)}table.cards td{border:none;padding:.15em .8em}td.acts{text-align:left;white-space:normal}}
form.inline{display:inline;margin:0}form.row{display:flex;flex-wrap:wrap;gap:.4em;align-items:center}
main input:not([type=hidden]):not([type=radio]):not([type=checkbox]):not([name=pin]):not([name=hostname]),main select{font:inherit;padding:.35em .8em;border-radius:8px;color:var(--ink);
background:rgba(0,0,0,.28);border:1px solid rgba(255,255,255,.16);outline:none;min-width:0;max-width:100%}
main select option{background:#062b19;color:var(--ink)}
main textarea{display:block;width:100%;max-width:30em;min-height:5.5em;margin:.2em 0 .8em;box-sizing:border-box;font:inherit;font-size:.9em;padding:.5em .8em;border-radius:8px;color:var(--ink);background:rgba(0,0,0,.35);border:1px solid var(--line);outline:none;resize:vertical;overflow-wrap:anywhere}
main textarea:focus,main input:focus,main select:focus{border-color:rgba(43,255,138,.6)}
a.button{padding:.42em 1.2em;border-radius:999px;border:1px solid rgba(255,255,255,.14);text-decoration:none}
h2{margin-top:1.6em}h3{margin:1.2em 0 .3em}
main button.danger:hover{background:linear-gradient(180deg,rgba(255,90,90,.24),rgba(255,90,90,.14))}
.bar{height:1.3em;border-radius:999px;overflow:hidden;padding:3px}
.bar div{height:100%;border-radius:999px;background:linear-gradient(90deg,#00b05a,#45ff9b);box-shadow:0 0 16px rgba(43,255,138,.7)}
a{color:#7dffb8}
.i{vertical-align:-.2em;margin-right:.35em;flex:none}
@media (min-width:760px){body{padding-bottom:0}nav{position:static;transform:none;margin:0 auto;width:max-content}header{max-width:60em;margin:0 auto}}
"#;
