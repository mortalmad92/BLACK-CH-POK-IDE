# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 bound callback connection lifetime and reject authorization after deadline.
"""Explicit Google desktop OAuth / encrypted backup transport.

Google login is never OWNER authorization. Old plaintext token caches are not
used or silently deleted; sign in again and revoke obsolete credentials.
No automatic replacement of a different remote vault is permitted.
"""
from __future__ import annotations

import base64
import hashlib
import hmac
import json
import re
import secrets
import socket
import threading
import time
import urllib.parse
import urllib.request
import webbrowser
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

_GAPI = "https://www." + "googleapis.com"
_GACC = "https://accounts." + "google.com"
_GOAUTH = "https://oauth2." + "googleapis.com"

DRIVE_UPLOAD_URL = f"{_GAPI}/upload/drive/v3/files"
DRIVE_FILES_URL = f"{_GAPI}/drive/v3/files"
USERINFO_URL = f"{_GAPI}/oauth2/v3/userinfo"
OAUTH_AUTH_URL = f"{_GACC}/o/oauth2/v2/auth"
OAUTH_TOKEN_URL = f"{_GOAUTH}/token"
SCOPES = f"openid email profile {_GAPI}/auth/drive.file"
VAULT_FILENAME = "blackchpok_owner_vault.enc"
DEFAULT_GOOGLE_CLIENT_ID = ""
_MAX_JSON = 65536
_MAX_VAULT = 8 * 1024 * 1024
_CLIENT = re.compile(r"[A-Za-z0-9_-]{1,200}\.apps\.googleusercontent\.com")
_FILE_ID = re.compile(r"[A-Za-z0-9_-]{1,256}")
_LOCK = threading.RLock()


def _oauth_cfg_path() -> Path:
    from .swarm_mesh import default_chain_dir
    return default_chain_dir(create=False) / "oauth_client.json"


def _token_cache_path() -> Path:
    """Legacy location, intentionally not read by this module."""
    return _oauth_cfg_path().with_name("gdrive_oauth.json")


def _client(value):
    if type(value) is not str or not _CLIENT.fullmatch(value):
        raise ValueError("Configure a Google Desktop OAuth client ID.")
    return value


def get_saved_client_id() -> str:
    from .skill_security import read_bounded_bytes
    path = _oauth_cfg_path()
    try:
        data = json.loads(read_bounded_bytes(path,path.parent,limit=4096))
        return _client(data["client_id"])
    except (OSError, ValueError, TypeError, KeyError, RecursionError):
        return ""


def save_client_id(client_id: str) -> None:
    from .config import write_text_atomic
    cid = _client(client_id.strip())
    write_text_atomic(_oauth_cfg_path(),json.dumps({"client_id":cid}))


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def _read(req, limit, timeout=15):
    # Fixed HTTPS endpoints; never forward credentials to a redirect target.
    opener=urllib.request.build_opener(_NoRedirect())
    with opener.open(req,timeout=timeout) as response:
        raw=response.read(limit+1)
    if not raw or len(raw)>limit:
        raise ValueError("Google response size invalid.")
    return raw


def _unique(pairs):
    result={}
    for key,value in pairs:
        if key in result:
            raise ValueError("Duplicate Google response field.")
        result[key]=value
    return result


def _json(req):
    data=json.loads(_read(req,_MAX_JSON),object_pairs_hook=_unique)
    if type(data) is not dict:
        raise ValueError("Invalid Google response.")
    return data


def _token(value):
    if type(value) is not str or not re.fullmatch(r"[\x21-\x7e]{1,4096}",value):
        raise ValueError("Invalid Google OAuth token.")
    return value


def _token_request(fields):
    req=urllib.request.Request(OAUTH_TOKEN_URL,
        data=urllib.parse.urlencode(fields).encode("ascii"),method="POST",
        headers={"Content-Type":"application/x-www-form-urlencoded"})
    data=_json(req)
    if str(data.get("token_type","")).lower()!="bearer":
        raise ValueError("Unsupported OAuth token type.")
    _token(data.get("access_token"))
    return data


def _account(cid):
    return "google-drive-refresh-v1:"+hashlib.sha256(cid.encode("ascii")).hexdigest()


