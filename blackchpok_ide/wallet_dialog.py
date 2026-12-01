"""Clean 2026 Personal Account & CHPOK Wallet Cabinet with Live Google Drive Sync."""

from __future__ import annotations

import json
import threading
from pathlib import Path
import os
import tkinter as tk
from tkinter import messagebox, ttk
from . import i18n, swarm_mesh, theme



_CAB_TR = {
    "Publish Swarm Seed to GitHub": "\u041e\u043f\u0443\u0431\u043b\u0456\u043a\u0443\u0432\u0430\u0442\u0438 \u0432\u0443\u0437\u043b\u0438 \u043d\u0430 GitHub",
    "Save & Broadcast to Network": "\u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0442\u0430 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u0442\u0438 \u0432 \u043c\u0435\u0440\u0435\u0436\u0443",
    "Reward / 1k tok:": "\u0412\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 / 1k \u0442\u043e\u043a.:",
    "Token Burn %:": "\u0421\u043f\u0430\u043b\u044e\u0432\u0430\u043d\u043d\u044f \u0442\u043e\u043a\u0435\u043d\u0456\u0432 %:",
    "Owner Treasury %:": "\u0421\u043a\u0430\u0440\u0431\u043d\u0438\u0446\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430 %:",
    "Worker GPU %:": "\u0427\u0430\u0441\u0442\u043a\u0430 GPU \u0432\u043e\u0440\u043a\u0435\u0440\u0430 %:",
    "BlackChpok Wallet": "\u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c BlackChpok",
    "Automatic Key Sync & Sovereign Login via Google Drive": "\u0410\u0432\u0442\u043e\u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u0430\u0446\u0456\u044f \u043a\u043b\u044e\u0447\u0456\u0432 \u0442\u0430 \u0432\u0445\u0456\u0434 \u0447\u0435\u0440\u0435\u0437 Google Drive",
    "Sign in with Google Drive": "\u0423\u0432\u0456\u0439\u0442\u0438 \u0447\u0435\u0440\u0435\u0437 Google Drive",
    "Google Drive Synced (Live)": "Google Drive \u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u043e\u0432\u0430\u043d\u043e (Live)",
    "Google Drive Offline": "Google Drive \u043d\u0435 \u0432 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Sign in to Google Drive on your PC first so your keys can sync automatically.": "\u0421\u043f\u043e\u0447\u0430\u0442\u043a\u0443 \u0443\u0432\u0456\u0439\u0434\u0456\u0442\u044c \u0443 Google Drive \u043d\u0430 \u041f\u041a, \u0449\u043e\u0431 \u0432\u0430\u0448\u0456 \u043a\u043b\u044e\u0447\u0456 \u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u0443\u0432\u0430\u043b\u0438\u0441\u044f \u0430\u0432\u0442\u043e\u043c\u0430\u0442\u0438\u0447\u043d\u043e.",
    "Wallet & Key": "\u0413\u0430\u043c\u0430\u043d\u0435\u0446\u044c \u0456 \u043a\u043b\u044e\u0447",
    "GPU Swarm Network": "GPU-\u043c\u0435\u0440\u0435\u0436\u0430 Swarm",
    "Owner Governance": "\u041a\u0435\u0440\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430",
    "Your Wallet Address:": "\u0410\u0434\u0440\u0435\u0441\u0430 \u0432\u0430\u0448\u043e\u0433\u043e \u0433\u0430\u043c\u0430\u043d\u0446\u044f:",
    "Copy": "\u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438",
    "Key Folder": "\u0422\u0435\u043a\u0430 \u043a\u043b\u044e\u0447\u0456\u0432",
    "Send CHPOK Tokens:": "\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 \u0442\u043e\u043a\u0435\u043d\u0438 CHPOK:",
    "Amount (CHPOK):": "\u0421\u0443\u043c\u0430 (CHPOK):",
    "Send CHPOK": "\u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 CHPOK",
    "Connect Peer (IP:Port):": "\u041f\u0456\u0434\u043a\u043b\u044e\u0447\u0438\u0442\u0438 \u043f\u0456\u0440 (IP:\u041f\u043e\u0440\u0442):",
    "Connect": "\u041f\u0456\u0434\u043a\u043b\u044e\u0447\u0438\u0442\u0438",
    "Save Percentages": "\u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0432\u0456\u0434\u0441\u043e\u0442\u043a\u0438",
    "Mint To:": "\u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 \u043d\u0430:",
        "Explorer": "\u041e\u0433\u043b\u044f\u0434\u0430\u0447 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Network Rate:": "\u0421\u0442\u0430\u0432\u043a\u0430 \u043c\u0435\u0440\u0435\u0436\u0456:",
    "Search hash / block / type:": "\u041f\u043e\u0448\u0443\u043a (\u0445\u0435\u0448 / \u0431\u043b\u043e\u043a / \u0442\u0438\u043f):",
    "Operation": "\u041e\u043f\u0435\u0440\u0430\u0446\u0456\u044f",
    "Details / Reason": "\u0414\u0435\u0442\u0430\u043b\u0456 / \u041f\u0440\u0438\u0447\u0438\u043d\u0430",
    "Amount CHPOK": "\u0421\u0443\u043c\u0430 CHPOK",
    "Block SHA-256 Hash": "SHA-256 \u0425\u0435\u0448 \u0431\u043b\u043e\u043a\u0443",
    "GPU Reward": "\u0412\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 GPU",
    "Owner Mint": "\u041a\u0430\u0440\u0431\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430",
    "Genesis Reserve": "Genesis-\u0440\u0435\u0437\u0435\u0440\u0432",
    "P2P Transfer": "P2P-\u043f\u0435\u0440\u0435\u043a\u0430\u0437",
    "Initial network reserve": "\u041f\u043e\u0447\u0430\u0442\u043a\u043e\u0432\u0438\u0439 \u0440\u0435\u0437\u0435\u0440\u0432 \u043c\u0435\u0440\u0435\u0436\u0456",
    "Mint CHPOK": "\u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 CHPOK",
}


def _t(en_text: str) -> str:
    cur_lang = getattr(i18n, "_CURRENT_LANG", None) or (i18n.get_lang() if hasattr(i18n, "get_lang") else "uk")
    if str(cur_lang).lower().startswith("uk"):
        for en, uk in _CAB_TR.items():
            if en in en_text:
                en_text = en_text.replace(en, uk)
    return en_text


