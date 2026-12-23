"""BlackChpok Chain (CHPOK), Global NeuroMesh GPU Swarm, 2FA TOTP, Passkey & Owner Governance."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import logging
import math
import os
import platform
import re
import secrets
import shutil
import struct
import subprocess
import tempfile
import threading
import time
from dataclasses import asdict, dataclass
from functools import lru_cache
from pathlib import Path
from typing import Any

MIN_DISCRETE_VRAM_GB = 6.0

MAX_SUPPLY_CHPOK = 21_000_000.0
HALVING_INTERVAL_CHPOK = 2_100_000.0

# Canonical public Ed25519 key derived from the existing owner credential.
# Public-only correction: never derive or trust a consensus key from an incoming
# block, a mutable wallet setting, or an unverified local owner file.
OWNER_PUBLIC_KEY_HEX = "7eb67c2b757f40cf1a918a135a776b8e8a166868607d06ab803154c30a788146"



MAX_PHYSICAL_TPS = 350.0



def gpu_vram_tier(vram_gb: float) -> str:
    v = float(vram_gb or 0.0)
    if v >= 40.0:
        return "tier_48gb_plus"
    if v >= 20.0:
        return "tier_24gb"
    if v >= 15.0:
        return "tier_16gb"
    if v >= 10.0:
        return "tier_12gb"
    return "tier_8gb"


class AdaptiveTpsTelemetry:
    """Real-time median GPU inference speed tracker (strictly real measurements, zero hardcoded baselines)."""

    def __init__(self, max_samples: int = 200) -> None:
        self._lock = threading.Lock()
        if type(max_samples) is not int or not 1 <= max_samples <= 1000:
            raise ValueError("Invalid telemetry sample limit")
        self.max_samples = max_samples
        self._samples: dict[str, list[float]] = {}
        self._gpu_model_samples: dict[str, list[float]] = {}
        self._peer_samples: dict[str, list[float]] = {}
        self._peer_gpu_model_samples: dict[str, list[float]] = {}
        # No wallet, filesystem or credential access at import/construction.
        self._storage_path: Path | None = None
        self._storage_key: bytes | None = None

    def _sign_samples(self, payload: dict) -> str:
        if self._storage_key is None:
            return ""
        canon = json.dumps(payload, sort_keys=True, separators=(",", ":"), allow_nan=False)
        return hmac.new(self._storage_key, b"TPS_TELEMETRY_V2:" + canon.encode("utf-8"),
                        hashlib.sha256).hexdigest()

    def enable_persistence(self, directory: Path, key: bytes) -> None:
        """Attach an explicit local telemetry store with an independent 256-bit key.

        The caller owns key provisioning and directory access. No implicit
        wallet lookup, migration, key creation or fallback is permitted.
        """
        if not isinstance(key, bytes) or len(key) != 32:
            raise ValueError("Expected independent 256-bit telemetry key")
        path = Path(directory) / "tps_telemetry_v2.json"
        with self._lock:
            if self._storage_path is not None:
                raise RuntimeError("Telemetry storage already attached")
            if self._samples or self._gpu_model_samples:
                raise RuntimeError("Attach telemetry storage before recording samples")
            self._storage_key = key
            try:
                if path.is_symlink():
                    raise ValueError("Invalid telemetry path")
                if path.exists():
                    import stat
                    if not stat.S_ISREG(path.stat().st_mode):
                        raise ValueError("Invalid telemetry record type")
                    with path.open("rb") as stream:
                        raw = stream.read(2_000_001)
                    if len(raw) > 2_000_000:
                        raise ValueError("Telemetry record too large")
                    envelope = json.loads(raw)
                    payload = envelope["payload"]
                    if (set(envelope) != {"payload", "hmac"}
                            or set(payload) != {"version", "samples", "gpu_models"}
                            or type(payload["version"]) is not int or payload["version"] != 2
                            or not hmac.compare_digest(envelope["hmac"],
                                                       self._sign_samples(payload))):
                        raise ValueError("Invalid telemetry authentication")
                    def validated(mapping):
                        if not isinstance(mapping, dict) or len(mapping) > 64:
                            raise ValueError("Invalid telemetry samples")
                        result = {}
                        for name, values in mapping.items():
                            if (not isinstance(name, str) or len(name) > 96
                                    or not isinstance(values, list)
                                    or len(values) > 1000
                                    or any(type(v) not in (int, float)
                                           or not 0.5 < v <= MAX_PHYSICAL_TPS for v in values)):
                                raise ValueError("Invalid telemetry sample")
                            result[name] = values[-self.max_samples:]
                        return result
                    samples = validated(payload["samples"])
                    models = validated(payload["gpu_models"])
                    self._samples, self._gpu_model_samples = samples, models
                self._storage_path = path
            except Exception:
                self._storage_key = None
                raise ValueError("Telemetry storage unavailable or unauthenticated") from None

    def disable_persistence(self) -> None:
        """Detach the store and its key under the same lock as recording."""
        with self._lock:
            self._storage_path = None
            self._storage_key = None

    def _persist_unlocked(self) -> None:
        if self._storage_path is None:
            return
        from .config import write_json_atomic
        payload = {"version": 2, "samples": self._samples,
                   "gpu_models": self._gpu_model_samples}
        try:
            envelope = {"payload": payload, "hmac": self._sign_samples(payload)}
            # Bound the writer by the same byte limit as the reader.
            if len(json.dumps(envelope, ensure_ascii=False, indent=2).encode("utf-8")) > 2_000_000:
                raise ValueError("Telemetry record too large")
            if self._storage_path.is_symlink():
                raise ValueError("Invalid telemetry path")
            write_json_atomic(self._storage_path, envelope)
        except (OSError, ValueError):
            logging.getLogger(__name__).warning("Local telemetry persistence failed")

    def sample_count(self, vram_gb: float | None = None) -> int:
        with self._lock:
            if vram_gb is None:
                return sum(len(v) for v in self._samples.values())
            return len(self._samples.get(gpu_vram_tier(vram_gb)) or [])

    @staticmethod
    def _valid_tps(tps) -> float | None:
        if type(tps) not in (int, float):
            return None
        try:
            val = round(float(tps), 2)
        except (ValueError, OverflowError):
            return None
        return val if 0.5 < val <= MAX_PHYSICAL_TPS else None

    def _append_unlocked(self, mapping, key, val) -> bool:
        if key not in mapping and len(mapping) >= 64:
            return False
        arr = mapping.setdefault(key, [])
        arr.append(val)
        if len(arr) > self.max_samples:
            del arr[:-self.max_samples]
        return True

    def _record_tier_unlocked(self, tier: str, val: float) -> bool:
        arr = self._samples.get(tier, [])
        cur_med = self._median_unlocked(tier)
        if cur_med is not None and len(arr) >= 5 and val > cur_med * 3.0:
            return False
        return self._append_unlocked(self._samples, tier, val)

    def record_sample(self, vram_gb: float, tps: float) -> None:
        val = self._valid_tps(tps)
        if val is None:
            return
        tier = gpu_vram_tier(vram_gb)
        with self._lock:
            if self._record_tier_unlocked(tier, val):
                self._persist_unlocked()

    def _median_unlocked(self, tier: str) -> float | None:
        arr = sorted(self._samples.get(tier) or [])
        n = len(arr)
        if n == 0:
            return None
        mid = n // 2
        if n % 2 == 1:
            return float(arr[mid])
        return float((arr[mid - 1] + arr[mid]) / 2.0)

    def median_tps(self, vram_gb: float) -> float | None:
        tier = gpu_vram_tier(vram_gb)
        with self._lock:
            med = self._median_unlocked(tier)
            return round(med, 2) if med is not None else None

    def dynamic_max_tps(self, vram_gb: float) -> float:
        med = self.median_tps(vram_gb)
        if med is None:
            return MAX_PHYSICAL_TPS
        return round(min(MAX_PHYSICAL_TPS, max(med * 2.2, 35.0)), 2)

    def export_summary(self) -> dict[str, float]:
        with self._lock:
            out: dict[str, float] = {}
            for t in self._samples:
                m = self._median_unlocked(t)
                if m is not None:
                    out[t] = round(m, 2)
            return out

    @staticmethod
    def _gpu_model_key(gpu_name: str, model_name: str) -> str:
        clean_gpu = re.sub(r"\s+", " ", str(gpu_name or "Discrete GPU")).strip()[:48] or "Discrete GPU"
        clean_mod = re.sub(r"[^A-Za-z0-9._:/-]", "", str(model_name or "local")).strip()[:40] or "local"
        return f"{clean_gpu} :: {clean_mod}"

    def record_gpu_model_sample(self, gpu_name: str, vram_gb: float, model_name: str, tps: float) -> None:
        val = self._valid_tps(tps)
        if val is None:
            return
        tier = gpu_vram_tier(vram_gb)
        key = self._gpu_model_key(gpu_name, model_name)
        with self._lock:
            # One transaction: reject outliers consistently and persist once.
            if self._record_tier_unlocked(tier, val):
                self._append_unlocked(self._gpu_model_samples, key, val)
                self._persist_unlocked()

    def export_detailed_stats(self) -> dict[str, dict[str, Any]]:
        with self._lock:
            out: dict[str, dict[str, Any]] = {}
            for k_gm, arr in self._gpu_model_samples.items():
                s_arr = sorted(arr)
                if not s_arr:
                    continue
                n = len(s_arr)
                med = float(s_arr[n // 2]) if n % 2 == 1 else float((s_arr[n // 2 - 1] + s_arr[n // 2]) / 2.0)
                gpu_part, _, mod_part = k_gm.partition(" :: ")
                out[k_gm] = {"gpu": gpu_part, "model": mod_part or "local", "median_tps": round(med, 2), "peak_tps": round(max(s_arr), 2), "samples": n}
            return out

    def merge_detailed_stats(self, detailed: dict[str, Any]) -> None:
        """Retain bounded peer-reported hints, never local measurements."""
        if not isinstance(detailed, dict):
            return
        from itertools import islice
        with self._lock:
            for k_gm, meta in islice(detailed.items(), 64):
                if not isinstance(k_gm, str) or not isinstance(meta, dict):
                    continue
                val = self._valid_tps(meta.get("median_tps"))
                if val is None:
                    continue
                gpu = meta.get("gpu") or k_gm.partition(" :: ")[0]
                model = meta.get("model") or k_gm.partition(" :: ")[2]
                if not isinstance(gpu, str) or not isinstance(model, str):
                    continue
                self._append_unlocked(self._peer_gpu_model_samples,
                                      self._gpu_model_key(gpu, model), val)

    def merge_peer_summary(self, summary: dict[str, Any]) -> None:
        """Remote aggregates are neither local samples nor admission evidence."""
        if not isinstance(summary, dict):
            return
        tiers = ("tier_8gb", "tier_12gb", "tier_16gb", "tier_24gb", "tier_48gb_plus")
        with self._lock:
            for tier in tiers:
                val = self._valid_tps(summary.get(tier))
                if val is not None:
                    self._append_unlocked(self._peer_samples, tier, val)

    def peer_reported_median_tps(self, vram_gb: float) -> float | None:
        with self._lock:
            arr = sorted(self._peer_samples.get(gpu_vram_tier(vram_gb), ()))
            n = len(arr)
            if not n:
                return None
            return round((arr[(n - 1) // 2] + arr[n // 2]) / 2.0, 2)

    def export_peer_detailed_hints(self) -> dict[str, float]:
        with self._lock:
            return {name: round(sorted(values)[len(values) // 2], 2)
                    for name, values in self._peer_gpu_model_samples.items() if values}


GLOBAL_TPS_TELEMETRY = AdaptiveTpsTelemetry()


def verify_proof_of_inference_work(
    prompt: str,
    response_text: str,
    tokens_computed: int,
    elapsed_sec: float,
    requester_addr: str = "",
    worker_addr: str = "",
    requester_ip: str = "",
    worker_ip: str = "",
    vram_gb: float = 12.0,
) -> tuple[bool, str]:
    """Anti-cheat physics & entropy gate blocking stub workers and wash mining."""
    if requester_addr and worker_addr and requester_addr == worker_addr:
        return False, "Wash mining blocked: requester and worker share the same wallet"
    if requester_ip and worker_ip and not requester_ip.startswith("127.") and requester_ip == worker_ip:
        return False, "Wash mining blocked: requester and worker share the same WAN IP"
    txt = str(response_text or "").strip()
    if len(txt) < 8:
        return False, "Stub output rejected: response too short"
    words = [w.lower() for w in txt.split() if w.strip()]
    if len(words) >= 6 and (len(set(words)) / len(words)) < 0.25:
        return False, "Low-entropy repetitive spam rejected"
    tok = int(tokens_computed or 0)
    dt = max(float(elapsed_sec or 0.0), 1e-6)
    dyn_cap = GLOBAL_TPS_TELEMETRY.dynamic_max_tps(vram_gb)
    if tok >= 30 and (tok / dt) > dyn_cap:
        return False, f"Implausible physical speed for {gpu_vram_tier(vram_gb)} ({tok / dt:.1f} tok/s > dynamic limit {dyn_cap} tok/s): stub worker suspected"
    return True, "OK"


def verify_governance_command(payload: str, signature_hex: str) -> bool:
    """Verifies that a network governance update was signed by the canonical Owner Ed25519 key."""
    if not OWNER_PUBLIC_KEY_HEX or len(OWNER_PUBLIC_KEY_HEX) != 64:
        return False
    return verify_ed25519_signature(OWNER_PUBLIC_KEY_HEX, payload, signature_hex)



def address_from_pubkey(pub_hex: str) -> str:
    """Derives canonical chpok1... address strictly from Ed25519 public key hex."""
    raw = str(pub_hex or "").strip().lower()
    if not re.fullmatch(r"[0-9a-f]{64}", raw):
        return ""
    return "chpok1" + hashlib.sha256(bytes.fromhex(raw)).hexdigest()[:38]

ALLOWED_PCI_VENDORS = {"10DE": "NVIDIA", "1002": "AMD", "8086": "Intel"}
OWNER_TREASURY_ADDRESS = "chpok1owner044705e7ad01b86cbf6bd656e0e2379f"
OWNER_EMAIL_HASH = "e28b4b498a2cd3dcce4e062a4df2eb7d4940628c76025744d6ccfa3a910fd418"
OWNER_PUBLIC_KEY = "044705e7ad01b86cbf6bd656e0e2379f2d76ca3fe192be5ddc0356794c0b86a5"

NVIDIA_ALLOWED_RE = re.compile(r"(rtx\s*(2060|2070|2080|3060|3070|3080|3090|4060|4070|4080|4090|5060|5070|5080|5090|a2000|a4000|a5000|a6000|l4|l40)|gtx\s*(1660|1070|1080)|tesla\s*(t4|v100|a100|h100))", re.I)
AMD_ALLOWED_RE = re.compile(r"(rx\s*(5600|5700|6600|6650|6700|6750|6800|6900|6950|7600|7700|7800|7900|9060|9070)|radeon\s*pro\s*(w6600|w6800|w7700|w7800|w7900)|instinct\s*mi)", re.I)
INTEL_ALLOWED_RE = re.compile(r"(arc\s*(a580|a750|a770|b570|b580|pro\s*a60))", re.I)
INTEGRATED_DENY_RE = re.compile(r"(uhd\s*graphics|iris\s*xe|vega\s*\d+|radeon\(tm\)\s*graphics|microsoft\s*basic|llvmpipe|swiftshader|virtual)", re.I)


@dataclass(frozen=True)
class SwarmGpuVerification:
    eligible: bool
    vendor: str
    gpu_name: str
    vram_gb: float
    backend: str
    hw_fingerprint: str
    reason: str


def _probe_raw_gpus_direct() -> list[dict[str, Any]]:
    found: list[dict[str, Any]] = []
    if platform.system() == "Windows":
        try:
            ps_cmd = "Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM,PNPDeviceID | ConvertTo-Json -Compress"
            raw = subprocess.check_output(["pwsh", "-NoLogo", "-NoProfile", "-Command", ps_cmd], text=True, errors="ignore", timeout=6).strip()
            if raw:
                items = json.loads(raw)
                if isinstance(items, dict):
                    items = [items]
                for it in items or []:
                    name = str(it.get("Name") or "").strip()
                    pnp = str(it.get("PNPDeviceID") or "").upper()
                    ram_b = int(it.get("AdapterRAM") or 0)
                    vram = round(ram_b / (1024 ** 3), 2) if ram_b > 0 else 0.0
                    m = re.search(r"VEN_([0-9A-F]{4})", pnp)
                    found.append({"name": name, "vram_gb": vram, "vendor_id": m.group(1) if m else ""})
        except Exception:
            pass
        try:
            smi = subprocess.check_output(["nvidia-smi", "--query-gpu=name,memory.total", "--format=csv,noheader,nounits"], text=True, errors="ignore", timeout=4).strip()
            for line in smi.splitlines():
                parts = [p.strip() for p in line.split(",")]
                if len(parts) == 2 and parts[1].isdigit():
                    gb = round(float(parts[1]) / 1024.0, 2)
                    for g in found:
                        if "nvidia" in g["name"].lower() or g["vendor_id"] == "10DE":
                            g["name"], g["vram_gb"], g["vendor_id"] = parts[0], max(g["vram_gb"], gb), "10DE"
                    if not any(g["vendor_id"] == "10DE" for g in found):
                        found.append({"name": parts[0], "vram_gb": gb, "vendor_id": "10DE"})
        except Exception:
            pass
    return found


def verify_swarm_eligibility() -> SwarmGpuVerification:
    gpus = _probe_raw_gpus_direct()
    best_reject = "No discrete GPU detected (CPU-only nodes are blocked)."
    for g in gpus:
        name, ven_id, vram = g["name"], g["vendor_id"], float(g["vram_gb"])
        if INTEGRATED_DENY_RE.search(name):
            best_reject = f"Integrated GPU rejected: {name}"
            continue
        vendor = ALLOWED_PCI_VENDORS.get(ven_id, "NVIDIA" if "nvidia" in name.lower() else ("AMD" if "radeon" in name.lower() or "amd" in name.lower() else ("Intel" if "arc" in name.lower() else "")))
        if vendor == "NVIDIA" and NVIDIA_ALLOWED_RE.search(name) and vram >= MIN_DISCRETE_VRAM_GB:
            fp = hashlib.sha256(f"{ven_id}|{name}|{vram}|{platform.node()}".encode()).hexdigest()[:16]
            return SwarmGpuVerification(True, "NVIDIA", name, vram, "CUDA", fp, "Verified NVIDIA CUDA GPU")
        if vendor == "AMD" and AMD_ALLOWED_RE.search(name) and vram >= 3.8:
            fp = hashlib.sha256(f"{ven_id}|{name}|{platform.node()}".encode()).hexdigest()[:16]
            return SwarmGpuVerification(True, "AMD", name, max(vram, 8.0), "Vulkan/ROCm", fp, "Verified AMD RDNA GPU")
        if vendor == "Intel" and INTEL_ALLOWED_RE.search(name) and vram >= 3.8:
            fp = hashlib.sha256(f"{ven_id}|{name}|{platform.node()}".encode()).hexdigest()[:16]
            return SwarmGpuVerification(True, "Intel", name, max(vram, 8.0), "Vulkan/SYCL", fp, "Verified Intel Arc GPU")
        best_reject = f"Unsupported or <6GB VRAM GPU: {name}"
    return SwarmGpuVerification(False, "NONE", "CPU-Only", 0.0, "CPU", "", best_reject)


def generate_totp_secret() -> str:
    return base64.b32encode(secrets.token_bytes(20)).decode("ascii").rstrip("=")


def compute_totp_code(secret_b32: str, timestamp: float | None = None) -> str:
    padded = secret_b32.strip().upper() + "=" * ((8 - len(secret_b32.strip()) % 8) % 8)
    key = base64.b32decode(padded, casefold=True)
    counter = int((timestamp if timestamp is not None else time.time()) // 30)
    digest = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    offset = digest[-1] & 0x0F
    return f"{((struct.unpack('>I', digest[offset:offset + 4])[0] & 0x7FFFFFFF) % 1_000_000):06d}"


def verify_totp_code(secret_b32: str, code: str) -> bool:
    clean = re.sub(r"\D", "", str(code or ""))
    return len(clean) == 6 and bool(secret_b32) and any(hmac.compare_digest(compute_totp_code(secret_b32, time.time() + d), clean) for d in (-120, -90, -60, -30, 0, 30, 60, 90, 120))


def verify_windows_hello_passkey(prompt: str = "Confirm Passkey / Windows Hello") -> tuple[bool, str]:
    if platform.system() != "Windows":
        return False, "Windows Hello is unavailable on this platform."
    try:
        ps = (
            "Add-Type -AssemblyName System.Runtime.WindowsRuntime;"
            "$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { "
            "$_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0];"
            "$op = [Windows.Security.Credentials.UI.UserConsentVerifier,Windows.Security.Credentials.UI,ContentType=WindowsRuntime]::RequestVerificationAsync('"
            + prompt.replace("'", "") + "');"
            "$m = $asTask.MakeGenericMethod([Windows.Security.Credentials.UI.UserConsentVerificationResult]);"
            "$t = $m.Invoke($null, @($op)); $t.Wait(); $t.Result.ToString()"
        )
        p = subprocess.run(["pwsh", "-NoLogo", "-NoProfile", "-Command", ps], capture_output=True, text=True, timeout=45)
        res = (p.stdout or "").strip()
        if p.returncode == 0 and res == "Verified":
            return True, "Windows Hello verified."
        if p.returncode == 0 and res == "Canceled":
            return False, "Passkey verification cancelled by user."
        return False, "Windows Hello could not verify the user."
    except Exception:
        return False, "Windows Hello verification unavailable."


# Version 2 uses standard authenticated encryption and a memory-hard KDF.
# Fixed parameters prevent attacker-controlled memory/time allocations.
_VAULT_V2_AAD = b"BlackChpokIDE:vault:v2:Argon2id:64MiB:3:4:AES-256-GCM"
_VAULT_MAX_B64 = 4 * 1024 * 1024


def _vault_v2_key(passphrase: str, salt: bytes) -> bytes:
    from argon2.low_level import Type, hash_secret_raw
    return hash_secret_raw(passphrase.encode("utf-8"), salt, time_cost=3,
                           memory_cost=65536, parallelism=4, hash_len=32,
                           type=Type.ID, version=19)


def encrypt_cloud_vault(payload: dict[str, Any], passphrase: str) -> str:
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    if not isinstance(payload, dict) or not isinstance(passphrase, str) or not passphrase:
        raise ValueError("Invalid vault input.")
    salt, nonce = secrets.token_bytes(16), secrets.token_bytes(12)
    key = _vault_v2_key(passphrase, salt)
    raw = json.dumps(payload, ensure_ascii=False, allow_nan=False).encode("utf-8")
    if len(raw) > 2 * 1024 * 1024:
        raise ValueError("Vault payload too large.")
    cipher = AESGCM(key).encrypt(nonce, raw, _VAULT_V2_AAD)
    env = {"v": 2, "salt": base64.b64encode(salt).decode("ascii"),
           "nonce": base64.b64encode(nonce).decode("ascii"),
           "cipher": base64.b64encode(cipher).decode("ascii")}
    return base64.b64encode(json.dumps(env).encode("utf-8")).decode("ascii")


def decrypt_cloud_vault(blob_b64: str, passphrase: str) -> dict[str, Any]:
    """Read authenticated v2 or legacy v1. Never write or downgrade on read."""
    try:
        if not isinstance(blob_b64, str) or len(blob_b64) > _VAULT_MAX_B64:
            raise ValueError("Invalid vault size.")
        env = json.loads(base64.b64decode(blob_b64, validate=True).decode("utf-8"))
        if not isinstance(env, dict) or type(env.get("v")) is not int:
            raise ValueError("Invalid vault version.")
        salt = base64.b64decode(env["salt"], validate=True)
        cipher = base64.b64decode(env["cipher"], validate=True)
        if len(salt) != 16:
            raise ValueError("Invalid vault salt.")
        if env["v"] == 2:
            from cryptography.hazmat.primitives.ciphers.aead import AESGCM
            if set(env) != {"v", "salt", "nonce", "cipher"}:
                raise ValueError("Invalid vault envelope.")
            nonce = base64.b64decode(env["nonce"], validate=True)
            if len(nonce) != 12 or len(cipher) < 16:
                raise ValueError("Invalid vault nonce or ciphertext.")
            raw = AESGCM(_vault_v2_key(passphrase, salt)).decrypt(nonce, cipher, _VAULT_V2_AAD)
        elif env["v"] == 1:
            # Existing backups and enrolled authenticator secrets remain readable.
            if set(env) != {"v", "salt", "cipher", "mac"}:
                raise ValueError("Invalid legacy vault envelope.")
            dk = hashlib.pbkdf2_hmac("sha256", passphrase.encode("utf-8"), salt, 200_000, dklen=32)
            if not hmac.compare_digest(hmac.new(dk, salt + cipher, hashlib.sha256).hexdigest(), env["mac"]):
                raise ValueError("Invalid vault password.")
            stream = b"".join(hashlib.sha256(dk + i.to_bytes(4, "big")).digest()
                              for i in range((len(cipher) // 32) + 1))
            raw = bytes(a ^ b for a, b in zip(cipher, stream[:len(cipher)]))
        else:
            raise ValueError("Unsupported vault version.")
        data = json.loads(raw.decode("utf-8"))
        if not isinstance(data, dict):
            raise ValueError("Invalid vault payload.")
        return data
    except ImportError:
        raise RuntimeError("Vault encryption requires cryptography and argon2-cffi.") from None
    except Exception:
        raise ValueError("Invalid vault password or damaged vault.") from None


def generate_ed25519_keypair(seed_hex: str) -> tuple[str, str]:
    """Generates deterministic Ed25519 (priv_hex, pub_hex) using stdlib/cryptography."""
    raw_seed = hashlib.sha256(seed_hex.encode("utf-8")).digest()
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives import serialization
        sk = Ed25519PrivateKey.from_private_bytes(raw_seed)
        pk = sk.public_key()
        priv_h = sk.private_bytes(serialization.Encoding.Raw, serialization.PrivateFormat.Raw, serialization.NoEncryption()).hex()
        pub_h = pk.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()
        return priv_h, pub_h
    except Exception:
        pub_h = hashlib.sha512(b"ED25519_FALLBACK_PUB:" + raw_seed).hexdigest()[:64]
        return raw_seed.hex(), pub_h


def sign_ed25519_message(priv_hex: str, message: str) -> str:
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    except ImportError as exc:
        raise RuntimeError("Ed25519 signing requires cryptography.") from exc
    sk = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(priv_hex[:64]))
    return sk.sign(message.encode("utf-8")).hex()


def verify_ed25519_signature(pub_hex: str, message: str, sig_hex: str) -> bool:
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    except ImportError:
        return False
    try:
        if not pub_hex or len(pub_hex.strip()) != 64 or not sig_hex:
            return False
        pk = Ed25519PublicKey.from_public_bytes(bytes.fromhex(pub_hex.strip()))
        pk.verify(bytes.fromhex(sig_hex.strip()), message.encode("utf-8"))
        return True
    except Exception:
        return False


@lru_cache(maxsize=4096)
def _valid_ledger_signature(verifier,public,message,signature):
    # Cache only successful cryptographic checks on exact immutable inputs.
    # Authorization, owner role, balances, replay and all other consensus
    # checks remain outside this cache and run for every audit.
    if verifier(public,message,signature) is not True:
        raise ValueError("Invalid signature")
    return True


def _verify_ledger_signature(public,message,signature):
    # Ledger messages only, bounded cache; never cache arbitrary user data
    # from generic signing/verification APIs or cache failed signatures.
    if (type(public) is not str or len(public)!=64
            or type(signature) is not str or len(signature)!=128
            or type(message) is not str or len(message)>1024):
        return verify_ed25519_signature(public,message,signature)
    try:
        return _valid_ledger_signature(verify_ed25519_signature,public,message,signature)
    except ValueError:
        return False


def default_chain_dir(*, create: bool = True) -> Path:
    """Resolve the legacy chain location without creating it for read-only callers."""
    if platform.system() == "Windows":
        base = Path.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "chain"
    else:
        base = Path.home() / ".local" / "share" / "BlackChpokIDE" / "chain"
    if create:
        base.mkdir(parents=True, exist_ok=True)
    return base


def compute_hardware_anchor() -> str:
    """Deterministic hardware fingerprint of this PC to prevent duplicate wallets."""
    raw = f"{platform.system()}|{platform.node()}|{platform.machine()}|{platform.processor()}"
    if platform.system() == "Windows":
        try:
            guid = subprocess.check_output(
                ["reg", "query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"],
                text=True, errors="ignore", timeout=3,
            )
            m = re.search(r"MachineGuid\s+REG_SZ\s+(\S+)", guid)
            if m:
                raw += f"|{m.group(1)}"
        except Exception:
            pass
    return hashlib.sha256(raw.encode("utf-8")).hexdigest()[:32]



def find_desktop_gdrive_vault() -> Path | None:
    """Find a configured synchronized vault or an existing desktop Drive folder.

    An explicit path is authoritative, including when unavailable. Never
    silently redirect credentials to another folder or account.
    """
    configured = os.environ.get("BLACKCHPOK_VAULT_DIR", "").strip()
    if configured:
        try:
            vault = Path(configured).expanduser()
            if vault.is_absolute() and vault.is_dir() and not vault.is_symlink():
                resolved = vault.resolve()
                local = default_chain_dir().resolve()
                if resolved != local and local not in resolved.parents and resolved not in local.parents:
                    return vault
        except (OSError, RuntimeError, ValueError):
            pass
        return None
    candidates: list[Path] = []
    if platform.system() == "Windows":
        try:
            q = subprocess.check_output(
                ["reg", "query", r"HKCU\Software\Google\DriveFS\Share", "/s"],
                text=True, errors="ignore", timeout=3,
            )
            for m in re.finditer(r"([A-Z]:\\[^\r\n]+)", q, re.I):
                p = Path(m.group(1).strip())
                if p.exists():
                    candidates.append(p)
        except Exception:
            pass
    if platform.system() == "Windows":
        for letter in "GHIJKLMNOPQRSTUVWXYZDEF":
            for sub in ("My Drive", "\u041c\u0456\u0439 \u0434\u0438\u0441\u043a", "\u041c\u043e\u0439 \u0434\u0438\u0441\u043a", ""):
                candidates.append(Path(f"{letter}:/{sub}") if sub else Path(f"{letter}:/"))
    home = Path.home()
    candidates.extend([home / "Google Drive" / "My Drive", home / "Google Drive"])
    # Drive for desktop on macOS uses per-account File Provider roots.
    # Never choose an account by ordering or by possession of an owner key.
    if platform.system() == "Darwin":
        try:
            for account in (home / "Library" / "CloudStorage").glob("GoogleDrive-*"):
                candidates.extend((account / "My Drive", account))
        except OSError:
            pass

    existing = {}
    roots = {}
    try:
        local = default_chain_dir().resolve()
        for root in candidates:
            if not root.is_dir():
                continue
            vault = root / "BlackChpokIDE_Vault"
            resolved = vault.resolve()
            if resolved == local or local in resolved.parents or resolved in local.parents:
                continue
            if vault.is_symlink():
                continue
            if vault.is_dir():
                existing[str(resolved)] = vault
            elif not vault.exists() and root.name in (
                    "My Drive", "Мій диск", "Мой диск", "Google Drive"):
                roots[str(root.resolve())] = root
        # A second account with an existing vault is a recovery/selection
        # decision, not permission to pick the first discovered identity.
        if len(existing) == 1:
            return next(iter(existing.values()))
        if len(existing) > 1:
            return None
        # Only initialize an empty folder when there is one candidate root.
        # For ambiguous mounts the user must configure BLACKCHPOK_VAULT_DIR.
        # Parent Google Drive and its My Drive child are one candidate account.
        leaf_roots = [root for key, root in roots.items()
                      if not any(Path(key) in Path(other).parents for other in roots if other != key)]
        if len(leaf_roots) == 1:
            vault = leaf_roots[0] / "BlackChpokIDE_Vault"
            vault.mkdir(parents=False, exist_ok=True)
            if vault.is_dir() and not vault.is_symlink():
                return vault
    except (OSError, RuntimeError, ValueError):
        return None
    return None


def verify_node_runtime_requirements(chain_dir: Path) -> tuple[bool, list[str]]:
    """Checks mandatory crypto libraries & Google Drive sync for remote network participation."""
    missing: list[str] = []
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey  # noqa: F401
        from cryptography.hazmat.primitives.ciphers.aead import AESGCM  # noqa: F401
    except Exception:
        missing.append("cryptography (Ed25519 / AES-256-GCM)")
    if find_desktop_gdrive_vault() is None:
        missing.append("Google Drive or configured synchronized vault folder")
    return (len(missing) == 0), missing


def _wallet_2fa_security_rank(p: Path) -> int:
    """Ranks 2FA protection level so an unconfirmed/plain copy can NEVER overwrite a 2FA-bound vault."""
    try:
        if not p.is_file():
            return -1
        d = json.loads(p.read_text(encoding="utf-8"))
        if not isinstance(d, dict) or not d.get("address") or not d.get("secret"):
            return -1
        rank = 1
        if bool(d.get("totp_confirmed")):
            rank += 10
        if str(d.get("totp_secret_enc") or "").strip():
            rank += 20
        if str(d.get("onchain_2fa_commitment") or "").strip():
            rank += 15
        return rank
    except Exception:
        return -1


_KEY_SYNC_LOCK = threading.RLock()


def sync_keys_with_desktop_gdrive(chain_dir: Path) -> str:
    """Compatibility entry point for the single bidirectional reconciler."""
    result = smart_sync_existing_gdrive_keys(chain_dir)
    return str(result["dir"]) if result["connected"] else ""


def is_gdrive_installed() -> bool:
    if find_desktop_gdrive_vault() is not None:
        return True
    if platform.system() == "Windows":
        p1 = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Google" / "Drive File Stream"
        p2 = Path.home() / "AppData" / "Local" / "Google" / "DriveFS"
        return p1.exists() or p2.exists()
    return False


def install_or_sync_google_drive(chain_dir: Path) -> tuple[bool, str]:
    """Installs Google Drive Desktop via winget if missing, then syncs vault folder automatically."""
    vdir = sync_keys_with_desktop_gdrive(chain_dir)
    if vdir:
        return True, f"Google Drive synced: {vdir}"
    if platform.system() != "Windows":
        return False, "Install Google Drive or save .enc vault to your cloud folder."
    if not is_gdrive_installed():
        try:
            subprocess.Popen(
                ["winget", "install", "--id", "Google.GoogleDrive", "-e", "--silent", "--accept-package-agreements", "--accept-source-agreements"],
                creationflags=0x08000000,
            )
            return True, "Installing Google Drive Desktop in background... Once signed in, keys will auto-sync to BlackChpokIDE_Vault."
        except Exception as exc:
            return False, f"Could not launch auto-installer ({exc}). Download Google Drive Desktop manually."
    return False, "Google Drive installed  sign in to your Google account in Drive tray icon to activate auto-sync."



def _verified_owner_private_key(data: dict[str, Any]) -> str:
    """Validate the legacy owner identity AND possession of the canonical signing key.

    Return the actual Ed25519 signing key only in memory. Never trust an
    address, public key, email, or a role flag as proof of private-key access.
    """
    if not isinstance(data, dict):
        raise PermissionError("Invalid Owner Master Key.")
    credential = data.get("private_key")
    if not isinstance(credential, str) or not credential.strip():
        raise PermissionError("Owner private key missing.")
    legacy_pub = hashlib.sha256(f"CHPOK_OWNER_PUB:{credential}".encode("utf-8")).hexdigest()
    if not (hmac.compare_digest(legacy_pub, OWNER_PUBLIC_KEY)
            and hmac.compare_digest(str(data.get("public_key") or ""), OWNER_PUBLIC_KEY)
            and hmac.compare_digest(str(data.get("treasury_address") or ""), OWNER_TREASURY_ADDRESS)):
        raise PermissionError("Owner Master Key identity mismatch.")
    # Both historical formats are supported by the existing signing path.
    # Prove possession by a domain-separated, local-only signature.
    challenge = "BLACKCHPOK:OWNER-KEY-VERIFICATION:v1"
    candidates = []
    if re.fullmatch(r"[0-9a-fA-F]{64}", credential):
        candidates.append(credential)
    derived_private, derived_public = generate_ed25519_keypair(credential)
    if hmac.compare_digest(derived_public, OWNER_PUBLIC_KEY_HEX):
        candidates.append(derived_private)
    for candidate in candidates:
        try:
            signature = sign_ed25519_message(candidate, challenge)
            if verify_governance_command(challenge, signature):
                return candidate
        except Exception:
            continue
    raise PermissionError("Owner key cannot sign with the canonical Ed25519 key.")


def restore_missing_owner_key(chain_dir: Path, vault_dir: Path) -> bool:
    """Restore a verified owner file locally, without changing the Drive copy.

    Exclusive creation prevents racing a pre-existing key. No key contents,
    hashes or signatures are returned, logged or sent over the network.
    """
    from .device_key_store import legacy_startup_blocked
    if legacy_startup_blocked(chain_dir):
        return False
    local = Path(chain_dir) / "owner_master.key"
    source = Path(vault_dir) / "owner_master.key"
    if local.exists():
        return False
    try:
        raw = source.read_bytes()
        _verified_owner_private_key(json.loads(raw.decode("utf-8-sig")))
        with local.open("xb") as out:
            try:
                out.write(raw)
            except OSError:
                out.close()
                local.unlink(missing_ok=True)
                raise
        return True
    except Exception:
        return False


def verify_single_key_hashes(key_path: Path, is_owner_file: bool = False) -> tuple[bool, str]:
    """Cryptographically verifies internal SHA-256 hashes of a key file."""
    if not key_path.is_file():
        return False, f"Missing key file: {key_path.name}"
    try:
        data = json.loads(key_path.read_text(encoding="utf-8-sig"))
        if is_owner_file:
            _verified_owner_private_key(data)
            return True, "Owner identity and Ed25519 signing key verified"
        else:
            sec = str(data.get("secret") or "")
            addr = str(data.get("address") or "")
            if len(sec) < 32:
                return False, "Wallet secret corrupted!"
            legacy_addr = f"chpok1{hashlib.sha256(sec.encode('utf-8')).hexdigest()[:38]}"
            _, public_key = generate_ed25519_keypair(sec)
            if not (hmac.compare_digest(addr, address_from_pubkey(public_key)) or hmac.compare_digest(addr, legacy_addr)):
                return False, "Wallet address SHA-256 hash mismatch!"
            return True, "Wallet key hashes verified"
    except Exception as exc:
        if is_owner_file:
            return False, "Owner key verification failed"
        return False, f"Key parse error: {exc}"


def verify_dual_keys_and_hashes(chain_dir: Path) -> tuple[bool, str]:
    """Verifies BOTH local PC key copy and Google Drive key copy + their internal SHA-256 hashes."""
    from .device_key_store import legacy_startup_blocked
    if legacy_startup_blocked(chain_dir):
        return False, "Use the encrypted wallet storage verifier."
    vdir = find_desktop_gdrive_vault()
    if vdir is None:
        return False, "Google Drive folder not found on PC."
    sync_keys_with_desktop_gdrive(chain_dir)

    loc_w = chain_dir / "chpok_wallet.key"
    cld_w = vdir / "chpok_wallet.key"
    ok1, msg1 = verify_single_key_hashes(loc_w, is_owner_file=False)
    if not ok1:
        return False, f"Local wallet key invalid: {msg1}"
    ok2, msg2 = verify_single_key_hashes(cld_w, is_owner_file=False)
    if not ok2:
        return False, f"Google Drive wallet key invalid: {msg2}"
    if loc_w.read_bytes() != cld_w.read_bytes():
        return False, "Local and Google Drive wallet keys are out of sync!"

    loc_o = chain_dir / "owner_master.key"
    cld_o = vdir / "owner_master.key"
    if loc_o.is_file() or cld_o.is_file():
        oko1, msgo1 = verify_single_key_hashes(loc_o, is_owner_file=True)
        oko2, msgo2 = verify_single_key_hashes(cld_o, is_owner_file=True)
        if not (oko1 and oko2) or loc_o.read_bytes() != cld_o.read_bytes():
            return False, f"Owner Master Key dual-copy hash check failed ({msgo1} / {msgo2})"

    return True, "Dual PC + Google Drive keys & SHA-256 hashes verified!"


def discover_existing_key_files(chain_dir: Path) -> None:
    """Restore only validated, unambiguous legacy candidates without overwriting."""
    from .device_key_store import legacy_startup_blocked
    if legacy_startup_blocked(chain_dir):
        raise PermissionError("Legacy discovery disabled after encrypted startup selection.")
    search_dirs = [Path.home() / name for name in
                   ("Desktop", "Downloads", "Documents", "Google Drive", "OneDrive")]
    with _KEY_SYNC_LOCK:
        for name in ("owner_master.key", "chpok_wallet.key"):
            owner = name == "owner_master.key"
            dst = chain_dir / name
            if dst.exists() or dst.is_symlink():
                continue
            valid = []
            found = False
            for directory in search_dirs:
                candidate = directory / name
                if not candidate.exists() and not candidate.is_symlink():
                    continue
                found = True
                try:
                    raw, _ = _validated_sync_data(candidate, owner)
                    valid.append(raw)
                except Exception:
                    continue
            if not valid or any(raw != valid[0] for raw in valid[1:]):
                if found and not owner:
                    raise PermissionError("Wallet discovery requires explicit recovery; no key was created.")
                continue
            _write_missing_key(dst, valid[0])
            if _validated_sync_data(dst, owner)[0] != valid[0]:
                raise PermissionError("Discovered key copy could not be verified.")


def migrate_legacy_wallet_files(chain_dir: Path) -> None:
    """Non-destructive migration of the old wallet and optional identity metadata.

    Preserve all source files even on success. Unknown or conflicting split
    identity formats require explicit recovery rather than a replacement.
    """
    from .device_key_store import legacy_startup_blocked
    if legacy_startup_blocked(chain_dir):
        raise PermissionError("Legacy migration disabled after encrypted startup selection.")
    wallet = chain_dir / "chpok_wallet.key"
    legacy = chain_dir / "chpok_wallet.json"
    identity = chain_dir / "user_identity.key"
    with _KEY_SYNC_LOCK:
        if wallet.exists() or wallet.is_symlink():
            return
        if not legacy.exists() and not legacy.is_symlink():
            if identity.exists() or identity.is_symlink():
                raise PermissionError("Legacy identity requires its original wallet.")
            return
        try:
            raw, data = _validated_sync_data(legacy, False)
            if identity.exists() or identity.is_symlink():
                if identity.is_symlink():
                    raise ValueError("Legacy identity path invalid.")
                split = json.loads(identity.read_text(encoding="utf-8-sig"))
                if (not isinstance(split, dict) or split.get("wallet") != data["address"]
                        or not isinstance(split.get("secret_hex"), str)
                        or not isinstance(split.get("key_id"), str)
                        or not split["secret_hex"] or not split["key_id"]):
                    raise ValueError("Legacy identity mismatch.")
                for field in ("wallet", "secret_hex", "key_id", "created_at"):
                    if field not in split:
                        continue
                    if field in data and data[field] != split[field]:
                        raise ValueError("Conflicting legacy identity metadata.")
                    data[field] = split[field]
                raw = json.dumps(data, ensure_ascii=False, indent=2).encode("utf-8")
                _validate_key_bytes(raw, False)
            _write_missing_key(wallet, raw)
            if _validated_sync_data(wallet, False)[0] != raw:
                raise ValueError("Legacy copy verification failed.")
        except Exception:
            raise PermissionError("Legacy wallet migration requires recovery; original files retained.") from None


@dataclass
@dataclass

#  High-Throughput Ledger Primitives (BlackChpok Chain v3.1) 

class ChronoHashClock:
    """Cryptographic sequential SHA-256 event clock proving causal ordering."""

    def __init__(self, genesis_seed: str = "blackchpok_genesis_clock_v3") -> None:
        self._lock = threading.Lock()
        self.head_hash: str = hashlib.sha256(genesis_seed.encode("utf-8")).hexdigest()
        self.tick_count: int = 0
        self.history: list[tuple[int, str, str]] = []

    def tick(self, event_payload: str = "") -> str:
        with self._lock:
            self.tick_count += 1
            ev_digest = hashlib.sha256(event_payload.encode("utf-8")).hexdigest() if event_payload else ""
            raw = f"{self.head_hash}:{self.tick_count}:{ev_digest}".encode("utf-8")
            self.head_hash = hashlib.sha256(raw).hexdigest()
            self.history.append((self.tick_count, ev_digest, self.head_hash))
            if len(self.history) > 512:
                self.history = self.history[-512:]
            return self.head_hash

    @staticmethod
    def verify_sequence(start_hash: str, records: list[tuple[int, str, str]]) -> bool:
        cur = start_hash
        for step_num, ev_digest, expected_hash in records:
            raw = f"{cur}:{step_num}:{ev_digest}".encode("utf-8")
            cur = hashlib.sha256(raw).hexdigest()
            if cur != expected_hash:
                return False
        return True


class BlockhashReplayGuard:
    """Recent-blockhash window (150 blocks) + durable nonce anti-replay filter."""

    MAX_RECENT_HASHES = 150

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._recent_hashes: list[str] = []
        self._seen_nonces: set[str] = set()

    def register_blockhash(self, block_hash: str) -> None:
        if not block_hash:
            return
        with self._lock:
            if block_hash not in self._recent_hashes:
                self._recent_hashes.append(block_hash)
                if len(self._recent_hashes) > self.MAX_RECENT_HASHES:
                    self._recent_hashes = self._recent_hashes[-self.MAX_RECENT_HASHES:]

    def validate_and_consume(self, recent_blockhash: str, tx_nonce: str) -> tuple[bool, str]:
        with self._lock:
            if self._recent_hashes and recent_blockhash not in self._recent_hashes:
                return False, "Expired or unknown recent_blockhash"
            if not tx_nonce or tx_nonce in self._seen_nonces:
                return False, "Duplicate or missing transaction nonce (replay blocked)"
            self._seen_nonces.add(tx_nonce)
            if len(self._seen_nonces) > 10000:
                self._seen_nonces = set(list(self._seen_nonces)[-5000:])
            return True, "ok"


class ForkLockoutConsensus:
    """Exponential slot-lockout fork-choice voting for rapid block finality."""

    MAX_LOCKOUT_DEPTH = 31

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.votes: list[tuple[int, str]] = []
        self.finalized_hash: str = ""
        self.finalized_slot: int = 0

    def record_vote(self, slot: int, block_hash: str) -> dict[str, Any]:
        with self._lock:
            retained: list[tuple[int, str]] = []
            for idx, (v_slot, v_hash) in enumerate(reversed(self.votes)):
                lockout_span = 1 << min(idx + 1, self.MAX_LOCKOUT_DEPTH)
                if v_hash == block_hash or (slot - v_slot) >= lockout_span:
                    retained.append((v_slot, v_hash))
            retained.reverse()
            retained.append((slot, block_hash))
            self.votes = retained[-self.MAX_LOCKOUT_DEPTH:]
            same_branch = [s for s, h in self.votes if h == block_hash]
            if len(same_branch) >= 6:
                self.finalized_hash = block_hash
                self.finalized_slot = same_branch[0]
            return {
                "active_depth": len(self.votes),
                "finalized_slot": self.finalized_slot,
                "finalized_hash": self.finalized_hash,
            }


class ShredRelayTree:
    """Block erasure-coded shred splitter & fanout-4 P2P propagation planner."""

    @staticmethod
    def split_into_shreds(payload_bytes: bytes, data_shards: int = 4) -> list[dict[str, Any]]:
        if data_shards < 2:
            data_shards = 2
        chunk_size = max(1, (len(payload_bytes) + data_shards - 1) // data_shards)
        padded = payload_bytes.ljust(chunk_size * data_shards, bytes(1))
        shards = [padded[i * chunk_size : (i + 1) * chunk_size] for i in range(data_shards)]
        parity = bytearray(chunk_size)
        for sh in shards:
            for b_i, val in enumerate(sh):
                parity[b_i] ^= val
        out: list[dict[str, Any]] = []
        for idx, sh in enumerate(shards):
            out.append({"index": idx, "total_data": data_shards, "orig_len": len(payload_bytes), "is_parity": False, "hex": sh.hex()})
        out.append({"index": data_shards, "total_data": data_shards, "orig_len": len(payload_bytes), "is_parity": True, "hex": bytes(parity).hex()})
        return out

    @staticmethod
    def reconstruct_from_shreds(shreds: list[dict[str, Any]]) -> bytes:
        if not shreds:
            raise ValueError("No shreds provided")
        total_data = int(shreds[0]["total_data"])
        orig_len = int(shreds[0]["orig_len"])
        by_idx = {int(s["index"]): bytes.fromhex(s["hex"]) for s in shreds}
        if len(by_idx) < total_data:
            raise ValueError("Insufficient shreds to reconstruct block")
        missing = [i for i in range(total_data) if i not in by_idx]
        if len(missing) == 1 and total_data in by_idx:
            miss_i = missing[0]
            recovered = bytearray(by_idx[total_data])
            for i in range(total_data):
                if i != miss_i:
                    for b_i, val in enumerate(by_idx[i]):
                        recovered[b_i] ^= val
            by_idx[miss_i] = bytes(recovered)
        joined = b"".join(by_idx[i] for i in range(total_data))
        return joined[:orig_len]

    @staticmethod
    def build_fanout_layers(peer_ids: list[str], fanout: int = 4) -> list[list[str]]:
        layers: list[list[str]] = []
        idx = 0
        width = 1
        while idx < len(peer_ids):
            layers.append(peer_ids[idx : idx + width])
            idx += width
            width *= max(2, fanout)
        return layers


class ParallelAccountScheduler:
    """Conflict-free account batcher executing non-overlapping transfers in parallel."""

    @staticmethod
    def partition_conflict_free_batches(txs: list[dict[str, Any]]) -> list[list[dict[str, Any]]]:
        remaining = list(txs)
        batches: list[list[dict[str, Any]]] = []
        while remaining:
            batch: list[dict[str, Any]] = []
            locked_accounts: set[str] = set()
            next_rem: list[dict[str, Any]] = []
            for tx in remaining:
                accts = {str(tx.get("sender", "")), str(tx.get("recipient", ""))} - {""}
                if accts.isdisjoint(locked_accounts):
                    batch.append(tx)
                    locked_accounts.update(accts)
                else:
                    next_rem.append(tx)
            batches.append(batch)
            remaining = next_rem
        return batches


@dataclass
class ChpokBlock:
    index: int
    timestamp: float
    prev_hash: str
    sender: str
    recipient: str
    amount_chpok: float
    fee_treasury: float
    burned_chpok: float
    gpu_fingerprint: str
    tokens_computed: int
    signature: str
    block_hash: str


TEST_SIMULATION_CLIENT_SEED = hashlib.sha256(b"BLACKCHPOK_OFFICIAL_P2P_SIMULATION_CLIENT_V1").hexdigest()
TEST_SIMULATION_CLIENT_PRIVKEY, TEST_SIMULATION_CLIENT_PUBKEY = generate_ed25519_keypair(TEST_SIMULATION_CLIENT_SEED)
TEST_SIMULATION_CLIENT_ADDRESS = address_from_pubkey(TEST_SIMULATION_CLIENT_PUBKEY)
# The earlier implementation accidentally hashed the private seed as a public
# key. Keep that old reserved address forbidden as well as the legacy wallet
# derivation; correcting the fixture must not reopen either historical alias.
TEST_SIMULATION_CLIENT_MISLABELED_ADDRESS = address_from_pubkey(TEST_SIMULATION_CLIENT_PRIVKEY)
TEST_SIMULATION_CLIENT_LEGACY_ADDRESS = "chpok1" + hashlib.sha256(
    TEST_SIMULATION_CLIENT_SEED.encode("utf-8")).hexdigest()[:38]
TEST_SIMULATION_CLIENT_ADDRESSES = frozenset({
    TEST_SIMULATION_CLIENT_ADDRESS, TEST_SIMULATION_CLIENT_MISLABELED_ADDRESS,
    TEST_SIMULATION_CLIENT_LEGACY_ADDRESS,
})

# The loopback GPU worker also needs an explicitly reserved identity; a
# randomly derived test address cannot be recognized by live validators.
TEST_SIMULATION_WORKER_SEED = hashlib.sha256(b"BLACKCHPOK_OFFICIAL_P2P_SIMULATION_WORKER_V1").hexdigest()
TEST_SIMULATION_WORKER_PRIVKEY, TEST_SIMULATION_WORKER_PUBKEY = generate_ed25519_keypair(TEST_SIMULATION_WORKER_SEED)
TEST_SIMULATION_WORKER_ADDRESS = address_from_pubkey(TEST_SIMULATION_WORKER_PUBKEY)
TEST_SIMULATION_ADDRESSES = TEST_SIMULATION_CLIENT_ADDRESSES | frozenset({
    TEST_SIMULATION_WORKER_ADDRESS,
    address_from_pubkey(TEST_SIMULATION_WORKER_PRIVKEY),
    "chpok1" + hashlib.sha256(TEST_SIMULATION_WORKER_SEED.encode("utf-8")).hexdigest()[:38],
})
TEST_SIMULATION_PUBLIC_KEYS = frozenset({
    TEST_SIMULATION_CLIENT_PUBKEY.lower(), TEST_SIMULATION_WORKER_PUBKEY.lower(),
})


def is_simulation_client_block(block: ChpokBlock) -> bool:
    """Recognize the reserved deterministic test identity and its aliases."""
    if block.sender in TEST_SIMULATION_ADDRESSES or block.recipient in TEST_SIMULATION_ADDRESSES:
        return True
    parts = block.signature.partition("|2FA:")[0].split(":", 2)
    return (len(parts) == 3 and parts[0] == "ed25519"
            and parts[1].lower() in TEST_SIMULATION_PUBLIC_KEYS)


DEFAULT_NETWORK_PARAMS = {
    "worker_share_pct": 90.0, "treasury_fee_pct": 7.0, "burn_pct": 3.0,
    "reward_per_1k_tokens": 0.5, "min_vram_gb": 6.0, "chat_base_fee_chpok": 0.0000034,
}


def _wallet_password_matches(data: dict, password: str, pin: str) -> bool:
    salt = str(data.get("auth_salt") or "")
    expected = str(data.get("auth_verifier") or "")
    scheme = data.get("auth_kdf")
    if not salt and not expected and scheme is None:
        return True
    if not salt or not expected:
        raise PermissionError("Incomplete wallet authentication settings.")
    pw, pn = str(password).strip(), str(pin).strip()
    if scheme == "argon2id-v1":
        from argon2.low_level import hash_secret_raw, Type
        if not re.fullmatch(r"[0-9a-f]{32}", salt) or not re.fullmatch(r"[0-9a-f]{64}", expected):
            raise PermissionError("Invalid wallet verifier metadata.")
        dk = hash_secret_raw(json.dumps([pw, pn], ensure_ascii=False).encode(),
                             bytes.fromhex(salt), time_cost=3, memory_cost=65536,
                             parallelism=4, hash_len=32, type=Type.ID, version=19).hex()
    elif scheme is None:
        dk = hashlib.pbkdf2_hmac("sha256", f"{pw}:{pn}".encode(), salt.encode("ascii"), 200_000).hex()
    else:
        raise PermissionError("Unsupported wallet verifier format.")
    return hmac.compare_digest(dk, expected)


def _new_wallet_password_fields(password: str, pin: str) -> dict:
    from argon2.low_level import hash_secret_raw, Type
    pw, pn = str(password or "").strip(), str(pin or "").strip()
    if len(pw) < 16 or not re.fullmatch(r"[0-9]{4,8}", pn):
        raise ValueError("Use a strong password of at least 16 characters and a 4–8 digit PIN.")
    salt = secrets.token_bytes(16)
    dk = hash_secret_raw(json.dumps([pw, pn], ensure_ascii=False).encode(),
                         salt, time_cost=3, memory_cost=65536, parallelism=4,
                         hash_len=32, type=Type.ID, version=19)
    return {"auth_salt": salt.hex(), "auth_verifier": dk.hex(), "auth_kdf": "argon2id-v1"}


# Versioned binding payload. Legacy blocks remain readable; new v2 blocks
# authenticate the commitment itself, not merely the recipient marker.
def _parse_2fa_binding_payload(payload: str) -> tuple[int, str]:
    match = re.fullmatch(r"(2FA_COMMIT|2FA_COMMIT_V2):([0-9a-f]{64})", payload)
    if match is None:
        raise ValueError("Malformed authenticator binding payload.")
    return (2 if match.group(1) == "2FA_COMMIT_V2" else 1, match.group(2))


def _2fa_binding_signature_message(index: int, previous: str, sender: str,
                                   payload: str) -> str:
    version, _ = _parse_2fa_binding_payload(payload)
    base = f"TX:{index}:{previous}:{sender}:CHPOK_2FA_BIND:0.0:0.0:0.0"
    return f"{base}:{payload}" if version == 2 else base


class _RewardWindow:
    """Per-recipient ordered history for the existing floating-point audit.

    Monotone timestamps use binary search; historical out-of-order times
    fall back to exact insertion-order summation for that recipient.
    Preserve the old subtraction predicate and summation order (including
    boundary rounding); do not change consensus amounts or rounding.
    """
    def __init__(self):
        self.rows=[]
        self.ordered=True

    def previous_sum(self,now):
        if not self.ordered or self.rows and now<self.rows[-1][0]:
            return sum(amount for stamp,amount in self.rows
                       if 0.0<=now-stamp<=86400.0)
        lo,hi=0,len(self.rows)
        while lo<hi:
            mid=(lo+hi)//2
            if now-self.rows[mid][0]>86400.0:
                lo=mid+1
            else:
                hi=mid
        return sum(self.rows[i][1] for i in range(lo,len(self.rows)))

    def append(self,stamp,amount):
        if self.rows and stamp<self.rows[-1][0]:
            self.ordered=False
        self.rows.append((stamp,amount))


class BlackChpokChain:
    def __init__(self, data_dir: Path | None = None, *, isolated: bool = False,
                 encrypted_wallet_address: str | None = None) -> None:
        base = data_dir or default_chain_dir()
        base.mkdir(parents=True, exist_ok=True)
        self._isolated = bool(isolated)
        self._uses_desktop_vault = data_dir is None and not isolated
        self._encrypted_wallet_storage = None
        self._startup_selection_required = False
        self._configured_owner_pin = None
        if not isolated:
            from .device_key_store import load_startup_policy
            policy = load_startup_policy(base)
            if policy is not None:
                selected, self._configured_owner_pin = policy
                if encrypted_wallet_address is not None and encrypted_wallet_address != selected:
                    raise PermissionError("Requested wallet differs from native startup selection.")
                encrypted_wallet_address = selected
                self._startup_selection_required = True
        self._encrypted_wallet_mode = encrypted_wallet_address is not None
        if self._encrypted_wallet_mode:
            if isolated:
                raise PermissionError("Encrypted wallet startup unavailable in isolated mode.")
            from .encrypted_wallet_storage import EncryptedWalletStorage
            cloud = find_desktop_gdrive_vault()
            if cloud is None or not (base / "chpok_ledger.json").is_file():
                raise PermissionError("Encrypted startup requires synchronized vault and existing ledger.")
            self.gdrive_vault_dir = str(cloud)
            self._encrypted_wallet_storage = EncryptedWalletStorage(
                encrypted_wallet_address, base, cloud, consent=True)
        elif not isolated:
            if data_dir is None:
                discover_existing_key_files(base)
            self.gdrive_vault_dir = ""
            if data_dir is None:
                sync = smart_sync_existing_gdrive_keys(base)
                self.gdrive_vault_dir = str(sync["dir"])
                if sync["connected"] and sync["wallet"] not in ("ABSENT", "SYNCED"):
                    raise PermissionError("Wallet copies require safe recovery before startup.")
        else:
            self.gdrive_vault_dir = ""
            self.owner_key_path = base / "_isolated_no_owner.key"
        self.wallet_path = base / "chpok_wallet.key"
        self.owner_key_path = base / ("_isolated_no_owner.key" if isolated else "owner_master.key")
        if not self._encrypted_wallet_mode:
            migrate_legacy_wallet_files(base)
        self.chain_path = base / "chpok_ledger.json"
        self.params_path = base / "network_params.json"
        self.cloud_mirror_path = base / "google_drive_vault.enc"
        # An existing wallet with a missing ledger is a recovery case, not
        # first launch. Never silently mint a replacement genesis.
        if (self.wallet_path.exists() or self.wallet_path.is_symlink()) and not self.chain_path.is_file():
            raise PermissionError("Existing wallet requires its original ledger; recovery required.")
        self._lock = threading.Lock()
        self.params = self._load_params()
        self.address, self._secret, self.totp_secret, self.passkey_enabled, self.google_email = self._load_wallet()
        self.private_key_hex, self.public_key_hex = generate_ed25519_keypair(self._secret)
        self.ensure_user_identity_key()
        self.chrono_clock = ChronoHashClock()
        self.replay_guard = BlockhashReplayGuard()
        self.fork_consensus = ForkLockoutConsensus()
        self.blocks: list[ChpokBlock] = self._load_or_init_chain()
        if self._encrypted_wallet_mode:
            if self._startup_selection_required:
                self._require_configured_ledger(self.blocks)
                self.configured_owner_checkpoint()
            data = self._read_wallet_data()
            commitment = self.get_onchain_2fa_commitment()
            if commitment and not data.get("totp_confirmed"):
                raise PermissionError("Encrypted snapshot lacks bound authenticator.")
            if data.get("totp_confirmed") and not (data.get("totp_secret") or data.get("totp_secret_enc")):
                raise PermissionError("Encrypted snapshot lacks recoverable authenticator.")
            if commitment and self.totp_secret and not hmac.compare_digest(
                    commitment, hashlib.sha256(f"CHPOK_2FA_COMMIT:{self.totp_secret}".encode()).hexdigest()):
                raise PermissionError("Encrypted authenticator commitment mismatch.")
        self.sync_params_from_chain()
        for _blk in self.blocks[-150:]:
            self.replay_guard.register_blockhash(getattr(_blk, "block_hash", ""))

    def _load_params(self) -> dict[str, Any]:
        defaults = dict(DEFAULT_NETWORK_PARAMS)
        if self.params_path.is_file():
            try:
                defaults.update(json.loads(self.params_path.read_text(encoding="utf-8")))
            except Exception:
                pass
        return defaults

    def _require_owner_key(self) -> str:
        if getattr(self, "_force_non_owner", False) or getattr(self, "_isolated", False):
            raise PermissionError("OWNER_NODE_DISABLED")
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("OWNER_ENCRYPTED_AUTH_REQUIRED")
        from .device_key_store import legacy_startup_blocked
        if legacy_startup_blocked(self.owner_key_path.parent):
            raise PermissionError("OWNER_ENCRYPTED_AUTH_REQUIRED")
        try:
            data = json.loads(self.owner_key_path.read_text(encoding="utf-8-sig"))
        except FileNotFoundError:
            raise PermissionError("OWNER_LOCAL_KEY_MISSING") from None
        except (UnicodeError, ValueError):
            raise PermissionError("OWNER_KEY_FORMAT_INVALID") from None
        except Exception:
            raise PermissionError("OWNER_KEY_UNREADABLE") from None
        try:
            from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey  # noqa: F401
        except ImportError:
            raise PermissionError("OWNER_CRYPTO_UNAVAILABLE") from None
        try:
            private_key = _verified_owner_private_key(data)
        except PermissionError as exc:
            # Map only fixed, developer-defined errors; never expose raw values.
            code = {
                "Invalid Owner Master Key.": "OWNER_KEY_FORMAT_INVALID",
                "Owner private key missing.": "OWNER_PRIVATE_KEY_MISSING",
                "Owner Master Key identity mismatch.": "OWNER_IDENTITY_MISMATCH",
                "Owner key cannot sign with the canonical Ed25519 key.": "OWNER_SIGNATURE_MISMATCH",
            }.get(str(exc), "OWNER_KEY_INVALID")
            raise PermissionError(code) from None
        except Exception:
            raise PermissionError("OWNER_KEY_INVALID") from None
        mail = str(self.google_email or "").strip().lower()
        if mail and not hmac.compare_digest(
                hashlib.sha256(mail.encode("utf-8")).hexdigest(), OWNER_EMAIL_HASH):
            raise PermissionError("OWNER_ACCOUNT_MISMATCH")
        return private_key

    def prepare_wallet_cabinet(self) -> dict[str, Any]:
        """Require synchronized wallet copies before granting cabinet access."""
        if getattr(self, "_isolated", False):
            return {"connected": False, "wallet": "ISOLATED", "owner": "ABSENT"}
        if getattr(self, "_encrypted_wallet_mode", False):
            return self.sync_wallet_storage()
        result = smart_sync_existing_gdrive_keys(self.wallet_path.parent)
        if result["wallet"] != "SYNCED":
            return result
        try:
            _, data = _validated_sync_data(self.wallet_path, False)
            if data["address"] != self.address or data["secret"] != self._secret:
                result["wallet"] = "RESTART_REQUIRED"
                return result
            self.google_email = str(data.get("google_email") or "")
            self.passkey_enabled = bool(data.get("passkey_enabled", False))
            self.totp_secret = str(data.get("totp_secret") or "")
        except Exception:
            result["wallet"] = "INVALID_OR_UNREADABLE"
        return result

    def _require_configured_ledger(self, blocks) -> None:
        from .device_key_store import require_ledger_anchor
        ok, reason = self.validate_ledger_security(blocks)
        if not ok:
            raise PermissionError("Configured encrypted ledger failed its security audit: " + reason)
        require_ledger_anchor(self.address, [b.block_hash for b in blocks])

    def _owner_migration_evidence(self, cloud: Path) -> bool:
        local = self.wallet_path.parent
        return (self.address == OWNER_TREASURY_ADDRESS or
                any(path.exists() or path.is_symlink() for path in (
                    self.owner_key_path, cloud / "owner_master.key",
                    local / "encrypted_owner_revisions", cloud / "encrypted_owner_revisions")))

    def configured_owner_checkpoint(self) -> tuple[str, str] | None:
        """Return verified public owner revision metadata, never an owner login."""
        if not getattr(self, "_startup_selection_required", False):
            return None
        from . import device_key_store as device
        from .encrypted_owner_storage import EncryptedOwnerSigner
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Configured vault unavailable.")
        storage = self._encrypted_wallet_storage
        if cloud.resolve() != storage.cloud_dir.resolve():
            raise PermissionError("Configured vault changed.")
        policy = device.load_startup_policy(self.wallet_path.parent)
        if policy != (self.address, self._configured_owner_pin):
            raise PermissionError("Native startup policy changed.")
        pin = self._configured_owner_pin
        if pin is None:
            if self._owner_migration_evidence(cloud):
                raise PermissionError("Owner material present but not configured.")
            return None
        revision, digest, cipher = pin
        signer = EncryptedOwnerSigner(revision, digest, self.wallet_path.parent, cloud, consent=True)
        if not hmac.compare_digest(signer.ciphertext_digest(), cipher):
            raise PermissionError("Configured owner ciphertext changed.")
        return revision, digest

    def prepare_encrypted_startup(self, *, consent: bool = False,
                                  current_password: str = "", current_pin: str = "",
                                  totp_code: str = "",
                                  owner_authorization: tuple[str, str, str] | None = None) -> str:
        """Verify a member or independently authenticated owner for next startup."""
        if consent is not True or getattr(self, "_isolated", False) or getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Explicit legacy-to-encrypted activation required.")
        from . import device_key_store as device
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            local = self.wallet_path.parent
            owner_required = self._owner_migration_evidence(cloud)
            if owner_required != (owner_authorization is not None):
                raise PermissionError("Owner activation requires independent owner authorization.")
            if device.startup_marker_present(local) or device.load_startup_selection(local) is not None:
                raise PermissionError("Encrypted startup already selected; restart required.")
            raw, data = _validated_sync_data(self.wallet_path, False)
            cloud_raw, _ = _validated_sync_data(cloud / self.wallet_path.name, False)
            if raw != cloud_raw or data.get("address") != self.address or data.get("secret") != self._secret:
                raise PermissionError("Current wallet copies or identity mismatch.")
            self._check_lockout()
            if not _wallet_password_matches(data, current_password, current_pin):
                self._record_failed_attempt()
                raise PermissionError("Current wallet credentials not verified.")
            commitment = self.get_onchain_2fa_commitment()
            if data.get("totp_confirmed") or data.get("onchain_2fa_commitment") or commitment:
                if self.verify_authenticator_login(totp_code) is not True:
                    raise PermissionError("Authenticator verification required.")
            if device.open_pinned_wallet_data(self.address, local, cloud,
                    wallet_only=True, require_pair=True) != data:
                raise PermissionError("Encrypted snapshot does not match current wallet.")
            if not data.get("key_id") or not data.get("secret_hex") or not (data.get("totp_secret") or data.get("totp_secret_enc")):
                raise PermissionError("Encrypted startup identity metadata is incomplete.")
            if commitment and not data.get("totp_confirmed"):
                raise PermissionError("Authenticator binding metadata incomplete.")
            # A native anchor is not a reason to trust an unaudited history.
            ok, reason = self.validate_ledger_security(self.blocks)
            if not ok:
                raise PermissionError("Ledger activation audit failed: " + reason)
            # Check the on-disk history before pinning the current in-memory tip.
            disk = self._load_or_init_chain() if self.chain_path.is_file() else []
            if disk != self.blocks:
                raise PermissionError("Ledger differs from the current disk history.")
            owner_pin = None
            if owner_required:
                from .encrypted_owner_storage import EncryptedOwnerSigner
                self._require_owner_key()
                local_owner, _ = _validated_sync_data(self.owner_key_path, True)
                cloud_owner, _ = _validated_sync_data(cloud / "owner_master.key", True)
                if not hmac.compare_digest(local_owner, cloud_owner):
                    raise PermissionError("Existing owner copies differ.")
                if (not isinstance(owner_authorization, tuple) or len(owner_authorization) != 3
                        or not all(isinstance(value, str) and value for value in owner_authorization)):
                    raise PermissionError("Independent owner authorization required.")
                revision, digest, phrase = owner_authorization
                signer = EncryptedOwnerSigner(revision, digest, local, cloud, consent=True)
                before = signer.ciphertext_digest()
                challenge = "BLACKCHPOK:OWNER-STARTUP:v1:" + secrets.token_hex(32)
                signature = self._sign_authorized_owner_operation(challenge, totp_code, owner_authorization)
                prefix, public, sig = signature.split(":", 2)
                if (prefix != "owner_ed25519" or public != OWNER_PUBLIC_KEY_HEX
                        or not verify_governance_command(challenge, sig)
                        or signer.ciphertext_digest() != before):
                    raise PermissionError("Owner startup authorization not verified.")
                owner_pin = (revision, digest, before)
            old = device.load_ledger_anchor(self.address)
            device.pin_audited_ledger_anchor(self.address, [b.block_hash for b in self.blocks],
                                             expected_previous=old, consent=True)
            device.publish_startup_selection(self.address, local, consent=True, owner_pin=owner_pin)
            return "ENCRYPTED_STARTUP_SELECTED_RESTART_REQUIRED"

    def advance_encrypted_ledger_anchor(self, *, consent: bool = False,
                                        current_password: str = "", current_pin: str = "",
                                        totp_code: str = "") -> tuple[int, str]:
        if consent is not True or not getattr(self, "_startup_selection_required", False):
            raise PermissionError("Configured encrypted startup and explicit consent required.")
        from . import device_key_store as device
        with self._lock, _KEY_SYNC_LOCK:
            data = self._read_wallet_data()
            self._check_lockout()
            if not _wallet_password_matches(data, current_password, current_pin):
                self._record_failed_attempt()
                raise PermissionError("Current wallet credentials not verified.")
            if data.get("totp_confirmed") or data.get("onchain_2fa_commitment") or self.get_onchain_2fa_commitment():
                if self.verify_authenticator_login(totp_code) is not True:
                    raise PermissionError("Authenticator verification required.")
            self._require_configured_ledger(self.blocks)
            if not self.chain_path.is_file() or self._load_or_init_chain() != self.blocks:
                raise PermissionError("Ledger differs from current disk history.")
            old = device.load_ledger_anchor(self.address)
            return device.pin_audited_ledger_anchor(self.address, [b.block_hash for b in self.blocks],
                                                   expected_previous=old, consent=True)

    def repair_encrypted_owner_storage(self, owner_passphrase: str, *,
                                       consent: bool = False) -> str:
        if (consent is not True or not getattr(self, "_startup_selection_required", False)
                or self._configured_owner_pin is None):
            raise PermissionError("Configured owner recovery consent required.")
        from . import device_key_store as device
        cloud = find_desktop_gdrive_vault()
        if cloud is None or cloud.resolve() != self._encrypted_wallet_storage.cloud_dir.resolve():
            raise PermissionError("Configured vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            if device.load_startup_policy(self.wallet_path.parent) != (self.address, self._configured_owner_pin):
                raise PermissionError("Native owner policy changed.")
            if device.repair_configured_owner(self.wallet_path.parent, cloud, owner_passphrase,
                                               consent=True) != self._configured_owner_pin[:2]:
                raise PermissionError("Owner recovery not verified.")
            self.configured_owner_checkpoint()
            return "ENCRYPTED_OWNER_REPAIRED"

    def repair_encrypted_wallet_storage(self, *, consent: bool = False) -> str:
        """Explicitly repair an enrolled encrypted wallet without plaintext writes."""
        if consent is not True or not getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Explicit encrypted wallet repair required.")
        from . import device_key_store as device
        from .encrypted_wallet_storage import EncryptedWalletStorage
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            old = self._encrypted_wallet_storage
            if cloud.resolve() != old.cloud_dir.resolve():
                raise PermissionError("Configured vault path changed.")
            if device.load_checkpoint(self.address) != old._checkpoint:
                raise PermissionError("Trusted wallet revision changed; restart required.")
            device.repair_pinned_wallet_copies(self.address, self.wallet_path.parent, cloud,
                                               consent=True)
            replacement = EncryptedWalletStorage(self.address, self.wallet_path.parent, cloud,
                                                 consent=True)
            try:
                data = replacement.read()
                if replacement._checkpoint != old._checkpoint:
                    raise PermissionError("Trusted wallet revision changed; restart required.")
                if data.get("address") != self.address or data.get("secret") != self._secret:
                    raise PermissionError("Recovered wallet identity mismatch.")
                if getattr(self, "_startup_selection_required", False):
                    self._require_configured_ledger(self.blocks)
            except Exception:
                replacement.close()
                raise
            old.close()
            self._encrypted_wallet_storage = replacement
            # Do not carry forward an unlocked nested authenticator from a
            # storage session that was previously unavailable.
            self.totp_secret = str(data.get("totp_secret") or "")
            return "ENCRYPTED_WALLET_REPAIRED"

    def sync_wallet_storage(self) -> dict[str, Any]:
        """Never send retained plaintext keys through the encrypted startup path."""
        if not getattr(self, "_encrypted_wallet_mode", False):
            return smart_sync_existing_gdrive_keys(self.wallet_path.parent, allow_wallet_pull=False)
        result = {"connected": False, "wallet": "DRIVE_OFFLINE", "owner": "ABSENT",
                  "dir": "", "checked": 0, "updated": 0, "wallet_local_changed": False}
        try:
            cloud = find_desktop_gdrive_vault()
            storage = self._encrypted_wallet_storage
            if cloud is None or cloud.resolve() != storage.cloud_dir.resolve():
                return result
            result.update(connected=True, dir=str(cloud))
            current = storage.read()
            if current.get("address") != self.address or current.get("secret") != self._secret:
                raise PermissionError("Wallet identity changed.")
            if getattr(self, "_startup_selection_required", False):
                if self.configured_owner_checkpoint() is not None:
                    result.update(owner="SYNCED", checked=2)
                else:
                    result.update(checked=1)
            else:
                result.update(checked=1)
            result["wallet"] = "SYNCED"
        except Exception:
            result["wallet"] = "INVALID_OR_UNREADABLE"
        return result

    def prepare_encrypted_key_backup(self, recovery_passphrase: str, *,
                                     consent: bool = False, include_owner: bool = False,
                                     totp_code: str = "", new_revision: bool = False,
                                     owner_recovery_passphrase: str | None = None) -> dict[str, str]:
        """Opt-in staging only. No automatic login or plaintext deletion."""
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy snapshot workflow unavailable in encrypted startup mode.")
        if consent is not True or getattr(self, "_isolated", False):
            raise PermissionError("Explicit live wallet backup consent is required.")
        from .portable_key_vault import create_encrypted_revision, create_owner_revision, stage_encrypted_pair
        vault = find_desktop_gdrive_vault()
        if vault is None:
            raise PermissionError("Configured synchronized vault is unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            # Validate existing copies without changing or reconciling plaintext.
            local_dir = self.wallet_path.parent
            wallet_raw, wallet = _validated_sync_data(self.wallet_path, False)
            cloud_raw, _ = _validated_sync_data(vault / self.wallet_path.name, False)
            if not hmac.compare_digest(wallet_raw, cloud_raw):
                raise PermissionError("Wallet copies require reconciliation before backup.")
            if wallet["address"] != self.address or wallet["secret"] != self._secret:
                raise PermissionError("Wallet identity changed; restart required.")
            if wallet.get("totp_confirmed") or wallet.get("onchain_2fa_commitment"):
                if not re.fullmatch(r"[0-9]{6}", totp_code or "") or not verify_totp_code(
                        getattr(self, "totp_secret", ""), totp_code):
                    raise PermissionError("Fresh Google Authenticator verification is required.")
            owner_raw = None
            if include_owner:
                self._require_owner_key()
                owner_raw, _ = _validated_sync_data(self.owner_key_path, True)
                cloud_owner, _ = _validated_sync_data(vault / self.owner_key_path.name, True)
                if not hmac.compare_digest(owner_raw, cloud_owner):
                    raise PermissionError("Owner copies require reconciliation before backup.")
            if owner_raw is not None:
                if (not new_revision or not isinstance(owner_recovery_passphrase, str)
                        or len(owner_recovery_passphrase) < 16
                        or not isinstance(recovery_passphrase, str)
                        or len(recovery_passphrase) < 16
                        or hmac.compare_digest(owner_recovery_passphrase.encode("utf-8"),
                                               recovery_passphrase.encode("utf-8"))):
                    raise PermissionError("Separate owner recovery phrase and revision required.")
            if new_revision:
                revision = create_encrypted_revision(wallet_raw, recovery_passphrase,
                    local_dir, vault)
                result = {"wallet": "SYNCED", "revision": revision}
                if owner_raw is not None:
                    owner_revision, owner_digest = create_owner_revision(
                        owner_raw, owner_recovery_passphrase, local_dir, vault,
                        wallet_passphrase=recovery_passphrase)
                    result.update(owner="SYNCED", owner_revision=owner_revision,
                                  owner_checkpoint=owner_digest)
                return result
            return {"wallet": stage_encrypted_pair(wallet_raw, "wallet",
                        recovery_passphrase, local_dir, vault)}

    def owner_access_status(self) -> str:
        """Safe diagnostic code, without key material, email or file contents."""
        try:
            self._require_owner_key()
            return "OWNER_VERIFIED"
        except PermissionError as exc:
            return str(exc)

    def is_owner(self) -> bool:
        try:
            self._require_owner_key()
            return True
        except PermissionError:
            return False

    def is_signed_in(self) -> bool:
        return bool(str(self.google_email or "").strip() and "@" in str(self.google_email))

    def record_measured_gpu_tps(self, tps: float, model_name: str = "") -> dict[str, Any]:
        """Records real GPU tok/s into HMAC-signed local telemetry & returns signed P2P telemetry packet (zero ledger bloat)."""
        val_tps = round(float(tps or 0.0), 2)
        if val_tps <= 0.5 or val_tps > MAX_PHYSICAL_TPS:
            raise ValueError(f"Invalid measured GPU speed: {val_tps} tok/s.")
        st = verify_swarm_eligibility()
        if not st.eligible:
            raise PermissionError(f"GPU node not eligible: {st.reason}")
        v_gb = round(float(st.vram_gb or 12.0), 1)
        tier = gpu_vram_tier(v_gb)
        clean_m = re.sub(r"[^A-Za-z0-9._:/-]", "", str(model_name or "local"))[:40] or "local"
        _g_nm = str(getattr(st, "gpu_name", None) or getattr(st, "gpu", None) or getattr(st, "device_name", None) or "Discrete GPU")
        GLOBAL_TPS_TELEMETRY.record_gpu_model_sample(_g_nm, v_gb, clean_m, val_tps)
        med_now = GLOBAL_TPS_TELEMETRY.median_tps(v_gb) or val_tps
        lim_now = GLOBAL_TPS_TELEMETRY.dynamic_max_tps(v_gb)
        pkt = {
            "type": "CHPOK_TPS_TELEMETRY",
            "sender": self.address,
            "gpu": _g_nm,
            "tier": tier,
            "vram_gb": v_gb,
            "measured_tps": val_tps,
            "median_tps": med_now,
            "dynamic_limit_tps": lim_now,
            "samples": GLOBAL_TPS_TELEMETRY.sample_count(v_gb),
            "model": clean_m,
            "timestamp": round(time.time(), 2),
        }
        if self.private_key_hex:
            msg = f"TPS:{pkt['sender']}:{pkt['tier']}:{pkt['vram_gb']}:{pkt['measured_tps']}:{pkt['timestamp']}"
            pkt["signature"] = f"ed25519:{self.public_key_hex}:{sign_ed25519_message(self.private_key_hex, msg)}"
        return pkt

    @staticmethod
    def _governance_params(block: ChpokBlock) -> dict[str, float]:
        prefix, pubkey, signature = block.signature.partition("|2FA:")[0].split(":", 2)
        fingerprint = block.gpu_fingerprint
        message = (
            f"TX:{block.index}:{block.prev_hash}:{block.sender}:"
            f"CHPOK_GOVERNANCE:0.0:0.0:0.0:{fingerprint}"
        )
        if (
            block.sender != OWNER_TREASURY_ADDRESS
            or prefix != "owner_ed25519" or pubkey != OWNER_PUBLIC_KEY_HEX
            or any((block.amount_chpok, block.fee_treasury, block.burned_chpok))
            or not fingerprint.startswith("GOV:")
            or not verify_governance_command(message, signature)
        ):
            raise ValueError("Invalid CHPOK governance authorization")
        fields = dict(part.split("=", 1) for part in fingerprint[4:].split(":"))
        params = {
            "worker_share_pct": round(float(fields["w"]), 2),
            "treasury_fee_pct": round(float(fields["t"]), 2),
            "burn_pct": round(float(fields["b"]), 2),
        }
        if not all(0 <= value <= 100 for value in params.values()) or abs(sum(params.values()) - 100) > 0.05:
            raise ValueError("Invalid CHPOK governance percentages")
        for field, key, low, high, digits in (
            ("r", "reward_per_1k_tokens", 0.0001, 5.0, 6),
            ("v", "min_vram_gb", 6.0, math.inf, 1),
            ("cf", "chat_base_fee_chpok", 0.0000001, math.inf, 8),
        ):
            if field in fields:
                value = round(float(fields[field]), digits)
                if not math.isfinite(value) or not low <= value <= high:
                    raise ValueError(f"Invalid CHPOK governance value: {field}")
                params[key] = value
        return params

    def sync_params_from_chain(self, chain_blocks: list[ChpokBlock] | None = None) -> dict[str, Any]:
        """Apply authenticated governance updates in ledger order."""
        blocks = chain_blocks if chain_blocks is not None else getattr(self, "blocks", [])
        updated = dict(self.params)
        updated.update(DEFAULT_NETWORK_PARAMS)
        updated.pop("_last_gov_block", None)
        for block in blocks:
            if block.recipient == "CHPOK_GOVERNANCE":
                try:
                    updated.update(self._governance_params(block))
                except (ValueError, KeyError, TypeError, AttributeError):
                    continue
        if updated != self.params:
            self.params = updated
            try:
                self.params_path.write_text(json.dumps(updated, indent=2), encoding="utf-8")
            except OSError:
                logging.getLogger(__name__).warning("Could not update the CHPOK parameter cache", exc_info=True)
        return self.params

    def verify_encrypted_owner_signing(self, revision: str, checkpoint: str,
                                       owner_passphrase: str, *,
                                       consent: bool = False, totp_code: str = "") -> str:
        """Explicit read-only signing preflight, never a ledger transaction."""
        if consent is not True or getattr(self, "_isolated", False) or getattr(self, "_force_non_owner", False):
            raise PermissionError("Owner signing preview unavailable.")
        from .encrypted_owner_storage import EncryptedOwnerSigner
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        # Keep existing owner/account authorization and require the existing
        # authenticator when bound locally or in the ledger.
        with self._lock, _KEY_SYNC_LOCK:
            self._require_owner_key()
            commitment = self.get_onchain_2fa_commitment()
            if self.is_2fa_confirmed() or commitment:
                secret = str(getattr(self, "totp_secret", "") or "")
                if (not secret or not re.fullmatch(r"[0-9]{6}", totp_code or "")
                        or not verify_totp_code(secret, totp_code)):
                    raise PermissionError("Fresh owner authenticator verification required.")
                if commitment and not hmac.compare_digest(
                        commitment, hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()):
                    raise PermissionError("Authenticator commitment mismatch.")
            signer = EncryptedOwnerSigner(revision, checkpoint, self.owner_key_path.parent,
                                          cloud, consent=True)
            challenge = "BLACKCHPOK:ENCRYPTED-OWNER-PREFLIGHT:v1:" + secrets.token_hex(32)
            signature = signer.sign(challenge, owner_passphrase, google_email=self.google_email)
            prefix, pub, sig = signature.split(":", 2)
            if prefix != "owner_ed25519" or pub != OWNER_PUBLIC_KEY_HEX or not verify_governance_command(challenge, sig):
                raise PermissionError("Encrypted owner signature verification failed.")
            return "ENCRYPTED_OWNER_SIGNING_VERIFIED"

    def _sign_owner_block(self, message: str) -> str:
        # Re-read and revalidate the actual key at signing time, including
        # account restrictions. No cached UI permission can authorize a block.
        private_key = self._require_owner_key()
        signature = sign_ed25519_message(private_key, message)
        if not verify_governance_command(message, signature):
            raise PermissionError("Owner signature verification failed.")
        return f"owner_ed25519:{OWNER_PUBLIC_KEY_HEX}:{signature}"

    def _encrypted_owner_session_context(self) -> str:
        if getattr(self, "_isolated", False) or getattr(self, "_force_non_owner", False):
            raise PermissionError("Owner operations unavailable in this node.")
        wallet = self._read_wallet_data()
        if wallet.get("address") != self.address or wallet.get("secret") != self._secret:
            raise PermissionError("Active wallet identity mismatch.")
        if str(wallet.get("google_email") or "").strip().lower() != str(self.google_email or "").strip().lower():
            raise PermissionError("Active wallet account mismatch.")
        state = {"wallet": wallet, "commitments": [self.get_onchain_2fa_commitment(addr)
                         for addr in (self.address, OWNER_TREASURY_ADDRESS)]}
        return hashlib.sha256(json.dumps(state, sort_keys=True, ensure_ascii=False).encode()).hexdigest()

    def authorize_encrypted_owner_session(self, revision: str, checkpoint: str,
                                          owner_passphrase: str, *,
                                          consent: bool = False, totp_code: str = "") -> tuple:
        """Issue a short-lived signed UI proof; retain no recovery phrase or key."""
        if consent is not True:
            raise PermissionError("Explicit owner authorization required.")
        from .encrypted_owner_storage import EncryptedOwnerSigner
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            context = self._encrypted_owner_session_context()
            signer = EncryptedOwnerSigner(revision, checkpoint, self.owner_key_path.parent, cloud, consent=True)
            cipher_digest = signer.ciphertext_digest()
            expires = time.monotonic() + 120.0
            nonce = secrets.token_hex(32)
            fields = (revision, checkpoint, context, cipher_digest, expires, nonce, str(cloud.resolve()))
            challenge = "BLACKCHPOK:OWNER-UI-SESSION:v1:" + json.dumps(fields, ensure_ascii=False)
            signature = self._sign_authorized_owner_operation(
                challenge, totp_code, (revision, checkpoint, owner_passphrase))
            if signer.ciphertext_digest() != cipher_digest or self._encrypted_owner_session_context() != context:
                raise PermissionError("Owner authorization context changed.")
            return fields + (signature,)

    def encrypted_owner_session_valid(self, session: tuple) -> bool:
        """Revalidate a UI proof, expiry, account, wallet and mounted ciphertexts.

        This is not transaction authorization; each operation still decrypts the
        owner key again and checks the current authenticator.
        """
        try:
            revision, checkpoint, context, cipher_digest, expires, nonce, folder, signature = session
            if not isinstance(expires, (int, float)) or not math.isfinite(expires) or time.monotonic() >= expires:
                return False
            from .encrypted_owner_storage import EncryptedOwnerSigner
            cloud = find_desktop_gdrive_vault()
            if cloud is None or str(cloud.resolve()) != folder:
                return False
            with _KEY_SYNC_LOCK:
                if self._encrypted_owner_session_context() != context:
                    return False
                if getattr(self, "_startup_selection_required", False):
                    if self.configured_owner_checkpoint() != (revision, checkpoint):
                        return False
                signer = EncryptedOwnerSigner(revision, checkpoint, self.owner_key_path.parent, cloud, consent=True)
                if signer.ciphertext_digest() != cipher_digest:
                    return False
                prefix, public, sig = signature.split(":", 2)
                challenge = "BLACKCHPOK:OWNER-UI-SESSION:v1:" + json.dumps(session[:-1], ensure_ascii=False)
                return (prefix == "owner_ed25519" and public == OWNER_PUBLIC_KEY_HEX
                        and verify_governance_command(challenge, sig))
        except Exception:
            return False

    def _sign_authorized_owner_operation(self, message: str, totp_code: str,
                                         encrypted_owner: tuple[str, str, str] | None,
                                         ) -> str:
        """Use one explicitly selected owner signing backend; never fall back."""
        if encrypted_owner is None:
            return self._sign_owner_block(message)
        if getattr(self, "_isolated", False) or getattr(self, "_force_non_owner", False):
            raise PermissionError("Owner operations unavailable in this node.")
        if (not isinstance(encrypted_owner, tuple) or len(encrypted_owner) != 3
                or not all(isinstance(value, str) and value for value in encrypted_owner)):
            raise PermissionError("Complete encrypted owner authorization required.")
        from .encrypted_owner_storage import EncryptedOwnerSigner
        cloud = find_desktop_gdrive_vault()
        if cloud is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        with _KEY_SYNC_LOCK:
            wallet = self._read_wallet_data()
            if wallet.get("address") != self.address or wallet.get("secret") != self._secret:
                raise PermissionError("Active wallet identity mismatch.")
            mail = str(wallet.get("google_email") or "").strip().lower()
            if mail != str(self.google_email or "").strip().lower():
                raise PermissionError("Active wallet account mismatch.")
            commitments = {self.get_onchain_2fa_commitment(addr)
                           for addr in (self.address, OWNER_TREASURY_ADDRESS)} - {""}
            if wallet.get("totp_confirmed") or wallet.get("onchain_2fa_commitment") or commitments:
                secret = str(self.totp_secret or "")
                if (not secret or not re.fullmatch(r"[0-9]{6}", totp_code or "")
                        or not verify_totp_code(secret, totp_code)):
                    raise PermissionError("Fresh owner authenticator verification required.")
                digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
                if any(not hmac.compare_digest(c, digest) for c in commitments):
                    raise PermissionError("Owner authenticator commitment mismatch.")
                if wallet.get("onchain_2fa_commitment") and not hmac.compare_digest(
                        str(wallet["onchain_2fa_commitment"]), digest):
                    raise PermissionError("Wallet authenticator commitment mismatch.")
                if wallet.get("totp_secret") and not hmac.compare_digest(
                        str(wallet["totp_secret"]), secret):
                    raise PermissionError("Wallet authenticator mismatch.")
            revision, checkpoint, phrase = encrypted_owner
            if getattr(self, "_startup_selection_required", False):
                if self.configured_owner_checkpoint() != (revision, checkpoint):
                    raise PermissionError("Owner revision not authorized by native startup policy.")
            signer = EncryptedOwnerSigner(revision, checkpoint, self.owner_key_path.parent,
                                          cloud, consent=True)
            return signer.sign(message, phrase, google_email=mail)

    def owner_update_economics(self, *, worker_pct: float, treasury_pct: float, burn_pct: float, reward_per_1k: float, min_vram: float, chat_base_fee: float | None = None, totp_code: str = "",
                               encrypted_owner: tuple[str, str, str] | None = None) -> dict[str, Any]:
        if encrypted_owner is None:
            self._require_owner_key()
        if self.is_2fa_confirmed() and (not totp_code or not verify_totp_code(self.totp_secret, totp_code)):
            raise PermissionError("Owner On-Chain 2FA required to update network economics!")
        total = round(float(worker_pct) + float(treasury_pct) + float(burn_pct), 2)
        if abs(total - 100.0) > 0.01:
            raise ValueError(f"Percentages must sum to 100% (got {total}%).")
        cur_chat_fee = float(self.params.get("chat_base_fee_chpok", 0.0000034)) if chat_base_fee is None else max(0.0000001, round(float(chat_base_fee), 8))
        w_clean = round(float(worker_pct), 2)
        t_clean = round(float(treasury_pct), 2)
        b_clean = round(float(burn_pct), 2)
        r_clean = max(0.0001, min(5.0, round(float(reward_per_1k), 6)))
        v_clean = max(6.0, round(float(min_vram), 1))
        with self._lock:
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            gov_fp = f"GOV:w={w_clean}:t={t_clean}:b={b_clean}:r={r_clean}:v={v_clean}:cf={cur_chat_fee}"
            sender = OWNER_TREASURY_ADDRESS
            tx_msg = f"TX:{idx}:{prev.block_hash}:{sender}:CHPOK_GOVERNANCE:0.0:0.0:0.0:{gov_fp}"
            sig = self._sign_authorized_owner_operation(tx_msg, totp_code, encrypted_owner)
            commit_2fa = self.get_onchain_2fa_commitment(sender)
            if commit_2fa:
                p2fa = hashlib.sha256(f"{commit_2fa}:{prev.block_hash}:CHPOK_GOVERNANCE:0.0".encode()).hexdigest()
                sig = f"{sig}|2FA:{p2fa}"
            bh = self._compute_hash(idx, ts, prev.block_hash, sender, "CHPOK_GOVERNANCE", 0.0, 0.0, 0.0, gov_fp, 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, sender, "CHPOK_GOVERNANCE", 0.0, 0.0, 0.0, gov_fp, 0, sig, bh)
            candidate = self.blocks + [blk]
            ok, reason = self.validate_ledger_security(candidate)
            if not ok:
                raise ValueError(reason)
            self._save_chain(candidate)
            self.blocks = candidate
            self.params["_last_gov_block"] = asdict(blk)
            return dict(self.params)

    def owner_mint_tokens(self, *, recipient: str, amount: float, totp_code: str = "",
                          encrypted_owner: tuple[str, str, str] | None = None) -> ChpokBlock:
        if encrypted_owner is None:
            self._require_owner_key()
        if self.is_2fa_confirmed() and (not totp_code or not verify_totp_code(self.totp_secret, totp_code)):
            raise PermissionError("Owner 2FA Google Authenticator required for minting!")
        rcp = str(recipient or OWNER_TREASURY_ADDRESS).strip()
        if not rcp.startswith("chpok1") or len(rcp) < 20:
            raise ValueError("Invalid recipient address (must start with 'chpok1').")
        amt = round(float(amount), 6)
        if not math.isfinite(amt) or amt <= 0.0:
            raise ValueError("Mint amount must be positive.")
        if amt > 500_000.0:
            raise ValueError("Single mint safety limit exceeded (max 500,000 $CHPOK per transaction).")
        with self._lock:
            supply_now = self.total_minted_supply()
            if supply_now + amt > MAX_SUPPLY_CHPOK:
                raise PermissionError(f"Hard cap 21M exceeded: only {max(0.0, MAX_SUPPLY_CHPOK - supply_now):,.2f} $CHPOK available.")
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            tx_msg = f"TX:{idx}:{prev.block_hash}:OWNER_MINT:{rcp}:{amt}:0.0:0.0"
            sig = self._sign_authorized_owner_operation(tx_msg, totp_code, encrypted_owner)
            commit_2fa = self.get_onchain_2fa_commitment(self.address)
            if commit_2fa:
                p2fa = hashlib.sha256(f"{commit_2fa}:{prev.block_hash}:{rcp}:{amt}".encode("utf-8")).hexdigest()
                sig = f"{sig}|2FA:{p2fa}"
            fp = f"OWNER_GOVERNANCE|TO:{rcp[:14]}"
            bh = self._compute_hash(idx, ts, prev.block_hash, "OWNER_MINT", rcp, amt, 0.0, 0.0, fp, 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, "OWNER_MINT", rcp, amt, 0.0, 0.0, fp, 0, sig, bh)
            candidate = self.blocks + [blk]
            ok, reason = self.validate_ledger_security(candidate)
            if not ok:
                raise ValueError(reason)
            self._save_chain(candidate)
            self.blocks = candidate
            return blk


    def enroll_encrypted_wallet_device(self, revision: str, recovery_passphrase: str, *,
                                       consent: bool = False, totp_code: str = "") -> str:
        """Enroll a matching snapshot; do not activate or replace legacy storage."""
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy snapshot workflow unavailable in encrypted startup mode.")
        if consent is not True or getattr(self, "_isolated", False):
            raise PermissionError("Explicit live wallet enrollment consent required.")
        from .device_key_store import enroll_current_wallet_revision
        vault = find_desktop_gdrive_vault()
        if vault is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            raw, current = _validated_sync_data(self.wallet_path, False)
            cloud_raw, _ = _validated_sync_data(vault / self.wallet_path.name, False)
            if not hmac.compare_digest(raw, cloud_raw):
                raise PermissionError("Current wallet copies require reconciliation.")
            if current.get("address") != self.address or current.get("secret") != self._secret:
                raise PermissionError("Running wallet identity changed.")
            commitment = self.get_onchain_2fa_commitment()
            if current.get("totp_confirmed") or current.get("onchain_2fa_commitment") or commitment:
                secret = str(getattr(self, "totp_secret", "") or "")
                if (not secret or not re.fullmatch(r"[0-9]{6}", totp_code or "")
                        or not verify_totp_code(secret, totp_code)):
                    raise PermissionError("Fresh Google Authenticator verification required.")
                digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
                for expected in (commitment, current.get("onchain_2fa_commitment")):
                    if expected and not hmac.compare_digest(str(expected), digest):
                        raise PermissionError("Authenticator commitment mismatch.")
                if current.get("totp_secret") and not hmac.compare_digest(
                        str(current["totp_secret"]), secret):
                    raise PermissionError("Authenticator secret mismatch.")
                if not commitment and not current.get("onchain_2fa_commitment") and not current.get("totp_secret"):
                    raise PermissionError("No independently verifiable authenticator binding; recovery required.")
            enroll_current_wallet_revision(
                self.address, revision, recovery_passphrase, self.wallet_path.parent, vault,
                expected_wallet=current, consent=True)
            return "DEVICE_ENROLLED"

    def verify_encrypted_wallet_startup(self, *,
                                        recovery_passphrase: str | None = None) -> str:
        """Preflight encrypted startup without changing the running wallet.

        Until encrypted persistence is integrated, this method verifies exact
        equality with the current wallet including its security settings.
        It does not switch the active storage backend or bypass authorization.
        """
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy snapshot workflow unavailable in encrypted startup mode.")
        if getattr(self, "_isolated", False):
            raise PermissionError("Encrypted startup is unavailable in isolated mode.")
        from .device_key_store import open_pinned_wallet_data
        vault = find_desktop_gdrive_vault()
        if vault is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            _, current = _validated_sync_data(self.wallet_path, False)
            if current.get("address") != self.address or current.get("secret") != self._secret:
                raise PermissionError("Running wallet identity changed.")
            data = open_pinned_wallet_data(self.address, self.wallet_path.parent, vault,
                                          recovery_passphrase=recovery_passphrase)
            if data != current:
                raise PermissionError("Encrypted snapshot is stale or differs from active wallet.")
            return "ENCRYPTED_STARTUP_VERIFIED"

    def open_encrypted_storage_preview(self, *, consent: bool = False):
        """Open a verified storage session without switching active chain writes.

        The preview must match the current wallet exactly. It is intentionally
        not installed into the running node: ledger writers, owner separation
        and legacy synchronization still need a coordinated activation path.
        """
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy snapshot workflow unavailable in encrypted startup mode.")
        if consent is not True or getattr(self, "_isolated", False) or self.is_owner():
            raise PermissionError("Explicit member-wallet storage preview required.")
        from .encrypted_wallet_storage import EncryptedWalletStorage
        vault = find_desktop_gdrive_vault()
        if vault is None:
            raise PermissionError("Configured synchronized vault unavailable.")
        with self._lock, _KEY_SYNC_LOCK:
            current = self._read_wallet_data()
            if current.get("address") != self.address or current.get("secret") != self._secret:
                raise PermissionError("Running wallet identity changed.")
            storage = EncryptedWalletStorage(self.address, self.wallet_path.parent, vault,
                                             consent=True)
            try:
                if storage.read() != current:
                    raise PermissionError("Encrypted snapshot differs from active wallet.")
                return storage
            except Exception:
                storage.close()
                raise

    def _read_wallet_data(self) -> dict[str, Any]:
        """Central wallet storage reader; malformed or missing keys are errors."""
        with _KEY_SYNC_LOCK:
            if getattr(self, "_encrypted_wallet_mode", False):
                return self._encrypted_wallet_storage.read()
            from .device_key_store import legacy_startup_blocked
            if legacy_startup_blocked(self.wallet_path.parent):
                raise PermissionError("Encrypted startup selected; restart required.")
            _, data = _validated_sync_data(self.wallet_path, False)
            return data

    def _update_wallet_data(self, changes: dict[str, Any], *,
                            create: bool = False) -> dict[str, Any]:
        """Update only named fields; preserve identity and unrelated metadata.

        Storage is still the legacy backend. This boundary is intentionally
        separate from the encrypted snapshot and native credential stores.
        """
        with _KEY_SYNC_LOCK:
            if getattr(self, "_encrypted_wallet_mode", False):
                if create:
                    raise PermissionError("Encrypted identity creation refused.")
                return self._encrypted_wallet_storage.update_preferences(changes)
            from .device_key_store import legacy_startup_blocked
            if legacy_startup_blocked(self.wallet_path.parent):
                raise PermissionError("Encrypted startup selected; restart required.")
            if self.wallet_path.exists():
                if create:
                    raise PermissionError("Wallet already exists; creation refused.")
                old = self._read_wallet_data()
                merged = dict(old)
                merged.update(changes)
                if any(merged.get(k) != old.get(k) for k in ("address", "secret")):
                    raise PermissionError("Wallet identity replacement refused.")
                for key in ("totp_confirmed", "totp_secret_enc", "auth_salt",
                            "auth_verifier", "key_id", "secret_hex",
                            "onchain_2fa_commitment"):
                    if old.get(key) and not merged.get(key):
                        raise PermissionError("Wallet protection removal refused.")
                if merged.get("totp_secret_enc"):
                    merged.pop("totp_secret", None)
            elif create:
                merged = dict(changes)
            else:
                raise PermissionError("Existing wallet missing; update refused.")
            raw = json.dumps(merged, ensure_ascii=False).encode("utf-8")
            _validate_key_bytes(raw, False)
            atomic_safe_write_wallet_json(self.wallet_path, merged)
            return self._read_wallet_data()

    def _load_wallet(self) -> tuple[str, str, str, bool, str]:
        # A corrupt, unreadable or locked wallet is not a first launch.
        # Never replace an existing identity with newly generated credentials.
        if getattr(self, "_encrypted_wallet_mode", False):
            d = self._read_wallet_data()
            ts = str(d.get("totp_secret") or "").strip()
            if not ts and not d.get("totp_secret_enc"):
                raise PermissionError("Encrypted snapshot lacks authenticator material.")
            if not d.get("key_id") or not d.get("secret_hex"):
                raise PermissionError("Encrypted snapshot lacks existing user identity metadata.")
            return str(d["address"]), str(d["secret"]), ts, bool(d.get("passkey_enabled", False)), str(d.get("google_email") or "")
        if self.wallet_path.exists():
            try:
                d = self._read_wallet_data()
                ts = str(d.get("totp_secret") or "").strip()
                has_enc = bool(str(d.get("totp_secret_enc") or "").strip())
                if not ts and not has_enc:
                    if d.get("totp_confirmed"):
                        raise ValueError("Confirmed authenticator secret missing.")
                    ts = generate_totp_secret()
                    self._update_wallet_data({"totp_secret": ts})
                return str(d["address"]), str(d["secret"]), ts, bool(d.get("passkey_enabled", False)), str(d.get("google_email") or "")
            except Exception:
                raise PermissionError("Existing wallet could not be verified. Restore the original wallet; no replacement was generated.") from None
        if self.chain_path.exists():
            raise PermissionError("Existing ledger requires its original wallet. Reconnect the vault or restore the original key.")
        from .portable_key_vault import has_encrypted_wallet_artifacts
        if has_encrypted_wallet_artifacts(self.wallet_path.parent):
            raise PermissionError("Encrypted wallet recovery required; no replacement was generated.")
        if getattr(self, "_uses_desktop_vault", False):
            vault = find_desktop_gdrive_vault()
            if vault is None:
                raise PermissionError("Select and connect the existing cloud vault before wallet creation or recovery; no replacement was generated.")
            if has_encrypted_wallet_artifacts(vault):
                raise PermissionError("Encrypted wallet recovery required; no replacement was generated.")
        secret = secrets.token_hex(32)
        _, public_key = generate_ed25519_keypair(secret)
        addr = address_from_pubkey(public_key)
        totp = generate_totp_secret()
        self._save_wallet_fields(addr, secret, totp, False, "")
        return addr, secret, totp, False, ""


    def totp_uri(self) -> str:
        import urllib.parse
        acct = urllib.parse.quote(self.google_email or self.address[:16])
        return f"otpauth://totp/BlackChpokIDE:{acct}?secret={self.totp_secret}&issuer=BlackChpokIDE&digits=6&period=30"


    def has_pin_password(self) -> bool:
        try:
            d = self._read_wallet_data()
            return bool(d.get("auth_verifier") and d.get("auth_salt"))
        except Exception:
            return False

    def set_pin_password(self, password: str, pin: str) -> None:
        pw = str(password or "").strip()
        pn = str(pin or "").strip()
        if len(pw) < 6:
            raise ValueError("Master password must be at least 6 characters.")
        if not pn.isdigit() or not (4 <= len(pn) <= 8):
            raise ValueError("PIN must be 4 to 8 digits.")
        salt = secrets.token_hex(16)
        dk = hashlib.pbkdf2_hmac("sha256", f"{pw}:{pn}".encode("utf-8"), salt.encode("ascii"), 200_000).hex()
        self._update_wallet_data({"auth_salt": salt, "auth_verifier": dk})

    def rotate_encrypted_wallet_password(self, *, current_password: str, current_pin: str,
                                         new_password: str, new_pin: str,
                                         totp_code: str = "", vault_pin: str = "",
                                         consent: bool = False) -> None:
        if consent is not True or not getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Explicit encrypted wallet rotation required.")
        with self._lock, _KEY_SYNC_LOCK:
            self._check_lockout()
            data = self._read_wallet_data()
            if data.get("address") != self.address or data.get("secret") != self._secret:
                raise PermissionError("Wallet identity mismatch.")
            if not _wallet_password_matches(data, current_password, current_pin):
                self._record_failed_attempt()
                raise PermissionError("Current wallet credentials not verified.")
            self._encrypted_wallet_storage.rotate_password(
                current_password=current_password, current_pin=current_pin,
                new_password=new_password, new_pin=new_pin, totp_code=totp_code,
                vault_pin=vault_pin, ledger_commitment=self.get_onchain_2fa_commitment(),
                consent=True)
            self._reset_failed_attempts()

    def rotate_encrypted_authenticator_protection(self, *, current_password: str,
                                                   current_pin: str, current_vault_pin: str,
                                                   new_vault_phrase: str, totp_code: str,
                                                   consent: bool = False) -> None:
        if consent is not True or not getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Explicit encrypted authenticator protection required.")
        with self._lock, _KEY_SYNC_LOCK:
            self._check_lockout()
            data = self._read_wallet_data()
            if data.get("address") != self.address or data.get("secret") != self._secret:
                raise PermissionError("Wallet identity mismatch.")
            if not _wallet_password_matches(data, current_password, current_pin):
                self._record_failed_attempt()
                raise PermissionError("Current wallet credentials not verified.")
            self._encrypted_wallet_storage.rotate_authenticator_protection(
                current_password=current_password, current_pin=current_pin,
                current_vault_pin=current_vault_pin, new_vault_phrase=new_vault_phrase,
                totp_code=totp_code, ledger_commitment=self.get_onchain_2fa_commitment(),
                consent=True)
            self.totp_secret = ""
            self._reset_failed_attempts()

    def verify_pin_password(self, password: str, pin: str) -> bool:
        self._check_lockout()
        d = self._read_wallet_data()
        if not _wallet_password_matches(d, password, pin):
            self._record_failed_attempt()
            raise ValueError("Wrong Master Password or PIN code.")
        self._reset_failed_attempts()
        return True


    def user_key_path(self) -> Path:
        return self.wallet_path

    def ensure_user_identity_key(self) -> str:
        with _KEY_SYNC_LOCK:
            d = self._read_wallet_data()
            if d.get("key_id") and d.get("secret_hex"):
                return str(d["key_id"])
            if d.get("key_id") or d.get("secret_hex"):
                raise PermissionError("Incomplete user identity; recovery required.")
            sec = secrets.token_hex(32)
            kid = f"key_{hashlib.sha256(sec.encode()).hexdigest()[:24]}"
            self._update_wallet_data({"key_id": kid, "secret_hex": sec,
                                      "wallet": self.address,
                                      "created_at": d.get("created_at", time.time())})
            return kid

    def has_physical_key(self) -> bool:
        if getattr(self, "_encrypted_wallet_mode", False):
            self._read_wallet_data()
            return True
        return self.user_key_path().is_file() or self.owner_key_path.is_file()

    def authenticator_dialog_state(self) -> str:
        """Read the selected wallet backend, not the presence of a legacy file."""
        data = self._read_wallet_data()
        if data.get("totp_secret_enc"):
            if self.totp_secret:
                return "READY"
            return "PHRASE_REQUIRED" if data.get("totp_vault_format") == "passphrase-v1" else "PIN_REQUIRED"
        secret = str(data.get("totp_secret") or "").strip()
        if not secret:
            return "UNAVAILABLE"
        self.totp_secret = secret
        return "READY"

    def verify_authenticator_login(self, code: str) -> bool:
        self._check_lockout()
        data = self._read_wallet_data()
        if data.get("address") != self.address or data.get("secret") != self._secret:
            raise PermissionError("Wallet identity mismatch.")
        secret = str(self.totp_secret or "")
        if data.get("totp_secret") and not hmac.compare_digest(
                str(data["totp_secret"]), secret):
            raise PermissionError("Authenticator secret mismatch.")
        digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{secret}".encode()).hexdigest()
        for expected in (self.get_onchain_2fa_commitment(), data.get("onchain_2fa_commitment")):
            if expected and not hmac.compare_digest(str(expected), digest):
                raise PermissionError("Authenticator commitment mismatch.")
        if not secret or not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code) or not verify_totp_code(secret, code):
            self._record_failed_attempt()
            raise ValueError("Wrong 6-digit Google Authenticator code.")
        self._reset_failed_attempts()
        return True


    def get_gpu_allocation_pct(self) -> int:
        if getattr(self, "_encrypted_wallet_mode", False):
            d = self._read_wallet_data()
            return max(10, min(100, int(d.get("gpu_allocation_pct", 100))))
        try:
            if self.wallet_path.is_file():
                d = self._read_wallet_data()
                val = int(d.get("gpu_allocation_pct", 100))
                return max(10, min(100, val))
        except Exception:
            pass
        return 100

    def set_gpu_allocation_pct(self, pct: int) -> int:
        clean_pct = max(10, min(100, int(pct)))
        self._update_wallet_data({"gpu_allocation_pct": clean_pct})
        return clean_pct

    def get_2fa_settings(self) -> dict[str, Any]:
        if getattr(self, "_encrypted_wallet_mode", False):
            d = self._read_wallet_data()
            return {"auto_lock_minutes": int(d.get("auto_lock_minutes", 2)),
                    "chat_require_2fa": bool(d.get("chat_require_2fa", False))}
        try:
            if self.wallet_path.is_file():
                d = self._read_wallet_data()
                ts = str(d.get("totp_secret") or "").strip()
                if ts:
                    self.totp_secret = ts
                return {
                    "auto_lock_minutes": int(d.get("auto_lock_minutes", 2)),
                    "chat_require_2fa": bool(d.get("chat_require_2fa", False)),
                }
        except Exception:
            pass
        return {"auto_lock_minutes": 2, "chat_require_2fa": False}

    def save_2fa_settings(self, *, auto_lock_minutes: int, chat_require_2fa: bool) -> dict[str, Any]:
        mins = int(auto_lock_minutes) if int(auto_lock_minutes) in (0, 1, 2, 3) else 2
        cfg = {"auto_lock_minutes": mins, "chat_require_2fa": bool(chat_require_2fa)}
        with _KEY_SYNC_LOCK:
            d = self._read_wallet_data()
            changes = dict(cfg)
            if (not getattr(self, "_encrypted_wallet_mode", False)
                    and self.totp_secret and not d.get("totp_secret_enc")):
                changes["totp_secret"] = self.totp_secret
            self._update_wallet_data(changes)
        return cfg

    def _onchain_2fa_binding(self, addr: str | None = None) -> tuple[int, str]:
        target = addr or self.address
        binding = (0, "")
        for b in self.blocks:
            if b.sender == target and b.recipient == "CHPOK_2FA_BIND":
                current = _parse_2fa_binding_payload(str(b.gpu_fingerprint or ""))
                if binding[0] == 2 and (current[0] != 2 or current[1] != binding[1]):
                    raise PermissionError("Authenticator binding downgrade or replacement.")
                binding = current
        return binding

    def get_onchain_2fa_commitment(self, addr: str | None = None) -> str:
        return self._onchain_2fa_binding(addr)[1]

    def is_2fa_confirmed(self) -> bool:
        if getattr(self, "_encrypted_wallet_mode", False):
            d = self._read_wallet_data()
            return bool(d.get("totp_confirmed") or self.get_onchain_2fa_commitment())
        try:
            if self.wallet_path.is_file():
                d = self._read_wallet_data()
                if bool(d.get("totp_confirmed")) and (str(d.get("totp_secret_enc") or "").strip() or str(d.get("totp_secret") or "").strip()):
                    return True
        except Exception:
            pass
        return False

    def has_recoverable_2fa_secret(self) -> bool:
        if getattr(self, "_encrypted_wallet_mode", False):
            d = self._read_wallet_data()
            return bool(d.get("totp_confirmed") and (d.get("totp_secret") or d.get("totp_secret_enc")))
        try:
            if self.wallet_path.is_file():
                d = self._read_wallet_data()
                if not bool(d.get("totp_confirmed")):
                    return False
                if str(d.get("totp_secret") or "").strip() or str(d.get("totp_secret_enc") or "").strip():
                    return True
        except Exception:
            pass
        return False

    def unlock_2fa_with_pin(self, pin: str) -> bool:
        try:
            d = self._read_wallet_data()
            enc_b64 = str(d.get("totp_secret_enc") or "").strip()
            if not enc_b64:
                return bool(self.totp_secret)
            dec = decrypt_cloud_vault(enc_b64, str(pin or ""))
            ts = str(dec.get("totp_secret") or "").strip()
            if ts:
                if getattr(self, "_encrypted_wallet_mode", False):
                    digest = hashlib.sha256(f"CHPOK_2FA_COMMIT:{ts}".encode()).hexdigest()
                    for expected in (self.get_onchain_2fa_commitment(), d.get("onchain_2fa_commitment")):
                        if expected and not hmac.compare_digest(str(expected), digest):
                            return False
                self.totp_secret = ts
                return True
        except Exception:
            pass
        return False

    def confirm_2fa_binding(self, code: str, vault_pin: str = "") -> bool:
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Authenticator changes require encrypted credential rotation.")
        if not isinstance(code, str) or not re.fullmatch(r"[0-9]{6}", code) or not verify_totp_code(self.totp_secret, code):
            return False
        commit_hex = hashlib.sha256(f"CHPOK_2FA_COMMIT:{self.totp_secret}".encode("utf-8")).hexdigest()
        with self._lock:
            version, previous_commitment = self._onchain_2fa_binding(self.address)
            if previous_commitment and not hmac.compare_digest(previous_commitment, commit_hex):
                raise PermissionError("Authenticator replacement requires a separate migration protocol.")
            if version != 2:
                prev = self.blocks[-1]
                idx, ts = prev.index + 1, time.time()
                fp = f"2FA_COMMIT_V2:{commit_hex}"
                tx_msg = _2fa_binding_signature_message(idx, prev.block_hash, self.address, fp)
                if self.address == OWNER_TREASURY_ADDRESS and self.owner_key_path.is_file():
                    sig = self._sign_owner_block(tx_msg)
                else:
                    _tx_ed = sign_ed25519_message(self.private_key_hex, tx_msg)
                    sig = f"ed25519:{self.public_key_hex}:{_tx_ed}"
                bh = self._compute_hash(idx, ts, prev.block_hash, self.address, "CHPOK_2FA_BIND", 0.0, 0.0, 0.0, fp, 0, sig)
                blk = ChpokBlock(idx, ts, prev.block_hash, self.address, "CHPOK_2FA_BIND", 0.0, 0.0, 0.0, fp, 0, sig, bh)
                candidate = self.blocks + [blk]
                ok, reason = self.validate_ledger_security(candidate)
                if not ok:
                    raise PermissionError(reason)
                self._save_chain(candidate)
                self.blocks = candidate
        changes = {"totp_confirmed": True}
        if vault_pin:
            changes["totp_secret_enc"] = encrypt_cloud_vault({"totp_secret": self.totp_secret}, vault_pin)
            changes["totp_secret"] = ""
        else:
            changes["totp_secret"] = self.totp_secret
        self._update_wallet_data(changes)
        return True
    def _sec_state_path(self) -> Path:
        return self.wallet_path.with_name("security_guard.json")

    def _check_lockout(self) -> None:
        sp = self._sec_state_path()
        if sp.is_file():
            try:
                st = json.loads(sp.read_text(encoding="utf-8"))
                until = float(st.get("locked_until", 0))
                if time.time() < until:
                    mins = int((until - time.time()) // 60) + 1
                    raise PermissionError(f"Security lockout active ({mins} min left after 5 failed attempts).")
            except PermissionError:
                raise
            except Exception:
                pass

    def _record_failed_attempt(self) -> None:
        sp = self._sec_state_path()
        st = json.loads(sp.read_text(encoding="utf-8")) if sp.is_file() else {"fails": 0, "locked_until": 0}
        st["fails"] = int(st.get("fails", 0)) + 1
        if st["fails"] >= 5:
            st["locked_until"] = time.time() + 900
            st["fails"] = 0
        sp.write_text(json.dumps(st, indent=2), encoding="utf-8")

    def _reset_failed_attempts(self) -> None:
        sp = self._sec_state_path()
        if sp.is_file():
            sp.write_text(json.dumps({"fails": 0, "locked_until": 0}), encoding="utf-8")

    def _save_wallet_fields(self, addr: str, secret: str, totp: str, passkey: bool, email: str) -> None:
        self._update_wallet_data({"address": addr, "secret": secret, "totp_secret": totp,
                                  "passkey_enabled": passkey, "google_email": email},
                                 create=not self.wallet_path.exists())
        if getattr(self, "_uses_desktop_vault", False):
            smart_sync_existing_gdrive_keys(self.wallet_path.parent, allow_wallet_pull=False)

    def update_security(self, *, passkey_enabled: bool | None = None, google_email: str | None = None) -> None:
        changes = {}
        if passkey_enabled is not None:
            changes["passkey_enabled"] = bool(passkey_enabled)
        if google_email is not None:
            changes["google_email"] = str(google_email).strip()
        data = self._update_wallet_data(changes)
        self.passkey_enabled = bool(data.get("passkey_enabled", False))
        self.google_email = str(data.get("google_email") or "")

    def export_encrypted_vault(self, passphrase: str) -> str:
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy export unavailable in encrypted startup mode.")
        owner_blob = json.loads(self.owner_key_path.read_text(encoding="utf-8")) if (self.is_owner() and self.owner_key_path.is_file()) else None
        blob = encrypt_cloud_vault({"address": self.address, "secret": self._secret, "totp_secret": self.totp_secret, "passkey_enabled": self.passkey_enabled, "google_email": self.google_email, "owner_master": owner_blob, "exported_at": time.time()}, passphrase)
        self.cloud_mirror_path.write_text(blob, encoding="utf-8")
        return blob

    def restore_encrypted_vault(self, blob_b64: str, passphrase: str, totp_code: str = "") -> str:
        if getattr(self, "_encrypted_wallet_mode", False):
            raise PermissionError("Legacy restore unavailable in encrypted startup mode.")
        data = decrypt_cloud_vault(blob_b64.strip(), passphrase)
        if not isinstance(data, dict):
            raise ValueError("Invalid legacy backup.")
        with _KEY_SYNC_LOCK:
            current = self._read_wallet_data()
            if any(data.get(k) != current.get(k) for k in ("address", "secret")) or (
                    current.get("address") != self.address or current.get("secret") != self._secret):
                raise PermissionError("Backup identity does not match active wallet.")
            commitment = self.get_onchain_2fa_commitment()
            saved_totp = str(data.get("totp_secret") or "")
            if current.get("totp_confirmed") or commitment or saved_totp:
                active_totp = str(self.totp_secret or "")
                if not active_totp or not re.fullmatch(r"[0-9]{6}", totp_code or ""):
                    raise PermissionError("Fresh authenticator verification required.")
                if not verify_totp_code(active_totp, totp_code):
                    raise PermissionError("Invalid authenticator verification.")
                if saved_totp and not hmac.compare_digest(saved_totp, active_totp):
                    raise PermissionError("Backup authenticator differs from active wallet.")
                if commitment and not hmac.compare_digest(
                        commitment, hashlib.sha256(f"CHPOK_2FA_COMMIT:{active_totp}".encode()).hexdigest()):
                    raise PermissionError("Authenticator does not match ledger commitment.")
            # Legacy exports omit security metadata. They cannot replace a
            # running wallet or roll back its settings. Only a missing owner
            # key may be restored, after canonical verification.
            owner = data.get("owner_master")
            if owner is not None:
                if getattr(self, "_isolated", False) or getattr(self, "_force_non_owner", False):
                    raise PermissionError("Owner recovery unavailable in this node.")
                _verified_owner_private_key(owner)
                mail = str(current.get("google_email") or "").strip().lower()
                if mail and not hmac.compare_digest(
                        hashlib.sha256(mail.encode()).hexdigest(), OWNER_EMAIL_HASH):
                    raise PermissionError("Owner account mismatch.")
                if self.owner_key_path.exists() or self.owner_key_path.is_symlink():
                    _, existing = _validated_sync_data(self.owner_key_path, True)
                    if existing != owner:
                        raise PermissionError("Existing owner key conflicts with backup.")
                else:
                    raw = json.dumps(owner, ensure_ascii=False, indent=2).encode("utf-8")
                    _write_missing_key(self.owner_key_path, raw)
                    _validated_sync_data(self.owner_key_path, True)
            return self.address

    @staticmethod
    def _compute_hash(b_idx: int, ts: float, prev: str, snd: str, rcp: str, amt: float, fee: float, burn: float, fp: str, tok: int, sig: str) -> str:
        return hashlib.sha256(f"{b_idx}|{ts:.6f}|{prev}|{snd}|{rcp}|{amt:.6f}|{fee:.6f}|{burn:.6f}|{fp}|{tok}|{sig}".encode()).hexdigest()

    def _load_or_init_chain(self) -> list[ChpokBlock]:
        from . import ledger_disk
        if self.chain_path.exists() or self.chain_path.is_symlink():
            try:
                raw = ledger_disk.read_bytes(self.chain_path)
                loaded = [ChpokBlock(**b) for b in ledger_disk.decode_rows(raw)]
                if loaded and self.verify_chain(loaded):
                    current = ledger_disk.digest(raw)
                    if hasattr(self, "_ledger_disk_digest") and self._ledger_disk_digest != current:
                        raise PermissionError("Ledger changed on disk; restart and reconcile.")
                    self._ledger_disk_digest = current
                    return loaded
            except (OSError, ValueError, TypeError, OverflowError, RecursionError) as exc:
                raise ValueError("Could not load the existing CHPOK ledger.") from exc
            raise ValueError("The existing CHPOK ledger failed hash verification.")
        if hasattr(self, "_ledger_disk_digest") or hasattr(self, "blocks"):
            raise PermissionError("Existing ledger missing; recovery required.")
        ts = time.time()
        sig = hmac.new(self._secret.encode(), b"GENESIS", hashlib.sha256).hexdigest()
        h = self._compute_hash(0, ts, "0" * 64, "GENESIS", OWNER_TREASURY_ADDRESS, 1000000.0, 0.0, 0.0, "GENESIS", 0, sig)
        genesis = [ChpokBlock(0, ts, "0" * 64, "GENESIS", OWNER_TREASURY_ADDRESS, 1000000.0, 0.0, 0.0, "GENESIS", 0, sig, h)]
        self._save_chain(genesis)
        return genesis

    def _save_chain(self, blocks: list[ChpokBlock]) -> None:
        if getattr(self, "_ledger_recovery_required", False):
            raise PermissionError("Ledger publication requires restart and reconciliation.")
        if getattr(self, "_startup_selection_required", False):
            self._require_configured_ledger(blocks)
        elif not getattr(self, "_isolated", False):
            from .device_key_store import legacy_startup_blocked
            if legacy_startup_blocked(self.chain_path.parent):
                raise PermissionError("Encrypted startup selected; restart before writing ledger.")
        from . import ledger_disk
        document = json.dumps([asdict(b) for b in blocks], indent=2, allow_nan=False).encode("utf-8")
        expected = getattr(self, "_ledger_disk_digest", None)
        if expected is None and hasattr(self, "blocks"):
            raise PermissionError("Ledger publication requires a loaded disk checkpoint.")
        try:
            self._ledger_disk_digest = ledger_disk.publish(self.chain_path, document, expected)
        except ledger_disk.PublicationUncertain:
            self._ledger_recovery_required = True
            raise
        # The atomic replace already succeeded. Publish the committed list
        # in memory before touching secondary caches, so a later cache error
        # cannot make the caller retry against the pre-commit history.
        if hasattr(self, "blocks"):
            self.blocks = list(blocks)
        try:
            if blocks:
                last_b = blocks[-1]
                self.replay_guard.register_blockhash(getattr(last_b, "block_hash", ""))
                self.fork_consensus.record_vote(int(getattr(last_b, "index", 0)), getattr(last_b, "block_hash", ""))
            self.sync_params_from_chain(blocks)
        except Exception as exc:
            self._ledger_recovery_required = True
            raise RuntimeError("Ledger saved; secondary state update failed. Restart and reconcile before retrying.") from exc

    def verify_chain(self, blocks: list[ChpokBlock] | None = None) -> bool:
        chain = blocks if blocks is not None else self.blocks
        for i, b in enumerate(chain):
            if b.block_hash != self._compute_hash(b.index, b.timestamp, b.prev_hash, b.sender, b.recipient, b.amount_chpok, b.fee_treasury, b.burned_chpok, b.gpu_fingerprint, b.tokens_computed, b.signature):
                return False
            if i > 0 and b.prev_hash != chain[i - 1].block_hash:
                return False
        return True


    def _mempool_path(self) -> Path:
        return self.chain_path.with_name("chpok_mempool.json")

    def enqueue_mempool_tx(self, recipient: str, amount: float) -> dict[str, Any]:
        with self._lock:
            if getattr(self,"_ledger_recovery_required",False):
                raise PermissionError("Ledger requires reconciliation")
            mp=self.get_mempool(strict=True)
            if len(mp)>=200:
                raise PermissionError("Pending transaction capacity reached; reconcile before retrying")
            _recent_bh = self.blocks[-1].block_hash if self.blocks else self.chrono_clock.head_hash
            self.replay_guard.register_blockhash(_recent_bh)
            _tx_nonce = secrets.token_hex(12)
            _ok_replay, _why_replay = self.replay_guard.validate_and_consume(_recent_bh, _tx_nonce)
            if not _ok_replay:
                raise ValueError(_why_replay)
            _chrono_stamp = self.chrono_clock.tick(f"{self.address}:{recipient}:{amount}:{_tx_nonce}")
            tx = {
                "recent_blockhash": _recent_bh,
                "tx_nonce": _tx_nonce,
                "chrono_hash": _chrono_stamp,
                "tx_id": secrets.token_hex(16),
                "sender": self.address,
                "pub_key": self.public_key_hex,
                "recipient": str(recipient).strip(),
                "amount": round(float(amount), 6),
                "timestamp": time.time(),
            }
            payload = f"{tx['tx_id']}:{tx['sender']}:{tx['recipient']}:{tx['amount']}:{tx['timestamp']}"
            tx["signature"] = sign_ed25519_message(self.private_key_hex, payload)
            mp.append(tx)
            from .config import write_json_atomic
            write_json_atomic(self._mempool_path(),mp)
            return tx

    def get_mempool(self, *, strict=False) -> list[dict[str, Any]]:
        from .skill_security import read_bounded_bytes
        from .ledger_disk import _unique, _constant
        mp_file=self._mempool_path()
        try:
            mp_file.lstat()
        except FileNotFoundError:
            return []
        try:
            raw=json.loads(read_bounded_bytes(mp_file,mp_file.parent,limit=2*1024*1024),
                           object_pairs_hook=_unique,parse_constant=_constant)
            if (type(raw) is not list or len(raw)>200 or any(type(row) is not dict for row in raw)
                    or any(type(row.get("tx_id")) is not str or not row["tx_id"] for row in raw)
                    or len({row["tx_id"] for row in raw})!=len(raw)):
                raise ValueError("Invalid pending transaction file")
            return raw
        except (OSError,ValueError,TypeError,RecursionError):
            if strict:
                raise PermissionError("Pending transactions require recovery; original retained") from None
            return []

    def daily_mined_stats(self, addr: str | None = None) -> tuple[int, float]:
        target = addr or self.address
        now = time.time()
        toks_24h = 0
        chpok_24h = 0.0
        for b in reversed(self.blocks):
            if (now - float(b.timestamp)) > 86400.0:
                break
            if b.sender == "COINBASE_POI" and b.recipient == target:
                toks_24h += int(b.tokens_computed)
                chpok_24h += float(b.amount_chpok)
        return toks_24h, round(chpok_24h, 6)

    def compute_longterm_poi_rate(self, gpu_alloc_pct: int | None = None, vram_gb: float | None = None) -> dict[str, Any]:
        """Multi-year sustainable tokenomics: Halving every 2M $CHPOK + GPU allocation % + daily diminishing curve."""
        alloc = int(gpu_alloc_pct) if gpu_alloc_pct is not None else self.get_gpu_allocation_pct()
        alloc = max(10, min(100, alloc))
        if vram_gb is not None:
            eff_vram = float(vram_gb) * (alloc / 100.0)
            if eff_vram < 6.0:
                raise PermissionError(f"Allocated GPU VRAM ({eff_vram:.1f} GB at {alloc}%) is below 6.0 GB Proof-of-Inference minimum.")

        supply_now = self.total_minted_supply()
        # ????????? ?????? 1M ?? ??????? ? ?????????? ?????; ??????? ????? 2,000,000 $CHPOK
        mined_pool = max(0.0, supply_now - 1_000_000.0)
        epoch = min(10, int(mined_pool // 2_000_000.0))
        halving_mult = 0.5 ** epoch

        # ?????? ?????? ?? ??????: 0.04 CHPOK / 1k tok (?????????????, ???? ??????? ?????? reward_per_1k_tokens)
        cfg_base = float(self.params.get("reward_per_1k_tokens", 0.50))
        base_epoch0 = round(cfg_base * 0.08, 6)  # 0.50 * 0.08 = 0.0400 CHPOK / 1k tok

        toks_24h, chpok_24h = self.daily_mined_stats(self.address)
        if toks_24h >= 100_000:
            fatigue_mult = 0.25
        elif toks_24h >= 25_000:
            fatigue_mult = 0.50
        else:
            fatigue_mult = 1.00

        eff_rate = round(base_epoch0 * halving_mult * (alloc / 100.0) * fatigue_mult, 6)
        return {
            "epoch": epoch,
            "halving_mult": halving_mult,
            "base_epoch_rate": round(base_epoch0 * halving_mult, 6),
            "alloc_pct": alloc,
            "fatigue_mult": fatigue_mult,
            "toks_24h": toks_24h,
            "chpok_24h": chpok_24h,
            "effective_rate": eff_rate,
        }

    def check_mining_rate_limit(self, tokens_computed: int) -> None:
        now = time.time()
        recent_tokens = sum(
            b.tokens_computed for b in self.blocks[-150:]
            if b.sender == "COINBASE_POI" and b.recipient == self.address and (now - float(b.timestamp)) < 3600.0
        )
        if recent_tokens + tokens_computed > 60_000:
            raise PermissionError("Hourly Proof-of-Inference cap (60k tokens/hour) reached for long-term pool sustainability.")
        _toks_24h, chpok_24h = self.daily_mined_stats(self.address)
        if chpok_24h >= 8.0:
            raise PermissionError("Daily node reward cap (8.00 $CHPOK / 24h) reached. Pool protected for multi-year emission.")

    def balance(self, addr: str | None = None) -> float:
        target = addr or self.address
        include_treasury = (addr is None and self.is_owner())
        total = 0.0
        for b in self.blocks:
            if b.recipient == target or (include_treasury and b.recipient == OWNER_TREASURY_ADDRESS):
                total += b.amount_chpok
            if b.sender == target or (include_treasury and b.sender == OWNER_TREASURY_ADDRESS):
                total -= (b.amount_chpok + b.fee_treasury + b.burned_chpok)
            if target == OWNER_TREASURY_ADDRESS or include_treasury:
                total += b.fee_treasury
        return round(max(0.0, total), 8)


    def validate_ledger_security(self, chain_blocks: list[ChpokBlock]) -> tuple[bool, str]:
        """Full anti-dupe, anti-replay, hard-cap and historical balance audit."""
        if not chain_blocks or not self.verify_chain(chain_blocks):
            return False, "Broken cryptographic hash link"
        seen_hashes: set[str] = set()
        bound_2fa: dict[str, str] = {}
        binding_versions: dict[str, int] = {}
        seen_sigs: set[str] = set()
        balances: dict[str, float] = {}
        reward_windows: dict[str, _RewardWindow] = {}
        total_minted = 0.0
        now_ts = time.time()
        reward_rate = DEFAULT_NETWORK_PARAMS["reward_per_1k_tokens"]

        for index, b in enumerate(chain_blocks):
            if b.index != index or (b.sender == "GENESIS") != (index == 0):
                return False, f"Invalid block position at #{index}"
            if b.block_hash in seen_hashes or (b.signature and b.signature in seen_sigs):
                return False, f"Replay/Duplicate block detected at #{b.index}"
            seen_hashes.add(b.block_hash)
            if b.signature:
                seen_sigs.add(b.signature)
            timestamp = float(b.timestamp)
            if not math.isfinite(timestamp) or timestamp > now_ts + 90.0:
                return False, f"Future timestamp manipulation at #{b.index}"
            amt = float(b.amount_chpok)
            fee = float(b.fee_treasury)
            burn = float(b.burned_chpok)
            if not all(math.isfinite(value) for value in (amt, fee, burn)):
                return False, f"Non-finite amount at #{b.index}"
            if amt < 0.0 or fee < 0.0 or burn < 0.0:
                return False, f"Negative value exploit at #{b.index}"
            if index == 0 and (
                b.prev_hash != "0" * 64 or b.recipient != OWNER_TREASURY_ADDRESS
                or amt not in (0.0, 1_000_000.0) or fee or burn
            ):
                return False, "Invalid genesis block"
            if b.sender == "COINBASE_POI":
                toks_b = int(getattr(b, "tokens_computed", 0))
                if toks_b <= 0 or toks_b > 60_000:
                    return False, f"Invalid Proof-of-Inference token count ({toks_b}) at #{b.index}"
                fp_str = str(getattr(b, "gpu_fingerprint", "") or "")
                alloc_m = re.search(r"\|ALLOC:(\d{1,3})%", fp_str)
                if not alloc_m:
                    return False, f"Missing GPU allocation proof (|ALLOC:%) at #{b.index}"
                alloc_val = int(alloc_m.group(1))
                if alloc_val < 10 or alloc_val > 100:
                    return False, f"Forged GPU allocation percentage ({alloc_val}%) at #{b.index}"
                mined_before = max(0.0, total_minted - 1_000_000.0)
                ep_b = min(10, int(mined_before // 2_000_000.0))
                cfg_base_b = reward_rate * 0.08
                max_gross_b = (toks_b / 1000.0) * cfg_base_b * (0.5 ** ep_b) * (alloc_val / 100.0)
                if (amt + fee + burn) > max_gross_b + 0.0001:
                    return False, f"COINBASE_POI reward inflation exploit ({amt + fee + burn:.6f} > {max_gross_b:.6f}) at #{b.index}"
                # ????????? ???????? ?????? 8.0 $CHPOK ?? ?????? ?? 24 ?????? ? ????????
                b_ts = float(b.timestamp)
                window=reward_windows.get(b.recipient)
                if window is None:
                    window=reward_windows[b.recipient]=_RewardWindow()
                day_sum=amt+window.previous_sum(b_ts)
                window.append(b_ts,amt)
                if day_sum > 8.0001:
                    return False, f"Daily 8.0 $CHPOK node cap exceeded ({day_sum:.4f}) at #{b.index}"
            raw_sig_main, _, raw_sig_2fa = b.signature.partition("|2FA:") if isinstance(b.signature, str) else ("", "", "")
            if index and not raw_sig_main.startswith(("ed25519:", "owner_ed25519:")):
                return False, f"Missing Ed25519 signature at #{b.index}"
            binding_message = None
            if b.recipient == "CHPOK_2FA_BIND":
                if (not b.sender.startswith("chpok1") or amt or fee or burn
                        or b.tokens_computed != 0 or raw_sig_2fa):
                    return False, f"Invalid authenticator binding fields at #{b.index}"
                try:
                    version, commitment = _parse_2fa_binding_payload(str(b.gpu_fingerprint or ""))
                    binding_message = _2fa_binding_signature_message(
                        b.index, b.prev_hash, b.sender, b.gpu_fingerprint)
                except (TypeError, ValueError):
                    return False, f"Malformed authenticator binding at #{b.index}"
                previous_version = binding_versions.get(b.sender, 0)
                previous_commitment = bound_2fa.get(b.sender)
                if (previous_version == 2 and version != 2
                        or previous_commitment is not None and version == 2
                        and commitment != previous_commitment):
                    return False, f"Authenticator binding downgrade or replacement at #{b.index}"
                bound_2fa[b.sender] = commitment
                binding_versions[b.sender] = version
            elif b.sender in bound_2fa and b.recipient not in ("CHPOK_GLOBAL_CHAT", "CHPOK_2FA_BIND"):
                exp_p2fa = hashlib.sha256(f"{bound_2fa[b.sender]}:{b.prev_hash}:{b.recipient}:{b.amount_chpok}".encode("utf-8")).hexdigest()
                if not raw_sig_2fa or not hmac.compare_digest(raw_sig_2fa, exp_p2fa):
                    return False, f"Consensus 2FA proof missing or forged at #{b.index}"
            if not getattr(self, "_isolated", False):
                if is_simulation_client_block(b):
                    return False, f"Anti-dupe violation: TEST_SIMULATION_CLIENT_ADDRESS is forbidden on live mainnet ledger at #{b.index}"
            if b.recipient == "CHPOK_GOVERNANCE":
                try:
                    reward_rate = self._governance_params(b).get("reward_per_1k_tokens", reward_rate)
                except (ValueError, KeyError, TypeError, AttributeError):
                    return False, f"Invalid CHPOK_GOVERNANCE block at #{b.index}"
            elif raw_sig_main.startswith("owner_ed25519:"):
                parts = raw_sig_main.split(":", 2)
                if len(parts) != 3:
                    return False, f"Malformed Owner Ed25519 signature at #{b.index}"
                _, pubkey, signature = parts
                if b.sender == "COINBASE_POI" and b.recipient == OWNER_TREASURY_ADDRESS:
                    message = f"POI:{b.index}:{b.prev_hash}:{b.recipient}:{amt}:{fee}:{burn}:{int(b.tokens_computed)}"
                elif b.sender in (OWNER_TREASURY_ADDRESS, "OWNER_MINT"):
                    message = f"TX:{b.index}:{b.prev_hash}:{b.sender}:{b.recipient}:{amt}:{fee}:{burn}"
                else:
                    return False, f"Owner signature used for non-owner address at #{b.index}"
                if binding_message is not None:
                    message = binding_message
                if pubkey != OWNER_PUBLIC_KEY_HEX or not verify_governance_command(message, signature):
                    return False, f"Invalid Owner Ed25519 signature at #{b.index}"
            elif raw_sig_main.startswith("ed25519:"):
                _parts = raw_sig_main.split(":", 2)
                if len(_parts) != 3:
                    return False, f"Malformed Ed25519 signature at #{b.index}"
                _, _pub_h, _sig_h = _parts
                if b.sender == "COINBASE_POI":
                    if address_from_pubkey(_pub_h) != b.recipient:
                        return False, f"PoI pubkey/recipient mismatch at #{b.index}"
                    _msg = f"POI:{b.index}:{b.prev_hash}:{b.recipient}:{amt}:{fee}:{burn}:{int(b.tokens_computed)}"
                else:
                    if address_from_pubkey(_pub_h) != b.sender:
                        return False, f"TX pubkey/sender mismatch at #{b.index}"
                    _msg = f"TX:{b.index}:{b.prev_hash}:{b.sender}:{b.recipient}:{amt}:{fee}:{burn}"
                if binding_message is not None:
                    _msg = binding_message
                if not _verify_ledger_signature(_pub_h, _msg, _sig_h):
                    return False, f"Invalid Ed25519 signature at #{b.index}"

            if b.sender in ("GENESIS", "COINBASE_POI", "OWNER_MINT"):
                total_minted = round(total_minted + amt + fee + burn, 6)
                if total_minted > MAX_SUPPLY_CHPOK + 1e-6:
                    return False, f"Hard cap exceeded ({total_minted} > {MAX_SUPPLY_CHPOK})"
                balances[b.recipient] = round(balances.get(b.recipient, 0.0) + amt, 6)
                if fee > 0.0:
                    balances[OWNER_TREASURY_ADDRESS] = round(balances.get(OWNER_TREASURY_ADDRESS, 0.0) + fee, 6)
            elif b.sender.startswith("chpok1"):
                if b.sender == b.recipient:
                    return False, f"Self-transfer exploit blocked at #{b.index}"
                if b.recipient == "CHPOK_GLOBAL_CHAT" and not str(b.gpu_fingerprint or "").startswith("CHAT:"):
                    return False, f"Malformed on-chain chat payload at #{b.index}"
                total_debit = round(amt + fee + burn, 6)
                sender_bal = round(balances.get(b.sender, 0.0), 6)
                if sender_bal + 1e-9 < total_debit:
                    return False, f"Double-spend / insufficient balance for {b.sender} at #{b.index}"
                balances[b.sender] = round(sender_bal - total_debit, 6)
                balances[b.recipient] = round(balances.get(b.recipient, 0.0) + amt, 6)
                if fee > 0.0:
                    balances[OWNER_TREASURY_ADDRESS] = round(balances.get(OWNER_TREASURY_ADDRESS, 0.0) + fee, 6)
            else:
                return False, f"Unknown block sender '{b.sender}' at #{b.index}"
        return True, "OK"

    def accept_external_chain(self, candidate: list[ChpokBlock]) -> bool:
        """Adopt a longer audited history without rolling back known v2 bindings.

        Existing locally observed v2 binding blocks are conservative local
        anchors, not a claim of distributed finality. Validation and adoption
        share the ledger lock so an intervening append cannot lose its anchor.
        """
        with self._lock:
            try:
                if not isinstance(candidate, list) or len(candidate) <= len(self.blocks):
                    return False
                # Snapshot the supplied list; block values are independently
                # reconstructed by the network reader.
                proposed = list(candidate)
                # A longer valid remote chain is not authorization to discard
                # an unaudited local history. Preserve it for explicit migration.
                if getattr(self, "_isolated", False) is not True:
                    # Until independently authenticated fork choice and finality
                    # exist, a longer peer history is not authority to replace
                    # an already observed balance or transaction. Conflicts
                    # require reconciliation; only exact prefix extensions
                    # may be imported through this legacy review route.
                    if proposed[:len(self.blocks)] != self.blocks:
                        return False
                    # Importing a self-signed legacy reward is not authority
                    # for new issuance. Keep exact already observed rewards
                    # valid as history without admitting new or replaced ones.
                    if any(block.sender == "COINBASE_POI" and (
                            index >= len(self.blocks) or block != self.blocks[index])
                            for index, block in enumerate(proposed)):
                        return False
                    local_ok, _ = self.validate_ledger_security(self.blocks)
                    if not local_ok:
                        return False
                ok, _ = self.validate_ledger_security(proposed)
                if not ok:
                    return False
                finalized = self.fork_consensus.finalized_hash
                if finalized and not any(b.block_hash == finalized for b in proposed):
                    return False
                # Retaining the latest v2 binding's exact hash and position
                # retains the preceding history through its hash links.
                # Check every anchor as well, rather than trusting an index.
                for index, block in enumerate(self.blocks):
                    if (block.recipient == "CHPOK_2FA_BIND"
                            and str(block.gpu_fingerprint or "").startswith("2FA_COMMIT_V2:")):
                        if proposed[index] != block:
                            return False
            except (TypeError, ValueError, OverflowError, AttributeError, IndexError):
                return False
            self._save_chain(proposed)
            self.blocks = proposed
            return True

    def accept_external_block(self, blk_dict: dict[str, Any]) -> bool:
        with self._lock:
            try:
                blk = ChpokBlock(**blk_dict)
                if any(b == blk for b in self.blocks):
                    return True
                if (getattr(self, "_isolated", False) is not True
                        and blk.sender == "COINBASE_POI"):
                    return False
                cand = self.blocks + [blk]
                ok_sec, _ = self.validate_ledger_security(cand)
            except (TypeError, ValueError, OverflowError, AttributeError, IndexError):
                return False
            if not ok_sec:
                return False
            self._save_chain(cand)
            self.blocks = cand
            return True

    def total_supply(self) -> float:
        minted = sum(b.amount_chpok + b.fee_treasury for b in self.blocks if b.sender in ("GENESIS", "COINBASE_POI", "OWNER_MINT"))
        burned = sum(b.burned_chpok for b in self.blocks)
        return round(max(0.0, minted - burned), 6)



    def total_minted_supply(self) -> float:
        return round(sum(float(b.amount_chpok) + float(b.fee_treasury) + float(b.burned_chpok) for b in self.blocks if b.sender in ("GENESIS", "COINBASE_POI", "OWNER_MINT")), 6)

    def effective_reward_rate(self) -> float:
        base_rate = float(self.params.get("reward_per_1k_tokens", 0.5))
        minted = max(0.0, self.total_minted_supply() - 1_000_000.0)
        halvings = int(minted // HALVING_INTERVAL_CHPOK)
        return round(base_rate / (2 ** min(halvings, 20)), 8)

    def mint_inference_block(self, gpu_fingerprint: str, tokens_computed: int) -> ChpokBlock:
        # Local issuance gate only: historical ledger validation and the wire
        # consensus rules are unchanged. No live issuance until audited PoQ.
        if getattr(self, "_isolated", False) is not True:
            raise PermissionError("Legacy inference minting requires an isolated fixture ledger")
        self.check_mining_rate_limit(int(tokens_computed))
        _tok_meta = self.compute_longterm_poi_rate()
        rate = float(_tok_meta["effective_rate"])
        alloc_tag = f"|ALLOC:{_tok_meta['alloc_pct']}%|EP:{_tok_meta['epoch']}"
        if alloc_tag not in str(gpu_fingerprint):
            gpu_fingerprint = f"{gpu_fingerprint}{alloc_tag}"
        gross = round((int(tokens_computed) / 1000.0) * rate, 6)
        current_supply = self.total_minted_supply()
        remaining = round(max(0.0, MAX_SUPPLY_CHPOK - current_supply), 6)
        if remaining <= 0.0 or gross <= 0.0:
            raise PermissionError(f"Hard cap reached: {MAX_SUPPLY_CHPOK} $CHPOK maximum supply.")
        if gross > remaining:
            gross = remaining
        params = self.params
        burn = round(gross * (float(params["burn_pct"]) / 100.0), 6)
        fee = round(gross * (float(params["treasury_fee_pct"]) / 100.0), 6)
        net = round(max(0.0, gross - burn - fee), 6)
        with self._lock:
            prev = self.blocks[-1]
            idx = prev.index + 1
            ts = time.time()
            _poi_msg = f"POI:{idx}:{prev.block_hash}:{self.address}:{net}:{fee}:{burn}:{int(tokens_computed)}"
            if self.address == OWNER_TREASURY_ADDRESS and self.owner_key_path.is_file():
                sig = self._sign_owner_block(_poi_msg)
            else:
                if address_from_pubkey(getattr(self, "public_key_hex", "")) != self.address:
                    raise PermissionError("The wallet address does not match its Ed25519 key.")
                _poi_ed = sign_ed25519_message(self.private_key_hex, _poi_msg)
                sig = f"ed25519:{self.public_key_hex}:{_poi_ed}"
            bh = self._compute_hash(idx, ts, prev.block_hash, "COINBASE_POI", self.address, net, fee, burn, gpu_fingerprint, int(tokens_computed), sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, "COINBASE_POI", self.address, net, fee, burn, gpu_fingerprint, int(tokens_computed), sig, bh)
            candidate = self.blocks + [blk]
            ok, reason = self.validate_ledger_security(candidate)
            if not ok:
                raise PermissionError("PoI ledger security audit failed: " + reason)
            self._save_chain(candidate)
            self.blocks = candidate
            return blk

    def _member_signing_address(self) -> str:
        """Never implicitly spend the treasury from a member route."""
        address = address_from_pubkey(getattr(self, "public_key_hex", ""))
        if not address or address == OWNER_TREASURY_ADDRESS or self.address != address:
            raise PermissionError("Independent member wallet required; treasury access is explicit.")
        return address

    def _transfer_cost(self, amt):
        fee = round(amt * (float(self.params.get("treasury_fee_pct", 7.0)) / 100.0), 6)
        burn = round(amt * (float(self.params.get("burn_pct", 3.0)) / 100.0), 6)
        if not all(math.isfinite(v) and v >= 0 for v in (fee, burn)):
            raise ValueError("Invalid transfer fees.")
        return fee, burn, round(amt + fee + burn, 6)

    def member_transfer_quote(self, request):
        """Read-only estimate for the exact member and audited local tip."""
        from .chain_control import validate_transfer_request, validate_transfer_quote
        from decimal import Decimal
        request=validate_transfer_request(request)
        with self._lock:
            if (getattr(self,"_ledger_recovery_required",False) or not self.blocks
                    or request["wallet"]!=self._member_signing_address()
                    or request["tip"]!=self.blocks[-1].block_hash):
                raise PermissionError("Member wallet or local ledger tip changed.")
            from . import ledger_audit
            valid,_reason=self.validate_ledger_security(self.blocks)
            if not valid or ledger_audit.audit_blocks(self.blocks)["status"]!="PASS":
                raise PermissionError("Local ledger audit failed.")
            fee,burn,total=self._transfer_cost(request["amount_micro"]/1_000_000)
            def exact(value,scale):
                number=Decimal(str(value))*scale
                if not number.is_finite() or number!=number.to_integral_value():
                    raise ValueError("Invalid local ledger amount.")
                return int(number)
            balance=exact(self.balance(request["wallet"]),100_000_000)
            total_micro=exact(total,1_000_000)
            quote=dict(request,fee_micro=exact(fee,1_000_000),
                       burn_micro=exact(burn,1_000_000),total_micro=total_micro,
                       local_balance_atomic=balance,sufficient_local_balance=balance>=100*total_micro,
                       finality_verified=False,spend_authorized=False)
            return validate_transfer_quote(quote,request)

    def transfer(self, *, recipient: str, amount: float, totp_code: str = "",
                 encrypted_owner: tuple[str, str, str] | None = None,
                 owner_treasury: bool = False, expected_quote: dict | None = None) -> ChpokBlock:
        if expected_quote is not None:
            from .chain_control import validate_transfer_quote, validate_transfer_request
            if type(expected_quote) is not dict:
                raise ValueError("Expected frozen member transfer quote.")
            request=validate_transfer_request({k:expected_quote.get(k) for k in
                ("wallet","recipient","amount_micro","tip")})
            expected_quote=validate_transfer_quote(expected_quote,request)
            if owner_treasury or encrypted_owner is not None:
                raise PermissionError("Member quote cannot authorize treasury spending.")
        if type(owner_treasury) is not bool:
            raise ValueError("Explicit treasury selection must be boolean.")
        # An existing explicit encrypted-owner credential is itself a treasury
        # selection. No ordinary caller is promoted based on file presence.
        treasury = owner_treasury or encrypted_owner is not None
        if treasury and encrypted_owner is None:
            self._require_owner_key()
        elif not treasury:
            self._member_signing_address()
        rcp = str(recipient or "").strip()
        if rcp != OWNER_TREASURY_ADDRESS and not re.fullmatch(r"chpok1[0-9a-f]{38}", rcp):
            raise ValueError("Canonical CHPOK recipient address required.")
        amt = round(float(amount), 6)
        if not math.isfinite(amt) or amt <= 0:
            raise ValueError("Amount must be finite and positive.")
        with self._lock:
            # Cabinet access preferences never authorize spending. Require an
            # enrolled authenticator and verify a code at the signing boundary.
            # This is local signer enforcement, not distributed proof of TOTP.
            snd_addr = OWNER_TREASURY_ADDRESS if treasury else self._member_signing_address()
            if expected_quote is not None:
                # Tip comparison and amount/fee checks share the commit lock.
                # Never refresh a stale quote into a new debit automatically.
                from decimal import Decimal
                from . import ledger_audit,ledger_disk
                if (getattr(self,"_ledger_recovery_required",False) or not self.blocks
                        or snd_addr!=expected_quote["wallet"] or rcp!=expected_quote["recipient"]
                        or self.blocks[-1].block_hash!=expected_quote["tip"]
                        or Decimal(str(amt))*1_000_000!=expected_quote["amount_micro"]
                        or expected_quote["sufficient_local_balance"] is not True
                        or ledger_audit.audit_blocks(self.blocks)["status"]!="PASS"):
                    raise PermissionError("Member quote stale, invalid or insufficient.")
                ledger_disk.require_current(self.chain_path,self._ledger_disk_digest)
                costs=self._transfer_cost(amt)
                if any(Decimal(str(v))*1_000_000!=expected_quote[k] for v,k in
                        zip(costs,("fee_micro","burn_micro","total_micro"))):
                    raise PermissionError("Member quote fees changed.")
                if Decimal(str(self.balance(snd_addr)))*100_000_000!=expected_quote["local_balance_atomic"]:
                    raise PermissionError("Member quote balance changed.")
            active_binding = self.get_onchain_2fa_commitment(self.address)
            sender_binding = self.get_onchain_2fa_commitment(snd_addr)
            if not (self.is_2fa_confirmed() or active_binding or sender_binding):
                raise PermissionError("Bind Google Authenticator before transferring CHPOK.")
            if not isinstance(totp_code, str) or not re.fullmatch(r"[0-9]{6}", totp_code):
                raise PermissionError("A fresh six-digit Google Authenticator code is required.")
            if self.verify_authenticator_login(totp_code) is not True:
                raise PermissionError("Wallet authenticator verification failed.")
            if sender_binding:
                actual = hashlib.sha256(f"CHPOK_2FA_COMMIT:{self.totp_secret}".encode()).hexdigest()
                if not hmac.compare_digest(sender_binding, actual):
                    raise PermissionError("Sender authenticator commitment mismatch.")
            fee, burn, total_need = self._transfer_cost(amt)
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            if rcp == snd_addr:
                raise ValueError("Cannot transfer $CHPOK to your own active address.")
            if self.balance(snd_addr) + 1e-9 < total_need:
                raise ValueError(f"Insufficient balance on {snd_addr} (need {total_need} $CHPOK).")
            _tx_msg = f"TX:{idx}:{prev.block_hash}:{snd_addr}:{rcp}:{amt}:{fee}:{burn}"
            if encrypted_owner is not None:
                sig = self._sign_authorized_owner_operation(_tx_msg, totp_code, encrypted_owner)
            elif treasury:
                sig = self._sign_owner_block(_tx_msg)
            else:
                _tx_ed = sign_ed25519_message(self.private_key_hex, _tx_msg)
                sig = f"ed25519:{self.public_key_hex}:{_tx_ed}"
            _c2_commit = self.get_onchain_2fa_commitment(snd_addr)
            if _c2_commit and totp_code and verify_totp_code(self.totp_secret, totp_code):
                _p2fa = hashlib.sha256(f"{_c2_commit}:{prev.block_hash}:{rcp}:{amt}".encode("utf-8")).hexdigest()
                sig = f"{sig}|2FA:{_p2fa}"
            bh = self._compute_hash(idx, ts, prev.block_hash, snd_addr, rcp, amt, fee, burn, "TX", 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, snd_addr, rcp, amt, fee, burn, "TX", 0, sig, bh)
            candidate = self.blocks + [blk]
            ok, reason = self.validate_ledger_security(candidate)
            if not ok:
                raise ValueError(reason)
            self._save_chain(candidate)
            self.blocks = candidate
            return blk


    def execute_member_transfer_review(self, quote, *, totp_code, consent=False):
        """Exercise the real signing boundary only on isolated fixture ledgers.

        No live RPC or automatic retries. A real deployment requires
        protected user authorization, durable operation identity and finality.
        """
        from .chain_control import validate_transfer_quote,validate_transfer_request
        if consent is not True or getattr(self,"_isolated",False) is not True:
            raise PermissionError("Explicit isolated member transfer review required.")
        if type(quote) is not dict:
            raise ValueError("Expected frozen member transfer quote.")
        request=validate_transfer_request({k:quote.get(k) for k in
            ("wallet","recipient","amount_micro","tip")})
        quote=validate_transfer_quote(quote,request)
        return self.transfer(recipient=request["recipient"],amount=request["amount_micro"]/1_000_000,
                             totp_code=totp_code,expected_quote=quote)

    def member_transfer_receipt(self, quote):
        """Recover a matching local ledger append; never create a transaction.

        The immutable predecessor is a conservative one-shot fence. An exact
        matching transfer may have been created independently; this is not a
        proof that a particular RPC request or user consent caused the append.
        """
        from .chain_control import validate_transfer_quote,validate_transfer_request
        from . import ledger_audit,ledger_disk
        from decimal import Decimal
        if type(quote) is not dict:
            raise ValueError("Expected frozen member transfer quote.")
        request=validate_transfer_request({k:quote.get(k) for k in
            ("wallet","recipient","amount_micro","tip")})
        quote=validate_transfer_quote(quote,request)
        with self._lock:
            if (getattr(self,"_ledger_recovery_required",False)
                    or request["wallet"]!=self._member_signing_address()):
                raise PermissionError("Restart and reconcile the member ledger.")
            ledger_disk.require_current(self.chain_path,self._ledger_disk_digest)
            if ledger_audit.audit_blocks(self.blocks)["status"]!="PASS":
                raise PermissionError("Local ledger audit failed.")
            state="PREDECESSOR_UNKNOWN"
            match=None
            for i,block in enumerate(self.blocks):
                if block.block_hash!=request["tip"]:
                    continue
                state="NOT_RECORDED_AT_TIP"
                if i+1<len(self.blocks):
                    next_block=self.blocks[i+1]
                    state="TIP_CONSUMED_BY_OTHER_APPEND"
                    if (next_block.prev_hash==request["tip"] and next_block.sender==request["wallet"]
                            and next_block.recipient==request["recipient"]
                            and next_block.gpu_fingerprint=="TX"
                            and all(Decimal(str(v))*1_000_000==quote[k] for v,k in
                                    ((next_block.amount_chpok,"amount_micro"),
                                     (next_block.fee_treasury,"fee_micro"),
                                     (next_block.burned_chpok,"burn_micro")))):
                        state="MATCHING_LOCAL_TRANSFER"
                        match=next_block.block_hash
                break
            return dict(status=state,transaction_hash=match,tip=request["tip"],
                        finality_verified=False,spend_authorized=False)

    def get_chat_fee_quote(self, sender_addr: str | None = None) -> tuple[float, int, int]:
        """Returns (effective_fee_chpok, multiplier, burst_count_last_60s) with x2/x4/x8 anti-spam escalation."""
        base = max(0.0000001, float(self.params.get("chat_base_fee_chpok", 0.0000034)))
        addr = sender_addr or self.address
        now = time.time()
        recent = [
            b for b in self.blocks[-64:]
            if b.sender == addr and b.recipient == "CHPOK_GLOBAL_CHAT" and (now - float(b.timestamp)) <= 60.0
        ]
        burst = len(recent)
        mult = 1 if burst < 3 else (2 ** min(burst - 2, 10))
        return round(base * mult, 8), mult, burst

    def post_chat_message(self, text: str, *, totp_code: str = "") -> ChpokBlock:
        # Ordinary global chat is a member operation, never a treasury debit.
        self._member_signing_address()
        clean = " ".join(str(text or "").strip().split())
        if not clean:
            raise ValueError("Повідомлення не може бути порожнім.")
        if len(clean) > 280:
            raise ValueError("Максимальна довжина повідомлення — 280 символів.")
        with self._lock:
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            snd_addr = self._member_signing_address()
            if (self.is_2fa_confirmed() or self.get_onchain_2fa_commitment(snd_addr)) and self.get_2fa_settings().get("chat_require_2fa", False):
                if self.verify_authenticator_login(totp_code) is not True:
                    raise PermissionError("Chat authenticator verification failed.")
            fee_total, _mult, _burst = self.get_chat_fee_quote(snd_addr)
            if self.balance(snd_addr) + 1e-10 < fee_total:
                raise ValueError(f"Недостатньо $CHPOK (потрібно {fee_total:.8f} $CHPOK — заробіть на GPU або поповніть гаманець).")
            burn = 0.0
            treasury_cut = round(fee_total, 8)
            fp = f"CHAT:{clean}"
            tx_msg = f"TX:{idx}:{prev.block_hash}:{snd_addr}:CHPOK_GLOBAL_CHAT:0.0:{treasury_cut}:{burn}"
            _tx_ed = sign_ed25519_message(self.private_key_hex, tx_msg)
            sig = f"ed25519:{self.public_key_hex}:{_tx_ed}"
            bh = self._compute_hash(idx, ts, prev.block_hash, snd_addr, "CHPOK_GLOBAL_CHAT", 0.0, treasury_cut, burn, fp, 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, snd_addr, "CHPOK_GLOBAL_CHAT", 0.0, treasury_cut, burn, fp, 0, sig, bh)
            candidate = self.blocks + [blk]
            ok, reason = self.validate_ledger_security(candidate)
            if not ok:
                raise PermissionError("On-chain chat ledger audit failed: " + reason)
            self._save_chain(candidate)
            self.blocks = candidate
            return blk


class GlobalNeuroMeshNode:
    def __init__(self, *, max_gpu_share_pct: int = 30,
                 chain: BlackChpokChain | None = None) -> None:
        self.verification = verify_swarm_eligibility()
        self.chain = chain if chain is not None else BlackChpokChain()
        self.max_gpu_share_pct = max(10, min(70, int(max_gpu_share_pct)))
        self._running = False
        self._paused_for_user = False
        self._bg_sync_lock = threading.Lock()
        self._bg_sync_stop = None
        self._bg_sync_thread = None

    def status_dict(self) -> dict[str, Any]:
        v = self.verification
        return {
            "eligible": v.eligible, "running": self._running and v.eligible and not self._paused_for_user,
            "paused_for_user": self._paused_for_user, "vendor": v.vendor, "gpu": v.gpu_name,
            "vram_gb": v.vram_gb, "backend": v.backend, "share_pct": self.max_gpu_share_pct,
            "wallet": self.chain.address, "treasury_address": OWNER_TREASURY_ADDRESS,
            "is_owner": self.chain.is_owner(), "balance_chpok": self.chain.balance(),
            "treasury_balance": self.chain.balance(OWNER_TREASURY_ADDRESS),
            "total_supply": self.chain.total_supply(), "params": dict(self.chain.params),
            "chain_height": len(self.chain.blocks), "chain_valid": self.chain.verify_chain(),
            "totp_secret": self.chain.totp_secret,
            "totp_uri": self.chain.totp_uri(),
            "totp_confirmed": self.chain.is_2fa_confirmed(), "passkey_enabled": self.chain.passkey_enabled,
            "google_email": self.chain.google_email, "reason": v.reason,
        }


    def start_background_sync(self, interval_sec: float = 10.0) -> None:
        """One cancellable sync worker, independent of inference eligibility."""
        if not math.isfinite(interval_sec) or interval_sec <= 0:
            raise ValueError("Invalid background sync interval.")
        with self._bg_sync_lock:
            if self._bg_sync_thread is not None and self._bg_sync_thread.is_alive():
                # A stopping worker may still be in provider I/O. Do not
                # revive it or create another concurrent reconciler.
                return
            stop = threading.Event()

            def _loop() -> None:
                while not stop.is_set():
                    try:
                        if getattr(self.chain, "_encrypted_wallet_mode", False):
                            self.chain.sync_wallet_storage()
                        elif getattr(self.chain, "_uses_desktop_vault", False):
                            smart_sync_existing_gdrive_keys(
                                self.chain.wallet_path.parent, allow_wallet_pull=False)
                    except Exception:
                        # A poll is not cabinet authorization. Existing
                        # storage and cabinet checks remain authoritative.
                        pass
                    if stop.wait(interval_sec):
                        break

            worker = threading.Thread(target=_loop, daemon=True, name="BlackChpokKeyCloudSync")
            self._bg_sync_stop = stop
            self._bg_sync_thread = worker
            worker.start()

    def stop_background_sync(self) -> None:
        with self._bg_sync_lock:
            stop, worker = self._bg_sync_stop, self._bg_sync_thread
            if stop is not None:
                stop.set()
        if worker is not None and worker is not threading.current_thread():
            # Do not hang shutdown on a disconnected provider. The same
            # worker remains registered until it actually exits.
            worker.join(timeout=1.0)


    def reward_local_gpu_work(self, tokens_computed: int, elapsed_sec: float = 0.0, model_name: str = "") -> ChpokBlock | None:
        """Legacy inference reward, restricted to isolated fixture ledgers."""
        if getattr(self.chain, "_isolated", False) is not True:
            return None
        if not self.verification.eligible or tokens_computed <= 0:
            return None
        if float(elapsed_sec or 0.0) > 0.05:
            real_tps = float(tokens_computed) / float(elapsed_sec)
            GLOBAL_TPS_TELEMETRY.record_gpu_model_sample(str(getattr(self.verification, "gpu_name", None) or getattr(self.verification, "gpu", None) or getattr(self.verification, "device_name", None) or "Discrete GPU"), float(self.verification.vram_gb), model_name or "local", real_tps)
        return self.chain.mint_inference_block(
            gpu_fingerprint=self.verification.hw_fingerprint,
            tokens_computed=int(tokens_computed),
        )

    def start(self) -> bool:
        if not self.verification.eligible:
            self._running = False
            return False
        self._running = True
        self.start_background_sync(10.0)
        return True

    def stop(self) -> None:
        self._running = False
        self.stop_background_sync()

    def set_user_busy(self, busy: bool) -> None:
        self._paused_for_user = bool(busy)

def _detect_google_drive_roots() -> list[Path]:
    """Cross-platform, language-agnostic Google Drive root detector (Windows DriveFS/volumes, macOS CloudStorage, Linux)."""
    import ctypes
    import os
    import string
    import sys

    roots: list[Path] = []
    seen: set[str] = set()

    def _add(p: Path) -> None:
        try:
            key = str(p).rstrip("/\\").lower()
            if key and key not in seen and p.is_dir():
                seen.add(key)
                roots.append(p)
        except Exception:
            pass

    if sys.platform.startswith("win"):
        # 1. ??????????? ????? D..Z ????? Windows API ????? ???? (Google Drive) ?? ????? ???????? (My Drive / ??? ???? / Meine Ablage ????)
        for letter in string.ascii_uppercase[3:]:
            drv = Path(f"{letter}:/")
            if not drv.exists():
                continue
            vol_buf = ctypes.create_unicode_buffer(261)
            is_gd_vol = False
            try:
                if ctypes.windll.kernel32.GetVolumeInformationW(
                    f"{letter}:\\", vol_buf, 260, None, None, None, None, 0
                ):
                    if "google" in vol_buf.value.lower():
                        is_gd_vol = True
            except Exception:
                pass

            # ??????????? ?????????? ????? ?? ????-??? ????? ??????? ?????, ?? ? BlackChpokIDE_Vault ??? .shortcut-targets-by-id
            if is_gd_vol:
                try:
                    for child in drv.iterdir():
                        if child.is_dir() and not child.name.startswith("."):
                            _add(child)
                except Exception:
                    pass
                _add(drv)
            else:
                for sub in ("My Drive", "\u041c\u0456\u0439 \u0434\u0438\u0441\u043a", "\u041c\u043e\u0439 \u0434\u0438\u0441\u043a"):
                    _add(drv / sub)

        # 2. ????????? ????? ? ??????? ??????????? Windows (???? Google Drive ?????? ? ?????? ????????????? ?????)
        home = Path.home()
        try:
            for child in home.iterdir():
                if child.is_dir() and ("google" in child.name.lower() or child.name in ("My Drive", "\u041c\u0456\u0439 \u0434\u0438\u0441\u043a")):
                    _add(child)
                    for sub_child in child.iterdir():
                        if sub_child.is_dir() and not sub_child.name.startswith("."):
                            _add(sub_child)
        except Exception:
            pass

    elif sys.platform == "darwin":
        # macOS Google Drive for Desktop (~/Library/CloudStorage/GoogleDrive-user@://gmail.com Drive)
        cs = Path.home() / "Library" / "CloudStorage"
        if cs.is_dir():
            for gd_acc in cs.glob("GoogleDrive-*"):
                for child in gd_acc.iterdir():
                    if child.is_dir() and not child.name.startswith("."):
                        _add(child)
                _add(gd_acc)
        _add(Path.home() / "Google Drive")

    else:
        # Linux (GNOME Online Accounts / rclone / insync / Google Drive)
        for cand in (Path.home() / "Google Drive", Path.home() / "google-drive", Path.home() / "GoogleDrive"):
            _add(cand)

    return roots


def _validate_key_bytes(raw: bytes, owner: bool) -> dict[str, Any]:
    """Validate canonical key contents independently of the storage backend."""
    data = json.loads(raw.decode("utf-8-sig"))
    if not isinstance(data, dict):
        raise ValueError("KEY_FORMAT_INVALID")
    if owner:
        _verified_owner_private_key(data)
    else:
        secret = str(data.get("secret") or "")
        address = str(data.get("address") or "")
        if len(secret) < 32:
            raise ValueError("WALLET_INVALID")
        legacy = "chpok1" + hashlib.sha256(secret.encode("utf-8")).hexdigest()[:38]
        _, public = generate_ed25519_keypair(secret)
        if address not in (legacy, address_from_pubkey(public)):
            raise ValueError("WALLET_IDENTITY_INVALID")
    return data


def _validated_sync_data(path: Path, owner: bool) -> tuple[bytes, dict[str, Any]]:
    """Validate exactly the bytes to be copied; never report secret values."""
    if path.is_symlink() or not path.is_file():
        raise ValueError("KEY_PATH_INVALID")
    raw = path.read_bytes()
    return raw, _validate_key_bytes(raw, owner)


def _write_missing_key(path: Path, raw: bytes) -> None:
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL |
                 getattr(os, "O_BINARY", 0), 0o600)
    try:
        with os.fdopen(fd, "wb") as out:
            out.write(raw)
            out.flush()
            os.fsync(out.fileno())
    except OSError:
        # Keep any partial file for explicit recovery rather than deleting
        # an unexpected replacement created by another process.
        raise


def _wallet_protection_preserved(source: dict, target: dict) -> bool:
    if any(source.get(k) != target.get(k) for k in ("address", "secret")):
        return False
    for k in ("totp_confirmed", "totp_secret_enc", "onchain_2fa_commitment",
              "auth_verifier", "auth_salt", "secret_hex", "key_id", "passkey_enabled"):
        if target.get(k) and source.get(k) != target.get(k):
            return False
    if target.get("totp_secret") and source.get("totp_secret") != target.get("totp_secret"):
        if not (source.get("totp_secret_enc") and source.get("totp_confirmed")
                and not target.get("totp_secret_enc")):
            return False
    return True


def _reconcile_key_pair(local: Path, cloud: Path, *, owner: bool,
                        allow_wallet_pull: bool = True) -> tuple[str, bool, bool]:
    try:
        has_local, has_cloud = local.exists(), cloud.exists()
        if not has_local and not has_cloud:
            return ("ABSENT", False, False)
        if not has_local:
            if not owner and not allow_wallet_pull:
                return ("REOPEN_REQUIRED", False, False)
            raw, _ = _validated_sync_data(cloud, owner)
            _write_missing_key(local, raw)
            return ("SYNCED", True, True)
        if not has_cloud:
            raw, _ = _validated_sync_data(local, owner)
            _write_missing_key(cloud, raw)
            return ("SYNCED", True, False)
        local_raw, local_data = _validated_sync_data(local, owner)
        cloud_raw, cloud_data = _validated_sync_data(cloud, owner)
        if hmac.compare_digest(hashlib.sha256(local_raw).digest(),
                               hashlib.sha256(cloud_raw).digest()):
            return ("SYNCED", False, False)
        if owner:
            return ("CONFLICT", False, False)
        local_safe = _wallet_protection_preserved(local_data, cloud_data)
        cloud_safe = _wallet_protection_preserved(cloud_data, local_data)
        if local_safe and (not cloud_safe or local.stat().st_mtime_ns > cloud.stat().st_mtime_ns):
            raw, target, expected = local_raw, cloud, cloud_raw
        elif cloud_safe and (not local_safe or cloud.stat().st_mtime_ns > local.stat().st_mtime_ns):
            if not allow_wallet_pull:
                return ("REOPEN_REQUIRED", False, False)
            raw, target, expected = cloud_raw, local, local_raw
        else:
            return ("CONFLICT", False, False)
        tmp = target.with_name("." + target.name + "." + secrets.token_hex(8) + ".tmp")
        try:
            _write_missing_key(tmp, raw)
            if target.read_bytes() != expected:
                return ("CONFLICT", False, False)
            os.replace(tmp, target)
        finally:
            tmp.unlink(missing_ok=True)
        return ("SYNCED", True, target == local)
    except Exception:
        return ("INVALID_OR_UNREADABLE", False, False)


def smart_sync_existing_gdrive_keys(local_dir: Path, *, allow_wallet_pull: bool = True) -> dict[str, Any]:
    """Reconcile canonical local and mounted Drive files in either direction."""
    result = {"connected": False, "checked": 0, "updated": 0, "dir": "",
              "wallet": "DRIVE_OFFLINE", "owner": "DRIVE_OFFLINE",
              "wallet_local_changed": False}
    with _KEY_SYNC_LOCK:
        from .device_key_store import legacy_startup_blocked
        if legacy_startup_blocked(local_dir):
            result.update(wallet="ENCRYPTED_MODE_REQUIRED", owner="ENCRYPTED_MODE_REQUIRED")
            return result
        vault = find_desktop_gdrive_vault()
        if vault is None:
            return result
        local_dir = Path(local_dir)
        local_dir.mkdir(parents=True, exist_ok=True)
        result.update(connected=True, dir=str(vault))
        for field, name in (("wallet", "chpok_wallet.key"), ("owner", "owner_master.key")):
            status, updated, changed = _reconcile_key_pair(
                local_dir / name, vault / name, owner=(field == "owner"),
                allow_wallet_pull=allow_wallet_pull)
            result[field] = status
            result["checked"] += int(status != "ABSENT")
            result["updated"] += int(updated)
            if field == "wallet":
                result["wallet_local_changed"] = changed
        return result


def atomic_safe_write_wallet_json(target_path: Path, new_data: dict[str, Any]) -> None:
    """Atomic, anti-wipe writer with rolling backups (.bak1..3) and Google Drive vault backup. Never overwrites non-empty secrets with empty values."""
    import os
    import shutil

    target_path = Path(target_path)
    from .device_key_store import legacy_startup_blocked
    if legacy_startup_blocked(target_path.parent):
        raise PermissionError("Legacy key writer disabled after encrypted startup selection.")
    target_path.parent.mkdir(parents=True, exist_ok=True)
    merged = dict(new_data)

    # 1. ?????? ??? ??????????? ????????? ?????? ?? 2FA-???????? ????????? ??????????
    protected_fields = ("secret_hex", "private_key", "totp_secret", "totp_secret_enc", "totp_confirmed", "wallet")
    if target_path.is_file():
        try:
            old_data = json.loads(target_path.read_text(encoding="utf-8"))
            if isinstance(old_data, dict):
                for pf in protected_fields:
                    old_val = old_data.get(pf)
                    new_val = merged.get(pf)
                    if old_val and not new_val:
                        merged[pf] = old_val
                # ???? ??? ? ???????????? ?????? totp_secret_enc, ?? ?????????? ?????????? ????????? totp_secret
                if merged.get("totp_secret_enc"):
                    merged.pop("totp_secret", None)
        except Exception:
            pass

    # 2. ???????????? ?? ????????? ?????????? JSON ????? ???????
    serialized = json.dumps(merged, indent=2, ensure_ascii=False)
    json.loads(serialized)

    # 3. ????????? ?????????? ????? (.bak1 -> .bak2 -> .bak3) ????? ???????????
    if target_path.is_file() and target_path.stat().st_size > 10:
        try:
            b3 = target_path.with_name(target_path.name + ".bak3")
            b2 = target_path.with_name(target_path.name + ".bak2")
            b1 = target_path.with_name(target_path.name + ".bak1")
            if b2.is_file():
                shutil.copy2(b2, b3)
            if b1.is_file():
                shutil.copy2(b1, b2)
            shutil.copy2(target_path, b1)
        except Exception:
            pass

    # 4. ????????? ????? ????? .tmp + os.replace (?????? ??? ?????? ???????? ??? ???? ??????)
    tmp_path = target_path.with_name(f".{target_path.name}.tmp")
    tmp_path.write_text(serialized, encoding="utf-8")
    os.replace(str(tmp_path), str(target_path))

    # 5. ????????????? ??????? ????? ? Google Drive (?? ????????? ????? ??????????)
    try:
        if (target_path.name == "chpok_wallet.key"
                and target_path.parent == default_chain_dir()
                and "smart_sync_existing_gdrive_keys" in globals()):
            smart_sync_existing_gdrive_keys(target_path.parent, allow_wallet_pull=False)
    except Exception:
        pass

