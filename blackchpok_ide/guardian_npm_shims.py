# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: SEC-01 reject invalid or ambiguous Windows launcher target spelling.
"""Strict verification of a supported npm cmd-shim template (Node shebang only).

Unknown versions, interpreters, path spellings and templates fail closed.
Never execute a launcher to establish trust.
"""
from pathlib import Path
import re

from . import skill_security


def expected_windows_shims(target: str) -> dict[str, bytes]:
    """Return exact canonical cmd-shim templates for a simple Node executable."""
    if type(target) is not str or not 1<=len(target)<=1024:
        raise PermissionError("npm-installed-unverified-shim")
    target = target.replace("\\", "/")
    if not re.fullmatch(r"\.\./(?:@?[a-zA-Z0-9_.-]+/)+[a-zA-Z0-9_.-]+", target):
        raise PermissionError("npm-installed-unverified-shim")
    if any(part in (".", "..") or part.endswith(".")
           or re.fullmatch(r"(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])",part.split(".")[0],re.I)
           for part in target.split("/")[1:]):
        raise PermissionError("npm-installed-unverified-shim")
    win = target.replace("/", "\\")
    cmd = (
        '@ECHO off\r\n'
        'GOTO start\r\n'
        ':find_dp0\r\n'
        'SET dp0=%~dp0\r\n'
        'EXIT /b\r\n'
        ':start\r\n'
        'SETLOCAL\r\n'
        'CALL :find_dp0\r\n'
        '\r\n'
        'IF EXIST "%dp0%\\node.exe" (\r\n'
        '  SET "_prog=%dp0%\\node.exe"\r\n'
        ') ELSE (\r\n'
        '  SET "_prog=node"\r\n'
        '  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n'
        ')\r\n'
        '\r\n'
        'endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%" "%dp0%\\'
        + win + '" %*\r\n'
    )
    sh = (
        '#!/bin/sh\n'
        'basedir=$(dirname "$(echo "$0" | sed -e \'s,\\\\,/,g\')")\n'
        '\n'
        'case \x60uname\x60 in\n'
        '    *CYGWIN*|*MINGW*|*MSYS*)\n'
        '        if command -v cygpath > /dev/null 2>&1; then\n'
        '            basedir=\x60cygpath -w "$basedir"\x60\n'
        '        fi\n'
        '    ;;\n'
        'esac\n'
        '\n'
        'if [ -x "$basedir/node" ]; then\n'
        '  exec "$basedir/node"  "$basedir/' + target + '" "$@"\n'
        'else\n'
        '  exec node  "$basedir/' + target + '" "$@"\n'
        'fi\n'
    )
    ps = (
        '#!/usr/bin/env pwsh\n'
        '$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n'
        '\n'
        '$exe=""\n'
        'if ($PSVersionTable.PSVersion -lt "6.0" -or $IsWindows) {\n'
        '  # Fix case when both the Windows and Linux builds of Node\n'
        '  # are installed in the same directory\n'
        '  $exe=".exe"\n'
        '}\n'
        '$ret=0\n'
        'if (Test-Path "$basedir/node$exe") {\n'
        '  # Support pipeline input\n'
        '  if ($MyInvocation.ExpectingInput) {\n'
        '    $input | & "$basedir/node$exe"  "$basedir/' + target + '" $args\n'
        '  } else {\n'
        '    & "$basedir/node$exe"  "$basedir/' + target + '" $args\n'
        '  }\n'
        '  $ret=$LASTEXITCODE\n'
        '} else {\n'
        '  # Support pipeline input\n'
        '  if ($MyInvocation.ExpectingInput) {\n'
        '    $input | & "node$exe"  "$basedir/' + target + '" $args\n'
        '  } else {\n'
        '    & "node$exe"  "$basedir/' + target + '" $args\n'
        '  }\n'
        '  $ret=$LASTEXITCODE\n'
        '}\n'
        'exit $ret\n'
    )
    return {".cmd": cmd.encode(), "": sh.encode(), ".ps1": ps.encode()}


def verify_windows_shim(candidate: Path, root: Path, approved: dict[str, str], budget) -> str:
    relative = candidate.relative_to(root).as_posix()
    matches = [(suffix, target) for suffix in ("", ".cmd", ".ps1")
               if (not suffix or relative.endswith(suffix))
               and (target := approved.get(relative[:-len(suffix)] if suffix else relative)) is not None]
    if len(matches) != 1:
        raise PermissionError("npm-installed-unverified-shim")
    suffix, target = matches[0]
    expected = expected_windows_shims(target)[suffix]
    budget.visit(len(expected))
    actual = skill_security.read_bounded_bytes(candidate, root, limit=len(expected))
    if actual != expected:
        raise PermissionError("npm-installed-unverified-shim")
    return target
