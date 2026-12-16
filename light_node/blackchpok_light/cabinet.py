# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: LIGHT-03 bind review-only signing to exact sender, recipient and amount across modal callbacks; verified non-overwriting export.
"""Small optional Tk wallet cabinet; all secrets stay local.

Live balance and broadcast remain unavailable until a verified chain API
exists. The cabinet can create/unlock a spending key and sign review drafts.

Bilingual labels (Ukrainian primary, English secondary) per product direction.
"""
from pathlib import Path
from dataclasses import dataclass
import json
import re


@dataclass(frozen=True)
class DraftReview:
    sender: str
    recipient: str
    units: int

    @classmethod
    def capture(cls, snapshot):
        from . import wallet
        sender,recipient,amount=snapshot()
        if (type(sender) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",sender)
                or type(recipient) is not str):
            raise ValueError("Open a wallet and enter a valid recipient.")
        recipient=recipient.strip()
        if not re.fullmatch(r"chpok1[0-9a-f]{38}",recipient) or recipient==sender:
            raise ValueError("Invalid or identical recipient.")
        return cls(sender,recipient,wallet.parse_amount(amount))

    @property
    def amount_text(self):
        return f"{self.units//1_000_000}.{self.units%1_000_000:06d}"


def sign_reviewed_draft(path,*,snapshot,confirm,prompt_password):
    """Local UI boundary: pin the exact intent before opening modal dialogs."""
    from . import wallet
    reviewed=DraftReview.capture(snapshot)
    if confirm(reviewed) is not True:
        return None
    if DraftReview.capture(snapshot)!=reviewed:
        raise PermissionError("Draft changed during confirmation; review again.")
    password=prompt_password()
    if password is None:
        return None
    try:
        if DraftReview.capture(snapshot)!=reviewed:
            raise PermissionError("Draft changed during password prompt; review again.")
        key=wallet.unlock(path,password)
        if wallet.address(key)!=reviewed.sender:
            raise PermissionError("Wallet identity changed; reopen the wallet.")
        result=wallet.draft(key,reviewed.recipient,reviewed.units)
        if (not wallet.verify_draft(result) or result["sender"]!=reviewed.sender
                or result["recipient"]!=reviewed.recipient
                or result["amount_micro_chpok"]!=reviewed.units):
            raise ValueError("Local draft verification failed.")
        return result
    finally:
        password=None


def sign_reviewed_reward(path,service_path,challenge,*,snapshot,confirm,prompt_password):
    """Sign only a pinned offline challenge with the opened wallet and service."""
    from . import reward_binding as rb, wallet, transport
    expected=rb.validate_challenge(challenge)
    if snapshot()!=expected["wallet_address"]:
        raise PermissionError("Open the exact reward wallet first.")
    service_key=transport.load_key(service_path)
    if transport.public_hex(service_key)!=expected["service_public"]:
        raise PermissionError("Service identity mismatch.")
    if confirm(dict(expected)) is not True:
        return None
    if snapshot()!=expected["wallet_address"]:
        raise PermissionError("Wallet changed during confirmation.")
    password=prompt_password()
    if password is None:
        return None
    try:
        if snapshot()!=expected["wallet_address"]:
            raise PermissionError("Wallet changed during password prompt.")
        spending=wallet.unlock(path,password)
        if wallet.address(spending)!=expected["wallet_address"]:
            raise PermissionError("Wallet identity changed.")
        service_key=transport.load_key(service_path)
        proof=rb.sign_binding(expected,service_key,spending)
        if not rb.verify_binding(proof,expected_challenge=expected,
                                 finalized_minute=expected["valid_from_minute"]):
            raise PermissionError("Reward review signature invalid.")
        return proof
    finally:
        password=None


