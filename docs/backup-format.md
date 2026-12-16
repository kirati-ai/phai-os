# phai-backup: Phai's backup file

Phai's own specification (docs/blueprint.md 2.2 and milestone ก4). Version 1, 2026-12-02; sealed
(section 6) 2026-12-16. The code is `crates/phai-backup`, on `crates/phai-tar` (POSIX ustar) and
`crates/phai-crypto` (SHA-256, FIPS 180-4; XChaCha20-Poly1305 and HKDF for section 6). `phaid` runs it; `phai backup` and `phai restore` ask `phaid` (docs/ipc.md).

## 1. What is backed up

The machine's own state, as paths under `/`: **`etc`, `root`, `home`, `srv`, `var/lib/phai`**
(whichever exist). Not the system's programs: those come back from the CD or an update. The
place the backup is written to is never inside its own backup.

Kept for each member: the bytes, the permission bits, the owner (numbers, with names for people
reading it), the modification time. Directories, files and symbolic links are kept; a symbolic
link is kept as a link, never followed. Hard links are kept as separate files.

Not kept, and listed in the result as `skipped` with the reason:

| reason | what |
|---|---|
| `strange name` | a name that is not UTF-8, or holds a control character (U+0000-U+001F, U+007F-U+009F) |
| `name too long` | a path ustar cannot hold (section 2) |
| `too big` | a file of 8 GiB or more |
| `not a file` | a socket, FIFO or device |

## 2. The file

A plain POSIX ustar archive (POSIX.1-2017, `pax`, "ustar Interchange Format"), so any tar can
open it by hand in a rescue. Its name is `phai-backup-HOST-YYYYMMDD-HHMMSS.tar` (UTC), with
`-pre-restore` before `.tar` for the backup a restore makes first; mode `0600`, owner root.

Members, in this order:

1. **`phai-backup/info`**, a file of `key = value` lines:
   ```
   format = 1
   made = 2026-12-02T03:15:00Z
   host = phai
   phai = 0.1.0
   sources = etc root home srv var/lib/phai
   ```
2. **The data**: each source's directory and everything under it, parents before children,
   names in byte order within a directory. Paths are relative to `/` (no leading `/`);
   a directory's ends in `/`.
3. **`phai-backup/manifest`**, the last member: for each file, in archive order,
   `SHA256 SIZE PATH` (64 lowercase hex digits, decimal bytes, the path), then one line
   `end FILES BYTES`.

Then ustar's two zero blocks. Limits are ustar's: a path at most 100 bytes, or at most 255 split
at a `/` into 155 and 100; a link's target at most 100 bytes; a file under 8 GiB.

## 3. Checking a backup (before anything is restored)

A restore reads the whole file once and writes nothing until all of this holds; otherwise the
backup is refused with the first reason:

- every header's checksum is right and the archive ends with its two zero blocks;
- the first member is `phai-backup/info` with `format = 1`; the last is the manifest;
- every data path is a **safe name**: UTF-8, relative, no empty, `.` or `..` part, no control
  character, and inside one of `info`'s sources (`etc/passwd` yes, `../etc`, `/etc`, `usr/bin`
  no); no path twice; nothing under a member that is a symbolic link (so nothing is written
  through a link the backup itself made);
- members are files, directories or symbolic links only;
- the manifest lists exactly the files, in order, and each one's size and SHA-256 match its bytes.

## 4. Restoring

1. Check the backup (section 3).
2. **Back up first**: the same sources, now, to `phai-backup-...-pre-restore.tar`. If that fails
   (the destination is full, say), nothing is restored.
3. Write each member: a file goes to a temporary name in its directory, its SHA-256 is counted
   again while writing and must match the manifest, it is synced, given its owner, mode and time,
   then renamed over the old one (so a file is either the old one or the whole new one, never
   half); a link is made at a temporary name and renamed the same way; directories are made as
   needed and get their mode, owner and time at the end.
4. Files that exist now but are not in the backup are left as they are.

## 5. A full destination

Before writing, the space the backup needs is counted and compared with the destination's free
space (`statvfs`); if it does not fit, nothing is written and the message says how much is needed
and how much is free. If the disk still fills while writing (something else wrote to it), the
unfinished file is removed and the message says the destination is full. A backup is written as
`.NAME.part` and renamed to its name only when it is complete and synced, so a file named
`phai-backup-*.tar` is always whole.

## 6. Sealed: the backup encrypted (security.md hole 3)

A backup holds `/etc/shadow`, the office's `ca.key` and everyone's files, so a copy that leaves the
machine (a USB drive, a share) must say nothing to whoever finds it. Every backup `phaid` makes is
**sealed**: the ustar archive of sections 2-5, unchanged, encrypted as one stream. Its name ends in
`.tar.sealed` in place of `.tar`. A plain `.tar` (version 1, before this) is still read.

