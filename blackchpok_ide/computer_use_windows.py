# CHPOK-STABLE-REVIEW: 2026-12-14 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-03 SEC-01 Windows UIA scoped target, no global input or screen fallback.
"""Windows adapter. Optional pywinauto/pywin32; COM stays on the session worker."""
from __future__ import annotations

from dataclasses import dataclass
import ctypes
import io
import os
from pathlib import PureWindowsPath

from .computer_use import DesktopError, MAX_NODES, Node, Snapshot

BROWSERS = frozenset(("chrome.exe", "msedge.exe", "firefox.exe", "brave.exe",
                      "vivaldi.exe", "opera.exe", "chromium.exe"))
BLOCKED = frozenset(("cmd.exe", "powershell.exe", "pwsh.exe", "windowsterminal.exe",
                     "conhost.exe", "openconsole.exe", "taskmgr.exe", "regedit.exe",
                     "mmc.exe", "consent.exe", "credentialuibroker.exe", "logonui.exe",
                     "lsass.exe", "explorer.exe", "systemsettings.exe"))
MAX_PIXELS = 8_294_400


@dataclass(frozen=True)
class Choice:
    hwnd: int
    pid: int
    created: str
    executable: str
    title: str
    browser: bool
    image_path: str = ""


@dataclass(frozen=True)
class Binding:
    choice: Choice
    window_id: tuple
    document_id: tuple = ()
    tab_id: tuple = ()


def _identity(hwnd):
    import win32gui
    import win32process
    import win32api
    import win32con
    if not win32gui.IsWindow(hwnd) or not win32gui.IsWindowVisible(hwnd):
        raise DesktopError("Window unavailable")
    if win32gui.GetAncestor(hwnd, 2) != hwnd or win32gui.IsIconic(hwnd):
        raise DesktopError("Select a visible top-level window")
    _, pid = win32process.GetWindowThreadProcessId(hwnd)
    if pid == os.getpid():
        raise DesktopError("IDE windows are not eligible")
    handle = win32api.OpenProcess(0x1000, False, pid)
    try:
        created = str(win32process.GetProcessTimes(handle)["CreationTime"])
        from ctypes import wintypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        query = kernel.QueryFullProcessImageNameW
        query.argtypes = (wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR,
                          ctypes.POINTER(wintypes.DWORD))
        query.restype = wintypes.BOOL
        size = wintypes.DWORD(32768)
        buffer = ctypes.create_unicode_buffer(size.value)
        if not query(int(handle), 0, buffer, ctypes.byref(size)):
            raise DesktopError("Cannot verify process identity")
        image_path = str(PureWindowsPath(buffer.value))
        exe = PureWindowsPath(image_path).name.lower()
    finally:
        handle.Close()
    if not exe or exe in BLOCKED:
        raise DesktopError("System, shell or credential windows are not eligible")
    return Choice(hwnd, pid, created, exe, win32gui.GetWindowText(hwnd)[:240],
                  exe in BROWSERS, image_path)


def choices():
    if os.name != "nt":
        return []
    import win32gui
    found = []
    def visit(hwnd, _):
        if len(found) < 100:
            try:
                choice = _identity(hwnd)
                if choice.title:
                    found.append(choice)
            except Exception:
                pass
        return True
    win32gui.EnumWindows(visit, None)
    return found


def _rid(element):
    key = tuple(element.GetRuntimeId() or ())
    if not key:
        raise DesktopError("Missing UI Automation identity")
    return key


def _same_choice(old, now):
    return (old.hwnd, old.pid, old.created, old.executable, old.browser,
            PureWindowsPath(old.image_path)) == (
        now.hwnd, now.pid, now.created, now.executable, now.browser,
            PureWindowsPath(now.image_path))


