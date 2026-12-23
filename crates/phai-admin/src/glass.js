// Phai's water-drop glass in 3D (docs/admin.md 2, docs/blueprint.md 2.6): a WebGL layer behind the
// page draws a realistic misty bamboo forest with optical depth-of-field (far blurred, near crisp),
// diagonal sunbeams piercing through the canopy, drifting forest motes, and bends light at the edges
// of every glass panel as a lens would with a specular rim following pointer/tilt.
// Nothing on the page needs it: without WebGL, context loss, or JavaScript off, CSS glass + grove.svg stay.
(function () {
  'use strict';
  var canvas = document.createElement('canvas');
  canvas.id = 'glass3d';
  var gl = canvas.getContext('webgl', { alpha: false, antialias: false, premultipliedAlpha: false });
  if (!gl) return;
  var MAX = 16;
  var vs = 'attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}';
  var fs = [
    'precision mediump float;',
    'uniform vec2 res;uniform float t;uniform vec2 tilt;uniform int n;',
    'uniform vec4 rect[' + MAX + '];uniform float rad[' + MAX + '];',
    'float h1(float n){return fract(sin(n*127.1+31.7)*43758.5453);}',
    'float noise(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);',
    '  float a=h1(i.x+i.y*57.),b=h1(i.x+1.+i.y*57.),c=h1(i.x+(i.y+1.)*57.),d=h1(i.x+1.+(i.y+1.)*57.);',
    '  return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);}',
    // Arching lance-shaped bamboo leaf with soft depth-of-field edge
    'vec3 leaf(vec2 p,float a,float l,float w,float soft,vec3 c,vec3 col){',
    '  float s=sin(a),k=cos(a);vec2 v=vec2(k*p.x+s*p.y,-s*p.x+k*p.y);',
    '  v.y-=v.x*v.x*1.75;',
    '  if(v.x<-soft||v.x>l+soft)return col;',
    '  float tx=clamp(v.x/l,0.,1.);',
    '  float e=w*pow(max(sin(3.14159*tx),0.),.72);',
    '  float m=1.-smoothstep(max(e-soft,0.),e+soft,abs(v.y));',
    '  m*=smoothstep(-soft,soft*.8,v.x)*(1.-smoothstep(l-soft*.8,l+soft,v.x));',
    '  if(m<=.002)return col;',
    '  float rib=1.-smoothstep(0.,max(e*.2,soft*.5),abs(v.y));',
    '  vec3 lc=c*(.68+.34*tx)+c*rib*.28;',
    '  return mix(col,lc,m);',
    '}',
    // Volumetric diagonal sunbeam shaft
    'float beam(vec2 u,float x0,float slope,float halfW){',
    '  float d=abs((u.x-x0)-u.y*slope);',
    '  float shaft=1.-smoothstep(halfW*.15,halfW,d);',
    '  float fade=smoothstep(1.18,.02,u.y)*smoothstep(-.25,.12,u.y);',
    '  return shaft*fade;',
    '}',
    'vec3 sky(vec2 q){',
    '  vec2 u=q/res.y;float ar=res.x/res.y;',
    // Dusk emerald forest gradient + canopy sun glow from upper-left
    '  vec2 sunPos=vec2(ar*.24+.06*sin(t*.04)+tilt.x*.03,-.04);',
    '  float sunGlow=exp(-1.85*dot(u-sunPos,u-sunPos));',
    '  float lowGlow=exp(-2.8*max(1.-u.y,0.));',
    '  vec3 col=mix(vec3(.004,.024,.014),vec3(.022,.115,.060),smoothstep(.95,-.1,u.y));',
    '  col+=vec3(.04,.34,.16)*sunGlow+vec3(.01,.07,.035)*lowGlow;',
    // Diagonal sunbeams through the upper canopy
    '  float ray=0.;',
    '  ray+=beam(u,ar*.16+.02*sin(t*.07)+tilt.x*.02,.42,.15)*.95;',
    '  ray+=beam(u,ar*.40+.015*cos(t*.06)+tilt.x*.015,.44,.11)*.70;',
    '  ray+=beam(u,ar*.64-.02*sin(t*.05)+tilt.x*.01,.40,.13)*.55;',
    '  col+=vec3(.12,.48,.26)*ray*.42;',
    // Four bamboo depth planes: 0 far blurred -> 3 near sharp framing stalks
    '  for(int L=0;L<4;L++){',
    '    float fl=float(L);',
    '    float sp=.145+fl*.118;',
    '    float w=.020+fl*.017;',
    '    float edgeSoft=mix(.026,.0022,fl/3.);',
    '    float x=u.x+(tilt.x*.018+sin(t*.045)*.004)*(fl+1.)+fl*.41;',
    '    float cell=floor(x/sp);',
    '    vec3 base=mix(vec3(.022,.13,.065),vec3(.075,.39,.20),(fl+1.)/4.);',
    '    float fog=pow(1.-fl/3.35,1.25);',
    '    vec3 mistCol=mix(vec3(.010,.055,.030),vec3(.045,.24,.125),clamp(sunGlow+ray*.6,0.,1.));',
    '    for(int k=-1;k<=1;k++){',
    '      float c=cell+float(k);',
    '      float r1=h1(c*1.7+fl*13.),r2=h1(c*3.1+fl*7.),r3=h1(c*5.3+fl*3.);',
    '      if(r3<.20)continue;',
    '      float ww=w*(.72+.58*r2);',
    // Organic lean + gentle breeze sway anchored near the base
    '      float lean=(r2-.5)*.055*(u.y-.5);',
    '      float sway=sin(t*.38+r1*6.283)*.0075*(1.-u.y)*(fl*.45+.45);',
    '      float cx=(c+.18+.64*r1)*sp+lean+sway;',
    // Keep foreground center slightly calmer so dashboard glass cards remain legible
    '      float screenX=cx-(tilt.x*.018+sin(t*.045)*.004)*(fl+1.)-fl*.41;',
    '      if(L==3&&abs(screenX-ar*.5)<ar*.24&&r3<.78)continue;',
    '      float d=(x-cx)/(ww*.5);',
    '      float nh=.175+.075*r2+fl*.04;',
    '      float culmAlpha=1.-smoothstep(1.-edgeSoft*12.,1.+edgeSoft*12.,abs(d));',
    '      if(culmAlpha>.003){',
    '        float cld=clamp(d,-1.,1.);',
    '        float nr=sqrt(max(1.-cld*cld,0.));',
    '        float f=fract((u.y+r1)/nh);',
    '        float nodeDark=smoothstep(0.,.018,f)*smoothstep(1.,.982,f);',
    '        float nodeRidge=smoothstep(.968,.994,f)*(1.-smoothstep(.994,1.,f));',
    '        float fiber=.94+.06*sin(d*24.+r1*10.);',
    '        vec3 s=base*(.20+.80*nr)*fiber;',
    // Backlight rim from upper-left sun
    '        s+=vec3(.38,1.,.62)*pow(max(-cld,0.),5.5)*.34*(fl/3.+.30);',
    '        s+=vec3(.12,.45,.25)*pow(max(cld,0.),6.)*.10;',
    '        s*=.52+.48*nodeDark;',
    '        s+=vec3(.34,.92,.56)*nodeRidge*.26*nr*(.3+.7*(fl/3.));',
    '        s=mix(s,mistCol,fog*.62);',
    '        col=mix(col,s,culmAlpha*mix(.52,.92,fl/3.));',
    '      }',
    // Leaves on midground and foreground bamboo nodes
    '      if(fl>.8){',
    '        float ny=floor((u.y+r1)/nh);',
    '        for(int m=0;m<2;m++){',
    '          float nn=ny+float(m);',
    '          float rl=h1(nn*9.7+c*2.3+fl);',
    '          if(rl<.46)continue;',
    '          float side=rl>.73?1.:-1.;',
    '          vec2 b=vec2(cx+side*ww*.36,nn*nh-r1);',
    '          vec2 p=vec2(x,u.y)-b;',
    '          float flut=sin(t*.9+nn+rl*5.)*.045;',
    '          vec3 lcol=mix(base*1.12,mistCol,fog*.58);',
    '          float ll=.058+.038*fl;',
    '          float lsoft=mix(.006,.0016,fl/3.);',
    '          col=leaf(p*vec2(side,1.),.30+.28*rl+flut,ll,ll*.115,lsoft,lcol,col);',
    '          col=leaf(p*vec2(side,1.),.82+.22*rl-flut*.7,ll*.84,ll*.105,lsoft,lcol*.90,col);',
    '          col=leaf(p*vec2(-side,1.),.52+.24*rl+flut*.6,ll*.86,ll*.105,lsoft,lcol*.84,col);',
    '        }',
    '      }',
    '    }',
    // Atmospheric mist sheet rising softly between depth layers
    '    if(L<3){',
    '      float mWave=.04*noise(vec2(u.x*2.4+t*.03+fl*3.,fl*2.));',
    '      float mH=smoothstep(.25,.98,u.y+mWave)*(.20-fl*.04);',
    '      col=mix(col,mistCol,mH);',
    '    }',
    '  }',
    // Soft glowing floating forest motes catching the sunbeams
    '  float motes=0.;',
    '  for(int j=0;j<8;j++){',
    '    float fj=float(j);',
    '    float mx=fract(h1(fj*7.3)+t*.006*(.4+h1(fj*2.1))+tilt.x*.02)*ar;',
    '    float my=fract(h1(fj*4.1)-t*.012*(.3+h1(fj*3.7)));',
    '    float md=length(u-vec2(mx,my));',
    '    motes+=smoothstep(.018,0.,md)*(.12+.22*ray)*(.5+.5*sin(t*1.2+fj*2.1));',
    '  }',
    '  col+=vec3(.65,1.,.80)*motes;',
    // Subtle dark vignette for sharp glass card legibility
    '  vec2 vc=(q-res*.5)/res.y;',
    '  float vig=1.-.48*dot(vc,vc);',
    '  return col*.68*vig;',
    '}',
    // Signed distance to a rounded rectangle (x,y,w,h in pixels, y down)
    'float sdr(vec2 q,vec4 r,float k){vec2 c=r.xy+r.zw*.5;vec2 d=abs(q-c)-r.zw*.5+k;return length(max(d,0.))+min(max(d.x,d.y),0.)-k;}',
    'void main(){',
    '  vec2 q=vec2(gl_FragCoord.x,res.y-gl_FragCoord.y);',
    '  vec2 off=vec2(0.);float rim=0.;',
    '  for(int i=0;i<' + MAX + ';i++){',
    '    if(i>=n)break;',
    '    float d=sdr(q,rect[i],rad[i]);',
    '    if(d<0.){',
    '      float e=.65;vec2 g=vec2(sdr(q+vec2(e,0.),rect[i],rad[i])-sdr(q-vec2(e,0.),rect[i],rad[i]),sdr(q+vec2(0.,e),rect[i],rad[i])-sdr(q-vec2(0.,e),rect[i],rad[i]));',
    '      vec2 nrm=normalize(g+1e-5);',
    '      float lens=1.-smoothstep(0.,18.,-d);',
    '      off-=nrm*lens*lens*18.;',
    '      float sp=pow(max(dot(nrm,normalize(vec2(-.38,-1.)+tilt*.6)),0.),3.2);',
    '      rim+=sp*(1.-smoothstep(0.,3.,-d))*.68+lens*.032;',
    '    }',
    '  }',
    '  vec3 c=sky(q+off);',
    '  c+=vec3(.70,1.,.84)*rim;',
    '  gl_FragColor=vec4(c,1.);',
    '}'
  ].join('\n');
  function sh(type, src) {
    var s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (gl.getShaderParameter(s, gl.COMPILE_STATUS)) return s;
    if (window.console) console.warn('phai glass: ' + gl.getShaderInfoLog(s));
    return null;
  }
  var v = sh(gl.VERTEX_SHADER, vs), f = sh(gl.FRAGMENT_SHADER, fs);
  if (!v || !f) return;
  var prog = gl.createProgram();
  gl.attachShader(prog, v);
  gl.attachShader(prog, f);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return;
  gl.useProgram(prog);
  var buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  var loc = gl.getAttribLocation(prog, 'p');
  gl.enableVertexAttribArray(loc);
  gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
  var U = {};
  ['res', 't', 'tilt', 'n', 'rect', 'rad'].forEach(function (k) { U[k] = gl.getUniformLocation(prog, k); });
  var root = document.documentElement;
  document.body.insertBefore(canvas, document.body.firstChild);
  if (!/\bgl\b/.test(root.className)) root.className += (root.className ? ' ' : '') + 'gl';
  var lost = false;
  // back to the CSS glass over the still picture (/phai/grove.svg)
  function plain() {
    lost = true;
    root.className = root.className.replace(/\bgl\b/g, '').trim();
    if (canvas.parentNode) canvas.parentNode.removeChild(canvas);
  }
  canvas.addEventListener('webglcontextlost', function (e) {
    e.preventDefault();
    plain();
  });
  var scale = Math.min(window.devicePixelRatio || 1, 1.5) * 0.72;
  var tilt = [0, 0], want = [0, 0];
  window.addEventListener('deviceorientation', function (e) {
    if (e.gamma == null) return;
    want = [Math.max(-1, Math.min(1, e.gamma / 35)), Math.max(-1, Math.min(1, (e.beta - 45) / 35))];
  }, { passive: true });
  window.addEventListener('pointermove', function (e) {
    want = [(e.clientX / innerWidth - .5) * 1.4, (e.clientY / innerHeight - .5) * 1.4];
  }, { passive: true });
  // the status page's facts are a card a row, so the lens goes round each row, not the whole table
  var sel = 'table:not(#facts),#facts tr,.qr,.panel,.card,nav,.brand,.sign,main button:not(.link),input[name=pin],input[name=hostname],.bar';
  function size() {
    canvas.width = Math.max(1, Math.round(innerWidth * scale));
    canvas.height = Math.max(1, Math.round(innerHeight * scale));
    gl.viewport(0, 0, canvas.width, canvas.height);
  }
  window.addEventListener('resize', size, { passive: true });
  size();
  var still = window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches;
  var start = performance.now(), last = 0, slow = 0, eased = 0;
  // an old phone or computer that cannot keep up (20 late frames, less the ones on time): a coarser
  // picture twice, then the still one, so the page itself never drags
  function pace(gap) {
    if (gap > 1000) return;
    slow = Math.max(0, slow + (gap > 80 ? 1 : -1));
    if (slow < 20) return;
    slow = 0;
    eased++;
    if (eased > 2) return plain();
    scale *= .6;
    size();
  }
  function frame(now) {
    if (lost) return;
    if (!document.hidden && now - last > 33) {
      if (last) pace(now - last);
      if (lost) return;
      last = now;
      tilt[0] += (want[0] - tilt[0]) * .08;
      tilt[1] += (want[1] - tilt[1]) * .08;
      var els = document.querySelectorAll(sel), r = new Float32Array(MAX * 4), k = new Float32Array(MAX), n = 0;
      for (var i = 0; i < els.length && n < MAX; i++) {
        var b = els[i].getBoundingClientRect();
        if (b.bottom < 0 || b.top > innerHeight || b.width < 8 || b.height < 8) continue;
        var cs = getComputedStyle(els[i]);
        r.set([b.left * scale, b.top * scale, b.width * scale, b.height * scale], n * 4);
        k[n] = Math.min(parseFloat(cs.borderTopLeftRadius) || 0, b.height / 2, b.width / 2) * scale;
        n++;
      }
      gl.uniform2f(U.res, canvas.width, canvas.height);
      gl.uniform1f(U.t, still ? 0 : (now - start) / 1000);
      gl.uniform2f(U.tilt, tilt[0], tilt[1]);
      gl.uniform1i(U.n, n);
      gl.uniform4fv(U.rect, r);
      gl.uniform1fv(U.rad, k);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
})();
