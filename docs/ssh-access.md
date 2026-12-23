# การเข้าดูแลเครื่องทาง SSH · SSH access

A helper (ช่าง, the office's IT person) comes into a Phai machine by SSH as root. There are two ways, on one page of
แผงควบคุม › ระบบ on Phai Desktop and Phai Server (`control_panel.phf`):

- **ให้ช่างเข้าดูแล · Let a helper in**, the simple way and the page's first part: no key and no USB drive. The helper
  asks, the owner compares one number and presses อนุญาต, and an hour later it closes by itself.
- **ใช้กุญแจ SSH · Use SSH keys**, a button away: for a helper who comes often, or a machine with nobody at its screen.

## Let a helper in

1. The owner turns the switch on. The page shows what the helper types, `ssh root@ADDRESS`, and the machine's
   fingerprint. With nobody asking for 5 minutes it closes.
2. The helper types it, in any SSH client. phai-ssh shows them a 6-digit code (keyboard-interactive, RFC 4256, with no
   question to answer), and a card with the same code and the helper's address comes up on the machine's screen.
3. The owner compares the two and presses อนุญาต; their password is asked if it was not typed in the last 15 minutes.
   The helper has 2 minutes to be answered in.
4. While the helper is in, a bar at the top of the screen says so, over every window and the lock screen, with หยุด. The
   hour starts at the first อนุญาต. A second window or a file copy from the same computer is asked about again, inside
   the same hour; no other computer is taken. When the line drops the helper has 5 minutes to ask again.

The rules are `phai_ssh::door` (pure, with its tests; kept in phai-ssh's memory only, so a restart shuts the door). The
screen asks phaid (`ssh-door`), which asks phai-ssh on `/run/phai-ssh.sock` (root's alone). When SSH access by key is off,
phai-ssh is started for the door alone (`/etc/phai/ssh-door-only`): it then takes no key and no password, and stops itself,
port 22 closed first, when the door shuts; a machine that lost its power does the same 30 seconds after it starts.

What keeps it safe: it is off until an owner turns it on; one request at a time, and an answer names its request; an address
refused is not asked about again, and three refusals shut the door; a press on the card counts only after it has been seen
for a second, and only from the machine's own mouse, never a remote helper's; opening asks no password because it lets
nobody in. Each step is a line in `/var/log/phai-ssh-access.log`.

What it does not do: the code is told through the connection, so it tells two people asking apart, not a computer that sits
between the helper and the machine. The fingerprint `ssh` shows the first time is what tells that, so the page shows it. A
helper let in is root and could leave a way back in: let in only someone you would hand the machine to.

## SSH keys

Its work is `phai_ssh::access` (`crates/phai-ssh/src/access.rs`), its screen `crates/phai-display/src/ssh_page.rs`.

- **The switch** (off by default). On: `/etc/phai/services/phai-ssh` written, `/etc/ssh/sshd_config` written
  key-only when the machine has none (`PermitRootLogin prohibit-password`, `PasswordAuthentication no`) or its own
  says nothing of passwords (an installed Server's; a person's own `yes` is left, and the pages say so), the host
  key made when there is none, the service linked into the default runlevel and `phai-init reload`; where
  phai-fw runs (the Server), `phai-fw refresh phai-ssh` opens port 22. Off: unlinked, the port closed; the keys stay.
- **The machine's fingerprint** (`SHA256:...` of `/etc/ssh/ssh_host_ed25519_key.pub`), for the helper to check
  on their first connection.
- **Root's keys** (`/root/.ssh/authorized_keys`), each with its kind, name and fingerprint; at most 16.
- **สร้างกุญแจใหม่ · Make a key**: a USB drive chosen and the key's passphrase typed twice (8 characters at
  least, not the person's password). An Ed25519 key from the kernel's random; its public half goes into root's
  keys; the private half is written only to the drive as `phai-MACHINE-YYYYMMDD` (and `.pub`), in OpenSSH's
  format sealed by bcrypt-pbkdf (32 rounds) and AES-256-CTR, read back and opened before it counts. The private
  key is never written to the machine's disk and never shown. The person gives the drive and the passphrase
  to the helper separately.
- **เพิ่มจากไฟล์ · Add from file**: the `.pub` files on the USB drives (the top folder and one below, 50 at
  most, 16 KiB each) listed with their fingerprints; one chosen is checked as root's rules want (`ssh-ed25519`,
  `ecdsa-sha2-nistp256/384`, `ssh-rsa` of 3072 bits or more; one key, no private key, no options) and added.
- **เอาออก · Remove**: the key chosen.

Only one of the machine's administrators (the group `wheel`; on the web pages, an admin signed in with their
password and phone's code) changes it. Turning it off and removing a key only close the door and ask nothing
more. Turning it on, adding a key and making one let someone in: they ask the person's own password once, and
it counts 15 minutes for that session, forgotten when the screen locks, the person signs out or the time is up
(docs/security.md 4 ข้อ 10); wrong passwords wait longer each time. Each change is one line in
`/var/log/phai-ssh-access.log` (time, who, what, the fingerprint; never a key or a password).

## Where the work runs

On both editions the page asks phaid (`ssh-state`, `ssh-on`, `ssh-off`, `ssh-key-make`, `ssh-key-add`,
`ssh-key-remove`; docs/ipc.md): phaid runs on every machine, and on a Desktop it opens no network port. The
screen says `confirmed` when its session had the password typed in the last 15 minutes (`confirm.rs`); phaid
hears that only on its root-only socket. The Server's web pages have the same page at `/phai/ssh` (phai-admin's
`ssh.phf`), a key added by pasting its line. Its order is the work's: the person's password (ยืนยันรหัสผ่าน, then 15
minutes), the key, the switch; a key pasted stays in its box until it is added (never a private key, never a password),
and Enter in a box confirms the password or adds the key, never the switch. The USB drives are `phai_sys::medium::usb_drives()`: removable
`/dev/sd*` mounts, writable, not the system's own disk and not the stick Phai started from.
