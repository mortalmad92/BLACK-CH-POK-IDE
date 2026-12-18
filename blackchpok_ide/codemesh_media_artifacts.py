# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: GPU-19 bounded PNG decode and all-asset preflight pinned to approved delivery; portable path alias rejection.
"""Bounded static PNG artifacts for multimodal review/testnet.

Cheap container checks are not a decoder or proof of image quality.
Full decoding belongs in a trusted resource-limited worker. The initial
profile accepts RGB/RGBA 8-bit noninterlaced PNG without ancillary chunks.
Broader formats require an explicitly versioned decoder policy.
"""
from __future__ import annotations

import struct
import zlib
from hashlib import sha256
from dataclasses import dataclass, asdict
from io import BytesIO

from .codemesh_media_protocol import MediaRef, MediaTask, IMAGE_OUTPUT, MAX_BYTES, MAX_PIXELS
from .codemesh_protocol import commitment, digest_value, integer
from .codemesh_assembly import safe_relative_path

SIGNATURE=b"\x89PNG\r\n\x1a\n"
MAX_CHUNKS=4096


def inspect_png(body):
    """Bounded exact-byte scan, CRC/format/geometry; no decompression.

    Reject ancillary chunks (metadata, animation, embedded profiles/text),
    unsupported color types, trailing bytes and malformed chunk ordering.
    This does not prove that IDAT is safe or that the pixels contain no secrets.
    """
    if type(body) is not bytes or not 45<=len(body)<=MAX_BYTES or not body.startswith(SIGNATURE):
        raise ValueError("Unsupported bounded PNG")
    view=memoryview(body)
    offset=8
    width=height=0
    seen_data=False
    ended=False
    for index in range(MAX_CHUNKS):
        if offset+12>len(body):
            raise ValueError("Truncated PNG")
        length,kind=struct.unpack_from(">I4s",body,offset)
        end=offset+12+length
        if end>len(body):
            raise ValueError("Invalid chunk length")
        data=view[offset+8:end-4]
        if zlib.crc32(view[offset+4:end-4]) & 0xffffffff != struct.unpack_from(">I",body,end-4)[0]:
            raise ValueError("PNG CRC mismatch")
        if index==0:
            if kind!=b"IHDR" or length!=13:
                raise ValueError("Missing initial image header")
            width,height,depth,color,compression,filter_method,interlace=struct.unpack(">IIBBBBB",data)
            integer(width,1,4096)
            integer(height,1,4096)
            if (width*height>MAX_PIXELS or depth!=8 or color not in (2,6)
                    or (compression,filter_method,interlace)!=(0,0,0)):
                raise ValueError("Unsupported pixel profile")
        elif kind==b"IDAT":
            if length==0:
                raise ValueError("Empty image data chunk")
            seen_data=True
        elif kind==b"IEND":
            if not seen_data or length!=0 or end!=len(body):
                raise ValueError("Invalid PNG termination")
            ended=True
            break
        else:
            raise ValueError("Unsupported PNG chunk; metadata must be removed before approval")
        offset=end
    if not ended:
        raise ValueError("Image chunk budget exceeded")
    return MediaRef(sha256(body).hexdigest(),len(body),width,height)


def _validate_png_pixels(body, expected):
    """Worker-only bounded zlib validation for the inspected PNG profile."""
    channels = 3 if body[25] == 2 else 4
    stride = expected.width * channels + 1
    limit = stride * expected.height
    stream = zlib.decompressobj()
    total = 0
    offset = 8
    try:
        while offset < len(body):
            length, kind = struct.unpack_from(">I4s", body, offset)
            if kind == b"IDAT":
                if stream.eof:
                    raise ValueError("Unexpected data after PNG zlib stream")
                remaining=memoryview(body)[offset+8:offset+8+length]
                while remaining:
                    pixels=stream.decompress(remaining,min(256*1024,limit-total+1))
                    if len(pixels)>limit-total or stream.unused_data:
                        raise ValueError("PNG decoded byte budget or stream boundary exceeded")
                    if any(value>4 for value in pixels[(-total)%stride::stride]):
                        raise ValueError("Invalid PNG scanline filter")
                    total+=len(pixels)
                    tail=stream.unconsumed_tail
                    if tail and not pixels and len(tail)==len(remaining):
                        raise ValueError("PNG decoder made no progress")
                    remaining=tail
            offset += length+12
    except zlib.error as exc:
        raise ValueError("Invalid PNG zlib stream") from exc
    if not stream.eof or total != limit:
        raise ValueError("Incomplete or incorrectly sized PNG pixel stream")


def decode_png_worker(body, expected):
    """Full bounded decoding in a trusted isolated worker, never UI thread.

    Missing Pillow or invalid compressed pixels fail closed. This only proves
    decodability/geometry within the restricted profile; it is not semantic QA.
    """
    if type(expected) is not MediaRef or inspect_png(body)!=expected:
        raise ValueError("Image differs from approved metadata")
    _validate_png_pixels(body, expected)
    from PIL import Image
    import warnings
    with warnings.catch_warnings():
        warnings.simplefilter("error",Image.DecompressionBombWarning)
        with Image.open(BytesIO(body),formats=("PNG",)) as image:
            if (image.size!=(expected.width,expected.height)
                    or image.mode not in ("RGB","RGBA")
                    or getattr(image,"n_frames",1)!=1):
                raise ValueError("Decoded image profile mismatch")
            image.verify()
        with Image.open(BytesIO(body),formats=("PNG",)) as image:
            image.load()
            if image.size!=(expected.width,expected.height):
                raise ValueError("Decoded dimensions changed")
    return expected


