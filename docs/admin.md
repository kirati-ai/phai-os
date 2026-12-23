# phai-admin: Phai Server's pages at `/phai/`

Phai's own specification (docs/blueprint.md 2.3, milestone ก5). The pages are plain HTML in Thai,
answered by `phaid` itself: no PHP, one CSS file, and everything works with no JavaScript, so an old
phone opens them. The look is Phai's (blueprint 2.6): water-drop glass on black and
emerald. `/phai/glass.js` (WebGL, where the device has a GPU) only adds the moving light, the lens
at the glass's edges and the rim that follows the phone's tilt; without it the CSS glass stays.
Behind the glass is a misty bamboo grove, drawn by us: live in glass.js, still in `/phai/grove.svg`. A device that cannot
draw it in time gets a coarser picture, twice, then the still one. The status page's facts are cards, three to a row, one on a phone.
The code is `crates/phai-admin` (pages and rules, tested anywhere) on `crates/phai-http`
(RFC 9110/9112); `phaid` does the work behind them. Version 1, 2026-12-02.

## 1. Where

| | |
|---|---|
| Port | TCP 80 on every address (`phaid --http ADDR` changes it). When Phai ERP comes with Apache (ก7), Apache takes 80 and passes `/phai/` to `phaid` on `127.0.0.1:8080` (blueprint 2.2) |
| Name | `http://<hostname>.local/phai/`, from `phai-discover` (mDNS, RFC 6762) |
| Firewall | `server/iso/overlay/etc/nftables.d/phai.nft` opens TCP 80 and UDP 5353 |
| `/` | 303 to `/phai/` |
| Who | **The office only** (decision 52): a page is answered only to an address of the office's own networks - loopback, IPv4's private networks (RFC 1918) and link-local (RFC 3927), IPv6's unique local (RFC 4193) and link-local - or of a network this machine is on (an office on public addresses, IPv6's global prefix), or of a network `/etc/phai/admin-from` adds (`ADDRESS/BITS` a line, `#` a comment; at most 256; a wrong line is said in `/var/log/phaid.log` when phaid starts). Any other address gets 403 and one Thai line; only the look's files (`style.css`, `glass.js`, the icons) are answered to it. Through Phai Web (`/phai/` on port 80 when the web role has it) the address is the one Phai Web writes in `X-Forwarded-For`, trusted only from this machine; one that cannot be read is no address |

## 2. Pages

| Path | Who | What |
|---|---|---|
| `/phai/` | anyone on the LAN | status: one big word (ปกติ / เตือน), the machine, how long it has run, memory, load, phaid; a QR of the page's own address; refreshes every 30 s |
| `/phai/login` | anyone | an admin's name and password; `?pin` (and on the CD) the PIN (section 3) |
| `/phai/recover` | the PIN, installed | a new password for an admin, or the first admin when there is none (section 3) |
| `/phai/logout` | signed in | POST: ends the session |
| `/phai/backup` | signed in | the backups in `/var/backups/phai`; POST makes one (`phai-backup`, docs/backup-format.md) |
| `/phai/install` | signed in, running from the CD | choose the disk and the name, tick "everything on it is lost", install (`phai-install disk`); then `/phai/install/progress`, refreshed every 2 s |
| `/phai/power` | signed in | restart or shut down, each asked once more before it happens |
| `/phai/people` | signed in | ผู้ใช้และกลุ่ม: the office's people, groups, password rules and shares (docs/directory.md); a removal is asked once more |
| `/phai/shares` | signed in | แชร์ไฟล์: turning file sharing on or off (off asked once more), the shared folders |
| `/phai/style.css`, `/phai/glass.js`, `/phai/favicon.svg`, `/phai/icon-*.png`, `/phai/qr.svg` | anyone | the look and its 3D layer (linked with `?v=` a hash of both, so phones take new ones at once), the bamboo mark, the QR of `http://<Host>/phai/` |

Every page is a Phai Studio form (`crates/phai-admin/src/*.phf`: login, recover, people, confirm, shares,
backup, install, progress, power), written as plain HTML by `phai_surface::html` (Studio's docs/phaiform.md); the
program's code gives the data and reads what was pressed (`button=<id>`), never lays out a page. The POSTs of before
(`op=`, `do=...&sure=yes`, `pin=`) are still read. A button's words stay on one line from 280 px up: under 341 px the
bar at the bottom shows its icons, its words in their tooltips; the header's two pills go on two rows.

Words people read are Thai (the project rule). An error from the work behind a page (English, for the
log) is written to `/var/log/phaid.log`; the page says in Thai what happened.

## 3. Signing in

After the security audit's MEDIUM-06 (decision 52): as on Windows Server, an admin
signs in with their own name and password; the PIN is the key of the machine's screen, kept for
what has no account to sign in with.

- **Who may**: a person in the office's ผู้ดูแลออฟฟิศ (group `admins` of Phai Directory,
  docs/directory.md) whose account is turned on, and this machine's own owners: the people of
  `/etc/passwd` (uid 1000 and up, not an office id, a shell that signs in) in group `wheel`, as the
  installer makes its person. A name in the directory is checked there; any other in `/etc/shadow`.
