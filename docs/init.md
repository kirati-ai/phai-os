# phai-init: the design (blueprint 2.8, ร3)

ร3 replaces OpenRC (the init and its service manager) and mkinitfs (the initramfs maker) with
Phai's own. Its done-when line: boots to the login page faster than OpenRC on the same machine,
any service killed comes back, 20 power cuts and every boot comes up.

The design was written before any code, because OpenRC is more than an init on Phai Server:

- จัดการเซิร์ฟเวอร์ (phai-display/src/server.rs) asks `rc-service NAME status` for each service;
- `phaid` restarts itself with `rc-service phaid restart`;
- เพิ่มบริการ turns on standard services from Alpine's packages
  (chronyd, nftables and the rest), and each of those packages brings an OpenRC script (`/etc/init.d/NAME`,
  `#!/sbin/openrc-run`), not a Phai service file.

So phai-init cannot simply take OpenRC away. The plan keeps every one of those working.

## 1. Two parts, each its own step

1. **`phai-init`, PID 1 and the supervisor** (`crates/phai-init`): mounts /proc, /sys, /dev,
   /dev/pts, /dev/shm, /run; does what OpenRC's sysinit and boot runlevels do now (devfs, mdev
   coldplug and hotplug, hwdrivers' modaliases, modules, sysctl, hostname, hwclock, bootmisc,
   seedrng, fsck and remounting / read-write, localmount) as Rust, in that order, timed and
   logged; then starts the services; reaps every zombie; on SIGTERM/SIGUSR1/SIGUSR2 (what
   BusyBox's reboot/halt/poweroff send PID 1) and Ctrl+Alt+Del stops the services in reverse,
   syncs, unmounts, and calls reboot(2).
2. **Phai's initramfs** (`phai-initramfs`): a cpio "newc" archive (the kernel's
   Documentation/driver-api/early-userspace/buffer-format.rst) gzipped by phai-gzip, holding one
   static Rust `/init` that loads the root's modules (modules.dep, finit_module(2)), finds the
   root by label (the ext4 super block's s_volume_name, phai-fs's own layout), mounts it, and
   switches to it. Made by `phai-install` and again by `phai-update` whenever the kernel changes
   (Alpine's own kernel trigger would otherwise write mkinitfs's file over it).

## 2. Services: Phai's own, and Alpine's through openrc-run

- Phai's services (phaid, phai-display, phai-ntp, phai-fw, phai-ssh, ...) get a service file of
  their own in `/etc/phai/services/NAME`: the command, what it needs first, `once` for a task.
  phai-init starts them itself and supervises them (started again with a growing delay when they
  end), so supervise-daemon is not needed for them.
- **A service from Alpine's packages keeps its OpenRC script**, and phai-init runs it the way
  OpenRC does: `/sbin/openrc-run /etc/init.d/NAME start` (and `stop`, `status`). openrc-run works
  without OpenRC as PID 1; it needs only OpenRC's state directory (/run/openrc), which phai-init
  makes at boot. So Samba and the rest work unchanged, and Alpine's packages need no Phai files.
- **`rc-service` and `rc-update` keep working**: for a Phai service they are answered by
  phai-init (a small `rc-service` of Phai's in front of OpenRC's: status, start, stop, restart);
  for an Alpine service they go to openrc-run as before. จัดการเซิร์ฟเวอร์ and phaid change
  nothing; later they ask phai-init directly (`phai-init status --json`).
- The runlevels stay where Alpine keeps them (/etc/runlevels/default ...): phai-init reads them,
  so `rc-update add chronyd` still means "start at boot".
- **Every role has that `rc-service`** (`/usr/local/sbin/rc-service`, `rc-update`, `rc-status`, links to phai-rc,
  first in PATH; roles/common.list, and the Server's CD makes them as the Desktop's does). Until 2026-12-13 the
  Server had only OpenRC's own, which started a second phaid under supervise-daemon beside phai-init's: the old
  one kept port 80. The OpenRC scripts of services phai-init runs (`/etc/init.d/phaid`, `phai-display`,
  `phai-cron`, `phai-fw`, `phai-ntp`, `phai-ssh`) now refuse to start while phai-init is PID 1
  (`/run/phai-init/ctl` there), so OpenRC's `/sbin/rc-service` cannot do it either.
