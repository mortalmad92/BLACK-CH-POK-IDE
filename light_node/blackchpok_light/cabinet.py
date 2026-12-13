# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-03 require opened wallet identity before signing, export verified review-only JSON without overwriting.
"""Small optional Tk wallet cabinet; all secrets stay local.

Live balance and broadcast remain unavailable until a verified chain API
exists. The cabinet can create/unlock a spending key and sign review drafts.

Bilingual labels (Ukrainian primary, English secondary) per product direction.
"""
from pathlib import Path
import json


def run(path: Path) -> int:
    import tkinter as tk
    from tkinter import ttk, messagebox, simpledialog, filedialog
    from . import wallet

    root = tk.Tk()
    root.title("BlackChpok Light · Wallet / Гаманець")
    root.minsize(500, 460)

    frame = ttk.Frame(root, padding=18)
    frame.pack(fill="both", expand=True)

    addr = tk.StringVar(value="Не відкрито / Not opened")
    recipient = tk.StringVar()
    amount = tk.StringVar()

    ttk.Label(
        frame,
        text="BlackChpok Light · Гаманець",
        font=("TkDefaultFont", 15, "bold"),
    ).pack(anchor="w")
    ttk.Label(
        frame,
        text="Баланс: недоступний · Консенсус не активовано\n"
             "Balance: unavailable · Consensus not activated",
        justify="left",
    ).pack(anchor="w", pady=(4, 8))

    ttk.Entry(frame, textvariable=addr, state="readonly", width=56).pack(fill="x")

    def open_wallet(create: bool = False) -> None:
        prompt = (
            "Окремий пароль (мінімум 16 символів / min 16 chars):"
            if create
            else "Пароль гаманця / Wallet password:"
        )
        password = simpledialog.askstring("Wallet", prompt, show="*", parent=root)
        if password is None:
            return
        try:
            if create:
                if len(password) < 16:
                    messagebox.showerror(
                        "Wallet",
                        "Пароль має містити щонайменше 16 символів.\n"
                        "Password must be at least 16 characters.",
                        parent=root,
                    )
                    return
                confirm = simpledialog.askstring(
                    "Wallet", "Повторіть пароль / Confirm password:", show="*", parent=root
                )
                if password != confirm:
                    messagebox.showerror(
                        "Wallet",
                        "Паролі не збігаються.\nPasswords do not match.",
                        parent=root,
                    )
                    return
                addr.set(wallet.create(path, password))
                messagebox.showinfo(
                    "Wallet",
                    "Гаманець створено.\n\n"
                    "ОБОВ'ЯЗКОВО зробіть резервну копію зашифрованого файлу ключа\n"
                    "в окреме безпечне місце. Втрата файлу + пароля = втрата коштів.\n\n"
                    "Back up the encrypted key file to a separate safe location.\n"
                    "Loss of file + password = permanent loss of funds.",
                    parent=root,
                )
            else:
                addr.set(wallet.address(wallet.unlock(path, password)))
        except (OSError, ValueError, TypeError, PermissionError) as exc:
            messagebox.showerror(
                "Wallet",
                f"Не вдалося створити або відкрити гаманець.\n"
                f"Could not create or open wallet.\n\n{exc}",
                parent=root,
            )
        finally:
            password = None

    actions = ttk.Frame(frame)
    actions.pack(fill="x", pady=8)
    ttk.Button(actions, text="Створити / Create", command=lambda: open_wallet(True)).pack(
        side="left"
    )
    ttk.Button(actions, text="Відкрити / Open", command=open_wallet).pack(
        side="left", padx=5
    )

    def copy_address() -> None:
        value = addr.get()
        if value.startswith("chpok1"):
            root.clipboard_clear()
            root.clipboard_append(value)
            messagebox.showinfo("Wallet", "Адресу скопійовано / Address copied.", parent=root)

    ttk.Button(actions, text="Копіювати адресу / Copy", command=copy_address).pack(
        side="left"
    )

    def backup_or_restore(restore: bool = False) -> None:
        if restore:
            selected = filedialog.askopenfilename(
                parent=root, title="Зашифрована копія / Encrypted backup")
        else:
            selected = filedialog.asksaveasfilename(
                parent=root, title="Резервна копія / Encrypted backup",
                defaultextension=".pem")
        if not selected:
            return
        password = simpledialog.askstring(
            "Wallet", "Пароль гаманця / Wallet password:", show="*", parent=root)
        if password is None:
            return
        try:
            source, destination = (Path(selected), path) if restore else (path, Path(selected))
            expected = addr.get() if addr.get().startswith("chpok1") else None
            identity = wallet.copy_encrypted_wallet(source, destination, password,
                                                     expected_address=expected)
            if restore:
                addr.set(identity)
            messagebox.showinfo("Wallet",
                "Зашифрований ключ збережено / Encrypted key saved.\n" + identity,
                parent=root)
        except (OSError, ValueError, TypeError) as exc:
            messagebox.showerror("Wallet",
                "Копіювання відхилено / Copy refused.\n" + str(exc), parent=root)

    backups = ttk.Frame(frame)
    backups.pack(fill="x", pady=4)
    ttk.Button(backups, text="Резервна копія / Backup",
               command=backup_or_restore).pack(side="left")
    ttk.Button(backups, text="Відновити / Restore",
               command=lambda: backup_or_restore(True)).pack(side="left", padx=5)

    ttk.Label(frame, text="Адреса одержувача / Recipient address").pack(anchor="w", pady=(10, 0))
    ttk.Entry(frame, textvariable=recipient).pack(fill="x")

    ttk.Label(
        frame, text="Сума CHPOK (до 6 знаків після крапки) / Amount (≤ 6 decimals)"
    ).pack(anchor="w", pady=(8, 0))
    ttk.Entry(frame, textvariable=amount).pack(fill="x")

    def review() -> None:
        if not addr.get().startswith("chpok1"):
            messagebox.showerror("Wallet","Спочатку відкрийте гаманець / Open wallet first.",parent=root)
            return
        try:
            units = wallet.parse_amount(amount.get())
        except ValueError:
            messagebox.showerror(
                "Wallet",
                "Неприпустима сума.\nInvalid amount.",
                parent=root,
            )
            return
        if not messagebox.askyesno(
            "Wallet",
            "Підписати лише чернетку? Монети не переказуються.\n\n"
            "Sign review-only draft? Coins will NOT be transferred.",
            parent=root,
        ):
            return
        password = simpledialog.askstring(
            "Wallet", "Пароль гаманця / Wallet password:", show="*", parent=root
        )
        if password is None:
            return
        try:
            key = wallet.unlock(path, password)
            if addr.get().startswith("chpok1") and wallet.address(key) != addr.get():
                raise PermissionError("Wallet identity changed; reopen the wallet.")
            result = wallet.draft(key, recipient.get().strip(), units)
            if not wallet.verify_draft(result):
                raise ValueError("Local draft signature verification failed.")
            dialog = tk.Toplevel(root)
            dialog.title("Підписана чернетка · НЕ транзакція / Signed draft · NOT a transaction")
            output = tk.Text(dialog, width=68, height=18)
            output.pack(fill="both", expand=True)
            output.insert("1.0", json.dumps(result, indent=2, ensure_ascii=False))
            output.configure(state="disabled")

            def save_draft():
                target=filedialog.asksaveasfilename(parent=dialog,defaultextension=".json",
                    filetypes=[("JSON","*.json")],title="Чернетка / Review draft")
                if not target:
                    return
                try:
                    from .file_io import publish_new,read_bytes
                    raw=json.dumps(result,indent=2,ensure_ascii=False).encode("utf-8")
                    if not wallet.verify_draft(result):
                        raise ValueError("Invalid draft")
                    publish_new(Path(target),raw)
                    if read_bytes(Path(target),limit=8192)!=raw:
                        raise ValueError("Draft readback mismatch")
                except (OSError,ValueError,TypeError) as exc:
                    messagebox.showerror("Wallet","Не збережено / Save refused.\n"+str(exc),parent=dialog)
                    return
                messagebox.showinfo("Wallet","Чернетку збережено / Review draft saved.",parent=dialog)

            ttk.Button(dialog,text="Зберегти JSON / Save JSON",command=save_draft).pack(pady=8)
        except (ValueError, OSError, TypeError, PermissionError) as exc:
            messagebox.showerror(
                "Wallet",
                f"Чернетку не підписано.\nDraft not signed.\n\n{exc}",
                parent=root,
            )
        finally:
            password = None

    ttk.Button(
        frame, text="Підписати чернетку переказу / Sign transfer draft", command=review
    ).pack(anchor="w", pady=10)

    ttk.Label(
        frame,
        text=(
            "Реальні перекази заблоковані до перевіреного консенсусу.\n"
            "Real transfers blocked until verified consensus exists.\n"
            "Зберігайте зашифрований файл ключа окремо від пароля."
        ),
        wraplength=480,
        justify="left",
    ).pack(anchor="w")

    root.mainloop()
    return 0
