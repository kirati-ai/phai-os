# Phai's update file

Phai's own specification (docs/blueprint.md 2.2, milestone ก6). An update is one file that a Phai
machine takes from a USB stick, from the internet or (later) from the office's Phai Server, checks
by its signature, and applies so that a power cut at any moment leaves a machine that boots. The
code is `crates/phai-update`; signatures are `phai-crypto`'s Ed25519 (RFC 8032), hashes its
SHA-256 (FIPS 180-4), the archive `phai-tar` (POSIX ustar) inside `phai-gzip`'s gzip (RFC 1952).
Version 1, 2026-12-02.

## 1. The file

`phai-update-<product>-<version>.phu`, for example `phai-update-server-0.1.1.phu`:

```
+-----------------------------------+----------+------------+-----------------+
| gzip member (RFC 1952) of a ustar | PHAISIG1 | key        | signature       |
| archive                           | 8 bytes  | 32 bytes   | 64 bytes        |
+-----------------------------------+----------+------------+-----------------+
```

- The signature is Ed25519 (RFC 8032) by `key` over **every byte before `PHAISIG1`**, so a change
  of one bit anywhere in the file is refused, and it is checked before anything is unpacked.
- The gzip header is exactly `1f 8b 08 00 00 00 00 00 00 03` (deflate, no flags, time 0, Unix).
- The archive's members are, in this order: `phai-update/manifest` (section 2, UTF-8 text), then
  `files/<path>` for each file the manifest lists, at its path below `/` (for example
  `files/usr/local/bin/phaid`).

Nothing else may be in the archive; a member not listed, a listed file missing, or any file whose
size or SHA-256 differs from the manifest is refused. Names are checked as `phai-backup` checks
them (no `..`, no absolute paths, nothing strange).

## 2. The manifest

One `key = value` a line; `#` starts a comment.

| key | | |
|---|---|---|
| `format` | `1` | this document's version |
| `product` | `server` (or `desktop`) | a Server takes only `server` updates |
| `version` | `0.1.1` | the version after the update; it must be above the machine's (`VERSION_ID` of `/etc/phai-release`) |
| `from` | `0.1.0` | optional: the lowest version this update can start from |
| `made` | `2026-12-02T09:00:00Z` | when it was made (UTC) |
| `news` | `th ธีมสว่างขึ้น \| ทุกสีมีพื้นขาว` | what is new, a line each, repeated: the language, the title, then ` \| ` and a detail when there is one; at most 60 lines of 300 letters |
| `file` | `<mode> <size> <sha256> <path>` | one line per file: octal mode, bytes, hex SHA-256, the path below `/`; repeated |

Versions compare as numbers, part by part (`0.1.10` is above `0.1.9`).

**Service files an older phai-init would refuse are not carried.** A phai-init does not start a service whose file has
a bare key it does not know. So, for every `etc/phai/services/NAME`, a bare key outside the first nine (docs/services.md 3,
`run` to `after`) is refused when `usr/local/bin/phai-init` is not in the same update; for `phai-fw` always, since a power cut
in section 4's step 5 may leave the new file with the old phai-init. Checked when an update is made and when it is read.

**`etc/phai/firewall.conf` is not carried:** its ports are the machine's own people's. An update never takes a file away
either, so the file stays as it was (with none at all, `phai-fw` keeps every port closed). Checked at the same two places.

## 3. Keys

- A machine trusts the public keys in `/etc/phai/update-keys/*.pub` (one hex key a file), put there
  by the CD. A signature by any other key is refused.
- **The release key**: its public half is
  `server/keys/phai-release.pub`; a CD for people trusts it alone. Its secret is one file, `update-release.key`,
  kept on a USB stick and on one printed page (`phai-update paper KEY OUT.html`: a QR code and the 64 digits),
  so there is nothing to remember; it is never on the build computer, in a
  repository, an ISO or a chat. Updates for people are signed with it from the stick.
- **The developer's key** (`server/keys/phai-dev.pub`, its secret in `%USERPROFILE%\.phai\update-dev.key`) is
  trusted only by a TEST CD (`PHAI_TEST_KEY=1`): iso-build.sh puts the keys into the overlay at each build.
- `phai-update keygen` takes the kernel's random and never writes over a key that is there.

## 4. Applying (`phai_update::install`: `phaid` for `phai update FILE`, `phai-update serve` for the windows)

1. Read the whole file, check the signature over its bytes against the trusted keys, then unpack
   it (at most 512 MiB) and check every file's size and SHA-256, the product and the versions. Nothing is written before all of this passes.
2. **Back up first**: `phai-backup` makes a backup labelled `-pre-update` (docs/backup-format.md)
   in `/var/backups/phai`. If the backup fails, the update stops.
