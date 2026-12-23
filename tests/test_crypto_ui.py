"""Presentation-only contracts; no node, wallet or network is created."""
import unittest
from unittest.mock import ANY, Mock, patch
from types import SimpleNamespace
from blackchpok_ide import wallet_dialog
from blackchpok_ide import crypto_ui, theme


class CryptoUITests(unittest.TestCase):
    def test_local_transfer_receipt_survives_relay_scheduling_failure(self):
        ui = SimpleNamespace(master=SimpleNamespace(swarm_p2p=Mock()),
                             _refresh_live_views=Mock())
        block = SimpleNamespace(index=7, block_hash="a" * 64)
        with patch.object(wallet_dialog.threading, "Thread", side_effect=RuntimeError("offline")), \
                patch.object(wallet_dialog.messagebox, "showinfo") as info:
            wallet_dialog.WalletCabinetDialog._show_local_transfer_receipt(ui, block, parent=ui)
        ui.master.swarm_p2p.broadcast_block.assert_not_called()
        ui._refresh_live_views.assert_called_once_with(force=True)
        info.assert_called_once()
        receipt = info.call_args.args[1]
        self.assertIn(block.block_hash, receipt)
        self.assertIn("Network finality not verified", receipt)
        self.assertIn("Do not resend the payment", receipt)

    def test_striping_preserves_semantic_tags(self):
        tags = {"a": ("sender", "tx_in"), "b": ("recipient", "tx_out", "crypto_even")}
        tree = Mock()
        tree.get_children.return_value = ("a", "b")
        def item(iid, option=None, **kw):
            if kw:
                tags[iid] = kw["tags"]
            return tags[iid]
        tree.item.side_effect = item
        crypto_ui.stripe_rows(tree)
        crypto_ui.stripe_rows(tree)
        self.assertEqual(tags["a"], ("sender", "tx_in", "crypto_even"))
        self.assertEqual(tags["b"], ("recipient", "tx_out", "crypto_odd"))

    def test_ledger_addresses_use_full_metadata_not_truncated_cells(self):
        sender = "chpok1" + "a" * 48
        recipient = "chpok1" + "b" * 48
        values = (1, "date", "transfer", sender[:10] + "..", recipient[:10] + "..",
                  "1.0", "hash")
        tags = (sender, recipient, "reason", "tx_out", "crypto_even")
        self.assertEqual(crypto_ui.ledger_addresses(values, tags), (sender, recipient))
        self.assertEqual(crypto_ui.ledger_addresses(values, ()), ("", ""))

    def test_wallet_page_keeps_overflow_and_existing_fields_accessible(self):
        import tkinter as tk
        from tkinter import ttk
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        root.geometry("680x480")
        notebook = ttk.Notebook(root)
        notebook.pack(fill="both", expand=True)
        page = crypto_ui.ScrollablePage(notebook)
        notebook.add(page, text="Wallet")
        other = ttk.Frame(notebook)
        notebook.add(other, text="Other")
        large = tk.Frame(page.inner, width=1200, height=1200)
        large.pack()
        large.pack_propagate(False)
        entry = tk.Entry(large)
        entry.pack()
        entry.insert(0, "draft")
        root.update()
        page.sync_scrollregion()
        root.update()
        page.canvas.xview_moveto(1)
        page.canvas.yview_moveto(1)
        self.assertAlmostEqual(page.canvas.xview()[1], 1.0)
        self.assertAlmostEqual(page.canvas.yview()[1], 1.0)
        self.assertTrue(page.horizontal.winfo_ismapped())
        self.assertTrue(page.scroll.winfo_ismapped())
        notebook.select(other)
        notebook.select(page)
        root.update()
        self.assertEqual(entry.get(), "draft")

    def test_header_cards_and_table_construct_without_wallet(self):
        import tkinter as tk
        from tkinter import ttk
        try:
            root = tk.Tk()
        except tk.TclError as exc:
            self.skipTest(f"Tk display unavailable: {exc}")
        self.addCleanup(root.destroy)
        root.withdraw()
        old = theme.current_mode()
        self.addCleanup(theme.set_mode, old)
        for mode in ("dark", "light"):
            theme.set_mode(mode)
            host = tk.Frame(root)
            labels, right = crypto_ui.window_header(host, "Network", "Telemetry", "network")
            badge = crypto_ui.status_pill(right, "OFFLINE")
            card, value = crypto_ui.metric_card(host, title="Height", value="3", icon="database")
            value.configure(text="4")
            self.assertEqual(value.cget("text"), "4")
            self.assertEqual(card.cget("background"), theme.BG_CARD)
            self.assertEqual(badge.cget("foreground"), theme.FG_DIM)
            self.assertTrue(labels.winfo_exists())
            tree = ttk.Treeview(host, columns=("value",))
            crypto_ui.configure_table(tree)
            tree.insert("", "end", values=("1",), tags=("tx_in",))
            crypto_ui.stripe_rows(tree)
            self.assertEqual(tree.cget("style"), "Crypto.Treeview")
            host.destroy()


class BackupDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain.is_2fa_confirmed.return_value = True
        self.chain.prepare_encrypted_key_backup.return_value = {"wallet": "SYNCED"}
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                                  _owner_access_allowed=lambda: False)
        for name in ("messagebox", "simpledialog", "ask_2fa_numpad_dialog", "ask_generated_recovery_phrase"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.messagebox.askyesno.return_value = True
        self.ask_2fa_numpad_dialog.return_value = "123456"
        self.password = "synthetic recovery phrase 42"
        self.ask_generated_recovery_phrase.return_value = self.password

    def invoke(self):
        wallet_dialog.WalletCabinetDialog._prepare_encrypted_backup(self.ui)

    def test_member_backup_calls_core_once_without_owner_prompt(self):
        self.invoke()
        self.chain.prepare_encrypted_key_backup.assert_called_once_with(
            self.password, consent=True, include_owner=False, totp_code="123456", new_revision=True)
        self.messagebox.askyesno.assert_called_once()
        self.ask_generated_recovery_phrase.assert_called_once_with(self.ui, "MEMBER")
        self.messagebox.showinfo.assert_called_once()

    def test_cancel_and_missing_2fa_do_not_stage(self):
        self.messagebox.askyesno.return_value = False
        self.invoke()
        self.messagebox.askyesno.return_value = True
        self.ask_2fa_numpad_dialog.return_value = "REBIND_NEEDED"
        self.invoke()
        self.chain.prepare_encrypted_key_backup.assert_not_called()
        self.simpledialog.askstring.assert_not_called()

    def test_cancelled_phrase_confirmation_does_not_stage(self):
        self.ask_generated_recovery_phrase.return_value = None
        self.invoke()
        self.chain.prepare_encrypted_key_backup.assert_not_called()

    def test_owner_backup_requires_explicit_owner_choice(self):
        self.ui._owner_access_allowed = lambda: True
        self.chain.prepare_encrypted_key_backup.return_value = {"wallet": "SYNCED", "owner": "SYNCED"}
        owner = "independent synthetic owner phrase"
        self.ask_generated_recovery_phrase.side_effect = [self.password, owner]
        self.invoke()
        self.assertEqual(self.messagebox.askyesno.call_count, 2)
        self.chain.prepare_encrypted_key_backup.assert_called_once_with(
            self.password, consent=True, include_owner=True, totp_code="123456", new_revision=True,
            owner_recovery_passphrase=owner)

    def test_owner_cannot_reuse_wallet_phrase(self):
        self.ui._owner_access_allowed = lambda: True
        self.ask_generated_recovery_phrase.side_effect = [self.password, self.password]
        self.invoke()
        self.chain.prepare_encrypted_key_backup.assert_not_called()

    def test_error_does_not_display_provider_exception(self):
        self.chain.prepare_encrypted_key_backup.side_effect = RuntimeError("synthetic-sensitive-error")
        self.invoke()
        self.messagebox.showinfo.assert_not_called()
        self.assertNotIn("synthetic-sensitive-error", str(self.messagebox.showwarning.call_args))

    def test_owner_cancellation_never_creates_partial_backup(self):
        self.ui._owner_access_allowed = lambda: True
        self.ask_generated_recovery_phrase.side_effect = [self.password, None]
        self.invoke()
        self.chain.prepare_encrypted_key_backup.assert_not_called()
        self.ask_2fa_numpad_dialog.assert_not_called()

    def test_fresh_2fa_is_requested_after_both_phrases(self):
        self.ui._owner_access_allowed = lambda: True
        events = []
        def phrase(parent, role):
            events.append(role)
            return self.password if role == "MEMBER" else "independent synthetic owner phrase"
        def totp(*args):
            events.append("2FA")
            return "123456"
        self.ask_generated_recovery_phrase.side_effect = phrase
        self.ask_2fa_numpad_dialog.side_effect = totp
        self.invoke()
        self.assertEqual(events, ["MEMBER", "OWNER", "2FA"])
        self.chain.prepare_encrypted_key_backup.assert_called_once()


class HistoricalReviewDialogTests(unittest.TestCase):
    def test_review_dialog_pins_only_after_separate_consent(self):
        from blackchpok_ide import ledger_migration as migration
        chain = Mock()
        chain.blocks = []
        chain._read_wallet_data.return_value = {}
        chain.is_2fa_confirmed.return_value = False
        ui = SimpleNamespace(node=SimpleNamespace(chain=chain),
                             _require_owner_access=Mock(return_value=True),
                             _show_copyable_sim_dialog=Mock())
        receipt = {"activation_authorized": False}
        for save in (False, True):
            with patch.object(wallet_dialog, "messagebox") as messages, patch.object(
                    wallet_dialog, "ask_owner_credentials", return_value=("b"*32, "c"*64, "synthetic phrase")), patch.object(
                    migration, "prepare_live_review", return_value=("a"*64, {})), patch.object(
                    migration, "sign_live_review", return_value=receipt), patch.object(
                    migration, "persist_live_review") as persist:
                messages.askyesno.side_effect = [True, save]
                wallet_dialog.WalletCabinetDialog._sign_historical_state_review(ui)
                if save:
                    persist.assert_called_once_with(chain, receipt, consent=True)
                else:
                    persist.assert_not_called()
                self.assertIn("НЕ активація", str(ui._show_copyable_sim_dialog.call_args))

    def test_readiness_denied_owner_does_not_read_wallet(self):
        from blackchpok_ide import ledger_migration as migration
        ui = SimpleNamespace(node=SimpleNamespace(chain=Mock()),
                             _require_owner_access=Mock(return_value=False),
                             _show_copyable_sim_dialog=Mock())
        with patch.object(migration, "live_migration_readiness") as ready:
            wallet_dialog.WalletCabinetDialog._show_migration_readiness(ui)
            ready.assert_not_called()
        ui._show_copyable_sim_dialog.assert_not_called()


    def test_archive_export_requires_consent_and_owner_recheck(self):
        from blackchpok_ide import ledger_review_bundle as bundle
        from pathlib import Path
        ui = SimpleNamespace(node=SimpleNamespace(chain=Mock()),
                             _require_owner_access=Mock(return_value=True))
        with patch.object(wallet_dialog, "messagebox") as messages, patch.object(
                wallet_dialog, "filedialog") as files, patch.object(
                bundle, "export_pinned_review") as export:
            messages.askyesno.return_value = False
            wallet_dialog.WalletCabinetDialog._export_signed_history(ui)
            files.askdirectory.assert_not_called()
            export.assert_not_called()
            messages.askyesno.return_value = True
            files.askdirectory.return_value = "private-folder"
            ui._require_owner_access.side_effect = [True, False]
            wallet_dialog.WalletCabinetDialog._export_signed_history(ui)
            export.assert_not_called()
            ui._require_owner_access.side_effect = None
            wallet_dialog.WalletCabinetDialog._export_signed_history(ui)
            export.assert_called_once_with(ui.node.chain, Path("private-folder"), consent=True)

    def test_archive_inspection_never_imports_live_history(self):
        from blackchpok_ide import ledger_review_bundle as bundle
        from pathlib import Path
        ui = SimpleNamespace(node=SimpleNamespace(chain=Mock()),
                             _require_owner_access=Mock(return_value=True),
                             _show_copyable_sim_dialog=Mock())
        with patch.object(wallet_dialog, "filedialog") as files, patch.object(
                bundle, "inspect_bundle", return_value={"status": "VERIFIED_REVIEW_ONLY",
                                                        "activation_authorized": False}) as inspect:
            files.askopenfilename.return_value = "fixture.chpok-review.json"
            wallet_dialog.WalletCabinetDialog._inspect_signed_history(ui)
            inspect.assert_called_once_with(Path("fixture.chpok-review.json"))
            ui._show_copyable_sim_dialog.assert_called_once()
            ui.node.chain._save_chain.assert_not_called()


    def test_transition_preview_requires_owner_and_is_read_only(self):
        from blackchpok_ide import ledger_transition as transition
        ui = SimpleNamespace(node=SimpleNamespace(chain=Mock()),
                             _require_owner_access=Mock(return_value=False),
                             _show_copyable_sim_dialog=Mock())
        with patch.object(transition, "prepare_live_transition_review",
                return_value=("a"*64, {"activation_authorized": False})) as preview:
            wallet_dialog.WalletCabinetDialog._preview_dual_signed_transition(ui)
            preview.assert_not_called()
            ui._require_owner_access.return_value = True
            wallet_dialog.WalletCabinetDialog._preview_dual_signed_transition(ui)
            preview.assert_called_once_with(ui.node.chain)
            ui._show_copyable_sim_dialog.assert_called_once()
            ui.node.chain._save_chain.assert_not_called()


class OwnerOperationDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain.is_2fa_confirmed.return_value = True
        self.chain.get_onchain_2fa_commitment.return_value = ""
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                                  _require_owner_access=Mock(return_value=True))
        for name in ("messagebox", "simpledialog", "ask_2fa_numpad_dialog", "ask_owner_credentials"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.messagebox.askyesnocancel.return_value = True
        self.ask_2fa_numpad_dialog.return_value = "123456"
        self.revision = "a" * 32
        self.digest = "b" * 64
        self.phrase = "synthetic independent owner phrase"
        self.ask_owner_credentials.return_value = (self.revision, self.digest, self.phrase)

    def invoke(self, operation="mint", **params):
        return wallet_dialog.WalletCabinetDialog._execute_owner_action(
            self.ui, operation, **params)

    def test_encrypted_owner_operations_forward_only_selected_credentials(self):
        for operation, method, params in (
                ("mint", self.chain.owner_mint_tokens, {"recipient": "fixture", "amount": 1}),
                ("governance", self.chain.owner_update_economics, {"worker_pct": 90}),
                ("transfer", self.chain.transfer, {"recipient": "fixture", "amount": 2})):
            self.ask_owner_credentials.return_value = (self.revision, self.digest, self.phrase)
            self.assertIs(self.invoke(operation, **params), method.return_value)
            extra = {"owner_treasury": True} if operation == "transfer" else {}
            method.assert_called_once_with(**params, **extra, totp_code="123456",
                encrypted_owner=(self.revision, self.digest, self.phrase))

    def test_explicit_legacy_choice_does_not_prompt_for_owner_phrase(self):
        self.messagebox.askyesnocancel.return_value = False
        self.invoke(amount=1)
        self.chain.owner_mint_tokens.assert_called_once_with(amount=1, totp_code="123456")
        self.ask_owner_credentials.assert_not_called()

    def test_cancelled_owner_operation_never_invokes_core(self):
        self.messagebox.askyesnocancel.return_value = None
        self.assertIsNone(self.invoke())
        self.messagebox.askyesnocancel.return_value = True
        self.ask_owner_credentials.return_value = None
        self.assertIsNone(self.invoke())
        self.chain.owner_mint_tokens.assert_not_called()

    def test_owner_rebind_and_invalid_checkpoint_do_not_execute(self):
        self.ask_2fa_numpad_dialog.return_value = "REBIND_NEEDED"
        self.assertIsNone(self.invoke())
        self.ask_owner_credentials.assert_not_called()
        self.ask_2fa_numpad_dialog.return_value = "123456"
        self.ask_owner_credentials.return_value = None
        self.assertIsNone(self.invoke())
        self.chain.owner_mint_tokens.assert_not_called()

    def test_owner_backend_failure_never_retries_or_displays_secret(self):
        self.chain.owner_mint_tokens.side_effect = RuntimeError(self.phrase)
        self.assertIsNone(self.invoke(amount=1))
        self.chain.owner_mint_tokens.assert_called_once()
        self.assertNotIn(self.phrase, str(self.messagebox.showerror.call_args))

    def test_owner_access_revoked_after_prompt_aborts_operation(self):
        self.ui._require_owner_access.side_effect = [True, False]
        self.assertIsNone(self.invoke())
        self.chain.owner_mint_tokens.assert_not_called()


    def test_encrypted_session_forces_encrypted_operation_without_legacy_choice(self):
        self.ui._encrypted_owner_session = (self.revision, self.digest, "proof")
        self.ask_owner_credentials.return_value = (self.revision, self.digest, self.phrase)
        self.invoke(amount=1)
        self.messagebox.askyesnocancel.assert_not_called()
        self.chain.owner_mint_tokens.assert_called_once_with(amount=1, totp_code="123456",
            encrypted_owner=(self.revision, self.digest, self.phrase))

    def test_invalid_encrypted_session_never_falls_back_to_legacy_role(self):
        self.ui._encrypted_owner_session = (self.revision, self.digest, "proof")
        self.chain.encrypted_owner_session_valid.return_value = False
        self.chain.is_owner.return_value = True
        self.assertFalse(wallet_dialog.WalletCabinetDialog._owner_access_allowed(self.ui))
        self.chain.is_owner.assert_not_called()

    def test_explicit_encrypted_owner_login_requests_proof(self):
        self.ask_owner_credentials.return_value = (self.revision, self.digest, self.phrase)
        self.ui._sync_owner_access = Mock()
        wallet_dialog.WalletCabinetDialog._unlock_encrypted_owner(self.ui)
        self.chain.authorize_encrypted_owner_session.assert_called_once_with(
            self.revision, self.digest, self.phrase, consent=True, totp_code="123456")
        self.assertIs(self.ui._encrypted_owner_session,
                      self.chain.authorize_encrypted_owner_session.return_value)


class WalletEnrollmentDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain.is_2fa_confirmed.return_value = True
        self.chain.enroll_encrypted_wallet_device.return_value = "DEVICE_ENROLLED"
        self.chain.verify_encrypted_wallet_startup.return_value = "ENCRYPTED_STARTUP_VERIFIED"
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain))
        for name in ("messagebox", "simpledialog", "ask_2fa_numpad_dialog"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.messagebox.askyesno.return_value = True
        self.revision = "a"*32
        self.phrase = "synthetic wallet recovery phrase"
        self.simpledialog.askstring.return_value = self.revision
        p = patch.object(wallet_dialog, "ask_history_recovery_phrase", return_value=self.phrase)
        self.recovery_prompt = p.start()
        self.addCleanup(p.stop)
        self.ask_2fa_numpad_dialog.return_value = "123456"

    def invoke(self):
        wallet_dialog.WalletCabinetDialog._enroll_encrypted_wallet_device(self.ui)

    def test_enrollment_verifies_automatic_open(self):
        self.invoke()
        self.recovery_prompt.assert_called_once_with(self.ui, ANY, role="MEMBER")
        self.chain.enroll_encrypted_wallet_device.assert_called_once_with(
            self.revision, self.phrase, consent=True, totp_code="123456")
        self.chain.verify_encrypted_wallet_startup.assert_called_once_with()
        self.messagebox.showinfo.assert_called_once()

    def test_enrollment_cancel_and_rebind_abort(self):
        self.messagebox.askyesno.return_value = False
        self.invoke()
        self.messagebox.askyesno.return_value = True
        self.ask_2fa_numpad_dialog.return_value = "REBIND_NEEDED"
        self.invoke()
        self.chain.enroll_encrypted_wallet_device.assert_not_called()

    def test_member_recovery_cancel_does_not_enroll_or_request_2fa(self):
        self.recovery_prompt.return_value = None
        self.invoke()
        self.chain.enroll_encrypted_wallet_device.assert_not_called()
        self.ask_2fa_numpad_dialog.assert_not_called()
        self.messagebox.showinfo.assert_not_called()

    def test_enrollment_failure_never_claims_success_or_discloses_phrase(self):
        self.chain.verify_encrypted_wallet_startup.side_effect = RuntimeError(self.phrase)
        self.invoke()
        self.messagebox.showinfo.assert_not_called()
        self.assertNotIn(self.phrase, str(self.messagebox.showwarning.call_args))


class WalletWindowAuthorizationTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain.address = "fixture-wallet"
        self.chain._encrypted_wallet_mode = False
        self.chain.is_2fa_confirmed.return_value = True
        self.chain.get_onchain_2fa_commitment.return_value = ""
        self.chain.has_recoverable_2fa_secret.return_value = True
        self.chain.get_2fa_settings.return_value = {"auto_lock_minutes": 2}
        self.parent = SimpleNamespace()
        self.prompt = patch.object(wallet_dialog, "ask_2fa_numpad_dialog", return_value="123456")
        self.ask = self.prompt.start()
        self.addCleanup(self.prompt.stop)
        self.msg = patch.object(wallet_dialog, "messagebox")
        self.msg.start()
        self.addCleanup(self.msg.stop)

    def authorize(self):
        return wallet_dialog.authorize_wallet_window(self.parent, self.chain, "Test")

    def test_bound_missing_secret_never_opens_window(self):
        self.chain.has_recoverable_2fa_secret.return_value = False
        self.assertFalse(self.authorize())
        self.ask.assert_not_called()

    def test_cancel_rebind_and_invalid_code_never_authorize(self):
        for result in ("", "REBIND_NEEDED", "123"):
            self.ask.return_value = result
            self.assertFalse(self.authorize())
        self.assertFalse(hasattr(self.parent, "_chpok_2fa_verified_until"))

    def test_cached_verification_is_scoped_to_wallet(self):
        self.assertTrue(self.authorize())
        self.assertTrue(self.authorize())
        self.ask.assert_called_once()
        self.chain.address = "another-fixture-wallet"
        self.assertTrue(self.authorize())
        self.assertEqual(self.ask.call_count, 2)

    def test_cached_login_is_invalidated_by_binding_change(self):
        self.assertTrue(self.authorize())
        self.chain.get_onchain_2fa_commitment.return_value = "new-binding"
        self.assertTrue(self.authorize())
        self.assertEqual(self.ask.call_count, 2)

    def test_encrypted_mode_does_not_reuse_cached_login(self):
        self.chain._encrypted_wallet_mode = True
        self.assertTrue(self.authorize())
        self.assertTrue(self.authorize())
        self.assertEqual(self.ask.call_count, 2)

    def test_disabled_auto_lock_does_not_skip_initial_2fa(self):
        self.chain.get_2fa_settings.return_value = {"auto_lock_minutes": 0}
        self.assertTrue(self.authorize())
        self.ask.assert_called_once()

    def test_personal_cabinet_opt_out_clears_cached_authentication(self):
        self.assertTrue(self.authorize())
        self.assertTrue(wallet_dialog.authorize_wallet_window(
            self.parent, self.chain, "Test", skip_cabinet_lock=True))
        self.assertEqual(self.parent._chpok_2fa_verified_until, 0.0)
        self.ask.assert_called_once()
        self.assertTrue(self.authorize())
        self.assertEqual(self.ask.call_count, 2)

    def test_explicit_device_cabinet_preference_invalidates_cached_confirmation(self):
        self.parent._chpok_2fa_verified_until = float("inf")
        self.chain.has_recoverable_2fa_secret.return_value = False
        self.assertTrue(wallet_dialog.authorize_wallet_window(
            self.parent, self.chain, "Test", skip_cabinet_lock=True))
        self.ask.assert_not_called()
        self.assertEqual(self.parent._chpok_2fa_verified_until, 0.0)
        self.assertFalse(self.authorize())

    def test_ledger_binding_requires_authentication_even_if_local_flag_missing(self):
        self.chain.is_2fa_confirmed.return_value = False
        self.chain.get_onchain_2fa_commitment.return_value = "fixture-binding"
        self.assertTrue(self.authorize())
        self.ask.assert_called_once()

    def test_unavailable_wallet_backend_denies_before_prompt(self):
        self.chain.is_2fa_confirmed.side_effect = PermissionError("fixture")
        self.assertFalse(self.authorize())
        self.ask.assert_not_called()


class EncryptedCredentialDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain._encrypted_wallet_mode = True
        self.chain._read_wallet_data.return_value = {"auth_salt": "fixture", "auth_verifier": "fixture",
                                                    "totp_secret_enc": "fixture"}
        self.chain.is_2fa_confirmed.return_value = True
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain), master=SimpleNamespace())
        for name in ("messagebox", "simpledialog"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.messagebox.askyesno.return_value = True

    def test_password_dialog_routes_to_authorized_rotation(self):
        pw = "synthetic new master password"
        self.simpledialog.askstring.side_effect = ["old", "1234", "vault", pw, "5678", pw, "5678", "123456"]
        wallet_dialog.WalletCabinetDialog._change_encrypted_wallet_credentials(self.ui)
        self.chain.rotate_encrypted_wallet_password.assert_called_once_with(
            current_password="old", current_pin="1234", new_password=pw, new_pin="5678",
            vault_pin="vault", totp_code="123456", consent=True)
        self.messagebox.showinfo.assert_called_once()

    def test_authenticator_dialog_routes_to_rewrap_not_rebind(self):
        phrase = "independent synthetic new phrase"
        self.simpledialog.askstring.side_effect = ["old", "1234", "vault", phrase, phrase, "123456"]
        wallet_dialog.WalletCabinetDialog._change_encrypted_wallet_credentials(self.ui, authenticator=True)
        self.chain.rotate_encrypted_authenticator_protection.assert_called_once_with(
            current_password="old", current_pin="1234", current_vault_pin="vault",
            new_vault_phrase=phrase, totp_code="123456", consent=True)
        self.chain.confirm_2fa_binding.assert_not_called()

    def test_credential_dialog_cancel_does_not_write(self):
        self.simpledialog.askstring.side_effect = [None]
        wallet_dialog.WalletCabinetDialog._change_encrypted_wallet_credentials(self.ui)
        self.chain.rotate_encrypted_wallet_password.assert_not_called()
        self.messagebox.showinfo.assert_not_called()


class EncryptedRepairDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain.repair_encrypted_wallet_storage.return_value = "ENCRYPTED_WALLET_REPAIRED"
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                                  master=SimpleNamespace(), _on_close=Mock())
        self.msg = patch.object(wallet_dialog, "messagebox")
        self.messagebox = self.msg.start()
        self.addCleanup(self.msg.stop)
        self.messagebox.askyesno.return_value = True

    def test_repair_requires_consent_and_closes_old_cabinet(self):
        self.messagebox.askyesno.return_value = False
        wallet_dialog.WalletCabinetDialog._repair_active_encrypted_wallet(self.ui)
        self.chain.repair_encrypted_wallet_storage.assert_not_called()
        self.messagebox.askyesno.return_value = True
        wallet_dialog.WalletCabinetDialog._repair_active_encrypted_wallet(self.ui)
        self.chain.repair_encrypted_wallet_storage.assert_called_once_with(consent=True)
        self.ui._on_close.assert_called_once()
        self.assertEqual(self.ui.master._chpok_2fa_verified_until, 0.0)

    def test_repair_error_never_claims_success(self):
        self.chain.repair_encrypted_wallet_storage.side_effect = PermissionError("synthetic secret")
        wallet_dialog.WalletCabinetDialog._repair_active_encrypted_wallet(self.ui)
        self.messagebox.showinfo.assert_not_called()
        self.ui._on_close.assert_not_called()
        self.assertNotIn("synthetic secret", str(self.messagebox.showwarning.call_args))

    def test_configured_recovery_offer_only_repairs_selected_wallet(self):
        from blackchpok_ide import device_key_store
        with patch.object(device_key_store, "load_startup_selection", return_value=None), patch.object(
                device_key_store, "repair_configured_wallet") as repair:
            self.assertFalse(wallet_dialog.offer_configured_wallet_repair(self.ui))
            repair.assert_not_called()
        with patch.object(device_key_store, "load_startup_selection", return_value="fixture"), patch.object(
                device_key_store, "load_startup_policy", return_value=("fixture", None)), patch.object(
                device_key_store, "repair_configured_wallet") as repair, patch.object(
                wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value="fixture-cloud"):
            self.assertTrue(wallet_dialog.offer_configured_wallet_repair(self.ui))
            repair.assert_called_once()
            self.assertEqual(repair.call_args.kwargs, {"consent": True})


class MemberActivationDialogTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock()
        self.chain._owner_migration_evidence.return_value = False
        self.chain._read_wallet_data.return_value = {"auth_salt": "fixture"}
        self.chain.is_2fa_confirmed.return_value = True
        self.chain.prepare_encrypted_startup.return_value = "ENCRYPTED_STARTUP_SELECTED_RESTART_REQUIRED"
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain, stop=Mock()),
                                  master=SimpleNamespace(swarm_p2p=Mock()), _on_close=Mock())
        for name in ("messagebox", "simpledialog", "ask_2fa_numpad_dialog", "ask_owner_credentials"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        p = patch.object(wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value="fixture-cloud")
        p.start()
        self.addCleanup(p.stop)
        self.messagebox.askyesno.return_value = True
        self.simpledialog.askstring.side_effect = ["old password", "1234"]
        self.ask_2fa_numpad_dialog.return_value = "123456"

    def invoke(self):
        wallet_dialog.WalletCabinetDialog._activate_member_encrypted_startup(self.ui)

    def test_member_activation_authenticates_and_stops_legacy_services(self):
        self.invoke()
        self.chain.prepare_encrypted_startup.assert_called_once_with(
            consent=True, current_password="old password", current_pin="1234", totp_code="123456")
        self.ui.node.stop.assert_called_once()
        self.ui.master.swarm_p2p.stop.assert_called_once()
        self.ui._on_close.assert_called_once()

    def test_member_activation_does_not_silently_demote_owner(self):
        self.chain._owner_migration_evidence.return_value = True
        self.invoke()
        self.chain.prepare_encrypted_startup.assert_not_called()
        self.messagebox.showinfo.assert_not_called()

    def test_member_activation_rebind_and_cancel_abort(self):
        self.messagebox.askyesno.return_value = False
        self.invoke()
        self.messagebox.askyesno.return_value = True
        self.ask_2fa_numpad_dialog.return_value = "REBIND_NEEDED"
        self.invoke()
        self.chain.prepare_encrypted_startup.assert_not_called()


class OwnerActivationDialogTests(MemberActivationDialogTests):
    # Inherited tests continue to cover the separate member-only action.
    def test_owner_activation_forwards_independent_credentials(self):
        self.chain._owner_migration_evidence.return_value = True
        self.chain.is_owner.return_value = True
        self.ui._require_owner_access = Mock(return_value=True)
        revision, digest, phrase = "a"*32, "b"*64, "synthetic independent owner phrase"
        self.ask_owner_credentials.return_value = (revision, digest, phrase)
        self.simpledialog.askstring.side_effect = ["old password", "1234"]
        wallet_dialog.WalletCabinetDialog._activate_owner_encrypted_startup(self.ui)
        self.chain.prepare_encrypted_startup.assert_called_once_with(
            consent=True, current_password="old password", current_pin="1234", totp_code="123456",
            owner_authorization=(revision, digest, phrase))
        self.ui.node.stop.assert_called_once()
        self.ui._on_close.assert_called_once()

    def test_owner_activation_aborts_if_owner_proof_revoked(self):
        self.chain._owner_migration_evidence.return_value = True
        self.chain.is_owner.return_value = True
        self.ui._require_owner_access = Mock(side_effect=[True, False])
        self.ask_owner_credentials.return_value = ("a"*32, "b"*64, "synthetic phrase")
        self.simpledialog.askstring.side_effect = ["old password", "1234"]
        wallet_dialog.WalletCabinetDialog._activate_owner_encrypted_startup(self.ui)
        self.chain.prepare_encrypted_startup.assert_not_called()
        self.ui.node.stop.assert_not_called()

    def test_owner_repair_requires_independent_phrase_and_does_not_grant_role(self):
        self.chain.repair_encrypted_owner_storage.return_value = "ENCRYPTED_OWNER_REPAIRED"
        with patch.object(wallet_dialog, "ask_history_recovery_phrase",
                          side_effect=[None, "synthetic independent phrase"]) as prompt:
            wallet_dialog.WalletCabinetDialog._repair_active_encrypted_owner(self.ui)
            self.chain.repair_encrypted_owner_storage.assert_not_called()
            wallet_dialog.WalletCabinetDialog._repair_active_encrypted_owner(self.ui)
            self.assertEqual(prompt.call_count, 2)
            self.assertTrue(all(call.kwargs == {"role": "OWNER"} for call in prompt.call_args_list))
        self.chain.repair_encrypted_owner_storage.assert_called_once_with(
            "synthetic independent phrase", consent=True)
        self.assertIsNone(self.ui._encrypted_owner_session)
        self.ui._on_close.assert_called_once()


class AutomaticDriveCabinetLoginTests(unittest.TestCase):
    def setUp(self):
        self.chain = Mock(address="fixture")
        self.ui = SimpleNamespace(_alive=True, _wallet_authorized=False,
            _login_identity="fixture", node=SimpleNamespace(chain=self.chain),
            master=SimpleNamespace(), _service_read_only=True, _cabinet_lock_disabled=False,
            _on_close=Mock(), after=Mock(), deiconify=Mock(), lift=Mock(), focus_force=Mock(),
            _build_service_read_only=Mock(), _poll_service_identity=Mock())
        for name in ("_retry_drive_login", "_wait_for_drive_login", "_finish_login"):
            setattr(self.ui, name, getattr(wallet_dialog.WalletCabinetDialog, name).__get__(self.ui))
        for name in ("tk", "messagebox", "authorize_wallet_window", "_start_vault_job"):
            p = patch.object(wallet_dialog, name)
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.authorize_wallet_window.return_value = True
        self._start_vault_job.return_value = True

    def test_drive_reconnect_reuses_login_and_requires_authenticator(self):
        self.ui._finish_login(True, {"connected": False, "wallet": "DRIVE_OFFLINE"})
        self.assertFalse(self.ui._wallet_authorized)
        self.assertEqual(self.ui.after.call_args.args, (2000, self.ui._retry_drive_login))
        self.authorize_wallet_window.assert_not_called()
        self.ui._retry_drive_login()
        self._start_vault_job.assert_called_once_with(
            self.ui, self.chain.prepare_wallet_cabinet, self.ui._finish_login)
        self.ui._finish_login(True, {"connected": True, "wallet": "SYNCED", "owner": "ABSENT"})
        self.authorize_wallet_window.assert_called_once_with(
            self.ui, self.chain, "BlackChpok On-Chain 2FA", skip_cabinet_lock=False)
        self.assertTrue(self.ui._wallet_authorized)
        self.ui._build_service_read_only.assert_called_once_with()
        self.assertIsNone(self.ui._drive_login_frame)
        self.ui._on_close.assert_not_called()

    def test_disconnected_retry_is_bounded_and_never_retries_conflicts(self):
        for delay in (2000, 4000, 8000):
            self.ui._finish_login(True, {"connected": False, "wallet": "DRIVE_OFFLINE"})
            self.assertEqual(self.ui.after.call_args.args[0], delay)
        self.ui._finish_login(True, {"connected": False, "wallet": "DRIVE_OFFLINE"})
        self.ui._on_close.assert_called_once_with()
        self.assertEqual(self.ui.after.call_count, 3)
        self.ui.after.reset_mock()
        for code in ("CONFLICT", "INVALID_OR_UNREADABLE", "RESTART_REQUIRED"):
            self.ui._finish_login(True, {"connected": False, "wallet": code})
        self.ui.after.assert_not_called()
        self.authorize_wallet_window.assert_not_called()

    def test_cancel_and_identity_change_cannot_continue_login(self):
        self.ui._finish_login(True, {"connected": False, "wallet": "DRIVE_OFFLINE"})
        self.ui._alive = False
        self.ui._retry_drive_login()
        self.ui._finish_login(True, {"connected": True, "wallet": "SYNCED"})
        self._start_vault_job.assert_not_called()
        self.authorize_wallet_window.assert_not_called()
        self.ui._alive = True
        self.chain.address = "another"
        self.ui._retry_drive_login()
        self.ui._on_close.assert_called_once_with()
        self.authorize_wallet_window.assert_not_called()


class IndependentChainStatusTests(unittest.TestCase):
    def make_ui(self, main_window, health):
        ui = SimpleNamespace(swarm_node=None, _chain_session_unavailable=True,
                             _chain_supervisor=Mock(), _ui_call=Mock(),
                             _timer_alive=lambda: True)
        ui._chain_supervisor.snapshot.return_value = health
        ui._chain_financial_view = main_window.BlackChpokIDE._chain_financial_view.__get__(ui)
        ui._open_chain_account = main_window.BlackChpokIDE._open_chain_account.__get__(ui)
        return ui

    def test_wallet_button_does_not_open_second_chain_when_server_owns_it(self):
        from blackchpok_ide import main_window, chain_control
        health = {"status": "RUNNING", "mode": "LOCAL_RELAY", "authenticated": False,
                  "audit": {"status": "PASS", "code": "OK", "block_count": 5}}
        ui = self.make_ui(main_window, health)
        with patch.object(chain_control, "secure_status") as network, patch.object(
                main_window, "messagebox") as messages, patch.object(
                wallet_dialog, "WalletCabinetDialog") as dialog:
            main_window.BlackChpokIDE.open_wallet_cabinet(ui)
            messages.showwarning.assert_called_once()
            network.assert_not_called()
            dialog.assert_not_called()

    def test_wallet_button_reports_unavailable_server_without_creating_wallet(self):
        from blackchpok_ide import main_window, chain_control
        ui = self.make_ui(main_window, {"status": "UNAVAILABLE"})
        with patch.object(chain_control, "secure_status") as network, patch.object(
                main_window, "messagebox") as messages, patch.object(
                wallet_dialog, "WalletCabinetDialog") as dialog:
            main_window.BlackChpokIDE.open_wallet_cabinet(ui)
            messages.showwarning.assert_called_once()
            network.assert_not_called()
            dialog.assert_not_called()

    def test_owned_wallet_dispatches_only_authenticated_account_request(self):
        from blackchpok_ide import main_window, chain_control
        health = dict(status="RUNNING", mode="LOCAL_RELAY", authenticated=True, owned=True,
                      audit=dict(status="PASS", code="OK", block_count=1))
        ui = self.make_ui(main_window, health)
        ui._chain_supervisor.port = 39930
        ui._ui_call = lambda callback, *args: callback(*args)
        with patch.object(chain_control, "secure_status", return_value={
                "status": "ACCOUNT_UI_QUEUED", "authenticated": True}) as network, patch.object(
                main_window, "threading") as threads, patch.object(
                main_window, "messagebox") as messages, patch.object(
                wallet_dialog, "WalletCabinetDialog") as dialog:
            threads.Thread.side_effect = lambda **kw: SimpleNamespace(start=kw["target"])
            main_window.BlackChpokIDE.open_wallet_cabinet(ui)
            network.assert_called_once_with(39930, account_view="wallet")
            messages.showwarning.assert_not_called()
            dialog.assert_not_called()
            self.assertFalse(ui._chain_account_pending)

    def test_owned_financial_cabinet_dispatches_only_explicit_read_only_choice(self):
        from blackchpok_ide import main_window, chain_control
        finance=dict(wallet="chpok1"+"a"*38,height=1,tip="b"*64,
            local_balance_atomic=1,finality_verified=False,available_atomic=None,
            reserved_atomic=None,spent_ai_atomic=None,earned_ai_atomic=None,
            refunded_atomic=None,pending_atomic=None)
        health=dict(status="RUNNING",mode="LOCAL_RELAY",authenticated=True,owned=True,
                    audit=dict(status="PASS",code="OK",block_count=1),financial=finance)
        ui=self.make_ui(main_window,health)
        ui._request_member_transfer_quote=Mock()
        ui._reconcile_member_review_quote=Mock()
        with patch.object(chain_control,"secure_status") as network, patch.object(
                main_window,"messagebox") as messages, patch.object(wallet_dialog,"WalletCabinetDialog") as dialog:
            for choice in (None,True,False):
                messages.askyesnocancel.return_value=choice
                main_window.BlackChpokIDE._show_chain_finance(ui)
            ui._request_member_transfer_quote.assert_called_once_with()
            ui._reconcile_member_review_quote.assert_called_once_with()
            network.assert_not_called()
            dialog.assert_not_called()

    def test_missing_chain_never_opens_local_wallet(self):
        from blackchpok_ide import main_window
        ui=SimpleNamespace(swarm_node=None)
        with patch.object(main_window,"messagebox") as messages, patch.object(
                wallet_dialog,"WalletCabinetDialog") as dialog:
            main_window.BlackChpokIDE.open_wallet_cabinet(ui)
            messages.showwarning.assert_called_once()
            dialog.assert_not_called()


class QRLayoutTests(unittest.TestCase):
    def test_qr_modules_never_clip_even_for_large_matrix(self):
        for modules in (29, 57, 185):
            cell, pixels = wallet_dialog._qr_layout(modules)
            self.assertGreaterEqual(cell, 3)
            self.assertEqual(pixels, cell * modules)
        with self.assertRaises(ValueError):
            wallet_dialog._qr_layout(0)


class AuthenticatorKeypadTests(unittest.TestCase):
    def _exercise(self, scenario, *, need_pin=True):
        # Run the actual dialog callbacks without a graphical display or wallet.
        from contextlib import ExitStack
        chain = Mock()
        chain.authenticator_dialog_state.return_value = "PIN_REQUIRED" if need_pin else "READY"
        chain.unlock_2fa_with_pin.return_value = True
        chain.verify_authenticator_login.return_value = True
        fake = Mock()
        window = fake.Toplevel.return_value
        window.winfo_screenwidth.return_value = 1920
        window.winfo_screenheight.return_value = 1080
        window.register.side_effect = lambda callback: callback
        variables, entries, buttons = [], [], {}

        def variable(**_kwargs):
            value = [""]
            var = Mock()
            var.get.side_effect = lambda: value[0]
            var.set.side_effect = lambda new: value.__setitem__(0, new)
            variables.append(var)
            return var

        def entry(*_args, **_kwargs):
            widget = Mock()
            entries.append(widget)
            return widget

        def button(*_args, **kwargs):
            buttons[kwargs["text"]] = kwargs["command"]
            return Mock()

        fake.StringVar.side_effect = variable
        fake.Entry.side_effect = entry
        fake.Button.side_effect = button
        def interact():
            scenario(chain, variables, entries, buttons)
        window.wait_window.side_effect = interact
        with patch.object(wallet_dialog, "tk", fake):
            result = wallet_dialog.ask_2fa_numpad_dialog(None, chain, "Test", "Test")
        return result, chain

    def test_eight_digit_pin_stays_selected_until_explicit_next(self):
        def scenario(chain, variables, entries, buttons):
            pin, code = variables
            for digit in "12345678":
                buttons[digit]()
            self.assertEqual(pin.get(), "12345678")
            self.assertEqual(code.get(), "")
            chain.unlock_2fa_with_pin.assert_not_called()
            buttons["Далі: Google Authenticator →"]()
            for digit in "0123459":
                buttons[digit]()
            self.assertEqual(pin.get(), "12345678")
            self.assertEqual(code.get(), "012345")
            # Select PIN again, edit only that field.
            callback = next(call.args[1] for call in entries[0].bind.call_args_list
                            if call.args[0] == "<Button-1>")
            callback(None)
            buttons["⌫"]()
            buttons["8"]()
            self.assertEqual(pin.get(), "12345678")
            self.assertEqual(code.get(), "012345")
            next(action for label, action in buttons.items() if "Enter" in label)()
        result, chain = self._exercise(scenario)
        self.assertEqual(result, "012345")
        chain.unlock_2fa_with_pin.assert_called_once_with("12345678")
        chain.verify_authenticator_login.assert_called_once_with("012345")

    def test_short_or_long_pin_never_auto_advances_and_incomplete_code_never_authenticates(self):
        def scenario(chain, variables, entries, buttons):
            pin, code = variables
            for digit in "1234":
                buttons[digit]()
            self.assertEqual(pin.get(), "1234")
            self.assertEqual(code.get(), "")
            for digit in "567890":
                buttons[digit]()
            self.assertEqual(pin.get(), "1234567890")
            self.assertEqual(code.get(), "")
            buttons["Далі: Google Authenticator →"]()
            buttons["1"]()
            next(action for label, action in buttons.items() if "Enter" in label)()
            chain.unlock_2fa_with_pin.assert_not_called()
            chain.verify_authenticator_login.assert_not_called()
        result, chain = self._exercise(scenario)
        self.assertEqual(result, "")

    def test_code_only_keypad_and_physical_input_validation(self):
        def scenario(chain, variables, entries, buttons):
            _, code = variables
            validator = next(call.kwargs["validatecommand"][0]
                             for call in entries[0].configure.call_args_list
                             if "validatecommand" in call.kwargs)
            self.assertTrue(validator("012345"))
            self.assertFalse(validator("0123456"))
            self.assertFalse(validator("abc"))
            for digit in "1234567":
                buttons[digit]()
            self.assertEqual(code.get(), "123456")
            buttons["⌫"]()
            self.assertEqual(code.get(), "12345")
            buttons["Очист."]()
            self.assertEqual(code.get(), "")
            for digit in "654321":
                buttons[digit]()
            next(action for label, action in buttons.items() if "Enter" in label)()
        result, chain = self._exercise(scenario, need_pin=False)
        self.assertEqual(result, "654321")
        chain.unlock_2fa_with_pin.assert_not_called()
        chain.verify_authenticator_login.assert_called_once_with("654321")


class RecoveryOrderDialogTests(unittest.TestCase):
    def test_word_buttons_require_complete_order_before_accepting(self):
        from blackchpok_ide import recovery_phrase
        from types import SimpleNamespace
        generated = recovery_phrase.encode_entropy(bytes(32))
        buttons = []
        labels = []
        fake = Mock()

        def widget(*args, **kwargs):
            result = Mock()
            result.options = dict(kwargs)
            result.configure.side_effect = lambda **opts: result.options.update(opts)
            return result

        def button(*args, **kwargs):
            result = widget(*args, **kwargs)
            buttons.append(result)
            return result

        def label(*args, **kwargs):
            result = widget(*args, **kwargs)
            labels.append(result)
            return result

        fake.Button.side_effect = button
        fake.Label.side_effect = label

        class Dialog:
            def __init__(self, parent, title):
                self.result = None
                self.body(Mock())
                self.buttonbox()
                self_test.assertFalse(self.validate())
                self_test.assertEqual(self.confirm_button.options["state"], "disabled")
                wrong = next(b for b in self.word_buttons if b.options["text"] == "art")
                wrong.options["command"]()
                self_test.assertIn("позиції 1", self.status.options["text"])
                self_test.assertEqual(self.progress.options["text"], "Підтверджено: 0 / 24")
                first = next(b for b in self.word_buttons if b.options["text"] == "abandon")
                first.options["command"]()
                self_test.assertEqual(first.options["state"], "disabled")
                self.undo_button.options["command"]()
                self_test.assertEqual(first.options["state"], "normal")
                first.options["command"]()
                self.clear_button.options["command"]()
                self_test.assertEqual(self.progress.options["text"], "Підтверджено: 0 / 24")
                for word in generated.split():
                    next(b for b in self.word_buttons if b.options["text"] == word
                         and b.options["state"] == "normal").options["command"]()
                self_test.assertEqual(self.progress.options["text"], "Підтверджено: 24 / 24")
                self_test.assertEqual(self.confirm_button.options["state"], "normal")
                self.confirm_button.options["command"]()

            def bind(self, *args):
                pass

            def ok(self):
                if self.validate():
                    self.apply()

            def cancel(self, *_args):
                self.result = None

        self_test = self
        with patch.object(wallet_dialog, "tk", fake), patch.object(
                wallet_dialog.simpledialog, "Dialog", Dialog):
            self.assertTrue(wallet_dialog.confirm_recovery_word_order(None, generated, "OWNER"))

    def test_generated_phrase_uses_order_dialog_instead_of_text_input(self):
        from blackchpok_ide import recovery_phrase
        generated = recovery_phrase.encode_entropy(bytes(32))
        for accepted in (True, False):
            with self.subTest(accepted=accepted), patch.object(
                    recovery_phrase, "generate", return_value=generated), patch.object(
                    wallet_dialog.simpledialog, "Dialog", type("AcceptedDialog", (), {
                        "__init__": lambda self, *args, **kwargs: setattr(self, "result", True)
                    })), patch.object(wallet_dialog, "confirm_recovery_word_order",
                        return_value=accepted) as confirm, patch.object(
                    wallet_dialog.simpledialog, "askstring") as text_input:
                result = wallet_dialog.ask_generated_recovery_phrase(None, "MEMBER")
                self.assertEqual(result, generated if accepted else None)
                confirm.assert_called_once_with(None, generated, "MEMBER")
                text_input.assert_not_called()


class OwnerCredentialFileDialogTests(unittest.TestCase):
    def test_export_remembers_verified_pair_and_saves_without_secret(self):
        from pathlib import Path
        from blackchpok_ide import owner_checkpoint_card as card
        ui = SimpleNamespace()
        pair = ("a"*32, "b"*64)
        with patch.object(wallet_dialog, "messagebox") as messages, patch.object(
                wallet_dialog, "filedialog") as files, patch.object(card, "save_card") as save:
            messages.askyesno.return_value = True
            files.asksaveasfilename.return_value = "fixture.txt"
            wallet_dialog.offer_owner_checkpoint_export(ui, *pair)
            self.assertEqual(ui._last_owner_backup_checkpoint, pair)
            save.assert_called_once_with(Path("fixture.txt"), *pair)

    def test_fixed_owner_session_cannot_be_replaced_in_form(self):
        pair = ("a"*32, "b"*64)
        ui = SimpleNamespace(_last_owner_backup_checkpoint=("c"*32, "d"*64))
        fake = Mock()
        def variable(**kwargs):
            value = [kwargs.get("value", "")]
            var = Mock()
            var.get.side_effect = lambda: value[0]
            var.set.side_effect = lambda v: value.__setitem__(0, v)
            return var
        fake.StringVar.side_effect = variable
        test = self
        class Dialog:
            def __init__(self, parent, title):
                self.body(Mock())
                test.assertEqual((self.revision.get(), self.digest.get()), pair)
                self.phrase.set("synthetic phrase")
                test.assertTrue(self.validate())
                self.digest.set("e"*64)
                test.assertFalse(self.validate())
                self.digest.set(pair[1])
                self.apply()
        with patch.object(wallet_dialog, "tk", fake), patch.object(
                wallet_dialog.simpledialog, "Dialog", Dialog):
            self.assertEqual(wallet_dialog.ask_owner_credentials(ui, "fixture", fixed=pair),
                             (*pair, "synthetic phrase"))


class RecoveryImportDialogTests(unittest.TestCase):
    def test_role_import_failure_clears_old_phrase_cancel_preserves_manual_input(self):
        from pathlib import Path
        from blackchpok_ide import owner_checkpoint_card as card
        for role in ("HISTORY", "NEW_MEMBER", "MEMBER", "OWNER"):
            with self.subTest(role=role):
                fake = Mock()
                def variable(**kwargs):
                    value = [kwargs.get("value", "")]
                    var = Mock()
                    var.get.side_effect = lambda: value[0]
                    var.set.side_effect = lambda v: value.__setitem__(0, v)
                    return var
                fake.StringVar.side_effect = variable
                test = self

                class Dialog:
                    def __init__(self, parent, title):
                        self.result = None
                        self.body(Mock())
                        self.phrase.set("synthetic manual phrase")
                        self.import_file()
                        test.assertEqual(self.phrase.get(), "synthetic manual phrase")
                        self.import_file()
                        test.assertEqual(self.phrase.get(), "synthetic imported phrase")
                        self.import_file()
                        test.assertEqual(self.phrase.get(), "")
                        test.assertFalse(self.validate())
                        self.phrase.set("synthetic manual phrase")
                        test.assertTrue(self.validate())
                        self.apply()

                with patch.object(wallet_dialog, "tk", fake), patch.object(
                        wallet_dialog.simpledialog, "Dialog", Dialog), patch.object(
                        wallet_dialog.filedialog, "askopenfilename",
                        side_effect=["", "valid.txt", "invalid.txt"]), patch.object(
                        card, "load_recovery_phrase", side_effect=[
                            "synthetic imported phrase", ValueError("synthetic invalid")
                        ]) as load:
                    self.assertEqual(wallet_dialog.ask_history_recovery_phrase(None, "fixture", role=role),
                                     "synthetic manual phrase")
                    self.assertEqual(load.call_count, 2)
                    self.assertEqual(load.call_args_list[0].args, (Path("valid.txt"), role))
                    self.assertEqual(load.call_args_list[1].args, (Path("invalid.txt"), role))
                    self.assertTrue(all(call.kwargs == {"user_selected": True}
                                        for call in load.call_args_list))

    def test_owner_failed_import_clears_only_rejected_fields(self):
        from blackchpok_ide import owner_checkpoint_card as card
        fake = Mock()
        def variable(**kwargs):
            value = [kwargs.get("value", "")]
            var = Mock()
            var.get.side_effect = lambda: value[0]
            var.set.side_effect = lambda v: value.__setitem__(0, v)
            return var
        fake.StringVar.side_effect = variable
        pair = ("a"*32, "b"*64)
        test = self

        class Dialog:
            def __init__(self, parent, title):
                self.result = None
                self.body(Mock())
                self.phrase.set("synthetic manual phrase")
                self.import_phrase()
                test.assertEqual(self.phrase.get(), "")
                test.assertEqual((self.revision.get(), self.digest.get()), pair)
                test.assertFalse(self.validate())
                self.phrase.set("synthetic manual phrase")
                self.import_card()
                test.assertEqual((self.revision.get(), self.digest.get()), ("", ""))
                test.assertFalse(self.validate())

        parent = SimpleNamespace(_last_owner_backup_checkpoint=pair)
        with patch.object(wallet_dialog, "tk", fake), patch.object(
                wallet_dialog.simpledialog, "Dialog", Dialog), patch.object(
                wallet_dialog.filedialog, "askopenfilename", return_value="invalid.txt"), patch.object(
                card, "load_owner_phrase", side_effect=ValueError("synthetic invalid")), patch.object(
                card, "load_card", side_effect=ValueError("synthetic invalid")):
            self.assertIsNone(wallet_dialog.ask_owner_credentials(parent, "fixture"))


class EncryptedHistoryCabinetTests(unittest.TestCase):
    def setUp(self):
        from contextlib import ExitStack
        from pathlib import Path
        from blackchpok_ide import history_backup, migration_checkpoint, ledger_migration, device_key_store
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        self.chain = Mock(address="fixture", chain_path=Path("fixture-local/chpok_ledger.json"))
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
                                  _require_owner_access=Mock(return_value=True),
                                  _show_copyable_sim_dialog=Mock())
        self.raw, self.receipt = b"fixture", {"signature": "fixture"}
        self.backup_id = "a"*64
        self.pin = {"backup_id": self.backup_id}
        def mock(obj, name, **kwargs):
            return self.stack.enter_context(patch.object(obj, name, **kwargs))
        self.messages = mock(wallet_dialog, "messagebox")
        self.messages.askyesno.return_value = True
        self.files = mock(wallet_dialog, "filedialog")
        self.generate = mock(wallet_dialog, "ask_generated_recovery_phrase", return_value="fixture history phrase")
        self.prompt = mock(wallet_dialog, "ask_history_recovery_phrase", return_value="fixture history phrase")
        mock(wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value=Path("fixture-cloud"))
        self.live = mock(ledger_migration, "_live_archive", return_value=self.raw)
        mock(device_key_store, "require_review_receipt", return_value=self.receipt)
        self.load = mock(migration_checkpoint, "load", return_value=None)
        self.export = mock(history_backup, "export_live_backup", return_value=self.backup_id)
        self.select = mock(migration_checkpoint, "pin_backup", return_value=self.pin)
        self.recover = mock(migration_checkpoint, "recover_pinned", return_value=(self.raw, self.receipt, self.pin))
        self.restore = mock(history_backup, "recover_backup", return_value=(self.raw, self.receipt))
        self.copies = [Mock(), Mock()]
        for path in self.copies:
            path.is_file.return_value = True
        mock(history_backup, "_paths", return_value=self.copies)
        mock(history_backup, "_read", return_value=b"fixture ciphertext")
        mock(history_backup, "_id", return_value=self.backup_id)

    def invoke(self, action):
        wallet_dialog.WalletCabinetDialog._history_backup_action(self.ui, action)

    def test_create_requires_consent_and_current_owner_then_verifies_two_copies(self):
        self.invoke("create")
        self.generate.assert_called_once_with(self.ui, "HISTORY")
        self.export.assert_called_once()
        self.select.assert_called_once()
        self.recover.assert_called_once()
        self.assertIn('"verified_copies": 2', self.ui._show_copyable_sim_dialog.call_args.args[1])
        self.chain._save_chain.assert_not_called()

    def test_cancel_and_owner_revocation_prevent_creation(self):
        self.messages.askyesno.return_value = False
        self.invoke("create")
        self.generate.assert_not_called()
        self.messages.askyesno.return_value = True
        self.ui._require_owner_access.side_effect = [True, False]
        self.invoke("create")
        self.export.assert_not_called()
        self.select.assert_not_called()

    def test_existing_selection_never_creates_a_replacement(self):
        self.load.return_value = self.pin
        self.invoke("create")
        self.invoke("select")
        self.generate.assert_not_called()
        self.files.askopenfilename.assert_not_called()
        self.export.assert_not_called()

    def test_missing_copy_is_reported_and_repair_requires_explicit_consent(self):
        self.load.return_value = self.pin
        self.copies[1].lstat.side_effect = FileNotFoundError()
        self.invoke("verify")
        self.assertIn("BACKUP_COPY_MISSING", self.ui._show_copyable_sim_dialog.call_args.args[1])
        self.assertFalse(self.recover.call_args.kwargs["repair"])
        self.messages.askyesno.return_value = False
        self.recover.reset_mock()
        self.invoke("repair")
        self.recover.assert_not_called()
        self.messages.askyesno.return_value = True
        self.invoke("repair")
        self.assertTrue(self.recover.call_args.kwargs["repair"])
        self.messages.showwarning.assert_called_once()

    def test_conflicting_replica_is_not_reported_as_merely_missing(self):
        from blackchpok_ide import history_backup as history
        self.load.return_value = self.pin
        with patch.object(history, "_id", return_value="b"*64):
            self.invoke("verify")
        self.ui._show_copyable_sim_dialog.assert_not_called()
        self.messages.showwarning.assert_called_once()

    def test_existing_archive_selection_requires_exact_live_bytes(self):
        self.files.askopenfilename.return_value = self.backup_id + ".chpok-history.enc"
        self.restore.return_value = (b"wrong", self.receipt)
        self.invoke("select")
        self.select.assert_not_called()
        self.restore.return_value = (self.raw, self.receipt)
        self.invoke("select")
        self.select.assert_called_once()
        self.export.assert_not_called()

    def test_created_archive_id_is_reported_if_native_pin_fails(self):
        self.select.side_effect = RuntimeError("fixture")
        self.invoke("create")
        report = self.ui._show_copyable_sim_dialog.call_args.args[1]
        self.assertIn("BACKUP_CREATED_NOT_CONFIRMED_SELECTED", report)
        self.assertIn(self.backup_id, report)
        self.recover.assert_not_called()