def _remember_refresh(cid, refresh):
    from . import device_key_store as device
    backend=device._native_backend()
    refresh=_token(refresh)
    account=_account(cid)
    device._call(backend,"set_password",account,refresh)
    stored=device._call(backend,"get_password",account)
    if type(stored) is not str or not hmac.compare_digest(stored,refresh):
        raise PermissionError("Native OAuth credential storage not verified.")


def sign_in_with_google(custom_client_id: str = "") -> dict[str,str]:
    """Explicit browser sign-in using PKCE and a single-use callback state."""
    cid=_client((custom_client_id or get_saved_client_id()).strip())
    from . import device_key_store as device
    device._native_backend()  # no browser flow without secure storage
    verifier=secrets.token_urlsafe(48)
    challenge=base64.urlsafe_b64encode(hashlib.sha256(verifier.encode("ascii")).digest()).decode("ascii").rstrip("=")
    state=secrets.token_urlsafe(32)
    box={}
    deadline=time.monotonic()+120

    class Handler(BaseHTTPRequestHandler):
        def setup(self):
            self.request.settimeout(3)
            super().setup()

        def handle(self):
            # Socket idle timeout alone permits an endless slow request.
            # A separate absolute connection deadline closes the read side.
            def expire():
                try:
                    self.request.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
            timer=threading.Timer(max(0.01,min(3,deadline-time.monotonic())),expire)
            timer.daemon=True
            timer.start()
            try:
                super().handle()
            finally:
                timer.cancel()

        def do_GET(self):
            accepted=False
            try:
                if time.monotonic()>=deadline or box:
                    raise ValueError()
                target=urllib.parse.urlsplit(self.path)
                if len(self.path)>8192 or target.scheme or target.netloc or target.path!="/oauth/callback":
                    raise ValueError()
                query=urllib.parse.parse_qs(target.query,max_num_fields=16,strict_parsing=True)
                supplied=query.get("state",[])
                if len(supplied)!=1 or not hmac.compare_digest(supplied[0].encode("utf-8"),state.encode("ascii")):
                    raise ValueError()
                if "error" in query:
                    box["denied"]=True
                else:
                    codes=query.get("code",[])
                    if len(codes)!=1:
                        raise ValueError()
                    box["code"]=_token(codes[0])
                    accepted=True
            except (ValueError,UnicodeError):
                pass
            body=(b"Authorization response received. Return to BlackChpok IDE."
                  if accepted else b"Authorization not completed.")
            self.send_response(200 if accepted else 400)
            self.send_header("Content-Type","text/plain; charset=utf-8")
            self.send_header("Cache-Control","no-store")
            self.send_header("Content-Length",str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self,*args):
            pass

    with _LOCK, HTTPServer(("127.0.0.1",0),Handler) as server:
        redirect=f"http://127.0.0.1:{server.server_port}/oauth/callback"
        params=urllib.parse.urlencode({
            "client_id":cid,"redirect_uri":redirect,"response_type":"code",
            "scope":SCOPES,"code_challenge":challenge,"code_challenge_method":"S256",
            "access_type":"offline","prompt":"consent select_account","state":state})
        if not webbrowser.open(f"{OAUTH_AUTH_URL}?{params}"):
            raise RuntimeError("Google authorization browser unavailable.")
        deadline=time.monotonic()+120
        while not box and time.monotonic()<deadline:
            server.timeout=min(1,max(0.01,deadline-time.monotonic()))
            server.handle_request()
        if not box.get("code") or time.monotonic()>=deadline:
            raise RuntimeError("Google authorization denied or timed out.")
        tok=_token_request({"code":box["code"],"client_id":cid,
            "code_verifier":verifier,"redirect_uri":redirect,
            "grant_type":"authorization_code"})
        access=_token(tok["access_token"])
        refresh=_token(tok.get("refresh_token"))
        info=_json(urllib.request.Request(USERINFO_URL,
            headers={"Authorization":f"Bearer {access}"}))
        email=info.get("email")
        if type(email) is not str or not email or info.get("email_verified") is not True:
            raise PermissionError("Google account email not verified.")
        _remember_refresh(cid,refresh)
        save_client_id(cid)
        return {"access_token":access,"email":email}


def get_valid_access_token() -> str:
    from . import device_key_store as device
    with _LOCK:
        cid=_client(get_saved_client_id())
        backend=device._native_backend()
        refresh=_token(device._call(backend,"get_password",_account(cid)))
        tok=_token_request({"client_id":cid,"refresh_token":refresh,
                            "grant_type":"refresh_token"})
        if tok.get("refresh_token") is not None:
            _remember_refresh(cid,tok["refresh_token"])
        return _token(tok["access_token"])


