# What the system gives a program, and what phai-app takes

The owner, 2026-12-10: "มันต้องได้ ทุกอย่าง ทุก ฟังก์ชั่นใน windows", "ทำให้ได้ event ให้ครบๆ ทั้งหมด ทั้ง linux และ windows"
(phai-studio docs/requests.md). Studio's programs draw everything themselves (phai-surface), so nothing the
system's own controls give for free comes to them unless phai-app takes it. This is the whole list, in order of
what people meet first. Each row: **ทำแล้ว** (done, with the name a program sees), **ยัง** (to do, next first), or
**ไม่ทำ** (not done, why). A message not in this list is answered by the system's default (`DefWindowProcW`).
Keep it current: a new event gets its row in the same change.

Linux means Phai Desktop's Wayland (phai-display) through `wl.rs` and `run_unix` in lib.rs; other compositors
speak the same protocols.

## The pointer

| What | Windows | Linux (Wayland) | A program sees |
|---|---|---|---|
| Move, leave | ทำแล้ว WM_MOUSEMOVE, WM_MOUSELEAVE | ทำแล้ว wl_pointer motion, enter, leave | `moved`, `Pointer` |
| Left, right, middle button | ทำแล้ว WM_*BUTTON* | ทำแล้ว wl_pointer button | `press`, `Program::context` |
| Side buttons (back, forward) | ทำแล้ว WM_APPCOMMAND (and WM_XBUTTON* through it) | ยัง wl_pointer button 0x113/0x114 to `AppCommand` | `Program::app_command` |
| Wheel down and across | ทำแล้ว WM_MOUSEWHEEL, WM_MOUSEHWHEEL | ทำแล้ว wl_pointer axis; ยัง axis_value120 (high-resolution wheels), axis_source/frame (a touchpad's own scroll) | `Pointer::Wheel` |
| Double and triple click | ทำแล้ว counted by phai-app's own times (Windows' double-click time ยัง: GetDoubleClickTime) | ทำแล้ว counted | `press` |
| Pointer shape | ทำแล้ว WM_SETCURSOR | ยัง wp_cursor_shape_v1 | the form's kinds |
| The frameless window's edges and buttons, Snap layouts | ทำแล้ว WM_NCHITTEST (HTMAXBUTTON), WM_NC* | ยัง xdg_toplevel move/resize from the program's own bar | `frameless`, `drag` |

## Touch, pen, touchpad

| What | Windows | Linux | A program sees |
|---|---|---|---|
| Fingers: tap, pan and fling, long press, pinch | ทำแล้ว WM_POINTER* (touch.rs) | ยัง wl_touch down/motion/up/cancel into the same touch.rs | clicks, wheel, Ctrl+wheel |
| Pen | ทำแล้ว as the mouse (Windows makes it so) | ยัง zwp_tablet_v2 | the mouse |
| Pen pressure, tilt, eraser | ยัง WM_POINTER pen info | ยัง zwp_tablet_tool_v2 | (a drawing program) |
| Touchpad pinch and swipe | ทำแล้ว Windows sends Ctrl+wheel for a pinch | ยัง zwp_pointer_gestures_v1 pinch/swipe | Ctrl+wheel |

## The keyboard

| What | Windows | Linux | A program sees |
|---|---|---|---|
| Keys, letters, Thai | ทำแล้ว WM_KEYDOWN/UP, WM_CHAR (with surrogate pairs) | ทำแล้ว wl_keyboard key, keymap, modifiers | `Key`, `typed` |
| Alt alone, Alt+key, F10 | ทำแล้ว WM_SYSKEY*, WM_SYSCHAR | ทำแล้ว | `Alt`, menu bar |
| Where a key is (any layout) | ทำแล้ว | ทำแล้ว | `key_place` |
| Key repeat as the system is set | ทำแล้ว Windows repeats | ยัง wl_keyboard repeat_info (phai-app repeats at its own rate) | `Key` |
| IME (Chinese, Japanese, Korean; Thai needs none) | ทำแล้ว WM_IME_STARTCOMPOSITION: its words over the text box with the keyboard, its choices under it (not tried with an IME: none installed here); ยัง the words being composed drawn by phai-app inline | ยัง zwp_text_input_v3 | `typed` |
| Focus lost | ทำแล้ว WM_KILLFOCUS (keys held let go) | ยัง wl_keyboard leave | — |
| Focus come back | ทำแล้ว WM_SETFOCUS: drawn again | ยัง wl_keyboard enter | — |

## The window

