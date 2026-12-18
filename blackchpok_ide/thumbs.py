# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-05/06 restore bounded native GIF preview and verify cache revision after read.
"""Малі іконки зображень: прев'ю прикріплених файлів у композері.

Навіщо окремий модуль. Донедавну смуга прикріплень показувала лише рядок
«🖼 shot.png»: користувач не бачив, ЩО саме він прикріпив. Прикріпити не
той скріншот було легко, а помітити це — лише після відповіді моделі.

Тепер кожне прикріплене зображення показується МАЛОЮ ІКОНКОЮ (як у
сучасних агентних редакторах). Правила прості й чесні:

1. **PNG і GIF** Tk декодує сам (``tk.PhotoImage``) — без залежностей, і
   для 4K-скриншота це швидко, бо декодує C-код Tk, а не Python.
2. **JPEG, WebP, BMP** Tk НЕ читає (перевірено на Tk 9.0.4: усі три дають
   ``couldn't recognize data in image file``). Для них потрібен Pillow —
   він у проєкті НЕобов'язковий (див. ``requirements.txt``). Якщо Pillow
   немає, модуль чесно повертає ``None``, і інтерфейс малює запасний
   значок 🖼 з іменем файлу замість вигаданої «картинки».
3. **PPM-трюк не працює**: ``tk.PhotoImage(data=…)`` приймає PNG-байти,
   але ``data=`` з PPM відхиляє («couldn't recognize image data»), тож
   конвертувати через власний кодер нема сенсу — тільки PNG.

Модуль не тягне tkinter на імпорті: ``tkinter`` і ``PIL`` підвантажуються
всередині функцій. Завдяки цьому його можна перевіряти тестом без вікна.
"""

from __future__ import annotations

import io
import logging
import struct
import warnings
from pathlib import Path
from typing import Any, Optional

LOG = logging.getLogger("blackchpok.thumbs")

#: Сторона іконки в пікселях. 44 px читабельні на 150–200 % масштабі
#: Windows і не роблять смугу прикріплень вищою за рядок композера.
THUMB_PX = 44

#: Скільки іконок тримаємо в кеші панелі (більше — кеш чиститься).
CACHE_LIMIT = 64
MAX_IMAGE_BYTES=32*1024*1024
MAX_IMAGE_PIXELS=24_000_000
MAX_IMAGE_SIDE=16384


def _suffix(path: Path) -> str:
    return path.suffix.lower()


def pillow_available() -> bool:
    """Чи встановлено Pillow (потрібен лише для JPEG/WebP/BMP)."""
    try:
        import PIL  # noqa: F401 - перевірка наявності
    except Exception:                                    # noqa: BLE001
        return False
    return True


def can_show(path: Path | str) -> bool:
    """Чи можна взагалі показати іконку цього файлу.

    Використовується інтерфейсом, щоб заздалегідь знати, малювати
    картинку чи запасний значок — без спроби декодування на кожен
    малюнок смуги.
    """
    target = Path(path)
    if _suffix(target) in (".png",".gif"):
        return True
    if _suffix(target) in (".jpg",".jpeg",".webp",".bmp"):
        return pillow_available()
    return False


def _size_allowed(width,height):
    return 0<width<=MAX_IMAGE_SIDE and 0<height<=MAX_IMAGE_SIDE and width*height<=MAX_IMAGE_PIXELS


def _read_image(target):
    from .skill_security import read_bounded_bytes
    return read_bounded_bytes(target,target.parent,limit=MAX_IMAGE_BYTES)


def _gif_first_frame(raw):
    """Return a bounded standalone first frame for preview, not animation."""
    if len(raw)<14 or raw[:6] not in (b"GIF87a",b"GIF89a"):
        return None
    width,height=struct.unpack_from("<HH",raw,6)
    if not _size_allowed(width,height):
        return None
    packed=raw[10]
    pos=13+(3*(2**((packed&7)+1)) if packed&128 else 0)

    def blocks(offset):
        while offset<len(raw):
            length=raw[offset]
            offset+=1
            if not length:
                return offset
            offset+=length
        raise ValueError("Truncated GIF subblocks")

    try:
        while pos<len(raw):
            kind=raw[pos]
            pos+=1
            if kind==0x21:  # extension label and bounded subblocks
                if pos>=len(raw):
                    return None
                pos=blocks(pos+1)
            elif kind==0x2c:
                if pos+9>len(raw):
                    return None
                left,top,w,h,flags=struct.unpack_from("<HHHHB",raw,pos)
                if not _size_allowed(w,h) or left+w>width or top+h>height:
                    return None
                pos+=9+(3*(2**((flags&7)+1)) if flags&128 else 0)
                if pos>=len(raw) or not 2<=raw[pos]<=8:
                    return None
                end=blocks(pos+1)
                return raw[:end]+b";"
            else:
                return None
    except (ValueError,struct.error):
        return None
    return None


