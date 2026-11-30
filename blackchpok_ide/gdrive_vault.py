"""One-Click Sign in with Google (OAuth 2.0 + PKCE) & Zero-Knowledge Google Drive Vault."""

from __future__ import annotations

import base64
import hashlib
import json
import secrets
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

# Desktop OAuth Client ID (PKCE public client; replace with your Google Cloud Desktop Client ID anytime)
DEFAULT_GOOGLE_CLIENT_ID = "://googleusercontent.com"



def _oauth_cfg_path() -> Path:
    p = Path.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "chain" / "oauth_client.json"
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


def get_saved_client_id() -> str:
    p = _oauth_cfg_path()
    if p.is_file():
        try:
            return str(json.loads(p.read_text(encoding="utf-8")).get("client_id") or "").strip()
        except Exception:
            pass
    return ""


def save_client_id(client_id: str) -> None:
    cid = str(client_id or "").strip()
    if cid:
        _oauth_cfg_path().write_text(json.dumps({"client_id": cid}, indent=2), encoding="utf-8")


def _token_cache_path() -> Path:
    p = Path.home() / "AppData" / "Roaming" / "BlackChpokIDE" / "chain" / "gdrive_oauth.json"
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


def sign_in_with_google(custom_client_id: str = "") -> dict[str, str]:
    """Opens standard Google Sign-In popup in browser using OAuth 2.0 PKCE (no secret required)."""
    cid = str(custom_client_id or get_saved_client_id()).strip()
    if not cid or ".apps.googleusercontent.com" not in cid:
        raise ValueError("Enter your Google Desktop OAuth Client ID (*.apps.googleusercontent.com) once to enable browser Google Sign-In.")
    save_client_id(cid)
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode("ascii")).digest()).decode("ascii").rstrip("=")
    code_box: dict[str, str] = {}

    class _Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            qs = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
            if "code" in qs:
                code_box["code"] = qs["code"]
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(
                b"<html><body style='background:#0a0e17;color:#e6edf7;font-family:sans-serif;text-align:center;padding-top:60px'>"
                b"<h2>&#x2705; Signed in to BlackChpok Wallet!</h2><p>You can close this window and return to BlackChpok IDE.</p></body></html>"
            )

        def log_message(self, *_args):
            pass

    srv = HTTPServer(("127.0.0.1", 0), _Handler)
    redirect_uri = f"http://127.0.0.1:{srv.server_address}"
    params = urllib.parse.urlencode({
        "client_id": cid, "redirect_uri": redirect_uri, "response_type": "code",
        "scope": SCOPES, "code_challenge": challenge, "code_challenge_method": "S256",
        "access_type": "offline", "prompt": "select_account",
    })
    webbrowser.open(f"{OAUTH_AUTH_URL}?{params}")
    srv.timeout = 120
    srv.handle_request()
    srv.server_close()

    code = code_box.get("code", "")
    if not code:
        raise RuntimeError("Google Sign-In window closed or timed out.")

    body = urllib.parse.urlencode({
        "code": code, "client_id": cid, "code_verifier": verifier,
        "redirect_uri": redirect_uri, "grant_type": "authorization_code",
    }).encode("utf-8")
    with urllib.request.urlopen(urllib.request.Request(OAUTH_TOKEN_URL, data=body, method="POST"), timeout=15) as resp:
        tok = json.loads(resp.read().decode("utf-8"))

    email = ""
    try:
        req_u = urllib.request.Request(USERINFO_URL, headers={"Authorization": f"Bearer {tok['access_token']}"})
        with urllib.request.urlopen(req_u, timeout=10) as ru:
            uinfo = json.loads(ru.read().decode("utf-8"))
            email = str(uinfo.get("email") or "")
    except Exception:
        pass

    tok["client_id"], tok["email"] = cid, email
    _token_cache_path().write_text(json.dumps(tok, indent=2), encoding="utf-8")
    return {"access_token": str(tok["access_token"]), "email": email}


def get_valid_access_token() -> str:
    tp = _token_cache_path()
    if not tp.is_file():
        raise RuntimeError("Click 'Sign in with Google' first.")
    tok = json.loads(tp.read_text(encoding="utf-8"))
    if tok.get("refresh_token") and tok.get("client_id"):
        body = urllib.parse.urlencode({
            "client_id": tok["client_id"], "refresh_token": tok["refresh_token"], "grant_type": "refresh_token",
        }).encode("utf-8")
        try:
            with urllib.request.urlopen(urllib.request.Request(OAUTH_TOKEN_URL, data=body, method="POST"), timeout=15) as resp:
                tok["access_token"] = json.loads(resp.read().decode("utf-8"))["access_token"]
            tp.write_text(json.dumps(tok, indent=2), encoding="utf-8")
        except Exception:
            pass
    return str(tok["access_token"])


def _find_vault_file_id(access_token: str) -> str:
    q = urllib.parse.quote(f"name='{VAULT_FILENAME}' and trashed=false")
    req = urllib.request.Request(f"{DRIVE_FILES_URL}?q={q}&fields=files(id,name)", headers={"Authorization": f"Bearer {access_token}"})
    with urllib.request.urlopen(req, timeout=15) as resp:
        files = json.loads(resp.read().decode("utf-8")).get("files", [])
    return str(files["id"]) if files else ""


def upload_vault_to_google_drive(encrypted_blob: str) -> str:
    token = get_valid_access_token()
    existing_id = _find_vault_file_id(token)
    boundary = "===BlackChpokVaultBoundary==="
    meta = json.dumps({"name": VAULT_FILENAME, "mimeType": "text/plain"})
    nl = "\r\n"
    multipart = (
        f"--{boundary}{nl}Content-Type: application/json; charset=UTF-8{nl}{nl}{meta}{nl}"
        f"--{boundary}{nl}Content-Type: text/plain; charset=UTF-8{nl}{nl}{encrypted_blob}{nl}"
        f"--{boundary}--"
    ).encode("utf-8")
    url = f"{DRIVE_UPLOAD_URL}/{existing_id}?uploadType=multipart" if existing_id else f"{DRIVE_UPLOAD_URL}?uploadType=multipart"
    req = urllib.request.Request(
        url, data=multipart, method="PATCH" if existing_id else "POST",
        headers={"Authorization": f"Bearer {token}", "Content-Type": f"multipart/related; boundary={boundary}"},
    )
    with urllib.request.urlopen(req, timeout=20) as resp:
        return str(json.loads(resp.read().decode("utf-8")).get("id") or existing_id)


def download_vault_from_google_drive() -> str:
    token = get_valid_access_token()
    fid = _find_vault_file_id(token)
    if not fid:
        raise FileNotFoundError(f"'{VAULT_FILENAME}' not found on Google Drive.")
    req = urllib.request.Request(f"{DRIVE_FILES_URL}/{fid}?alt=media", headers={"Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(req, timeout=20) as resp:
        return resp.read().decode("utf-8").strip()
