// phai-os.monrak.net, the second draft: the bar that follows the page, the moving grove behind the welcome, the
// gallery that turns by itself (and stops when asked or when the visitor wants no motion), and the rails.
(() => {
    'use strict';
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const $ = (s, r = document) => r.querySelector(s);
    const all = (s, r = document) => [...r.querySelectorAll(s)];

    const toggle = (btn, paused) => {
        btn.classList.toggle('paused', paused);
        btn.setAttribute('aria-label', paused ? btn.dataset.play : btn.dataset.pause);
    };

    // the pills: the chapter in view is lit; over a light chapter the pills turn light
    const pills = $('.topbar');
    const links = all('.pills a');
    const chapters = all('main section[id]'); // every chapter, so one without a link in the bar lights none
    // the theme: one of Phai OS's twelve (six colours, each dark and light: themes.js, written from Phai Studio's
    // phai-theme), with light, dark or by the time beside them, as Phai OS's ปรับแต่ง. The visitor's colour is kept in
    // phai-look (the family: grove, ocean...; old values, morning too, still read) and the mode in phai-look-mode;
    // nothing chosen: green, light or dark as the machine is. layouts/v2.phs wore it before the first paint.
    const root = document.documentElement, sys = matchMedia('(prefers-color-scheme: dark)');
    const P = window.PHAI_THEMES || { themes: [{ id: 'grove', family: 'grove', light: false, th: 'ป่าไผ่', en: 'Bamboo Grove' }], families: [{ id: 'grove', th: 'เขียว', en: 'Green' }], day: [6, 18] };
    const en = root.lang === 'en';
    const now = () => (window.phaiLookNow ? window.phaiLookNow() : { family: 'grove', mode: 'dark', id: 'grove', light: false, chosen: false });
    const look = () => root.dataset.look || 'grove';
    const dark = () => root.dataset.theme !== 'light';
    const picker = $('.look-pick'), themeBtn = picker && $('.theme', picker), menu = picker && $('.looks', picker);
    const MODES = [['light', 'สว่าง', 'Light'], ['dark', 'มืด', 'Dark'], ['auto', 'ตามเวลา', 'Auto']];
    let items = [];
    // the menu, made once from the list: the three modes in a row, then the six colours, each named as the theme it
    // gives in the mode now (มหาสมุทร by night, ท้องฟ้า by day)
    if (menu) {
        const modes = document.createElement('div');
        modes.className = 'modes';
        modes.setAttribute('role', 'group');
        modes.setAttribute('aria-label', en ? 'Light or dark' : 'สว่างหรือมืด');
        for (const [id, th, eng] of MODES) {
            const b = document.createElement('button');
            b.type = 'button'; b.setAttribute('role', 'menuitemradio'); b.dataset.mode = id; b.textContent = en ? eng : th;
            if (id === 'auto') b.title = en ? `Light from ${P.day[0]}:00 to ${P.day[1]}:00, dark otherwise` : `สว่าง ${P.day[0]}:00 ถึง ${P.day[1]}:00 นอกนั้นมืด`;
            modes.append(b);
        }
        menu.append(modes);
        for (const f of P.families) {
            const b = document.createElement('button');
            b.type = 'button'; b.setAttribute('role', 'menuitemradio'); b.dataset.family = f.id;
            const dot = document.createElement('i'); dot.className = 'dot';
            const name = document.createElement('span');
            b.append(dot, name);
            menu.append(b);
        }
        items = all('button', menu);
    }
    const variant = (family, light) => P.themes.find((t) => t.family === family && t.light === light) || P.themes[0];
    const showTheme = () => {
        const n = now();
        for (const b of items) {
            if (b.dataset.mode) { b.setAttribute('aria-checked', String(n.chosen && b.dataset.mode === n.mode)); continue; }
            const v = variant(b.dataset.family, n.light), other = variant(b.dataset.family, !n.light);
            b.dataset.look = v.id;
            $('span', b).textContent = en ? v.en : v.th;
            b.title = en ? `${v.en} · ${other.en}` : `${v.th} · ${other.th}`;
            b.setAttribute('aria-checked', String(b.dataset.family === n.family));
        }
    };
    let setGrove = () => {};
    // every screenshot in the look worn (tools/shots.sh draws each screen in each of the twelve):
    // <img data-shot="server-overview" src="/shots/server-overview-grove.webp?v=..."> becomes -ocean.webp and so on,
    // the same width and height (no jump); a lazy picture is still fetched only when it comes near, so only the
    // look worn is ever fetched; a look not in the list keeps what the page has
    const setShots = (id) => {
        if (!P.themes.some((t) => t.id === id)) return;
        for (const im of all('img[data-shot]')) {
            const name = im.dataset.shot;
            if (!/^[a-z0-9-]+$/.test(name)) continue;
            const src = im.getAttribute('src') || '';
            const next = src.replace(/\/shots\/[a-z0-9-]+\.webp/, `/shots/${name}-${id}.webp`);
            if (next !== src) im.setAttribute('src', next);
        }
    };
    // wear what is kept now (after a choice here, in another tab, or the hour or the machine's mode turning)
    const wear = () => {
        const n = now();
        const changed = root.dataset.look !== n.id;
        root.dataset.look = n.id;
        root.dataset.theme = n.light ? 'light' : 'dark';
        showTheme();
        if (!changed) return;
        place(); setGrove(n.id); setShots(n.id);
        const t = $('#thai-in'); if (t) t.dispatchEvent(new Event('input'));
    };
    const keep = (k, v) => { try { localStorage.setItem(k, v); } catch (e) { /* not kept: still worn */ } };
    const choose = (b) => {
        const n = now();
        // the first choice keeps what is worn: a colour keeps the mode, a mode keeps the colour
        if (b.dataset.mode) { keep('phai-look-mode', b.dataset.mode); if (!n.chosen) keep('phai-look', n.family); }
        else { keep('phai-look', b.dataset.family); if (!n.chosen) keep('phai-look-mode', n.light ? 'light' : 'dark'); }
        wear();
    };
    const shutMenu = (focus) => { if (!menu || menu.hidden) return; menu.hidden = true; themeBtn.setAttribute('aria-expanded', 'false'); if (focus) themeBtn.focus(); };
    if (themeBtn) {
        themeBtn.addEventListener('click', (e) => {
            e.stopPropagation();
            if (!menu.hidden) { shutMenu(); return; }
            showTheme();
            menu.hidden = false; themeBtn.setAttribute('aria-expanded', 'true');
            (items.find((b) => b.dataset.family && b.getAttribute('aria-checked') === 'true') || items[0]).focus();
        });
        items.forEach((b, i) => {
            b.addEventListener('click', (e) => { e.stopPropagation(); choose(b); if (b.dataset.family) shutMenu(true); });
            b.addEventListener('keydown', (e) => {
                const step = { ArrowDown: 1, ArrowUp: -1, ArrowRight: b.dataset.mode ? 1 : 0, ArrowLeft: b.dataset.mode ? -1 : 0 }[e.key];
                if (step) { e.preventDefault(); items[(i + step + items.length) % items.length].focus(); }
                if (e.key === 'Home') { e.preventDefault(); items[0].focus(); }
                if (e.key === 'End') { e.preventDefault(); items[items.length - 1].focus(); }
            });
        });
        menu.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.preventDefault(); shutMenu(true); } if (e.key === 'Tab') shutMenu(); });
        document.addEventListener('click', (e) => { if (!picker.contains(e.target)) shutMenu(); });
    }
    // another tab chose; the machine turned dark or light (when nothing is chosen); the hour turned (by the time)
    addEventListener('storage', (e) => { if (e.key === 'phai-look' || e.key === 'phai-look-mode') wear(); });
    sys.addEventListener('change', wear);
    setInterval(() => { if (now().mode === 'auto') wear(); }, 60000);

    // the lit chapter, worked out on scroll once a frame (no observer misses a jump)
    let queued = false;
    const place = () => {
        queued = false;
        const mid = innerHeight * 0.45;
        pills.classList.toggle('light', !dark()); // one theme for the whole page: light everywhere in a light theme
        let id = 'top';
        for (const c of chapters) if (c.getBoundingClientRect().top <= mid) id = c.id;
        links.forEach((a) => a.classList.toggle('on', a.getAttribute('href') === `#${id}`));
    };
    addEventListener('scroll', () => { if (!queued) { queued = true; requestAnimationFrame(place); } }, { passive: true });
    addEventListener('resize', place, { passive: true });
    // the page's own theme from the first moment: the bar does not fade over from the dark one
    pills.classList.add('still');
    place();
    void pills.offsetWidth;
    pills.classList.remove('still');
    showTheme();

    // the moving grove behind the welcome, in the theme worn: its still first (small), then the moving one once it
    // has come, and only while the welcome is on screen; a new theme's grove fades in over the old one
    // the moving clips of an installed Phai Desktop (public/clips/, recorded in QEMU, tools/clip-encode.py): the still
    // first; the clip only for a visitor who has not asked for less motion, fetched when its card comes near the
    // screen, swapped in once it has come (a clip that fails keeps its still); asking for less motion later puts the
    // stills back. One look's clip for every look: the clips are of the real machine, recorded in the grove.
    const clips = all('img[data-clip]').filter((im) => /^\/clips\/[a-z0-9-]+\.webp(\?v=[a-z0-9]+)?$/.test(im.dataset.clip || ''));
    if (clips.length) {
        const motion = matchMedia('(prefers-reduced-motion: reduce)');
        for (const im of clips) im.dataset.still = im.getAttribute('src') || '';
        const play = (im) => {
            if (motion.matches || im.dataset.on) return;
            im.dataset.on = '1';
            const next = new Image();
            next.onload = () => { if (!motion.matches) im.src = im.dataset.clip; };
            next.onerror = () => { delete im.dataset.on; };
            next.src = im.dataset.clip;
        };
        const near = 'IntersectionObserver' in window ? new IntersectionObserver((es) => {
            for (const e of es) if (e.isIntersecting) { near.unobserve(e.target); play(e.target); }
        }, { rootMargin: '200px' }) : null;
        const start = () => { for (const im of clips) near ? near.observe(im) : play(im); };
        motion.addEventListener?.('change', () => {
            if (!motion.matches) return start();
            for (const im of clips) { delete im.dataset.on; if (im.dataset.still) im.src = im.dataset.still; }
        });
        start();
    }

    const groveBox = $('.welcome .grove');
    if (groveBox) {
        let img = $('img', groveBox), on = true, want = '', moving = null;
        const srcs = (id) => (groveBox.dataset[id] || '').split(' ');
        const show = (src) => {
            if (img.getAttribute('src') === src) return;
            const next = new Image();
            next.alt = ''; next.width = 1920; next.height = 1080; next.src = src;
            next.decode().then(() => {
                if (!srcs(want).includes(src)) return;
                if (still) { img.src = src; return; }
                next.style.opacity = '0';
                groveBox.append(next);
                requestAnimationFrame(() => { next.style.opacity = '1'; });
                const old = img; img = next;
                setTimeout(() => { old.remove(); next.style.position = ''; }, 950);
            }).catch(() => {});
        };
        // each of the twelve looks has a clip of its own (tools/grove-themes.sh); one the page does not carry wears
        // the green one of its lightness
        setGrove = (theme) => {
            const t = P.themes.find((x) => x.id === theme);
            const id = groveBox.dataset[theme] ? theme : t && t.light ? 'morning' : 'grove';
            if (id === want) return;
            want = id;
            const [stillSrc, play] = srcs(id);
            if (!stillSrc) return;
            show(stillSrc);
            if (still) return;
            moving = new Image();
            const m = moving;
            m.src = play;
            m.decode().then(() => { if (m === moving && on) show(play); }).catch(() => {});
        };
        setGrove(look());
        new IntersectionObserver((es) => {
            on = es[0].isIntersecting;
            const [stillSrc, play] = srcs(want);
            if (moving && moving.complete && moving.naturalWidth) show(on ? play : stillSrc);
        }).observe(groveBox);
    }
    setShots(look());

    // the gallery: a slide every 5 s while it is on screen; dots go to one; pause stops it
    const gal = $('[data-gallery]');
    if (gal) {
        const box = $('.slides', gal), slides = all('.slide', gal), dots = $('.dots', gal), btn = $('.playpause', gal);
        let at = 0, timer = 0, seen = false, paused = still;
        const go = (i, smooth = true) => {
            at = (i + slides.length) % slides.length;
            box.scrollTo({ left: slides[at].offsetLeft - slides[0].offsetLeft, behavior: smooth && !still ? 'smooth' : 'auto' });
            all('button', dots).forEach((d, j) => d.setAttribute('aria-current', String(j === at)));
        };
        slides.forEach((s, i) => {
            const d = document.createElement('button');
            d.type = 'button';
            d.setAttribute('aria-label', `${i + 1} / ${slides.length}`);
            d.addEventListener('click', () => { go(i); restart(); });
            dots.append(d);
        });
        const restart = () => { clearInterval(timer); if (!paused && seen) timer = setInterval(() => { if (!document.querySelector('dialog.detail[open]')) go(at + 1); }, 5000); };
        btn.addEventListener('click', () => { paused = !paused; toggle(btn, paused); restart(); });
        toggle(btn, paused);
        // swiped by hand: the dots follow, the timer starts again
        let raf = 0;
        box.addEventListener('scroll', () => {
            cancelAnimationFrame(raf);
            raf = requestAnimationFrame(() => {
                const x = box.scrollLeft, i = slides.reduce((b, s, j) => Math.abs(s.offsetLeft - slides[0].offsetLeft - x) < Math.abs(slides[b].offsetLeft - slides[0].offsetLeft - x) ? j : b, 0);
                if (i !== at) { at = i; all('button', dots).forEach((d, j) => d.setAttribute('aria-current', String(j === at))); }
            });
        }, { passive: true });
        box.addEventListener('pointerdown', restart);
        new IntersectionObserver((es) => { seen = es[0].isIntersecting; restart(); }, { threshold: .4 }).observe(gal);
        go(0, false);
    }

    // one window for a picture and its words: it grows out of the picture clicked, steps to the others
    // of the same row (arrows, keys, a swipe), says which one of how many, and closes back into its place
    const th = document.documentElement.lang !== 'en';
    const icons = document.body.dataset.icons;
    const icon = (name) => { const ns = 'http://www.w3.org/2000/svg', svg = document.createElementNS(ns, 'svg'), u = document.createElementNS(ns, 'use'); svg.setAttribute('aria-hidden', 'true'); u.setAttribute('href', `${icons}#${name}`); svg.append(u); return svg; };
    const box = document.createElement('dialog');
    box.className = 'detail';
    box.innerHTML = '<figure><div class="pic"><img alt=""></div><figcaption><span class="count"></span><p></p></figcaption></figure><button class="close" type="button"></button><button class="step prev" type="button"></button><button class="step next" type="button"></button>';
    const [closeBtn, prevBtn, nextBtn] = ['.close', '.prev', '.next'].map((q) => $(q, box));
    closeBtn.append(icon('close')); prevBtn.append(icon('back')); nextBtn.append(icon('forward'));
    closeBtn.setAttribute('aria-label', th ? 'ปิด' : 'Close');
    prevBtn.setAttribute('aria-label', th ? 'รูปก่อนหน้า' : 'Previous picture');
    nextBtn.setAttribute('aria-label', th ? 'รูปถัดไป' : 'Next picture');
    document.body.append(box);
    let group = [], at = 0, opener = null;
    const show = (i, dir = 0) => {
        at = (i + group.length) % group.length;
        const item = group[at], img = $('img', item), text = $('p, figcaption', item);
        const pic = $('.pic img', box), p = $('figcaption p', box);
        // never larger than the picture itself (a small one stays sharp), nor than the screen
        const fit = () => {
            const w = pic.naturalWidth || +img.getAttribute('width') || 1280, h = pic.naturalHeight || +img.getAttribute('height') || 800;
            $('figure', box).style.width = `${Math.round(Math.min(w, innerWidth * .94 - (innerWidth > 640 ? 140 : 0), 1180, (innerHeight * .74) * w / h))}px`;
        };
        pic.onload = fit;
        pic.src = img.currentSrc || img.src;
        fit();
        p.replaceChildren(...[...text.childNodes].map((n) => n.cloneNode(true)));
        all('.rest', p).forEach((r) => r.classList.remove('rest'));
        $('.count', box).textContent = `${at + 1} / ${group.length}`;
        prevBtn.hidden = nextBtn.hidden = group.length < 2;
        if (dir && !still) { box.dataset.dir = dir > 0 ? 'next' : 'prev'; box.classList.remove('turn'); void box.offsetWidth; box.classList.add('turn'); }
    };
    const grow = (from) => {
        // the window starts where the picture was and grows to its place
        if (still) return;
        const r = $('img', from).getBoundingClientRect(), f = $('figure', box).getBoundingClientRect();
        if (!r.width || !f.width) return;
        const dx = r.left + r.width / 2 - (f.left + f.width / 2), dy = r.top + r.height / 2 - (f.top + f.height / 2);
        $('figure', box).animate([{ transform: `translate(${dx}px, ${dy}px) scale(${r.width / f.width})`, opacity: .4 }, { transform: 'none', opacity: 1 }], { duration: 420, easing: 'cubic-bezier(.2, .8, .2, 1)' });
    };
    const open = (item, items) => {
        group = items; opener = item;
        show(items.indexOf(item));
        box.showModal();
        document.documentElement.classList.add('modal-open');
        grow(item);
    };
    const shut = () => {
        if (!box.open) return;
        if (still) { box.close(); return; }
        box.classList.add('closing');
        setTimeout(() => { box.classList.remove('closing'); box.close(); }, 220);
    };
    box.addEventListener('close', () => { document.documentElement.classList.remove('modal-open'); if (opener) opener.focus({ preventScroll: true }); });
    box.addEventListener('cancel', (e) => { e.preventDefault(); shut(); });
    closeBtn.addEventListener('click', shut);
    prevBtn.addEventListener('click', () => show(at - 1, -1));
    nextBtn.addEventListener('click', () => show(at + 1, 1));
    box.addEventListener('click', (e) => { if (e.target === box) shut(); });
    box.addEventListener('keydown', (e) => {
        if (e.key === 'ArrowRight') { e.preventDefault(); show(at + 1, 1); }
        if (e.key === 'ArrowLeft') { e.preventDefault(); show(at - 1, -1); }
    });
    let sx = null;
    box.addEventListener('pointerdown', (e) => { sx = e.clientX; });
    box.addEventListener('pointerup', (e) => { if (sx !== null && Math.abs(e.clientX - sx) > 60) show(at + (e.clientX < sx ? 1 : -1), e.clientX < sx ? 1 : -1); sx = null; });
    // the keyboard anywhere (Tab, Enter...) brings the rings back
    document.addEventListener('keydown', () => document.querySelectorAll('.by-mouse').forEach((x) => x.classList.remove('by-mouse')), true);
    const clickable = (item, items) => {
        item.tabIndex = 0;
        item.setAttribute('role', 'button');
        item.setAttribute('aria-haspopup', 'dialog');
        // opened by the mouse (detail > 0): no keyboard ring on it when the window gives focus back
        item.addEventListener('click', (e) => { if (e.target.closest('a')) return; item.classList.toggle('by-mouse', e.detail > 0); open(item, items); });
        item.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(item, items); } });
    };
    // the gallery's slides open the same way
    const slideItems = all('.slide');
    slideItems.forEach((s) => clickable(s, slideItems));

    // the services' cards: each opens a window of its own details (what it does, what it is written
    // from, its Rust code, where it is managed, where it stands), steps to the next, closes back
    // each group of cards steps within itself
    const cardsWithMore = all('.svc > div, .svc > li, .svc > article').filter((c) => $('.svc-more', c));
    let svcs = cardsWithMore;
    if (cardsWithMore.length) {
        const sbox = document.createElement('dialog');
        sbox.className = 'detail svc-box';
        sbox.innerHTML = '<article><header><span class="ico"></span><div><h3></h3><p class="lead"></p></div></header><div class="body"></div><footer><span class="count"></span></footer></article><button class="close" type="button"></button><button class="step prev" type="button"></button><button class="step next" type="button"></button>';
        const [sc, sp, sn] = ['.close', '.prev', '.next'].map((q) => $(q, sbox));
        sc.append(icon('close')); sp.append(icon('back')); sn.append(icon('forward'));
        sc.setAttribute('aria-label', th ? 'ปิด' : 'Close');
        sp.setAttribute('aria-label', th ? 'ก่อนหน้า' : 'Previous');
        sn.setAttribute('aria-label', th ? 'ถัดไป' : 'Next');
        document.body.append(sbox);
        let si = 0, sopener = null;
        const sshow = (i, dir = 0) => {
            si = (i + svcs.length) % svcs.length;
            const c = svcs[si], b = $('h2, b', c), en = $('.en', c), lead = ($('p', c) || $('span:not(.n):not(.svc-hint)', c) || document.createElement('p')).cloneNode(true);
            $('b', lead)?.remove(); all('sup, .svc-hint', lead).forEach((x) => x.remove());
            const pic = $('img', c), ico = $('.ico', sbox);
            if (pic) { const im = new Image(56, 56); im.alt = ''; im.src = pic.currentSrc || pic.src; ico.replaceChildren(im); }
            else if ($('svg.i', c)) ico.replaceChildren($('svg.i', c).cloneNode(true));
            else { const n = document.createElement('b'); n.className = 'num'; n.textContent = $('.n', c)?.textContent || ''; ico.replaceChildren(n); }
            $('h3', sbox).textContent = b.textContent.replace(/\.$/, '') + (en ? ` · ${en.textContent}` : '');
            const l = lead.textContent.trim(); $('.lead', sbox).textContent = l.charAt(0).toUpperCase() + l.slice(1);
            $('.body', sbox).replaceChildren(...[...$('.svc-more', c).childNodes].map((n) => n.cloneNode(true)));
            $('.count', sbox).textContent = `${si + 1} / ${svcs.length}`;
            if (dir && !still) { sbox.dataset.dir = dir > 0 ? 'next' : 'prev'; sbox.classList.remove('turn'); void sbox.offsetWidth; sbox.classList.add('turn'); }
        };
        const sopen = (c) => {
            sopener = c; svcs = cardsWithMore.filter((x) => x.parentElement === c.parentElement); sshow(svcs.indexOf(c)); sbox.showModal();
            document.documentElement.classList.add('modal-open');
            if (!still) {
                const r = ($('img, .ibox, svg.i, .n', c) || c).getBoundingClientRect(), f = $('article', sbox).getBoundingClientRect();
                $('article', sbox).animate([{ transform: `translate(${r.left - f.left}px, ${r.top - f.top}px) scale(.3)`, opacity: .3, transformOrigin: 'top left' }, { transform: 'none', opacity: 1, transformOrigin: 'top left' }], { duration: 380, easing: 'cubic-bezier(.2, .8, .2, 1)' });
            }
        };
        const sshut = () => {
            if (!sbox.open) return;
            if (still) { sbox.close(); return; }
            sbox.classList.add('closing');
            setTimeout(() => { sbox.classList.remove('closing'); sbox.close(); }, 200);
        };
        sbox.addEventListener('close', () => { document.documentElement.classList.remove('modal-open'); if (sopener) sopener.focus({ preventScroll: true }); });
        sbox.addEventListener('cancel', (e) => { e.preventDefault(); sshut(); });
        sc.addEventListener('click', sshut);
        sp.addEventListener('click', () => sshow(si - 1, -1));
        sn.addEventListener('click', () => sshow(si + 1, 1));
        sbox.addEventListener('click', (e) => { if (e.target === sbox) sshut(); });
        sbox.addEventListener('keydown', (e) => {
            if (e.key === 'ArrowRight') { e.preventDefault(); sshow(si + 1, 1); }
            if (e.key === 'ArrowLeft') { e.preventDefault(); sshow(si - 1, -1); }
        });
        cardsWithMore.forEach((c) => {
            c.tabIndex = 0;
            c.setAttribute('role', 'button');
            c.setAttribute('aria-haspopup', 'dialog');
            const hint = document.createElement('span');
            hint.className = 'svc-hint';
            hint.textContent = th ? 'รายละเอียด ›' : 'Details ›';
            ($('p', c) || c).append(hint);
            c.addEventListener('click', (e) => { if (e.target.closest('a, .sum')) return; c.classList.toggle('by-mouse', e.detail > 0); sopen(c); });
            c.addEventListener('keydown', (e) => { if (e.target !== c) return; if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); sopen(c); } });
        });
    }

    // rails: they move on by themselves while seen; under each card only its lead, the rest on a click
    all('[data-rail]').forEach((rail) => {
        const cards = all('.card', rail);
        cards.forEach((card) => {
            const p = $('p', card), lead = $('b', p);
            if (lead) {
                // what follows the lead waits in a span until the card is opened
                const rest = document.createElement('span');
                rest.className = 'rest';
                while (lead.nextSibling) rest.append(lead.nextSibling);
                p.append(rest);
            }
            clickable(card, cards);
        });

        const nav = document.createElement('div');
        nav.className = 'rail-nav';
        const at = () => { const x = rail.scrollLeft; return cards.reduce((b, c, i) => Math.abs(c.offsetLeft - cards[0].offsetLeft - x) < Math.abs(cards[b].offsetLeft - cards[0].offsetLeft - x) ? i : b, 0); };
        const go = (i) => rail.scrollTo({ left: cards[Math.max(0, Math.min(i, cards.length - 1))].offsetLeft - cards[0].offsetLeft, behavior: still ? 'auto' : 'smooth' });
        const mk = (dir, label) => {
            const b = document.createElement('button');
            b.type = 'button'; b.append(icon(dir < 0 ? 'back' : 'forward')); b.setAttribute('aria-label', label);
            b.addEventListener('click', () => { go(at() + dir); hold(); });
            return b;
        };
        const prev = mk(-1, th ? 'ก่อนหน้า' : 'Previous'), next = mk(1, th ? 'ถัดไป' : 'Next');
        nav.append(prev, next);
        rail.after(nav);
        const end = () => rail.scrollLeft + rail.clientWidth > rail.scrollWidth - 4;
        const ends = () => { prev.disabled = rail.scrollLeft < 4; next.disabled = end(); };
        rail.addEventListener('scroll', ends, { passive: true });
        addEventListener('resize', ends, { passive: true });
        ends();

        // every 4 s the next card, back to the first after the last; not while pointed at, touched, focused,
        // a card is open, the rail is off screen, or the visitor asks for less motion
        let seen = false, hovered = false, heldUntil = 0;
        const hold = () => { heldUntil = Date.now() + 8000; };
        rail.addEventListener('pointerenter', () => { hovered = true; });
        rail.addEventListener('pointerleave', () => { hovered = false; });
        rail.addEventListener('pointerdown', hold);
        rail.addEventListener('wheel', hold, { passive: true });
        new IntersectionObserver((es) => { seen = es[0].isIntersecting; }, { threshold: .5 }).observe(rail);
        if (!still) setInterval(() => {
            if (!seen || hovered || box.open || Date.now() < heldUntil || rail.contains(document.activeElement) || document.hidden) return;
            end() ? go(0) : go(at() + 1);
        }, 4000);
    });
})();

