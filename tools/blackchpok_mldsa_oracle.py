#!/usr/bin/env python3
# First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
# BLACKCHPOK_AI: MODULE=BLACKCHPOK-MLDSA-ORACLE; STATE=IMPLEMENTED_UNVERIFIED
# PURPOSE: independent, development-only ML-DSA review-message interoperability probe.
# BOUNDARY: synthetic ephemeral keys only; no production signer, data or network.
# HANDOFF: docs/blackchpok_handoff.md
import argparse
import hashlib
import pathlib
import subprocess
import tempfile


def blackchpok_run(executable, *args):
    return subprocess.run([str(executable), *map(str, args)], capture_output=True,
                          timeout=30, check=False)


def blackchpok_require(result):
    if result.returncode != 0:
        raise RuntimeError('OpenSSL operation failed: ' + result.stderr.decode(errors='replace'))
    return result.stdout


def blackchpok_message():
    body = (b'BLACKCHPOK:CHAIN:EXECUTION:REVIEW:v1\0' + bytes([9]) * 32
            + bytes([1]) * 32 + (7).to_bytes(8, 'big') + bytes([4, 0])
            + (258).to_bytes(16, 'big'))
    return b'BLACKCHPOK:CHAIN:ML-DSA-65:SIGNED-REVIEW:v1\0' + len(body).to_bytes(2, 'big') + body


def blackchpok_probe(executable):
    version = blackchpok_require(blackchpok_run(executable, 'version')).decode().strip()
    message = blackchpok_message()
    print(version)
    print('message_bytes=', len(message), 'sha256=', hashlib.sha256(message).hexdigest(), sep='')
    with tempfile.TemporaryDirectory(prefix='blackchpok-synthetic-') as directory:
        root = pathlib.Path(directory)
        private, other = root / 'synthetic.pem', root / 'other.pem'
        public, other_public = root / 'public.pem', root / 'other-public.pem'
        data, signature = root / 'message.bin', root / 'signature.bin'
        for secret, pub in ((private, public), (other, other_public)):
            blackchpok_require(blackchpok_run(executable, 'genpkey', '-algorithm', 'ML-DSA-65', '-out', secret))
            blackchpok_require(blackchpok_run(executable, 'pkey', '-in', secret, '-pubout', '-out', pub))
        data.write_bytes(message)
        blackchpok_require(blackchpok_run(executable, 'pkeyutl', '-sign', '-rawin', '-inkey', private, '-in', data, '-out', signature))
        signed = signature.read_bytes()
        if len(signed) != 3309:
            raise RuntimeError('Unexpected ML-DSA-65 signature length')
        def blackchpok_verify(payload, sig, key):
            data.write_bytes(payload)
            signature.write_bytes(sig)
            return blackchpok_run(executable, 'pkeyutl', '-verify', '-rawin', '-pubin', '-inkey', key, '-in', data, '-sigfile', signature)
        blackchpok_require(blackchpok_verify(message, signed, public))
        print('valid: PASS')
        prefix = len(b'BLACKCHPOK:CHAIN:ML-DSA-65:SIGNED-REVIEW:v1\0') + 2
        fields = {'outer-domain': 0, 'length': prefix-1, 'inner-domain': prefix,
                  'network': prefix+37, 'actor': prefix+69, 'nonce': prefix+108,
                  'operation': prefix+109, 'asset': prefix+110, 'amount': len(message)-1}
        cases = []
        for name, index in fields.items():
            changed = bytearray(message)
            changed[index] ^= 1
            cases.append((name, bytes(changed), signed, public))
        altered = bytearray(signed)
        altered[-1] ^= 1
        cases.extend([('signature', message, bytes(altered), public),
                      ('wrong-key', message, signed, other_public),
                      ('truncated-message', message[:-1], signed, public),
                      ('extended-message', message+b'\0', signed, public)])
        for name, payload, sig, key in cases:
            result = blackchpok_verify(payload, sig, key)
            if result.returncode != 1 or b'Signature Verification Failure' not in result.stdout:
                raise RuntimeError(f'{name}: expected explicit verification failure, rc={result.returncode}')
            print(name + ': PASS (rejected)')
        blackchpok_require(blackchpok_verify(message, signed, public))
        print(f'{len(cases)+2}/{len(cases)+2} checks passed; synthetic keys only')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description='Development-only ML-DSA-65 oracle; OpenSSL 3.5+ required')
    parser.add_argument('--openssl', required=True, type=pathlib.Path)
    args = parser.parse_args()
    if not args.openssl.is_absolute() or not args.openssl.is_file():
        parser.error('Supply an absolute path to a trusted OpenSSL executable')
    blackchpok_probe(args.openssl)
