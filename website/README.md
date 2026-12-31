# เว็บระบบปฏิบัติการไผ่ · Phai OS website (phai-os.monrak.net)

**This folder, `website/` in the phai-os repository, is the source of the site.** It is a site of ภาษาไผ่ · PHS
(pages `.phs`, `phs dev` runs it). The copy at `D:\DesktopServer\www\phai-os` is only the served copy: change the site
here, commit, then copy it out.

- Run it here: `D:/Project.Rust/phai-phs/target/debug/phs.exe dev D:/Project.Rust/phai-os/website --listen 127.0.0.1:8061`
- Copy it out to the served folder (nothing is deleted there; its `target/`, `data/` and `html/` are its own):
  `sh tools/copy-out.sh` (or `tar --exclude=./target --exclude=./data --exclude=./html --exclude=./wasm/target --exclude=./shots -cf - . | tar -xf - -C D:/DesktopServer/www/phai-os`)
- The themes (`public/themes.css`, `public/themes.js`) are written by `sh tools/themes.sh` from Phai Studio's phai-theme
  (Phai OS's twelve looks and their theme packs): never by hand. Run it again after a theme changes in Studio.
- Every screenshot is drawn in each of the twelve looks by Phai OS's own code wearing that look (no filter on a green
  picture): `public/shots/SHOT-LOOK.webp`, written by `sh tools/shots.sh` (phai-display's preview, and each program's
  own `--picture` with `PHAI_LOOK`); a page names it `<img data-shot="SHOT" src="/shots/SHOT-grove.webp">` and v2.js
  swaps it for the look worn (lazy pictures are fetched only in that look). Run it again after a theme or a screen
  changes. `console-qr.webp` stays one picture: the text console is the same in every look.
- The grove's moving clips (`public/shots/grove-ID.webp`, about 4 MB each, one per look) are not in git:
  `sh tools/grove-themes.sh` draws them with phai-display's own code (piped to the encoder, nothing large on the
  disk); the served copy has them.
- The moving clips of the real Desktop (`public/clips/NAME.webp` and `NAME-still.webp`, in git, about 0.75 MB for four):
  recorded from a Preview CD installed in QEMU (QMP screendump, about 10 frames a second) and made by
  `python tools/clip-encode.py FRAMES NAME`; a page names one `<img data-clip="/clips/NAME.webp" src="/clips/NAME-still.webp">`
  and v2.js plays it when it comes near, never for a visitor who asked for less motion. Recorded in the grove look: the
  same clip in every look. Record them again when the screens they show change.
- What /download says of Alpha 1.5.6 is in one place: `src/alpha.rs` (the version, the address, Phai USB) and `src/discs.txt` (the four discs' sizes and
  SHA-256, written by `sh tools/fill-discs.sh FOLDER...` from the real files, never by hand). A disc with no SHA-256 there gets no button but
  ยังทำอยู่ ไม่เสร็จ. The installer's pictures, `public/shots/setup-*.webp`, are drawn by phai-display's `preview` example with made-up names.
- **A link that leaves the site opens in a new tab, always:** `<a rel="noopener" target="_blank" href="https://...">`, downloads from GitHub too; a link inside the site never does.
- Putting the site on the server (`sh tools/deploy.sh`) is the owner's word, every time.
- `countdown/` is the page before the opening: `sh tools/deploy.sh --countdown` puts it up (the open version stays kept, `--reopen`
  puts that back). Its comments are in one Phai SQL file on the server (`comments.phdb`, no visitor's address kept);
  `sh tools/comments.sh` lists them, `show N` and `hide N` change them, `save FILE` copies them all.
  At most 8 from one address and 1,500 from everyone in ten minutes. AI crawlers that say who they are get 404, and robots.txt asks them away;
  one that passes for a person's browser cannot be told apart, only held to those numbers.
- Nothing secret lives here: the signing key and the SSH key that deploy.sh names stay in the owner's home folder.
- **No AI on the other sites of monrak.net** (the owner, 2026-12-23): `no-ai/setup.sh`, run on the web server as root, puts one rule on ten sites (404 for AI by the names
  they give, robots.txt with the site's own lines after ours); `setup.sh remove` takes it out. A site that changes its own robots.txt: delete its copy in
  `/www/server/phai-robots/` and run it again. A new site is added to `sites=` in it. In since 2026-12-23, eleven sites tried with ten names each.
