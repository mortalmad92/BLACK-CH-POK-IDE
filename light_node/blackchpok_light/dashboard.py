"""Optional Tk dashboard. Headless service does not import Tk."""
from __future__ import annotations
import queue
import threading
import time
from . import metrics
from .service import run_service

def run(*, data_dir=None, host="127.0.0.1", port=39931, mesh_scope=None, smoke=False):
    import tkinter as tk
    from tkinter import ttk
    try:
        root = tk.Tk()
    except tk.TclError as exc:
        raise RuntimeError("Desktop unavailable; use headless mode") from exc
    root.title("BLACK CHPOK · Light Node")
    root.geometry("600x400")
    root.minsize(460, 350)
    frame = ttk.Frame(root, padding=16)
    frame.pack(fill="both", expand=True)
    status = tk.StringVar(value="Stopped / Зупинено")
    endpoint = tk.StringVar(value=f"{host}:{port}")
    identity = tk.StringVar(value="—")
    details = tk.StringVar(value="—")
    resources = tk.StringVar(value="—")
    last_sample = 0.0
    last_cpu = None
    ttk.Label(frame, text="BLACK CHPOK · Light Node", font=("TkDefaultFont", 15, "bold")).pack(anchor="w")
    ttk.Label(frame, textvariable=status).pack(anchor="w", pady=8)
    ttk.Label(frame, textvariable=endpoint).pack(anchor="w")
    ttk.Label(frame, text="Service public identity / Публічний ключ").pack(anchor="w", pady=(8,0))
    entry = ttk.Entry(frame, textvariable=identity, state="readonly")
    entry.pack(fill="x")
    ttk.Label(frame, textvariable=details, wraplength=500).pack(anchor="w", pady=8)
    ttk.Label(frame, textvariable=resources).pack(anchor="w", pady=4)
    ttk.Label(frame, text="TPM optional for service / TPM не потрібен для роботи ноди").pack(anchor="w")
    ttk.Label(frame, text="Network settlement unavailable / Мережеві виплати ще недоступні").pack(anchor="w")
    buttons = ttk.Frame(frame)
    buttons.pack(anchor="w", pady=12)
    events = queue.Queue(maxsize=16)
    stop = threading.Event()
    worker = None
    closing = False
    smoke_verified = False
    wallet_window = None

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

    def open_wallet():
        nonlocal wallet_window
        from .service import default_wallet_path, default_wallet_key, default_profile
        from .cabinet import run as wallet_cabinet
        from tkinter import messagebox
        if wallet_window is not None and wallet_window.winfo_exists():
            wallet_window.lift()
            return
        try:
            candidate = default_wallet_path()
            fresh = not candidate.parent.exists()
            wallet_window = wallet_cabinet(default_wallet_key(),
                service_path=(data_dir if data_dir is not None else default_profile())/"service.key",
                parent=root, auto_create=fresh)
        except (OSError, ValueError, RuntimeError):
            messagebox.showerror("Wallet","Wallet profile unavailable / Гаманець недоступний",parent=root)

    def close():
        nonlocal closing
        closing = True
        start_button.configure(state="disabled")
        halt()

    start_button = ttk.Button(buttons, text="Start / Запустити", command=start)
    start_button.pack(side="left")
    stop_button = ttk.Button(buttons, text="Stop / Зупинити", command=halt, state="disabled")
    stop_button.pack(side="left", padx=8)
    if not smoke:
        ttk.Button(buttons,text="Wallet / Гаманець",command=open_wallet).pack(side="left")
        from .service import default_wallet_path
        if not default_wallet_path().parent.exists():
            root.after(300,open_wallet)

    def poll():
        nonlocal last_sample, last_cpu, smoke_verified
        now = time.monotonic()
        if now - last_sample >= 2:
            sample = metrics.sample_process()
            rss = sample.get("rss_bytes")
            cpu = sample["process_cpu_time_s"]
            load = None if last_cpu is None else 100 * (cpu - last_cpu) / (now - last_sample)
            resources.set("RAM: " + (f"{rss / 1048576:.1f} MiB" if rss is not None else "N/A")
                          + " | CPU: " + (f"{max(0, load):.1f}%" if load is not None else "N/A"))
            last_cpu, last_sample = cpu, now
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
                details.set("Peer endpoints: RAM only / IP контактів лише в RAM"
                            + f" | Legacy cache removed: {report['legacy_cache_files_removed']}")
                if smoke:
                    smoke_verified = True
                    close()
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
    if smoke:
        root.after(10000, close)
    root.mainloop()
    stop.set()
    if worker is not None:
        worker.join()
    return 0 if not smoke or smoke_verified else 2
