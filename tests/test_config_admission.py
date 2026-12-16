"""Configuration admission regressions using synthetic settings only."""
import unittest

from blackchpok_ide.config import (
    EngineSettings, Settings, _as_bool, _as_float, _as_int,
    _points_at_managed_server,
)


class TestConfigAdmission(unittest.TestCase):
    def test_atomic_state_write_retains_original_on_flush_failure(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import config
        with TemporaryDirectory() as folder:
            path=Path(folder)/"queue.json"
            path.write_bytes(b"original")
            with patch.object(config.os,"fsync",side_effect=OSError("synthetic flush failure")):
                with self.assertRaises(OSError):
                    config.write_json_atomic(path,{"tasks":[]})
            self.assertEqual(path.read_bytes(),b"original")
            self.assertEqual(list(path.parent.iterdir()),[path])

    def test_corrupt_chat_cannot_be_silently_overwritten(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from blackchpok_ide.chat_store import ChatStore
        with TemporaryDirectory() as folder:
            path=Path(folder)/"chats.json"
            path.write_bytes(b'{"chats":[')
            store=ChatStore(path)
            self.assertTrue(store.storage_fault)
            store.create(title="new synthetic chat")
            self.assertFalse(store.flush())
            self.assertEqual(path.read_bytes(),b'{"chats":[')

    def test_managed_endpoint_uses_authority_not_substring(self):
        engine = EngineSettings(port=8999)
        for url in ("http://localhost:8080/v1", "http://127.0.0.1:8999/v1",
                    "http://[::1]:8080/v1", "http://0.0.0.0:8080"):
            with self.subTest(url=url):
                self.assertTrue(_points_at_managed_server(url, engine))
        for url in ("http://localhost.example:8080/v1",
                    "http://localhost@remote.example:8080/v1",
                    "http://remote.example:8080/localhost",
                    "http://remote.example/v1?url=http://localhost:8080/",
                    "http://localhost:1234/v1", "http://localhost:bad/v1",
                    "http://[broken:8080", "ftp://localhost:8080"):
            with self.subTest(url=url):
                self.assertFalse(_points_at_managed_server(url, engine))

    def test_remote_configuration_survives_migration(self):
        url = "https://localhost.example:8080/v1"
        settings = Settings.from_dict({"llm": {"base_url": url, "api_key": "synthetic"},
                                       "engine": {"native": True}})
        self.assertEqual(settings.llm.base_url, url)
        self.assertEqual(settings.llm.api_key, "synthetic")

    def test_nonfinite_numeric_settings_use_default(self):
        for value in (float("inf"), float("-inf"), float("nan"), "1e9999", "NaN"):
            self.assertEqual(_as_int(value, 7), 7)
            self.assertEqual(_as_float(value, 0.5), 0.5)
        self.assertEqual(_as_int("9007199254740993", 0), 9007199254740993)
        self.assertFalse(_as_bool(float("nan"), False))

    def test_residence_country_is_explicit_metadata_not_a_legal_allowlist(self):
        from blackchpok_ide.config import RESIDENCE_COUNTRIES, normalise_residence_country
        self.assertEqual(len(RESIDENCE_COUNTRIES), 249)
        self.assertEqual(len(set(RESIDENCE_COUNTRIES)), 249)
        self.assertEqual(normalise_residence_country(" ua "), "UA")
        for invalid in ("ZZ", "UK", "Ukraine", "UА", "UA\\nUS", 1, True, [], None):
            self.assertEqual(normalise_residence_country(invalid), "")
        self.assertEqual(Settings().ui.residence_country, "")
        self.assertEqual(Settings.from_dict({"ui": {"residence_country": "UA"}})
                         .ui.residence_country, "")

    def test_privacy_research_has_explicit_unknown_fallback(self):
        from blackchpok_ide.config import RESIDENCE_COUNTRIES, regional_privacy_research_key
        from blackchpok_ide import i18n
        groups = {"UA": "ua", "PL": "eu", "GB": "gb", "US": "us",
                  "CA": "ca", "AU": "au", "BR": "br", "JP": "jp", "NZ": "nz"}
        for country, suffix in groups.items():
            self.assertEqual(regional_privacy_research_key(country), "privacy.region." + suffix)
        for country in RESIDENCE_COUNTRIES:
            key = regional_privacy_research_key(country)
            for lang in ("uk", "en"):
                self.assertNotEqual(i18n.tr(key, target_lang=lang), key)
        for invalid in ("ZZ", "", None, 123, "IN"):
            self.assertEqual(regional_privacy_research_key(invalid), "privacy.region.unknown")

    def test_regional_research_is_notice_only_and_unknown_is_explicit(self):
        from blackchpok_ide.config import regional_research_key, REGIONAL_RESEARCH_DATE
        from blackchpok_ide import i18n
        self.assertEqual(REGIONAL_RESEARCH_DATE, "2026-12-16")
        for code, suffix in (("UA", "ua"), (" pl ", "eu"), ("DE", "eu"),
                             ("GB", "gb"), ("US", "us"), ("CA", "unknown"),
                             ("ZZ", "unknown"), ("", "unknown"), (None, "unknown")):
            key = regional_research_key(code)
            self.assertEqual(key, "settings.region_law_" + suffix)
            for language in ("uk", "en"):
                self.assertNotEqual(i18n.tr(key, target_lang=language), key)

    def test_residence_country_has_no_plaintext_persistence_fallback(self):
        from unittest.mock import patch
        from blackchpok_ide import config
        settings = Settings()
        settings.ui.residence_country = "UA"
        with patch.object(config.secrets, "encrypt", return_value=""):
            ui = settings.to_dict()["ui"]
        self.assertNotIn("residence_country", ui)
        self.assertEqual(ui["residence_country_enc"], "")
        self.assertEqual(Settings.from_dict({"ui": ui}).ui.residence_country, "")
        self.assertEqual(Settings.from_dict({"ui": {
            "residence_country_enc": "residence-country-v1:UA"}}).ui.residence_country, "")

    def test_residence_round_trip_requires_encrypted_field_and_context(self):
        from unittest.mock import patch
        from blackchpok_ide import config
        settings = Settings()
        settings.ui.residence_country = "UA"
        ciphertext = config.secrets.PREFIX + "fixture"
        def encrypt(value):
            return ciphertext if value == "residence-country-v1:UA" else ""
        with patch.object(config.secrets, "encrypt", side_effect=encrypt):
            ui = settings.to_dict()["ui"]
        self.assertEqual(ui["residence_country_enc"], ciphertext)
        self.assertNotIn("residence_country", ui)
        for decoded, expected in (("residence-country-v1:UA", "UA"),
                                  ("UA", ""), ("residence-country-v1:ZZ", ""), ("", "")):
            with patch.object(config.secrets, "decrypt", return_value=decoded):
                self.assertEqual(Settings.from_dict({"ui": ui}).ui.residence_country, expected)

    def test_explicit_settings_save_reports_write_or_encryption_failure(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide import config
        settings = Settings()
        with TemporaryDirectory() as folder:
            target = Path(folder) / "settings.json"
            target.write_text("original", encoding="utf-8")
            with patch.object(config, "write_json_atomic", side_effect=OSError("fixture")):
                with self.assertRaises(OSError):
                    settings.save(target, raise_on_error=True)
            settings.ui.residence_country = "UA"
            with (patch.object(config.secrets, "available", return_value=True),
                  patch.object(config.secrets, "encrypt", return_value="")):
                with self.assertRaises(OSError):
                    settings.save(target, raise_on_error=True)
            self.assertEqual(target.read_text(encoding="utf-8"), "original")

    def test_mature_catalog_visibility_requires_explicit_boolean(self):
        for value in ("true", "false", 1, [], {}, None, False):
            settings = Settings.from_dict({"ui": {"show_mature_catalog": value}})
            self.assertFalse(settings.ui.show_mature_catalog)
        self.assertFalse(Settings.from_dict({}).ui.show_mature_catalog)
        self.assertTrue(Settings.from_dict({"ui": {"show_mature_catalog": True}}).ui.show_mature_catalog)

    def test_malformed_mcp_permissions_fail_closed(self):
        for value in ("false", "true", 1, [], {}, None):
            settings = Settings.from_dict({"mcp": {"enabled": "false",
                "auto_load_workspace": "false", "allow_external_page_inspection": value}})
            self.assertFalse(settings.mcp.enabled)
            self.assertFalse(settings.mcp.auto_load_workspace)
            self.assertFalse(settings.mcp.allow_external_page_inspection)
        self.assertTrue(Settings.from_dict({"mcp": {
            "allow_external_page_inspection": True}}).mcp.allow_external_page_inspection)

    def test_invalid_disabled_server_list_does_not_enable_mcp(self):
        for value in ("disabled", 12, {"disabled": True}, ["disabled", None]):
            settings = Settings.from_dict({"mcp": {"servers": value}, "recent": 123})
            self.assertFalse(settings.mcp.enabled)
            self.assertFalse(settings.mcp.auto_load_workspace)
            self.assertEqual(settings.recent, [])
        settings = Settings.from_dict({"mcp": {"servers": ["disabled"]}})
        self.assertTrue(settings.mcp.enabled)
        self.assertEqual(settings.mcp.servers, ["disabled"])


class SetupSettingsTests(unittest.TestCase):
    def test_numeric_fields_reject_nonfinite_fractional_and_huge(self):
        from blackchpok_ide.settings_dialog import _parse_number
        self.assertEqual(_parse_number("0,85", "float"), 0.85)
        self.assertEqual(_parse_number("4096", "int"), 4096)
        for bad in ("NaN", "Infinity", "1e99999", "1e999999999", "1.5"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                _parse_number(bad, "int")

    def test_bilingual_section_search(self):
        from blackchpok_ide.settings_dialog import _matches_section
        self.assertTrue(_matches_section("GPU context", "AI Runtime", "gpu ram context"))
        self.assertTrue(_matches_section("ШРИФТ", "Редактор", "шрифт тема"))
        self.assertFalse(_matches_section("GPU wallet", "AI Runtime", "gpu ram"))

    def test_first_run_region_preferences_are_draft_only(self):
        from copy import deepcopy
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.first_run import FirstRunWizard
        live = Settings()
        draft = deepcopy(live)
        host = SimpleNamespace(residence_var=Mock(), mature_catalog_var=Mock())
        host.residence_var.get.return_value = "UA"
        host.mature_catalog_var.get.return_value = True
        FirstRunWizard._apply_region_preferences(host, draft)
        self.assertEqual(draft.ui.residence_country, "UA")
        self.assertTrue(draft.ui.show_mature_catalog)
        self.assertEqual(live.ui.residence_country, "")
        self.assertFalse(live.ui.show_mature_catalog)

    def test_cancel_does_not_release_operation_before_worker_finishes(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.first_run import FirstRunWizard
        ui = SimpleNamespace(_operation=True, _cancelled=False, _stage="download",
                             download=Mock(), install_job=Mock(),
                             _sync_controls=Mock(), _set_stage=Mock())
        FirstRunWizard._cancel(ui)
        self.assertTrue(ui._cancelled)
        self.assertTrue(ui._operation)
        ui.download.cancel.assert_called_once()
        ui.install_job.cancel.assert_called_once()
        FirstRunWizard._cancel(ui)
        ui.download.cancel.assert_called_once()

    def test_recommended_path_does_not_install_optional_tools(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.first_run import FirstRunWizard
        ui = SimpleNamespace(_operation=False, _hardware_ready=True, _environment_ready=True,
                             lib_rows=[SimpleNamespace(required=False, ok=False)],
                             show_step=Mock(), _set_stage=Mock(), _launch_operation=Mock())
        FirstRunWizard._run_all(ui)
        ui.show_step.assert_called_once_with("model")
        ui._launch_operation.assert_not_called()
        ui.lib_rows = [SimpleNamespace(required=True, ok=False)]
        ui.show_step.reset_mock()
        FirstRunWizard._run_all(ui)
        ui.show_step.assert_called_once_with("libs")

    def test_cancelled_engine_install_never_fetches_release(self):
        from unittest.mock import patch
        from blackchpok_ide import runtime
        job = runtime.EngineInstall()
        job.cancel()
        with patch.object(runtime, "plan_engine_install") as plan:
            self.assertFalse(job.run_blocking())
            plan.assert_not_called()

    def test_save_failure_preserves_live_settings_and_no_callback(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch
        from blackchpok_ide.settings_dialog import SettingsDialog
        live = Settings()
        previous = live.llm.model
        ui = SimpleNamespace(settings=live, _first_bad_number=Mock(return_value=None),
                             on_saved=Mock(), destroy=Mock())
        def fail():
            ui.settings.llm.model = "not saved"
            raise OSError("fixture")
        ui._apply_fields = fail
        with patch("blackchpok_ide.settings_dialog.messagebox.showerror"):
            SettingsDialog._save(ui)
        self.assertIs(ui.settings, live)
        self.assertEqual(live.llm.model, previous)
        ui.on_saved.assert_not_called()
        ui.destroy.assert_not_called()

    def test_success_applies_saved_draft_and_notifies_once(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from blackchpok_ide.settings_dialog import SettingsDialog
        live = Settings()
        ui = SimpleNamespace(settings=live, _first_bad_number=Mock(return_value=None),
                             on_saved=Mock(), destroy=Mock())
        def apply():
            self.assertIsNot(ui.settings, live)
            ui.settings.llm.model = "selected"
        ui._apply_fields = apply
        SettingsDialog._save(ui)
        self.assertIs(ui.settings, live)
        self.assertEqual(live.llm.model, "selected")
        ui.destroy.assert_called_once()
        ui.on_saved.assert_called_once()


if __name__ == "__main__":
    unittest.main()