def _find_vault_file_id(access_token: str) -> str:
    query=urllib.parse.urlencode({"q":f"name='{VAULT_FILENAME}' and trashed=false",
        "fields":"nextPageToken,files(id,name)","pageSize":100})
    data=_json(urllib.request.Request(f"{DRIVE_FILES_URL}?{query}",
        headers={"Authorization":f"Bearer {_token(access_token)}"}))
    files=data.get("files")
    if type(files) is not list or data.get("nextPageToken") or len(files)>1:
        raise PermissionError("Ambiguous Google Drive vault; resolve manually.")
    if not files:
        return ""
    item=files[0]
    if (type(item) is not dict or item.get("name")!=VAULT_FILENAME
            or type(item.get("id")) is not str or not _FILE_ID.fullmatch(item["id"])):
        raise ValueError("Invalid vault metadata.")
    return item["id"]


def _encrypted_blob(value, *, legacy=False):
    if type(value) is not str or not 0<len(value)<=_MAX_VAULT:
        raise ValueError("Invalid vault size.")
    envelope=json.loads(base64.b64decode(value,validate=True),object_pairs_hook=_unique)
    if type(envelope) is not dict or type(envelope.get("v")) is not int:
        raise ValueError("Expected encrypted vault envelope.")
    version=envelope["v"]
    fields={"v","salt","nonce","cipher"} if version==2 else {"v","salt","cipher","mac"}
    if (version not in ((1,2) if legacy else (2,)) or set(envelope)!=fields
            or len(base64.b64decode(envelope["salt"],validate=True))!=16):
        raise ValueError("Unsupported vault envelope.")
    cipher=base64.b64decode(envelope["cipher"],validate=True)
    if not cipher or (version==2 and (len(cipher)<16
            or len(base64.b64decode(envelope["nonce"],validate=True))!=12)):
        raise ValueError("Invalid encrypted vault payload.")
    if version==1 and (type(envelope["mac"]) is not str or not re.fullmatch(r"[0-9a-f]{64}",envelope["mac"])):
        raise ValueError("Invalid legacy vault envelope.")
    return value


def _download(token,fid):
    if not _FILE_ID.fullmatch(fid):
        raise ValueError("Invalid vault file ID.")
    req=urllib.request.Request(f"{DRIVE_FILES_URL}/{fid}?alt=media",
        headers={"Authorization":f"Bearer {_token(token)}"})
    return _encrypted_blob(_read(req,_MAX_VAULT,20).decode("ascii").strip(),legacy=True)


def upload_vault_to_google_drive(encrypted_blob: str) -> str:
    # Envelope structure is checked here; cryptographic identity validation
    # remains the caller's responsibility. Never replace a different backup.
    encrypted_blob=_encrypted_blob(encrypted_blob)
    with _LOCK:
        token=get_valid_access_token()
        existing=_find_vault_file_id(token)
        if existing:
            if not hmac.compare_digest(_download(token,existing),encrypted_blob):
                raise PermissionError("Remote vault differs; manual recovery required.")
            return existing
        boundary="BlackChpok-"+secrets.token_hex(24)
        meta=json.dumps({"name":VAULT_FILENAME,"mimeType":"text/plain"})
        multipart=(f"--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n"
                   f"--{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{encrypted_blob}\r\n"
                   f"--{boundary}--\r\n").encode("ascii")
        req=urllib.request.Request(f"{DRIVE_UPLOAD_URL}?uploadType=multipart",data=multipart,
            method="POST",headers={"Authorization":f"Bearer {token}",
                                   "Content-Type":f"multipart/related; boundary={boundary}"})
        fid=_json(req).get("id")
        if (type(fid) is not str or not _FILE_ID.fullmatch(fid)
                or _find_vault_file_id(token)!=fid
                or not hmac.compare_digest(_download(token,fid),encrypted_blob)):
            raise PermissionError("Remote vault publication unconfirmed.")
        return fid


def download_vault_from_google_drive() -> str:
    token=get_valid_access_token()
    fid=_find_vault_file_id(token)
    if not fid:
        raise FileNotFoundError("Encrypted vault not found on Google Drive.")
    return _download(token,fid)
