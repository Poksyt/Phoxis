"""Finds what the patches need in a Discord.exe, by the fingerprints in fingerprints.txt (see phoxis-match/src/lib.rs
for how, and tools/fingerprints.py for making them)."""
import ctypes, os

HERE = os.path.dirname(os.path.abspath(__file__))
DLL = os.path.join(HERE, 'match.dll')


def call(function, exe, text):
    """One of match.dll's functions on an exe's bytes and a text; returns its answer."""
    fn = getattr(ctypes.CDLL(DLL), function)
    fn.restype = ctypes.c_size_t
    fn.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t]
    exe, text = bytes(exe), text.encode()
    out = ctypes.create_string_buffer(1 << 26)
    n = fn(exe, len(exe), text, len(text), out, len(out))
    if not 0 < n <= len(out):
        raise RuntimeError('could not read this Discord.exe')
    return out.raw[:n].decode()


def find(exe):
    """{name: rva or offset, (start, end) of a function, or a list of them}; what wasn't found is left out."""
    with open(os.path.join(HERE, 'fingerprints.txt'), encoding='ascii') as f:
        answer = call('phoxis_find', exe, f.read())
    out = {}
    for line in answer.splitlines():
        name, value = line.split(' ', 1)
        if value[0] == '?':
            continue
        value = tuple(int(v, 16) for v in value.split('-')) if '-' in value else int(value, 16)
        if '[' in name:
            items = out.setdefault(name.split('[')[0], [])
            if value not in items:
                items.append(value)
        else:
            out[name] = value
    return out
