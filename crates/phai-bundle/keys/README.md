# The families' public keys

The public halves of the keys Debian signs its lists with, as Debian gives them out (https://ftp-master.debian.org/keys.html, brought 2026-12-30). They are Debian's; nothing here is secret.
`phai-universal` believes a list only when one of these signed it.

| file | whose | fingerprint |
|---|---|---|
| archive-key-13.asc | Debian Archive Automatic Signing Key (13/trixie) | 04B5 4C3C DCA7 9751 B16B C6B5 2256 29DF 75B1 88BD |
| archive-key-13-security.asc | Debian Security Archive Automatic Signing Key (13/trixie) | 5E04 A1E3 223A 19A2 0706 E20F 9904 613D 4CCE 68C6 |
| release-13.asc | Debian Stable Release Key (13/trixie) | 4158 7F7D B8C7 74BC CF13 1416 762F 67A0 B2C3 9DE4 |

A list is signed by the archive key and, for a release, the release key too; each line of the table was compared with `gpg --show-keys`, and Debian's own list (13.8) was read as well signed by `gpgv` and by `src/pgp.rs`.

## Ubuntu

| file | whose | fingerprint |
|---|---|---|
| ubuntu.asc | Ubuntu Archive Automatic Signing Key (2018) | F6EC B376 2474 EDA9 D21B 7022 8719 20D1 991B C93C |

Brought 2026-12-30 from https://archive.ubuntu.com/ubuntu/project/ubuntu-archive-keyring.gpg (that key alone, armoured by `gpg --export`); its fingerprint was compared with Ubuntu's bug 1798073 at https://bugs.launchpad.net/bugs/1798073
(another machine). The lists of `resolute`, `-updates` and `-security` were read as well signed by `gpg --verify`.

## openSUSE

| file | whose | fingerprint |
|---|---|---|
| opensuse.asc | openSUSE Project Signing Key (to 2030-05-27) | AD48 5664 E901 B867 051A B15F 35A2 F86E 29B7 00A4 |

Brought 2026-12-30 from the site itself (`repodata/repomd.xml.key`, https://download.opensuse.org); the whole fingerprint was compared with what openSUSE's own people write of it at
https://forums.opensuse.org/t/expired-project-signature-keys-in-documentation/195108 (another machine than the one that gives the packages). `repomd.xml` was read as well signed by `gpg` and by `src/pgp.rs`.
