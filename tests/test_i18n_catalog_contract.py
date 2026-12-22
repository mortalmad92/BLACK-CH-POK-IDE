"""Headless contract for bilingual UI catalogs; never imports or patches Tk."""
from __future__ import annotations

import ast
from collections import Counter
import json
from pathlib import Path
from string import Formatter
import unittest


PACKAGE = Path(__file__).resolve().parents[1] / "blackchpok_ide"


def unique_dict(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"Duplicate catalog key: {key!r}")
        result[key] = value
    return result


def literal_dict(node):
    if not isinstance(node, ast.Dict) or any(key is None for key in node.keys):
        raise ValueError("Catalog must be an explicit dictionary")
    return unique_dict((ast.literal_eval(key), value)
                       for key, value in zip(node.keys, node.values))


def stable_catalog(source):
    """Read the declaration and update blocks without executing application code."""
    blocks = []
    for node in ast.parse(source).body:
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            if node.target.id == "_STRINGS":
                blocks.append(node.value)
        elif isinstance(node, ast.Assign):
            if any(isinstance(t, ast.Name) and t.id == "_STRINGS" for t in node.targets):
                blocks.append(node.value)
        elif isinstance(node, ast.Expr) and isinstance(node.value, ast.Call):
            call = node.value
            if (isinstance(call.func, ast.Attribute) and call.func.attr == "update"
                    and isinstance(call.func.value, ast.Name) and call.func.value.id == "_STRINGS"):
                if len(call.args) != 1 or call.keywords:
                    raise ValueError("Unsupported _STRINGS.update declaration")
                blocks.append(call.args[0])
    if not blocks:
        raise ValueError("Stable UI message catalog not found")
    return unique_dict((key, {lang: ast.literal_eval(value)
                              for lang, value in literal_dict(entry).items()})
                       for block in blocks for key, entry in literal_dict(block).items())


def format_contract(template):
    fields = Counter()
    for _, name, spec, conversion in Formatter().parse(template):
        if name is None:
            continue
        if not name.isidentifier():
            raise ValueError(f"Expected a named placeholder, got {name!r}")
        fields[name, spec, conversion] += 1
        fields.update(format_contract(spec))
    return fields


def validate_entry(key, entry):
    if not isinstance(key, str) or not key.strip():
        raise ValueError("Empty or invalid stable message ID")
    if not {"uk", "en"}.issubset(entry):
        raise ValueError(f"{key}: missing UK/EN translation")
    for lang, template in entry.items():
        if not isinstance(template, str) or not template.strip():
            raise ValueError(f"{key}: empty or invalid {lang} translation")
    expected = format_contract(entry["en"])
    for lang, template in entry.items():
        if format_contract(template) != expected:
            raise ValueError(f"{key}: {lang} placeholder contract differs from English")


class CatalogContractTests(unittest.TestCase):
    def test_english_default_preserves_saved_ukrainian(self):
        import os
        import tempfile
        from unittest.mock import patch
        tree = ast.parse((PACKAGE / "i18n.py").read_text(encoding="utf-8"))
        names = {"DEFAULT_LANGUAGE", "SUPPORTED_LANGUAGES"}
        nodes = [node for node in tree.body if (
            isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in names for t in node.targets)
            or isinstance(node, ast.FunctionDef) and node.name == "_read_language")]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            saved = root / "lang.txt"
            ns = {"Path": Path, "os": os, "language_path": lambda: saved,
                  "_persist_language": lambda value: saved.write_text(value, encoding="utf8")}
            exec(compile(ast.Module(body=nodes, type_ignores=[]), "<i18n-contract>", "exec"), ns)
            with patch.object(Path, "home", return_value=root), patch.dict(os.environ, {"APPDATA": str(root)}):
                self.assertEqual(ns["_read_language"](), "en")
                saved.write_text("uk", encoding="utf8")
                self.assertEqual(ns["_read_language"](), "uk")
                saved.write_text("invalid", encoding="utf8")
                self.assertEqual(ns["_read_language"](), "en")

    def test_stable_catalog_has_bilingual_named_placeholders(self):
        catalog = stable_catalog((PACKAGE / "i18n.py").read_text(encoding="utf-8"))
        self.assertTrue({"chat.flow.current", "studio.quote", "activity.summary"} <= catalog.keys())
        for key, entry in catalog.items():
            with self.subTest(key=key):
                validate_entry(key, entry)

    def test_legacy_catalog_has_unique_nonempty_strings(self):
        legacy = json.loads((PACKAGE / "locale_uk_en.json").read_text(encoding="utf-8"),
                            object_pairs_hook=unique_dict)
        self.assertIsInstance(legacy, dict)
        self.assertTrue(legacy)
        for key, value in legacy.items():
            with self.subTest(key=key):
                self.assertIsInstance(value, str)
                self.assertTrue(key.strip() and value.strip())

    def test_reordered_named_fields_and_future_language(self):
        validate_entry("demo", {"uk": "{count:02d} · {label}",
                                "en": "{label}: {count:02d}",
                                "de": "{label} · {count:02d}"})
        self.assertEqual(format_contract("{{literal}}"), Counter())

    def test_invalid_translations_rejected(self):
        for invalid in ({"en": "Text"}, {"uk": " ", "en": "Text"},
                        {"uk": "{other}", "en": "{name}"},
                        {"uk": "{count:d}", "en": "{count:02d}"},
                        {"uk": "{name}", "en": "{name} {name}"},
                        {"uk": "{}", "en": "{}"},
                        {"uk": "{name", "en": "{name}"}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                validate_entry("demo", invalid)

    def test_duplicate_keys_rejected_before_dict_overwrites(self):
        entry = '{"uk": "U", "en": "E"}'
        for source in (f'_STRINGS = {{"demo": {entry}, "demo": {entry}}}',
                       f'_STRINGS = {{"demo": {entry}}}\n_STRINGS.update({{"demo": {entry}}})',
                       '_STRINGS = {"demo": {"uk": "U", "uk": "V", "en": "E"}}'):
            with self.subTest(source=source), self.assertRaises(ValueError):
                stable_catalog(source)
        with self.assertRaises(ValueError):
            json.loads('{"demo": "first", "demo": "second"}', object_pairs_hook=unique_dict)


if __name__ == "__main__":
    unittest.main()