- **A restart asked for is not a fall**: the old process ending is not counted, adds no wait, and can never leave
  the service "broken", however often it is asked (it used to wait 2 s, then 4 s, and ten in a minute would have
  left phaid stopped). A service asked to stop or restart that has not ended 10 s after SIGTERM
  (`STOP_GRACE`) gets SIGKILL to its whole process group, so a second copy never runs beside it.

So OpenRC's *init* (`/sbin/openrc` as the runlevel runner) leaves the boot, and openrc-run stays
as the way Alpine's own scripts are run, the same way Alpine's C programs stay until Phai has its
own. It leaves completely only when no service in use has just an OpenRC script.

## 3. How it comes in, and the way back

- One release with both: the kernel command line `init=/usr/local/bin/phai-init` on a second boot
  entry first (UEFI: a second Boot#### from ร5's code; BIOS: a second syslinux LABEL), the
  default still OpenRC. The tests run on that entry.
- Then the default, with OpenRC's entry kept as the way back for one release (2.8's rule 2).
- The initramfs the same way: Phai's beside mkinitfs's first, then the default.

## 4. Tests (all on the VM, then on two real mini PCs)

1. Boot time to phai-display's login page, OpenRC against phai-init, same VM, ten boots each.
2. `kill -9` each service in turn: each back within its restart delay; a service that ends ten
   times in a minute is left stopped and shown as broken (not restarted forever).
3. Power cut 20 times at random points of the boot (VBoxManage controlvm poweroff), each boot
   checked by SSH: up, `phai status` clean, e2fsck of / clean.
4. เพิ่มบริการ's services on and off from จัดการเซิร์ฟเวอร์ under phai-init.
5. reboot/poweroff from จัดการเซิร์ฟเวอร์, the admin page and `poweroff`.

## 5. Order of the work

1. phai-init's PID 1 core (mounts, zombies, signals, reboot(2)) with its sysinit/boot steps,
   Phai's services supervised, Alpine's through openrc-run; the second boot entry. Tests 1-3.
2. The `rc-service`/`rc-update` front, and phaid/จัดการเซิร์ฟเวอร์ asking phai-init. Tests 4-5,
   together with the Server's pages, which change with it.
3. Phai's initramfs. Test 3 again with it.
4. The default switched, OpenRC's entry kept one release.

## 6. What step 1 found (2026-12-04)

- The first boot with `init=/usr/local/bin/phai-init` came up whole: every Phai service running,
  inittab's gettys, and chronyd and nftables (left without a Phai file on purpose) started by
  their own OpenRC scripts through openrc-run, without OpenRC as PID 1. All started 36.1 s
  after the kernel began.
- Its services were first started only after the whole boot; `local` (/etc/local.d/phai.start,
  which needs phaid) then waited 11.5 s. Now each service starts when its turn in its runlevel
  comes, as OpenRC does.
- **A file that is not executable stops the boot before phai-init can do anything** (the
  initramfs's switch_root: "can't execute ... Permission denied"): an install mistake of mine
  showed it. So: phai-init's entry never becomes the default by hand; whatever installs or
  updates it runs the new file first (`phai-init --version`) and only then puts it in place, and
  OpenRC's entry stays as the way back (here the disk was mended from the CD).
- BusyBox `umount -a -r` does not take "everything but /proc" filters and unmounted /proc at
  shutdown, so / was not made read-only ("Resource busy"). mount-ro is now phai-init's own:
  the disks' file systems innermost first, / read-only with retries, the result logged.
- The power cuts first failed now and then, under OpenRC as much as under phai-init: VirtualBox's
  NAT on Windows (`drvNATAsyncIoThread: Wakeup socket read error in poll loop: 10040` in VBox.log)
  stopped forwarding SSH and HTTP while the machine itself ran on; once, the kernel itself crashed
  at 1.9 s (in its timer interrupt, before any program of ours; `kernel.panic = 120` then restarted
  it). The test now reads each boot's result from the serial console
  (/etc/local.d/zz-ready.start on the test disk), not over NAT.

## 7. phai-rc: the rest of OpenRC in Rust (2026-12-04)

`phai-rc` runs the packages' /etc/init.d scripts as openrc-run does (openrc-run(8): conf.d, the
phases, the variables, the shell functions, written here from the manual page), and is
rc-service, rc-update, rc-status and checkpath. phai-init runs Alpine's scripts through it when it
is there (else OpenRC's openrc-run, the way back). On Alpine-Phai: `status` of all 58 scripts the
same as OpenRC's (after two fixes: OpenRC's started state is read too, and supervise-daemon's pid
file name); chronyd started, restarted and stopped by it, its conf.d read.

