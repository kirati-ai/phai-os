"""Gives a QEMU window (gtk display, on Windows) the screen size asked for, from the start.

Why: virtio-gpu with EDID tells the VM that its screen's best size is the window's, and phai-display
takes that size (it follows the window when people resize it). But QEMU's window opens at the size of
whatever the VM showed first (640 x 480, then the BIOS's 720 x 400 text), so the VM came up at
720 x 400 (2026-12-11). QEMU 11.1's gtk display has no option for its window's size, so this sizes the
window the way a person would, by its frame, until the VM's screen is the size asked for; from then
on the window is the person's again (and the VM still follows it).

    python qemu-window.py WINPID QMP_PORT WIDTHxHEIGHT [SECONDS]

WINPID is QEMU's Windows process id, QMP_PORT its QMP socket (the size of the VM's screen is read by
a screendump there, so the monitor stays free for the tests' keys). It stops when the VM's screen has
become the size (a change into it: QEMU's very first picture can be the size), when QEMU ends,
or after SECONDS (180).

What if: the VM changes mode again before its driver loads (the BIOS's text, a boot menu): QEMU
shrinks the window to it, and this sizes it again. The window is not there yet: waits. Maximized or
full-screen: left alone. Too near the screen's edge for the size: moved in, as much as the work area
allows (a screen smaller than the size: the window larger than the screen, the VM's size still right).
The screen at 200 %: this program and QEMU's GTK (GDK_SCALE=1) both count real pixels. QEMU without
QMP, or quitting: stops quietly. Another QEMU's window, of the same name: only WINPID's is touched.
"""

import ctypes
import ctypes.wintypes as W
import json
import os
import socket
import sys
import tempfile
import time

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)  # per monitor: real pixels, as GTK's
except Exception:
    user32.SetProcessDPIAware()


def alive(pid):
    h = kernel32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return False
    code = W.DWORD()
    kernel32.GetExitCodeProcess(h, ctypes.byref(code))
    kernel32.CloseHandle(h)
    return code.value == 259  # STILL_ACTIVE


def qemu_window(pid):
    found = []

    @ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def each(h, _):
        owner = W.DWORD()
        user32.GetWindowThreadProcessId(h, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(h):
            n = user32.GetWindowTextLengthW(h)
            title = ctypes.create_unicode_buffer(n + 1)
            user32.GetWindowTextW(h, title, n + 1)
            if title.value.startswith("QEMU"):
                found.append(h)
        return True

    user32.EnumWindows(each, 0)
    return found[0] if found else None


class Qmp:
    def __init__(self, port):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=5)
        self.file = self.sock.makefile("rwb")
        self.file.readline()  # the greeting
        self.ask("qmp_capabilities")

    def ask(self, command, **arguments):
        msg = {"execute": command}
        if arguments:
            msg["arguments"] = arguments
        self.file.write(json.dumps(msg).encode() + b"\n")
        self.file.flush()
        while True:  # events come between; the answer has "return" or "error"
            line = json.loads(self.file.readline() or b"{}")
            if not line or "return" in line or "error" in line:
                return line


def screen_size(qmp, path):
    if "return" not in qmp.ask("screendump", filename=path):
        return None
    with open(path, "rb") as f:
        head = f.read(32).split()
    return int(head[1]), int(head[2])  # P6 WIDTH HEIGHT 255


def size_window(h, want_w, want_h, screen_w, screen_h):
    """Sizes the window so its picture is want_w x want_h. Only when QEMU has just fitted the window
    to the VM's screen (the picture as wide as the screen): what is above the picture then is the
    menu bar, and is kept."""
    if user32.IsZoomed(h):
        return False
    win, client = W.RECT(), W.RECT()
    user32.GetWindowRect(h, ctypes.byref(win))
    user32.GetClientRect(h, ctypes.byref(client))
    if client.right != screen_w or client.bottom < screen_h:
        return False  # sized already, waiting for the VM; or a person sized it
    bar = client.bottom - screen_h
    frame_w = (win.right - win.left) - client.right
    frame_h = (win.bottom - win.top) - client.bottom
    width, height = want_w + frame_w, want_h + bar + frame_h
    work = W.RECT()
    user32.SystemParametersInfoW(0x30, 0, ctypes.byref(work), 0)  # SPI_GETWORKAREA
    x = max(work.left, min(win.left, work.right - width))
    y = max(work.top, min(win.top, work.bottom - height))
    user32.SetWindowPos(h, 0, x, y, width, height, 0x0004 | 0x0010)  # NOZORDER, NOACTIVATE
    return True


def main():
    pid, port = int(sys.argv[1]), int(sys.argv[2])
    want_w, want_h = (int(v) for v in sys.argv[3].lower().split("x"))
    limit = float(sys.argv[4]) if len(sys.argv) > 4 else 180
    probe = os.path.join(tempfile.gettempdir(), "qemu-window-%d.ppm" % pid)
    start = time.time()
    qmp = None
    # QEMU's first picture can already be the size (virtio-gpu before the BIOS has drawn): only a
    # change into the size, after the VM showed something else, is the VM taking it
    other = False
    try:
        while time.time() - start < limit and alive(pid):
            time.sleep(0.5)
            try:
                qmp = qmp or Qmp(port)
                size = screen_size(qmp, probe)
            except (OSError, ValueError, IndexError):
                qmp = None
                continue
            if size is None:
                continue
            if size != (want_w, want_h):
                other = True
            elif other:
                print("qemu-window: the VM's screen is %dx%d" % size)
                return
            else:
                continue
            h = qemu_window(pid)
            if h and size_window(h, want_w, want_h, *size):
                print("qemu-window: the VM showed %dx%d; the window sized for %dx%d" % (size + (want_w, want_h)))
        print("qemu-window: stopped before the VM's screen was %dx%d" % (want_w, want_h))
    finally:
        try:
            os.remove(probe)
        except OSError:
            pass


main()