class WindowsBackend:
    def _init(self):
        # Imports occur on the dedicated worker, never at IDE startup.
        if not getattr(self, "_com_ready", False):
            import pythoncom
            pythoncom.CoInitializeEx(pythoncom.COINIT_MULTITHREADED)
            self._com_ready = True
        try:
            from pywinauto.uia_defines import IUIA
        except ImportError:
            from pywinauto.windows.uia_defines import IUIA
        return IUIA()

    @staticmethod
    def _wrap(element):
        from pywinauto.controls.uiawrapper import UIAWrapper
        try:
            from pywinauto.uia_element_info import UIAElementInfo
        except ImportError:
            from pywinauto.windows.uia_element_info import UIAElementInfo
        return UIAWrapper(UIAElementInfo(element))

    def _walk(self, root, *, chrome=False):
        api = self._init()
        walker = api.iuia.ControlViewWalker
        rows = []
        complete = True
        # Visit one sibling at a time; bound traversal, not just returned rows.
        stack = [(root, -1, 0, False)]
        while stack:
            element, parent, depth, siblings = stack.pop()
            if not element:
                continue
            if len(rows) >= MAX_NODES or depth > 32:
                complete = False
                break
            wrap = self._wrap(element)
            role = str(wrap.element_info.control_type)
            protected = bool(element.CurrentIsPassword)
            rect = wrap.rectangle()
            offscreen = bool(element.CurrentIsOffscreen)
            node = Node(_rid(element), role,
                        "" if protected or offscreen else str(element.CurrentName or "")[:240],
                        bool(element.CurrentIsEnabled) and not offscreen,
                        protected, (rect.left, rect.top, rect.right, rect.bottom), parent)
            index = len(rows)
            rows.append((node, element))
            if siblings:
                sibling = walker.GetNextSiblingElement(element)
                if sibling:
                    stack.append((sibling, parent, depth, True))
            if not (chrome and role == "Document"):
                child = walker.GetFirstChildElement(element)
                if child:
                    stack.append((child, index, depth + 1, True))
        return rows, complete

    def _browser_scope(self, root):
        # Inspect chrome but not descendants of page documents when identifying
        # the selected native tab. Do not grant the browser chrome itself.
        rows, complete = self._walk(root, chrome=True)
        if not complete:
            raise DesktopError("Browser tab identity unavailable")
        tabs, documents = [], []
        for node, element in rows:
            if not node.enabled:
                continue
            if node.role == "TabItem":
                try:
                    if self._wrap(element).iface_selection_item.CurrentIsSelected:
                        tabs.append(element)
                except Exception:
                    continue
            elif node.role == "Document":
                documents.append(element)
        if len(tabs) != 1 or len(documents) != 1:
            raise DesktopError("Select a browser with exactly one visible active tab document")
        return tabs[0], documents[0]

    def bind(self, choice):
        current = _identity(choice.hwnd)
        if not _same_choice(choice, current) or current.title != choice.title:
            raise DesktopError("Selected window changed before grant")
        root = self._init().iuia.ElementFromHandle(choice.hwnd)
        if choice.browser:
            tab, document = self._browser_scope(root)
            return Binding(choice, _rid(root), _rid(document), _rid(tab))
        return Binding(choice, _rid(root))

    def _root(self, binding):
        current = _identity(binding.choice.hwnd)
        if not _same_choice(binding.choice, current):
            raise DesktopError("Window identity changed")
        root = self._init().iuia.ElementFromHandle(binding.choice.hwnd)
        if _rid(root) != binding.window_id:
            raise DesktopError("Window UIA identity changed")
        if binding.choice.browser:
            tab, document = self._browser_scope(root)
            if (_rid(tab), _rid(document)) != (binding.tab_id, binding.document_id):
                raise DesktopError("Browser tab changed; grant again")
            return document
        return root

    def inspect(self, binding):
        root = self._root(binding)
        rows, complete = self._walk(root)
        self._root(binding)
        return Snapshot(tuple(node for node, _ in rows), complete)

    def restricted_text_target(self, binding, expected):
        """Only the classic system editor, never browser, shell or unknown app."""
        import win32api
        import win32gui
        current = _identity(binding.choice.hwnd)
        system_editor = PureWindowsPath(win32api.GetSystemDirectory()) / "notepad.exe"
        if (not _same_choice(binding.choice, current) or current.browser
                or current.executable != "notepad.exe"
                or not current.image_path or PureWindowsPath(current.image_path) != system_editor
                or win32gui.GetClassName(current.hwnd) != "Notepad"
                or expected.role != "Edit" or expected.password or not expected.enabled):
            return False
        self._root(binding)
        return True

    def perform_restricted_text(self, binding, expected, text, guard):
        from .skill_security import restricted_literal_findings
        if restricted_literal_findings(text):
            raise DesktopError("Restricted literal text denied")
        return self.perform(binding, expected, "type", text, "", guard, restricted=True)

    def perform(self, binding, expected, action, text, direction, guard, *, restricted=False):
        rows, complete = self._walk(self._root(binding))
        matches = [(n, e) for n, e in rows if n.key == expected.key]
        if not complete or len(matches) != 1:
            raise DesktopError("Element identity is not unique or tree incomplete")
        node, element = matches[0]
        if node != expected or node.password or not node.enabled:
            raise DesktopError("Element changed; observe again")
        if not binding.choice.browser and element.CurrentProcessId != binding.choice.pid:
            raise DesktopError("Cross-process element is not authorized")
        # UIA pattern invocation is addressed to this object; no mouse/keyboard
        # fallback, focus stealing, clipboard, key sequences or script execution.
        wrap = self._wrap(element)
        self._root(binding)
        guard()
        if action == "click":
            wrap.iface_invoke.Invoke()
            outcome = "invoked; fresh state follows"
        elif action == "type":
            if node.role != "Edit" or wrap.iface_value.CurrentIsReadOnly:
                raise DesktopError("Only non-password editable ValuePattern is supported")
            if element.CurrentIsPassword:
                raise DesktopError("Protected field")
            if restricted and not self.restricted_text_target(binding, node):
                raise DesktopError("Restricted editor identity changed")
            guard()
            wrap.iface_value.SetValue(text)
            outcome = ("value verified" if wrap.iface_value.CurrentValue == text
                       else "value not verified")
        elif action == "scroll":
            scroll = wrap.iface_scroll
            if not scroll.CurrentVerticallyScrollable:
                raise DesktopError("Element is not vertically scrollable")
            before = scroll.CurrentVerticalScrollPercent
            guard()
            scroll.Scroll(2, 1 if direction == "up" else 4)
            outcome = ("scroll changed" if scroll.CurrentVerticalScrollPercent != before
                       else "scroll change not verified")
        else:
            raise DesktopError("Unsupported action")
        snapshot = self.inspect(binding)
        if not snapshot.complete:
            raise DesktopError("Post-action state incomplete; do not repeat the action")
        if action == "click":
            changed = tuple(n for n, _ in rows) != snapshot.nodes
            outcome = "invoked; state changed" if changed else "invoked; state unchanged"
        return outcome, snapshot

    def screenshot(self, binding):
        import win32gui
        from ctypes import wintypes
        from PIL import Image
        root = self._root(binding)
        snapshot = self.inspect(binding)
        if not snapshot.complete or any(n.password for n in snapshot.nodes):
            raise DesktopError("Protected or incomplete image scope")
        hwnd = binding.choice.hwnd
        left, top, right, bottom = win32gui.GetWindowRect(hwnd)
        width, height = right-left, bottom-top
        if min(width, height) < 1 or width*height > MAX_PIXELS:
            raise DesktopError("Window capture exceeds pixel budget")
        rect = self._wrap(root).rectangle()
        crop = (rect.left-left, rect.top-top, rect.right-left, rect.bottom-top)
        if binding.choice.browser and not (0 <= crop[0] < crop[2] <= width
                                           and 0 <= crop[1] < crop[3] <= height):
            raise DesktopError("Browser document capture outside window")
        user = ctypes.WinDLL("user32", use_last_error=True)
        gdi = ctypes.WinDLL("gdi32", use_last_error=True)
        def api(lib, name, result, *args):
            fn = getattr(lib, name)
            fn.restype, fn.argtypes = result, args
            return fn
        handle = wintypes.HANDLE
        get_dc = api(user, "GetWindowDC", handle, wintypes.HWND)
        release_dc = api(user, "ReleaseDC", ctypes.c_int, wintypes.HWND, handle)
        create_dc = api(gdi, "CreateCompatibleDC", handle, handle)
        delete_dc = api(gdi, "DeleteDC", wintypes.BOOL, handle)
        select = api(gdi, "SelectObject", handle, handle, handle)
        delete = api(gdi, "DeleteObject", wintypes.BOOL, handle)
        print_window = api(user, "PrintWindow", wintypes.BOOL, wintypes.HWND, handle, wintypes.UINT)

        class BitmapInfoHeader(ctypes.Structure):
            _fields_ = [("size", wintypes.DWORD), ("width", wintypes.LONG),
                        ("height", wintypes.LONG), ("planes", wintypes.WORD),
                        ("bits", wintypes.WORD), ("compression", wintypes.DWORD),
                        ("image_size", wintypes.DWORD), ("xppm", wintypes.LONG),
                        ("yppm", wintypes.LONG), ("used", wintypes.DWORD),
                        ("important", wintypes.DWORD)]
        create_dib = api(gdi, "CreateDIBSection", handle, handle,
                         ctypes.POINTER(BitmapInfoHeader), wintypes.UINT,
                         ctypes.POINTER(ctypes.c_void_p), handle, wintypes.DWORD)
        dc = get_dc(hwnd)
        if not dc:
            raise DesktopError("Window DC unavailable")
        memory = bitmap = previous = None
        try:
            memory = create_dc(dc)
            if not memory:
                raise DesktopError("Window capture DC unavailable")
            header = BitmapInfoHeader()
            header.size = ctypes.sizeof(header)
            header.width, header.height = width, -height  # top-down pixels
            header.planes, header.bits = 1, 32
            pixels = ctypes.c_void_p()
            bitmap = create_dib(dc, ctypes.byref(header), 0, ctypes.byref(pixels), None, 0)
            if not bitmap or not pixels.value:
                raise DesktopError("Window capture bitmap unavailable")
            previous = select(memory, bitmap)
            if not previous or previous == ctypes.c_void_p(-1).value:
                previous = None
                raise DesktopError("Window capture bitmap selection failed")
            if not print_window(hwnd, memory, 2):
                raise DesktopError("Window capture unavailable; no desktop fallback")
            raw = ctypes.string_at(pixels, width * height * 4)
            image = Image.frombuffer("RGB", (width, height), raw, "raw", "BGRX", 0, 1)
            if binding.choice.browser:
                image = image.crop(crop)
            if all(lo == hi for lo, hi in image.getextrema()):
                raise DesktopError("Blank window capture")
            current = self._root(binding)
            if binding.choice.browser and self._wrap(current).rectangle() != rect:
                raise DesktopError("Browser document moved")
            if win32gui.GetWindowRect(hwnd) != (left, top, right, bottom):
                raise DesktopError("Window moved during capture")
            out = io.BytesIO()
            image.save(out, format="PNG")
            return out.getvalue()
        finally:
            if memory and previous:
                select(memory, previous)
            if memory:
                delete_dc(memory)
            if bitmap:
                delete(bitmap)
            release_dc(hwnd, dc)
