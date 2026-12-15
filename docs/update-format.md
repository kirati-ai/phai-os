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
| `file` | `<mode> <size> <sha256> <path>` | one line per file: octal mode, bytes, hex SHA-256, the path below `/`; repeated |

Versions compare as numbers, part by part (`0.1.10` is above `0.1.9`).

## 3. Keys

- A machine trusts the public keys in `/etc/phai/update-keys/*.pub` (one hex key a file), put there
  by the CD. A signature by any other key is refused.
- **The release key** (made 2026-12-15, the owner: "ทำกุญแจออกรุ่น"): its public half is
  `server/keys/phai-release.pub`; a CD for people trusts it alone. Its secret is one file, `update-release.key`,
  kept on a USB stick and on one printed page (`phai-update paper KEY OUT.html`: a QR code and the 64 digits),
  so there is nothing to remember (the owner: "กุญแจลับเยอะๆ จะลืมเอง"); it is never on the build computer, in a
  repository, an ISO or a chat. Updates for people are signed with it from the stick.
- **The developer's key** (`server/keys/phai-dev.pub`, its secret in `%USERPROFILE%\.phai\update-dev.key`) is
  trusted only by a TEST CD (`PHAI_TEST_KEY=1`): iso-build.sh puts the keys into the overlay at each build.
- `phai-update keygen` takes the kernel's random and never writes over a key that is there.

## 4. Applying (`phai update FILE`, run by `phaid`)

1. Read the whole file, check the signature over its bytes against the trusted keys, then unpack
   it (at most 512 MiB) and check every file's size and SHA-256, the product and the versions. Nothing is written before all of this passes.
2. **Back up first**: `phai-backup` makes a backup labelled `-pre-update` (docs/backup-format.md)
   in `/var/backups/phai`. If the backup fails, the update stops.
3. Stage: write every file to `/var/lib/phai/update/staged/<path>` and flush it to the disk.
4. Write the journal `/var/lib/phai/update/state` = `applying <version>` and flush it.
5. Put each staged file in place with `rename` (atomic: a file is the old one or the new one, never
   half), flushing each directory.
6. Write the journal `done <version>`, remove the staged files.

A power cut before step 4 leaves the old system untouched (staged files are thrown away at the
next update). A power cut after step 4 leaves some files new and some old: every one of them is a
whole file, so the machine boots, and `phaid` finishes step 5 and 6 when it starts (it reads the
journal first). The boot itself (kernel, OpenRC, the boot loader) is not touched by a version-1
update.

## 5. Making an update (on the build computer)

`phai-update make --key KEY --product server --version 0.1.1 [--from 0.1.0] --out FILE ROOT`
signs every file found under `ROOT` (laid out as on the machine). `phai-update check FILE --keys
DIR` checks one. `phai-update keygen KEY` makes a key pair from 32 random bytes and prints the
public key.

## 6. Tests

- `phai-update`: a made file checks; one bit changed anywhere is refused; a file signed by another
  key is refused; extra, missing or changed members are refused; versions compare; a stop between
  step 5's renames is finished by resuming.
- On Alpine: `server/tools/update-test.sh` (milestone ก6's done-when, docs/blueprint.md section 4).
