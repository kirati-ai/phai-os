# phai-backup: Phai's backup file

Phai's own specification (docs/blueprint.md 2.2 and milestone ก4). Version 1, 2026-12-02.
The code is `crates/phai-backup`, on `crates/phai-tar` (POSIX ustar) and `crates/phai-crypto`
(SHA-256, FIPS 180-4). `phaid` runs it; `phai backup` and `phai restore` ask `phaid` (docs/ipc.md).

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
