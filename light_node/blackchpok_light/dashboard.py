"""Optional Tk dashboard. Headless service does not import Tk."""
from __future__ import annotations
import queue
import threading
from .service import run_service

def run(*, data_dir=None, host="127.0.0.1", port=39931, mesh_scope=None):
    import tkinter as tk
    from tkinter import ttk
    try:
        root = tk.Tk()
    except tk.TclError as exc:
        raise RuntimeError("Desktop unavailable; use headless mode") from exc
    root.title("BLACK CHPOK · Light Node")
    root.geometry("580x340")
    root.minsize(440, 300)
    frame = ttk.Frame(root, padding=16)
    frame.pack(fill="both", expand=True)
    status = tk.StringVar(value="Stopped / Зупинено")
    endpoint = tk.StringVar(value=f"{host}:{port}")
    identity = tk.StringVar(value="—")
    details = tk.StringVar(value="—")
    ttk.Label(frame, text="BLACK CHPOK · Light Node", font=("TkDefaultFont", 15, "bold")).pack(anchor="w")
    ttk.Label(frame, textvariable=status).pack(anchor="w", pady=8)
    ttk.Label(frame, textvariable=endpoint).pack(anchor="w")
    ttk.Label(frame, text="Service public identity / Публічний ключ").pack(anchor="w", pady=(8,0))
    entry = ttk.Entry(frame, textvariable=identity, state="readonly")
    entry.pack(fill="x")
    ttk.Label(frame, textvariable=details, wraplength=500).pack(anchor="w", pady=8)
    ttk.Label(frame, text="Private test network · No rewards or transfers / Без виплат").pack(anchor="w")
    buttons = ttk.Frame(frame)
    buttons.pack(anchor="w", pady=12)
    events = queue.Queue(maxsize=16)
    stop = threading.Event()
    worker = None
    closing = False

    def emit(report):
        # Noncritical diagnostics must not block the service.
        try:
            events.put_nowait(report)
        except queue.Full:
            pass

    def work():
        try:
            run_service(data_dir=data_dir, host=host, port=port, mesh_scope=mesh_scope,
                        emit=emit, stop_event=stop)
        except (OSError, ValueError, RuntimeError, ImportError):
            emit({"status":"OPERATION_REFUSED"})
        finally:
            emit({"status":"STOPPED"})

    def start():
        nonlocal worker
        if closing or (worker is not None and worker.is_alive()):
            return
        stop.clear()
        identity.set("—")
        status.set("Starting / Запуск")
        start_button.configure(state="disabled")
        stop_button.configure(state="normal")
        worker = threading.Thread(target=work, name="light-node-service")
        worker.start()

    def halt():
        stop.set()
        status.set("Stopping / Зупинка")
        stop_button.configure(state="disabled")

    def close():
        nonlocal closing
        closing = True
        start_button.configure(state="disabled")
        halt()

    start_button = ttk.Button(buttons, text="Start / Запустити", command=start)
    start_button.pack(side="left")
    stop_button = ttk.Button(buttons, text="Stop / Зупинити", command=halt, state="disabled")
    stop_button.pack(side="left", padx=8)

    def poll():
        while True:
            try:
                report = events.get_nowait()
            except queue.Empty:
                break
            state = report["status"]
            if state == "REACHABILITY_SERVICE_RUNNING":
                identity.set(report["service_public"])
                endpoint.set(f"{report['host']}:{report['port']}")
                status.set("Running / Працює" if not stop.is_set() else "Stopping / Зупинка")
                details.set(f"Recovered contacts / Відновлено контактів: {report['restored_contacts']}")
            elif state == "CONTACT_CACHE_WRITE_FAILED":
                details.set("Contact cache write failed / Помилка кешу контактів")
            elif state == "OPERATION_REFUSED":
                status.set("Start refused / Запуск відхилено")
            elif state == "STOPPED":
                if status.get() != "Start refused / Запуск відхилено":
                    status.set("Stopped / Зупинено")
        alive = worker is not None and worker.is_alive()
        if not alive:
            if closing:
                root.destroy()
                return
            start_button.configure(state="normal")
            stop_button.configure(state="disabled")
        root.after(250, poll)

    root.protocol("WM_DELETE_WINDOW", close)
    root.after(0, start)
    root.after(250, poll)
    root.mainloop()
    stop.set()
    if worker is not None:
        worker.join()
    return 0