// the program list, in two groups (Desktop's, Server's): the filter shows both or one
(() => {
    const f = document.querySelector('.filter'), groups = [...document.querySelectorAll('.ed-group')];
    if (!f) return;
    const pick = (b) => {
        f.querySelectorAll('button').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
        groups.forEach((g) => { g.hidden = !!b.dataset.ed && g.dataset.ed !== b.dataset.ed; });
    };
    // /programs?ed=D or ?ed=S opens with that edition's programs (anything else: both)
    const want = new URLSearchParams(location.search).get('ed');
    const first = [...f.querySelectorAll('button')].find((b) => b.dataset.ed && b.dataset.ed === want);
    if (first) pick(first);
    f.addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) pick(b); });
})();

// the technology chapter's numbers count up the first time they are seen (at once for people who want no motion)
(() => {
    const nums = [...document.querySelectorAll('.counts.big b[data-n]')];
    if (!nums.length) return;
    const th = document.documentElement.lang !== 'en';
    const show = (b, v) => { b.textContent = (b.dataset.pre || '') + Math.round(v).toLocaleString('en-US') + (b.dataset.unit || '') + ('plus' in b.dataset ? '+' : ''); };
    if (matchMedia('(prefers-reduced-motion: reduce)').matches || !('IntersectionObserver' in window)) return;
    nums.forEach((b) => show(b, 0));
    const io = new IntersectionObserver((es) => es.forEach((e) => {
        if (!e.isIntersecting) return;
        io.unobserve(e.target);
        const b = e.target, to = +b.dataset.n, t0 = performance.now(), ms = 1300;
        const step = (t) => { const k = Math.min(1, (t - t0) / ms); show(b, to * (1 - Math.pow(1 - k, 3))); if (k < 1) requestAnimationFrame(step); };
        requestAnimationFrame(step);
    }), { threshold: .6 });
    nums.forEach((b) => io.observe(b));
    void th;
})();

