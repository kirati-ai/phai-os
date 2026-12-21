# ให้คนอื่นเข้ามาช่วยเครื่องนี้ · Remote help on Phai OS

รีโมทไผ่ · Phai Desk on Phai OS works as a remote-support program does: the machine shows its ID and a
password; whoever has both connects straight in, sees the screen and uses the mouse and keyboard. The password,
checked by รีโมทไผ่'s agent and its relay, is the consent: nothing asks the person at the screen each time.
phai-display (Phai Desktop's display server) gives that agent the screen and takes its input; what it guards is
that only the agent the person allowed can do so, that the person always sees it is happening, and can stop it.

Code: `crates/phai-display/src/share.rs` (the wire, the rules, their tests in `share/tests.rs`),
`main_share.rs` (the socket, the canvas, the desktop's input path; included into main.rs), `share_bar.phf`
(the bar, a Studio form; `share_bar_ui.rs` is Studio's), `examples/share_client.rs` (the smallest client).

## 1. The parts

| Part | Where | What it does |
|---|---|---|
| The switch ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ | `/etc/phai/remote-help.conf` (root's, `allow = LOGIN` a line) | Off for every person until that person turns it on. Only phai-display writes it, so no program of the person can turn it on by itself. Read again at each knock and every second while a session is on. |
| The socket | `/run/phai-display/share` (0600, the person's), linked as `$XDG_RUNTIME_DIR/phai-share` | Made when a person logs in, taken away when they leave; not on the CD. |
| The agent | `/usr/bin/phai-desk-agent` (`share::AGENTS`, root's file) | The only program let in. Phai Desk's Linux agent; it keeps the ID, the password and the relay. |
| The bar | `share_bar.phf`, top middle under the menu bar | Shown while a helper is connected: who (the helper's ID as the agent gives it), since when, seeing or controlling, `Win+Esc`, หยุด. It asks nothing. |
| The log | `/var/log/phai-share.log` (0600, root's; moved to `.old` past 1 MiB) | A line a session: when (UTC), how long, control or not, the helper's ID, how it ended, input dropped. Nothing of the screen or of what was typed. |

## 2. Who is let in

At each knock phai-display asks the kernel who is at the other end (SO_PEERCRED) and reads `/proc/PID/exe`:

1. A person is logged in (not the CD) and has the switch on; else `Off` (or `NotYours` with nobody logged in).
2. The program's uid is that person's; not another person's, not root's; else `NotYours`.
3. The program's file is exactly one of `AGENTS` (a file replaced while running reads `... (deleted)` and is
   refused); else `NotAgent`.
4. No other session is on; else `Busy`.

A refused program is told why (`Denied`) and the line is in phai-display's log. Admitted, it has 5 s to say hello.

## 3. The wire

Little-endian. Every message is `u32 length` (of what follows), `u8 kind`, its body.

From the program (each at most 81 bytes; anything else ends the session as `Bad`):

| Kind | Body | |
|---|---|---|
| 0x01 Hello | u16 version (1), u8 control (0/1), u8 frames a second (0: 10; at most 30), u8 n, n bytes the helper's ID (UTF-8) | First, once. |
| 0x02 Move | u32 x, u32 y | The pointer, in the screen's pixels; off the screen is dropped. |
| 0x03 Button | u8 button (1 left, 2 middle, 3 right), u8 down | |
| 0x04 Wheel | i8 notches (down positive, at most 10) | |
| 0x05 Key | u16 Linux key number, u8 down | 1-248; never the power, sleep, wake or suspend keys, never Ctrl+Alt+F1-F12. |
| 0x06 Ack | - | The last update is in; the next may come. |
| 0x07 Bye | - | |

From phai-display:

| Kind | Body | |
|---|---|---|
| 0x82 Granted | u8 control, u32 w, u32 h, u32 format (`XR24`: B, G, R, X bytes) | The answer to Hello. |
| 0x83 Denied | u8 why | Refused at the knock. |
| 0x84 Frame | u32 x, y, w, h; w × h × 4 bytes | A rectangle that changed. |
| 0x85 FrameEnd | - | The update is whole; an Ack is awaited. |
| 0x87 Size | u32 w, h | The screen changed size; the whole of it follows. |
| 0x88 Ended | u8 why | The session ended (หยุด 7, Win+Esc 8, logout 9, the switch turned off 11...). |

The reasons are `share::Why`. The first update is the whole screen; after it, only what changed (at most 16
rectangles, those that touch joined, past 16 one rectangle round them all), no oftener than the frames a
second asked, and never while the last update is not acked: a slow reader gets fewer, larger updates, and
phai-display never keeps more than one screen for it. The pointer drawn on the screen is in the pixels.

## 4. While it is connected

- **The bar is always seen.** phai-display draws it after everything else in every frame: over programs'
  windows, full-screen ones, menus, the Ctrl+Alt+Delete page and the lock screen. No program draws above
  phai-display's own layer, so none can cover it.
- **Stopping is the person's at once:** หยุด on the bar, or `Win+Esc` from the keyboard at the machine. The
  program is told `Ended`, every key and button it held is let go (no Ctrl left down), the line goes in the log.
- **The lock screen and the login page are seen and used as a person at the machine would** (a helper may
  need to type the password the person tells them). The injected keys go through the very path of the
  keyboard, so the password is checked as for anyone: nothing is unlocked without it. Injected input does not
  hold off the idle lock (the office's policy still locks an unattended machine).
- **Logout ends it**: the person's programs end, the session with them; the socket is taken away.
- **Limits**: one session; at most 30 frames a second (10 unless asked); 600 input events a second (more are
  dropped and counted in the log); messages of at most 81 bytes, 4 KiB read ahead; the helper's ID at most 48
  characters, with no control characters and no direction overrides (it is drawn and logged as plain words).

## 5. What phai-desk's side does

`docs/requests-phai-desk.md`: the Linux agent with its ID and password, the relay, the lockout after wrong
passwords, this socket. The switch's row in แผงควบคุม (ความเป็นส่วนตัว) is phai-display's next step
(desktop/HANDOFF.md).

## 6. What if...

| If | Then |
|---|---|
| Another program of the person connects | Refused `NotAgent` (its file is not the agent). |
| The person's program copies itself to `/usr/bin/phai-desk-agent` | It cannot: the folder is root's. |
| A program of the person writes the switch's file | It cannot: the file is root's. |
| Someone else's program, or root's, connects | Refused `NotYours`. |
| Two agents at once | The second is refused `Busy`. |
| The agent sends garbage, floods, or stops reading | Garbage ends it; a flood is read a screenful at a time and input past the rate dropped; a reader that stops gets no new update until it acks. |
| The screen changes size, or a monitor is plugged | `Size`, then the whole screen. |
| The agent dies with keys held | Its keys are let go at the end. |
| The switch is turned off while connected | The session ends within a second (`TurnedOff`). |
| The machine is locked | The helper sees the lock screen; unlocking needs the password, typed. |