3. Stage: write every file to `/var/lib/phai/update/staged/<path>` and flush it to the disk.
4. Write the journal `/var/lib/phai/update/state` = `applying <version>` and flush it.
5. Put each staged file in place with `rename` (atomic: a file is the old one or the new one, never
   half), flushing each directory.
6. Write the journal `done <version>`, remove the staged files.
7. When `phai-fw` is another than before, run `phai-fw renew`: the file's rules go in again by the new one, if the firewall
   is on and `firewall.conf` is whole; else the rules from before stay, and the log says why. `phai-update serve` asks
   this at its start too, for an update that an older updater or a power cut left at step 6.

A power cut before step 4 leaves the old system untouched (staged files are thrown away at the
next update). A power cut after step 4 leaves some files new and some old: every one of them is a
whole file, so the machine boots, and `phai-update serve` (and `phaid`, one waiting for the other
by the lock) finishes step 5 and 6 when it starts. The boot itself (kernel, OpenRC, the boot loader) is not touched by a version-1
update.

## 5. Making an update (on the build computer)

`phai-update make --key KEY --product server --version 0.1.1 [--from 0.1.0] [--news FILE] --out FILE ROOT`
signs every file found under `ROOT` (laid out as on the machine). `phai-update check FILE --keys
DIR` checks one. `phai-update keygen KEY` makes a key pair from 32 random bytes and prints the
public key. `--news FILE` is a text with a line for each `news` (`#` and blank lines passed over); the website's list
takes no update that does not say what is new.

## 6. Tests

- `phai-update`: a made file checks; one bit changed anywhere is refused; a file signed by another
  key is refused; extra, missing or changed members are refused; versions compare; a stop between
  step 5's renames is finished by resuming; a service file an older phai-init would refuse is not carried. The list: the same, and names that leave its folder are refused. A
  download cut in the middle goes on from there, with and without ranges; a file changed on the server is refused.
  The updater: an asker who is no administrator, and sizes no update has, are refused before anything is read.
- On Alpine: `server/tools/update-test.sh` (milestone ก6's done-when, docs/blueprint.md section 4).

## 7. From the website

`https://phai-os.monrak.net/updates/stable/` holds the `.phu` files and `releases.phl`, the list of them. An office may
keep its own copy: `url = http://SERVER/updates/` in `/etc/phai/update.conf` (root's). What comes is believed for its
signature, never for where it came from, so plain HTTP is allowed there.

- `releases.phl` is JSON with section 1's 104-byte trailer over all of it (the same keys):
  `{"format":1,"made":"...","releases":[{"product","version","from","made","file","size","sha256","news":[{"lang","text"}]}]}`;
  at most 1 MiB and 500 releases; `file` is a plain name beside the list, ending in `.phu`.
  `phai-update list --key KEY --out releases.phl FILE...` makes it from the updates, reading each.
- **The machine looks by itself and says so; a person decides.** The desktop of both editions runs `phai-update look --brief`
  as the person, when an owner of the machine is signed in: about 90 s after signing in (up to a minute more, so an
  office's machines do not all ask at once), then every 6 hours, an hour after a look that failed. A new version shows a
  card (`update_card.phf`): ดูและติดตั้ง opens the software centre's update page, ไว้ทีหลัง says no more of that version
  for 7 days (`phai-update later VERSION`, the person's `~/.cache/phai-update/later`). Only the list is fetched:
  nothing is downloaded or installed until a person presses. `update_look = no` in `/etc/phai/desktop.conf`, the switch
  หารุ่นใหม่ให้เอง in ตั้งค่าไผ่, turns it off. The software centre's update page looks when it is opened.
- A machine sends nothing of itself: the list is the same for all, and the machine picks the newest for its product that its version can take, and shows what is new in every version since.
- The file comes in parts of 2 MiB (`Range`) to the person's `~/.cache/phai-update`, going on from what is there, then
  its size and SHA-256 are checked against the list. Then section 8, which checks all of it again.
- No list, a page instead of one (a site that is closed), no network, a wrong signature: each said in words, nothing changed.
- `phai-update look` and `phai-update fetch DIR` do the same from a terminal.

## 8. The updater (`phai-update serve`)

A service of root's on both editions, listening on `/run/phai-update.sock` alone. It takes an update only from the
machine's administrators (root, or the group wheel, as the kernel says who asks), as the file's size (8 bytes,
little-endian) and its bytes: never a path. It answers a line for each step (`checking`, `backup`, `applying`), then `done
VERSION` or `error WORDS`. Section 4 is what it does; a lock lets one install run at a time. No password is asked:
only a newer update for this product, signed with a trusted key, can go in. After it, the services start again; the
screen and the windows use the new files from the machine's next start.