### 6.1 Keys

- **The data key**: 32 random bytes from the kernel, new for each backup, never stored in the clear.
- It is **wrapped** (encrypted) for each key that may open the backup, in 4 slots of fixed size
  (so a wrap is written again in place, 6.4):
  - **the machine key**: 32 random bytes made the first time a backup is sealed, kept in
    `/var/lib/phai-backup/keys` (root, 0600, its folder 0700). That folder is outside every source,
    so a restore never replaces it. It opens the machine's own backups with nothing typed, and a
    disk taken from a dead machine still opens them (the key file is on that disk).
  - **the recovery key**: the same 48 digits as the disk's (docs/disk-encryption.md ข5), one key
    for the machine to keep. The wrapping key is HKDF-SHA-256 (RFC 5869) of the digits:
    salt `phai-backup recovery key 1`, info `wrap`, 32 bytes. The machine keeps this derived key
    (never the digits) in the same file, so new backups are wrapped for it; a new machine that has
    only the paper opens them by typing the digits.
- A key's **id** is the first 8 bytes of SHA-256(`phai-backup key id` || key). The key file has
  one line per key, `machine ID HEX` or `recovery ID HEX`; the newest recovery line is the one new
  backups use, and older ones still open older backups until they are re-wrapped (6.4).
- The key file is changed only under its lock (`.keys.lock` beside it): the machine key is made
  once even when phaid's backup and the database role's copy ask for it at the same moment, and
  setting the recovery key never loses a machine key made meanwhile.
- **Other backups use the same seal and keys**: the database role's copies
  (`/var/backups/phai-sql/FOLDER/NAME.phdb.sealed`, docs/sql.md), each database file sealed whole.
  Setting the recovery key re-wraps them with the machine's backups; `phai-roles sql --open-copy
  FILE OUT [--recovery]` opens one by hand.

### 6.2 The file

| bytes | what |
|---|---|
| 0-15 | `PHAI-BACKUP-SEAL` |
| 16 | version, 1 |
| 17 | log2 of the chunk size, 16 (64 KiB) |
| 18 | how many wrap slots, 4 |
| 19 | 0 |
| 20-35 | the stream's nonce prefix, 16 random bytes |
| 36 + 96 i | slot i (0-3): kind (0 empty, 1 machine, 2 recovery), 7 zero bytes, the key's id (8), a random nonce (24), the data key sealed by XChaCha20-Poly1305 (32 + 16), 8 zero bytes; an empty slot is 96 zero bytes |

The first 36 bytes are the **fixed header**. A wrap is sealed with its key, its nonce, and as
associated data the fixed header followed by its kind and id. Then the **chunks**, in order from 0:
4 bytes big-endian, the chunk's plain length with the top bit set on the last chunk, then the
chunk sealed by XChaCha20-Poly1305 with the data key, the nonce prefix followed by the chunk's
number as 8 bytes big-endian, and as associated data the fixed header followed by those 4 bytes.
Every chunk but the last holds exactly 64 KiB; the last holds 0 to 64 KiB.

### 6.3 Opening

Refused with the first reason, before anything is believed:

- the magic, version, chunk size, slot count or a zero byte is not as above, an empty slot is not
  all zero, or no slot is filled;
- no wrap has the id of a key given, or the wrap with it does not open (a changed header);
- a chunk does not open (changed, moved, or from another backup), a length is out of range, a chunk
  before the last is short, the file ends before the last chunk (cut short), or anything follows it.

A key checks only its own slot: a slot changed for another key stops only that key (no slot can
be made without its key, and the chunks open only with the data key the real slots hold).

Then the archive inside is checked by section 3 as before, so a sealed backup is restored only when
both the seal and the manifest hold. Without the key nobody can make a backup this machine accepts:
the wraps are sealed, not signed by anything public.

### 6.4 When...

| when | then |
|---|---|
| no recovery key yet | sealed with the machine key alone; the backup pages say so and offer to make one |
| a recovery key is set (the backup page, or the disk page's ข5 steps) | its derived key goes in the key file; the backups in `/var/backups/phai` are re-wrapped for it in place (the data key opened by the machine key, the recovery wrap written again, synced) |
| a new recovery key replaces the old | the same re-wrap, and the old recovery line is removed: a lost paper no longer opens the backups on the machine (copies elsewhere still open with it, and the page says so) |
| plain `.tar` backups from before | sealed the next time a backup is made, each checked and read back before the plain one is removed |
| the machine is new and only the paper is left | `phai restore FILE --recovery` asks for the digits; the backup made before restoring is sealed with the new machine's keys |
| the disk is taken from a dead machine | its `/var/lib/phai-backup/keys` opens its backups (`phai-backup check FILE --keys PATH`) |
| the key file is lost and no recovery key was set | those backups are lost; that is why the pages ask for a recovery key |

