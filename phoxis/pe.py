"""Just enough PE (Windows exe) handling to read Phoenix's tables and append a section."""
import struct


def headers(exe):
    pe = struct.unpack_from('<I', exe, 0x3c)[0]
    n = struct.unpack_from('<H', exe, pe + 6)[0]
    sec0 = pe + 24 + struct.unpack_from('<H', exe, pe + 20)[0]
    return pe, sec0, [struct.unpack_from('<8sIIII', exe, sec0 + 40 * i) for i in range(n)]


def section_names(exe):
    return [s[0].rstrip(b'\0').decode(errors='replace') for s in headers(exe)[2]]


def rva_to_off(exe, rva):
    for _, vsz, va, rsz, raw in headers(exe)[2]:
        if va <= rva < va + max(vsz, rsz):
            return rva - va + raw
    raise ValueError(f'RVA {rva:#x} is in no section')


def off_to_rva(exe, off):
    for _, vsz, va, rsz, raw in headers(exe)[2]:
        if raw <= off < raw + rsz:
            return off - raw + va
    raise ValueError(f'offset {off:#x} is in no section')


def rip_target(exe, disp_off):
    """RVA that a rip-relative disp32 at file offset disp_off points to (instruction ends right after it)."""
    return off_to_rva(exe, disp_off) + 4 + struct.unpack_from('<i', exe, disp_off)[0]


def next_va(exe):
    last = max(headers(exe)[2], key=lambda s: s[2])
    return (last[2] + max(last[1], last[3]) + 0xfff) & ~0xfff


def add_section(exe, name, data, flags=0x40000040):
    """Append a section at next_va(exe) (default: read-only data). Drops the Authenticode signature, which no longer matches."""
    pe, sec0, secs = headers(exe)
    opt = pe + 24
    va = next_va(exe)
    assert sec0 + 40 * (len(secs) + 1) <= struct.unpack_from('<I', exe, opt + 60)[0], 'no room for a section header'
    cert_off, cert_len = struct.unpack_from('<II', exe, opt + 112 + 8 * 4)
    if cert_off:
        assert cert_off + cert_len == len(exe), 'signature is not at the end of the file'
        del exe[cert_off:]
        struct.pack_into('<II', exe, opt + 112 + 8 * 4, 0, 0)
    exe += b'\0' * (-len(exe) % 0x200)
    raw = len(exe)
    exe += data + b'\0' * (-len(data) % 0x200)
    struct.pack_into('<8sIIIIIIHHI', exe, sec0 + 40 * len(secs), name.encode(), len(data), va,
                     len(exe) - raw, raw, 0, 0, 0, 0, flags)
    struct.pack_into('<H', exe, pe + 6, len(secs) + 1)
    struct.pack_into('<I', exe, opt + 56, (va + len(data) + 0xfff) & ~0xfff)  # SizeOfImage
    struct.pack_into('<I', exe, opt + 64, 0)  # CheckSum
    return va


def import_descriptors(exe):
    """The exe's import descriptors (20 bytes each), without the terminating null one."""
    opt = headers(exe)[0] + 24
    off = rva_to_off(exe, struct.unpack_from('<I', exe, opt + 112 + 8)[0])
    out = []
    while any(exe[off:off + 20]):
        out.append(bytes(exe[off:off + 20]))
        off += 20
    return out


def import_block(exe, va, dll, func):
    """Bytes for a new import directory at RVA va that adds dll!func, and the RVA of func's IAT slot.
    Call set_import_dir(exe, va, size) once the bytes are in a section at va."""
    descs = import_descriptors(exe)
    d = len(descs) + 2  # ours and the terminator
    ilt = va + 20 * d
    iat = ilt + 16
    hint = iat + 16
    name = hint + 2 + len(func) + 1
    block = bytearray(b''.join(descs))
    block += struct.pack('<IIIII', ilt, 0, 0, name, iat) + bytes(20)
    block += struct.pack('<QQ', hint, 0) + struct.pack('<QQ', hint, 0)
    block += b'\0\0' + func.encode() + b'\0' + dll.encode() + b'\0'
    return bytes(block), iat, 20 * d


def set_import_dir(exe, va, size):
    opt = headers(exe)[0] + 24
    struct.pack_into('<II', exe, opt + 112 + 8, va, size)
    struct.pack_into('<II', exe, opt + 112 + 8 * 11, 0, 0)  # bound imports would skip our new entry
    cfg_rva, cfg_size = struct.unpack_from('<II', exe, opt + 112 + 8 * 10)
    if cfg_rva and cfg_size >= 0x50:
        # DependentLoadFlags: Discord limits its imports to System32 (0x800); also allow its own folder (0x200)
        cfg = rva_to_off(exe, cfg_rva)
        flags = struct.unpack_from('<H', exe, cfg + 0x4e)[0]
        if flags & 0x800:
            struct.pack_into('<H', exe, cfg + 0x4e, flags | 0x200)