def _preview(raw,max_px):
    if raw.startswith((b"GIF87a",b"GIF89a")):
        raw=_gif_first_frame(raw)
        if raw is None:
            return None
    try:
        from PIL import Image
        with warnings.catch_warnings():
            warnings.simplefilter("error",Image.DecompressionBombWarning)
            with Image.open(io.BytesIO(raw),formats=("PNG","GIF","JPEG","WEBP","BMP")) as image:
                if not _size_allowed(*image.size):
                    return None
                with image.convert("RGBA") as copy:
                    copy.thumbnail((max_px,max_px))
                    with io.BytesIO() as buffer:
                        copy.save(buffer,format="PNG")
                        return buffer.getvalue()
    except ImportError:
        return None
    except (OSError,ValueError,MemoryError,Image.DecompressionBombError,Image.DecompressionBombWarning):
        return None


def preview_png_bytes(path: Path | str, max_px: int = THUMB_PX) -> Optional[bytes]:
    """PNG-байти зменшеної копії — через Pillow, без tkinter.

    Потрібно для форматів, які Tk не читає. Повертає ``None``, якщо Pillow
    немає або файл пошкоджений: інтерфейс тоді покаже запасний значок, а
    не порожнє місце.
    """
    try:
        if type(max_px) is not int or not 1<=max_px<=512:
            return None
        return _preview(_read_image(Path(path)),max_px)
    except (OSError,ValueError,TypeError):
        return None


def _fit_step(width: int, height: int, max_px: int) -> int:
    """У скільки разів зменшити (цілочисельно, без втрати якості)."""
    longest = max(int(width or 0), int(height or 0))
    limit = max(1, int(max_px))
    if longest <= limit:
        return 1
    # ``subsample`` приймає лише ціле: беремо найменший крок, за якого
    # результат усе ще більший за межу, і додаємо одиницю.
    return (longest+limit-1)//limit


def _photo_from_tk(widget: Any, raw: bytes, max_px: int):
    """PNG/GIF fallback for installations without Pillow."""
    import tkinter as tk
    if raw.startswith((b"GIF87a",b"GIF89a")):
        raw=_gif_first_frame(raw)
        if raw is None:
            return None
        fmt="gif"
    elif (len(raw)>=33 and raw[:8]==b"\x89PNG\r\n\x1a\n"
          and raw[8:16]==b"\x00\x00\x00\x0dIHDR"
          and _size_allowed(*struct.unpack(">II",raw[16:24]))):
        fmt="png"
    else:
        return None
    try:
        photo=tk.PhotoImage(master=widget,data=raw,format=fmt)
    except tk.TclError as exc:
        LOG.debug("Tk image decode failed: %s", type(exc).__name__)
        return None
    step = _fit_step(photo.width(), photo.height(), max_px)
    if step <= 1:
        return photo
    try:
        return photo.subsample(step, step)
    except tk.TclError:
        return None


def _photo_from_png_bytes(widget: Any, data: bytes):
    """``tk.PhotoImage`` з готових PNG-байтів."""
    import tkinter as tk

    try:
        return tk.PhotoImage(master=widget, data=data)
    except tk.TclError as exc:
        LOG.debug("Tk не прочитав PNG-байти: %s", exc)
        return None


def load(widget: Any, path: Path | str, *, max_px: int = THUMB_PX,
         cache: Optional[dict] = None):
    """``tk.PhotoImage`` з іконкою файлу (``None`` — показати значок).

    ``cache`` — словник панелі: ключ містить шлях і ``mtime``, тож
    перемальовування смуги не декодує той самий файл удруге. Кеш саме
    зовнішній, а не модульний: ``PhotoImage`` належить конкретному
    інтерпретатору Tk, і після ``destroy()`` глобальний кеш віддавав би
    «мертві» картинки (у тестах це виглядає як випадкове падіння).
    """
    target=Path(path)
    if type(max_px) is not int or not 1<=max_px<=512:
        return None
    try:
        info=target.lstat()
        stamp=(info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)
    except OSError:
        return None
    key=(str(target.absolute()),stamp,max_px,id(widget.tk))
    if cache is not None and key in cache:
        return cache[key]
    try:
        raw=_read_image(target)
        current=target.lstat()
        if stamp!=(current.st_dev,current.st_ino,current.st_size,current.st_mtime_ns,current.st_ctime_ns):
            return None
    except (OSError,ValueError):
        return None
    data=_preview(raw,max_px)
    photo=_photo_from_png_bytes(widget,data) if data else None
    if photo is None and not pillow_available() and _suffix(target) in (".png",".gif"):
        photo=_photo_from_tk(widget,raw,max_px)
    if cache is not None and photo is not None:
        if len(cache) >= CACHE_LIMIT:
            cache.clear()
        cache[key] = photo
    return photo


__all__ = [
    "CACHE_LIMIT",
    "THUMB_PX",
    "can_show",
    "load",
    "pillow_available",
    "preview_png_bytes",
]