| What | Windows | Linux | A program sees |
|---|---|---|---|
| Size, maximised, full screen | ทำแล้ว WM_SIZE, `maximized`, `Order::Fullscreen` | ทำแล้ว xdg_toplevel configure | size |
| Close | ทำแล้ว WM_CLOSE | ทำแล้ว xdg_toplevel close | `closing` |
| Screen scale (DPI) | ทำแล้ว WM_DPICHANGED | ทำแล้ว wl_output scale, wp_fractional_scale_v1 | drawn sharp |
| Dark or light, text size | ทำแล้ว WM_SETTINGCHANGE | ยัง xdg-desktop-portal Settings (color-scheme) | `system_dark` |
| Minimized, shown again (stop drawing while unseen) | ยัง WM_SIZE SIZE_MINIMIZED, WM_SHOWWINDOW | ยัง xdg_toplevel suspended state | (less work) |
| A screen added or removed, resolution | ทำแล้ว WM_DISPLAYCHANGE: a window left on no screen comes back onto one | ยัง wl_output global_remove | — |
| Bring to front by another program (single instance) | ยัง AllowSetForegroundWindow / WM_COPYDATA | ยัง xdg_activation_v1 | — |
| Keep the screen awake (video, slides) | ยัง SetThreadExecutionState | ยัง zwp_idle_inhibit_manager_v1 | (a method) |

## The system and the shell

| What | Windows | Linux | A program sees |
|---|---|---|---|
| Clipboard words | ทำแล้ว | ยัง wl_data_device selection | Ctrl+C/X/V, the text box menu |
| Clipboard pictures and files | ยัง CF_DIB, CF_HDROP | ยัง | — |
| Clipboard changed | ยัง AddClipboardFormatListener, WM_CLIPBOARDUPDATE | ยัง wl_data_device selection | ("Paste" on or off at once) |
| Middle-click paste (primary selection) | ไม่ทำ: not Windows' way | ยัง zwp_primary_selection_v1 | — |
| Files dropped in | ทำแล้ว WM_DROPFILES | ยัง wl_data_device drop | `files_dropped` |
| Dragging things out (a link, a picture, a file) | ยัง IDropSource / DoDragDrop | ยัง wl_data_source | — |
| Dropped words and links (not files) | ยัง IDropTarget | ยัง | — |
| The text box's right-click menu | ทำแล้ว | ทำแล้ว (phai-app draws it) | `text_menu` |
| Media keys | ทำแล้ว WM_APPCOMMAND 11-14, 46-47 | ยัง KEY_PLAYPAUSE... to `AppCommand` | `app_command` |
| Pick files, save as | ทำแล้ว IFileDialog | ยัง xdg-desktop-portal FileChooser | `Order::PickFiles` |
| Print | ทำแล้ว | ยัง | `Order::Print` |
| Progress on the taskbar button | ทำแล้ว ITaskbarList3 | ยัง (Phai Desktop's dock: com.canonical Unity LauncherEntry is not ours; a phai-display event) | `set_progress` |
| Notifications | ทำแล้ว Shell_NotifyIcon | ยัง xdg-desktop-portal Notification | `notify`, `notification_clicked` |
| Jump list | ทำแล้ว ICustomDestinationList | ยัง (.desktop Actions, written by the installer) | `taskbar::set_jump_list` |
| Signed out, shut down, sleep, wake | ทำแล้ว WM_QUERYENDSESSION/WM_ENDSESSION: `closing` in a turn of its own before Windows ends it (Phai Browser: its tabs saved, 102 ms); ยัง WM_POWERBROADCAST (wake: check the time, the network) | ยัง logind PrepareForSleep through phai-display | `closing` |
| Screen readers (Narrator, Orca) | ยัง UI Automation (WM_GETOBJECT): needs the accesskit crates, a download the owner decides | ยัง AT-SPI | — |
| High contrast | ยัง SPI_GETHIGHCONTRAST: a theme of its own | ยัง portal contrast | — |
| Reduce motion | ยัง SPI_GETCLIENTAREAANIMATION | ยัง portal | (springs off) |

## Order of the rows still to do (Windows first, then the same on Linux)

1. Windows: sleep and wake, minimized, clipboard changed, IME words drawn inline.
2. Windows: drag out and words dropped in (OLE), clipboard pictures and files, keep awake, high contrast, reduce motion.
3. Linux: wl_touch into touch.rs, side and media buttons, axis_value120 and touchpad frames, repeat_info,
   keyboard enter/leave, clipboard and drops (wl_data_device), cursor shape, portal: settings, files, notifications.
4. Screen readers on both (after the owner's word on accesskit).
