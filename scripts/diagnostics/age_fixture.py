"""Minimal age v1 (X25519 recipient, ASCII armor) encryptor for test fixtures.

No age / crypto library is available offline, so this implements the format
spec (age-encryption.org/v1) from RFC 7748 X25519, RFC 8439
ChaCha20-Poly1305 and RFC 5869 HKDF-SHA256 with the standard library only.
It is a fixture generator, not production crypto: keys it prints are test
keys. Usage:
    python -I age_fixture.py PLAINTEXT_FILE OUT_FILE KEY_FILE [--seed N]
writes OUT_FILE (armored ciphertext) and KEY_FILE (AGE-SECRET-KEY-1...).
"""
import base64
import hashlib
import hmac
import os
import random
import struct
import sys

P = 2**255 - 19
A24 = 121665


def x25519(k: bytes, u: bytes) -> bytes:
    k = bytearray(k)
    k[0] &= 248
    k[31] &= 127
    k[31] |= 64
    scalar = int.from_bytes(k, "little")
    x1 = int.from_bytes(u, "little") & ((1 << 255) - 1)
    x2, z2, x3, z3, swap = 1, 0, x1, 1, 0
    for t in reversed(range(255)):
        bit = (scalar >> t) & 1
        swap ^= bit
        if swap:
            x2, x3, z2, z3 = x3, x2, z3, z2
        swap = bit
        a, b = (x2 + z2) % P, (x2 - z2) % P
        aa, bb = a * a % P, b * b % P
        e = (aa - bb) % P
        c, d = (x3 + z3) % P, (x3 - z3) % P
        da, cb = d * a % P, c * b % P
        x3 = (da + cb) ** 2 % P
        z3 = x1 * (da - cb) ** 2 % P
        x2 = aa * bb % P
        z2 = e * (aa + A24 * e) % P
    if swap:
        x2, x3, z2, z3 = x3, x2, z3, z2
    return (x2 * pow(z2, P - 2, P) % P).to_bytes(32, "little")


def _rotl(v, c):
    return ((v << c) & 0xFFFFFFFF) | (v >> (32 - c))


def _quarter(s, a, b, c, d):
    s[a] = (s[a] + s[b]) & 0xFFFFFFFF; s[d] = _rotl(s[d] ^ s[a], 16)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF; s[b] = _rotl(s[b] ^ s[c], 12)
    s[a] = (s[a] + s[b]) & 0xFFFFFFFF; s[d] = _rotl(s[d] ^ s[a], 8)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF; s[b] = _rotl(s[b] ^ s[c], 7)


def chacha20_block(key, counter, nonce):
    state = list(struct.unpack("<4I", b"expand 32-byte k")) + list(struct.unpack("<8I", key)) + [counter] + list(struct.unpack("<3I", nonce))
    s = state[:]
    for _ in range(10):
        _quarter(s, 0, 4, 8, 12); _quarter(s, 1, 5, 9, 13); _quarter(s, 2, 6, 10, 14); _quarter(s, 3, 7, 11, 15)
        _quarter(s, 0, 5, 10, 15); _quarter(s, 1, 6, 11, 12); _quarter(s, 2, 7, 8, 13); _quarter(s, 3, 4, 9, 14)
    return struct.pack("<16I", *[(x + y) & 0xFFFFFFFF for x, y in zip(s, state)])