def run(path: Path,*,service_path=None,parent=None,auto_create=False):
    import tkinter as tk
    from tkinter import ttk, messagebox, simpledialog, filedialog
    from . import wallet

    root = tk.Tk() if parent is None else tk.Toplevel(parent)
    root.title("BlackChpok Light · Wallet / Гаманець")
    root.minsize(540, 520)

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

    def show_service():
        from . import transport
        try:
            public=transport.public_hex(transport.load_key(service_path))
            root.clipboard_clear()
            root.clipboard_append(public)
            messagebox.showinfo("Light Node",
                "Службовий публічний ключ скопійовано / Service public key copied.\n"+public,
                parent=root)
        except (OSError,ValueError,TypeError):
            messagebox.showerror("Light Node",
                "Спочатку запустіть ноду / Start the node first.",parent=root)

    def review_reward():
        from . import reward_binding as rb
        from .file_io import read_bytes,publish_new
        selected=filedialog.askopenfilename(parent=root,title="Запит винагороди / Reward challenge",
                                            filetypes=[("JSON","*.json")])
        if not selected:
            return
        try:
            expected=rb.validate_challenge(rb.decode(read_bytes(Path(selected),limit=8192)))
            def confirm(value):
                return messagebox.askyesno("Reward review",
                    "Лише офлайн-перевірка. Нарахування вимкнено.\n"
                    "Offline review only. Rewards are disabled.\n\n"
                    f"Гаманець / Wallet: {value['wallet_address']}\n\n"
                    f"Нода / Service: {value['service_public']}\n\n"
                    f"Мережа / Network: {value['network']}\n"
                    f"Хвилини / Minutes: {value['valid_from_minute']}–{value['valid_until_minute']} (exclusive)\n"
                    f"Запит / Nonce: {value['nonce']}",
                    default=messagebox.NO,parent=root)
            result=sign_reviewed_reward(path,service_path,expected,snapshot=addr.get,
                confirm=confirm,prompt_password=lambda:simpledialog.askstring(
                    "Wallet","Пароль гаманця / Wallet password:",show="*",parent=root))
            if result is None:
                return
            target=filedialog.asksaveasfilename(parent=root,defaultextension=".json",
                filetypes=[("JSON","*.json")],title="Доказ / Reward review proof")
            if not target:
                return
            if addr.get()!=expected["wallet_address"]:
                raise PermissionError("Wallet changed before export.")
            publish_new(Path(target),rb.canonical(result))
            messagebox.showinfo("Reward review",
                "Доказ збережено. Монети не нараховано.\nProof saved. No rewards issued.",parent=root)
        except (OSError,ValueError,TypeError,RecursionError):
            messagebox.showerror("Reward review",
                "Перевірку відхилено / Reward review refused.",parent=root)

    rewards=ttk.Frame(frame)
    rewards.pack(fill="x",pady=4)
    ttk.Button(rewards,text="ID ноди / Service ID",command=show_service).pack(side="left")
    ttk.Button(rewards,text="Адреса винагороди / Reward address",
               command=review_reward).pack(side="left",padx=5)

    ttk.Label(frame, text="Адреса одержувача / Recipient address").pack(anchor="w", pady=(10, 0))
    ttk.Entry(frame, textvariable=recipient).pack(fill="x")

    ttk.Label(
        frame, text="Сума CHPOK (до 6 знаків після крапки) / Amount (≤ 6 decimals)"
    ).pack(anchor="w", pady=(8, 0))
    ttk.Entry(frame, textvariable=amount).pack(fill="x")

    def review() -> None:
        def confirm(reviewed):
            return messagebox.askyesno(
                "Wallet",
                "Підписати лише чернетку? Монети не переказуються.\n"
                "Sign review-only draft? Coins will NOT be transferred.\n\n"
                f"Відправник / Sender:\n{reviewed.sender}\n\n"
                f"Одержувач / Recipient:\n{reviewed.recipient}\n\n"
                f"Сума / Amount: {reviewed.amount_text} CHPOK",
                parent=root,default=messagebox.NO,
            )

        try:
            result=sign_reviewed_draft(path,
                snapshot=lambda:(addr.get(),recipient.get(),amount.get()),
                confirm=confirm,
                prompt_password=lambda:simpledialog.askstring(
                    "Wallet","Пароль гаманця / Wallet password:",show="*",parent=root))
            if result is None:
                return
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

    if auto_create:
        def first_setup():
            try:
                path.lstat()
            except FileNotFoundError:
                if messagebox.askyesno("Wallet",
                    "Створити захищений гаманець CHPOK? / Create an encrypted CHPOK wallet?",
                    parent=root,default=messagebox.NO):
                    open_wallet(True)
        root.after(0,first_setup)
    if parent is not None:
        return root
    root.mainloop()
    return 0