- **A try**: one at a time for the whole machine, each taking 1 second. A wrong password and a name
  that is not there are the same answer, in the same time. "Turned off" and "not an admin" are said
  only to someone whose password was right. Five wrong passwords for one name in a minute hold that
  name for the rest of the minute, counted together with the Desktops' sign-ins
  (`crates/phaid/src/dir.rs`, `may_try`); other names go on. Every try is a line of
  `/var/lib/phai/directory.log`, never with the password.
- **A session**: a cookie `phai_session` of 128 random bits, `HttpOnly`, `SameSite=Strict`,
  `Path=/phai/`, good for 8 hours, in `phaid`'s memory only (at most 256 at once; the oldest goes).
  Each request checks that its person is still an admin: taken out of `admins` or `wheel`, turned
  off or removed, their session ends at once. Changes to the directory from the pages are logged
  with their name (`rung(page)`).
- **The PIN**: `phaid` makes a 6-digit PIN from the kernel's random source when it starts, keeps it
  in `/run/phai/pin` (root, 0600; `/run` is emptied at each boot, so each boot has a new PIN; a
  restarted `phaid` keeps the PIN of this boot). The machine's own screen shows it, with a QR of
  the admin page (`/etc/local.d/phai.start` draws the login screen; `phai pin` prints it). Seeing
  the screen is being at the machine: the same trust as its keyboard. It opens:
  - **on the CD** every page: there are no accounts yet, and installing is the work (the QR goes
    to `/phai/install`);
  - **on an installed machine** only `/phai/recover` (`/phai/login?pin`, "ลืมรหัสผ่าน"): a new password
    (at least 8, and the office's policy for an office person) for one of the admins above, or,
    when there is none, the first admin, made in the directory and put in `admins` (undone if the
    second step fails). Done, the PIN's session ends and the admin signs in with the new password.
    Every use of the PIN is a line of `/var/log/phaid.log`.
- **Wrong PINs**: every try takes 1 second, one at a time; after 10 wrong in a row the PIN is closed
  for 10 minutes (an admin's own password still signs in meanwhile). Guessing then takes about a
  year on average; and the PIN no longer opens the machine's work on an installed machine.

### 3.1 The second step: the phone's 6-digit code (docs/decisions.md 2026-12-16)

On an installed machine an admin's right password opens nothing by itself: a session of 5 minutes (`STEP_SECONDS`)
asks for the 6-digit code of their phone's authenticator app (TOTP, RFC 6238: HMAC-SHA-1, 30 s; any app of the
standard reads it, Google's and Microsoft's alike, with no network). phai-crypto's `otp` (RFC 4226, 6238, 4648 with
their own vectors) checks it.

- No code yet: the same session shows ตั้งรหัส 6 หลัก (two_step.phf) with a QR of an `otpauth://` address
  (/phai/two-step.svg, for that session only, `no-store`) and the secret in groups of four; the first code the app
  shows confirms it, and only then is the secret kept.