## 8. Steps 3 and 4 done on the Server (2026-12-05)

- Step 3: `phai-initramfs` (newc cpio from buffer-format.rst, the Rust /init) beside mkinitfs's.
  On Phai-OS-Server-Test: 3.7 MiB against 69 MiB; boot to PHAI-READY 29.1 s against 32.6 s (5
  boots each, alternating); **20 power cuts of 20 passed**, no kernel panic, every boot with a
  clean disk and every service running (the first full 20 of the new boot path: the earlier
  runs lost cuts only to VirtualBox).
- Step 4: on the Server, phai-install makes phai-init with Phai's initramfs the default (BIOS:
  DEFAULT phai-initramfs; UEFI: first in BootOrder), OpenRC with mkinitfs's initramfs the way back
  for one release, phai-init with mkinitfs's beside them. When Phai's initramfs was not made the
  default stays OpenRC. The Desktop keeps OpenRC until phai-init is tried there.
- Step 2 goes together with the Server's pages, which change with it.

## 9. The Desktop on phai-init (2026-12-05)

- Its runlevels are the Server's but for `mdev`/`hwdrivers` and its programs; every name is a
  builtin, a Phai service file (syslog, acpid, crond, phai-ntp, phai-display, now on its CD) or a
  script through phai-rc.
- Phai-OS-Desktop-Test: **boot to ready 14.2 s with phai-init and Phai's initramfs against 22.2 s
  with OpenRC** (11 boots alternating, the test disk rebooting itself); login, sound (PipeWire,
  WirePlumber), Files, the calculator and the terminal under it; syslogd, acpid, crond, phai-ntp and
  phai-display each killed and back in 1-2 s (phai-display to the login page); **20 power cuts of
  20 passed**, no kernel panic. (The test disk predated ร1 and still ran chronyd, which Alpine's
  script does not supervise: moved to phai-ntp, as a new install has it.)
- So phai-install makes phai-init with Phai's initramfs the Desktop's default too, OpenRC the
  way back for one release.

## 10. The Desktop CD on phai-init (2026-12-05)

The Desktop CD boots phai-init and phai-rc too, not OpenRC:
- The Desktop CD's boot line has `init=/usr/local/bin/phai-init`. Alpine's CD initramfs reads it
  (`KOPT_init`, checked in the CD's own `/init`: it is among `myopts`, defaults to /sbin/init, is
  checked to exist, then `switch_root`s to it). The menu's second entry is Alpine's init and
  OpenRC, the way back for one release, as on installed disks.
- The CD's sysinit has `modloop` (its kernel modules and firmware, a squashfs on the CD), an
  Alpine script run through phai-rc. phai-init now orders it after `devfs`/`dmesg` and before
  `mdev`/`hwdrivers`, as the script asks (`after dev-mount; before ... hwdrivers modules hwclock
  dev`). Before this it would have come after `hwdrivers`, which then found no drivers.
- phai-rc's prelude has `mountinfo` (mountinfo(8): `--quiet PATH` is 0 when PATH is a mount
  point), which the modloop script uses; under OpenRC it was a helper in /usr/libexec/rc/bin.
- **Not yet booted**: the next CD, in QEMU, is the test (modloop mounted, drivers loaded, the boot
  screen, the installer).
- OpenRC still on the machine: the menu's way back (one release), and Alpine's `openrc` package,
  which other packages depend on. That goes when a small Phai package provides `openrc` to apk and
  phai-rc stands in for it (needs the build machine).
