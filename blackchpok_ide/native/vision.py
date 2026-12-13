# CHPOK-STABLE-REVIEW: 2026-12-13 | scoped-static-reviewed; runtime-tests=pending
# Scope: IDE-05 SEC-01 bounded image admission/decoding and exact marker matching.
# Pass 65: release partially initialized projector on marker/setup failure.
# Remaining: physical projector ABI, model-specific geometry and hardware acceptance.
from __future__ import annotations

import base64
import ctypes
import io
import logging
import os
from pathlib import Path
from typing import Any

LOG=logging.getLogger("blackchpok.native.vision")


def _vdbg(msg: str) -> None:
    LOG.debug("%s",msg)


class _MtmdContextParams(ctypes.Structure):
    _fields_ = [("raw", ctypes.c_ubyte * 96)]


class _MtmdInputText(ctypes.Structure):
    _fields_ = [
        ("text", ctypes.c_char_p),
        ("add_special", ctypes.c_bool),
        ("parse_special", ctypes.c_bool),
    ]


def _decode_to_rgb(blob: bytes, max_edge: int = 512) -> tuple[int,int,bytes]:
    """Decode bounded images before allocating an RGB pixel buffer."""
    from .. import screenshot
    if (type(blob) is not bytes or not blob or len(blob)>screenshot.MAX_PNG_BYTES
            or type(max_edge) is not int or not 28<=max_edge<=2048):
        return 0,0,b""

    def dimensions(w,h):
        if (not 1<=w<=screenshot.MAX_PNG_DIMENSION or not 1<=h<=screenshot.MAX_PNG_DIMENSION
                or w*h>screenshot.MAX_PNG_PIXELS):
            raise ValueError("Image geometry exceeds limit")
        scale=min(1.0,max_edge/max(w,h))
        return max(28,int(w*scale)//28*28),max(28,int(h*scale)//28*28)

    try:
        from PIL import Image
    except ImportError:
        Image=None
    if Image is not None:
        try:
            with Image.open(io.BytesIO(blob)) as im:
                w,h=dimensions(*im.size)
                rgb=im.convert("RGB")
                if rgb.size!=(w,h):
                    rgb=rgb.resize((w,h))
                return w,h,rgb.tobytes()
        except Exception:
            return 0,0,b""
    decoded=screenshot.decode_png(blob)
    if decoded is None:
        return 0,0,b""
    width,height,bgra=decoded
    try:
        w,h=dimensions(width,height)
    except ValueError:
        return 0,0,b""
    out=bytearray(w*h*3)
    for y in range(h):
        row=(y*height//h)*width
        for x in range(w):
            source=(row+x*width//w)*4
            target=(y*w+x)*3
            out[target:target+3]=bgra[source:source+3][::-1]
    return w,h,bytes(out)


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
            self.free()
            self.lib = None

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

    def extract_images(self,messages: list[dict[str,Any]]) -> tuple[list[dict[str,Any]],list[bytes]]:
        from .. import provider_adapters as adapters
        count,_=adapters.validate_message_images(messages)
        if count and not self.ready:
            raise ValueError("Native vision projector unavailable")
        out_msgs=[]
        blobs=[]
        for message in messages:
            content=message.get("content")
            if not isinstance(content,list):
                out_msgs.append(message)
                continue
            text_parts=[]
            for part in content:
                if not isinstance(part,dict):
                    raise ValueError("Invalid native content part")
                kind=part.get("type")
                if kind=="text":
                    text_parts.append(str(part.get("text") or ""))
                elif kind in ("image_url","image"):
                    raw=self._decode_image_url(adapters._image_url_from_part(part))
                    if not raw:
                        raise ValueError("Invalid native image")
                    blobs.append(raw)
                    text_parts.append(self.marker)
                else:
                    raise ValueError("Unsupported native content part")
            out_msgs.append(dict(message,content="\n".join(text_parts)))
        if len(blobs)!=count:
            raise ValueError("Native image count mismatch")
        return out_msgs,blobs

    @staticmethod
    def _decode_image_url(url: str) -> bytes:
        from .. import provider_adapters as adapters
        try:
            _,payload=adapters._inline_image(url,[0,0],media_types=adapters._INLINE_MEDIA)
            return base64.b64decode(payload,validate=True)
        except (ValueError,TypeError):
            return b""

    def eval_prompt_with_images(
        self, *, context_handle: int, prompt: str, image_blobs: list[bytes], n_batch: int = 512, add_bos: bool = True
    ) -> int:
        if (not self.ready or not context_handle or not image_blobs
                or not self.marker or prompt.count(self.marker)!=len(image_blobs)):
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
            inp = _MtmdInputText(text=prompt.encode("utf-8"), add_special=True, parse_special=True)
            bmp_arr = (ctypes.c_void_p * len(bitmaps))(*[ctypes.c_void_p(b) for b in bitmaps])
            _rc = int(lib.mtmd_tokenize(ctypes.c_void_p(self.ctx), ctypes.c_void_p(chunks), ctypes.byref(inp), bmp_arr, len(bitmaps)))
            _vdbg(f"TOKENIZE rc={_rc} marker_in_prompt={self.marker in prompt}")
            if _rc != 0:
                LOG.warning("mtmd_tokenize failed rc=%s",_rc)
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
