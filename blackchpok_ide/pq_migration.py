"""Post-quantum migration review primitives; never activate a network or key migration.

NIST FIPS 203/204, using the cryptography backend rather than local crypto.
A local primitive probe does not establish negotiated transport or peer trust.
"""
from __future__ import annotations

from hashlib import sha256
import hmac

HYBRID_SUITE = "Ed25519+ML-DSA-65"
TLS_GROUP = "X25519MLKEM768"
SURFACES = (
    "chain_consensus", "wallet_signatures", "owner_governance", "light_node",
    "codemesh_wire", "codemesh_tls", "neuralmesh_control", "neuralmesh_data",
    "dht_identity", "peer_discovery", "relay", "global_chat", "reward_receipts",
    "vault_export", "software_updates",
)
MAX_MESSAGE = 8 * 1024 * 1024


def _bytes(value, length):
    if type(value) is not bytes or len(value) != length:
        raise ValueError("Invalid fixed-size cryptographic field")
    return value


def _transcript(domain, message, classical_public, pq_public):
    if domain not in SURFACES or type(message) is not bytes or not 1 <= len(message) <= MAX_MESSAGE:
        raise ValueError("Invalid authenticated transcript")
    _bytes(classical_public, 32)
    _bytes(pq_public, 1952)
    return (b"BLACKCHPOK-PQ-REVIEW-v1\0" + domain.encode("ascii") + b"\0"
            + HYBRID_SUITE.encode("ascii") + b"\0" + classical_public + pq_public
            + len(message).to_bytes(8, "big") + message)


def sign_review(domain, message, classical_private, pq_private):
    """Both keys must be independently provisioned by the trusted host."""
    classical = classical_private.public_key().public_bytes_raw()
    pq = pq_private.public_key().public_bytes_raw()
    data = _transcript(domain, message, classical, pq)
    return (_bytes(classical_private.sign(data), 64), _bytes(pq_private.sign(data), 3309))


def verify_review(domain, message, signatures, *, trusted_classical, trusted_pq):
    """AND verification against independently pinned keys. No legacy fallback."""
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        from cryptography.hazmat.primitives.asymmetric.mldsa import MLDSA65PublicKey
        if type(signatures) is not tuple or len(signatures) != 2:
            return False
        data = _transcript(domain, message, trusted_classical, trusted_pq)
        Ed25519PublicKey.from_public_bytes(trusted_classical).verify(_bytes(signatures[0], 64), data)
        MLDSA65PublicKey.from_public_bytes(trusted_pq).verify(_bytes(signatures[1], 3309), data)
        return True
    except Exception:
        return False


def probe():
    """Ephemeral actual backend self-test. Never persist keys or claim PQ TLS."""
    result = {"ml_kem_768": False, "hybrid_signature": False,
              "tls_hybrid_verified": False, "production_authorized": False,
              "status": "UNAVAILABLE"}
    try:
        from cryptography.hazmat.primitives.asymmetric.mlkem import MLKEM768PrivateKey
        key = MLKEM768PrivateKey.generate()
        shared, cipher = key.public_key().encapsulate()
        result["ml_kem_768"] = (len(shared) == 32 and len(cipher) == 1088
                                and hmac.compare_digest(shared, key.decapsulate(cipher)))
    except Exception:
        pass
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.asymmetric.mldsa import MLDSA65PrivateKey
        classical, pq = Ed25519PrivateKey.generate(), MLDSA65PrivateKey.generate()
        message = b"synthetic local PQ capability probe"
        sig = sign_review("codemesh_wire", message, classical, pq)
        keys = {"trusted_classical": classical.public_key().public_bytes_raw(),
                "trusted_pq": pq.public_key().public_bytes_raw()}
        result["hybrid_signature"] = (verify_review("codemesh_wire", message, sig, **keys)
            and not verify_review("codemesh_wire", message + b"!", sig, **keys)
            and not verify_review("owner_governance", message, sig, **keys))
    except Exception:
        pass
    if result["ml_kem_768"] and result["hybrid_signature"]:
        result["status"] = "PRIMITIVES_VERIFIED_REVIEW_ONLY"
    elif result["ml_kem_768"] or result["hybrid_signature"]:
        result["status"] = "PARTIAL_REVIEW_ONLY"
    return result


def migration_inventory():
    """Explicit unresolved surfaces; no capability/version-based green badges."""
    return tuple({"surface": name, "status": "MIGRATION_PENDING",
                  "hybrid_required": True, "activation_authorized": False}
                 for name in SURFACES)
