// phai-os.monrak.net: the page's motion and the lab, where Phai OS's own Rust (public/phai.wasm, built
// from wasm/ in this site) runs in the visitor's browser. Nothing here talks to a server.
(() => {
    'use strict';
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const th = document.documentElement.lang !== 'en';
    const $ = (s, r = document) => r.querySelector(s);
    const $$ = (s, r = document) => [...r.querySelectorAll(s)];

    // things come into view once; the rings fill when seen
    const seen = new IntersectionObserver((es) => {
        for (const e of es) if (e.isIntersecting) { e.target.classList.add('on'); seen.unobserve(e.target); }
    }, { rootMargin: '0px 0px -8% 0px' });
    $$('.band h2, .band .sub, .tile, .ed, .lab, .values > div, .reveal-me').forEach((el) => { el.classList.add('reveal'); seen.observe(el); });
    $$('.meter').forEach((el) => seen.observe(el));

    // a light under the pointer on every glass card
    addEventListener('pointermove', (e) => {
        const card = e.target.closest && e.target.closest('.tile, .ed');
        if (!card) return;
        const r = card.getBoundingClientRect();
        card.style.setProperty('--mx', `${e.clientX - r.left}px`);
        card.style.setProperty('--my', `${e.clientY - r.top}px`);
    }, { passive: true });

    // the hero's window leans toward the pointer (a wide screen with a mouse only)
    const win = $('.window.tilt');
    if (win && !still && matchMedia('(hover: hover) and (min-width: 981px)').matches) {
        let raf = 0;
        $('.hero').addEventListener('pointermove', (e) => {
            cancelAnimationFrame(raf);
            raf = requestAnimationFrame(() => {
                const x = e.clientX / innerWidth - .5, y = e.clientY / innerHeight - .5;
                win.style.transform = `rotateY(${-9 + x * 10}deg) rotateX(${4 - y * 8}deg)`;
            });
        });
    }

    // ---- the lab ----------------------------------------------------------------------------------
    const lab = $('.lab');
    if (!lab) return;
    const stamp = $('#lab-stamp');
    const say = (html) => { stamp.innerHTML = html; };
    const enc = new TextEncoder(), dec = new TextDecoder();
    let rs = null; // the module's exports

    // text in, bytes out: the module's own memory (wasm/src/lib.rs says how)
    const call = (fn, text, ...more) => {
        const b = enc.encode(text).subarray(0, 16384); // the module reads at most 4096 bytes of it
        const p = rs.alloc(b.length);
        if (!p) return { out: new Uint8Array(), ms: 0, n: 0 };
        new Uint8Array(rs.memory.buffer, p, b.length).set(b);
        const t0 = performance.now();
        const n = rs[fn](p, b.length, ...more);
        const ms = performance.now() - t0;
        rs.free(p, b.length);
        const out = typeof n === 'number' && fn !== 'verify' ? new Uint8Array(rs.memory.buffer, rs.out_ptr(), n).slice() : n;
        return { out, ms, n };
    };
    const took = (what, ms) => say(`<b>${what}</b> · ${th ? 'ใช้เวลา' : 'took'} ${ms < 1 ? ms.toFixed(3) : ms.toFixed(1)} ms ${th ? 'บนเครื่องนี้ · Rust ของ Phai OS ผ่าน WebAssembly' : 'on this machine · Phai OS\'s Rust through WebAssembly'}`);

    const demos = {
        thai() {
            const text = $('#thai-in').value, css = +$('#thai-size').value;
            $('#thai-px').textContent = css;
            const dpr = Math.min(devicePixelRatio || 1, 3), cv = $('#thai-out');
            let { out, ms } = call('draw', text, css * dpr);
            // wider than its box: drawn again smaller, at the screen's pixels, never a picture shrunk
            const room = (cv.parentElement.clientWidth - 2) * dpr;
            if (rs.draw_w() > room) ({ out, ms } = call('draw', text, Math.max(6, css * dpr * room / rs.draw_w())));
            const w = rs.draw_w(), h = rs.draw_h();
            cv.width = w; cv.height = h;
            cv.style.width = `${w / dpr}px`;
            cv.style.height = 'auto';
            const ctx = cv.getContext('2d'), img = ctx.createImageData(w, h);
            const [r, g, b] = (getComputedStyle(cv).color.match(/\d+/g) || [234, 255, 244]).map(Number); // the ink is the canvas's CSS colour
            for (let i = 0; i < out.length; i++) { const o = i * 4; img.data[o] = r; img.data[o + 1] = g; img.data[o + 2] = b; img.data[o + 3] = out[i]; }
            ctx.putImageData(img, 0, 0);
            took('phai-font', ms);
        },
        words() {
            const { out, ms } = call('words', $('#words-in').value);
            const box = $('#words-out');
            box.replaceChildren(...dec.decode(out).split('\u001f').filter((w) => w.trim()).map((w, i) => {
                const s = document.createElement('span'); s.textContent = w; s.style.animationDelay = `${Math.min(i, 40) * 18}ms`; return s;
            }));
            took('phai-font · Words', ms);
        },
        qr() {
            const text = $('#qr-in').value;
            const { out, ms } = call('qr', text);
            const svg = dec.decode(out);
            const box = $('#qr-out');
            if (svg.startsWith('<svg')) {
                // phai-qr's own SVG: rects and a path only, parsed as SVG, nothing run from it
                const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
                $$('script, foreignObject', doc).forEach((n) => n.remove());
                box.replaceChildren(document.importNode(doc.documentElement, true));
                const v = call('qr_version', text).n;
                $('#qr-meta').textContent = `${th ? 'รุ่น' : 'version'} ${v} · ${17 + 4 * v}×${17 + 4 * v} · ${enc.encode(text).length} bytes · ${th ? 'ระดับแก้ผิด M' : 'level M'}`;
            } else {
                box.replaceChildren();
                $('#qr-meta').textContent = th ? 'ยาวเกินกว่า QR จะรับได้' : 'Too long for a QR code';
            }
            took('phai-qr', ms);
        },
        sign() {
            const text = $('#sign-in').value;
            const h = call('sha256', text);
            const s = call('sign', text);
            const [, sig] = dec.decode(s.out).split(' ');
            $('#sign-hash').textContent = dec.decode(h.out);
            $('#sign-sig').textContent = sig;
            lab.dataset.sig = sig;
            const check = $('#sign-check');
            if (!check.dataset.touched) check.value = text;
            this.verify();
            took('phai-crypto · SHA-256 + Ed25519', h.ms + s.ms);
        },
        verify() {
            const v = call('verify', `${lab.dataset.sig || ''}\n${$('#sign-check').value}`);
            const out = $('#sign-verdict');
            out.className = `verdict ${v.n === 1 ? 'ok' : 'bad'}`;
            out.textContent = v.n === 1 ? (th ? '✓ ลายเซ็นถูกต้อง: ข้อความนี้คือข้อความที่ลงนามไว้' : '✓ Valid: this is the text that was signed')
                : (th ? '✗ ลายเซ็นใช้ไม่ได้: ข้อความถูกแก้' : '✗ Invalid: the text was changed');
        },
        otp() {
            const now = Date.now() / 1000;
            const { out, ms } = call('totp', $('#otp-in').value.replace(/\s+/g, '').toUpperCase(), now);
            const code = dec.decode(out);
            $('#otp-out').textContent = code ? `${code.slice(0, 3)} ${code.slice(3)}` : (th ? 'ไม่ใช่ Base32' : 'Not Base32');
            $('#otp-left').style.transform = `scaleX(${(30 - (now % 30)) / 30})`;
            took('phai-crypto · TOTP', ms);
        },
    };

    // each field runs its demonstration as it is typed in (one frame at most per change)
    const wire = (sel, name) => {
        let raf = 0;
        $(sel).addEventListener('input', () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(() => rs && demos[name]()); });
    };
    let otpTimer = 0;
    const show = (name) => {
        $$('.tabs button').forEach((b) => b.setAttribute('aria-selected', String(b.dataset.tab === name)));
        $$('.pane').forEach((p) => { p.hidden = p.dataset.pane !== name; });
        clearInterval(otpTimer);
        if (!rs) return;
        demos[name]();
        if (name === 'otp') otpTimer = setInterval(() => demos.otp(), 1000);
    };
    $$('.tabs button').forEach((b) => b.addEventListener('click', () => show(b.dataset.tab)));
    $('.tabs').addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        const tabs = $$('.tabs button'), i = tabs.findIndex((b) => b.getAttribute('aria-selected') === 'true');
        const next = tabs[(i + (e.key === 'ArrowRight' ? 1 : tabs.length - 1)) % tabs.length];
        next.focus(); show(next.dataset.tab);
    });
    wire('#thai-in', 'thai'); wire('#thai-size', 'thai'); wire('#words-in', 'words'); wire('#qr-in', 'qr'); wire('#sign-in', 'sign'); wire('#otp-in', 'otp');
    $('#sign-check').addEventListener('input', (e) => { e.target.dataset.touched = '1'; rs && demos.verify(); });
    addEventListener('resize', () => { if (rs && !$('[data-pane="thai"]').hidden) demos.thai(); }, { passive: true });

    // the module loads when the lab comes near, not before
    const load = async () => {
        try {
            const url = lab.dataset.wasm, t0 = performance.now();
            const res = await fetch(url);
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            const bytes = await res.arrayBuffer();
            const { instance } = await WebAssembly.instantiate(bytes, {});
            rs = instance.exports;
            const kb = Math.round(bytes.byteLength / 1024);
            say(`<b>${th ? 'โหลดแล้ว' : 'Loaded'}</b> · phai.wasm ${kb} KB ${th ? 'ใน' : 'in'} ${Math.round(performance.now() - t0)} ms`);
            show($('.tabs [aria-selected="true"]').dataset.tab);
        } catch (err) {
            say(th ? 'โหลด WebAssembly ไม่ได้ในเบราว์เซอร์นี้' : 'This browser could not load the WebAssembly');
            console.error(err);
        }
    };
    const near = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) { near.disconnect(); load(); } }, { rootMargin: '600px 0px' });
    near.observe(lab);
})();
