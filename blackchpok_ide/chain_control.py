# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: CHAIN-01 SEC-01 strict authenticated response framing and persistent clock fault fence.
"""Authenticated read-only local control protocol.

A fresh 256-bit key is stored in the native per-user credential store for each
server lifetime. It is not a wallet credential and cannot authorize signing.
HMAC authenticates both directions, not confidentiality or hostile same-user
isolation. Status, transfer estimates and reconciliation are read-only.
An explicitly injected isolated fixture signer additionally rehearses AES-GCM
confirmation; no production server or ordinary client enables that route.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import hmac
import http.client
import json
import math
import re
import secrets
import threading
import time

from . import device_key_store as device
from .chain_client import HEALTH_PROTOCOL, validate_health

PROTOCOL = "blackchpok-control-v1"
PATH = "/control/v1/status"
MAX_BODY = 32768
WINDOW = 30
MAX_NONCES = 2048
REVIEW_TTL = 60
MAX_REVIEW_CHALLENGES = 16
HEX64 = re.compile(r"[0-9a-f]{64}")


def _account(port: int) -> str:
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("Invalid control port.")
    return f"chain-control-session-v1:{port}"


def _key(value) -> bytes:
    if not isinstance(value, str) or not HEX64.fullmatch(value):
        raise ValueError("Control session unavailable.")
    return bytes.fromhex(value)


@contextmanager
def native_session(port: int):
    """Publish only after exclusive listener binding; rotate on every restart."""
    account = _account(port)
    backend = device._native_backend()
    key = secrets.token_hex(32)
    device._call(backend, "set_password", account, key)
    try:
        stored = _key(device._call(backend, "get_password", account))
        if not hmac.compare_digest(stored, bytes.fromhex(key)):
            raise PermissionError("Native control enrollment not verified.")
        yield stored
    finally:
        # Never delete a different session's credential.
        if device._call(backend, "get_password", account) == key:
            device._call(backend, "delete_password", account)


def load_session(port: int) -> bytes:
    return _key(device._call(device._native_backend(), "get_password", _account(port)))


def _canonical(value: dict) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False).encode("ascii")


def _mac(key: bytes, role: str, value: dict) -> str:
    if type(key) is not bytes or len(key) != 32:
        raise ValueError("Invalid control session key.")
    return hmac.new(key, (PROTOCOL + ":" + role + ":").encode() + _canonical(value),
                    hashlib.sha256).hexdigest()


def _unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate control field.")
        result[key] = value
    return result


def decode(raw: bytes) -> dict:
    if type(raw) is not bytes or not 0 < len(raw) <= MAX_BODY:
        raise ValueError("Invalid control message size.")
    def invalid_constant(value):
        raise ValueError("Invalid control JSON constant.")
    result = json.loads(raw, object_pairs_hook=_unique, parse_constant=invalid_constant)
    if type(result) is not dict:
        raise ValueError("Invalid control object.")
    return result


def validate_transfer_request(value):
    if (type(value) is not dict or set(value)!={"wallet","recipient","amount_micro","tip"}
            or any(type(value[k]) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",value[k])
                   for k in ("wallet","recipient"))
            or value["wallet"]==value["recipient"]
            or type(value["tip"]) is not str or not HEX64.fullmatch(value["tip"])
            or type(value["amount_micro"]) is not int
            or not 1<=value["amount_micro"]<=21_000_000*1_000_000):
        raise ValueError("Invalid member transfer estimate request")
    return dict(value)


def validate_transfer_quote(value, expected):
    expected=validate_transfer_request(expected)
    fields=set(expected)|{"fee_micro","burn_micro","total_micro","local_balance_atomic",
                          "sufficient_local_balance","finality_verified","spend_authorized"}
    if (type(value) is not dict or set(value)!=fields
            or any(value[k]!=v or type(value[k]) is not type(v) for k,v in expected.items())
            or any(type(value[k]) is not int or not 0<=value[k]<=21_000_000*1_000_000
                   for k in ("fee_micro","burn_micro","total_micro"))
            or value["total_micro"]!=value["amount_micro"]+value["fee_micro"]+value["burn_micro"]
            or type(value["local_balance_atomic"]) is not int
            or not 0<=value["local_balance_atomic"]<=21_000_000*100_000_000
            or type(value["sufficient_local_balance"]) is not bool
            or value["sufficient_local_balance"]!=(value["local_balance_atomic"]>=100*value["total_micro"])
            or value["finality_verified"] is not False or value["spend_authorized"] is not False):
        raise ValueError("Invalid read-only transfer estimate")
    return dict(value)


def frozen_quote(value):
    if type(value) is not dict:
        raise ValueError("Expected frozen member quote")
    request=validate_transfer_request({k:value.get(k) for k in
        ("wallet","recipient","amount_micro","tip")})
    return validate_transfer_quote(value,request)


def validate_transfer_receipt(value, quote):
    quote=frozen_quote(quote)
    if (type(value) is not dict or set(value)!={"status","transaction_hash","tip",
            "finality_verified","spend_authorized"}
            or value["status"] not in ("PREDECESSOR_UNKNOWN","NOT_RECORDED_AT_TIP",
                "TIP_CONSUMED_BY_OTHER_APPEND","MATCHING_LOCAL_TRANSFER")
            or value["tip"]!=quote["tip"]
            or value["finality_verified"] is not False or value["spend_authorized"] is not False):
        raise ValueError("Invalid transfer reconciliation response")
    tx=value["transaction_hash"]
    if value["status"]=="MATCHING_LOCAL_TRANSFER":
        if type(tx) is not str or not HEX64.fullmatch(tx) or tx==quote["tip"]:
            raise ValueError("Invalid matching local transfer hash")
    elif tx is not None:
        raise ValueError("Unexpected transfer hash")
    return dict(value)


def make_request(key: bytes, *, transfer=None, receipt_quote=None, account_view=None) -> dict:
    body = {"protocol": PROTOCOL, "action": "status", "nonce": secrets.token_hex(32),
            "timestamp": int(time.time())}
    if sum(value is not None for value in (transfer, receipt_quote, account_view)) > 1:
        raise ValueError("Choose one control operation")
    if account_view is not None:
        if type(account_view) is not str or account_view not in ("wallet", "chat"):
            raise ValueError("Unknown local account view")
        body.update(action="open_account_ui", view=account_view)
    if transfer is not None:
        body.update(action="transfer_quote",transfer=validate_transfer_request(transfer))
    if receipt_quote is not None:
        body.update(action="transfer_receipt",quote=frozen_quote(receipt_quote))
    return {"body": body, "mac": _mac(key, "REQUEST", body)}


def _quote_digest(quote):
    return hashlib.sha256(b"BLACKCHPOK:TRANSFER-REVIEW:v1:"+_canonical(frozen_quote(quote))).hexdigest()


def review_operation_id(genesis, quote):
    """Stable full intent commitment, not a network transaction identifier."""
    if type(genesis) is not str or not HEX64.fullmatch(genesis):
        raise ValueError("Invalid genesis identity")
    return hashlib.sha256(b"BLACKCHPOK:FIXTURE:OPERATION:v1:"+_canonical(
        {"genesis":genesis,"quote":frozen_quote(quote)})).hexdigest()


def review_journal_scope(genesis, wallet):
    if (type(genesis) is not str or not HEX64.fullmatch(genesis)
            or type(wallet) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",wallet)):
        raise ValueError("Invalid fixture journal scope")
    return hashlib.sha256(b"BLACKCHPOK:FIXTURE:JOURNAL:v1:"+_canonical(
        {"genesis":genesis,"wallet":wallet})).hexdigest()[:32]


def review_operation_state(chain,journal,quote):
    """Read-only recovery; never return a new claim or infer finality."""
    from .operation_journal import OperationJournal
    if (getattr(chain,"_isolated",False) is not True or type(journal) is not OperationJournal
            or not chain.blocks or journal.scope!=review_journal_scope(chain.blocks[0].block_hash,chain.address)):
        raise PermissionError("Wrong isolated transfer journal scope")
    quote=frozen_quote(quote)
    operation=review_operation_id(chain.blocks[0].block_hash,quote)
    receipt=journal.read_receipt(operation[:32],operation[32:])
    ledger=validate_transfer_receipt(chain.member_transfer_receipt(quote),quote)
    state=receipt.state if receipt else "absent"
    if state=="confirmed" and (ledger["transaction_hash"] is None
            or ledger["transaction_hash"][:32]!=receipt.evidence_id):
        state="evidence_conflict"
    return dict(operation_id=operation,journal_state=state,ledger=ledger,
                retry_authorized=False,fixture_only=True,finality_verified=False)


def _review_key(key):
    # Domain-separated key; never use a wallet key or the HMAC key directly.
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.kdf.hkdf import HKDF
    if type(key) is not bytes or len(key)!=32:
        raise ValueError("Invalid control session key")
    return HKDF(algorithm=hashes.SHA256(),length=32,salt=None,
                info=b"BLACKCHPOK:CONTROL:FIXTURE:CONFIRM:v1").derive(key)


def _challenge(value, expected_digest):
    if (type(value) is not dict or set(value)!={"challenge","quote_digest","ttl_seconds","fixture_only"}
            or type(value["challenge"]) is not str or not HEX64.fullmatch(value["challenge"])
            or value["quote_digest"]!=expected_digest or type(value["ttl_seconds"]) is not int
            or value["ttl_seconds"]!=REVIEW_TTL or value["fixture_only"] is not True):
        raise ValueError("Invalid fixture transfer challenge")
    return dict(value)


def make_review_prepare(key, quote):
    """Fixture-only request; ordinary network client never calls this."""
    body={"protocol":PROTOCOL,"action":"transfer_review_prepare","nonce":secrets.token_hex(32),
          "timestamp":int(time.time()),"review":frozen_quote(quote)}
    return {"body":body,"mac":_mac(key,"REQUEST",body)}


def make_review_confirmation(key, challenge, quote, *, totp_code, consent=False):
    """Encrypt a synthetic authenticator code; bind exact quote and request."""
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    if consent is not True or type(totp_code) is not str or not re.fullmatch(r"[0-9]{6}",totp_code):
        raise PermissionError("Explicit fixture consent and six-digit code required")
    challenge=_challenge(challenge,_quote_digest(quote))
    body={"protocol":PROTOCOL,"action":"transfer_review_confirm","nonce":secrets.token_hex(32),
          "timestamp":int(time.time()),"review":challenge}
    iv=secrets.token_bytes(12)
    # AAD includes action, timestamp, nonce, challenge and exact quote digest.
    ciphertext=AESGCM(_review_key(key)).encrypt(iv,totp_code.encode("ascii"),_canonical(body))
    body["sealed"]={"iv":iv.hex(),"ciphertext":ciphertext.hex()}
    return {"body":body,"mac":_mac(key,"REQUEST",body)}


def _open_review_confirmation(key,body):
    from cryptography.exceptions import InvalidTag
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    sealed=body["sealed"]
    if (type(sealed) is not dict or set(sealed)!={"iv","ciphertext"}
            or type(sealed["iv"]) is not str or not re.fullmatch(r"[0-9a-f]{24}",sealed["iv"])
            or type(sealed["ciphertext"]) is not str or not re.fullmatch(r"[0-9a-f]{44}",sealed["ciphertext"])):
        raise PermissionError("Fixture confirmation refused")
    try:
        clear=AESGCM(_review_key(key)).decrypt(bytes.fromhex(sealed["iv"]),
            bytes.fromhex(sealed["ciphertext"]),_canonical({k:v for k,v in body.items() if k!="sealed"}))
        code=clear.decode("ascii")
    except (InvalidTag,ValueError,UnicodeError):
        raise PermissionError("Fixture confirmation refused") from None
    if not re.fullmatch(r"[0-9]{6}",code):
        raise PermissionError("Fixture confirmation refused")
    return code


def validate_financial_snapshot(value):
    """Strict public-ledger summary; unavailable values must remain unknown."""
    fields={"wallet","height","tip","local_balance_atomic","finality_verified",
            "available_atomic","reserved_atomic","spent_ai_atomic","earned_ai_atomic",
            "refunded_atomic","pending_atomic"}
    if (type(value) is not dict or set(value)!=fields
            or type(value["wallet"]) is not str or not re.fullmatch(r"chpok1[0-9a-f]{38}",value["wallet"])
            or type(value["height"]) is not int or not 1<=value["height"]<=10_000_000
            or type(value["tip"]) is not str or not HEX64.fullmatch(value["tip"])
            or type(value["local_balance_atomic"]) is not int
            or not 0<=value["local_balance_atomic"]<=21_000_000*100_000_000
            or value["finality_verified"] is not False
            or any(value[k] is not None for k in fields-{"wallet","height","tip","local_balance_atomic","finality_verified"})):
        raise ValueError("Invalid unfinalized financial snapshot")
    return dict(value)


def financial_view_text(health):
    """Bilingual diagnostic presentation; never infer spendable balance."""
    unavailable=("CHPOK · — / недоступно",
                 "Authenticated local balance unavailable / Автентифікований локальний баланс недоступний.\n"
                 "No spending or finality verified / Витрати та фінальність не підтверджені.")
    if (type(health) is not dict or health.get("authenticated") is not True
            or health.get("owned") is not True or health.get("status")!="RUNNING"
            or health.get("mode")!="LOCAL_RELAY"):
        return unavailable
    try:
        value=validate_financial_snapshot(health.get("financial"))
        audit=health.get("audit")
        if (type(audit) is not dict or audit.get("status")!="PASS"
                or audit.get("block_count")!=value["height"]):
            return unavailable
    except (ValueError,TypeError):
        return unavailable
    whole,fraction=divmod(value["local_balance_atomic"],100_000_000)
    amount=f"{whole}.{fraction:08d}"
    return ("CHPOK · local / локально",
            f"Local ledger balance / Локальний баланс: {amount} CHPOK\n"
            f"Blocks / Блоків: {value['height']}\n"
            "Available / Доступно: —\nReserved / Зарезервовано: —\n"
            "AI spent / Витрачено на ШІ: —\nAI earned / Зароблено: —\n"
            "Refunded / Повернено: —\nPending / Очікує підтвердження: —\n\n"
            "Network finality not verified / Фінальність мережі не підтверджена.\n"
            "Read-only diagnostics; no spending authority / Лише перегляд, без дозволу на витрати.")


class ControlSession:
    def __init__(self, key: bytes, *, isolated_review_chain=None, review_journal=None, account_ui=None):
        self._account_ui = account_ui
        if isolated_review_chain is not None:
            from .swarm_mesh import BlackChpokChain
            if (type(isolated_review_chain) is not BlackChpokChain
                    or getattr(isolated_review_chain,"_isolated",False) is not True):
                raise PermissionError("Only an explicit isolated fixture signer is permitted")
        if review_journal is not None:
            from .operation_journal import OperationJournal
            if (isolated_review_chain is None or type(review_journal) is not OperationJournal
                    or not isolated_review_chain.blocks
                    or review_journal.scope!=review_journal_scope(
                        isolated_review_chain.blocks[0].block_hash,isolated_review_chain.address)):
                raise PermissionError("Wrong isolated transfer journal scope")
        self._review_chain=isolated_review_chain
        self._review_journal=review_journal
        self._review_challenges={}
        if type(key) is not bytes or len(key) != 32:
            raise ValueError("Invalid control session key.")
        self._key = key
        self._lock = threading.Lock()
        self._seen = {}
        self._wall = time.time()
        self._mono = time.monotonic()
        self._last_mono = self._mono
        self._clock_fault = False

    def respond(self, request: dict, provider, *, transfer_provider=None, receipt_provider=None) -> dict:
        if type(request) is not dict or set(request) != {"body", "mac"}:
            raise PermissionError("Invalid control request.")
        body, mac = request["body"], request["mac"]
        fields={"protocol", "action", "nonce", "timestamp"}
        actions={"status":fields,"transfer_quote":fields|{"transfer"},
                 "transfer_receipt":fields|{"quote"},"open_account_ui":fields|{"view"},
                 "transfer_review_prepare":fields|{"review"},
                 "transfer_review_confirm":fields|{"review","sealed"}}
        if (type(body) is not dict or type(body.get("action")) is not str
                or set(body)!=actions.get(body["action"])
                or body["protocol"] != PROTOCOL
                or not isinstance(body["nonce"], str) or not HEX64.fullmatch(body["nonce"])
                or type(body["timestamp"]) is not int or not 0 <= body["timestamp"] <= 2**63-1
                or not isinstance(mac, str) or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac, _mac(self._key, "REQUEST", body))):
            raise PermissionError("Invalid control authentication.")
        with self._lock:
            now, monotonic = time.time(), time.monotonic()
            # Detect wall clock discontinuities instead of silently reopening
            # a previous timestamp window after a backward clock adjustment.
            if (self._clock_fault or not math.isfinite(now) or not math.isfinite(monotonic)
                    or monotonic < self._last_mono
                    or abs((now - self._wall) - (monotonic - self._mono)) > 5):
                self._clock_fault = True
                raise PermissionError("Control clock changed; restart required.")
            self._last_mono = monotonic
            if abs(now - body["timestamp"]) > WINDOW:
                raise PermissionError("Expired control request.")
            self._seen = {n: expiry for n, expiry in self._seen.items() if expiry > monotonic}
            nonce = body["nonce"]
            if nonce in self._seen or len(self._seen) >= MAX_NONCES:
                raise PermissionError("Replay or control request capacity exceeded.")
            self._seen[nonce] = monotonic + 2 * WINDOW + 10
        if body["action"] == "open_account_ui":
            view = body["view"]
            if (type(view) is not str or view not in ("wallet", "chat")
                    or self._account_ui is None or self._account_ui(view) is not True):
                raise PermissionError("Local account window unavailable")
            # Queueing a local window is not wallet or owner authentication.
            result = {"protocol": PROTOCOL, "nonce": nonce, "view": view,
                      "queued": True, "wallet_operations_authorized": False}
            return {"body": result, "mac": _mac(self._key, "RESPONSE", result)}
        if body["action"] in ("transfer_review_prepare","transfer_review_confirm"):
            # Production and historical servers never construct a fixture session.
            chain=self._review_chain
            if chain is None or getattr(chain,"_isolated",False) is not True:
                raise PermissionError("Fixture transfer review unavailable")
            if body["action"]=="transfer_review_prepare":
                quote=frozen_quote(body["review"])
                request_fields={k:quote[k] for k in ("wallet","recipient","amount_micro","tip")}
                if chain.member_transfer_quote(request_fields)!=quote or not quote["sufficient_local_balance"]:
                    raise PermissionError("Fixture quote changed or insufficient")
                if self._review_journal is not None:
                    operation=review_operation_id(chain.blocks[0].block_hash,quote)
                    if self._review_journal.read_receipt(operation[:32],operation[32:]) is not None:
                        raise PermissionError("Fixture operation already recorded; reconcile only")
                with self._lock:
                    now=time.monotonic()
                    self._review_challenges={k:v for k,v in self._review_challenges.items() if v[0]>now}
                    if len(self._review_challenges)>=MAX_REVIEW_CHALLENGES:
                        raise PermissionError("Fixture challenge capacity reached")
                    challenge={"challenge":secrets.token_hex(32),"quote_digest":_quote_digest(quote),
                               "ttl_seconds":REVIEW_TTL,"fixture_only":True}
                    if challenge["challenge"] in self._review_challenges:
                        raise PermissionError("Fixture challenge collision")
                    self._review_challenges[challenge["challenge"]]=(now+REVIEW_TTL,quote)
                result={"protocol":PROTOCOL,"nonce":nonce,"challenge":challenge,"wallet_operations_authorized":False}
            else:
                supplied=body["review"]
                if type(supplied) is not dict or type(supplied.get("challenge")) is not str:
                    raise PermissionError("Invalid fixture challenge")
                with self._lock:
                    # Consume before decryption/signing, including failed attempts.
                    stored=self._review_challenges.pop(supplied["challenge"],None)
                    if stored is None or stored[0]<=time.monotonic():
                        raise PermissionError("Fixture challenge expired or consumed")
                quote=stored[1]
                challenge=_challenge(supplied,_quote_digest(quote))
                code=_open_review_confirmation(self._key,body)
                journal=self._review_journal
                claim=None
                try:
                    if journal is not None:
                        operation=review_operation_id(chain.blocks[0].block_hash,quote)
                        claim=journal.begin(operation[:32],operation[32:])
                        if not claim.acquired:
                            raise PermissionError("Fixture operation already claimed; reconcile only")
                    block=chain.execute_member_transfer_review(quote,totp_code=code,consent=True)
                    if type(block.block_hash) is not str or not HEX64.fullmatch(block.block_hash):
                        raise ValueError("Invalid fixture block identity")
                    if journal is not None and not journal.finish(operation[:32],claim.token,
                            evidence_id=block.block_hash[:32]):
                        raise PermissionError("Fixture outcome requires reconciliation")
                except BaseException:
                    if journal is not None and claim is not None and claim.acquired:
                        # A crash or failed publication never authorizes a retry.
                        try:
                            journal.finish(operation[:32],claim.token)
                        except Exception:
                            pass
                    raise
                finally:
                    del code
                result={"protocol":PROTOCOL,"nonce":nonce,"fixture_receipt":{
                        "challenge":challenge["challenge"],"quote_digest":challenge["quote_digest"],
                        "transaction_hash":block.block_hash,"fixture_only":True,"finality_verified":False},
                        "wallet_operations_authorized":False}
            return {"body":result,"mac":_mac(self._key,"RESPONSE",result)}
        if body["action"]=="transfer_quote":
            if transfer_provider is None:
                raise PermissionError("Member transfer estimate unavailable")
            transfer=validate_transfer_request(body["transfer"])
            quote=validate_transfer_quote(transfer_provider(transfer),transfer)
            result={"protocol":PROTOCOL,"nonce":nonce,"quote":quote,"wallet_operations_authorized":False}
            return {"body":result,"mac":_mac(self._key,"RESPONSE",result)}
        if body["action"]=="transfer_receipt":
            if receipt_provider is None:
                raise PermissionError("Member receipt reconciliation unavailable")
            quote=frozen_quote(body["quote"])
            receipt=validate_transfer_receipt(receipt_provider(quote),quote)
            result={"protocol":PROTOCOL,"nonce":nonce,"receipt":receipt,
                    "wallet_operations_authorized":False}
            return {"body":result,"mac":_mac(self._key,"RESPONSE",result)}
        raw_health = provider()
        health = validate_health(raw_health)
        result = {"protocol": PROTOCOL, "nonce": nonce,
                  "health": health, "wallet_operations_authorized": False}
        if "financial" in raw_health:
            financial=validate_financial_snapshot(raw_health["financial"])
            if (health["mode"]!="LOCAL_RELAY" or health["audit"]["status"]!="PASS"
                    or financial["height"]!=health["audit"]["block_count"]):
                raise PermissionError("Financial snapshot requires matching audited relay")
            result["financial"]=financial
        return {"body": result, "mac": _mac(self._key, "RESPONSE", result)}


def verify_response(key: bytes, request: dict, response: dict) -> dict:
    if (type(request) is not dict or type(request.get("body")) is not dict
            or not isinstance(request["body"].get("nonce"),str)
            or not HEX64.fullmatch(request["body"]["nonce"])):
        raise PermissionError("Invalid control request binding.")
    if type(response) is not dict or set(response) != {"body", "mac"}:
        raise PermissionError("Invalid control response.")
    body, mac = response["body"], response["mac"]
    action=request["body"].get("action")
    if action in ("transfer_review_prepare","transfer_review_confirm"):
        field="challenge" if action=="transfer_review_prepare" else "fixture_receipt"
        if (type(body) is not dict or set(body)!={"protocol","nonce",field,"wallet_operations_authorized"}
                or body["protocol"]!=PROTOCOL or body["nonce"]!=request["body"]["nonce"]
                or body["wallet_operations_authorized"] is not False
                or type(mac) is not str or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac,_mac(key,"RESPONSE",body))):
            raise PermissionError("Invalid fixture review response")
        if field=="challenge":
            value=_challenge(body[field],_quote_digest(request["body"]["review"]))
        else:
            value=body[field]
            challenge=request["body"]["review"]
            if (type(value) is not dict or set(value)!={"challenge","quote_digest","transaction_hash",
                    "fixture_only","finality_verified"} or value["challenge"]!=challenge["challenge"]
                    or value["quote_digest"]!=challenge["quote_digest"]
                    or type(value["transaction_hash"]) is not str or not HEX64.fullmatch(value["transaction_hash"])
                    or value["fixture_only"] is not True or value["finality_verified"] is not False):
                raise ValueError("Invalid fixture transfer receipt")
        return {"status":"ISOLATED_TRANSFER_REVIEW_ONLY","authenticated":True,
                field:dict(value),"wallet_operations_authorized":False}
    if action == "open_account_ui":
        if (type(body) is not dict or set(body) != {"protocol", "nonce", "view",
                "queued", "wallet_operations_authorized"}
                or body["protocol"] != PROTOCOL or body["nonce"] != request["body"]["nonce"]
                or body["view"] != request["body"].get("view") or body["queued"] is not True
                or body["wallet_operations_authorized"] is not False
                or type(mac) is not str or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac, _mac(key, "RESPONSE", body))):
            raise PermissionError("Invalid local account window acknowledgement")
        return {"status": "ACCOUNT_UI_QUEUED", "authenticated": True,
                "view": body["view"], "wallet_operations_authorized": False}
    if action=="transfer_quote":
        if (type(body) is not dict or set(body)!={"protocol","nonce","quote","wallet_operations_authorized"}
                or body["protocol"]!=PROTOCOL or body["nonce"]!=request["body"]["nonce"]
                or body["wallet_operations_authorized"] is not False
                or type(mac) is not str or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac,_mac(key,"RESPONSE",body))):
            raise PermissionError("Invalid transfer estimate authentication")
        return {"status":"TRANSFER_QUOTE_ONLY","authenticated":True,
                "quote":validate_transfer_quote(body["quote"],request["body"]["transfer"]),
                "wallet_operations_authorized":False}
    if request["body"].get("action")=="transfer_receipt":
        if (type(body) is not dict or set(body)!={"protocol","nonce","receipt","wallet_operations_authorized"}
                or body["protocol"]!=PROTOCOL or body["nonce"]!=request["body"]["nonce"]
                or body["wallet_operations_authorized"] is not False
                or type(mac) is not str or not HEX64.fullmatch(mac)
                or not hmac.compare_digest(mac,_mac(key,"RESPONSE",body))):
            raise PermissionError("Invalid transfer receipt authentication")
        return {"status":"TRANSFER_RECONCILIATION_ONLY","authenticated":True,
                "receipt":validate_transfer_receipt(body["receipt"],request["body"]["quote"]),
                "wallet_operations_authorized":False}
    fields={"protocol", "nonce", "health", "wallet_operations_authorized"}
    if (type(body) is not dict or set(body) not in (fields,fields|{"financial"})
            or body["protocol"] != PROTOCOL or body["nonce"] != request["body"]["nonce"]
            or body["wallet_operations_authorized"] is not False
            or not isinstance(mac, str) or not HEX64.fullmatch(mac)
            or not hmac.compare_digest(mac, _mac(key, "RESPONSE", body))):
        raise PermissionError("Invalid control response authentication.")
    health = validate_health(body["health"])
    result=dict(health, authenticated=True, wallet_operations_authorized=False)
    if "financial" in body:
        financial=validate_financial_snapshot(body["financial"])
        if (health["mode"]!="LOCAL_RELAY" or health["audit"]["status"]!="PASS"
                or financial["height"]!=health["audit"]["block_count"]):
            raise PermissionError("Untrusted financial snapshot")
        result["financial"]=financial
    return result


def secure_status(port: int = 39930, *, transfer=None, receipt_quote=None, account_view=None) -> dict:
    """No redirect, proxy, unauthenticated fallback, or transmission of the key."""
    connection = None
    try:
        key = load_session(port)
        request = make_request(key,transfer=transfer,receipt_quote=receipt_quote, account_view=account_view)
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
        connection.request("POST", PATH, body=_canonical(request),
                           headers={"Content-Type": "application/json", "Connection": "close"})
        response = connection.getresponse()
        if response.status != 200 or response.getheader("Content-Type", "").split(";")[0] != "application/json":
            raise PermissionError("Control request refused.")
        lengths = response.headers.get_all("Content-Length", [])
        if (response.headers.get_all("Transfer-Encoding", []) or len(lengths)!=1
                or not lengths[0].isascii() or not lengths[0].isdigit() or len(lengths[0])>5):
            raise ValueError("Invalid control response framing.")
        size = int(lengths[0])
        if not 0 < size <= MAX_BODY:
            raise ValueError("Control response too large.")
        data = response.read(size)
        if len(data) != size:
            raise ValueError("Incomplete control response.")
        return verify_response(key, request, decode(data))
    except (OSError, RuntimeError, ValueError, TypeError, KeyError, AttributeError,
            RecursionError, http.client.HTTPException):
        return {"status": "UNAVAILABLE", "code": "AUTHENTICATED_CONTROL_UNAVAILABLE",
                "authenticated": False, "activation_authorized": False,
                "wallet_operations_authorized": False}
    finally:
        if connection is not None:
            connection.close()
