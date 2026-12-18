# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: NET-01 LIGHT-05 strict bounded datagrams, compact hints and bounded send/receive work.
# Remaining: DNS deadline, authenticated peer admission and real dual-stack network tests.
"""Zero-Server Decentralized Peer Discovery via BitTorrent Mainline DHT.

Kademlia UDP (BEP-5) with dual-stack IPv4 + IPv6 compact format (BEP-32).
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
from typing import Any


DHT_BOOTSTRAP_ROUTERS = (
    (".".join(["router", "bittorrent", "com"]), 6881),
    (".".join(["dht", "transmissionbt", "com"]), 6881),
    (".".join(["router", "utorrent", "com"]), 6881),
    (".".join(["dht", "aelitis", "com"]), 6881),
    (".".join(["dht", "libtorrent", "org"]), 6881),
    (".".join(["dht", "libtorrent", "org"]), 25401),
)

# Optional static seeds (host, port). Host may be a literal IPv6 address.
# Left empty by default — public dual-stack bootstrap AAAA records are rare.
# Operators with known good IPv6 DHT nodes may extend this list locally.
DHT_STATIC_BOOTSTRAP_V6: tuple[tuple[str, int], ...] = ()

BLACKCHPOK_NETWORK_INFO_HASH = hashlib.sha1(b"blackchpok-light-reachability-test-v1").digest()

# Compact node sizes (BEP-5 / BEP-32)
NODE_V4 = 26   # 20 id + 4 ip + 2 port
NODE_V6 = 38   # 20 id + 16 ip + 2 port
PEER_V4 = 6    # 4 ip + 2 port
PEER_V6 = 18   # 16 ip + 2 port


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
        keys = {}
        for key, value in val.items():
            encoded = key.encode("utf-8") if isinstance(key, str) else key
            if not isinstance(encoded, bytes) or encoded in keys:
                raise ValueError("Invalid or duplicate dictionary key")
            keys[encoded] = value
        return b"d" + b"".join(bencode(k) + bencode(keys[k]) for k in sorted(keys)) + b"e"
    raise TypeError(f"Unsupported bencode type: {type(val)}")


def bdecode(data: bytes, idx: int = 0, depth: int = 0) -> tuple[Any, int]:
    if (type(data) is not bytes or len(data) > MAX_DATAGRAM or depth > 24
            or type(idx) is not int or idx < 0 or idx >= len(data)):
        raise ValueError("Unexpected end of bencode data")
    ch = data[idx : idx + 1]
    if ch == b"i":
        end = data.index(b"e", idx + 1)
        token = data[idx + 1 : end]
        if len(token) > 21 or not re.fullmatch(rb"(?:0|-?[1-9][0-9]*)", token):
            raise ValueError("Invalid bencode integer")
        return int(token), end + 1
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
        token = data[idx:colon]
        if len(token) > 9 or not re.fullmatch(rb"(?:0|[1-9][0-9]*)", token):
            raise ValueError("Invalid bencode string length")
        length = int(token)
        start = colon + 1
        end = start + length
        if end > len(data):
            raise ValueError("Truncated bencode string")
        return data[start:end], end
    raise ValueError(f"Invalid bencode token at {idx}: {ch!r}")


def _is_global(ip: str) -> bool:
    try:
        address = ipaddress.ip_address(ip)
        if isinstance(address, ipaddress.IPv6Address) and address.ipv4_mapped is not None:
            return False
        return address.is_global and not address.is_multicast and not address.is_reserved
    except ValueError:
        return False


def parse_compact_nodes_v4(compact: bytes) -> list[tuple[str, int]]:
    """Parse BEP-5 IPv4 compact node info (26 bytes each)."""
    nodes: list[tuple[str, int]] = []
    if type(compact) is not bytes or len(compact) > MAX_DATAGRAM or len(compact) % NODE_V4 != 0:
        return nodes
    for off in range(0, len(compact), NODE_V4):
        try:
            ip = socket.inet_ntoa(compact[off + 20 : off + 24])
            port = struct.unpack("!H", compact[off + 24 : off + 26])[0]
            if port > 0 and _is_global(ip):
                nodes.append((ip, port))
        except (OSError, struct.error, ValueError):
            continue
    return nodes


def parse_compact_nodes_v6(compact: bytes) -> list[tuple[str, int]]:
    """Parse BEP-32 IPv6 compact node info (38 bytes each)."""
    nodes: list[tuple[str, int]] = []
    if type(compact) is not bytes or len(compact) > MAX_DATAGRAM or len(compact) % NODE_V6 != 0:
        return nodes
    for off in range(0, len(compact), NODE_V6):
        try:
            ip = socket.inet_ntop(socket.AF_INET6, compact[off + 20 : off + 36])
            port = struct.unpack("!H", compact[off + 36 : off + 38])[0]
            if port > 0 and _is_global(ip):
                nodes.append((ip, port))
        except (OSError, struct.error, ValueError):
            continue
    return nodes


def parse_compact_peers(values: list[bytes]) -> list[str]:
    """Parse mixed IPv4 (6-byte) and IPv6 (18-byte) compact peer values."""
    peers: list[str] = []
    if not isinstance(values, (list, tuple)):
        return peers
    for entry in values[:MAX_COMPACT_PEERS]:
        if not isinstance(entry, bytes):
            continue
        try:
            if len(entry) == PEER_V4:
                ip = socket.inet_ntoa(entry[:4])
                port = struct.unpack("!H", entry[4:6])[0]
                if port > 0 and _is_global(ip):
                    peers.append(f"{ip}:{port}")
            elif len(entry) == PEER_V6:
                ip = socket.inet_ntop(socket.AF_INET6, entry[:16])
                port = struct.unpack("!H", entry[16:18])[0]
                if port > 0 and _is_global(ip):
                    peers.append(f"[{ip}]:{port}")
        except (OSError, struct.error, ValueError):
            continue
    return peers


def _resolve_bootstrap(family: int) -> tuple[list[tuple[str, int]], str]:
    """Resolve bootstrap hostnames for the requested address family.

    Returns (endpoints, status) where status is one of:
      resolved | empty_dns | socket_unsupported
    """
    endpoints: list[tuple[str, int]] = []
    seen: set[tuple[str, int]] = set()

    # Static seeds first (useful for IPv6 when public AAAA is missing).
    static = DHT_STATIC_BOOTSTRAP_V6 if family == socket.AF_INET6 else ()
    for host, port in static:
        try:
            if family == socket.AF_INET6:
                # Accept literal IPv6 or hostname.
                try:
                    ipaddress.IPv6Address(host.split("%")[0])
                    ip = host.split("%")[0]
                    if _is_global(ip):
                        ep = (ip, int(port))
                        if ep not in seen:
                            seen.add(ep)
                            endpoints.append(ep)
                        continue
                except ValueError:
                    pass
            infos = socket.getaddrinfo(host, port, family, socket.SOCK_DGRAM)
            for info in infos:
                ip = info[4][0]
                if "%" in ip:
                    ip = ip.split("%", 1)[0]
                if not _is_global(ip):
                    continue
                ep = (ip, int(port))
                if ep not in seen:
                    seen.add(ep)
                    endpoints.append(ep)
        except OSError:
            continue

    for host, port in DHT_BOOTSTRAP_ROUTERS:
        try:
            infos = socket.getaddrinfo(host, port, family, socket.SOCK_DGRAM)
        except OSError:
            continue
        for info in infos:
            ip = info[4][0]
            if "%" in ip:
                ip = ip.split("%", 1)[0]
            if not _is_global(ip):
                continue
            ep = (ip, int(port))
            if ep not in seen:
                seen.add(ep)
                endpoints.append(ep)

    if endpoints:
        return endpoints, "resolved"
    return [], "empty_dns"


def _normalize_addr(addr: tuple) -> tuple[str, int]:
    """Normalize recvfrom address to (ip, port), stripping IPv6 scope."""
    ip = addr[0]
    port = addr[1]
    if "%" in ip:
        ip = ip.split("%", 1)[0]
    return (ip, port)


class MainlineDhtClient:
    """Stateless dual-stack UDP Kademlia DHT client for BlackChpok Light Node."""

    def __init__(
        self,
        service_port: int = 39931,
        info_hash: bytes = BLACKCHPOK_NETWORK_INFO_HASH,
    ) -> None:
        if type(service_port) is not int or not 1 <= service_port <= 65535:
            raise ValueError("Invalid service port")
        if type(info_hash) is not bytes or len(info_hash) != 20:
            raise ValueError("Invalid DHT info hash")
        self.service_port = service_port
        self.info_hash = info_hash
        self.node_id = os.urandom(20)

    def _scan_family(
        self,
        family: int,
        timeout: float,
        max_hops: int,
        announce: bool,
    ) -> dict[str, Any]:
        """Bounded discovery for a single address family.

        nodes_queried counts successful UDP sends; only correlated replies
        count as responded. Neither counter establishes peer reachability.
        """
        family_name = "ipv6" if family == socket.AF_INET6 else "ipv4"
        peers: set[str] = set()
        attempted: set[tuple[str, int]] = set()
        queried: set[tuple[str, int]] = set()
        responded: set[tuple[str, int]] = set()
        frontier, bootstrap_status = _resolve_bootstrap(family)
        bootstrap_count = len(frontier)

        try:
            sock = socket.socket(family, socket.SOCK_DGRAM)
        except OSError:
            return {
                "nodes_queried": 0,
                "dht_nodes_responded": 0,
                "peers": [],
                "family": family_name,
                "bootstrap_status": "socket_unsupported",
                "bootstrap_endpoints": 0,
            }

        try:
            if family == socket.AF_INET6 and hasattr(socket, "IPV6_V6ONLY"):
                try:
                    sock.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
                except OSError:
                    pass

            # BEP-32: request both compact forms when speaking to dual-stack nodes.
            want = [b"n4", b"n6"]

            for _ in range(max_hops):
                batch = list(
                    dict.fromkeys(ep for ep in frontier if ep not in attempted)
                )[:16]
                if not batch:
                    break
                frontier = [ep for ep in dict.fromkeys(frontier)
                            if ep not in attempted and ep not in batch][:128]
                pending: dict[tuple[tuple[str, int], bytes], bool] = {}
                deadline = time.monotonic() + timeout

                for ep in batch:
                    # Failed sends still consume this scan's attempt budget
                    # and must not be retried through another advertisement.
                    attempted.add(ep)
                    tid = os.urandom(8)
                    query = bencode(
                        {
                            "t": tid,
                            "y": b"q",
                            "q": b"get_peers",
                            "a": {
                                "id": self.node_id,
                                "info_hash": self.info_hash,
                                "want": want,
                            },
                        }
                    )
                    try:
                        remaining = deadline - time.monotonic()
                        if remaining <= 0:
                            break
                        sock.settimeout(remaining)
                        sock.sendto(query, ep)
                        queried.add(ep)
                        pending[(ep, tid)] = True
                    except OSError:
                        continue

                packets = 0
                while pending and packets < 128:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        break
                    sock.settimeout(remaining)
                    try:
                        pkt, addr = sock.recvfrom(MAX_DATAGRAM + 1)
                    except socket.timeout:
                        break
                    except OSError:
                        break
                    packets += 1
                    if len(pkt) > MAX_DATAGRAM:
                        continue
                    try:
                        msg, end = bdecode(pkt)
                        norm = _normalize_addr(addr)
                        if (
                            end != len(pkt)
                            or not isinstance(msg, dict)
                            or msg.get(b"y") != b"r"
                            or not isinstance(msg.get(b"t"), bytes)
                            or (norm, msg[b"t"]) not in pending
                        ):
                            continue
                        result = msg.get(b"r")
                        if (
                            not isinstance(result, dict)
                            or not isinstance(result.get(b"id"), bytes)
                            or len(result[b"id"]) != 20
                        ):
                            continue
                        del pending[(norm, msg[b"t"])]
                        responded.add(norm)

                        values = result.get(b"values")
                        if isinstance(values, list):
                            peers.update(parse_compact_peers(values[:128]))
                            if len(peers) > 512:
                                peers = set(sorted(peers)[:512])

                        # A family-specific socket cannot query the other
                        # family's candidates. Filter before the next bounded
                        # batch so unusable hints cannot crowd out valid ones.
                        nodes = result.get(b"nodes")
                        if (family == socket.AF_INET and isinstance(nodes, bytes)
                                and len(nodes) % NODE_V4 == 0):
                            frontier.extend(
                                ep
                                for ep in parse_compact_nodes_v4(nodes)
                                if ep not in attempted
                            )

                        nodes6 = result.get(b"nodes6")
                        if (family == socket.AF_INET6 and isinstance(nodes6, bytes)
                                and len(nodes6) % NODE_V6 == 0):
                            frontier.extend(
                                ep
                                for ep in parse_compact_nodes_v6(nodes6)
                                if ep not in attempted
                            )

                        # Retain a bounded, deduplicated candidate frontier.
                        frontier = list(dict.fromkeys(frontier))[:128]
                        token = result.get(b"token")
                        if (
                            announce is True
                            and time.monotonic() < deadline
                            and isinstance(token, bytes)
                            and 0 < len(token) <= 256
                        ):
                            announce_msg = bencode(
                                {
                                    "t": os.urandom(8),
                                    "y": b"q",
                                    "q": b"announce_peer",
                                    "a": {
                                        "id": self.node_id,
                                        "implied_port": 0,
                                        "info_hash": self.info_hash,
                                        "port": self.service_port,
                                        "token": token,
                                    },
                                }
                            )
                            try:
                                sock.settimeout(max(0.001, deadline - time.monotonic()))
                                sock.sendto(announce_msg, norm)
                            except OSError:
                                pass
                    except (ValueError, TypeError, OSError, RecursionError):
                        continue
        finally:
            sock.close()

        return {
            "nodes_queried": len(queried),
            "dht_nodes_responded": len(responded),
            "peers": sorted(peers)[:512],
            "family": family_name,
            "bootstrap_status": bootstrap_status,
            "bootstrap_endpoints": bootstrap_count,
        }

    def discover_and_announce(
        self,
        timeout: float = 2.5,
        max_hops: int = 2,
        *,
        announce: bool = False,
    ) -> dict[str, Any]:
        """Discover untrusted candidates on both families. Only literal True announces a port."""
        if not 1 <= self.service_port <= 65535 or len(self.info_hash) != 20:
            raise ValueError("Invalid DHT parameters")
        if (type(timeout) not in (int, float) or not 0.1 <= timeout <= 10
                or type(max_hops) is not int or not 1 <= max_hops <= 8):
            raise ValueError("Invalid DHT scan bounds")

        v4 = self._scan_family(socket.AF_INET, timeout, max_hops, announce)
        v6 = self._scan_family(socket.AF_INET6, timeout, max_hops, announce)

        all_peers = sorted(set(v4["peers"]) | set(v6["peers"]))[:512]
        total_queried = v4["nodes_queried"] + v6["nodes_queried"]
        total_responded = v4["dht_nodes_responded"] + v6["dht_nodes_responded"]

        return {
            "nodes_queried": total_queried,
            "dht_nodes_responded": total_responded,
            "nodes_queried_ipv4": v4["nodes_queried"],
            "nodes_responded_ipv4": v4["dht_nodes_responded"],
            "nodes_queried_ipv6": v6["nodes_queried"],
            "nodes_responded_ipv6": v6["dht_nodes_responded"],
            "bootstrap_status_ipv4": v4.get("bootstrap_status", "unknown"),
            "bootstrap_endpoints_ipv4": v4.get("bootstrap_endpoints", 0),
            "bootstrap_status_ipv6": v6.get("bootstrap_status", "unknown"),
            "bootstrap_endpoints_ipv6": v6.get("bootstrap_endpoints", 0),
            "peers": all_peers,
            "peers_ipv4": v4["peers"],
            "peers_ipv6": v6["peers"],
            "reachability_verified": False,
            "address_families": ["ipv4", "ipv6"],
        }
