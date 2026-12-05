"""Small optional Tk wallet cabinet; all secrets stay local.

Live balance and broadcast remain unavailable until a verified chain API
exists. The cabinet can create/unlock a spending key and sign review drafts.
"""
from pathlib import Path
from decimal import Decimal, InvalidOperation
import json


def run(path: Path) -> int:
    import tkinter as tk
    from tkinter import ttk, messagebox, simpledialog
    from . import wallet
    root = tk.Tk()
    root.title("BlackChpok Light · Wallet")
    root.minsize(470, 320)
    frame = ttk.Frame(root, padding=18)
    frame.pack(fill="both", expand=True)
    addr = tk.StringVar(value="Не відкрито")
    recipient, amount = tk.StringVar(), tk.StringVar()
    ttk.Label(frame, text="BlackChpok Light · Гаманець", font=("TkDefaultFont", 15, "bold")).pack(anchor="w")
    ttk.Label(frame, text="Баланс: недоступний · Консенсус не активовано").pack(anchor="w", pady=8)
    ttk.Entry(frame, textvariable=addr, state="readonly", width=52).pack(fill="x")
    def open_wallet(create=False):
        password = simpledialog.askstring("Wallet", "Окремий пароль (від 16 символів):", show="*", parent=root)
        if password is None:
            return
        try:
            if create:
                confirm = simpledialog.askstring("Wallet", "Повторіть пароль:", show="*", parent=root)
                if password != confirm:
                    return
                addr.set(wallet.create(path, password))
            else:
                addr.set(wallet.address(wallet.unlock(path, password)))
        except (OSError, ValueError, TypeError):
            messagebox.showerror("Wallet", "Не вдалося створити або відкрити гаманець.", parent=root)
        finally:
            password = None
    actions = ttk.Frame(frame)
    actions.pack(fill="x", pady=8)
    ttk.Button(actions, text="Створити гаманець", command=lambda: open_wallet(True)).pack(side="left")
    ttk.Button(actions, text="Відкрити гаманець", command=open_wallet).pack(side="left", padx=5)
    def copy_address():
        if addr.get().startswith("chpok1"):
            root.clipboard_clear()
            root.clipboard_append(addr.get())
    ttk.Button(actions, text="Копіювати адресу", command=copy_address).pack(side="left")
    ttk.Label(frame, text="Адреса одержувача").pack(anchor="w")
    ttk.Entry(frame, textvariable=recipient).pack(fill="x")
    ttk.Label(frame, text="Сума CHPOK (до 6 знаків після крапки)").pack(anchor="w", pady=(8, 0))
    ttk.Entry(frame, textvariable=amount).pack(fill="x")
    def review():
        try:
            value = Decimal(amount.get())
            units = value * 1_000_000
            if not units.is_finite() or units != units.to_integral_value() or not 0 < units <= wallet.CAP_MICRO:
                raise ValueError()
        except (InvalidOperation, ValueError):
            messagebox.showerror("Wallet", "Неприпустима сума.", parent=root)
            return
        if not messagebox.askyesno("Wallet", "Підписати лише чернетку? Монети не переказуються.", parent=root):
            return
        password = simpledialog.askstring("Wallet", "Пароль гаманця:", show="*", parent=root)
        if password is None:
            return
        try:
            key = wallet.unlock(path, password)
            result = wallet.draft(key, recipient.get().strip(), int(units))
            dialog = tk.Toplevel(root)
            dialog.title("Підписана чернетка · НЕ транзакція")
            output = tk.Text(dialog, width=65, height=18)
            output.pack(fill="both", expand=True)
            output.insert("1.0", json.dumps(result, indent=2))
            output.configure(state="disabled")
        except (ValueError, OSError, TypeError):
            messagebox.showerror("Wallet", "Чернетку не підписано.", parent=root)
        finally:
            password = None
    ttk.Button(frame, text="Підписати чернетку переказу", command=review).pack(anchor="w", pady=8)
    ttk.Label(frame, text="Реальні перекази заблоковані до перевіреного консенсусу.", wraplength=460).pack(anchor="w")
    root.mainloop()
    return 0
