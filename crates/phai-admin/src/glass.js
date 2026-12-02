// Phai's water-drop glass in 3D (docs/admin.md 2, docs/blueprint.md 2.6): a WebGL layer behind the
// page draws the emerald light the glass floats in, bends it at the edges of every glass panel as
// a lens would, and puts a specular rim on them that follows the phone's tilt (or the pointer).
// Nothing on the page needs it: without WebGL, or with JavaScript off, the CSS glass stays.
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
    // a bamboo grove at dusk, drawn (no picture): four depths of culms with round shading, nodes
    // and leaves, emerald light through them from behind, fog between the depths, a slow sway
    'float h1(float n){return fract(sin(n*127.1)*43758.5453);}',
    'vec3 leaf(vec2 p,float a,float l,float w,vec3 c,vec3 col){',
    '  float s=sin(a),k=cos(a);vec2 v=vec2(k*p.x+s*p.y,-s*p.x+k*p.y);',
    '  v.y-=v.x*v.x*1.6;',
    '  if(v.x<0.||v.x>l)return col;',
    '  float e=w*pow(sin(3.1416*v.x/l),.7);',
    '  if(abs(v.y)>e)return col;',
    '  float rib=1.-smoothstep(0.,e*.18,abs(v.y));',
    '  return c*(.75+.25*v.x/l)+c*rib*.35;',
    '}',
    'vec3 sky(vec2 q){',
    '  vec2 u=q/res.y;float ar=res.x/res.y;',
    '  vec2 lc=vec2(ar*.5+.15*sin(t*.03),-.05);',
    '  float bl=exp(-2.2*dot(u-lc,u-lc));',
    '  vec3 col=vec3(.01,.30,.13)*bl+vec3(0.,.035,.018)+vec3(0.,.12,.05)*exp(-4.*(1.-u.y));',
    '  for(int L=0;L<4;L++){',
    '    float fl=float(L);',
    '    float sp=.20+fl*.11,w=.020+fl*.020;',
    '    float x=u.x+(tilt.x*.025+sin(t*.04)*.006)*(fl+1.)+fl*.37;',
    '    float cell=floor(x/sp);',
    '    vec3 base=mix(vec3(.015,.10,.045),vec3(.09,.50,.24),(fl+1.)/4.);',
    '    float fog=(3.-fl)/3.;',
    '    vec3 haze=col;',
    '    for(int k=-1;k<=1;k++){',
    '      float c=cell+float(k);',
    '      float r1=h1(c*1.7+fl*13.),r2=h1(c*3.1+fl*7.),r3=h1(c*5.3+fl*3.);',
    '      if(r3<.22)continue;',
    '      float ww=w*(.7+.6*r2);',
    '      float sway=sin(t*.35+r1*6.28)*.010*(1.-u.y)*(fl*.5+.5);',
    '      float cx=(c+.2+.6*r1)*sp+sway;',
    '      float d=(x-cx)/(ww*.5);',
    '      float nh=.17+.08*r2+fl*.04;',
    '      if(abs(d)<1.){',
    '        float nr=sqrt(1.-d*d);',
    '        float f=fract((u.y+r1)/nh);',
    '        float node=smoothstep(0.,.014,f)*smoothstep(1.,.986,f);',
    '        vec3 s=base*(.22+.78*nr)+vec3(.45,1.,.65)*pow(max(-d,0.),7.)*.30*(fl/3.+.35);',
    '        s*=.50+.50*node;',
    '        s+=vec3(.3,.9,.5)*smoothstep(.975,1.,f)*.22*nr;',
    '        col=mix(s,haze+vec3(0.,.16,.08)*bl,fog*.55);',
    '      }',
    '      if(fl>.5){',
    '        float ny=floor((u.y+r1)/nh);',
    '        for(int m=0;m<2;m++){',
    '          float nn=ny+float(m);',
    '          float rl=h1(nn*9.7+c*2.3+fl);',
    '          if(rl<.45)continue;',
    '          vec2 b=vec2(cx,nn*nh-r1);',
    '          vec2 p=vec2(x,u.y)-b;',
    '          vec3 lcol=mix(base*1.15,haze+vec3(0.,.16,.08)*bl,fog*.55);',
    '          float side=rl>.72?1.:-1.;',
    '          float ll=.06+.04*fl;',
    '          col=leaf(p*vec2(side,1.),.35+.3*rl,ll,ll*.13,lcol,col);',
    '          col=leaf(p*vec2(side,1.),.85+.2*rl,ll*.85,ll*.12,lcol*.92,col);',
    '          col=leaf(p*vec2(-side,1.),.55+.25*rl,ll*.9,ll*.12,lcol*.85,col);',
    '        }',
    '      }',
    '    }',
    '  }',
    '  vec2 vc=(q-res*.5)/res.y;',
    '  return col*.58*(1.-.55*dot(vc,vc));',
    '}',
    // signed distance to a rounded rectangle (x,y,w,h in pixels, y down)
    'float sdr(vec2 q,vec4 r,float k){vec2 c=r.xy+r.zw*.5;vec2 d=abs(q-c)-r.zw*.5+k;return length(max(d,0.))+min(max(d.x,d.y),0.)-k;}',
    'void main(){',
    '  vec2 q=vec2(gl_FragCoord.x,res.y-gl_FragCoord.y);',
    '  vec2 off=vec2(0.);float rim=0.;',
    '  for(int i=0;i<' + MAX + ';i++){',
    '    if(i>=n)break;',
    '    float d=sdr(q,rect[i],rad[i]);',
    '    if(d<0.){',
    '      float e=.6;vec2 g=vec2(sdr(q+vec2(e,0.),rect[i],rad[i])-sdr(q-vec2(e,0.),rect[i],rad[i]),sdr(q+vec2(0.,e),rect[i],rad[i])-sdr(q-vec2(0.,e),rect[i],rad[i]));',
    '      vec2 nrm=normalize(g+1e-5);',
    // a thick drop: the edge (within 18px) bends the light inward the most
    '      float lens=1.-smoothstep(0.,18.,-d);',
    '      off-=nrm*lens*lens*22.;',
    '      float sp=pow(max(dot(nrm,normalize(vec2(-.35,-1.)+tilt)),0.),3.);',
    '      rim+=sp*(1.-smoothstep(0.,3.5,-d))*.9+lens*.04;',
    '    }',
    '  }',
    '  vec3 c=sky(q+off);',
    '  c+=vec3(.75,1.,.85)*rim;',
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
  document.body.insertBefore(canvas, document.body.firstChild);
  document.documentElement.className += ' gl';
  var scale = Math.min(window.devicePixelRatio || 1, 1.5) * 0.75;
  var tilt = [0, 0], want = [0, 0];
  window.addEventListener('deviceorientation', function (e) {
    if (e.gamma == null) return;
    want = [Math.max(-1, Math.min(1, e.gamma / 35)), Math.max(-1, Math.min(1, (e.beta - 45) / 35))];
  });
  window.addEventListener('pointermove', function (e) {
    want = [(e.clientX / innerWidth - .5) * 1.6, (e.clientY / innerHeight - .5) * 1.6];
  });
  var sel = 'table,.qr,.panel,nav,.brand,.sign,main button,input[name=pin],input[name=hostname],.bar';
  function size() {
    canvas.width = Math.round(innerWidth * scale);
    canvas.height = Math.round(innerHeight * scale);
    gl.viewport(0, 0, canvas.width, canvas.height);
  }
  window.addEventListener('resize', size);
  size();
  var still = window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches;
  var start = performance.now(), last = 0;
  function frame(now) {
    if (!document.hidden && now - last > 33) {
      last = now;
      tilt[0] += (want[0] - tilt[0]) * .08;
      tilt[1] += (want[1] - tilt[1]) * .08;
      var els = document.querySelectorAll(sel), r = new Float32Array(MAX * 4), k = new Float32Array(MAX), n = 0;
      for (var i = 0; i < els.length && n < MAX; i++) {
        var b = els[i].getBoundingClientRect();
        if (b.bottom < 0 || b.top > innerHeight || b.width < 8) continue;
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
