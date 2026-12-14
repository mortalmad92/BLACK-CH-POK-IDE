"""Real synthetic Win32 controls for CI; no personal data, no network."""
import win32api
import win32con
import win32gui

TITLE = "BlackChpok Synthetic Desktop Fixture"
edit = status = None


def wndproc(hwnd, msg, wparam, lparam):
    if msg == win32con.WM_COMMAND and (wparam & 0xffff) == 101:
        if win32gui.GetWindowText(edit) == "Synthetic content":
            win32gui.SetWindowText(status, "Applied synthetic content")
        return 0
    if msg == win32con.WM_DESTROY:
        win32gui.PostQuitMessage(0)
        return 0
    return win32gui.DefWindowProc(hwnd, msg, wparam, lparam)


def main():
    global edit, status
    instance = win32api.GetModuleHandle(None)
    wc = win32gui.WNDCLASS()
    wc.hInstance = instance
    wc.lpszClassName = "BlackChpokSyntheticDesktopFixture"
    wc.lpfnWndProc = wndproc
    wc.hbrBackground = win32con.COLOR_WINDOW + 1
    atom = win32gui.RegisterClass(wc)
    hwnd = win32gui.CreateWindow(atom, TITLE, win32con.WS_OVERLAPPEDWINDOW,
                                100, 100, 560, 400, 0, 0, instance, None)
    child = win32con.WS_CHILD | win32con.WS_VISIBLE
    edit = win32gui.CreateWindow("Edit", "", child | win32con.WS_BORDER |
        win32con.WS_TABSTOP | win32con.ES_AUTOHSCROLL, 20, 20, 350, 28, hwnd, 100, instance, None)
    win32gui.CreateWindow("Button", "Apply", child | win32con.WS_TABSTOP |
        win32con.BS_PUSHBUTTON, 380, 20, 100, 28, hwnd, 101, instance, None)
    status = win32gui.CreateWindow("Static", "Not applied", child,
                                   20, 60, 480, 30, hwnd, 102, instance, None)
    items = win32gui.CreateWindow("ListBox", "", child | win32con.WS_BORDER |
        win32con.WS_VSCROLL | win32con.LBS_NOTIFY, 20, 110, 480, 190, hwnd, 103, instance, None)
    for i in range(40):
        win32gui.SendMessage(items, win32con.LB_ADDSTRING, 0, "Synthetic item %02d" % i)
    win32gui.ShowWindow(hwnd, win32con.SW_SHOW)
    win32gui.UpdateWindow(hwnd)
    win32gui.PumpMessages()


if __name__ == "__main__":
    main()