- Kept by phaid in /etc/phai/two-step (root's, 0600, written whole): each admin's secret and the step used last.
  A code counts once (one watched over a shoulder is refused), the step before and after count (a phone 30 s off).
- Each try takes 1 s, one at a time for the machine; 5 wrong codes end the step and the password is asked again.
- A lost phone: a new password set with the PIN at the machine (/phai/recover) clears that admin's code, set up again
  at the next sign-in. A person removed from the directory takes their line away (a new person of the same name never
  takes the old phone's codes).
- On the CD (no accounts) the PIN alone, as before.

## 4. Safety

- Every change is a POST from a form on these pages, with the session cookie. `SameSite=Strict`
  keeps the cookie off requests other sites make; a POST whose `Origin` names another host is
  refused (403) as well.
- Only the office's addresses are answered (section 1).
- HTTPS beside HTTP (ร7). Since ว4 (2026-12-10, docs/web.md), on an installed machine a page asked
  over HTTP is sent to the same page over HTTPS (301; a form 308, which keeps its method), so the
  password and the cookie no longer travel in clear; the authority's certificate
  (`/phai/phai-ca.crt`) stays on HTTP, since a browser needs it before it trusts HTTPS. On the CD
  everything stays on HTTP (a phone installs before anything trusts the machine), and so does a
  machine with `/etc/phai/no-https`. Over HTTPS the session cookie is `Secure`. Through the web
  role, phai-web says how a request came in its own `X-Forwarded-Proto` (the asker's is dropped),
  believed from this machine only (`phai_admin::Over`).
- `phai-http`'s limits: request line 8 KiB, header 16 KiB in 64 lines, body 1 MiB; 10 s to send a
  request; at most 32 connections at once (more wait their turn in the kernel's queue).
- Everything shown is escaped HTML (`&<>"'`).
- Every answer carries its guards (`phai_admin::GUARDS`, since 2026-12-16): a Content-Security-Policy of its own
  files only (no script or style written in the page, no plug-in, forms post only here, no `<base>`),
  `frame-ancestors 'none'` and `X-Frame-Options: DENY` (no other site may frame a page and trick a click),
  `nosniff`, `Referrer-Policy: same-origin`. The pages have no inline script, style or handler, and glass.js only
  draws with WebGL, so nothing of theirs is refused.

## 5. Tests

- `phai-admin`: every page from fixed data; each page `lang="th"` and no English word outside
  names (Phai, PIN, QR, units); an admin's sign-in (wrong, not an admin, too long, the 1 s, their
  name on the page and on changes), the session ended when they are no longer an admin; the PIN
  rules (right, wrong, the 1 s, the lock, the session's end), on an installed machine only
  `/phai/recover` (short, mismatched, not an admin's, a second first admin refused); the first
  admin; the office's addresses and those refused, `X-Forwarded-For` from this machine only,
  `/etc/phai/admin-from`; POST without a session or from another origin refused; install shown
  only from the CD.
- `phaid` (`dir.rs`): the owners read from passwd and group, a new hash in shadow, the sign-in
  against the directory and `/etc/shadow` (admins, others, turned off, five wrong in a minute), a
  new password through each.
- On the VM: `server/tools/iso-test.sh` G5a-G5g (milestone ก5, docs/blueprint.md section 4).
- With a real phone on the same LAN: `http://<name>.local/phai/` opens, and the QR on
  the screen installs.

## 6. The site: the pages as a PHS site (docs/decisions.md 2026-12-16)

The dashboard, and in time each page here, is a PHS site of Studio forms (server/sites/phai-admin, as it comes).
phaid stays the door: the ports, TLS, the office's addresses, signing in with its two steps, the limits.

- **The way in.** `/phai/dash` and what is under it (`SITE_PREFIX`) is passed to the site at 127.0.0.1:9180 (its
  toml: `fastcgi = false`, `user = "phai-admin"`) only for an admin's whole session (the password and the code;
  never a half session or the PIN's); anyone else is sent to sign in. phaid sends the method (GET, HEAD, POST),
  the path and query, the body's type and length, and `Phai-Session`: the session itself. Nothing else of the
  asker's, and never who they are.
- **What comes back** (`from_site`): a plain status (else 502), a type a page has (HTML, text, CSS, JSON, SVG, PNG,
  JPEG, WebP: never a script), Cache-Control, a `Location` under `/phai/dash`; no cookie, nothing else. 8 MiB at
  most (`SITE_MOST`, read no further), 30 s in all. phaid's guards on it, whatever it said. No site: 503 in Thai.
- **Who is asking.** The site never believes a header about a person. It asks phaid on `/run/phai-admin.sock`
  (root and the group phai-admin, 0660; the caller's uid checked as root or phai-admin), a phai-ipc frame
  `{"id":N,"cmd":C,"session":S}`; phaid answers only for a whole admin session still alive whose person is still an
  admin (`Admin::admin_of`), so a page that made up a session, or a program on the machine that reached the site's
  port, gets nothing. Commands: `whoami` (login, name), `status`, `history`, all read only; one that changes the
  machine is added with its own check when a page needs it. 16 connections at a time, 5 s a frame.
- **The site itself** (server/sites/phai-admin, a Phai Studio project `phai-admin.phj`): `phs new --form`'s shape without
  a database (its pages need none). Its one page is the form `pages/phai/dash.phf` (`platform = "phs"`, so its address
  is `/phai/dash`); Studio writes `dash_ui.rs` and `dash.phs` from it, and `dash.rs` fills it: `status` and `history`
  asked with the session `ui.header("Phai-Session")` gives (phs-form, phai-phs ad0fee0), each at most 5 s; the line of
  facts over the charts, and four charts: the machine's last hour (CPU and memory in %), the network (KB a second),
  today's people by the hour, the last 7 nights' backups (MiB, a failed night empty with its words under the chart).
  Without a session, or when phaid does not answer, nothing of the machine is shown, only words saying so. Its look:
  the layout links the admin pages' `/phai/style.css` and header, and its `theme.css` is Studio's `phai:dark`, written
  by Studio into `public/phai/dash/phai-form.css` (Cargo.toml's `base = "/phai/dash"`: the only path phaid passes).
  Built and packed by `phs pack . --target x86_64-unknown-linux-musl`; its toml `/etc/phs/sites/phai-admin.toml`
  (`listen = "127.0.0.1:9180"`, `fastcgi = false`, `user = "phai-admin"`, `package = "phai-admin-site"`).