class WalletCabinetDialog(tk.Toplevel):
    def __init__(self, master: tk.Misc, node: swarm_mesh.GlobalNeuroMeshNode | None = None) -> None:
        super().__init__(master)
        self.node = node or swarm_mesh.GlobalNeuroMeshNode()
        self.title("BlackChpok 3.0.0  CHPOK Wallet & Account")
        self.configure(bg=theme.BG)
        self.minsize(680, 520)
        self.resizable(True, True)
        self._alive = True
        self._state_file = self.node.chain.wallet_path.with_name("wallet_window_state.json")
        self._restore_window_geometry()
        self.protocol("WM_DELETE_WINDOW", self._on_close)
        self.bind("<Escape>", lambda _e: self._on_close())
        self.bind("<F11>", self._toggle_maximize)
        self.bind("<Configure>", self._on_window_configure)
        try:
            theme.apply_modern_ttk_2026(self)
        except Exception:
            pass
        chain_dir = self.node.chain.wallet_path.parent
        self.node.chain.ensure_user_identity_key()
        swarm_mesh.sync_keys_with_desktop_gdrive(chain_dir)
        self._build()

    def _restore_window_geometry(self) -> None:
        default_geom = "840x620"
        if self._state_file.is_file():
            try:
                st = json.loads(self._state_file.read_text(encoding="utf-8"))
                geom = str(st.get("geometry") or default_geom)
                self.geometry(geom)
                if st.get("zoomed"):
                    self.after(50, lambda: self.state("zoomed"))
                return
            except Exception:
                pass
        self.geometry(default_geom)

    def _save_window_geometry(self) -> None:
        try:
            is_zoomed = (self.state() == "zoomed")
            data = {"zoomed": is_zoomed}
            if not is_zoomed:
                data["geometry"] = self.geometry()
            elif self._state_file.is_file():
                prev = json.loads(self._state_file.read_text(encoding="utf-8"))
                data["geometry"] = prev.get("geometry", "840x620")
            else:
                data["geometry"] = "780x600"
            self._state_file.write_text(json.dumps(data, indent=2), encoding="utf-8")
        except Exception:
            pass

    def _on_window_configure(self, event: tk.Event) -> None:
        if event.widget is self and getattr(self, "_alive", False):
            if getattr(self, "_save_job", None) is not None:
                try:
                    self.after_cancel(self._save_job)
                except Exception:
                    pass
            self._save_job = self.after(400, self._save_window_geometry)

    def _toggle_maximize(self, _ev=None) -> None:
        try:
            self.state("normal" if self.state() == "zoomed" else "zoomed")
            self._save_window_geometry()
        except Exception:
            pass

    def _on_close(self) -> None:
        self._save_window_geometry()
        self._alive = False
        self.destroy()

    # ?????????? ?? ????? ???????? v3.0
    def _publish_seed_to_gh(self, status_lbl: Any = None) -> None:
        """Runs zero-IP Mainline DHT (BEP-5) discovery & ephemeral RAM announce without touching GitHub."""
        def _run_dht() -> None:
            p2p = getattr(self.master, "swarm_p2p", None)
            port = int(getattr(p2p, "port", 38901))
            res = dht_discovery.MainlineDhtClient(service_port=port).discover_and_announce(timeout=2.5, max_hops=2)
            cnt = int(res.get("dht_nodes_responded", 0))
            peers = res.get("peers") or []
            if p2p is not None and peers:
                import time as _tm
                for purl in peers:
                    if purl != getattr(p2p, "public_url", ""):
                        p2p.peers[purl] = {"url": purl, "last_seen": _tm.time(), "source": "mainline_dht"}
                p2p._save_peers()
            msg = f"Mainline DHT (Zero-IP): {cnt} ?????? Kademlia ?????????  ???????? {len(peers)} ????? BlackChpok Chain"
            def _ui() -> None:
                if status_lbl is not None:
                    try:
                        status_lbl.configure(text=msg)
                    except Exception:
                        pass
                messagebox.showinfo("BlackChpok Chain  Mainline DHT (BEP-5)", msg, parent=self)
            self.after(0, _ui)
        threading.Thread(target=_run_dht, daemon=True).start()

    def _refresh_live_views(self, force: bool = False) -> None:
        try:
            st = self.node.status_dict()
            p_net = st["params"]
            if hasattr(self, "bal_lbl"):
                self.bal_lbl.configure(text=f"{st['balance_chpok']:.4f} CHPOK")
            if hasattr(self, "rate_badge"):
                self.rate_badge.configure(text=f"{_t('Network Rate:')} {p_net['reward_per_1k_tokens']:.2f} CHPOK / 1k tok  (GPU: {p_net['worker_share_pct']:.1f}%)")
            if hasattr(self, "exp_tree"):
                q = self.exp_search_v.get().strip().lower() if hasattr(self, "exp_search_v") else ""
                scope = self.exp_scope_v.get() if hasattr(self, "exp_scope_v") else "mine"
                my_addrs = {self.node.chain.address}
                if self.node.chain.is_owner():
                    my_addrs.add(swarm_mesh.OWNER_TREASURY_ADDRESS)
                blocks = self.node.chain.blocks
                cache_sig = (len(blocks), q, scope, self.node.chain.address)
                if force or getattr(self, "_last_exp_sig", None) != cache_sig:
                    self._last_exp_sig = cache_sig
                    for item in self.exp_tree.get_children():
                        self.exp_tree.delete(item)
                    in_sum, out_sum, shown_cnt = 0.0, 0.0, 0
                    for b in reversed(blocks[-300:]):
                        is_mine = (b.sender in my_addrs) or (b.recipient in my_addrs)
                        if scope == "mine" and not is_mine:
                            continue
                        sig_s = str(getattr(b, "signature", "") or "")
                        sig_tag = "Ed25519" if sig_s.startswith("ed25519:") else ("OwnerKey" if sig_s.startswith("owner_") else "Genesis")
                        if b.sender == "COINBASE_POI":
                            op_lbl = f"⛏ {_t('GPU Reward')} [{sig_tag}]"
                            rsn = f"{b.tokens_computed} tok ({b.gpu_fingerprint[:8]}) -> {b.recipient[:12]}.."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.sender == "OWNER_MINT":
                            op_lbl = f"👑 {_t('Owner Mint')} [{sig_tag}]"
                            rsn = f"-> {b.recipient[:18]}..."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.sender == "GENESIS":
                            op_lbl = f"🌐 {_t('Genesis Reserve')}"
                            rsn = _t("Initial network reserve")
                            amt_s = f"+{b.amount_chpok:.4f}"
                            if b.recipient in my_addrs:
                                in_sum += float(b.amount_chpok)
                        elif b.sender in my_addrs:
                            op_lbl = f"⬆ {_t('Sent')} [{sig_tag}]"
                            rsn = f"-> {b.recipient[:18]}.."
                            amt_s = f"-{b.amount_chpok:.4f}"
                            out_sum += float(b.amount_chpok)
                        elif b.recipient in my_addrs:
                            op_lbl = f"⬇ {_t('Received')} [{sig_tag}]"
                            rsn = f"від {b.sender[:18]}.."
                            amt_s = f"+{b.amount_chpok:.4f}"
                            in_sum += float(b.amount_chpok)
                        else:
                            op_lbl = f"⇄ {_t('P2P Transfer')} [{sig_tag}]"
                            rsn = f"{b.sender[:10]}.. -> {b.recipient[:10]}.."
                            amt_s = f"{b.amount_chpok:.4f}"
                        if q and q not in f"{b.index} {op_lbl} {rsn} {amt_s} {b.sender} {b.recipient} {b.block_hash}".lower():
                            continue
                        shown_cnt += 1
                        self.exp_tree.insert("", "end", values=(b.index, op_lbl, rsn, amt_s, b.block_hash))
                    if hasattr(self, "exp_summary_lbl"):
                        self.exp_summary_lbl.configure(
                            text=f"Показано: {shown_cnt}  |  Вхід/Майнінг: +{in_sum:.4f} $CHPOK  |  Вихід: -{out_sum:.4f} $CHPOK"
                        )
        except Exception:
            pass

    def _poll_gdrive_live(self) -> None:
        if not getattr(self, "_alive", False):
            return
        try:
            synced_path = swarm_mesh.sync_keys_with_desktop_gdrive(self.node.chain.wallet_path.parent)
            if synced_path:
                self.gd_badge.configure(text="\u25cf Google Drive Synced (Live)", fg="#34D399")
            else:
                self.gd_badge.configure(text="\u25cb Google Drive Offline", fg="#FBBF24")
            self._refresh_live_views()
        except Exception:
            pass
        if self._alive:
            self.after(2000, self._poll_gdrive_live)

    def _build(self) -> None:
        st = self.node.status_dict()
        chain_dir = self.node.chain.wallet_path.parent
        p_net = st["params"]

        hero = tk.Frame(self, bg=theme.BG_ELEVATED, highlightthickness=1, highlightbackground=theme.ACCENT)
        hero.pack(fill="x", padx=16, pady=(12, 8))

        left_h = tk.Frame(hero, bg=theme.BG_ELEVATED)
        left_h.pack(side="left", padx=14, pady=8)
        title_txt = "\u25c8 " + _t("BlackChpok Account") + ("  [\U0001f451 OWNER]" if st["is_owner"] else "")
        tk.Label(left_h, text=title_txt, bg=theme.BG_ELEVATED, fg=theme.FG_BRIGHT, font=theme.font(12, "bold")).pack(anchor="w")
        self.gd_badge = tk.Label(left_h, text="\u25cf Checking Google Drive...", bg=theme.BG_ELEVATED, fg=theme.FG_DIM, font=theme.font(8, "bold"))
        self.gd_badge.pack(anchor="w", pady=(2, 0))
        rate_str = f"{_t('Network Rate:')} {p_net['reward_per_1k_tokens']:.2f} CHPOK / 1k tok  (GPU: {p_net['worker_share_pct']:.1f}%)"
        self.rate_badge = tk.Label(left_h, text=rate_str, bg=theme.BG_ELEVATED, fg=theme.ACCENT, font=theme.font(8))
        self.rate_badge.pack(anchor="w", pady=(2, 0))

        self.bal_lbl = tk.Label(hero, text=f"{st['balance_chpok']:.4f} CHPOK", bg=theme.ACCENT_SOFT, fg=theme.ACCENT, font=theme.font(12, "bold"), padx=14, pady=6)
        self.bal_lbl.pack(side="right", padx=14, pady=10)

        nb = ttk.Notebook(self)
        nb.pack(fill="both", expand=True, padx=16, pady=(2, 12))
        for _idx in range(1, 5):
            self.bind(f"<Control-Key-{_idx}>", lambda _e, i=_idx - 1: nb.select(i) if i < nb.index("end") else None)
        t_wal = tk.Frame(nb, bg=theme.BG)
        t_exp = tk.Frame(nb, bg=theme.BG)
        t_gpu = tk.Frame(nb, bg=theme.BG)
        nb.add(t_wal, text="   " + _t("Wallet & Key") + "   ")
        nb.add(t_exp, text="   \U0001f50d " + _t("Explorer") + "   ")
        nb.add(t_gpu, text="   " + _t("GPU Swarm Network") + "   ")

        #  Tab 1: Wallet & Real P2P Transfers (Modern 2-Column Web3 Layout)
        t_wal.configure(bg="#0b1120")
        w_cols = tk.Frame(t_wal, bg="#0b1120")
        w_cols.pack(fill="both", expand=True, padx=14, pady=12)
        w_cols.columnconfigure(0, weight=1, uniform="wcol")
        w_cols.columnconfigure(1, weight=1, uniform="wcol")

        # ???? ??????: ??? Ed25519 ????????
        c_addr = tk.Frame(w_cols, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
        c_addr.grid(row=0, column=0, sticky="nsew", padx=5)
        tk.Frame(c_addr, bg="#38bdf8", height=3).pack(fill="x")
        tk.Label(c_addr, text="\u26bf \u041c\u0456\u0439 Ed25519 \u0433\u0430\u043c\u0430\u043d\u0435\u0446\u044c BlackChpok Chain", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 4))
        tk.Label(c_addr, text="\u041f\u0443\u0431\u043b\u0456\u0447\u043d\u0430 \u0430\u0434\u0440\u0435\u0441\u0430 \u0434\u043b\u044f \u043e\u0442\u0440\u0438\u043c\u0430\u043d\u043d\u044f $CHPOK \u0442\u0430 P2P-\u0432\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434:", bg="#111827", fg="#94a3b8", font=("Segoe UI", 8)).pack(anchor="w", padx=14, pady=(0, 8))

        addr_box = tk.Frame(c_addr, bg="#0f172a", highlightbackground="#1e293b", highlightthickness=1)
        addr_box.pack(fill="x", padx=14, pady=(0, 10))
        tk.Entry(addr_box, textvariable=tk.StringVar(value=st["wallet"]), state="readonly", readonlybackground="#0f172a", fg="#38bdf8", bd=0, font=("Consolas", 9, "bold")).pack(fill="x", padx=10, pady=8)

        btn_w_row = tk.Frame(c_addr, bg="#111827")
        btn_w_row.pack(fill="x", padx=14, pady=(0, 12))
        tk.Button(
            btn_w_row, text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 \u0430\u0434\u0440\u0435\u0441\u0443",
            command=lambda: (self.clipboard_clear(), self.clipboard_append(st["wallet"]), messagebox.showinfo("BlackChpok Chain", "\u0410\u0434\u0440\u0435\u0441\u0443 \u0433\u0430\u043c\u0430\u043d\u0446\u044f \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e.", parent=self)),
            bg="#1e293b", fg="#38bdf8", activebackground="#334155", font=("Segoe UI", 9, "bold"), relief="flat", padx=12, pady=7, cursor="hand2",
        ).pack(side="left", fill="x", expand=True, padx=(0, 5))
        tk.Button(
            btn_w_row, text="\u25a3 \u0422\u0435\u043a\u0430 \u043a\u043b\u044e\u0447\u0456\u0432",
            command=lambda: os.startfile(str(chain_dir)),
            bg="#1e293b", fg="#cbd5e1", activebackground="#334155", font=("Segoe UI", 9, "bold"), relief="flat", padx=12, pady=7, cursor="hand2",
        ).pack(side="left", fill="x", expand=True, padx=(5, 0))

        tk.Frame(c_addr, bg="#1f2937", height=1).pack(fill="x", padx=14, pady=4)
        sec_badge = tk.Frame(c_addr, bg="#0f172a", highlightbackground="#1e293b", highlightthickness=1)
        sec_badge.pack(fill="x", padx=14, pady=(8, 14))
        tk.Label(sec_badge, text="\u2713 \u041a\u0440\u0438\u043f\u0442\u043e\u0433\u0440\u0430\u0444\u0456\u044f: Ed25519 + SHA-256 Ledger\n\u2713 \u041f\u0440\u0438\u0432\u0430\u0442\u043d\u0456\u0441\u0442\u044c: Mainline DHT (Zero-IP)\n\u2713 \u0417\u0430\u0445\u0438\u0441\u0442: Anti-Replay, Double-Spend & 21M Hard Cap", bg="#0f172a", fg="#10b981", font=("Segoe UI", 8), justify="left", padx=10, pady=8).pack(anchor="w")

        # ????? ??????: ??????? ??????? CHPOK
        c_tx = tk.Frame(w_cols, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
        c_tx.grid(row=0, column=1, sticky="nsew", padx=5)
        tk.Frame(c_tx, bg="#10b981", height=3).pack(fill="x")
        tk.Label(c_tx, text="\u21c4 \u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 \u0442\u043e\u043a\u0435\u043d\u0438 $CHPOK (P2P)", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 6))

        r_peers_sel = tk.Frame(c_tx, bg="#111827")
        r_peers_sel.pack(fill="x", padx=14, pady=(0, 6))
        tk.Label(r_peers_sel, text="\u0412\u0443\u0437\u043e\u043b \u043e\u043d\u043b\u0430\u0439\u043d:", bg="#111827", fg="#94a3b8", font=("Segoe UI", 8)).pack(side="left")
        rcp_v, amt_v = tk.StringVar(), tk.StringVar(value="1.0")
        peer_combo = ttk.Combobox(r_peers_sel, state="readonly", width=28)
        peer_combo.pack(side="left", fill="x", expand=True, padx=6)

        def _refresh_online_peers():
            import json as _js, urllib.request as _ur
            p2p = getattr(self.master, "swarm_p2p", None)
            opts = []
            if p2p is not None:
                for purl in list(getattr(p2p, "peers", {}).keys()):
                    try:
                        with _ur.urlopen(_ur.Request(f"{purl}/swarm/status"), timeout=2) as resp:
                            sd = _js.loads(resp.read().decode("utf-8"))
                            w_addr = sd.get("wallet") or ""
                            if w_addr:
                                opts.append(f"{w_addr} ({purl})")
                    except Exception:
                        pass
            peer_combo["values"] = opts if opts else ["\u041d\u0435\u043c\u0430\u0454 \u0456\u043d\u0448\u0438х \u043e\u043d\u043b\u0430\u0439\u043d-\u0432\u0443\u0437\u043b\u0456\u0432"]

        def _on_peer_pick(_ev=None):
            val = peer_combo.get()
            if val.startswith("chpok1"):
                rcp_v.set(val.split(" ", 1))

        peer_combo.bind("<<ComboboxSelected>>", _on_peer_pick)
        tk.Button(r_peers_sel, text="\u21bb", command=_refresh_online_peers, bg="#1e293b", fg="#38bdf8", relief="flat", font=("Segoe UI", 9, "bold"), padx=8, pady=2, cursor="hand2").pack(side="left")
        _refresh_online_peers()

        r_rcp_in = tk.Frame(c_tx, bg="#111827")
        r_rcp_in.pack(fill="x", padx=14, pady=(2, 2))
        tk.Label(r_rcp_in, text="\u0410\u0434\u0440\u0435\u0441\u0430 \u043e\u0442\u0440\u0438\u043c\u0443\u0432\u0430\u0447\u0430 (chpok1...):", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 8)).pack(side="left")
        tk.Button(r_rcp_in, text="\u0412\u0441\u0442\u0430\u0432\u0438\u0442\u0438", command=lambda: rcp_v.set(self.clipboard_get().strip()), bg="#1e293b", fg="#cbd5e1", relief="flat", font=("Segoe UI", 8), padx=8, pady=1, cursor="hand2").pack(side="right")

        tk.Entry(c_tx, textvariable=rcp_v, bg="#0f172a", fg="#f8fafc", insertbackground="#38bdf8", font=("Consolas", 9, "bold"), relief="flat", highlightbackground="#334155", highlightthickness=1).pack(fill="x", padx=14, pady=(2, 8), ipady=5)

        r_tx = tk.Frame(c_tx, bg="#111827")
        r_tx.pack(fill="x", padx=14, pady=(0, 8))
        tk.Label(r_tx, text="\u0421\u0443\u043c\u0430:", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9)).pack(side="left")
        tk.Entry(r_tx, textvariable=amt_v, width=11, bg="#0f172a", fg="#f8fafc", insertbackground="#38bdf8", font=("Consolas", 10, "bold"), relief="flat", highlightbackground="#334155", highlightthickness=1).pack(side="left", padx=8, ipady=3)
        for _q in ("10", "50", "100", "500"):
            tk.Button(r_tx, text=_q, command=lambda v=_q: amt_v.set(v), bg="#1e293b", fg="#cbd5e1", relief="flat", font=("Consolas", 8, "bold"), padx=7, pady=3, cursor="hand2").pack(side="left", padx=2)

        def _send():
            try:
                blk = self.node.chain.transfer(recipient=rcp_v.get(), amount=float(amt_v.get()))
                p2p = getattr(self.master, "swarm_p2p", None)
                sent_n = p2p.broadcast_block(blk) if p2p is not None else 0
                self._refresh_live_views()
                messagebox.showinfo("BlackChpok Chain", f"\u0411\u043b\u043e\u043a #{blk.index} \u043f\u0456\u0434\u043f\u0438\u0441\u0430\u043d\u043e \u0442\u0430 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u043d\u043e {sent_n} \u0432\u0443\u0437\u043b\u0430\u043c!\nSHA-256: {blk.block_hash}", parent=self)
            except Exception as exc:
                messagebox.showerror("BlackChpok Chain", str(exc), parent=self)

        tk.Button(c_tx, text="\u27a4 \u041d\u0430\u0434\u0456\u0441\u043b\u0430\u0442\u0438 $CHPOK", command=_send, bg="#059669", fg="#ffffff", activebackground="#047857", font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2").pack(fill="x", padx=14, pady=(6, 14))

        #  Tab Explorer: Real-Time Blockchain Explorer (Modern Web3 Cards + Table)
        t_exp.configure(bg="#0b1120")
        exp_kpi = tk.Frame(t_exp, bg="#0b1120")
        exp_kpi.pack(fill="x", padx=14, pady=(12, 8))
        for _ci in range(3):
            exp_kpi.columnconfigure(_ci, weight=1, uniform="ekpi")

        def _exp_card(col: int, title: str, val: str, accent: str) -> None:
            c = tk.Frame(exp_kpi, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
            c.grid(row=0, column=col, sticky="nsew", padx=5)
            tk.Frame(c, bg=accent, height=3).pack(fill="x")
            tk.Label(c, text=title, bg="#111827", fg="#94a3b8", font=("Segoe UI", 8, "bold")).pack(anchor="w", padx=10, pady=(6, 1))
            tk.Label(c, text=val, bg="#111827", fg="#f8fafc", font=("Segoe UI", 11, "bold")).pack(anchor="w", padx=10, pady=(0, 7))

        _exp_card(0, "LEDGER HEIGHT", f"{len(self.node.chain.blocks)} \u0431\u043b\u043e\u043a\u0456\u0432", "#38bdf8")
        _exp_card(1, "TOTAL MINTED SUPPLY", f"{self.node.chain.total_minted_supply():,.2f} / 21M $CHPOK", "#10b981")
        _exp_card(2, "CONSENSUS & HASHING", "Ed25519 + SHA-256", "#a78bfa")

        c_exp = tk.Frame(t_exp, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
        c_exp.pack(fill="both", expand=True, padx=19, pady=(0, 12))

        r_srch = tk.Frame(c_exp, bg="#111827")
        r_srch.pack(fill="x", padx=12, pady=(10, 8))
        tk.Label(r_srch, text="\U0001f50d \u041f\u043e\u0448\u0443\u043a (\u0445\u0435\u0448 / \u0431\u043b\u043e\u043a / \u0442\u0438\u043f):", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9, "bold")).pack(side="left")
        self.exp_scope_v = tk.StringVar(value="mine")
        tk.Radiobutton(r_srch, text="👤 Мої транзакції", variable=self.exp_scope_v, value="mine", command=lambda: self._refresh_live_views(force=True), bg="#111827", fg="#38bdf8", selectcolor="#0f172a", activebackground="#111827", activeforeground="#38bdf8", font=("Segoe UI", 9, "bold")).pack(side="left", padx=(0, 8))
        tk.Radiobutton(r_srch, text="🌐 Всі блоки", variable=self.exp_scope_v, value="all", command=lambda: self._refresh_live_views(force=True), bg="#111827", fg="#94a3b8", selectcolor="#0f172a", activebackground="#111827", activeforeground="#e2e8f0", font=("Segoe UI", 9)).pack(side="left", padx=(0, 12))
        self.exp_search_v = tk.StringVar()
        srch_ent = tk.Entry(r_srch, textvariable=self.exp_search_v, bg="#0f172a", fg="#f8fafc", insertbackground="#38bdf8", font=("Consolas", 9), relief="flat", highlightbackground="#334155", highlightthickness=1)
        srch_ent.pack(side="left", fill="x", expand=True, padx=(8, 6), ipady=4)
        tk.Button(r_srch, text="\u2715", command=lambda: (self.exp_search_v.set(""), self._refresh_live_views(force=True)), bg="#1e293b", fg="#94a3b8", relief="flat", padx=8, pady=2, cursor="hand2").pack(side="left")
        self.exp_search_v.trace_add("write", lambda *_a: self._refresh_live_views(force=True))

        tree_wrap = tk.Frame(c_exp, bg="#111827")
        tree_wrap.pack(fill="both", expand=True, padx=12, pady=(0, 6))

        cols = ("idx", "type", "reason", "amount", "hash")
        self.exp_tree = ttk.Treeview(tree_wrap, columns=cols, show="headings", height=9)
        ysb = ttk.Scrollbar(tree_wrap, orient="vertical", command=self.exp_tree.yview)
        xsb = ttk.Scrollbar(tree_wrap, orient="horizontal", command=self.exp_tree.xview)
        self.exp_tree.configure(yscrollcommand=ysb.set, xscrollcommand=xsb.set)

        self.exp_tree.heading("idx", text="#")
        self.exp_tree.heading("type", text="\u041e\u043f\u0435\u0440\u0430\u0446\u0456\u044f")
        self.exp_tree.heading("reason", text="\u0414\u0435\u0442\u0430\u043b\u0456 / \u041f\u0440\u0438\u0447\u0438\u043d\u0430")
        self.exp_tree.heading("amount", text="\u0421\u0443\u043c\u0430 $CHPOK")
        self.exp_tree.heading("hash", text="SHA-256 \u0425\u0435\u0448 \u0431\u043b\u043e\u043a\u0443")
        self.exp_tree.column("idx", width=44, minwidth=40, anchor="center", stretch=False)
        self.exp_tree.column("type", width=145, minwidth=120, anchor="w", stretch=False)
        self.exp_tree.column("reason", width=185, minwidth=140, anchor="w", stretch=False)
        self.exp_tree.column("amount", width=120, minwidth=95, anchor="e", stretch=False)
        self.exp_tree.column("hash", width=420, minwidth=220, anchor="w", stretch=True)

        ysb.pack(side="right", fill="y")
        xsb.pack(side="bottom", fill="x")
        self.exp_tree.pack(side="left", fill="both", expand=True)

        def _copy_blk_hash(_ev=None):
            sel = self.exp_tree.selection()
            if not sel:
                return
            vals = self.exp_tree.item(sel, "values")
            if len(vals) >= 5:
                self.clipboard_clear()
                self.clipboard_append(str(vals))
                messagebox.showinfo("SHA-256", f"\u0425\u0435\u0448 \u0431\u043b\u043e\u043a\u0443 #{vals} \u0441\u043a\u043e\u043f\u0456\u0439\u043e\u0432\u0430\u043d\u043e:\n{vals}", parent=self)

        self.exp_tree.bind("<Double-1>", _copy_blk_hash)

        self.exp_summary_lbl = tk.Label(c_exp, text="", bg="#0f172a", fg="#34d399", font=("Consolas", 9, "bold"), anchor="w", padx=12, pady=4)
        self.exp_summary_lbl.pack(fill="x", padx=12, pady=(0, 4))
        exp_foot = tk.Frame(c_exp, bg="#111827")
        exp_foot.pack(fill="x", padx=12, pady=(2, 10))
        tk.Label(exp_foot, text="\u2139 \u041f\u043e\u0434\u0432\u0456\u0439\u043d\u0438\u0439 \u043a\u043b\u0456\u043a \u043f\u043e \u0440\u044f\u0434\u043a\u0443 \u043a\u043e\u043f\u0456\u044e\u0454 SHA-256 \u0445\u0435\u0448 \u0431\u043b\u043e\u043a\u0443", bg="#111827", fg="#64748b", font=("Segoe UI", 8)).pack(side="left")
        tk.Button(exp_foot, text="\u2398 \u041a\u043e\u043f\u0456\u044e\u0432\u0430\u0442\u0438 SHA-256", command=_copy_blk_hash, bg="#1e293b", fg="#38bdf8", relief="flat", font=("Segoe UI", 8, "bold"), padx=10, pady=4, cursor="hand2").pack(side="right", padx=(6, 0))
        tk.Button(exp_foot, text="\u21bb \u041e\u043d\u043e\u0432\u0438\u0442\u0438", command=lambda: self._refresh_live_views(force=True), bg="#1e293b", fg="#cbd5e1", relief="flat", font=("Segoe UI", 8, "bold"), padx=10, pady=4, cursor="hand2").pack(side="right")

        #  Tab 2: GPU Swarm Network (Modern 3-Card Hardware & P2P Telemetry Dashboard)
        t_gpu.configure(bg="#0b1120")
        g_kpi = tk.Frame(t_gpu, bg="#0b1120")
        g_kpi.pack(fill="x", padx=14, pady=(12, 8))
        for _gi in range(3):
            g_kpi.columnconfigure(_gi, weight=1, uniform="gkpi")

        def _gpu_card(col: int, title: str, val: str, sub: str, accent: str) -> None:
            c = tk.Frame(g_kpi, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
            c.grid(row=0, column=col, sticky="nsew", padx=5)
            tk.Frame(c, bg=accent, height=3).pack(fill="x")
            tk.Label(c, text=title, bg="#111827", fg="#94a3b8", font=("Segoe UI", 8, "bold")).pack(anchor="w", padx=10, pady=(7, 1))
            tk.Label(c, text=val, bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=10)
            tk.Label(c, text=sub, bg="#111827", fg=accent, font=("Segoe UI", 8)).pack(anchor="w", padx=10, pady=(1, 8))

        p2p = getattr(self.master, "swarm_p2p", None)
        peers_n = len(getattr(p2p, "peers", {})) if p2p is not None else 0
        vram_val = float(st.get("vram_gb") or 12.0)
        med_g = swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(vram_val)
        lim_g = swarm_mesh.GLOBAL_TPS_TELEMETRY.dynamic_max_tps(vram_val)
        tps_g_txt = f"{med_g:.1f} tok/s" if med_g is not None else "\u041e\u0447\u0456\u043a\u0443\u0432\u0430\u043d\u043d\u044f \u0437\u0430\u043c\u0456\u0440\u0456\u0432"

        _gpu_card(0, "VERIFIED GPU NODE", f"{st['gpu']}", f"{st['vram_gb']} GB VRAM  {str(st['backend']).upper()}  {'ACTIVE' if st['eligible'] else st['reason']}", "#10b981")
        _gpu_card(1, "ADAPTIVE GPU TELEMETRY", tps_g_txt, f"\u0410\u043d\u0442\u0438-\u0447\u0456\u0442 \u043b\u0456\u043c\u0456\u0442: {lim_g:.0f} tok/s ({swarm_mesh.gpu_vram_tier(vram_val)})", "#38bdf8")
        _gpu_card(2, "MAINLINE DHT & P2P PORT", f"Port {getattr(p2p, 'port', 38901)}  {peers_n} \u043f\u0456\u0440\u0456\u0432", "BEP-5 Kademlia UDP  Zero-IP Privacy", "#a78bfa")

        c_gpu = tk.Frame(t_gpu, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
        c_gpu.pack(fill="both", expand=True, padx=19, pady=(0, 12))
        tk.Label(c_gpu, text="\u26a1 \u0421\u0442\u0430\u0442\u0443\u0441 \u0432\u0443\u0437\u043b\u0430 \u0442\u0430 \u0441\u0438\u043d\u0445\u0440\u043e\u043d\u0456\u0437\u0430\u0446\u0456\u044f BlackChpok Chain ($CHPOK)", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 6))

        g_info = (
            f"\u2022 \u0421\u0442\u0430\u0442\u0443\u0441 \u043c\u0430\u0439\u043d\u0456\u043d\u0433\u0443 Proof-of-Inference:  {'\u0410\u041a\u0422\u0418\u0412\u041d\u0418\u0419 (GPU >= 6 GB VRAM)' if st['eligible'] else st['reason']}\n"
            f"\u2022 \u0412\u0438\u0441\u043e\u0442\u0430 \u0440\u0435\u0454\u0441\u0442\u0440\u0443 / \u0417\u0430\u0433\u0430\u043b\u044c\u043d\u0430 \u0435\u043c\u0456\u0441\u0456\u044f:  {st['chain_height']} \u0431\u043b\u043e\u043a\u0456\u0432  |  {self.node.chain.total_minted_supply():,.2f} / 21,000,000.00 $CHPOK\n"
            f"\u2022 \u0412\u0438\u044f\u0432\u043b\u0435\u043d\u043d\u044f \u0432\u0443\u0437\u043b\u0456\u0432:  Decentralized Mainline DHT (BEP-5) + STUN / UPnP / UDP Hole Punching"
        )
        tk.Label(c_gpu, text=g_info, justify="left", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9)).pack(anchor="w", padx=14, pady=(0, 12))

        gpu_dht_lbl = tk.Label(c_gpu, text="\u2713 \u0416\u043e\u0434\u043d\u0430 IP-\u0430\u0434\u0440\u0435\u0441\u0430 \u043d\u0435 \u043f\u0443\u0431\u043b\u0456\u043a\u0443\u0454\u0442\u044c\u0441\u044f \u043d\u0430 GitHub \u2014 \u043e\u0431\u043c\u0456\u043d \u0442\u0456\u043b\u044c\u043a\u0438 \u0432 RAM Kademlia DHT.", bg="#0f172a", fg="#38bdf8", font=("Segoe UI", 8, "bold"), padx=10, pady=6)
        gpu_dht_lbl.pack(fill="x", padx=14, pady=(0, 10))

        tk.Button(
            c_gpu, text="\u21bb \u041f\u0435\u0440\u0435\u0432\u0456\u0440\u0438\u0442\u0438 \u0437'\u0454\u0434\u043d\u0430\u043d\u043d\u044f \u0437 Mainline DHT \u0442\u0430 \u043e\u043d\u043e\u0432\u0438\u0442\u0438 \u043f\u0456\u0440\u0456\u0432",
            command=lambda: self._publish_seed_to_gh(gpu_dht_lbl),
            bg="#0284c7", fg="#ffffff", activebackground="#0369a1", font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
        ).pack(fill="x", padx=14, pady=(0, 14))

        #  Tab 3 (ONLY FOR OWNER): Full Economics & Minting 
        if st["is_owner"]:
            tab_owner = tk.Frame(nb, bg="#0b1120")
            nb.add(tab_owner, text="  \u265a \u041a\u0435\u0440\u0443\u0432\u0430\u043d\u043d\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430  ")

            kpi_row = tk.Frame(tab_owner, bg="#0b1120")
            kpi_row.pack(fill="x", padx=14, pady=(12, 8))
            for col_i in range(4):
                kpi_row.columnconfigure(col_i, weight=1, uniform="kpi")

            supply_now = self.node.chain.total_minted_supply()
            pct_cap = min(100.0, (supply_now / swarm_mesh.MAX_SUPPLY_CHPOK) * 100.0)
            med_tps = swarm_mesh.GLOBAL_TPS_TELEMETRY.median_tps(12.0)
            lim_tps = swarm_mesh.GLOBAL_TPS_TELEMETRY.dynamic_max_tps(12.0)
            tps_disp = f"{med_tps:.1f} tok/s" if med_tps is not None else "\u043e\u0447\u0456\u043a\u0443\u0432\u0430\u043d\u043d\u044f \u0437\u0430\u043c\u0456\u0440\u0456\u0432"

            def _kpi_card(col: int, title: str, value: str, sub: str, accent: str) -> tk.Label:
                card = tk.Frame(kpi_row, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
                card.grid(row=0, column=col, sticky="nsew", padx=5)
                tk.Frame(card, bg=accent, height=3).pack(fill="x")
                tk.Label(card, text=title, bg="#111827", fg="#94a3b8", font=("Segoe UI", 8, "bold")).pack(anchor="w", padx=10, pady=(7, 1))
                val_lbl = tk.Label(card, text=value, bg="#111827", fg="#f8fafc", font=("Segoe UI", 12, "bold"))
                val_lbl.pack(anchor="w", padx=10)
                tk.Label(card, text=sub, bg="#111827", fg=accent, font=("Segoe UI", 8)).pack(anchor="w", padx=10, pady=(1, 8))
                return val_lbl

            _kpi_card(0, "TREASURY RESERVE", f"{self.node.chain.balance(swarm_mesh.OWNER_TREASURY_ADDRESS):,.2f} $CHPOK", "Ed25519 Governance Key", "#38bdf8")
            self._kpi_supply_lbl = _kpi_card(1, "TOTAL SUPPLY / HARD CAP", f"{supply_now:,.0f} / 21M", f"{pct_cap:.2f}% \u0432\u0438\u043f\u0443\u0449\u0435\u043d\u043e (Halving 2.1M)", "#10b981")
            _kpi_card(2, "CURRENT REWARD RATE", f"{self.node.chain.effective_reward_rate()} $CHPOK", "1k tokens  90% / 7% / 3%", "#f59e0b")
            _kpi_card(3, "GPU TELEMETRY & DHT", tps_disp, f"\u041b\u0456\u043c\u0456\u0442: {lim_tps:.0f} tok/s  Zero-IP DHT", "#a78bfa")

            bar_wrap = tk.Frame(tab_owner, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
            bar_wrap.pack(fill="x", padx=19, pady=(0, 10))
            bar_hdr = tk.Frame(bar_wrap, bg="#111827")
            bar_hdr.pack(fill="x", padx=12, pady=(6, 4))
            tk.Label(bar_hdr, text="\u041f\u0440\u043e\u0433\u0440\u0435\u0441 \u0435\u043c\u0456\u0441\u0456\u0457 BlackChpok Chain ($CHPOK)", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9, "bold")).pack(side="left")
            tk.Label(bar_hdr, text=f"{supply_now:,.2f} / 21,000,000.00 $CHPOK ({pct_cap:.3f}%)", bg="#111827", fg="#10b981", font=("Consolas", 9, "bold")).pack(side="right")
            pb_bg = tk.Frame(bar_wrap, bg="#1e293b", height=8)
            pb_bg.pack(fill="x", padx=12, pady=(0, 8))
            pb_fill = tk.Frame(pb_bg, bg="#10b981", height=8)
            pb_fill.place(relx=0.0, rely=0.0, relwidth=max(0.015, pct_cap / 100.0), relheight=1.0)

            cols = tk.Frame(tab_owner, bg="#0b1120")
            cols.pack(fill="both", expand=True, padx=14, pady=(0, 12))
            cols.columnconfigure(0, weight=1, uniform="maincol")
            cols.columnconfigure(1, weight=1, uniform="maincol")

            left_card = tk.Frame(cols, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
            left_card.grid(row=0, column=0, sticky="nsew", padx=5)
            tk.Label(left_card, text="\u2699 \u041f\u0430\u0440\u0430\u043c\u0435\u0442\u0440\u0438 \u0442\u043e\u043a\u0435\u043d\u043e\u043c\u0456\u043a\u0438 \u0442\u0430 \u0440\u043e\u0437\u043f\u043e\u0434\u0456\u043b\u0443", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 8))

            p = self.node.chain.params
            v_worker = tk.DoubleVar(value=float(p["worker_share_pct"]))
            v_treasury = tk.DoubleVar(value=float(p["treasury_fee_pct"]))
            v_burn = tk.DoubleVar(value=float(p["burn_pct"]))
            v_rate = tk.DoubleVar(value=float(p["reward_per_1k_tokens"]))

            def _rebalance(changed: str) -> None:
                w = round(v_worker.get(), 1)
                t = round(v_treasury.get(), 1)
                b = round(v_burn.get(), 1)
                if changed == "worker":
                    rem = max(0.0, round(100.0 - w, 1))
                    ratio = t / max(t + b, 0.1)
                    v_treasury.set(round(rem * ratio, 1))
                    v_burn.set(round(rem - v_treasury.get(), 1))
                else:
                    v_worker.set(max(0.0, round(100.0 - t - b, 1)))

            def _make_slider(parent: tk.Widget, label: str, var: tk.DoubleVar, lo: float, hi: float, res: float, key: str, fmt: str) -> None:
                row = tk.Frame(parent, bg="#111827")
                row.pack(fill="x", padx=14, pady=5)
                top_r = tk.Frame(row, bg="#111827")
                top_r.pack(fill="x")
                tk.Label(top_r, text=label, bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9)).pack(side="left")
                val_lbl = tk.Label(top_r, text=fmt.format(var.get()), bg="#111827", fg="#38bdf8", font=("Consolas", 9, "bold"))
                val_lbl.pack(side="right")

                def _on_slide(_v: str) -> None:
                    if key in ("worker", "treasury", "burn"):
                        _rebalance(key)
                    val_lbl.configure(text=fmt.format(var.get()))

                tk.Scale(
                    row, from_=lo, to=hi, resolution=res, orient="horizontal",
                    variable=var, command=_on_slide, showvalue=False,
                    bg="#111827", fg="#f8fafc", troughcolor="#1e293b",
                    activebackground="#38bdf8", highlightthickness=0, bd=0, sliderlength=16,
                ).pack(fill="x", pady=(2, 0))

            _make_slider(left_card, "\u0427\u0430\u0441\u0442\u043a\u0430 GPU \u0432\u043e\u0440\u043a\u0435\u0440\u0430 (%)", v_worker, 50.0, 98.0, 0.5, "worker", "{:.1f}%")
            _make_slider(left_card, "\u0421\u043a\u0430\u0440\u0431\u043d\u0438\u0446\u044f \u0432\u043b\u0430\u0441\u043d\u0438\u043a\u0430 (%)", v_treasury, 0.0, 30.0, 0.5, "treasury", "{:.1f}%")
            _make_slider(left_card, "\u0421\u043f\u0430\u043b\u044e\u0432\u0430\u043d\u043d\u044f \u0442\u043e\u043a\u0435\u043d\u0456\u0432 (%)", v_burn, 0.0, 20.0, 0.5, "burn", "{:.1f}%")
            _make_slider(left_card, "\u0411\u0430\u0437\u043e\u0432\u0430 \u0432\u0438\u043d\u0430\u0433\u043e\u0440\u043e\u0434\u0430 / 1k tok", v_rate, 0.05, 5.0, 0.05, "rate", "{:.2f}")

            def _save_and_broadcast() -> None:
                new_p = self.node.chain.update_governance_params(
                    worker_share_pct=v_worker.get(), treasury_fee_pct=v_treasury.get(),
                    burn_pct=v_burn.get(), reward_per_1k_tokens=v_rate.get(),
                )
                p2p = getattr(self.master, "swarm_p2p", None)
                if p2p is not None:
                    threading.Thread(target=p2p.broadcast_governance, args=(new_p,), daemon=True).start()
                self._refresh_live_views()
                messagebox.showinfo("BlackChpok Chain", "\u041f\u0430\u0440\u0430\u043c\u0435\u0442\u0440\u0438 \u0437\u0431\u0435\u0440\u0435\u0436\u0435\u043d\u043e \u0442\u0430 \u043f\u0456\u0434\u043f\u0438\u0441\u0430\u043d\u043e \u043a\u043b\u044e\u0447\u0435\u043c Ed25519.", parent=self)

            tk.Button(
                left_card, text="\u2713 \u0417\u0431\u0435\u0440\u0435\u0433\u0442\u0438 \u0442\u0430 \u0440\u043e\u0437\u0456\u0441\u043b\u0430\u0442\u0438 \u0432 \u043c\u0435\u0440\u0435\u0436\u0443",
                command=_save_and_broadcast, bg="#0284c7", fg="#ffffff", activebackground="#0369a1",
                font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
            ).pack(fill="x", padx=14, pady=(12, 14))

            right_card = tk.Frame(cols, bg="#111827", highlightbackground="#1f2937", highlightthickness=1)
            right_card.grid(row=0, column=1, sticky="nsew", padx=5)

            tk.Label(right_card, text="\u26a1 \u041c\u0435\u0440\u0435\u0436\u0430 Mainline DHT (BEP-5 Zero-IP)", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(12, 4))
            dht_stat_lbl = tk.Label(
                right_card,
                text="\u041f\u0440\u0438\u0432\u0430\u0442\u043d\u0438\u0439 P2P-\u043f\u043e\u0448\u0443\u043a \u0432\u0443\u0437\u043b\u0456\u0432 \u0443 RAM Kademlia DHT \u0431\u0435\u0437 \u0437\u0431\u0435\u0440\u0435\u0436\u0435\u043d\u043d\u044f IP \u043d\u0430 GitHub.",
                bg="#111827", fg="#94a3b8", font=("Segoe UI", 8), wraplength=410, justify="left",
            )
            dht_stat_lbl.pack(anchor="w", padx=14, pady=(0, 8))

            tk.Button(
                right_card, text="\u21bb \u041e\u043f\u0438\u0442\u0430\u0442\u0438 \u043c\u0435\u0440\u0435\u0436\u0443 Mainline DHT",
                command=lambda: self._publish_seed_to_gh(dht_stat_lbl),
                bg="#1e293b", fg="#38bdf8", activebackground="#334155",
                font=("Segoe UI", 9, "bold"), relief="flat", padx=12, pady=7, cursor="hand2",
            ).pack(fill="x", padx=14, pady=(0, 14))

            tk.Frame(right_card, bg="#1f2937", height=1).pack(fill="x", padx=14, pady=4)

            tk.Label(right_card, text="\u2726 \u041a\u0430\u0440\u0431\u0443\u0432\u0430\u043d\u043d\u044f \u043d\u043e\u0432\u0438\u0445 $CHPOK (\u0432 \u043c\u0435\u0436\u0430\u0445 21M Hard Cap)", bg="#111827", fg="#f8fafc", font=("Segoe UI", 10, "bold")).pack(anchor="w", padx=14, pady=(10, 4))
            tk.Label(right_card, text=self.node.chain.address, bg="#0f172a", fg="#38bdf8", font=("Consolas", 8, "bold"), padx=8, pady=5).pack(fill="x", padx=14, pady=(0, 8))

            mint_row = tk.Frame(right_card, bg="#111827")
            mint_row.pack(fill="x", padx=14, pady=(0, 8))
            tk.Label(mint_row, text="\u0421\u0443\u043c\u0430:", bg="#111827", fg="#cbd5e1", font=("Segoe UI", 9)).pack(side="left", padx=(0, 6))
            mint_var = tk.StringVar(value="1000.0")
            tk.Entry(
                mint_row, textvariable=mint_var, width=12, bg="#0f172a", fg="#f8fafc",
                insertbackground="#38bdf8", font=("Consolas", 10, "bold"), relief="flat",
                highlightbackground="#334155", highlightthickness=1,
            ).pack(side="left", padx=(0, 8), ipady=3)

            for preset in ("1000", "10000", "50000"):
                tk.Button(
                    mint_row, text=f"+{preset}", command=lambda v=preset: mint_var.set(v),
                    bg="#1e293b", fg="#cbd5e1", relief="flat", font=("Consolas", 8, "bold"), padx=7, pady=3, cursor="hand2",
                ).pack(side="left", padx=2)

            def _mint_self() -> None:
                try:
                    amt = float(mint_var.get().strip())
                except Exception:
                    amt = 0.0
                if amt <= 0:
                    return
                try:
                    self.node.chain.mint_owner_allocation(amt)
                    self._refresh_live_views()
                    messagebox.showinfo("BlackChpok Chain", f"\u0412\u0438\u043f\u0443\u0449\u0435\u043d\u043e {amt:,.2f} $CHPOK \u043d\u0430 \u0432\u0430\u0448 \u0433\u0430\u043c\u0430\u043d\u0435\u0446.", parent=self)
                except Exception as exc:
                    messagebox.showerror("BlackChpok Chain", str(exc), parent=self)

            tk.Button(
                right_card, text="\u26cf \u0412\u0438\u043f\u0443\u0441\u0442\u0438\u0442\u0438 $CHPOK",
                command=_mint_self, bg="#059669", fg="#ffffff", activebackground="#047857",
                font=("Segoe UI", 9, "bold"), relief="flat", padx=14, pady=8, cursor="hand2",
            ).pack(fill="x", padx=14, pady=(4, 14))