class MemberRotationCabinetTests(unittest.TestCase):
    def setUp(self):
        from pathlib import Path
        from contextlib import ExitStack
        from blackchpok_ide import member_rotation as rotation, migration_checkpoint as checkpoint
        from blackchpok_ide import ledger_migration as migration, history_backup as history
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        self.chain = Mock(address="fixture", wallet_path=Path("local/chpok_wallet.key"), blocks=[])
        self.chain._read_wallet_data.return_value = {}
        self.chain.is_2fa_confirmed.return_value = True
        self.ui = SimpleNamespace(node=SimpleNamespace(chain=self.chain),
            _require_owner_access=Mock(return_value=True), _show_copyable_sim_dialog=Mock())
        self.revision = "a"*32
        self.raw = b"fixture"
        self.receipt = {"signature": "fixture"}
        self.initial = {"backup_id": "b"*64, "rotation": None}
        self.final = dict(self.initial, rotation={"revision": self.revision})
        def mock(obj, name, **kwargs):
            return self.stack.enter_context(patch.object(obj, name, **kwargs))
        self.messages = mock(wallet_dialog, "messagebox")
        self.messages.askyesno.return_value = True
        self.phrase = mock(wallet_dialog, "ask_history_recovery_phrase", return_value="history fixture phrase")
        self.generate = mock(wallet_dialog, "ask_generated_recovery_phrase", return_value="new member fixture phrase")
        self.owner = mock(wallet_dialog, "ask_owner_credentials", return_value=("c"*32, "d"*64, "owner fixture phrase"))
        self.totp = mock(wallet_dialog, "ask_2fa_numpad_dialog", return_value="123456")
        mock(wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value=Path("cloud"))
        self.load = mock(checkpoint, "load", return_value=self.initial)
        self.recover = mock(checkpoint, "recover_pinned", return_value=(self.raw, self.receipt, self.initial))
        self.live = mock(migration, "_live_archive", return_value=self.raw)
        mock(history, "_paths", return_value=[Path("local-copy"), Path("cloud-copy")])
        mock(history, "_read", return_value=b"ciphertext")
        mock(history, "_id", return_value=self.initial["backup_id"])
        self.stage = mock(rotation, "stage_rotation", return_value={"revision": self.revision})
        def select(*args, **kwargs):
            self.load.return_value = self.final
            return self.final
        self.select = mock(checkpoint, "pin_rotation", side_effect=select)
        self.verify = mock(checkpoint, "verify_pinned_rotation", return_value={
            "status": "STAGED_ROTATION_VERIFIED", "native_checkpoint_verified": True})
        self.staged = mock(rotation, "recover_staged_review", return_value={"revision": self.revision})
        self.both = mock(rotation, "verify_staged_rotation")

    def invoke(self, mode="create"):
        wallet_dialog.WalletCabinetDialog._member_rotation_action(self.ui, mode)

    def test_create_stages_and_pins_with_fresh_2fa_then_verifies_both(self):
        self.invoke()
        self.generate.assert_called_once_with(self.ui, "NEW_MEMBER")
        self.stage.assert_called_once_with(self.chain, encrypted_owner=self.owner.return_value,
            recovery_passphrase=self.generate.return_value, current_password="", current_pin="",
            totp_code="123456", consent=True)
        self.select.assert_called_once()
        self.assertTrue(self.both.call_args.kwargs["require_both"])
        self.assertIn('"verified_copies": 2', self.ui._show_copyable_sim_dialog.call_args.args[1])
        self.chain._save_chain.assert_not_called()

    def test_no_archive_no_staging(self):
        self.load.return_value = None
        self.invoke()
        self.phrase.assert_not_called()
        self.stage.assert_not_called()

    def test_existing_rotation_never_replaced(self):
        self.load.return_value = self.final
        self.invoke()
        self.invoke("select")
        self.generate.assert_not_called()
        self.stage.assert_not_called()
        self.select.assert_not_called()

    def test_cancel_or_revoked_access_never_stages(self):
        self.totp.return_value = None
        self.invoke()
        self.totp.return_value = "123456"
        self.ui._require_owner_access.side_effect = [True, False]
        self.invoke()
        self.stage.assert_not_called()
        self.select.assert_not_called()

    def test_pin_failure_retains_revision_for_explicit_selection(self):
        self.select.side_effect = PermissionError("fixture")
        self.invoke()
        self.verify.assert_not_called()
        self.assertIn(self.revision, self.ui._show_copyable_sim_dialog.call_args.args[1])
        self.assertIn("ROTATION_NOT_CONFIRMED_SELECTED", self.ui._show_copyable_sim_dialog.call_args.args[1])

    def test_verify_requires_both_copies_and_no_signing(self):
        self.load.return_value = self.final
        self.recover.return_value = (self.raw, self.receipt, self.final)
        self.phrase.side_effect = ["history fixture phrase", "new fixture phrase"]
        self.both.side_effect = PermissionError("missing copy")
        self.invoke("verify")
        self.stage.assert_not_called()
        self.select.assert_not_called()
        self.ui._show_copyable_sim_dialog.assert_not_called()
        self.messages.showwarning.assert_called_once()


