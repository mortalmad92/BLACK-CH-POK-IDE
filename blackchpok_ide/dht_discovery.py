# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: NET-01 bounded cancellation polling, strict datagram admission and successful-send counters.
# Remaining: OS DNS deadline, authenticated peer admission and physical network tests.
"""Zero-Server Decentralized Peer Discovery via BitTorrent Mainline DHT (Kademlia UDP, BEP-5).
Public DHT endpoints are untrusted discovery hints, not authenticated peers.
The network info hash is public; remote routers may retain announced endpoints.
"""

from __future__ import annotations

import hashlib
import ipaddress
import os
import re
import socket
import struct
import time
from typing import Any, Callable


DHT_BOOTSTRAP_ROUTERS = (
    (".".join(["router", "bittorrent", "com"]), 6881),
    (".".join(["dht", "transmissionbt", "com"]), 6881),
    (".".join(["router", "utorrent", "com"]), 6881),
    (".".join(["dht", "aelitis", "com"]), 6881),
)

BLACKCHPOK_NETWORK_INFO_HASH = hashlib.sha1(b"blackchpok-chain-mainnet-v3-chpok-discovery").digest()


MAX_DATAGRAM = 4096
MAX_COMPACT_PEERS = 128


def bencode(val: Any) -> bytes:
    if type(val) is int:
        return f"i{val}e".encode("ascii")
    if isinstance(val, bytes):
        return f"{len(val)}:".encode("ascii") + val
    if isinstance(val, str):
        raw = val.encode("utf-8")
        return f"{len(raw)}:".encode("ascii") + raw
    if isinstance(val, (list, tuple)):
        return b"l" + b"".join(bencode(x) for x in val) + b"e"
    if isinstance(val, dict):
        entries={}
        for key,value in val.items():
            key=key.encode("utf-8") if isinstance(key,str) else key
            if type(key) is not bytes or key in entries:
                raise ValueError("Invalid bencode key")
            entries[key]=value
        return b"d"+b"".join(bencode(k)+bencode(entries[k]) for k in sorted(entries))+b"e"
    raise TypeError(f"Unsupported bencode type: {type(val)}")


def bdecode(data: bytes, idx: int = 0, depth: int = 0) -> tuple[Any, int]:
    if (type(data) is not bytes or len(data) > MAX_DATAGRAM or depth > 24
            or type(idx) is not int or idx < 0 or idx >= len(data)):
        raise ValueError("Unexpected end of bencode data")
    ch = data[idx : idx + 1]
    if ch == b"i":
        end = data.index(b"e", idx + 1)
        token=data[idx+1:end]
        if len(token)>21 or not re.fullmatch(rb"(?:0|-?[1-9][0-9]*)",token):
            raise ValueError("Invalid bencode integer")
        return int(token),end+1
    if ch == b"l":
        res = []
        idx += 1
        while data[idx : idx + 1] != b"e":
            item, idx = bdecode(data, idx, depth + 1)
            res.append(item)
        return res, idx + 1
    if ch == b"d":
        res_d: dict[bytes, Any] = {}
        idx += 1
        while data[idx : idx + 1] != b"e":
            k, idx = bdecode(data, idx, depth + 1)
            v, idx = bdecode(data, idx, depth + 1)
            if not isinstance(k, bytes) or k in res_d:
                raise ValueError("Invalid or duplicate dictionary key")
            res_d[k] = v
        return res_d, idx + 1
    if ch.isdigit():
        colon = data.index(b":", idx)
        token=data[idx:colon]
        if len(token)>9 or not re.fullmatch(rb"(?:0|[1-9][0-9]*)",token):
            raise ValueError("Invalid bencode length")
        length=int(token)
        start = colon + 1
        end = start + length
        if end > len(data):
            raise ValueError("Truncated bencode string")
        return data[start:end], end
    raise ValueError(f"Invalid bencode token at {idx}: {ch!r}")


def _public(ip):
    address=ipaddress.ip_address(ip)
    return address.is_global and not address.is_multicast and not address.is_reserved


def parse_compact_nodes(compact: bytes) -> list[tuple[str, int]]:
    if type(compact) is not bytes or len(compact) > MAX_DATAGRAM or len(compact)%26:
        return []
    nodes: list[tuple[str, int]] = []
    for off in range(0, len(compact) - 25, 26):
        ip = socket.inet_ntoa(compact[off + 20 : off + 24])
        port = struct.unpack("!H", compact[off + 24 : off + 26])[0]
        if port > 0 and _public(ip):
            nodes.append((ip, port))
    return nodes


def parse_compact_peers(values: list[bytes]) -> list[str]:
    peers: list[str] = []
    if not isinstance(values, (list, tuple)):
        return peers
    for entry in values[:MAX_COMPACT_PEERS]:
        if isinstance(entry, bytes) and len(entry) == 6:
            ip = socket.inet_ntoa(entry[:4])
            port = struct.unpack("!H", entry[4:6])[0]
            if port > 0 and _public(ip):
                peers.append(f"http://{ip}:{port}")
    return peers


