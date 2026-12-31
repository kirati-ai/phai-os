# phai-ipc: how Phai's programs talk to `phaid`

Phai's own specification (docs/blueprint.md 2.2, milestone ก2). `phaid` is the one daemon of a
Phai machine: it does the work that needs root and keeps the machine's state. Every other Phai
program (`phai`, the admin page, later the Desktop's settings) asks it through this protocol, and
**only the commands listed here are accepted**. The code is `crates/phai-ipc`; JSON is
`crates/phai-json` (RFC 8259). Version 1, 2026-12-01.

## 1. The socket

| | |
|---|---|
| Path | `/run/phaid.sock` (Unix domain, `SOCK_STREAM`) |
| Owner and mode | `root:root`, `0600`: a user who is not root cannot open it (the kernel refuses `connect`) |
| Second check | `phaid` reads the peer's credentials (`SO_PEERCRED`) and closes the connection unless `uid` is 0 |
| Who makes it | `phaid` at start: removes a stale file, binds, then sets the mode before `listen` |

## 2. Frames

Each message, both ways, is one frame:

```
+----------------------+-------------------------------+
| length: u32, big end | body: `length` bytes of UTF-8 |
+----------------------+-------------------------------+
```

- The body is one JSON object (RFC 8259), nothing before or after it but JSON whitespace.
- `length` is at most **1 MiB** (1 048 576). A larger length, or a body that is not UTF-8 or not a
  JSON object, is a protocol error: the side that reads it answers once with an error if it can
  (section 4) and closes the connection.
- A connection may carry many requests, one after the other; each request has exactly one reply,
  in order. `phaid` closes a connection that sends nothing for 5 seconds.

## 3. Requests and replies

Request:

```json
{"v": 1, "id": 7, "cmd": "status", "args": {}}
```

| field | type | |
|---|---|---|
| `v` | number | the protocol version; must be `1` |
| `id` | number | chosen by the asker (a whole number 0 to 2^53 - 1), sent back in the reply |
| `cmd` | string | one of the commands in section 5 |
| `args` | object | optional; the command's arguments (section 5). An argument the command does not take, or of the wrong type, is `bad-args` |

A field not in this table is an error (`bad-request`), so a mistyped field is never silently
ignored.

Reply, when the command worked:

```json
{"v": 1, "id": 7, "ok": true, "data": { ... }}
```

Reply, when it did not:

```json
{"v": 1, "id": 7, "ok": false, "error": {"code": "unknown-command", "message": "no command \"reboot\""}}
```

`id` is `null` in a reply when the request had no usable `id`.

## 4. Error codes

| code | when |
|---|---|
| `bad-frame` | the length is over 1 MiB, or the body is not UTF-8 |
| `bad-json` | the body is not JSON, or not a JSON object |
| `bad-request` | `v` is not 1, `id` or `cmd` is missing or of the wrong type, or there is a field not in section 3 |
| `unknown-command` | `cmd` is not in the list of section 5 |
| `bad-args` | `args` is not an object, or has an argument the command does not take |
| `failed` | the command ran and failed; `message` says why |

`message` is English, for logs and the console; programs that show it to people choose Thai words
by `code`.

## 5. Commands (version 1)

| cmd | args | data |
|---|---|---|
| `ping` | none | `{}` |
| `version` | none | `{"phaid": "0.1.0", "protocol": 1}` |
| `status` | none | the machine now, below |
| `backup` | `to`: text, optional (`/var/backups/phai`); `nightly`: true/false, optional (a `-nightly` file, and only the last 7 of them kept) | the backup made (docs/backup-format.md), sealed for the machine key and the recovery key (section 6), below; with `nightly`, `removed` too: the older nightly files deleted |
| `update` | `file`: text, required; `check`: true/false, optional | the update applied (docs/update-format.md 4), below; with `check` true only checked |
| `restore` | `file`: text, required; `to`: text, optional (the folder of `file`), where the backup made first goes; `root`: text, optional (`/`); `check`: true/false, optional; `recovery`: text, optional (the 48 digits, dashes and spaces allowed: a sealed backup this machine's keys do not open) | the restore, below; with `check` true only the check, nothing written; a sealed backup no key given opens is refused `sealed for another key (it opens with the machine or the recovery key)` |
| `backup-keys` | none | the keys backups are sealed for (docs/backup-format.md 6.1): `{"machine": true/false, "recovery": true/false, "sealed": N, "plain": N}`, the backups in /var/backups/phai by kind |
| `backup-recovery-set` | `recovery`: text, optional (typed); without it, the key `disk-recovery-key` made and the window had kept | the backups' recovery key set, and the sealed backups in /var/backups/phai wrapped for it in place: `{"set": true, "rewrapped": N, "failed": [...]}`; a key with a wrong digit refused `refused (not a recovery key) \| กุญแจกู้คืนกลุ่มที่ N ไม่ถูกต้อง ...` before anything changes. `disk-encrypt` and `disk-recovery-new` set it too: one recovery key for the machine |
| `history` | none | the dashboard's charts (/phai/), phaid's own reading of proc(5) every 5 s (phai-sys perf.rs `Hour`): `{"minutes": [...], "cpu": [...], "mem": [...], "net": [...], "cpus": N, "mem_total_kib": N}`, oldest first, at most 60, a minute each (seconds since 1970 / 60), CPU and memory 0..1, net bytes a second received and sent together; a minute with no reading is null; `"people"`: 24 numbers, the office's people signed in at a Phai Desktop in each hour of today (local time, each person once an hour, from /var/lib/phai/directory.log), an hour still to come null; `"nights"`: the last 7 nightly backups, oldest first, `{"date": "YYYY-MM-DD", "ok", "bytes", "ms", "why"}` (from /var/lib/phai/nightly.log, which each nightly `backup` writes, a failure too, its words at most 200 characters) |
| `office-pin` | `new`: true/false, optional (another PIN in place of the open one); `cancel`: true/false, optional; `look`: true/false, optional (only shown: none is made, `{"pin": null, ...}` when none is open) | a Server's PIN for joining (docs/link.md): `{"pin": "042913", "seconds": 600, "wrong": 0, "server": NAME, "port": 7419}`, the open one if there is one; with `cancel`, `{"pin": null}` |
| `office-machines` | none | `{"server": NAME, "key": HEX, "machines": [{"name", "key", "joined"}]}`, the machines that joined |
| `office-remove` | `name`: text, required | `{"removed": true/false, "revoked": N}`; a removed machine must join with a new PIN, and its certificates are revoked (บร4) |
| `cert-revoke` | `serial`: text (hex, as in /etc/phai/tls/issued) or `machine`: text; `why`: text | `{"revoked": N}`; the revocation list `/phai/ca.crl` is made again at once (บร4, a Server) |
| `cert-issue` | `csr`: text (PEM, PKCS #10); `days`: text (1 to 397, default 397) | `{"pem", "serial", "until"}`: the certificate and the authority in PEM; names outside the office's are refused (บร5, a Server) |
| `ca-step` | `step`: text, `prepare`, `switch` or `retire` | `{"phase": "prepared" \| "moved" \| "one"}`: the office moved to a new authority one step at a time, a step out of order refused (บร5ข, a Server) |
| `office-join` | `address`: text, required (`HOST`, `HOST:PORT`, `[IPv6]:PORT`; port 7419 if none); `pin`: text, required; `name`: text, optional (the host name) | a Desktop joins: `{"server", "name", "key", "ping": true}`, `replaced` when it left another office; refused as `failed` with `refused (CODE): ...`, CODE one of no-pin, too-fast, wrong-pin, stranger, bad-name, pin-used |
| `office-leave` | none | a Desktop leaves its office: the Server told over phai-link (it takes the machine off its list), every office person remembered here locked (homes kept), `/etc/phai/link/office` removed: `{"ok": true, "server", "told", "locked"}`, `told` false when the Server did not answer (it still lists the machine); `failed` `not-joined: ...` in no office |
| `office-find` | none | the Phai Servers on this machine's networks (mDNS `_phai._tcp` for 2 s, `edition=server` only, each address once, at most 256): `{"servers": [{"name", "address", "version"}]}` |
| `office-sign-out` | `login`: text, required | a Desktop, at logout (phai-display asks it after the person's programs ended): the person's shares at `/run/phai-office/LOGIN` unmounted and the Server told to drop their token: `{"ok": true, "login", "told"}`; with no shares mounted, nothing is done (`told` false) |
| `office-sign-in` | `login`, `password`: text, required | a Desktop in an office: the Server asked over phai-link (docs/directory.md 3), else the copy remembered here: `{"ok": true, "login", "online", "must_change", "policy"}` (policy: the office's for this person, from the Server or as kept at /etc/phai/link/policy/LOGIN when it is away; the person written into passwd, group, shadow and given a home) or `{"ok": false, "why", "thai"}`, why one of wrong, off, too-fast, away (no Server, never remembered here), removed (the Server removed this machine), clash (a local account has the name); `failed` `not-joined: ...` in no office |
| `office-password` | `login`, `old`, `new`: text, required | a new password set at the Server (it must answer), the remembered copy made from it: `{"ok": true, "login"}` or `{"ok": false, "why", "thai"}`, why also short (under 8 letters, or under what the person's policy asks: the Thai says how many), away |
| `dir-show` | none | the directory (docs/directory.md) with no password hashes: `people` (with `has_password`, `active`, `in`: groups at every depth), `groups`, `shares` with their `rules`, `admins` |
| `dir-change` | `change`: text, required (a change as JSON: `{"op": "add-person", "login", "display", "password"}`, ops in phai-directory's `change_from_value`, `set-policy` among them; a new password shorter than the person's policy asks is refused); `by`: text, optional (who, for the log; `root`) | `{"done": "what was done"}`, `system` too when Linux's files could not be updated; a refused change is `failed` as `refused (English) \| Thai` and nothing changed |
| `dir-access` | `login`, `share`: text, required; `path`: text, optional | `{"level": "read-write", "thai": "อ่านเขียน"}`: what that person may do there now |
| `services` | none | เพิ่มบริการ's roles (`crates/phaid/src/services.rs`): `{"services": [{"name": "files", "service": "phai-smb", "on", "here"}]}`, `on` while its name is in the default runlevel, `here` when its service file (/etc/phai/services) is on this machine. The last, `apps` (LibreOffice for now, until Phai Office is ready; `crates/phaid/src/apps.rs`), is packages, not a service: `service` is `""`, `on` while they are installed, `doing` (Thai, `""` when idle) while it installs or removes, `error` (Thai) why the last press did not work |
| `service-on`, `service-off` | `name`: text, required, a role's name (`files`; any other name is `bad-args`, never a service named by the request); `service-on` only: `office`: bool, for `sql` only (docs/sql.md ฐ2) | the role's service linked into the default runlevel or unlinked, as `rc-update add\|del` does, then `phai-init reload` starts or stops it: `{"service", "on", "note"}`; `failed` when its service file is not on this machine. `apps` answers at once and installs behind (from Phai's CD or stick when one is in the machine, else from Alpine), `services` says how it goes; `failed` while one is at work. With `office` on `sql`: /etc/phai/sql.conf set and the service file, certificate and firewall made to follow it; a role already on is started again only when something changed and answers `{"service", "on", "office", "note"}` |
| `net-set` | `card`: text, required (a card in /sys/class/net, not `lo`); `way`: text, required, `dhcp` or `fixed`; `address`: text, `A.B.C.D/P`, required with `fixed`; `gateway`: text, optional (`fixed` only: this card is the way out); `dns`: text, optional, addresses with spaces between, three at most (`fixed` only: the name servers, `dns-nameservers` in the card's stanza) | the card set in /etc/network/interfaces (phai-sys `ifaces`: its `inet` stanza written again, an `auto` line added when none names it, the file before kept as `interfaces.phai-old`) and brought to it now: the DHCP client on it stopped, its IPv4 addresses taken away, then the fixed address (and default route) put on, or the client started; the roles told (SIGHUP to `phai-dhcp serve` and `phai-dns serve`): `{"card", "way", "address", "note"}`. Refused as `failed` with `refused (English) \| Thai`, nothing changed: a card not on this machine, an address that cannot be a machine's, a gateway outside the card's network, a network another card has, an address another machine answers for (ARP, RFC 5227), DHCP on the card the DHCP role serves. One at a time. |
| `set-hostname` | `name`: text, required: one label of a-z, 0-9 and `-`, 1-63, not starting or ending with `-`, not all digits (phai-ipc `machine_name_ok`; anything else `bad-args`) | the machine renamed (`crates/phaid/src/hostname.rs`): /etc/hosts (the old name and its `old.domain` forms made the new one, or the new one put on `127.0.0.1`'s line), /etc/hostname, the kernel's name; Phai DNS told (SIGHUP); then, after the answer, /etc/issue drawn again (`/etc/local.d/phai.start`), แชร์ไฟล์ started again while it is on, and phaid started again, so mDNS probes and announces the new name, the admin pages' certificate and Phai SQL's are made for it and phai-link's hello says it (a joined Desktop keeps the new name): `{"name", "old", "changed": true, "dns", "files", "web", "sql"}`, each role `true` while it is on (`sql`: open to the office). The same name: `{"name", "old", "changed": false}`, nothing done. Refused as `failed` with `refused (English) \| Thai`, nothing changed: a Desktop of the office, a machine Phai DHCP named, or a host of Phai DNS has the name, or a machine answers for `NAME.local` (mDNS, 1.5 s); a file that cannot be written (what was written put back). One at a time. |
| `program-remove` | `program`: text, required: what the desktop's lists call it (`phai-calc`, `app firefox-esr`) | the program taken off (`crates/phaid/src/remove.rs`): one of Phai's own that is no part of the system (phai-sys `own::REMOVABLE`) has its files deleted and its name written in /etc/phai/removed, so an update that brings it again has it taken off again at phaid's next start; a package's goes by `apk del` with what only it needed; one put in /usr/local or /opt by its own installer with its entry and folder. Its processes left are ended: `{"program", "removed": true}`. Refused as `failed` with `refused (English) \| Thai`, nothing changed: a program of the system, one not on the machine, or a package whose removal would take a part of the system. What it left in a person's home is taken away by phai-display as that person. One at a time; a large one may take half a minute. |
| `disk-state` | none | the system disk's encryption (`crates/phaid/src/disk.rs`, docs/disk-encryption.md ข5): `{"state": "off" \| "on" \| "restart" \| "working"}`, while working also `permille`, `seconds_left`, `direction` (`encrypt`/`decrypt`) and `stage`; `failed` with the reason when the last try was called off; `tpm` (`sealed`/`next`) while on with a TPM (ข6); `backup_recovery`: whether the backups have a recovery key |
| `disk-recovery-key` | none | a new recovery key (`phai-luks recovery-key`): `{"key": "48 digits in 8 groups"}`, kept by phaid 30 minutes, one at a time (a new one replaces it) |
| `disk-recovery-kept` | none | the window has shown the key and been told it is kept (written down, the QR photographed): `{"kept": true}` |
| `disk-recovery-save` | `to`: text, a folder (else the first USB drive mounted) | the kept key written to `phai-recovery-HOST-YYYYMMDD.txt` (Thai and English), synced and read back: `{"file"}`; counts as kept |
| `disk-encrypt` | `password`: text, required | `phai-luks encrypt-start` with the password and the kept key: `{"restart": true}`; refused without a key that is kept and under 30 minutes old |
| `disk-decrypt` | `password`: text, required | `phai-luks decrypt-start --password-stdin` started: `{"started": true}` once it has begun (it carries on alone), or refused when the password is not the disk's |
| `disk-recovery-new` | `password`: text, required | the kept key put in place of the disk's recovery key (`phai-luks recovery-new`): `{"replaced": true}` |
| `disk-cancel` | none | an encryption started but not yet begun by the boot called off: `{"cancelled": true}` |
| `ssh-state` | none | SSH access (docs/ssh-access.md): `{"on", "here", "host", "keys": [{"kind", "kind_words", "name", "fingerprint", "works"}], "max", "drives", "pubs": [{"file", "fingerprint"}]}` |
| `ssh-on`, `ssh-off` | `login` required; for `ssh-on` `password`, or `confirmed: true` (the screen's session had it typed in the last 15 minutes) | the person checked (the group wheel; their own password to turn on), the service linked or unlinked and port 22 opened or closed: `{"on"}` |
| `ssh-key-make` | `login`, `passphrase`, `to` (a USB drive): required; `password` or `confirmed` | a new Ed25519 key, its private half sealed on the drive only: `{"fingerprint", "private", "public"}` |
| `ssh-key-add` | `login` required; `password` or `confirmed`; `file` (a .pub on a USB drive) or `text` | one key added to root's keys: `{"fingerprint", "name"}` |
| `ssh-key-remove` | `login`, `fingerprint`: required (no password: it only closes the door) | that key taken out: `{"fingerprint", "name"}` |
| `ssh-door` | `do`: `state` (or nothing), `open`, `allow`, `refuse`, `shut`; `login` for all but `state` and `shut`; `id` (the request) for `allow` and `refuse`; for `allow` `password` or `confirmed` | a helper let in at the screen (docs/ssh-access.md): `{"open", "left", "ask": {"id", "from", "code", "left"}, "guest": {"from", "left"}}`, `ask` and `guest` only when there are |

`update` data: `{"file", "version", "from", "files", "key", "before": <backup data of the backup
made first>, "ms"}`; with `check`: `{"file", "version", "from", "files", "key", "ms"}`. Its `failed`
messages start with what was refused: `signature`, `contents`, `version`, `not an update file`.

`backup`, `restore` and `update` run as long as they need (the asker waits without a time limit); `phaid`
answers other connections meanwhile, and a second of them gets `failed` with
`busy: ...`. Paths are absolute (`phai` makes them so).

`backup` data:

```json
{"file": "/var/backups/phai/phai-backup-phai-20261202-031500.tar.sealed", "files": 474, "dirs": 78,
 "links": 35, "bytes": 52012345, "size": 52500000,
 "skipped": [{"path": "/srv/x\ny", "why": "strange name"}], "changed": [], "sealed": true,
 "sealed_old": [], "seal_failed": [], "ms": 1300}
```

`sealed_old`: plain backups from before section 6 that this backup sealed beside it (each read back
before the plain one went); `seal_failed`: those that could not be, left as they were, with why.

`restore` data: `{"file", "before": <backup data of the backup made first>, "files", "dirs",
"links", "bytes", "ms"}`; with `check`: `{"file", "made", "host", "files", "dirs", "links",
"bytes", "sealed", "ms"}`.

`status` data:

```json
{
  "hostname": "phai",
  "os": {"name": "Phai Server 0.1.0", "id": "phai", "version": "0.1.0"},
  "uptime_seconds": 754,
  "memory": {"total_kib": 2030000, "available_kib": 1950000, "used_kib": 80000, "used_percent": 4},
  "load": [0.01, 0.03, 0.0],
  "phaid": {"version": "0.1.0", "pid": 1234, "rss_kib": 1100}
}
```

Each new command is added to this list (with its arguments and data) before it is written, and the
protocol version stays 1 while every change only adds a command.

## 5.1 The admin pages' site's socket

`/run/phai-admin.sock` is a second socket of phaid's, for the admin pages' PHS site alone (docs/admin.md 6): the
same frames, a request `{"id":N,"cmd":C,"session":S}` with no `args`, the same replies. Root and the group
phai-admin may open it (0660, the caller's uid checked). Its commands are `whoami`, `status` and `history`, each
answered only for a session the admin pages gave an admin who is still one; any other command, or any other
session, is an error (`unknown-command`, `bad-args`). phaid's own commands are never reached from it.

## 6. Tests

- `phai-json`: RFC 8259's own examples, every escape, numbers at their edges, and what the RFC
  forbids (trailing commas, leading zeros, control characters in strings, lone surrogates).
- `phai-ipc`: frames encoded and decoded as bytes, every error code from a crafted request, and a
  request split across reads; all on Windows, in memory.
- `backup` and `restore` on Alpine: `server/tools/backup-test.sh` (milestone ก4).
- On Alpine (milestone ก2's done-when, docs/blueprint.md section 4): `phai status` asks `phaid`
  through the socket; a command outside the list is refused; a user who is not root cannot open the
  socket; `phaid` stays under 10 MiB and the machine under 110 MiB; killing `phaid` makes OpenRC
  start it again.
