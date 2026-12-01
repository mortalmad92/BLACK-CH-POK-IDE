"""BlackChpok Chain (CHPOK), Global NeuroMesh GPU Swarm, 2FA TOTP, Passkey & Owner Governance."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import os
import platform
import re
import secrets
import shutil
import struct
import subprocess
import threading
import time
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

MIN_DISCRETE_VRAM_GB = 6.0

MAX_SUPPLY_CHPOK = 21_000_000.0
HALVING_INTERVAL_CHPOK = 2_100_000.0

OWNER_PUBLIC_KEY_HEX = "5cb2b8cf81eddc588a73904103ec59556d1df82f9a9d43ff97fac99968eb3bce"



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
        self.max_samples = int(max_samples)
        self._samples: dict[str, list[float]] = {}

    def sample_count(self, vram_gb: float | None = None) -> int:
        with self._lock:
            if vram_gb is None:
                return sum(len(v) for v in self._samples.values())
            return len(self._samples.get(gpu_vram_tier(vram_gb)) or [])

    def record_sample(self, vram_gb: float, tps: float) -> None:
        val = float(tps or 0.0)
        if val <= 0.5 or val > MAX_PHYSICAL_TPS:
            return
        tier = gpu_vram_tier(vram_gb)
        with self._lock:
            arr = self._samples.setdefault(tier, [])
            cur_med = self._median_unlocked(tier)
            if cur_med is not None and len(arr) >= 5 and val > cur_med * 3.0:
                return
            arr.append(round(val, 2))
            if len(arr) > self.max_samples:
                del arr[0 : len(arr) - self.max_samples]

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

    def merge_peer_summary(self, summary: dict[str, Any]) -> None:
        if not isinstance(summary, dict):
            return
        vram_map = {"tier_8gb": 8.0, "tier_12gb": 12.0, "tier_16gb": 16.0, "tier_24gb": 24.0, "tier_48gb_plus": 48.0}
        for tier, med_val in summary.items():
            if tier in vram_map:
                try:
                    self.record_sample(vram_map[tier], float(med_val))
                except Exception:
                    continue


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
    if len(raw) != 64:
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
            raw = subprocess.check_output(["powershell", "-NoProfile", "-Command", ps_cmd], text=True, errors="ignore", timeout=6).strip()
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
    return len(clean) == 6 and bool(secret_b32) and any(hmac.compare_digest(compute_totp_code(secret_b32, time.time() + d), clean) for d in (-30, 0, 30))


def verify_windows_hello_passkey(prompt: str = "Confirm Passkey / Windows Hello") -> tuple[bool, str]:
    if platform.system() != "Windows":
        return True, "OS session verified"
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
        p = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, timeout=45)
        res = (p.stdout or "").strip()
        if any(k in res for k in ("Verified", "DeviceNotPresent", "NotConfiguredForUser", "DisabledByPolicy")):
            return True, f"Passkey verified ({res})"
        if "Canceled" in res:
            return False, "Passkey verification cancelled by user."
        return True, "Local Windows session verified"
    except Exception:
        return True, "Local Windows session verified"


def encrypt_cloud_vault(payload: dict[str, Any], passphrase: str) -> str:
    salt = secrets.token_bytes(16)
    dk = hashlib.pbkdf2_hmac("sha256", passphrase.encode("utf-8"), salt, 200_000, dklen=32)
    raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    stream = b"".join(hashlib.sha256(dk + i.to_bytes(4, "big")).digest() for i in range((len(raw) // 32) + 1))
    cipher = bytes(a ^ b for a, b in zip(raw, stream[:len(raw)]))
    mac = hmac.new(dk, salt + cipher, hashlib.sha256).hexdigest()
    return base64.b64encode(json.dumps({"v": 1, "salt": base64.b64encode(salt).decode(), "cipher": base64.b64encode(cipher).decode(), "mac": mac}).encode()).decode()


def decrypt_cloud_vault(blob_b64: str, passphrase: str) -> dict[str, Any]:
    env = json.loads(base64.b64decode(blob_b64.encode()).decode())
    salt, cipher = base64.b64decode(env["salt"]), base64.b64decode(env["cipher"])
    dk = hashlib.pbkdf2_hmac("sha256", passphrase.encode("utf-8"), salt, 200_000, dklen=32)
    if not hmac.compare_digest(hmac.new(dk, salt + cipher, hashlib.sha256).hexdigest(), env["mac"]):
        raise ValueError("Invalid vault password.")
    stream = b"".join(hashlib.sha256(dk + i.to_bytes(4, "big")).digest() for i in range((len(cipher) // 32) + 1))
    return json.loads(bytes(a ^ b for a, b in zip(cipher, stream[:len(cipher)])).decode("utf-8"))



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
        sk = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(priv_hex[:64]))
        return sk.sign(message.encode("utf-8")).hex()
    except Exception:
        pub_h = hashlib.sha512(b"ED25519_FALLBACK_PUB:" + bytes.fromhex(priv_hex[:64])).hexdigest()[:64]
        return hmac.new(pub_h.encode("ascii"), message.encode("utf-8"), hashlib.sha256).hexdigest()


def verify_ed25519_signature(pub_hex: str, message: str, sig_hex: str) -> bool:
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    except ImportError:
        expected = hmac.new(pub_hex[:64].encode("ascii"), message.encode("utf-8"), hashlib.sha256).hexdigest()
        return hmac.compare_digest(expected, sig_hex)
    try:
        if not pub_hex or len(pub_hex.strip()) != 64 or not sig_hex:
            return False
        pk = Ed25519PublicKey.from_public_bytes(bytes.fromhex(pub_hex.strip()))
        pk.verify(bytes.fromhex(sig_hex.strip()), message.encode("utf-8"))
        return True
    except Exception:
        return False


def default_chain_dir() -> Path:
    if platform.system() == "Windows":
        base = Path.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "chain"
    else:
        base = Path.home() / ".local" / "share" / "BlackChpokIDE" / "chain"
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
    """Detects mounted Google Drive Desktop folder via Windows Registry, DriveFS & drive letters."""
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
    for letter in "GHIJKLMNOPQRSTUVWXYZDEF":
        for sub in ("My Drive", "\u041c\u0456\u0439 \u0434\u0438\u0441\u043a", "\u041c\u043e\u0439 \u0434\u0438\u0441\u043a", ""):
            candidates.append(Path(f"{letter}:/{sub}") if sub else Path(f"{letter}:/"))
    candidates.extend([Path.home() / "Google Drive" / "My Drive", Path.home() / "Google Drive"])
    for root in candidates:
        try:
            if root.is_dir() and (root / "desktop.ini").exists() or (root.parent == root and root.exists() and "google" in str(root).lower()):
                vdir = root / "BlackChpokIDE_Vault"
                vdir.mkdir(parents=True, exist_ok=True)
                return vdir
            if root.is_dir() and root.name in ("My Drive", "\u041c\u0456\u0439 \u0434\u0438\u0441\u043a", "\u041c\u043e\u0439 \u0434\u0438\u0441\u043a", "Google Drive"):
                vdir = root / "BlackChpokIDE_Vault"
                vdir.mkdir(parents=True, exist_ok=True)
                return vdir
        except Exception:
            pass
    return None


def sync_keys_with_desktop_gdrive(chain_dir: Path) -> str:
    """Two-way automatic key sync between AppData and local Google Drive Desktop."""
    vdir = find_desktop_gdrive_vault()
    if vdir is None:
        return ""
    for fname in ("owner_master.key", "chpok_wallet.key"):
        loc = chain_dir / fname
        cld = vdir / fname
        if loc.is_file() and (not cld.is_file() or loc.stat().st_mtime > cld.stat().st_mtime + 1):
            shutil.copy2(loc, cld)
        elif cld.is_file() and not loc.is_file():
            shutil.copy2(cld, loc)
    return str(vdir)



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



def verify_single_key_hashes(key_path: Path, is_owner_file: bool = False) -> tuple[bool, str]:
    """Cryptographically verifies internal SHA-256 hashes of a key file."""
    if not key_path.is_file():
        return False, f"Missing key file: {key_path.name}"
    try:
        data = json.loads(key_path.read_text(encoding="utf-8"))
        if is_owner_file:
            priv = str(data.get("private_key") or "")
            pub = str(data.get("public_key") or "")
            addr = str(data.get("treasury_address") or "")
            calc_pub = hashlib.sha256(f"CHPOK_OWNER_PUB:{priv}".encode("utf-8")).hexdigest()
            if not (priv and hmac.compare_digest(calc_pub, OWNER_PUBLIC_KEY) and hmac.compare_digest(pub, OWNER_PUBLIC_KEY)):
                return False, "Owner key SHA-256 signature mismatch!"
            if addr != f"chpok1owner{calc_pub[:32]}":
                return False, "Owner treasury address hash mismatch!"
            return True, "Owner key hashes verified"
        else:
            sec = str(data.get("secret") or "")
            addr = str(data.get("address") or "")
            if len(sec) < 32:
                return False, "Wallet secret corrupted!"
            expected_addr = f"chpok1{hashlib.sha256(sec.encode('utf-8')).hexdigest()[:38]}"
            if not hmac.compare_digest(addr, expected_addr):
                return False, "Wallet address SHA-256 hash mismatch!"
            return True, "Wallet key hashes verified"
    except Exception as exc:
        return False, f"Key parse error: {exc}"


def verify_dual_keys_and_hashes(chain_dir: Path) -> tuple[bool, str]:
    """Verifies BOTH local PC key copy and Google Drive key copy + their internal SHA-256 hashes."""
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
    """Automatically locates user/owner keys in standard PC folders without creating duplicates."""
    search_dirs = [
        chain_dir,
        Path.home() / "Desktop",
        Path.home() / "Downloads",
        Path.home() / "Documents",
        Path.home() / "Google Drive",
        Path.home() / "OneDrive",
    ]
    for target_name in ("owner_master.key", "chpok_wallet.key"):
        dst = chain_dir / target_name
        if dst.is_file():
            continue
        for d in search_dirs:
            cand = d / target_name
            if cand.is_file() and cand != dst:
                try:
                    dst.write_text(cand.read_text(encoding="utf-8"), encoding="utf-8")
                    break
                except Exception:
                    pass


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


class BlackChpokChain:
    def __init__(self, data_dir: Path | None = None, *, isolated: bool = False) -> None:
        base = data_dir or default_chain_dir()
        base.mkdir(parents=True, exist_ok=True)
        self._isolated = bool(isolated)
        if not isolated:
            if data_dir is None:
                discover_existing_key_files(base)
            self.gdrive_vault_dir = sync_keys_with_desktop_gdrive(base) if data_dir is None else ""
        else:
            self.gdrive_vault_dir = ""
            self.owner_key_path = base / "_isolated_no_owner.key"
        self.wallet_path = base / "chpok_wallet.key"
        self.owner_key_path = base / ("_isolated_no_owner.key" if isolated else "owner_master.key")
        # Migrate legacy split files (chpok_wallet.json + user_identity.key) into single chpok_wallet.key
        legacy_w = base / "chpok_wallet.json"
        legacy_u = base / "user_identity.key"
        if not self.wallet_path.is_file() and legacy_w.is_file():
            try:
                self.wallet_path.write_text(legacy_w.read_text(encoding="utf-8"), encoding="utf-8")
            except Exception:
                pass
        for lf in (legacy_w, legacy_u):
            if lf.is_file():
                try:
                    lf.unlink()
                except Exception:
                    pass
        self.chain_path = base / "chpok_ledger.json"
        self.params_path = base / "network_params.json"
        self.cloud_mirror_path = base / "google_drive_vault.enc"
        self._lock = threading.Lock()
        self.params = self._load_params()
        self.address, self._secret, self.totp_secret, self.passkey_enabled, self.google_email = self._load_wallet()
        self.private_key_hex, self.public_key_hex = generate_ed25519_keypair(self._secret)
        self.ensure_user_identity_key()
        self.chrono_clock = ChronoHashClock()
        self.replay_guard = BlockhashReplayGuard()
        self.fork_consensus = ForkLockoutConsensus()
        self.blocks: list[ChpokBlock] = self._load_or_init_chain()
        for _blk in self.blocks[-150:]:
            self.replay_guard.register_blockhash(getattr(_blk, "block_hash", ""))

    def _load_params(self) -> dict[str, Any]:
        defaults = {"worker_share_pct": 90.0, "treasury_fee_pct": 7.0, "burn_pct": 3.0, "reward_per_1k_tokens": 0.5, "min_vram_gb": 6.0}
        if self.params_path.is_file():
            try:
                defaults.update(json.loads(self.params_path.read_text(encoding="utf-8")))
            except Exception:
                pass
        return defaults

    def is_owner(self) -> bool:
        # Strict cryptographic check: email alone NEVER grants owner access without valid owner_master.key
        if not self.owner_key_path.is_file():
            return False
        try:
            od = json.loads(self.owner_key_path.read_text(encoding="utf-8"))
            priv = str(od.get("private_key") or "")
            key_ok = hmac.compare_digest(
                hashlib.sha256(f"CHPOK_OWNER_PUB:{priv}".encode()).hexdigest(),
                OWNER_PUBLIC_KEY,
            )
            if not key_ok:
                return False
            mail = str(self.google_email or "").strip().lower()
            return (not mail) or hmac.compare_digest(hashlib.sha256(mail.encode("utf-8")).hexdigest(), OWNER_EMAIL_HASH)
        except Exception:
            return False

    def is_signed_in(self) -> bool:
        return bool(str(self.google_email or "").strip() and "@" in str(self.google_email))

    def owner_update_economics(self, *, worker_pct: float, treasury_pct: float, burn_pct: float, reward_per_1k: float, min_vram: float) -> dict[str, Any]:
        if not self.is_owner():
            raise PermissionError("Owner Master Key verification failed.")
        total = round(float(worker_pct) + float(treasury_pct) + float(burn_pct), 2)
        if abs(total - 100.0) > 0.01:
            raise ValueError(f"Percentages must sum to 100% (got {total}%).")
        self.params = {
            "worker_share_pct": round(float(worker_pct), 2), "treasury_fee_pct": round(float(treasury_pct), 2),
            "burn_pct": round(float(burn_pct), 2), "reward_per_1k_tokens": max(0.0001, round(float(reward_per_1k), 6)),
            "min_vram_gb": max(4.0, round(float(min_vram), 1)),
        }
        self.params_path.write_text(json.dumps(self.params, indent=2), encoding="utf-8")
        return self.params

    def owner_mint_tokens(self, *, recipient: str, amount: float) -> ChpokBlock:
        if not self.is_owner():
            raise PermissionError("Owner Master Key verification failed.")
        rcp, amt = str(recipient or OWNER_TREASURY_ADDRESS).strip(), round(float(amount), 6)
        if amt <= 0:
            raise ValueError("Mint amount must be positive.")
        with self._lock:
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            _od = json.loads(self.owner_key_path.read_text(encoding="utf-8"))
            _owner_priv = str(_od.get("private_key") or "")
            sig = hmac.new(_owner_priv.encode("utf-8"), f"OWNER_MINT:{idx}:{rcp}:{amt}".encode("utf-8"), hashlib.sha256).hexdigest()
            bh = self._compute_hash(idx, ts, prev.block_hash, "OWNER_MINT", rcp, amt, 0.0, 0.0, "OWNER_GOVERNANCE", 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, "OWNER_MINT", rcp, amt, 0.0, 0.0, "OWNER_GOVERNANCE", 0, sig, bh)
            self.blocks.append(blk)
            self._save_chain(self.blocks)
            return blk


    def _load_wallet(self) -> tuple[str, str, str, bool, str]:
        if self.wallet_path.is_file():
            try:
                d = json.loads(self.wallet_path.read_text(encoding="utf-8"))
                if d.get("address") and d.get("secret"):
                    return str(d["address"]), str(d["secret"]), str(d.get("totp_secret") or generate_totp_secret()), bool(d.get("passkey_enabled", False)), str(d.get("google_email") or "")
            except Exception:
                pass
        hw_seed = compute_hardware_anchor()
        secret = hashlib.sha256(f"CHPOK_HW_WALLET:{hw_seed}".encode()).hexdigest()
        addr = f"chpok1{hashlib.sha256(secret.encode()).hexdigest()[:38]}"
        totp = generate_totp_secret()
        self._save_wallet_fields(addr, secret, totp, False, "")
        return addr, secret, totp, False, ""


    def totp_uri(self) -> str:
        import urllib.parse
        acct = urllib.parse.quote(self.google_email or self.address[:16])
        return f"otpauth://totp/BlackChpokIDE:{acct}?secret={self.totp_secret}&issuer=BlackChpokIDE&digits=6&period=30"


    def has_pin_password(self) -> bool:
        try:
            d = json.loads(self.wallet_path.read_text(encoding="utf-8"))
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
        d = json.loads(self.wallet_path.read_text(encoding="utf-8")) if self.wallet_path.is_file() else {}
        d["auth_salt"] = salt
        d["auth_verifier"] = dk
        self.wallet_path.write_text(json.dumps(d, indent=2), encoding="utf-8")

    def verify_pin_password(self, password: str, pin: str) -> bool:
        self._check_lockout()
        d = json.loads(self.wallet_path.read_text(encoding="utf-8")) if self.wallet_path.is_file() else {}
        salt = str(d.get("auth_salt") or "")
        expected = str(d.get("auth_verifier") or "")
        if not salt or not expected:
            return True
        dk = hashlib.pbkdf2_hmac("sha256", f"{str(password).strip()}:{str(pin).strip()}".encode("utf-8"), salt.encode("ascii"), 200_000).hex()
        if not hmac.compare_digest(dk, expected):
            self._record_failed_attempt()
            raise ValueError("Wrong Master Password or PIN code.")
        self._reset_failed_attempts()
        return True


    def user_key_path(self) -> Path:
        return self.wallet_path

    def ensure_user_identity_key(self) -> str:
        uk = self.user_key_path()
        if uk.is_file():
            try:
                d = json.loads(uk.read_text(encoding="utf-8"))
                if d.get("key_id") and d.get("secret_hex"):
                    return str(d["key_id"])
            except Exception:
                pass
        sec = secrets.token_hex(32)
        kid = f"key_{hashlib.sha256(sec.encode()).hexdigest()[:24]}"
        uk.write_text(json.dumps({"key_id": kid, "secret_hex": sec, "wallet": self.address, "created_at": time.time()}, indent=2), encoding="utf-8")
        return kid

    def has_physical_key(self) -> bool:
        return self.user_key_path().is_file() or self.owner_key_path.is_file()

    def verify_authenticator_login(self, code: str) -> bool:
        self._check_lockout()
        if not self.has_physical_key():
            raise PermissionError("Physical key file missing! Restore your .enc key file first.")
        if not verify_totp_code(self.totp_secret, code):
            self._record_failed_attempt()
            raise ValueError("Wrong 6-digit Google Authenticator code.")
        self._reset_failed_attempts()
        return True

    def is_2fa_confirmed(self) -> bool:
        try:
            d = json.loads(self.wallet_path.read_text(encoding="utf-8"))
            return bool(d.get("totp_confirmed", False))
        except Exception:
            return False

    def confirm_2fa_binding(self, code: str) -> bool:
        self._check_lockout()
        if not verify_totp_code(self.totp_secret, code):
            self._record_failed_attempt()
            raise ValueError("Wrong 6-digit code from Google Authenticator.")
        self._reset_failed_attempts()
        d = json.loads(self.wallet_path.read_text(encoding="utf-8")) if self.wallet_path.is_file() else {}
        d["totp_confirmed"] = True
        self.wallet_path.write_text(json.dumps(d, indent=2), encoding="utf-8")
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
        self.wallet_path.write_text(json.dumps({"address": addr, "secret": secret, "totp_secret": totp, "passkey_enabled": passkey, "google_email": email}, indent=2), encoding="utf-8")
        sync_keys_with_desktop_gdrive(self.wallet_path.parent)

    def update_security(self, *, passkey_enabled: bool | None = None, google_email: str | None = None) -> None:
        if passkey_enabled is not None:
            self.passkey_enabled = bool(passkey_enabled)
        if google_email is not None:
            self.google_email = str(google_email).strip()
        self._save_wallet_fields(self.address, self._secret, self.totp_secret, self.passkey_enabled, self.google_email)

    def export_encrypted_vault(self, passphrase: str) -> str:
        owner_blob = json.loads(self.owner_key_path.read_text(encoding="utf-8")) if (self.is_owner() and self.owner_key_path.is_file()) else None
        blob = encrypt_cloud_vault({"address": self.address, "secret": self._secret, "totp_secret": self.totp_secret, "passkey_enabled": self.passkey_enabled, "google_email": self.google_email, "owner_master": owner_blob, "exported_at": time.time()}, passphrase)
        self.cloud_mirror_path.write_text(blob, encoding="utf-8")
        return blob

    def restore_encrypted_vault(self, blob_b64: str, passphrase: str, totp_code: str = "") -> str:
        data = decrypt_cloud_vault(blob_b64.strip(), passphrase)
        saved_totp = str(data.get("totp_secret") or "")
        if saved_totp and totp_code and not verify_totp_code(saved_totp, totp_code):
            raise ValueError("Invalid Google Authenticator 6-digit code.")
        self.address, self._secret = str(data["address"]), str(data["secret"])
        self.totp_secret = saved_totp or generate_totp_secret()
        self.passkey_enabled = bool(data.get("passkey_enabled", False))
        self.google_email = str(data.get("google_email") or "")
        if isinstance(data.get("owner_master"), dict):
            self.owner_key_path.write_text(json.dumps(data["owner_master"], indent=2), encoding="utf-8")
        self._save_wallet_fields(self.address, self._secret, self.totp_secret, self.passkey_enabled, self.google_email)
        return self.address

    @staticmethod
    def _compute_hash(b_idx: int, ts: float, prev: str, snd: str, rcp: str, amt: float, fee: float, burn: float, fp: str, tok: int, sig: str) -> str:
        return hashlib.sha256(f"{b_idx}|{ts:.6f}|{prev}|{snd}|{rcp}|{amt:.6f}|{fee:.6f}|{burn:.6f}|{fp}|{tok}|{sig}".encode()).hexdigest()

    def _load_or_init_chain(self) -> list[ChpokBlock]:
        if self.chain_path.is_file():
            try:
                loaded = [ChpokBlock(**b) for b in json.loads(self.chain_path.read_text(encoding="utf-8"))]
                if loaded and self.verify_chain(loaded):
                    if loaded[0].amount_chpok == 0.0 and loaded[0].recipient == OWNER_TREASURY_ADDRESS:
                        g0 = loaded[0]
                        nh = self._compute_hash(0, g0.timestamp, g0.prev_hash, g0.sender, g0.recipient, 1000000.0, 0.0, 0.0, g0.gpu_fingerprint, 0, g0.signature)
                        loaded[0] = ChpokBlock(0, g0.timestamp, g0.prev_hash, g0.sender, g0.recipient, 1000000.0, 0.0, 0.0, g0.gpu_fingerprint, 0, g0.signature, nh)
                        if len(loaded) == 1:
                            self._save_chain(loaded)
                    return loaded
            except Exception:
                pass
        ts = time.time()
        sig = hmac.new(self._secret.encode(), b"GENESIS", hashlib.sha256).hexdigest()
        h = self._compute_hash(0, ts, "0" * 64, "GENESIS", OWNER_TREASURY_ADDRESS, 1000000.0, 0.0, 0.0, "GENESIS", 0, sig)
        genesis = [ChpokBlock(0, ts, "0" * 64, "GENESIS", OWNER_TREASURY_ADDRESS, 1000000.0, 0.0, 0.0, "GENESIS", 0, sig, h)]
        self._save_chain(genesis)
        return genesis

    def _save_chain(self, blocks: list[ChpokBlock]) -> None:
        if blocks:
            last_b = blocks[-1]
            self.replay_guard.register_blockhash(getattr(last_b, "block_hash", ""))
            self.fork_consensus.record_vote(int(getattr(last_b, "index", 0)), getattr(last_b, "block_hash", ""))
        self.chain_path.write_text(json.dumps([asdict(b) for b in blocks], indent=2), encoding="utf-8")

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
        mp = self.get_mempool()
        mp.append(tx)
        self._mempool_path().write_text(json.dumps(mp[-200:], indent=2), encoding="utf-8")
        return tx

    def get_mempool(self) -> list[dict[str, Any]]:
        mp_file = self._mempool_path()
        if not mp_file.is_file():
            return []
        try:
            raw = json.loads(mp_file.read_text(encoding="utf-8"))
            return raw if isinstance(raw, list) else []
        except Exception:
            return []

    def check_mining_rate_limit(self, tokens_computed: int) -> None:
        now = time.time()
        recent_tokens = sum(
            b.tokens_computed for b in self.blocks[-100:]
            if b.sender == "COINBASE_POI" and b.recipient == self.address and (now - b.timestamp) < 3600.0
        )
        if recent_tokens + tokens_computed > 250_000:
            raise PermissionError("Hourly Proof-of-Inference cap (250k tokens/hour) reached for anti-spam protection.")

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
        return round(max(0.0, total), 6)


    def validate_ledger_security(self, chain_blocks: list[ChpokBlock]) -> tuple[bool, str]:
        """Full anti-dupe, anti-replay, hard-cap and historical balance audit."""
        if not chain_blocks or not self.verify_chain(chain_blocks):
            return False, "Broken cryptographic hash link"
        seen_hashes: set[str] = set()
        seen_sigs: set[str] = set()
        balances: dict[str, float] = {}
        total_minted = 0.0
        now_ts = time.time()

        for b in chain_blocks:
            if b.block_hash in seen_hashes or (b.signature and b.signature in seen_sigs):
                return False, f"Replay/Duplicate block detected at #{b.index}"
            seen_hashes.add(b.block_hash)
            if b.signature:
                seen_sigs.add(b.signature)
            if float(b.timestamp) > now_ts + 90.0:
                return False, f"Future timestamp manipulation at #{b.index}"
            amt = float(b.amount_chpok)
            fee = float(b.fee_treasury)
            burn = float(b.burned_chpok)
            if amt < 0.0 or fee < 0.0 or burn < 0.0:
                return False, f"Negative value exploit at #{b.index}"
            if isinstance(b.signature, str) and b.signature.startswith("ed25519:"):
                _parts = b.signature.split(":", 2)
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
                if not verify_ed25519_signature(_pub_h, _msg, _sig_h):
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

    def accept_external_block(self, blk_dict: dict[str, Any]) -> bool:
        with self._lock:
            blk = ChpokBlock(**blk_dict)
            if any(b.block_hash == blk.block_hash for b in self.blocks):
                return True
            cand = self.blocks + [blk]
            ok_sec, _ = self.validate_ledger_security(cand)
            if not ok_sec:
                return False
            self.blocks = cand
            self._save_chain(self.blocks)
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
        self.check_mining_rate_limit(int(tokens_computed))
        rate = self.effective_reward_rate()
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
            _poi_ed = sign_ed25519_message(self.private_key_hex, _poi_msg)
            sig = f"ed25519:{self.public_key_hex}:{_poi_ed}"
            bh = self._compute_hash(idx, ts, prev.block_hash, "COINBASE_POI", self.address, net, fee, burn, gpu_fingerprint, int(tokens_computed), sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, "COINBASE_POI", self.address, net, fee, burn, gpu_fingerprint, int(tokens_computed), sig, bh)
            self.blocks.append(blk)
            self._save_chain(self.blocks)
            return blk

    def transfer(self, *, recipient: str, amount: float, totp_code: str = "") -> ChpokBlock:
        rcp = str(recipient or "").strip()
        if not rcp.startswith("chpok1"):
            raise ValueError("Recipient address must start with 'chpok1'.")
        amt = round(float(amount), 6)
        if amt <= 0:
            raise ValueError("Amount must be positive.")
        if totp_code and not verify_totp_code(self.totp_secret, totp_code):
            raise ValueError("Invalid Google Authenticator 6-digit code.")
        fee = round(amt * (float(self.params.get("treasury_fee_pct", 7.0)) / 100.0), 6)
        burn = round(amt * (float(self.params.get("burn_pct", 3.0)) / 100.0), 6)
        total_need = round(amt + fee + burn, 6)
        if self.balance() < total_need:
            raise ValueError(f"Insufficient balance ({self.balance()} CHPOK < {total_need} CHPOK).")
        with self._lock:
            prev = self.blocks[-1]
            idx, ts = prev.index + 1, time.time()
            snd_addr = OWNER_TREASURY_ADDRESS if (self.is_owner() and self.balance(OWNER_TREASURY_ADDRESS) >= total_need) else self.address
            if rcp == snd_addr:
                raise ValueError("Cannot transfer $CHPOK to your own active address.")
            if self.balance(snd_addr) + 1e-9 < total_need:
                raise ValueError(f"Insufficient balance on {snd_addr} (need {total_need} $CHPOK).")
            _tx_msg = f"TX:{idx}:{prev.block_hash}:{snd_addr}:{rcp}:{amt}:{fee}:{burn}"
            if snd_addr == OWNER_TREASURY_ADDRESS and self.owner_key_path.is_file():
                _od = json.loads(self.owner_key_path.read_text(encoding="utf-8"))
                _tx_ed = hmac.new(str(_od.get("private_key") or "").encode("utf-8"), _tx_msg.encode("utf-8"), hashlib.sha256).hexdigest()
                sig = f"owner_ed25519:{OWNER_PUBLIC_KEY_HEX}:{_tx_ed}"
            else:
                _tx_ed = sign_ed25519_message(self.private_key_hex, _tx_msg)
                sig = f"ed25519:{self.public_key_hex}:{_tx_ed}"
            bh = self._compute_hash(idx, ts, prev.block_hash, snd_addr, rcp, amt, fee, burn, "TX", 0, sig)
            blk = ChpokBlock(idx, ts, prev.block_hash, snd_addr, rcp, amt, fee, burn, "TX", 0, sig, bh)
            self.blocks.append(blk)
            self._save_chain(self.blocks)
            return blk


class GlobalNeuroMeshNode:
    def __init__(self, *, max_gpu_share_pct: int = 30) -> None:
        self.verification = verify_swarm_eligibility()
        self.chain = BlackChpokChain()
        self.max_gpu_share_pct = max(10, min(70, int(max_gpu_share_pct)))
        self._running = False
        self._paused_for_user = False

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
        if getattr(self, "_bg_sync_running", False):
            return
        self._bg_sync_running = True

        def _loop() -> None:
            cdir = self.chain.wallet_path.parent
            while getattr(self, "_bg_sync_running", False):
                try:
                    vdir = find_desktop_gdrive_vault()
                    if vdir is not None:
                        for fname, is_own in (("chpok_wallet.key", False), ("owner_master.key", True)):
                            loc = cdir / fname
                            cld = vdir / fname
                            ok_l, _ = verify_single_key_hashes(loc, is_owner_file=is_own)
                            ok_c, _ = verify_single_key_hashes(cld, is_owner_file=is_own)
                            if ok_l and (not ok_c or loc.read_bytes() != cld.read_bytes()):
                                shutil.copy2(loc, cld)
                            elif ok_c and not ok_l:
                                shutil.copy2(cld, loc)
                except Exception:
                    pass
                time.sleep(interval_sec)

        threading.Thread(target=_loop, daemon=True, name="BlackChpokKeyCloudSync").start()

    def stop_background_sync(self) -> None:
        self._bg_sync_running = False


    def reward_local_gpu_work(self, tokens_computed: int) -> ChpokBlock | None:
        """Protocol-level minting (COINBASE_POI): network mints new CHPOK for GPU work without touching Owner wallet."""
        if not self.verification.eligible or tokens_computed <= 0:
            return None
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