class OpeningStateCabinetTests(unittest.TestCase):
    def test_rehearsal_requires_selected_rotation_and_imports_two_distinct_phrases(self):
        from pathlib import Path
        from blackchpok_ide import opening_state, migration_checkpoint
        chain = Mock(address="fixture", wallet_path=Path("local/chpok_wallet.key"))
        ui = SimpleNamespace(node=SimpleNamespace(chain=chain),
            _require_owner_access=Mock(return_value=True), _show_copyable_sim_dialog=Mock())
        with patch.object(wallet_dialog, "messagebox"), patch.object(
                migration_checkpoint, "load", return_value=None) as selected, patch.object(
                wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value=Path("cloud")), patch.object(
                wallet_dialog, "ask_history_recovery_phrase", side_effect=["history phrase", "new member phrase"]) as phrase, patch.object(
                opening_state, "review_pinned", return_value={"activation_authorized": False}) as review:
            wallet_dialog.WalletCabinetDialog._rehearse_opening_state(ui)
            phrase.assert_not_called()
            review.assert_not_called()
            selected.return_value = {"rotation": {"revision": "fixture"}}
            wallet_dialog.WalletCabinetDialog._rehearse_opening_state(ui)
            self.assertEqual(phrase.call_args.kwargs, {"role": "NEW_MEMBER"})
            review.assert_called_once_with(chain, "history phrase", "new member phrase", Path("local"), Path("cloud"))
            self.assertIn('"activation_authorized": false', ui._show_copyable_sim_dialog.call_args.args[1])
            chain._save_chain.assert_not_called()

    def test_rehearsal_aborts_on_revoked_access_or_changed_selection(self):
        from pathlib import Path
        from blackchpok_ide import opening_state, migration_checkpoint
        chain = Mock(address="fixture", wallet_path=Path("local/chpok_wallet.key"))
        ui = SimpleNamespace(node=SimpleNamespace(chain=chain),
            _require_owner_access=Mock(side_effect=[True, False]), _show_copyable_sim_dialog=Mock())
        with patch.object(wallet_dialog, "messagebox"), patch.object(
                migration_checkpoint, "load", return_value={"rotation": {"revision": "fixture"}}) as selected, patch.object(
                wallet_dialog.swarm_mesh, "find_desktop_gdrive_vault", return_value=Path("cloud")), patch.object(
                wallet_dialog, "ask_history_recovery_phrase", side_effect=["history phrase", "new member phrase"]*2), patch.object(
                opening_state, "review_pinned") as review:
            wallet_dialog.WalletCabinetDialog._rehearse_opening_state(ui)
            review.assert_not_called()
            ui._require_owner_access.side_effect = None
            ui._require_owner_access.return_value = True
            selected.side_effect = [{"rotation": {"revision": "fixture"}}, {"rotation": {"revision": "changed"}}]
            wallet_dialog.WalletCabinetDialog._rehearse_opening_state(ui)
            review.assert_not_called()
            ui._show_copyable_sim_dialog.assert_not_called()


if __name__ == "__main__":
    unittest.main()
