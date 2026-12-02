//! The look of the pages: one stylesheet (docs/blueprint.md 3, green water-drop glass). Thai text
//! uses the phone's own Thai font; the icons and the mark are in `icons`.

pub const STYLE: &str = "*{box-sizing:border-box}\
body{margin:0;font-family:system-ui,'Noto Sans Thai','Leelawadee UI',Tahoma,sans-serif;font-size:18px;line-height:1.6;color:#1b2b22;background:#eef6f1}\
header{display:flex;flex-wrap:wrap;align-items:center;gap:.5em;padding:.5em 1em;background:#17804a;color:#fff}\
header b{font-size:1.2em;margin-right:.5em}\
nav{display:flex;flex-wrap:wrap;gap:.25em;flex:1}\
nav a,.sign{color:#fff;text-decoration:none;padding:.25em .6em;border-radius:.4em}\
nav a.here,.sign.here{background:rgba(255,255,255,.25)}\
form.sign{margin:0}form.sign button{background:transparent;border:1px solid rgba(255,255,255,.6);margin:0;padding:.2em .6em;font-size:.9em}\
main{max-width:40em;margin:0 auto;padding:1em}\
h1{font-size:1.4em;color:#17804a}\
.big{font-size:2.6em;font-weight:bold;margin:.2em 0}.ok{color:#17804a}.warn{color:#b86e00}\
.why{color:#b86e00;font-weight:bold;margin:0}\
table{width:100%;border-collapse:collapse;background:#fff;border-radius:.6em;overflow:hidden;margin:1em 0}\
th,td{text-align:left;padding:.45em .7em;border-bottom:1px solid #e1ece5;vertical-align:top}th{color:#557a64;font-weight:normal;width:38%}\
.qr{display:flex;gap:1em;align-items:center;background:#fff;border-radius:.6em;padding:.8em}.qr img{flex:none}\
.note{color:#6b8576;font-size:.85em}small{color:#6b8576}\
.bad{color:#b3261e;font-weight:bold}.good{color:#17804a;font-weight:bold}\
form{margin:1em 0}label{display:block;margin:.6em 0}fieldset{border:1px solid #cfe3d6;border-radius:.6em;background:#fff}\
.pick{padding:.3em 0}\
input[name=pin],input[name=hostname]{font-size:1.4em;padding:.3em .5em;width:100%;max-width:12em;border:2px solid #9cc9ad;border-radius:.4em;letter-spacing:.15em}\
button{font:inherit;font-size:1.05em;padding:.55em 1.4em;margin:.4em .4em .4em 0;border:0;border-radius:.5em;background:#17804a;color:#fff}\
button.danger{background:#b3261e}\
.bar{height:1.2em;background:#d6e9dd;border-radius:.6em;overflow:hidden}.bar div{height:100%;background:#17804a}\
a{color:#17804a}\
.i{vertical-align:-.2em;margin-right:.35em;flex:none}.big .i{vertical-align:-.25em}th .i{color:#17804a}\n";
