from __future__ import annotations

import base64
import ctypes
import io
import logging
import os
import struct
import zlib
from pathlib import Path
from typing import Any

def _vdbg(msg: str) -> None:
    try:
        from datetime import datetime
        with open("userdata/vision_debug.log", "a", encoding="utf-8") as f:
            f.write(f"{datetime.now().strftime('%H:%M:%S')} | {msg}\n")
    except Exception:
        pass

LOG = logging.getLogger("blackchpok.native.vision")


class _MtmdContextParams(ctypes.Structure):
    _fields_ = [("raw", ctypes.c_ubyte * 96)]


class _MtmdInputText(ctypes.Structure):
    _fields_ = [
        ("text", ctypes.c_char_p),
        ("add_special", ctypes.c_bool),
        ("parse_special", ctypes.c_bool),
    ]


def _decode_to_rgb(blob: bytes, max_edge: int = 512) -> tuple[int, int, bytes]:
    """Decode PNG/JPEG/WebP/BMP bytes into (width, height, raw_rgb_bytes)."""
    try:
        from PIL import Image  # type: ignore[import-not-found]
        with Image.open(io.BytesIO(blob)) as im:
            rgb = im.convert("RGB")
            w, h = rgb.size
            if max(w, h) > max_edge:
                scale = max_edge / float(max(w, h))
                w, h = max(28, int(w * scale)), max(28, int(h * scale))
            # Align dimensions to multiple of 28 (14x14 patch * 2x2 merger for Ministral-3/Pixtral)
            aw = max(28, (w // 28) * 28)
            ah = max(28, (h // 28) * 28)
            if (aw, ah) != rgb.size:
                rgb = rgb.resize((aw, ah))
                w, h = rgb.size
            return w, h, rgb.tobytes()
    except Exception:  # noqa: BLE001
        pass

    if blob.startswith(b"\x89PNG\r\n\x1a\n"):
        pos = 8
        w = h = bit_depth = color_type = 0
        idat = bytearray()
        while pos + 8 <= len(blob):
            length = struct.unpack(">I", blob[pos:pos + 4])[0]
            ctype = blob[pos + 4:pos + 8]
            chunk_data = blob[pos + 8:pos + 8 + length]
            pos += 12 + length
            if ctype == b"IHDR" and len(chunk_data) >= 10:
                w, h, bit_depth, color_type = struct.unpack(">IIBB", chunk_data[:10])
            elif ctype == b"IDAT":
                idat.extend(chunk_data)
            elif ctype == b"IEND":
                break
        if w > 0 and h > 0 and bit_depth == 8 and color_type in (2, 6):
            bpp = 3 if color_type == 2 else 4
            raw = zlib.decompress(bytes(idat))
            stride = w * bpp
            out = bytearray(w * h * 3)
            prev = bytearray(stride)
            idx = 0
            for y in range(h):
                ftype = raw[idx]
                row = bytearray(raw[idx + 1:idx + 1 + stride])
                idx += 1 + stride
                if ftype == 1:
                    for i in range(bpp, stride):
                        row[i] = (row[i] + row[i - bpp]) & 0xFF
                elif ftype == 2:
                    for i in range(stride):
                        row[i] = (row[i] + prev[i]) & 0xFF
                elif ftype == 3:
                    for i in range(stride):
                        a = row[i - bpp] if i >= bpp else 0
                        row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xFF
                elif ftype == 4:
                    for i in range(stride):
                        a = row[i - bpp] if i >= bpp else 0
                        b = prev[i]
                        c = prev[i - bpp] if i >= bpp else 0
                        p = a + b - c
                        pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                        pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                        row[i] = (row[i] + pr) & 0xFF
                prev = row
                dst_off = y * w * 3
                if bpp == 3:
                    out[dst_off:dst_off + w * 3] = row
                else:
                    for x in range(w):
                        out[dst_off + x * 3:dst_off + x * 3 + 3] = row[x * 4:x * 4 + 3]
            return w, h, bytes(out)
    return 0, 0, b""



class MtmdVision:
    """Native multimodal projector wrapper around llama.cpp mtmd.dll."""

    def __init__(self, runtime_dir: Path, mmproj_path: str, model_handle: int) -> None:
        self.runtime_dir = Path(runtime_dir).resolve()
        self.mmproj_path = str(mmproj_path or "").strip()
        self.model_handle = int(model_handle or 0)
        self.lib: ctypes.CDLL | None = None
        self.ctx: int = 0
        self.marker: str = "<__media__>"
        if self.mmproj_path and Path(self.mmproj_path).is_file() and self.model_handle:
            self._init_ctx()

    def _init_ctx(self) -> None:
        dll_file = self.runtime_dir / "mtmd.dll"
        if not dll_file.is_file():
            return
        try:
            if hasattr(os, "add_dll_directory"):
                os.add_dll_directory(str(self.runtime_dir))
            lib = ctypes.CDLL(str(dll_file))
            lib.mtmd_context_params_default.restype = _MtmdContextParams
            lib.mtmd_init_from_file.argtypes = [ctypes.c_char_p, ctypes.c_void_p, _MtmdContextParams]
            lib.mtmd_init_from_file.restype = ctypes.c_void_p
            lib.mtmd_free.argtypes = [ctypes.c_void_p]
            lib.mtmd_default_marker.restype = ctypes.c_char_p
            lib.mtmd_bitmap_init.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.POINTER(ctypes.c_ubyte)]
            lib.mtmd_bitmap_init.restype = ctypes.c_void_p
            lib.mtmd_bitmap_free.argtypes = [ctypes.c_void_p]
            lib.mtmd_input_chunks_init.restype = ctypes.c_void_p
            lib.mtmd_input_chunks_free.argtypes = [ctypes.c_void_p]
            lib.mtmd_tokenize.argtypes = [
                ctypes.c_void_p, ctypes.c_void_p, ctypes.POINTER(_MtmdInputText),
                ctypes.POINTER(ctypes.c_void_p), ctypes.c_size_t,
            ]
            lib.mtmd_tokenize.restype = ctypes.c_int32
            lib.mtmd_helper_eval_chunks.argtypes = [
                ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p,
                ctypes.c_int32, ctypes.c_int32, ctypes.c_int32, ctypes.c_bool, ctypes.POINTER(ctypes.c_int32),
            ]
            lib.mtmd_helper_eval_chunks.restype = ctypes.c_int32

            ctx = lib.mtmd_init_from_file(self.mmproj_path.encode("utf-8"), ctypes.c_void_p(self.model_handle), lib.mtmd_context_params_default())
            if not ctx:
                return
            self.lib = lib
            self.ctx = int(ctx)
            mk = lib.mtmd_default_marker()
            if mk:
                self.marker = mk.decode("utf-8", errors="replace")
            _vdbg(f"INIT_OK mmproj={Path(self.mmproj_path).name} marker={self.marker!r}")
        except Exception as exc:  # noqa: BLE001
            LOG.warning("Failed to initialize mtmd.dll vision: %s", exc)
            self.lib = None
            self.ctx = 0

    @property
    def ready(self) -> bool:
        return bool(self.lib and self.ctx)

    def free(self) -> None:
        if self.lib and self.ctx:
            try:
                self.lib.mtmd_free(ctypes.c_void_p(self.ctx))
            except Exception:  # noqa: BLE001
                pass
        self.ctx = 0

    def extract_images(self, messages: list[dict[str, Any]]) -> tuple[list[dict[str, Any]], list[bytes]]:
        if not self.ready:
            return messages, []
        out_msgs: list[dict[str, Any]] = []
        blobs: list[bytes] = []
        for msg in messages:
            content = msg.get("content")
            if not isinstance(content, list):
                out_msgs.append(msg)
                continue
            text_parts: list[str] = []
            for part in content:
                if not isinstance(part, dict):
                    text_parts.append(str(part))
                    continue
                ptype = str(part.get("type") or "")
                if ptype == "text":
                    text_parts.append(str(part.get("text") or ""))
                elif ptype == "image_url":
                    url = str((part.get("image_url") or {}).get("url") or "")
                    raw_bytes = self._decode_image_url(url)
                    if raw_bytes:
                        blobs.append(raw_bytes)
                        text_parts.append(self.marker)
            cloned = dict(msg)
            cloned["content"] = "\n".join(p for p in text_parts if p)
            out_msgs.append(cloned)
        return out_msgs, blobs

    @staticmethod
    def _decode_image_url(url: str) -> bytes:
        if not url:
            return b""
        if url.startswith("data:") and ";base64," in url:
            try:
                return base64.b64decode(url.split(";base64,", 1)[1])
            except Exception:  # noqa: BLE001
                return b""
        p = Path(url)
        return p.read_bytes() if p.is_file() else b""

    def eval_prompt_with_images(
        self, *, context_handle: int, prompt: str, image_blobs: list[bytes], n_batch: int = 512, add_bos: bool = True
    ) -> int:
        if not self.ready or not context_handle or not image_blobs:
            return -1
        lib = self.lib
        assert lib is not None
        bitmaps: list[int] = []
        chunks = 0
        try:
            for blob in image_blobs:
                w, h, rgb_bytes = _decode_to_rgb(blob)
                if w <= 0 or h <= 0 or not rgb_bytes:
                    _vdbg(f"DECODE_FAIL bytes={len(blob)}")
                    return -1
                _vdbg(f"DECODE_OK {w}x{h}")
                arr = (ctypes.c_ubyte * len(rgb_bytes)).from_buffer_copy(rgb_bytes)
                bmp = lib.mtmd_bitmap_init(w, h, arr)
                if not bmp:
                    return -1
                bitmaps.append(int(bmp))
            chunks = int(lib.mtmd_input_chunks_init() or 0)
            if not chunks:
                return -1
            _clean_p = prompt if self.marker in prompt else f"<s>[INST]{self.marker}\n{prompt}[/INST]"
            inp = _MtmdInputText(text=_clean_p.encode("utf-8"), add_special=True, parse_special=True)
            bmp_arr = (ctypes.c_void_p * len(bitmaps))(*[ctypes.c_void_p(b) for b in bitmaps])
            _rc = int(lib.mtmd_tokenize(ctypes.c_void_p(self.ctx), ctypes.c_void_p(chunks), ctypes.byref(inp), bmp_arr, len(bitmaps)))
            _vdbg(f"TOKENIZE rc={_rc} marker_in_prompt={self.marker in prompt}")
            if _rc != 0:
                LOG.warning('mtmd_tokenize rc=%s marker=%r prompt_head=%r', _rc, self.marker, prompt[:120])
                return -1
            new_n_past = ctypes.c_int32(0)
            _erc = int(lib.mtmd_helper_eval_chunks(ctypes.c_void_p(self.ctx), ctypes.c_void_p(context_handle), ctypes.c_void_p(chunks), 0, 0, max(64, int(n_batch or 512)), True, ctypes.byref(new_n_past)))
            if _erc != 0:
                LOG.warning('mtmd_helper_eval_chunks rc=%s', _erc)
                return -1
            _vdbg(f"EVAL_OK new_n_past={new_n_past.value}")
            return int(new_n_past.value)
        finally:
            if chunks:
                try: lib.mtmd_input_chunks_free(ctypes.c_void_p(chunks))
                except Exception: pass
            for bmp in bitmaps:
                try: lib.mtmd_bitmap_free(ctypes.c_void_p(bmp))
                except Exception: pass
