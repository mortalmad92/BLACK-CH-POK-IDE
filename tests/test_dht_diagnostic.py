"""Synthetic Mainline DHT traffic through the IDE client and both Tk controls."""
import threading
import unittest
from types import SimpleNamespace
from unittest.mock import MagicMock, Mock, patch

from blackchpok_ide import dht_diagnostic as ui, dht_discovery as dht, header_bar, i18n
from blackchpok_ide.wallet_dialog import WalletCabinetDialog


class DhtDiagnosticTests(unittest.TestCase):
    def setUp(self):
        self.host = SimpleNamespace(swarm_p2p=None, after=Mock())
        self.status = Mock()
        self.sock = MagicMock()
        self.sock.__enter__.return_value = self.sock
        self.sock.recvfrom.side_effect = self.reply
        self.dns = Mock(return_value="8.8.8.8")
        for context in (
            patch.object(dht, "DHT_BOOTSTRAP_ROUTERS", (("router.invalid", 6881),)),
            patch.object(dht.socket, "gethostbyname", self.dns),
            patch.object(dht.socket, "socket", return_value=self.sock),
            patch.object(i18n, "_CURRENT_LANG", "en"),
            patch.object(ui, "_worker", None),
        ):
            context.start()
            self.addCleanup(context.stop)

    def reply(self, size):
        packet, address = self.sock.sendto.call_args.args
        query, _ = dht.bdecode(packet)
        data = {b"id": b"r" * 20, b"token": b"valid-token",
                b"values": [b"\x01\x01\x01\x01\x1a\xe1"]}
        return dht.bencode({b"t": query[b"t"], b"y": b"r", b"r": data}), address

    def assert_lookup_only(self):
        self.sock.sendto.assert_called_once()
        packet, address = self.sock.sendto.call_args.args
        self.assertEqual(address, ("8.8.8.8", 6881))
        query, _ = dht.bdecode(packet)
        self.assertEqual(query[b"q"], b"get_peers")
        self.assertEqual(set(query[b"a"]), {b"id", b"info_hash"})

    def wallet(self):
        WalletCabinetDialog._publish_seed_to_gh(SimpleNamespace(master=self.host), self.status)

    def header(self):
        with patch.object(header_bar.tk, "Button") as button:
            header_bar._dht_button(Mock(), self.host, self.status)
            button.call_args.kwargs["command"]()

    def finish(self):
        ui._worker.join(2)
        self.assertFalse(ui._worker.is_alive())
        self.host.after.call_args.args[1]()
        return self.status.configure.call_args.kwargs["text"]

    def test_default_correlated_token_returns_only_unverified_candidates(self):
        result = dht.MainlineDhtClient().discover_and_announce()
        self.assertEqual(result["dht_nodes_responded"], 1)
        self.assertEqual(result["peers"], ["http://1.1.1.1:6881"])
        self.assertFalse(result["reachability_verified"])
        self.assert_lookup_only()

    def test_controls_use_explicit_read_only_discovery_with_or_without_p2p(self):
        discover = dht.MainlineDhtClient.discover_and_announce
        for click, lang, expected in (
            (self.wallet, "uk", "Відповідей DHT: 1 · Неперевірених адрес: 1"),
            (self.header, "en", "DHT replies: 1 · Unverified candidates: 1"),
        ):
            for p2p in (None, Mock(peers={"existing": {}})):
                with self.subTest(control=click.__name__, listener=p2p is not None):
                    self.sock.reset_mock()
                    self.host.swarm_p2p = p2p
                    with patch.object(i18n, "_CURRENT_LANG", lang), patch.object(
                            dht.MainlineDhtClient, "discover_and_announce", autospec=True,
                            side_effect=discover) as lookup:
                        click()
                        self.assertEqual(self.finish(), expected)
                        self.assertIs(lookup.call_args.kwargs["announce"], False)
                    self.assert_lookup_only()
                    if p2p is not None:
                        self.assertEqual(p2p.peers, {"existing": {}})
                        self.assertEqual(p2p.mock_calls, [])

    def test_no_reply_and_socket_failure_are_distinct_and_redacted(self):
        self.sock.recvfrom.side_effect = dht.socket.timeout
        self.header()
        self.assertEqual(self.finish(), i18n.tr("dht.no_reply"))
        dht.socket.socket.side_effect = OSError("private fixture detail")
        self.wallet()
        self.assertEqual(self.finish(), i18n.tr("dht.error"))

    def test_delayed_dns_close_and_timeout_prevent_late_queries_and_ui_results(self):
        for closed in (False, True):
            with self.subTest(closed=closed):
                started = threading.Event()
                release = threading.Event()

                def resolve(hostname):
                    started.set()
                    release.wait(3)
                    return "8.8.8.8"

                self.dns.side_effect = resolve
                self.dns.reset_mock()
                self.status.winfo_exists.return_value = not closed
                try:
                    self.wallet()
                    self.assertTrue(started.wait(1))
                    self.host.after.assert_called()
                    poll = self.host.after.call_args.args[1]
                    self.status.configure.reset_mock()
                    if closed:
                        poll()
                        self.status.configure.assert_not_called()
                    else:
                        with patch.object(ui.time, "monotonic", return_value=float("inf")):
                            poll()
                        self.assertEqual(self.status.configure.call_args.kwargs["text"], i18n.tr("dht.timeout"))
                    self.status = Mock()
                    self.header()
                    self.assertEqual(self.status.configure.call_args.kwargs["text"], i18n.tr("dht.busy"))
                    self.dns.assert_called_once()
                finally:
                    release.set()
                    ui._worker.join(2)
                self.sock.sendto.assert_not_called()