// live: Phai OS's own Rust (public/phai.wasm, the lab's module) timed on the visitor's machine, once it is seen.
// Each test runs in short slices (at most ~12 ms each, then the page breathes) so scrolling never stutters.
(() => {
    const box = document.querySelector('.bench');
    if (!box || !('WebAssembly' in window)) return;
    const th = document.documentElement.lang !== 'en';
    const again = box.querySelector('.again');
    let rs = null, running = false;
    const enc = new TextEncoder();
    const put = (text) => { // the module's contract: alloc, write, call, free (its input is cut at 4 KB)
        const b = enc.encode(text), p = rs.alloc(b.length);
        new Uint8Array(rs.memory.buffer, p, b.length).set(b);
        return [p, b.length];
    };
    const thai = 'ระบบปฏิบัติการไผ่เขียนด้วยภาษาRustทุกชั้นยกเว้นเคอร์เนลทำงานได้โดยไม่ต้องต่ออินเทอร์เน็ตข้อมูลอยู่ในเครื่องของคุณภาษาไทยก่อนและใช้ฟรี';
    const block = 'x'.repeat(4000);
    const tests = {
        sha: { text: block, call: (p, n) => rs.sha256(p, n), per: (k, ms) => (k * 4000 / 1048576) / (ms / 1000), fmt: (v) => v.toFixed(v < 100 ? 1 : 0) },
        sign: { text: 'Phai OS', call: (p, n) => rs.sign(p, n), per: (k, ms) => k / (ms / 1000), fmt: (v) => Math.round(v).toLocaleString('en-US') },
        words: { text: thai.repeat(8), call: (p, n) => rs.words(p, n), per: (k, ms, w) => k * w / (ms / 1000), fmt: (v) => Math.round(v).toLocaleString('en-US') },
        draw: { text: 'น้ำใสไหลเย็นเห็นตัวปลา ผู้ใหญ่ฯ', call: (p, n) => rs.draw(p, n, 24), per: (k, ms) => k / (ms / 1000), fmt: (v) => Math.round(v).toLocaleString('en-US') },
    };
    const slice = () => new Promise((r) => setTimeout(r, 0));
    const measure = async (t, budget) => {
        const [p, n] = put(t.text);
        let k = 0, used = 0;
        try {
            t.call(p, n); // warm (fonts, the dictionary)
            while (used < budget) {
                const t0 = performance.now();
                do { t.call(p, n); k++; } while (performance.now() - t0 < 12);
                used += performance.now() - t0;
                await slice();
            }
        } finally { rs.free(p, n); }
        return [k, used];
    };
    const run = async () => {
        if (running) return; running = true; again.hidden = true;
        // how many words one run of the text has, from the module itself
        const [wp, wn] = put(tests.words.text); const wl = rs.words(wp, wn);
        const w = new TextDecoder().decode(new Uint8Array(rs.memory.buffer, rs.out_ptr(), wl)).split('\u001f').length; rs.free(wp, wn);
        for (const [id, t] of Object.entries(tests)) {
            const b = box.querySelector(`[data-b="${id}"] b`);
            b.classList.add('run'); b.textContent = th ? 'กำลังวัด…' : 'timing…';
            const [k, ms] = await measure(t, 350);
            b.classList.remove('run'); b.textContent = t.fmt(t.per(k, ms, w));
        }
        running = false; again.hidden = false;
    };
    again.addEventListener('click', run);
    const go = async () => {
        try {
            const res = await fetch(box.dataset.wasm);
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            rs = (await WebAssembly.instantiate(await res.arrayBuffer(), {})).instance.exports;
            run();
        } catch (err) {
            box.querySelector('.bench-note').textContent = th ? 'เบราว์เซอร์นี้โหลด WebAssembly ไม่ได้ จึงวัดไม่ได้' : 'This browser could not load the WebAssembly, so nothing was timed.';
            console.error(err);
        }
    };
    const seen = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) { seen.disconnect(); go(); } }, { threshold: .4 });
    seen.observe(box);
})();

