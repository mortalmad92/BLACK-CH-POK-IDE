"""Restricted TPM 2.0 quote verification candidate for a trusted verifier.

Accepts the raw TPMS_ATTEST quote message and RSASSA/SHA-256 plain
signature format (see tpm2_quote(1)). Only one SHA-256 PCR bank with
an exact independently approved selection and digest is supported.
Enrollment, EK certificate validation, AK credential activation,
revocation policy and physical hardware provenance are external trust
requirements. Software-generated fixtures are not hardware evidence.
Never reads local hardware, serial numbers or user files automatically.
"""
from dataclasses import dataclass
import hashlib
import hmac
import struct

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding, rsa
from blackchpok_light import device_review as dr, reward_binding as rb, economics
from device_admission_review import _challenge, sign_response

DOMAIN=b"BLACKCHPOK:LIGHT:TPM-QUOTE:REVIEW:v1"
MAGIC=0xff544347
ATTEST_QUOTE=0x8018
SHA256=0x000b
MAX_QUOTE=1024

def _bytes(value,n):
    if type(value) is not bytes or len(value)!=n:
        raise ValueError("Invalid fixed-size TPM field")
    return value

@dataclass(frozen=True)
class EnrolledDevice:
    """Verifier-owned enrollment record, never accepted from a claimant.

    The opaque ID must survive AK rotation and be assigned only after
    independently verified device enrollment. An AK alone is not a PC ID.
    """
    device: str
    ak_pem: bytes
    qualified_signer: bytes
    pcr_selection: bytes
    pcr_digest: bytes
    revoked: bool=False

    def public_key(self):
        if (not rb._hex(self.device,64) or type(self.revoked) is not bool or self.revoked
                or type(self.ak_pem) is not bytes or not 1<=len(self.ak_pem)<=4096):
            raise PermissionError("Invalid or revoked verifier enrollment")
        name=_bytes(self.qualified_signer,34)
        if name[:2]!=b"\x00\x0b" or _bytes(self.pcr_selection,3)==bytes(3):
            raise ValueError("Unsupported qualified name or PCR selection")
        _bytes(self.pcr_digest,32)
        key=serialization.load_pem_public_key(self.ak_pem)
        if (not isinstance(key,rsa.RSAPublicKey) or key.key_size not in (2048,3072,4096)
                or key.public_numbers().e!=65537):
            raise PermissionError("Unsupported pinned RSA attestation key")
        return key

class _Reader:
    def __init__(self,data):
        if type(data) is not bytes or not 1<=len(data)<=MAX_QUOTE:
            raise ValueError("Invalid bounded quote")
        self.data,self.pos=data,0
    def take(self,count):
        end=self.pos+count
        if end>len(self.data):
            raise ValueError("Truncated TPM quote")
        result=self.data[self.pos:end]
        self.pos=end
        return result
    def number(self,size):
        return int.from_bytes(self.take(size),"big")
    def sized(self,expected):
        if self.number(2)!=expected:
            raise ValueError("Unexpected TPM2B length")
        return self.take(expected)
    def finish(self):
        if self.pos!=len(self.data):
            raise ValueError("Trailing TPM quote data")

def qualification(challenge):
    return hashlib.sha256(DOMAIN+b":"+rb.canonical(_challenge(challenge))).digest()

def verify_quote(challenge,enrollment,quote,signature,*,minute):
    """Verify exactly the enrolled AK, nonce and approved PCR commitment.

    No trust is inferred from a valid signature with a claimant-supplied AK.
    This function must be called by the trusted verifier with its own record.
    """
    expected=_challenge(challenge)
    economics._integer(minute,0,economics.TERM_MINUTES-1)
    if not expected["issued"]<=minute<expected["expires"]:
        raise PermissionError("Expired TPM challenge")
    if type(enrollment) is not EnrolledDevice:
        raise ValueError("Verifier enrollment required")
    key=enrollment.public_key()
    reader=_Reader(quote)
    _bytes(signature,key.key_size//8)
    if reader.number(4)!=MAGIC or reader.number(2)!=ATTEST_QUOTE:
        raise ValueError("Not a TPM quote")
    if not hmac.compare_digest(reader.sized(34),enrollment.qualified_signer):
        raise PermissionError("Qualified signer mismatch")
    if not hmac.compare_digest(reader.sized(32),qualification(expected)):
        raise PermissionError("Quote does not bind challenge")
    # TPMS_CLOCK_INFO: clock, resetCount, restartCount, safe.
    reader.take(8+4+4)
    if reader.number(1)!=1:
        raise PermissionError("TPM clock not marked safe")
    reader.take(8)  # firmwareVersion; measurement policy is externally approved.
    if reader.number(4)!=1 or reader.number(2)!=SHA256 or reader.number(1)!=3:
        raise ValueError("Unsupported PCR bank selection")
    if not hmac.compare_digest(reader.take(3),enrollment.pcr_selection):
        raise PermissionError("PCR selection mismatch")
    if not hmac.compare_digest(reader.sized(32),enrollment.pcr_digest):
        raise PermissionError("PCR commitment mismatch")
    reader.finish()
    try:
        key.verify(signature,quote,padding.PKCS1v15(),hashes.SHA256())
    except InvalidSignature as exc:
        raise PermissionError("Invalid pinned AK quote signature") from exc
    return dict(status="PINNED_TPM_QUOTE_REVIEW_VERIFIED",device=enrollment.device,
                hardware_provenance_verified=False,activation_authorized=False,reward_eligible=False)

def issue_after_quote(issuer,challenge,enrollment,quote,signature,*,minute,last):
    """External verifier signs only after the restricted quote check succeeds."""
    expected=_challenge(challenge)
    if rb.public_hex(issuer)!=expected["issuer"]:
        raise PermissionError("Wrong admission issuer")
    verify_quote(expected,enrollment,quote,signature,minute=minute)
    economics._integer(last,minute+1,economics.TERM_MINUTES)
    certificate=dr.issue(issuer,scope=expected["scope"],device=enrollment.device,
                         service=expected["service"],wallet=expected["wallet"],
                         first=expected["issued"],last=last)
    return certificate,sign_response(issuer,expected,certificate)
