# phai-admin: Phai Server's pages at `/phai/`

Phai's own specification (docs/blueprint.md 2.3, milestone ก5). The pages are plain HTML in Thai,
answered by `phaid` itself: no PHP, one CSS file, and everything works with no JavaScript, so an old
phone opens them. The look is the owner's (blueprint 2.6, 2026-12-02): water-drop glass on black and
emerald. `/phai/glass.js` (WebGL, where the device has a GPU) only adds the moving light, the lens
at the glass's edges and the rim that follows the phone's tilt; without it the CSS glass stays.
The code is `crates/phai-admin` (pages and rules, tested anywhere) on `crates/phai-http`
(RFC 9110/9112); `phaid` does the work behind them. Version 1, 2026-12-02.

## 1. Where

| | |
|---|---|
| Port | TCP 80 on every address (`phaid --http ADDR` changes it). When Phai ERP comes with Apache (ก7), Apache takes 80 and passes `/phai/` to `phaid` on `127.0.0.1:8080` (blueprint 2.2) |
| Name | `http://<hostname>.local/phai/`, from `phai-discover` (mDNS, RFC 6762) |
| Firewall | `server/iso/overlay/etc/nftables.d/phai.nft` opens TCP 80 and UDP 5353 |
| `/` | 303 to `/phai/` |

## 2. Pages

| Path | Who | What |
|---|---|---|
| `/phai/` | anyone on the LAN | status: one big word (ปกติ / เตือน), the machine, how long it has run, memory, load, phaid; a QR of the page's own address; refreshes every 30 s |
| `/phai/login` | anyone | the PIN (section 3) |
| `/phai/logout` | signed in | POST: ends the session |
| `/phai/backup` | signed in | the backups in `/var/backups/phai`; POST makes one (`phai-backup`, docs/backup-format.md) |
| `/phai/install` | signed in, running from the CD | choose the disk and the name, tick "everything on it is lost", install (`phai-install disk`); then `/phai/install/progress`, refreshed every 2 s |
| `/phai/power` | signed in | restart or shut down, each asked once more before it happens |
| `/phai/style.css`, `/phai/glass.js`, `/phai/favicon.svg`, `/phai/icon-*.png`, `/phai/qr.svg` | anyone | the look and its 3D layer (linked with `?v=` a hash of both, so phones take new ones at once), the bamboo mark, the QR of `http://<Host>/phai/` |

Words people read are Thai (CLAUDE.md). An error from the work behind a page (English, for the
log) is written to `/var/log/phaid.log`; the page says in Thai what happened.

## 3. Signing in: the PIN

- `phaid` makes a 6-digit PIN from `/dev/urandom` when it starts, keeps it in `/run/phai/pin`
  (root, 0600; `/run` is emptied at each boot, so each boot has a new PIN; a restarted `phaid`
  keeps the PIN of this boot).
- The machine's own screen shows it, with a QR of the admin page (`/etc/local.d/phai.start` draws
  the login screen; `phai qr TEXT` draws a QR on the console). Seeing the screen is being at the
  machine: the same trust as its keyboard. On the CD the QR goes to `/phai/install`.
- A right PIN gives a session: a cookie `phai_session` of 128 random bits, `HttpOnly`,
  `SameSite=Strict`, `Path=/phai/`, good for 8 hours. Sessions live in `phaid`'s memory only.
- Wrong PINs: every try takes 1 second, one try at a time for the whole machine; after 10 wrong in
  a row signing in is closed for 10 minutes. Guessing then takes about a year on average.

## 4. Safety

- Every change is a POST from a form on these pages, with the session cookie. `SameSite=Strict`
  keeps the cookie off requests other sites make; a POST whose `Origin` names another host is
  refused (403) as well.
- No TLS yet (blueprint 2.2): on the office LAN the PIN and the cookie travel in clear. Phai's TLS
  1.3 (ร7) or Apache in front closes this.
- `phai-http`'s limits: request line 8 KiB, header 16 KiB in 64 lines, body 1 MiB; 10 s to send a
  request; at most 32 connections at once (more wait their turn in the kernel's queue).
- Everything shown is escaped HTML (`&<>"'`).

## 5. Tests

- `phai-admin`: every page from fixed data; each page `lang="th"` and no English word outside
  names (Phai, PIN, QR, units); the PIN rules (right, wrong, the 1 s, the lock, the session's end);
  POST without a session or from another origin refused; install shown only from the CD.
- On the VM: `server/tools/iso-test.sh` G5a-G5g (milestone ก5, docs/blueprint.md section 4).
- With a real phone on the same LAN (the owner): `http://<name>.local/phai/` opens, and the QR on
  the screen installs.
