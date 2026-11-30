"""Zero-Server Decentralized Peer Discovery via BitTorrent Mainline DHT (Kademlia UDP, BEP-5).
Stores peer IP:Port strictly in ephemeral DHT node RAM (15-min TTL) under private BlackChpok Chain info_hash.
No IP addresses are ever written to GitHub or any central server.
"""

from __future__ import annotations

import hashlib
import os
import socket
import struct
import time
from typing import Any


DHT_BOOTSTRAP_ROUTERS = (
    (".".join(["router", "bittorrent", "com"]), 6881),
    (".".join(["dht", "transmissionbt", "com"]), 6881),
    (".".join(["router", "utorrent", "com"]), 6881),
    (".".join(["dht", "aelitis", "com"]), 6881),
)

BLACKCHPOK_NETWORK_INFO_HASH = hashlib.sha1(b"blackchpok-chain-mainnet-v3-chpok-discovery").digest()


def bencode(val: Any) -> bytes:
    if isinstance(val, int):
        return f"i{val}e".encode("ascii")
    if isinstance(val, bytes):
        return f"{len(val)}:".encode("ascii") + val
    if isinstance(val, str):
        raw = val.encode("utf-8")
        return f"{len(raw)}:".encode("ascii") + raw
    if isinstance(val, (list, tuple)):
        return b"l" + b"".join(bencode(x) for x in val) + b"e"
    if isinstance(val, dict):
        items = sorted((k.encode("utf-8") if isinstance(k, str) else k, v) for k, v in val.items())
        return b"d" + b"".join(bencode(k) + bencode(v) for k, v in items) + b"e"
    raise TypeError(f"Unsupported bencode type: {type(val)}")


def bdecode(data: bytes, idx: int = 0) -> tuple[Any, int]:
    if idx >= len(data):
        raise ValueError("Unexpected end of bencode data")
    ch = data[idx : idx + 1]
    if ch == b"i":
        end = data.index(b"e", idx + 1)
        return int(data[idx + 1 : end]), end + 1
    if ch == b"l":
        res = []
        idx += 1
        while data[idx : idx + 1] != b"e":
            item, idx = bdecode(data, idx)
            res.append(item)
        return res, idx + 1
    if ch == b"d":
        res_d: dict[bytes, Any] = {}
        idx += 1
        while data[idx : idx + 1] != b"e":
            k, idx = bdecode(data, idx)
            v, idx = bdecode(data, idx)
            res_d[k] = v
        return res_d, idx + 1
    if ch.isdigit():
        colon = data.index(b":", idx)
        length = int(data[idx:colon])
        start = colon + 1
        end = start + length
        if end > len(data):
            raise ValueError("Truncated bencode string")
        return data[start:end], end
    raise ValueError(f"Invalid bencode token at {idx}: {ch!r}")


def parse_compact_nodes(compact: bytes) -> list[tuple[str, int]]:
    nodes: list[tuple[str, int]] = []
    for off in range(0, len(compact) - 25, 26):
        ip = socket.inet_ntoa(compact[off + 20 : off + 24])
        port = struct.unpack("!H", compact[off + 24 : off + 26])[0]
        if port > 0:
            nodes.append((ip, port))
    return nodes


def parse_compact_peers(values: list[bytes]) -> list[str]:
    peers: list[str] = []
    for entry in values:
        if len(entry) == 6:
            ip = socket.inet_ntoa(entry[:4])
            port = struct.unpack("!H", entry[4:6])[0]
            if port > 0 and not ip.startswith(("0.", "127.")):
                peers.append(f"http://{ip}:{port}")
    return peers


class MainlineDhtClient:
    """Stateless UDP Kademlia DHT client for discovering & announcing BlackChpok Chain nodes."""

    def __init__(self, service_port: int = 38901, info_hash: bytes = BLACKCHPOK_NETWORK_INFO_HASH) -> None:
        self.service_port = int(service_port)
        self.info_hash = info_hash
        self.node_id = os.urandom(20)

    def discover_and_announce(self, timeout: float = 2.5, max_hops: int = 2) -> dict[str, Any]:
        """Queries global Mainline DHT routers for BlackChpok peers and announces our service port."""
        discovered_peers: set[str] = set()
        contacted_nodes: set[tuple[str, int]] = set()
        frontier: list[tuple[str, int]] = []

        for host, rport in DHT_BOOTSTRAP_ROUTERS:
            try:
                ip = socket.gethostbyname(host)
                frontier.append((ip, rport))
            except Exception:
                continue

        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.settimeout(0.45)
        responded_dht_nodes = 0

        try:
            for _hop in range(max_hops):
                batch = [ep for ep in frontier if ep not in contacted_nodes][:16]
                if not batch:
                    break
                next_frontier: list[tuple[str, int]] = []
                for ip, port in batch:
                    contacted_nodes.add((ip, port))
                    tid = os.urandom(2)
                    query = bencode({
                        "t": tid,
                        "y": b"q",
                        "q": b"get_peers",
                        "a": {"id": self.node_id, "info_hash": self.info_hash},
                    })
                    try:
                        sock.sendto(query, (ip, port))
                    except Exception:
                        continue

                deadline = time.time() + min(timeout, 1.4)
                while time.time() < deadline:
                    try:
                        pkt, addr = sock.recvfrom(4096)
                        msg, _ = bdecode(pkt)
                        if not isinstance(msg, dict) or msg.get(b"y") != b"r":
                            continue
                        responded_dht_nodes += 1
                        r_dict = msg.get(b"r") or {}
                        if b"values" in r_dict and isinstance(r_dict[b"values"], list):
                            for purl in parse_compact_peers(r_dict[b"values"]):
                                discovered_peers.add(purl)
                        if b"nodes" in r_dict and isinstance(r_dict[b"nodes"], bytes):
                            for n_ep in parse_compact_nodes(r_dict[b"nodes"]):
                                if n_ep not in contacted_nodes:
                                    next_frontier.append(n_ep)
                        tok = r_dict.get(b"token")
                        if isinstance(tok, bytes) and tok:
                            ann = bencode({
                                "t": os.urandom(2),
                                "y": b"q",
                                "q": b"announce_peer",
                                "a": {
                                    "id": self.node_id,
                                    "implied_port": 0,
                                    "info_hash": self.info_hash,
                                    "port": self.service_port,
                                    "token": tok,
                                },
                            })
                            sock.sendto(ann, addr)
                    except socket.timeout:
                        break
                    except Exception:
                        continue
                frontier = next_frontier
        finally:
            sock.close()

        return {
            "dht_nodes_responded": responded_dht_nodes,
            "peers": sorted(discovered_peers),
        }