def chacha20(key, counter, nonce, data):
    out = bytearray()
    for i in range(0, len(data), 64):
        block = chacha20_block(key, counter + i // 64, nonce)
        out += bytes(a ^ b for a, b in zip(data[i:i + 64], block))
    return bytes(out)


def poly1305(key, msg):
    r = int.from_bytes(key[:16], "little") & 0x0FFFFFFC0FFFFFFC0FFFFFFC0FFFFFFF
    s = int.from_bytes(key[16:], "little")
    acc, p = 0, (1 << 130) - 5
    for i in range(0, len(msg), 16):
        n = int.from_bytes(msg[i:i + 16] + b"\x01", "little")
        acc = (acc + n) * r % p
    return ((acc + s) & ((1 << 128) - 1)).to_bytes(16, "little")


def seal(key, nonce, plaintext):
    otk = chacha20_block(key, 0, nonce)[:32]
    ct = chacha20(key, 1, nonce, plaintext)
    pad = lambda b: b + b"\x00" * (-len(b) % 16)
    mac_data = pad(b"") + pad(ct) + struct.pack("<QQ", 0, len(ct))
    return ct + poly1305(otk, mac_data)


def hkdf(ikm, salt, info, length=32):
    prk = hmac.new(salt or b"\x00" * 32, ikm, hashlib.sha256).digest()
    out, t, i = b"", b"", 1
    while len(out) < length:
        t = hmac.new(prk, t + info + bytes([i]), hashlib.sha256).digest()
        out += t
        i += 1
    return out[:length]


CHARSET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l"


def _polymod(values):
    gen = [0x3B6A57B2, 0x26508E6D, 0x1EA119FA, 0x3D4233DD, 0x2A1462B3]
    chk = 1
    for v in values:
        top = chk >> 25
        chk = (chk & 0x1FFFFFF) << 5 ^ v
        for i in range(5):
            chk ^= gen[i] if (top >> i) & 1 else 0
    return chk


def bech32(hrp, data):
    bits, acc, out = 0, 0, []
    for b in data:
        acc = (acc << 8) | b
        bits += 8
        while bits >= 5:
            bits -= 5
            out.append((acc >> bits) & 31)
    if bits:
        out.append((acc << (5 - bits)) & 31)
    expanded = [ord(c) >> 5 for c in hrp] + [0] + [ord(c) & 31 for c in hrp]
    poly = _polymod(expanded + out + [0] * 6) ^ 1
    check = [(poly >> 5 * (5 - i)) & 31 for i in range(6)]
    return hrp + "1" + "".join(CHARSET[d] for d in out + check)


def b64(data):
    return base64.b64encode(data).decode().rstrip("=")


def wrap(text, width=64):
    return "\n".join(text[i:i + width] for i in range(0, len(text), width)) if text else ""


def encrypt(plaintext, secret, rng):
    recipient = x25519(secret, (9).to_bytes(32, "little"))
    file_key = rng(16)
    eph = rng(32)
    share = x25519(eph, (9).to_bytes(32, "little"))
    shared = x25519(eph, recipient)
    wrap_key = hkdf(shared, share + recipient, b"age-encryption.org/v1/X25519")
    body = seal(wrap_key, b"\x00" * 12, file_key)
    header = "age-encryption.org/v1\n-> X25519 " + b64(share) + "\n" + wrap(b64(body)) + "\n---"
    mac = hmac.new(hkdf(file_key, b"", b"header"), header.encode(), hashlib.sha256).digest()
    nonce = rng(16)
    payload_key = hkdf(file_key, nonce, b"payload")
    chunks, size = [], 64 * 1024
    pieces = [plaintext[i:i + size] for i in range(0, len(plaintext), size)] or [b""]
    for index, piece in enumerate(pieces):
        last = 1 if index == len(pieces) - 1 else 0
        chunks.append(seal(payload_key, index.to_bytes(11, "big") + bytes([last]), piece))
    binary = (header + " " + b64(mac) + "\n").encode() + nonce + b"".join(chunks)
    armored = base64.b64encode(binary).decode()
    return "-----BEGIN AGE ENCRYPTED FILE-----\n" + wrap(armored) + "\n-----END AGE ENCRYPTED FILE-----\n"


def main():
    args = sys.argv[1:]
    seed = None
    if "--seed" in args:
        i = args.index("--seed")
        seed = int(args[i + 1])
        del args[i:i + 2]
    source, out, key_out = args
    rng = (lambda n: random.Random(seed).randbytes(n)) if seed is not None else os.urandom
    if seed is not None:
        generator = random.Random(seed)
        rng = generator.randbytes
    secret = rng(32)
    identity = bech32("age-secret-key-", secret).upper()
    with open(source, "rb") as f:
        text = encrypt(f.read(), secret, rng)
    with open(out, "w", newline="\n") as f:
        f.write(text)
    with open(key_out, "w", newline="\n") as f:
        f.write(identity + "\n")


if __name__ == "__main__":
    main()
