// New Year's fireworks, two and a half minutes of them, behind the words: phaiFireworks(host[, { light, now, z, after, top, begun, ended }]): `top`, where the greeting goes on a phone;
// `begun` and `ended` are called around the sparks (not for who asks for less motion).
// The home page lights them for who comes on 1 January 2027 (Thai time), once each; the countdown page at midnight itself. Who goes from
// one to the other sees the rest of the same show. Nothing can be pressed on them, they never flash more than once in 0.6 s, a
// "stop" ends them, and a machine that asks for less motion gets the greeting alone. No sound.
'use strict';
{
    const FROM = Date.parse('2027-01-01T00:00:00+07:00'), DAY = 86400000, LAST = 150000, KEY = 'phai-fireworks';
    const NIGHT = ['#ffd76a', '#7ef0b0', '#ff8fa3', '#8fd3ff', '#fff3c4', '#d3a6ff'], MORNING = ['#d9362b', '#1f8a56', '#c97a00', '#2a6fd6', '#a63ba6'];
    const between = (a, b) => a + Math.random() * (b - a), any = (l) => l[Math.floor(Math.random() * l.length)];
    let on = false;

    window.phaiFireworks = (host, how = {}) => {
        const now = how.now || (() => Date.now()), th = document.documentElement.lang !== 'en';
        if (on || !host || now() < FROM || now() >= FROM + DAY) return;
        let start = now();
        try {
            const kept = Number(localStorage.getItem(KEY));
            if (kept > 0 && kept <= start) start = kept;
            localStorage.setItem(KEY, start);
        } catch (e) { /* no store: the show is simply whole again */ }
        if (now() - start >= LAST - 3000) return;
        on = true;

        const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
        const note = document.createElement('div'), word = document.createElement('span');
        note.setAttribute('role', 'status');
        note.style.cssText = 'position:fixed;left:max(14px,env(safe-area-inset-left));bottom:max(14px,env(safe-area-inset-bottom));z-index:25;display:flex;align-items:center;gap:10px;padding:7px 8px 7px 16px;border-radius:999px;background:#0d2419;color:#fff;font-size:14px;line-height:1.5;white-space:nowrap;box-shadow:0 6px 24px rgb(0 0 0/.3);transition:opacity .6s';
        word.textContent = th ? 'สวัสดีปีใหม่ 2570' : 'Happy New Year 2027';
        note.append(word);
        const stop = document.createElement('button');
        stop.type = 'button';
        stop.textContent = calm ? (th ? 'ปิด' : 'Close') : th ? 'ปิดพลุ' : 'Stop';
        stop.style.cssText = 'font:inherit;color:#0d2419;background:#7ef0b0;border:0;border-radius:999px;padding:5px 14px;min-height:32px;cursor:pointer';
        note.append(stop);
        if (how.top && innerWidth < 600) Object.assign(note.style, { bottom: 'auto', top: how.top, left: '50%', transform: 'translateX(-50%)' });
        document.body.append(note);

        const sky = calm ? null : document.createElement('canvas'), g = sky && sky.getContext('2d');
        let W = 0, H = 0, size = null;
        const end = () => {
            if (!on) return;
            on = false;
            if (size) size.disconnect();
            if (sky) sky.remove();
            if (g && how.ended) how.ended();
            note.style.opacity = '0';
            setTimeout(() => note.remove(), 700);
        };
        stop.addEventListener('click', () => {
            try { localStorage.setItem(KEY, now() - LAST); } catch (e) { /* as above */ }
            end();
        });
        if (!g) { setTimeout(end, Math.max(0, start + LAST - now())); return; }

        if (how.begun) how.begun();
        sky.setAttribute('aria-hidden', 'true');
        sky.style.cssText = 'position:absolute;left:0;top:0;width:100%;pointer-events:none;z-index:' + (how.z ?? -1);
        const behind = how.after || host.firstElementChild;
        behind ? behind.after(sky) : host.prepend(sky);
        const fit = () => {
            const R = Math.min(devicePixelRatio || 1, 1.5);
            W = host.clientWidth;
            H = Math.min(host.clientHeight, innerHeight); // the first screen of it: a phone's page may be many screens long
            sky.style.height = H + 'px';
            sky.width = Math.max(1, Math.round(W * R));
            sky.height = Math.max(1, Math.round(H * R));
            g.setTransform(R, 0, 0, R, 0, 0);
        };
        fit();
        size = new ResizeObserver(fit);
        size.observe(host);

        let most = W < 600 ? 260 : 620, slow = 0, next = 0, before = 0;
        const rockets = [], sparks = [];
        const light = () => how.light ?? document.documentElement.dataset.theme === 'light';
        const burst = (x, y) => {
            const colours = light() ? MORNING : NIGHT, a = any(colours), b = any(colours), kind = any(['round', 'round', 'ring', 'willow', 'leaf']);
            const r = Math.min(W, H * 1.4) * between(0.16, 0.27), n = Math.min(W < 600 ? 44 : kind === 'willow' ? 70 : 84, most - sparks.length);
            for (let i = 0; i < n; i++) {
                const t = (i / n) * Math.PI * 2 + between(-0.05, 0.05), v = r * 2.3 * (kind === 'ring' ? 1 : kind === 'leaf' ? (0.45 + 0.55 * Math.abs(Math.sin(t * 2.5))) : Math.sqrt(Math.random()));
                sparks.push({ x, y, vx: Math.cos(t) * v, vy: Math.sin(t) * v, age: 0, life: between(1.3, 1.9) * (kind === 'willow' ? 1.5 : 1), tail: kind === 'willow' ? 0.16 : 0.07, w: kind === 'leaf' ? 3 : between(1.6, 2.6), c: kind === 'leaf' ? (light() ? '#1f8a56' : '#7ef0b0') : i % 3 ? a : b });
            }
        };
        const draw = (t) => {
            if (!on) return;
            const dt = Math.min(0.05, before ? (t - before) / 1000 : 0.016), left = start + LAST - now();
            // a slow machine gets fewer sparks, not a slower page
            slow = before && t - before > 40 && t - before < 400 ? slow + 1 : Math.max(0, slow - 0.2);
            if (slow > 20) { most = Math.max(90, most / 2); slow = 0; }
            before = t;
            if (left > 3200 && t >= next && rockets.length < 5 && sparks.length < most) {
                const top = H * between(0.1, 0.42), rise = between(0.9, 1.3), x = W * between(0.08, 0.92);
                rockets.push({ x, y: H, sway: between(-14, 14), top, rise, age: 0, c: any(light() ? MORNING : NIGHT) });
                next = t + (left < 15000 ? between(600, 800) : between(750, 1700)); // the last ones come closer together
            }
            g.clearRect(0, 0, W, H);
            g.lineCap = 'round';
            for (let i = rockets.length - 1; i >= 0; i--) {
                const o = rockets[i];
                o.age += dt;
                const k = Math.min(1, o.age / o.rise), at = (q) => H - (H - o.top) * (1 - (1 - q) ** 2.2);
                g.globalAlpha = 0.85 * (1 - k * 0.6);
                g.strokeStyle = o.c;
                g.lineWidth = 2.2;
                g.beginPath();
                g.moveTo(o.x + o.sway * Math.max(0, k - 0.07), at(Math.max(0, k - 0.07)));
                g.lineTo(o.x + o.sway * k, at(k));
                g.stroke();
                if (k >= 1) { rockets.splice(i, 1); burst(o.x + o.sway, o.top); }
            }
            let kept = 0;
            const dark = !light(); // on a dark sky each spark has its glow
            const drag = Math.exp(-2.3 * dt);
            for (const s of sparks) {
                s.age += dt;
                if (s.age >= s.life) continue;
                s.vx *= drag;
                s.vy = s.vy * drag + 62 * dt;
                s.x += s.vx * dt;
                s.y += s.vy * dt;
                const k = s.age / s.life;
                g.globalAlpha = Math.min(1, (1 - k) * 1.7);
                g.strokeStyle = s.c;
                g.lineWidth = s.w * (1 - k * 0.5);
                g.beginPath();
                g.moveTo(s.x - s.vx * s.tail, s.y - s.vy * s.tail);
                g.lineTo(s.x, s.y);
                if (dark) {
                    const a = g.globalAlpha, w = g.lineWidth;
                    g.globalAlpha = a * 0.22;
                    g.lineWidth = w * 4.5;
                    g.stroke();
                    g.globalAlpha = a;
                    g.lineWidth = w * 1.35;
                }
                g.stroke();
                sparks[kept++] = s;
            }
            sparks.length = kept;
            g.globalAlpha = 1;
            if (left <= 0 && !kept && !rockets.length || left < -5000) return end();
            requestAnimationFrame(draw);
        };
        requestAnimationFrame(draw);
    };

    const home = document.querySelector('.welcome');
    if (home) {
        // Fireworks want a black sky: while they last the page wears the dark theme of the visitor's own colour, whatever the hour, and the
        // welcome turns black (v2.css, .fireworks). Nothing of it is kept; who picks a theme meanwhile gets that one at once.
        const root = document.documentElement, own = window.phaiLookNow;
        const kept = () => { try { return localStorage.getItem('phai-look') + '|' + localStorage.getItem('phai-look-mode'); } catch (e) { return ''; } };
        const wear = () => dispatchEvent(new StorageEvent('storage', { key: 'phai-look' })); // v2.js puts on what phaiLookNow says
        window.phaiFireworks(home, {
            after: home.querySelector('.grove'),
            begun: () => {
                const was = kept(), themes = window.PHAI_THEMES ? window.PHAI_THEMES.themes : [];
                root.classList.add('fireworks');
                if (own) window.phaiLookNow = () => {
                    const n = own(), d = n.light && themes.find((t) => t.family === n.family && !t.light);
                    if (kept() !== was) { root.classList.remove('fireworks'); return n; }
                    return d ? { ...n, id: d.id, light: false } : n;
                };
                wear();
            },
            ended: () => {
                root.classList.remove('fireworks');
                if (own) window.phaiLookNow = own;
                wear();
            },
        });
    }
}