@dataclass(frozen=True)
class Asset:
    path: str
    media: MediaRef

    def __post_init__(self):
        safe_relative_path(self.path)
        if not self.path.casefold().endswith(".png") or type(self.media) is not MediaRef:
            raise ValueError("Only explicit PNG asset paths are supported")


def _portable_asset_paths(paths):
    """Reject case aliases at any path component and file/directory overlaps."""
    if type(paths) not in (tuple,list,set,frozenset) or not 1<=len(paths)<=4:
        raise ValueError("Invalid asset path collection")
    checked=tuple(safe_relative_path(path) for path in paths)
    if len(set(checked))!=len(checked):
        raise ValueError("Duplicate asset paths")
    prefixes={}
    files={path.casefold() for path in checked}
    if len(files)!=len(checked):
        raise ValueError("Case-aliased asset files")
    for path in checked:
        components=path.split("/")
        for index in range(1,len(components)+1):
            prefix="/".join(components[:index])
            folded=prefix.casefold()
            if prefixes.setdefault(folded,prefix)!=prefix:
                raise ValueError("Case-aliased asset directory")
            if index<len(components) and folded in files:
                raise ValueError("Asset file/directory overlap")
    return frozenset(checked)


@dataclass(frozen=True)
class AssetDelivery:
    task: str
    assets: tuple[Asset,...]

    def __post_init__(self):
        digest_value(self.task)
        if (type(self.assets) is not tuple or not 1<=len(self.assets)<=4
                or any(type(a) is not Asset for a in self.assets)
                or len({a.path.casefold() for a in self.assets})!=len(self.assets)
                or tuple(sorted(self.assets,key=lambda a:a.path))!=self.assets
                or sum(a.media.size for a in self.assets)>MAX_BYTES
                or sum(a.media.width*a.media.height for a in self.assets)>MAX_PIXELS):
            raise ValueError("Invalid bounded asset delivery")
        _portable_asset_paths(tuple(a.path for a in self.assets))

    @property
    def digest(self):
        return commitment("media-delivery-v1",asdict(self))


def _delivery_scope(task,delivery,allowed_paths):
    if (type(task) is not MediaTask or task.modality not in IMAGE_OUTPUT
            or type(delivery) is not AssetDelivery or delivery.task!=task.digest
            or len(delivery.assets)!=task.output_count
            or sum(a.media.size for a in delivery.assets)>task.max_output_bytes):
        raise ValueError("Asset delivery differs from task")
    allowed=_portable_asset_paths(allowed_paths)
    if {a.path for a in delivery.assets}!=allowed:
        raise ValueError("Asset delivery differs from approved paths")
    for asset in delivery.assets:
        if (asset.media.width,asset.media.height)!=(task.output_width,task.output_height):
            raise ValueError("Asset geometry differs from task")


def validate_delivery(task,delivery,*,allowed_paths,read_blob):
    """Cheap exact structural verification; never decode, apply files or pay."""
    try:
        _delivery_scope(task,delivery,allowed_paths)
        if not callable(read_blob):
            return False
        return all(inspect_png(read_blob(asset.media.digest))==asset.media
                   for asset in delivery.assets)
    except (OSError,ValueError,TypeError,KeyError):
        return False


@dataclass(frozen=True)
class PreparedAsset:
    asset: Asset
    body: bytes


@dataclass(frozen=True)
class AssetPreflight:
    delivery_digest: str
    files: tuple[PreparedAsset,...]


def preflight_asset_delivery(task,delivery,*,expected_delivery_digest,
                             allowed_paths,read_blob,stop=lambda:False):
    """Trusted worker-only all-asset validation of exact approved CAS bytes.

    The host supplies the independently approved digest and paths. The reader
    must enforce bounded I/O and its own storage containment. No files are
    written; successful output pins the immutable bytes actually decoded.
    Cancellation returns None; invalid input raises without a partial result.
    This is neither semantic approval, workspace apply nor spending authority.
    """
    digest_value(expected_delivery_digest)
    _delivery_scope(task,delivery,allowed_paths)
    if delivery.digest!=expected_delivery_digest:
        raise ValueError("Asset delivery commitment mismatch")
    if not callable(read_blob) or not callable(stop):
        raise ValueError("Expected read-only blob reader and cancellation check")
    prepared=[]
    bodies={}
    # Finish structural verification of the entire set before decoding.
    for asset in delivery.assets:
        if stop():
            return None
        digest=asset.media.digest
        if digest not in bodies:
            body=read_blob(digest)
            if type(body) is not bytes or len(body)!=asset.media.size:
                raise ValueError("Asset blob size or type mismatch")
            bodies[digest]=body
        body=bodies[digest]
        if inspect_png(body)!=asset.media:
            raise ValueError("Asset blob differs from approved descriptor")
        prepared.append(PreparedAsset(asset,body))
    decoded=set()
    for item in prepared:
        if stop():
            return None
        if item.asset.media not in decoded:
            decode_png_worker(item.body,item.asset.media)
            decoded.add(item.asset.media)
    if stop():
        return None
    return AssetPreflight(expected_delivery_digest,tuple(prepared))
