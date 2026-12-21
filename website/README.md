# เว็บระบบปฏิบัติการไผ่ · Phai OS website (phai-os.monrak.net)

**This folder, `website/` in the phai-os repository, is the source of the site.** It is a site of ภาษาไผ่ · PHS
(pages `.phs`, `phs dev` runs it). The copy at `D:\DesktopServer\www\phai-os` is only the served copy: change the site
here, commit, then copy it out.

- Run it here: `D:/Project.Rust/phai-phs/target/debug/phs.exe dev D:/Project.Rust/phai-os/website --listen 127.0.0.1:8061`
- Copy it out to the served folder (nothing is deleted there; its `target/`, `data/` and `html/` are its own):
  `sh tools/copy-out.sh` (or `tar --exclude=./target --exclude=./data --exclude=./html --exclude=./wasm/target --exclude=./shots -cf - . | tar -xf - -C D:/DesktopServer/www/phai-os`)
- The themes (`public/themes.css`, `public/themes.js`) are written by `sh tools/themes.sh` from Phai Studio's phai-theme
  (Phai OS's twelve looks and their theme packs): never by hand. Run it again after a theme changes in Studio.
- The grove's moving clips (`public/shots/grove-ID.webp`, about 4 MB each) are not in git: `sh tools/grove-themes.sh`
  draws them with phai-display's own code; the served copy has them. Themes without a clip of their own wear the
  green one turned to their hue (`--grove-turn` in themes.css).
- Putting the site on the server (`sh tools/deploy.sh`) is the owner's word, every time.
- Nothing secret lives here: the signing key and the SSH key that deploy.sh names stay in the owner's home folder.
