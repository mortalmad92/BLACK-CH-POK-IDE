"""Configuration admission regressions using synthetic settings only."""
import unittest

from blackchpok_ide.config import (
    EngineSettings, Settings, _as_bool, _as_float, _as_int,
    _points_at_managed_server,
)


class TestConfigAdmission(unittest.TestCase):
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


if __name__ == "__main__":
    unittest.main()