// a note's mark (sup a.info) shows its note in a bubble: on hover or focus, or a tap on a phone (a second tap or a tap
// elsewhere closes it); the bubble stays inside the window. Without this script the mark still jumps to the note below.
(() => {
    const marks = [...document.querySelectorAll('sup a.info')];
    if (!marks.length) return;
    // the "i" never stands alone on a line: it is kept with the last word before it (the words up to the
    // last space, or the last 4 letters of Thai that has no spaces, go into one span that does not wrap)
    marks.forEach((a) => {
        const sup = a.parentElement, t = sup.previousSibling;
        if (!t || t.nodeType !== 3 || !t.data.trim()) return;
        const text = t.data.replace(/\s+$/, '');
        let cut = Math.max(text.lastIndexOf(' ') + 1, text.length - 4);
        while (cut > 0 && /[\u0E31\u0E34-\u0E3A\u0E47-\u0E4E]/.test(text[cut])) cut--; // never between a letter and its marks
        const keep = document.createElement('span');
        keep.className = 'nb';
        keep.textContent = text.slice(cut);
        t.data = text.slice(0, cut);
        sup.before(keep);
        keep.append(sup);
    });
    const pop = document.createElement('div');
    pop.className = 'note-pop'; pop.hidden = true; pop.setAttribute('role', 'tooltip'); pop.id = 'note-pop';
    document.body.append(pop);
    let shown = null;
    const hide = () => { pop.hidden = true; if (shown) shown.removeAttribute('aria-describedby'); shown = null; };
    const show = (a) => {
        const li = document.getElementById(a.hash.slice(1));
        if (!li) return;
        pop.textContent = li.textContent.trim();
        pop.hidden = false; shown = a; a.setAttribute('aria-describedby', 'note-pop');
        const r = a.getBoundingClientRect(), w = pop.offsetWidth, h = pop.offsetHeight;
        const left = Math.max(12, Math.min(innerWidth - w - 12, r.left + r.width / 2 - w / 2));
        const below = r.bottom + 8 + h < innerHeight - 8;
        pop.style.left = left + 'px';
        pop.style.top = (below ? r.bottom + 8 : Math.max(8, r.top - 8 - h)) + 'px';
    };
    const hover = matchMedia('(hover: hover)').matches;
    marks.forEach((a) => {
        a.addEventListener('click', (e) => { e.preventDefault(); shown === a ? hide() : show(a); });
        a.addEventListener('focus', () => show(a));
        a.addEventListener('blur', hide);
        if (hover) { a.addEventListener('mouseenter', () => show(a)); a.addEventListener('mouseleave', hide); }
    });
    document.addEventListener('click', (e) => { if (shown && !e.target.closest('sup a.info')) hide(); });
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hide(); });
    addEventListener('scroll', hide, { passive: true });
    addEventListener('resize', hide, { passive: true });
})();