class MainlineDhtClient:
    """Stateless UDP Kademlia DHT client for discovering & announcing BlackChpok Chain nodes."""

    def __init__(self, service_port: int = 38901, info_hash: bytes = BLACKCHPOK_NETWORK_INFO_HASH) -> None:
        if type(service_port) is not int or not 1<=service_port<=65535 or type(info_hash) is not bytes or len(info_hash)!=20:
            raise ValueError("Invalid DHT parameters")
        self.service_port=service_port
        self.info_hash = info_hash
        self.node_id = os.urandom(20)

    def discover_and_announce(self, timeout: float = 2.5, max_hops: int = 2,
                              *, announce: bool = False,
                              cancelled: Callable[[], bool] = lambda: False) -> dict[str, Any]:
        """Discover untrusted candidates. Announcing requires explicit opt-in."""
        if not 1 <= self.service_port <= 65535 or len(self.info_hash) != 20:
            raise ValueError("Invalid DHT parameters")
        if type(timeout) not in (int,float) or not 0.1<=timeout<=10 or type(max_hops) is not int or not 1<=max_hops<=8:
            raise ValueError("Invalid DHT scan bounds")
        peers = set()
        contacted = set()
        queried = set()
        responded = set()
        frontier = []
        for host, port in DHT_BOOTSTRAP_ROUTERS:
            if cancelled():
                break
            try:
                ip = socket.gethostbyname(host)
                if _public(ip):
                    frontier.append((ip, port))
            except OSError:
                continue
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            for _ in range(max_hops):
                if cancelled():
                    break
                batch = list(dict.fromkeys(ep for ep in frontier if ep not in contacted))[:16]
                if not batch:
                    break
                frontier=list(dict.fromkeys(ep for ep in frontier if ep not in contacted and ep not in batch))[:128]
                pending = {}
                deadline = time.monotonic() + timeout
                for ep in batch:
                    contacted.add(ep)
                    tid = os.urandom(8)
                    query = bencode({"t": tid, "y": b"q", "q": b"get_peers",
                        "a": {"id": self.node_id, "info_hash": self.info_hash}})
                    try:
                        remaining = deadline - time.monotonic()
                        if cancelled() or remaining <= 0:
                            break
                        sock.settimeout(remaining)
                        sock.sendto(query, ep)
                        queried.add(ep)
                        pending[(ep, tid)] = True
                    except OSError:
                        continue
                packets = 0
                while pending and packets < 128 and not cancelled():
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        break
                    wait=min(remaining,0.25)
                    sock.settimeout(wait)
                    started=time.monotonic()
                    try:
                        pkt, addr = sock.recvfrom(MAX_DATAGRAM + 1)
                    except socket.timeout:
                        if time.monotonic()-started<wait*0.5:
                            break
                        continue
                    except OSError:
                        break
                    packets += 1
                    if len(pkt) > MAX_DATAGRAM:
                        continue
                    try:
                        msg, end = bdecode(pkt)
                        if (end != len(pkt) or not isinstance(msg, dict) or msg.get(b"y") != b"r"
                                or not isinstance(msg.get(b"t"), bytes)
                                or (addr, msg[b"t"]) not in pending):
                            continue
                        result = msg.get(b"r")
                        if not isinstance(result, dict) or not isinstance(result.get(b"id"), bytes) or len(result[b"id"]) != 20:
                            continue
                        del pending[(addr, msg[b"t"])]
                        responded.add(addr)
                        values = result.get(b"values")
                        if isinstance(values, list):
                            peers.update(parse_compact_peers(values[:128]))
                            if len(peers)>512:
                                peers=set(sorted(peers)[:512])
                        nodes = result.get(b"nodes")
                        if isinstance(nodes, bytes) and len(nodes) % 26 == 0:
                            frontier.extend(ep for ep in parse_compact_nodes(nodes) if ep not in contacted)
                        frontier=list(dict.fromkeys(frontier))[:128]
                        token = result.get(b"token")
                        if (announce is True and not cancelled() and time.monotonic() < deadline
                                and isinstance(token, bytes) and 0 < len(token) <= 256):
                            sock.settimeout(max(0.001, deadline - time.monotonic()))
                            sock.sendto(bencode({"t": os.urandom(8), "y": b"q",
                                "q": b"announce_peer", "a": {"id": self.node_id,
                                "implied_port": 0, "info_hash": self.info_hash,
                                "port": self.service_port, "token": token}}), addr)
                    except (ValueError, TypeError, OSError, RecursionError):
                        continue
        return {"nodes_queried": len(queried), "nodes_attempted": len(contacted),
                "dht_nodes_responded": len(responded),
                "peers": sorted(peers)[:512], "reachability_verified": False}
