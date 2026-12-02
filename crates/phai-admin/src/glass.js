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
    // the light the glass floats in: slow emerald glows and faint bamboo-like streaks on black
    'vec3 sky(vec2 q){',
    '  vec2 u=q/res.y;float a=0.;',
    '  a+=.34*exp(-9.*dot(u-vec2(.25+.08*sin(t*.11),.15+.05*cos(t*.13)),u-vec2(.25+.08*sin(t*.11),.15+.05*cos(t*.13))));',
    '  a+=.28*exp(-8.*dot(u-vec2(.95+.1*cos(t*.07),.35+.08*sin(t*.09)),u-vec2(.95+.1*cos(t*.07),.35+.08*sin(t*.09))));',
    '  a+=.40*exp(-6.*dot(u-vec2(.6+.12*sin(t*.05),1.05),u-vec2(.6+.12*sin(t*.05),1.05)));',
    '  a+=.12*exp(-16.*dot(u-vec2(.4,.6+.1*sin(t*.17)),u-vec2(.4,.6+.1*sin(t*.17))));',
    '  float s=smoothstep(.96,1.,sin(q.x*.045+sin(q.y*.004+t*.05)*1.5))*.10;',
    '  vec3 c=vec3(.03,1.,.52)*a+vec3(.1,1.,.6)*s;',
    '  return c*c*.75+c*.14;',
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
    return gl.getShaderParameter(s, gl.COMPILE_STATUS) ? s : null;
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
  var sel = 'table,.qr,fieldset,nav,.brand,.sign,main button,input[name=pin],input[name=hostname],.bar';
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
