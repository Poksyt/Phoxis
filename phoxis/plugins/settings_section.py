"""Settings section: adds a "Phoxis" header with "Phoxis", "Plugins" and "Backup & Restore" pages to Discord's settings sidebar.

Phoenix builds the sidebar from a static table of sections in view.rs: (header key, English header, translation hash,
page ids). Page ids are a u8 enum; 22/23/24 are staff-only pages (Experiments, Build Overrides, Developer Options)
in the "Staff Only" section, shown only with a staff flag. The plugin:
- renames that section to "Phoxis", keeps pages 22 and 23, and changes its hash so no translation replaces the name;
- makes pages 22 and 23 visible to everyone (their entries in the visibility jump table now share page 10's "yes");
- labels page 22 "Phoxis" and page 23 "Plugins" with the plain-string call that page 23 already uses.
- adds a `.phoxis` section holding: a table of Discord function RVAs for phoxis.dll (order: FN_ORDER), a new import
  directory that loads phoxis.dll, and a stub that the settings page switch jumps to for pages 22 and 23. The stub
  calls phoxis_page(out, page, window, cx), which draws the page with Discord's own building blocks.
The building blocks are found in Discord's Phoenix settings page, which uses all of them.
"""
import re, struct

import capstone
import numpy as np

from phoxis import pe

NAME = 'SettingsSection'
DESCRIPTION = 'Adds Phoxis to Discord settings'
BASE = 0x140000000
PAGE_PHOXIS, PAGE_PLUGINS, PAGE_BACKUP = 22, 23, 24
PAGE_PANEL_BUTTON = 200  # pseudo page: phoxis_page(row, 200) adds GameActivityToggle's button to the user panel
SECTION = '.phoxis'
DLL, DLL_ENTRY = 'phoxis.dll', 'phoxis_page'
FN_ORDER = ['plain', 'div', 'style1', 'style2', 'style3', 'spacing', 'spacing2', 'gap', 'pad', 'heading', 'body',
            'child_text', 'child_div', 'button', 'on_click', 'row', 'row_div', 'any_el', 'pair', 'loc1', 'loc2', 'loc3',
            'typing_route', 'frame_encode', 'alloc', 'afk_timeout', 'typing_names', 'line_shape', 'body_copy_call', 'body_copy',
            'items_center', 'text_col', 'grow1', 'grow2', 'children', 'switch_new', 'switch_on_click', 'switch_el',
            'child_button', 'child_el', 'style_of', 'button_el', 'panel_child',
            'ready_slot', 'stream_allowed', 'stream_presets', 'premium_caps',
            'call_idle', 'vol_to_pos', 'vol_scale', 'vol_clamp',
            'sci_route', 'metrics_route', 'dsn1', 'dsn2', 'sci_event', 'trust_link', 'danger_ext',
            'node_new', 'node_style', 'icon_child', 'node_id',
            'privacy_capture', 'privacy_seen', 'privacy_set']  # must match `enum F` in phoxis-dll/src/lib.rs
# after the function table: u32 count, then (u32 event index, u32 slot rva); must match `enum Ev` in phoxis-dll
GATEWAY_EVENTS = ['READY', 'MESSAGE_DELETE', 'MESSAGE_DELETE_BULK', 'RELATIONSHIP_REMOVE', 'GUILD_DELETE', 'VOICE_STATE_UPDATE',
                  'MESSAGE_CREATE', 'MESSAGE_UPDATE', 'INITIAL_GUILD', 'GUILD_CREATE', 'RELATIONSHIP_ADD',
                  'CHANNEL_CREATE', 'CHANNEL_DELETE', 'CHANNEL_RECIPIENT_REMOVE']


def _one(exe, pattern, what):
    ms = list(re.finditer(pattern, exe, re.S))
    if len(ms) != 1:
        raise RuntimeError(f'{what} not found ({len(ms)} matches): this Discord version is not supported yet')
    return ms[0]


def _code_refs(exe, target_rva):
    """File offsets of rip-relative `lea r64, [rip+disp]` instructions in .text that point at target_rva."""
    text = next(s for s in pe.headers(exe)[2] if s[0].startswith(b'.text'))
    va, size, raw = text[2], text[1], text[4]
    b = np.frombuffer(exe, np.uint8, size, raw)
    i = np.nonzero((b[1:-6] == 0x8D) & ((b[:-7] & 0xF8) == 0x48) & ((b[2:-5] & 0xC7) == 0x05))[0]
    d = (b[i + 3].astype(np.int64) | b[i + 4].astype(np.int64) << 8 | b[i + 5].astype(np.int64) << 16
         | b[i + 6].astype(np.int64) << 24)
    d = np.where(d >= 1 << 31, d - (1 << 32), d)
    hits = i[i + va + 7 + d == target_rva]
    return [int(h) + raw for h in hits]


def _str_rva(exe, s, what):
    return pe.off_to_rva(exe, _one(exe, re.escape(s), what).start())


def _rel32(exe, at_off, target_rva):
    """Write a rel32 at file offset at_off for an instruction ending at at_off + 4."""
    struct.pack_into('<i', exe, at_off, target_rva - (pe.off_to_rva(exe, at_off) + 4))


def patch_exe(exe, ctx):
    # section table entry: [show-header flag][key ptr, len][label ptr, len][hash][pages ptr, len]
    entries = [(pe.off_to_rva(exe, k.start()), e.start() - 8)
               for k in re.finditer(rb'USER_SETTINGS_STAFF_ONLY_SECTIONStaff Only\x16\x17\x18', exe)
               for e in re.finditer(re.escape(struct.pack('<QQQQ', BASE + pe.off_to_rva(exe, k.start()), 32,
                                                     BASE + pe.off_to_rva(exe, k.start()) + 32, 10)), exe)]
    if not entries:
        raise RuntimeError('staff section not found: this Discord version is not supported yet')
    for key, entry in entries:  # the sidebar and the settings search each keep a copy of the table
        label = key + 32
        exe[pe.rva_to_off(exe, label):pe.rva_to_off(exe, label) + 10] = b'Phoxis    '
        struct.pack_into('<Q', exe, entry + 0x20, 6)
        struct.pack_into('<Q', exe, entry + 0x28, 0x50484F5849530001)  # no translation has this hash
        pages = pe.rva_to_off(exe, struct.unpack_from('<Q', exe, entry + 0x30)[0] - BASE)
        assert exe[pages:pages + 3] == bytes([22, 23, 24]), 'unexpected staff pages'
        struct.pack_into('<Q', exe, entry + 0x38, 3)
    label = entries[0][0] + 32

    # visibility: lea ecx,[r9-9]; cmp ecx,0x10; ja; lea r9,[rip+table]; movsxd rcx,[r9+rcx*4]
    m = _one(exe, rb'\x41\x8d\x49\xf7\x83\xf9\x10\x77.\x4c\x8d\x0d(....)\x49\x63\x0c\x89', 'page visibility table')
    table = pe.rva_to_off(exe, pe.rip_target(exe, m.start(1)))
    yes = exe[table + 4 * (10 - 9):table + 4 * (10 - 9) + 4]
    exe[table + 4 * (PAGE_PHOXIS - 9):table + 4 * (PAGE_PHOXIS - 9) + 4] = yes
    exe[table + 4 * (PAGE_PLUGINS - 9):table + 4 * (PAGE_PLUGINS - 9) + 4] = yes
    exe[table + 4 * (PAGE_BACKUP - 9):table + 4 * (PAGE_BACKUP - 9) + 4] = yes

    # page 23 label: lea rdx,["Build Overrides"]; mov r8d,15; mov rcx,rsi; call plain_str; jmp tail
    bo = _str_rva(exe, b'Build OverridesDeveloper Options', 'Build Overrides label')
    refs = [r for r in _code_refs(exe, bo) if exe[r:r + 3] == b'\x48\x8d\x15' and exe[r + 7:r + 16] == b'\x41\xb8\x0f\x00\x00\x00\x48\x89\xf1']
    if len(refs) != 1:
        raise RuntimeError(f'Build Overrides label not found ({len(refs)} matches): this Discord version is not supported yet')
    r = refs[0]
    assert exe[r + 16] == 0xE8 and exe[r + 21] == 0xE9
    plain_str = pe.off_to_rva(exe, r + 21) + struct.unpack_from('<i', exe, r + 17)[0]
    tail = pe.off_to_rva(exe, r + 26) + struct.unpack_from('<i', exe, r + 22)[0]
    exe[pe.rva_to_off(exe, bo):pe.rva_to_off(exe, bo) + 15] = b'Plugins        '
    struct.pack_into('<I', exe, r + 9, 7)
    # page 24 label: lea rdx,["Developer Options"]; mov r8d,17; jmp to the same plain-string call
    refs = [r for r in _code_refs(exe, bo + 15) if exe[r:r + 3] == b'\x48\x8d\x15' and exe[r + 7:r + 13] == b'\x41\xb8\x11\x00\x00\x00']
    if len(refs) != 1:
        raise RuntimeError(f'Developer Options label not found ({len(refs)} matches): this Discord version is not supported yet')
    exe[pe.rva_to_off(exe, bo) + 15:pe.rva_to_off(exe, bo) + 32] = b'Backup & Restore '
    struct.pack_into('<I', exe, refs[0] + 9, 16)

    # page 22 label: replace its translated-string code with the same plain-string call
    ex = _str_rva(exe, b'ExperimentsDESKTOP_EXPERIMENTS', 'Experiments label')
    refs = [r for r in _code_refs(exe, ex) if exe[r:r + 3] == b'\x48\x8d\x05']
    refs = [r for r in refs if exe[r + 7:r + 12] == b'\x48\x8d\x4c\x24\x30']  # lea rcx,[rsp+0x30]: the label switch
    if len(refs) != 1:
        raise RuntimeError(f'Experiments label not found ({len(refs)} matches): this Discord version is not supported yet')
    c = refs[0]
    code = bytearray(b'\x48\x8d\x15\0\0\0\0' b'\x41\xb8\x06\x00\x00\x00' b'\x48\x89\xf1' b'\xe8\0\0\0\0' b'\xe9\0\0\0\0')
    exe[c:c + len(code)] = code
    _rel32(exe, c + 3, label)
    _rel32(exe, c + 17, plain_str)
    _rel32(exe, c + 22, tail)
    _add_phoxis_section(exe, plain_str)
    ctx.log(f'{NAME}: added the Phoxis section to settings')
    return exe


def _unsupported(what):
    return RuntimeError(f'{what} not found: this Discord version is not supported yet')


def _privacy_toggle(exe):
    """Settings > Activity Privacy's switches: each one's closure `{h0, h1, kind}` (a weak handle to Discord's client and
    the setting) calls set(kind, value, h0, h1, app); kind 3 is "Share my activity". Returns (setter rva, rel32 file
    offsets of the closure's call to it, rel32 file offsets of the calls that hand such a closure to a switch)."""
    pat = re.escape(bytes.fromhex('4883ec288a4110')) + rb'\x4c\x8b\x01\x4c\x8b\x51\x08\x4c\x89\x4c\x24\x20\x89\xc1\x4d\x89\xd1\xe8(....)'
    ms = list(re.finditer(pat, exe, re.S))
    if len(ms) != 1:
        raise _unsupported('activity privacy toggle')
    m = ms[0]
    closure = pe.off_to_rva(exe, m.start())
    seen = [m.start(1)]
    setter = pe.off_to_rva(exe, m.start(1)) + 4 + struct.unpack('<i', m.group(1))[0]
    capture = []
    for v in re.finditer(re.escape(struct.pack('<Q', BASE + closure) * 3), exe):  # the closure's vtable (call fns)
        vt = pe.off_to_rva(exe, v.start()) - 0x18
        for fn in {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, vt)}:
            for c in _direct_callers(exe, fn):
                b0, b1 = (pe.rva_to_off(exe, x) for x in _function(exe, c))
                for k in re.finditer(rb'(?=\xe8(....))', exe[b0:b1], re.S):  # lookahead: calls can overlap other bytes
                    at = b0 + k.start(1)
                    if pe.off_to_rva(exe, at) + 4 + struct.unpack('<i', k.group(1))[0] == fn:
                        capture.append((at, fn))
    if not capture:
        raise _unsupported('activity privacy switch')
    return setter, seen, capture


def _observer_stub(data, va, slot_name, f, target):
    """Appends a stub that calls the function phoxis.dll writes into f[slot_name] (an 8-byte slot it also appends;
    skipped while 0) with the caller's rcx, rdx, r8, r9, then jumps to target with every register and the stack as the
    caller left them. Returns the stub's rva."""
    if not f[slot_name]:  # several stubs may share one slot: phoxis.dll fills only the one the table names
        data += bytes(-len(data) % 8)
        f[slot_name] = va + len(data)
        struct.pack_into('<I', data, 12 + 4 * FN_ORDER.index(slot_name), f[slot_name])
        data += bytes(8)
    stub = va + len(data)
    c = bytearray(b'\x48\x83\x3d') + struct.pack('<i', f[slot_name] - (stub + 8)) + b'\x00'   # cmp qword [slot], 0
    c += b'\x74\x1a'                                                                       # je done
    c += b'\x51\x52\x41\x50\x41\x51\x48\x83\xec\x28'                                   # push rcx, rdx, r8, r9; sub rsp, 0x28
    c += b'\xff\x15' + struct.pack('<i', f[slot_name] - (stub + len(c) + 6))                # call [slot]
    c += b'\x48\x83\xc4\x28\x41\x59\x41\x58\x5a\x59'                                   # add rsp, 0x28; pop r9, r8, rdx, rcx
    assert len(c) == 10 + 0x1a
    c += b'\xe9' + struct.pack('<i', target - (stub + len(c) + 5))                         # done: jmp target
    data += c
    return stub


def _ready_apply(exe):
    """READY's apply step, `apply(rcx, rdx, json ptr r8, json len r9)`: every READY's JSON (the "d" object) goes
    through it. It names "READY's apply panicked in a guard..."; returns (its rva, rel32 offsets of its call sites)."""
    m = re.search(rb"READY's apply panicked in a guard", exe)
    if not m:
        raise _unsupported('READY apply text')
    fns = {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, pe.off_to_rva(exe, m.start()))}
    if len(fns) != 1:
        raise _unsupported('READY apply')
    f = fns.pop()
    sites = []
    for c in _direct_callers(exe, f):
        b0, b1 = (pe.rva_to_off(exe, x) for x in _function(exe, c))
        for k in re.finditer(rb'\xe8(....)', exe[b0:b1], re.S):
            at = b0 + k.start(1)
            if pe.off_to_rva(exe, at) + 4 + struct.unpack('<i', k.group(1))[0] == f:
                sites.append(at)
    if not sites:
        raise _unsupported('READY apply call')
    return f, sites


def _stream_quality(exe):
    """(allowed, presets): `allowed(caps, .., preset, res, fps) -> bool` is Go Live's one "may you stream this quality"
    check (Nitro / boost tier plus a table of 19 rows: res, fps, preset, flags; the table has two copies, only one is
    used by code); `presets` lists the qualities each Go Live preset tries, best first."""
    rows = bytes.fromhex('00000000' '3c000000' 'ff000001' '00000000' '00000000' '1e000000' 'ff000001' '00000000'
                         '00000000' '0f000000' 'ff000001' '00000000' '00000000' '05000000' '01000000' '00000000'
                         'a0050000' '3c000000' 'ff010200' '01000000')
    users = set()
    for t in re.finditer(re.escape(rows), exe):
        per_fn = {}
        for r in _code_refs(exe, pe.off_to_rva(exe, t.start())):
            f = _function(exe, pe.off_to_rva(exe, r))[0]
            per_fn[f] = per_fn.get(f, 0) + 1
        users |= {f for f, n in per_fn.items() if n >= 4}
    if len(users) != 1:
        raise _unsupported('stream quality check')
    presets = _one(exe, re.escape(struct.pack('<12I', 0, 15, 0, 5, 1440, 60, 1080, 60, 720, 60, 720, 30)), 'stream presets')
    return users.pop(), pe.off_to_rva(exe, presets.start())


def _premium_caps(exe):
    """PremiumCapabilities::new(out, tier, ..) (what your Nitro tier unlocks: client themes, app icons, upload size).
    Its sibling for_tier looks the same but keeps the tier in r12d, not r15d. phoxis.dll patches the `mov r15d, edx`."""
    m = _one(exe, rb'\x55\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x53\x48\x81\xec\xb8\x00\x00\x00\x48\x8d\xac\$\x80\x00\x00\x00'
             rb'\x48\xc7\x45\x30\xfe\xff\xff\xff\x44\x88\x4d\x2e\x4d\x89\xc6\x41\x89\xd7', 'premium capabilities')
    return pe.off_to_rva(exe, m.start())


def _voice_sites(exe):
    """DisableCallIdle / VolumeBooster patch sites (see phoxis-dll/src/voice.rs)."""
    out = {}
    # call idle manager's timer start: the only function that adds 180000 ms (`add rax, 0x2bf20`) and holds the 180 s default
    for m in re.finditer(rb'\x48\x05\x20\xbf\x02\x00', exe):
        beg, end = (pe.rva_to_off(exe, r) for r in _function(exe, pe.off_to_rva(exe, m.start())))
        if b'\x48\xc7\x45\xb0\xb4\x00\x00\x00' in exe[beg:end]:
            out.setdefault('call_idle', pe.off_to_rva(exe, beg))
    # volume slider curve: position (0..200) <-> volume, two tiny functions (float in, float out)
    pre = rb'\x48\x83\xec\x28\x0f\x28\xc8\x0f\x57\xc0\x0f\x2e\xc1\x73.'  # sub rsp,28; xmm1 = v; v <= 0 -> 0
    out['vol_to_pos'] = pe.off_to_rva(exe, _one(exe, pre + rb'(?:\x0f\x57\xc0)?\xf3\x0f\x5a\xc1\xf2\x0f\x5e\x05', 'volume to position').start())
    # position -> volume: inlined in newer builds, else a thunk around a double version
    out['pos_to_vol'] = pe.off_to_rva(exe, _one(
        exe, pre + rb'\xf3\x0f\x5a\xd1\xf2\x0f\x5e\x15|\x48\x83\xec\x28\xf3\x0f\x5a\xc0\xe8....\xf2\x0f\x5a\xc0\x48\x83\xc4\x28\xc3',
        'position to volume').start())
    # synced local volumes are parsed in the one function that names "localVolumes", and clamped with
    # `xorpd xmm0,xmm0; maxsd xmm0,xmm6; movapd xmm1,xmmN(=200.0); minsd xmm1,xmm0`; the movapd (5 bytes) is the site
    funcs = set()
    for m in re.finditer(rb'localVolumes', exe):
        for ref in _code_refs(exe, pe.off_to_rva(exe, m.start())):
            funcs.add(_function(exe, pe.off_to_rva(exe, ref)))
    if len(funcs) != 1 or 'call_idle' not in out:
        raise _unsupported('call idle / volume clamp')
    beg, end = (pe.rva_to_off(exe, r) for r in funcs.pop())
    ms = list(re.finditer(rb'\x66\x0f\x57\xc0\xf2\x0f\x5f\xc6\x66\x41\x0f\x28[\xc8-\xcf]\xf2\x0f\x5d\xc8', exe[beg:end]))
    if len(ms) != 1:
        raise _unsupported('volume clamp')
    out['vol_clamp'] = pe.off_to_rva(exe, beg + ms[0].start() + 8)
    out['vol_scale_sites'] = _volume_curves(exe, out['pos_to_vol'])
    out.update(_volume_limits(exe, out))
    return out


def _rip_target(i):
    """Target rva of a capstone instruction's rip-relative operand."""
    return i.address + i.size + int(i.op_str.split('rip + ')[1].split(']')[0], 16)


def _volume_limits(exe, v):
    """rel32 rvas of the 200s that cap user/stream volume, for VolumeBooster to raise (see voice.rs):
    pos_max_d: `minsd [200.0]` position clamps in the volume -> position curves;
    pos_max_f: float 200 track lengths, slider maxima and step clamps in the code that calls the curves (and slider
    maxima passed as xmm1/xmm2 by the functions it calls);
    vol_max_f: the voice engine's own `movss xmm, [200.0]; minss` volume clamp, in the functions holding the other
    copies of the curve."""
    import capstone
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    f200, d200 = struct.pack('<f', 200.0), struct.pack('<d', 200.0)

    def insns(rva):
        b0, b1 = _function(exe, rva)
        o = pe.rva_to_off(exe, b0)
        return list(md.disasm(bytes(exe[o:o + b1 - b0]), b0))

    def is_const(i, c):
        if 'rip + ' not in i.op_str:
            return False
        try:
            o = pe.rva_to_off(exe, _rip_target(i))
        except ValueError:
            return False
        return bytes(exe[o:o + len(c)]) == c

    def disp(i):
        return i.address + i.size - 4

    out = {'pos_max_d': [], 'pos_max_f': [], 'vol_max_f': []}
    curves = {_function(exe, x)[0] for x in v['vol_scale_sites']}
    for c in curves:
        out['pos_max_d'] += [disp(i) for i in insns(c) if i.mnemonic == 'minsd' and is_const(i, d200)]
    roots = set(_direct_callers(exe, v['vol_to_pos'])) | set(_direct_callers(exe, v['pos_to_vol']))
    for c in curves:
        roots |= set(_direct_callers(exe, c))
    seen = set()
    for r in sorted(roots):
        b = _function(exe, r)[0]
        if b in seen:
            continue
        seen.add(b)
        body = insns(b)
        out['pos_max_f'] += [disp(i) for i in body if i.mnemonic.endswith('ss') and is_const(i, f200)]
        for t in {int(i.op_str, 16) for i in body if i.mnemonic == 'call' and i.op_str.startswith('0x')}:
            tb = _function(exe, t)[0]
            if tb in seen:
                continue
            seen.add(tb)
            out['pos_max_f'] += [disp(i) for i in insns(tb)
                                 if i.mnemonic == 'movss' and i.op_str.startswith(('xmm1,', 'xmm2,')) and is_const(i, f200)]
    # the engine's copies of the curve: (20, 6) pairs left out of vol_scale_sites
    for m in re.finditer(rb'\xf2\x0f\x59(.)(....)\xf2\x0f\x5e(.)(....)', exe, re.S):
        if m.group(1)[0] & 0xc7 != 5 or m.group(3)[0] & 0xc7 != 5:
            continue
        r2 = pe.off_to_rva(exe, m.start(4))
        if r2 in v['vol_scale_sites']:
            continue
        o2 = pe.rva_to_off(exe, r2 + 4 + struct.unpack('<i', m.group(4))[0])
        if bytes(exe[o2:o2 + 8]) != struct.pack('<d', 6.0):
            continue
        body = insns(r2)
        for k, i in enumerate(body[:-1]):
            if i.mnemonic == 'movss' and is_const(i, f200) and body[k + 1].mnemonic == 'minss':
                out['vol_max_f'].append(disp(i))
    for k in out:
        out[k] = sorted(set(out[k]))
    if not all(out.values()):
        raise _unsupported('volume limits')
    return out


def _volume_curves(exe, pos_to_vol):
    """rel32 rvas of the 6.0 in Discord's volume curve (10^((p-1)*6/20) above 100%), in every inlined copy that serves the
    user/stream sliders: `mulsd [20.0]; divsd [6.0]` (volume -> position) in functions that clamp positions at 200.0,
    and `mulsd [6.0]; divsd [20.0]` (position -> volume) near pos_to_vol. The device sliders (max 100%) are left alone.
    shortcut: "near" is 0x10000 bytes of pos_to_vol; upgrade if a build moves the slider code apart."""
    def const(rva):
        o = pe.rva_to_off(exe, rva)
        return struct.unpack('<d', exe[o:o + 8])[0] if o is not None and 0 <= o < len(exe) - 8 else None

    def uses_200(rva):
        b0, b1 = (pe.rva_to_off(exe, x) for x in _function(exe, rva))
        for m in re.finditer(rb'\xf2[\x41\x44]?\x0f[\x10\x5d](.)(....)', exe[b0:b1], re.S):
            r = pe.off_to_rva(exe, b0 + m.start(2))
            if m.group(1)[0] & 0xc7 == 5 and const(r + 4 + struct.unpack('<i', m.group(2))[0]) == 200.0:
                return True
        return False

    sites = []
    for m in re.finditer(rb'\xf2\x0f\x59(.)(....)\xf2\x0f\x5e(.)(....)', exe, re.S):
        if m.group(1)[0] & 0xc7 != 5 or m.group(3)[0] & 0xc7 != 5:  # both rip-relative
            continue
        r1, r2 = pe.off_to_rva(exe, m.start(2)), pe.off_to_rva(exe, m.start(4))
        if r1 is None:
            continue
        pair = (const(r1 + 4 + struct.unpack('<i', m.group(2))[0]), const(r2 + 4 + struct.unpack('<i', m.group(4))[0]))
        if pair == (20.0, 6.0) and uses_200(r2):
            sites.append(r2)
        elif pair == (6.0, 20.0) and abs(r1 - pos_to_vol) < 0x10000:
            sites.append(r1)
    if len(sites) < 2:
        raise _unsupported('volume curve')
    return sites


def _rip_leas(exe, beg, end):
    """(file offset of lea, target rva) for every `lea r64,[rip+disp]` in [beg,end) rvas (byte scan, no disassembly)."""
    o0 = pe.rva_to_off(exe, beg)
    b = exe[o0:pe.rva_to_off(exe, end)]
    return [(o0 + m.start(), beg + m.start() + 7 + struct.unpack_from('<i', b, m.start() + 3)[0])
            for m in re.finditer(rb'[\x48\x4c]\x8d[\x05\x0d\x15\x1d\x25\x2d\x35\x3d]', b, re.S) if m.start() + 7 <= len(b)]


def notrack(exe):
    f = {}
    # science + metrics: the request paths are string slices; flipping the last letter makes the route not exist
    sci = _function(exe, pe.off_to_rva(exe, _code_refs(exe, _str_rva(exe, b'x-science-test', 'science header'))[0]))
    hits = [t for _, t in _rip_leas(exe, *sci) if bytes(exe[pe.rva_to_off(exe, t):][:9]) == b'/science\x00']
    if len(hits) != 1:
        raise _unsupported('science route')
    f['sci_route'] = hits[0]
    f['metrics_route'] = _str_rva(exe, b'/metrics/v2external/', 'metrics route')
    # sentry DSN hosts (two: SDK and minidump uploader)
    hosts = [m.start() for m in re.finditer(rb'@o\d+\.ingest(?:\.us)?\.sentry\.io/', exe)]
    if len(hosts) != 2:
        raise _unsupported('sentry dsn')
    f['dsn'] = [pe.off_to_rva(exe, h + 1) for h in hosts]
    # science event serializer: writes {"type":<name>,"properties":{client_send_timestamp...}}
    tail = _str_rva(exe, b',"properties":{client_send_timestamp}}', 'science event json')  # the slice itself
    refs = {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, tail)}
    if len(refs) != 1:
        raise _unsupported('science event serializer')
    f['sci_event'] = refs.pop()
    return f


def trust(exe):
    f = {}
    # dangerous-file check: the table of file extensions (&'static str, 16 bytes each), one reader
    def entry(o):
        q, l = struct.unpack_from('<QQ', exe, o)
        return 0x140000000 < q < 0x200000000 and 0 < l < 20
    readers = set()
    for pool in re.finditer(rb'cmdcntcplcrtcshdebder', exe):
        ptr = struct.pack('<Q', 0x140000000 + pe.off_to_rva(exe, pool.start()))
        for m in re.finditer(re.escape(ptr + b'\x03\x00\x00\x00\x00\x00\x00\x00'), exe):
            s = m.start()
            while entry(s - 16):
                s -= 16
            readers |= {_function(exe, pe.off_to_rva(exe, r)) for r in _code_refs(exe, pe.off_to_rva(exe, s))}
    readers = {b for b, e in readers if e - b < 0x400}  # the small `fn(ext_ptr, ext_len) -> bool`, not the URL classifier
    if len(readers) != 1:
        raise _unsupported('dangerous file extensions')
    f['danger_ext'] = readers.pop()
    # link confirm: in the open-link function (owns MALFORMED_LINK_BODY), `call check; test al,al; jne confirm;
    # call trusted; test al,al; je open`, falling through to the confirm modal. AlwaysTrust turns that je into a jmp.
    sites = set()
    for m in re.finditer(rb'MALFORMED_LINK_BODY', exe):
        for r in _code_refs(exe, pe.off_to_rva(exe, m.start())):
            b, e = (pe.rva_to_off(exe, x) for x in _function(exe, pe.off_to_rva(exe, r)))
            for k in re.finditer(rb'\xe8....\x90\x84\xc0\x75.(?:(?!\xe8).){0,60}?\xe8....\x90\x84\xc0(\x0f\x84)....', exe[b:e], re.S):
                sites.add(b + k.start(1))
    if len(sites) != 1:
        raise _unsupported('link confirmation')
    f['trust_link'] = pe.off_to_rva(exe, sites.pop())
    return f


def _function(exe, rva):
    """(begin, end) RVAs of the function containing rva, from .pdata."""
    pdata = next(sec for sec in pe.headers(exe)[2] if sec[0].startswith(b'.pdata'))
    t = np.frombuffer(exe, np.uint32, pdata[1] // 12 * 3, pdata[4]).reshape(-1, 3)
    i = int(np.searchsorted(t[:, 0], rva, 'right')) - 1
    return int(t[i, 0]), int(t[i, 1])


def _leas_and_calls(exe, beg, end):
    """[('lea', target) | ('call', target)] in order, for rip-relative leas and direct calls in [beg, end)."""
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    md.detail = True
    out = []
    for ins in md.disasm(bytes(exe[pe.rva_to_off(exe, beg):pe.rva_to_off(exe, end)]), beg):
        if ins.id == capstone.x86.X86_INS_CALL and ins.operands[0].type == capstone.x86.X86_OP_IMM:
            out.append(('call', ins.operands[0].imm))
        elif ins.id == capstone.x86.X86_INS_LEA and ins.operands[1].mem.base == capstone.x86.X86_REG_RIP:
            out.append(('lea', ins.address + ins.size + ins.operands[1].mem.disp))
    return out


def _building_blocks(exe):
    """RVAs of the GPUI building blocks, read from the calls in Discord's Phoenix settings page."""
    desc = _str_rva(exe, b'PHOENIX_SETTINGS_DESCRIPTIONphoenix_client', 'Phoenix page')
    refs = _code_refs(exe, desc)
    if len(refs) != 1:
        raise _unsupported('Phoenix page')
    beg, end = _function(exe, pe.off_to_rva(exe, refs[0]))
    seq = [(k, t) for k, t in _leas_and_calls(exe, beg, end) if t not in _memcpys(exe, beg, end)]

    def calls_after(prefix, n):
        for i, (kind, t) in enumerate(seq):
            if kind == 'lea' and bytes(exe[pe.rva_to_off(exe, t):pe.rva_to_off(exe, t) + len(prefix)]) == prefix:
                calls = [t for k, t in seq[i + 1:] if k == 'call'][:n]
                if len(calls) == n:
                    return calls
        raise _unsupported(prefix.decode())

    def lea_before_call(target, k):
        """Target of the k-th lea that comes right before a call to target (the source Location passed to div())."""
        found = [seq[i - 1][1] for i, (kind, t) in enumerate(seq) if kind == 'call' and t == target and seq[i - 1][0] == 'lea']
        return found[k]

    f = {}
    f['button'], f['on_click'] = calls_after(b'phoenix-rise-again', 2)
    _, f['row'], f['row_div'], f['any_el'], f['pair'], cd, ae = calls_after(b'DESKTOP_PHOENIX_WELCOME_REPLAY_SUBTITLE', 7)
    c = calls_after(b'PHOENIX_SETTINGS_USING_PHOENIX_NOTE', 26)
    (f['div'], f['style1'], f['style2'], f['spacing'], f['gap'], f['spacing2'], f['pad'], f['style3'],
     f['heading'], f['child_text'], f['child_div'], f['body']) = c[2], c[3], c[4], c[8], c[9], c[10], c[11], c[14], c[18], c[19], c[21], c[23]
    same = [(c[1], f['row']), (c[5], f['div']), (c[12], f['div']), (c[6], f['style1']), (c[13], f['style1']),
            (c[7], f['style2']), (c[15], f['spacing']), (c[16], f['gap']), (c[24], f['child_text']), (c[25], f['child_div']),
            (cd, f['child_div']), (ae, f['any_el']), (c[0], c[17]), (c[0], c[22])]
    if any(a != b for a, b in same):
        raise _unsupported('Phoenix page layout')
    f['loc1'], f['loc2'], f['loc3'] = (lea_before_call(f['div'], k) for k in range(3))
    # the settings row: div, style1, style3, items_center, spacing, gap, text column(title, subtitle), grow1, grow2, child_div, ...
    rc = [t for k, t in _leas_and_calls(exe, *_function(exe, f['row'])) if k == 'call']
    if rc[:3] != [f['div'], f['style1'], f['style3']] or rc[4:6] != [f['spacing'], f['gap']] or rc[9] != f['child_div']:
        raise _unsupported('settings row layout')
    f['items_center'], f['text_col'], f['grow1'], f['grow2'] = rc[3], rc[6], rc[7], rc[8]
    # row end: div.child(button) = AnyElement::new(button, location) then div.child(element)
    f['child_button'] = rc[-1]
    cb = [t for k, t in _leas_and_calls(exe, *_function(exe, f['child_button'])) if k == 'call']
    if len(cb) != 3:  # AnyElement::new, child, memcpy
        raise _unsupported('settings row button')
    f['child_el'] = cb[1]
    f['button_el'] = cb[0]  # AnyElement::new(out, button, location): GameActivityToggle turns its button into an element
    # Div::style(): &mut StyleRefinement, the first call in every Styled setter (here justify-between)
    f['style_of'] = next(t for k, t in _leas_and_calls(exe, *_function(exe, f['items_center'])) if k == 'call')
    pc = [t for k, t in _leas_and_calls(exe, *_function(exe, f['pair'])) if k == 'call']
    if pc[0] != f['div'] or pc[-2] != f['gap']:
        raise _unsupported('settings list layout')
    f['children'] = pc[-1]
    f.update(_switch(exe))
    return f


def _switch(exe):
    """Discord's leyline Switch: new(out, id, len, checked), on_click(out, switch, closure data) and AnyElement::new, from the
    overlay settings' "Enable Overlay" switch."""
    ids = _str_rva(exe, b'overlay-enableoverlay-enable-switch', 'overlay switch')
    refs = _code_refs(exe, ids)
    if len(refs) != 1:
        raise _unsupported('overlay switch')
    seq = _leas_and_calls(exe, *_function(exe, pe.off_to_rva(exe, refs[0])))
    i = seq.index(('lea', ids))
    j = seq.index(('lea', ids + 14))
    new = next(t for k, t in seq[i + 1:] if k == 'call')
    on_click = [t for k, t in seq[i:j] if k == 'call'][-1]
    name = _str_rva(exe, b'leyline::hosted::Switchleyline', 'Switch element')
    pat = re.compile(rb'\x56\x48\x81\xec..\x00\x00\x48\x89\xce\x48\x8d\x4c\x24.\x41\xb8\x58\x02\x00\x00\xe8', re.S)
    els = {b for b, _ in (_function(exe, pe.off_to_rva(exe, r)) for r in _code_refs(exe, name))
           if pat.match(bytes(exe[pe.rva_to_off(exe, b):pe.rva_to_off(exe, b) + 32]))}
    if len(els) != 1:
        raise _unsupported('Switch element')
    return {'switch_new': new, 'switch_on_click': on_click, 'switch_el': els.pop()}


def _panel_child_site(exe):
    """The user panel's render function builds the button row as row.child(mute).child(deafen).child(cog). Returns
    (file offset of the rel32 of the `call child` that adds the mute group, RVA of that child function). GameActivityToggle
    redirects that call to a stub that first adds its own button to the row (so it sits left of the mic). The deafen/mute button pair is built by one
    function (named by its element ids), whose only caller is the render function; it calls it twice (mute, then deafen):
        call pair; nop; mov byte [rbp+x], 0; mov rcx, rdi (or [rbp+x] in 101652); mov rdx, rax; call child"""
    ids = _str_rva(exe, b'user-panel-deafenuser-panel-deafen-options', 'user panel deafen button')
    pairs = {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, ids)}
    if len(pairs) != 1:
        raise _unsupported('user panel button builder')
    pair = pairs.pop()
    renders = _direct_callers(exe, pair)
    if len(renders) != 1:
        raise _unsupported('user panel render function')
    b0, b1 = (pe.rva_to_off(exe, x) for x in _function(exe, renders[0]))
    sites = [m for m in re.finditer(rb'\xe8(....)\x90\xc6\x85....\x00(?:\x48\x89\xf9|\x48\x8b\x8d....)\x48\x89\xc2\xe8(....)', exe[b0:b1], re.S)
             if pe.off_to_rva(exe, b0 + m.end(1)) + struct.unpack('<i', m.group(1))[0] == pair]
    if len(sites) != 2:
        raise _unsupported('user panel button row')
    m = sites[0]  # the first pair call is the mic group: our button goes in front of it
    at = b0 + m.start(2)
    return at, pe.off_to_rva(exe, at + 4) + struct.unpack('<i', exe[at:at + 4])[0]


def _panel_parts(exe):
    """The mana node API GameActivityToggle builds its user panel button with (see gameactivity.rs):
    node_new() -> Rc<Node>; node_id(node, str, len) -> node; node_style(&node) -> &mut StyleRefinement;
    icon_child(node, &icon) -> node.
    The mic/deafen pair builder ends its chevron with `new node; ...; icon {6, size, .., id, 1}; icon_child(node, &icon)`."""
    import capstone
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    ids = _str_rva(exe, b'user-panel-deafenuser-panel-deafen-options', 'user panel deafen button')
    pair = {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, ids)}.pop()
    b0, b1 = _function(exe, pair)
    o = pe.rva_to_off(exe, b0)
    body = list(md.disasm(bytes(exe[o:o + b1 - b0]), b0))
    calls = [(k, int(i.op_str, 16)) for k, i in enumerate(body) if i.mnemonic == 'call' and i.op_str.startswith('0x')]
    icon = [k for k, i in enumerate(body) if i.mnemonic == 'mov' and i.op_str == 'word ptr [rdx + 0x1a], 1']
    if not icon:
        raise _unsupported('user panel chevron icon')
    after = [t for k, t in calls if k > icon[0]]
    before = [t for k, t in calls if k < icon[0]]
    f = {'icon_child': after[0], 'node_new': before[-4]}
    m = re.search(rb'\x56\x48\x83\xec\x20\xe8(....)\x48\x89\xc6\x48\x8b\x40\x68\x48\x85\xc0', exe, re.S)
    if not m:
        raise _unsupported('node style')
    f['node_style'] = pe.off_to_rva(exe, m.start())
    # node.id(str, len): element id (needed for clicks): SharedString::from, then node_data(..)[0..0x20] = Some(id)
    sig = ('554881ec80000000488dac248000000048c745f8feffffff48894de8488d4da8e8 ???????? 90488b45b8488945d80f1045a8'
           '0f1145c848c745c000000000c645f701488d4de8e8 ???????? 90488945e0833802')
    pat = b'....'.join(re.escape(bytes.fromhex(x)) for x in sig.split(' ???????? '))
    ids = [pe.off_to_rva(exe, m.start()) for m in re.finditer(pat, exe, re.S)]
    if not ids:  # the same function is compiled into more than one crate; any copy does
        raise _unsupported('node id')
    f['node_id'] = ids[0]
    return f


def _memcpys(exe, beg, end):
    """memcpy as called in [beg, end) (after `mov r8d, size`): newer Phoenix
    builds call memcpy where older ones inlined `rep movsb`, so these are skipped when counting a function's calls."""
    b0, b1 = pe.rva_to_off(exe, beg), pe.rva_to_off(exe, end)
    targets = {pe.off_to_rva(exe, b0 + m.end()) + 4 + struct.unpack('<i', exe[b0 + m.end():b0 + m.end() + 4])[0]
               for m in re.finditer(rb'\x41\xb8..\x00\x00\xe8', exe[b0:b1], re.S)}
    # the CRT memcpy: mov rax,rcx; lea r10,[rip+table]; cmp r8,0xf
    memcpy = re.compile(rb'\x48\x8b\xc1\x4c\x8d\x15....\x49\x83\xf8\x0f', re.S)
    return {t for t in targets if memcpy.match(bytes(exe[pe.rva_to_off(exe, t):pe.rva_to_off(exe, t) + 14]))}


def _direct_callers(exe, target):
    """Function start RVAs (from .pdata) of every direct `call rel32` to target in .text."""
    text = next(sec for sec in pe.headers(exe)[2] if sec[0].startswith(b'.text'))
    va, size, raw = text[2], text[1], text[4]
    b = np.frombuffer(exe, np.uint8, size, raw)
    i = np.nonzero(b[:-4] == 0xE8)[0]
    d = (b[i + 1].astype(np.int64) | b[i + 2].astype(np.int64) << 8 | b[i + 3].astype(np.int64) << 16
         | b[i + 4].astype(np.int64) << 24)
    d = np.where(d >= 1 << 31, d - (1 << 32), d)
    return sorted({_function(exe, int(x) + va)[0] for x in i[i + va + 5 + d == target]})


def _frame_encoder(exe):
    """The function that turns a gateway command into its JSON frame (Vec<u8>): it calls the command serializer,
    which calls PresenceUpdate's serializer (the one that names the field "PresenceUpdate")."""
    name = _str_rva(exe, b'PresenceUpdatestatussinceactivitiesafk', 'PresenceUpdate')
    refs = _code_refs(exe, name)
    if len(refs) != 1:
        raise _unsupported('PresenceUpdate serializer')
    presence = _function(exe, pe.off_to_rva(exe, refs[0]))[0]
    prologue = re.compile(rb'\x55\x56\x57\x48\x81\xec..\x00\x00\x48\x8d\xac\x24.\x00\x00\x00', re.S)
    found = {f for c in _direct_callers(exe, presence) for f in _direct_callers(exe, c)
             if prologue.match(bytes(exe[pe.rva_to_off(exe, f):pe.rva_to_off(exe, f) + 18]))}
    if len(found) != 1:
        raise _unsupported('gateway frame encoder')
    return found.pop()


def _gateway_slots(exe):
    """[(event index, slot rva)] for the handler slots in Phoenix's gateway dispatch tables: entries of
    {&'static str name, len, handler fn}. The exe has two identical copies; both get hooked. phoxis.dll swaps each
    handler for a wrapper that calls the original."""
    text = next(sec for sec in pe.headers(exe)[2] if sec[0].startswith(b'.text'))
    in_text = lambda q: text[2] <= q - BASE < text[2] + text[1]
    anchors = []
    for m in re.finditer(rb'MESSAGE_DELETE_BULK', exe):
        for e in re.finditer(re.escape(struct.pack('<QQ', BASE + pe.off_to_rva(exe, m.start()), 19)), exe):
            if in_text(struct.unpack_from('<Q', exe, e.end())[0]):
                anchors.append(e.start())
    if not anchors:
        raise _unsupported('gateway dispatch table')
    out = []
    for anchor in anchors:
        slots = {}
        for o in range(anchor - 0x1000, anchor + 0x1000, 8):
            ptr, n, fn = struct.unpack_from('<QQQ', exe, o)
            if 3 <= n <= 64 and in_text(fn):
                try:
                    so = pe.rva_to_off(exe, ptr - BASE)
                except (ValueError, OverflowError):
                    continue
                name = bytes(exe[so:so + n])
                if re.fullmatch(rb'[A-Z0-9_]+', name):
                    slots.setdefault(name.decode(), pe.off_to_rva(exe, o + 16))
        missing = [n for n in GATEWAY_EVENTS if n not in slots]
        if missing:
            raise _unsupported('gateway handlers ' + ', '.join(missing))
        out += [(i, slots[n]) for i, n in enumerate(GATEWAY_EVENTS)]
    return out


def _page_switch(exe):
    """Settings page switch: its jump table, the code that loads phoxis_page's (out, page, window, cx) for the stub,
    and the switch's exit. Two layouts:
    - 2.0.101321: page byte at [r15+x], out and window in [rbp+x], cx in r14;
    - 2.0.101652: page byte at [r14+x], out in rbx, cx in rsi (window isn't used by phoxis_page: passed as 0)."""
    old = list(re.finditer(rb'\x48\x8b\x8d(....)\x4c\x8b\x85(....)\x4d\x89\xf1\x48\x89\xf0\xff\x15', exe, re.S))
    if len(old) == 1:
        out, window = struct.unpack('<ii', old[0].group(1) + old[0].group(2))
        beg, end = (pe.rva_to_off(exe, r) for r in _function(exe, pe.off_to_rva(exe, old[0].start())))
        ms = list(re.finditer(rb'\x41\x0f\xb6\x87(....)\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0', exe[beg:end], re.S))
        if len(ms) != 1:
            raise _unsupported('settings page switch')
        page = struct.unpack('<i', ms[0].group(1))[0]
        table = pe.rip_target(exe, beg + ms[0].start(2))
        # Build Overrides call: mov rcx,[rbp+out]; mov rdx,r14; mov rax,r8; call [rip+guard]; nop; jmp exit
        m = _one(exe, re.escape(b'\x48\x8b\x8d' + struct.pack('<i', out)) + rb'\x4c\x89\xf2\x4c\x89\xc0\xff\x15....\x90\xe9(....)',
                 'settings page exit')
        load = (b'\x48\x8b\x8d' + struct.pack('<i', out)          # mov rcx, [rbp+out]
                + b'\x41\x0f\xb6\x97' + struct.pack('<i', page)  # movzx edx, byte [r15+page]
                + b'\x4c\x8b\x85' + struct.pack('<i', window)     # mov r8, [rbp+window]
                + b'\x4d\x89\xf1')                                 # mov r9, r14
    else:
        # Build Overrides call: mov rcx,rbx; mov rdx,rsi; mov rax,r8; call [rip+guard]; nop; jmp exit
        m = _one(exe, rb'\x48\x89\xd9\x48\x89\xf2\x4c\x89\xc0\xff\x15....\x90\xe9(....)', 'settings page exit')
        beg, end = (pe.rva_to_off(exe, r) for r in _function(exe, pe.off_to_rva(exe, m.start())))
        ms = list(re.finditer(rb'\x41\x0f\xb6\x86(....)\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0', exe[beg:end], re.S))
        if len(ms) != 1:
            raise _unsupported('settings page switch')
        page = struct.unpack('<i', ms[0].group(1))[0]
        table = pe.rip_target(exe, beg + ms[0].start(2))
        load = (b'\x48\x89\xd9'                                    # mov rcx, rbx
                + b'\x41\x0f\xb6\x96' + struct.pack('<i', page)  # movzx edx, byte [r14+page]
                + b'\x45\x31\xc0'                                  # xor r8d, r8d
                + b'\x49\x89\xf1')                                 # mov r9, rsi
    exit_ = pe.off_to_rva(exe, m.end(1)) + struct.unpack('<i', m.group(1))[0]
    return table, load, exit_


def _alloc(exe, on_click):
    """Discord's allocator as alloc(size, align): the first real call in Button::on_click allocates the closure's Rc box.
    2.0.101321 calls an (align, size) wrapper there; its first real call is the (size, align) allocator."""
    def real_calls(rva):
        return [t for k, t in _leas_and_calls(exe, *_function(exe, rva)) if k == 'call' and exe[pe.rva_to_off(exe, t)] != 0xc3]
    a = real_calls(on_click)[0]
    o = pe.rva_to_off(exe, a)
    if bytes(exe[o + 6:o + 12]) == b'\x48\x89\xce\x48\x85\xd2':  # mov rsi, rcx (align); test rdx, rdx (size)
        a = real_calls(a)[0]
    return a


def _add_phoxis_section(exe, plain):
    f = _building_blocks(exe)
    f['plain'] = plain
    route = _one(exe, re.escape(b'/typing\x00external/'), 'typing route')
    f['typing_route'] = pe.off_to_rva(exe, route.start())
    f['frame_encode'] = _frame_encoder(exe)
    # afk threshold: imul rcx,rax,1000; cmp rcx,600000; mov eax,600000; cmovb rax,rcx (23 bytes; rax = ms)
    afk = _one(exe, re.escape(bytes.fromhex('4869c8e80300004881f9c0270900b8c0270900480f42c1')), 'afk timeout')
    f['afk_timeout'] = pe.off_to_rva(exe, afk.start())
    # typing indicator: lea rax,[r8-1]; cmp rax,3; jae several  (names for 1-3 typers, else "Several people")
    several = _str_rva(exe, b'SEVERAL_USERS_TYPINGaONE_USER_TYPING', 'typing indicator text')
    refs = _code_refs(exe, several)
    if len(refs) != 1:
        raise _unsupported('typing indicator')
    beg, end = (pe.rva_to_off(exe, r) for r in _function(exe, pe.off_to_rva(exe, refs[0])))
    ms = list(re.finditer(rb'\x49\x8d\x40\xff\x48\x83\xf8\x03\x73', exe[beg:end]))
    if len(ms) != 1:
        raise _unsupported('typing indicator limit')
    f['typing_names'] = pe.off_to_rva(exe, beg + ms[0].start() + 7)  # the imm8 3
    # GPUI line shaper: the only caller of the run splitter, which owns the "TextRuns do not cover" assert
    cover = _str_rva(exe, b'`TextRun`s do not cover the entire to be shaped text', 'TextRun assert')
    refs = [r for r in _code_refs(exe, cover)]
    splitters = {_function(exe, pe.off_to_rva(exe, r))[0] for r in refs}
    if len(splitters) != 1:
        raise _unsupported('text run splitter')
    shapers = _direct_callers(exe, splitters.pop())
    if len(shapers) != 1:
        raise _unsupported('line shaper')
    f['line_shape'] = shapers[0]
    # message JSON body: the CreateMessage serializer names "enforce_nonce" etc.; its one caller serializes to a Vec and
    # copies it into the request with `mov rcx,rsi; mov rdx,rdi; call copy` (rcx = out, rdx/r8 = bytes). FakeNitro
    # redirects that call to rewrite the JSON first.
    fields = _str_rva(exe, b'enforce_noncettsmessage_reference', 'message fields')
    sers = {_function(exe, pe.off_to_rva(exe, r))[0] for r in _code_refs(exe, fields)}
    encoders = {c for ser in sers for c in _direct_callers(exe, ser)}
    sites = []
    for enc in encoders:
        b0, b1 = (pe.rva_to_off(exe, x) for x in _function(exe, enc))
        sites += [b0 + m.start() + 6 for m in re.finditer(rb'\x48\x89\xf1\x48\x89\xfa\xe8', exe[b0:b1])]
    if len(sites) != 1:
        raise _unsupported('message body copy')
    f['body_copy_call'] = pe.off_to_rva(exe, sites[0])
    f['body_copy'] = f['body_copy_call'] + 5 + struct.unpack_from('<i', exe, sites[0] + 1)[0]
    f['alloc'] = _alloc(exe, f['on_click'])
    table, load, exit_ = _page_switch(exe)
    panel_site, f['panel_child'] = _panel_child_site(exe)
    f.update(_panel_parts(exe))
    ready_apply, ready_calls = _ready_apply(exe)
    f['privacy_set'], privacy_seen_calls, privacy_capture_calls = _privacy_toggle(exe)
    f['stream_allowed'], f['stream_presets'] = _stream_quality(exe)
    f['premium_caps'] = _premium_caps(exe)
    f.update(_voice_sites(exe))
    nt, tr = notrack(exe), trust(exe)
    f.update(sci_route=nt['sci_route'], metrics_route=nt['metrics_route'], dsn1=nt['dsn'][0], dsn2=nt['dsn'][1],
             sci_event=nt['sci_event'], trust_link=tr['trust_link'], danger_ext=tr['danger_ext'])

    va = pe.next_va(exe)
    f['vol_scale'] = f['ready_slot'] = f['privacy_capture'] = f['privacy_seen'] = 0  # set below
    data = bytearray(b'PHOXIS01' + struct.pack('<I', len(FN_ORDER)) + struct.pack(f'<{len(FN_ORDER)}I', *(f[k] for k in FN_ORDER)))
    slots = _gateway_slots(exe)
    data += struct.pack('<I', len(slots)) + b''.join(struct.pack('<II', i, slot) for i, slot in slots)
    data += bytes(-len(data) % 16)
    imports, iat, imports_size = pe.import_block(exe, va + len(data), DLL, DLL_ENTRY)
    imports_va = va + len(data)
    data += imports + bytes(-len(imports) % 16)
    stub = va + len(data)
    code = load + b'\xff\x15'                                    # ...; call [rip+iat]
    code += struct.pack('<i', iat - (stub + len(code) + 4))
    code += b'\xe9' + struct.pack('<i', exit_ - (stub + len(code) + 5))  # jmp exit
    data += code
    data += bytes(-len(data) % 16)
    # GameActivityToggle: replaces `call panel_child(row, mute)`: row = phoxis_page(row, 200) adds our button, then tail-calls panel_child(row, mute)
    panel_stub = va + len(data)
    pcode = bytearray(b'\x48\x83\xec\x28' b'\x48\x89\x4c\x24\x30' b'\x48\x89\x54\x24\x38')  # sub rsp,0x28; save rcx, rdx
    pcode += b'\xba' + struct.pack('<I', PAGE_PANEL_BUTTON)                                        # edx = page (rcx = row)
    pcode += b'\x49\x89\xf8\x49\x89\xf1'                         # r8 = window, r9 = cx (rdi, rsi of the render function)
    pcode += b'\xff\x15' + struct.pack('<i', iat - (panel_stub + len(pcode) + 6))                    # call [iat] phoxis_page
    # rcx = the row phoxis_page returns: `child` consumes the row and returns the new one (in 2.0.101652 it moves)
    pcode += b'\x48\x89\xc1' b'\x48\x8b\x54\x24\x38' b'\x48\x83\xc4\x28'                  # mov rcx, rax; restore rdx; add rsp,0x28
    pcode += b'\xe9' + struct.pack('<i', f['panel_child'] - (panel_stub + len(pcode) + 5))        # jmp panel_child
    data += pcode
    data += bytes(-len(data) % 8)
    # RelationshipNotifier: READY's apply call goes through a stub that first hands the JSON (r8, r9) to the function
    # phoxis.dll writes into ready_slot (nothing while it is 0), keeping every argument register as it was.
    f['ready_slot'] = va + len(data)
    struct.pack_into('<I', data, 12 + 4 * FN_ORDER.index('ready_slot'), f['ready_slot'])
    data += bytes(8)
    ready_stub = va + len(data)
    rc = bytearray(b'\x48\x83\x3d') + struct.pack('<i', f['ready_slot'] - (ready_stub + 8)) + b'\x00'  # cmp qword [slot], 0
    rc += b'\x74\x20'                                                    # je done
    rc += b'\x51\x52\x41\x50\x41\x51\x48\x83\xec\x28'                # push rcx, rdx, r8, r9; sub rsp, 0x28
    rc += b'\x4c\x89\xc1\x4c\x89\xca'                                    # mov rcx, r8; mov rdx, r9
    rc += b'\xff\x15' + struct.pack('<i', f['ready_slot'] - (ready_stub + len(rc) + 6))  # call [slot]
    rc += b'\x48\x83\xc4\x28\x41\x59\x41\x58\x5a\x59'                # add rsp, 0x28; pop r9, r8, rdx, rcx
    assert len(rc) == 10 + 0x20
    rc += b'\xe9' + struct.pack('<i', ready_apply - (ready_stub + len(rc) + 5))  # done: jmp apply
    data += rc + bytes(-len(rc) % 8)
    # GameActivityToggle: learn the "Share my activity" handle when Activity Privacy builds its switches, and see that
    # switch being flipped (so the panel button follows it)
    capture_stubs = {fn: _observer_stub(data, va, 'privacy_capture', f, fn) for fn in {fn for _, fn in privacy_capture_calls}}
    seen_stub = _observer_stub(data, va, 'privacy_seen', f, f['privacy_set'])
    # VolumeBooster: the volume curves read their 6.0 from here instead (phoxis writes 20*log10(2*multiplier) into it)
    f['vol_scale'] = va + len(data)
    struct.pack_into('<I', data, 12 + 4 * FN_ORDER.index('vol_scale'), f['vol_scale'])
    data += struct.pack('<ddff', 6.0, 200.0, 200.0, 200.0)  # curve K, position max (f64, f32), volume max (f32)
    assert pe.add_section(exe, SECTION, bytes(data), 0xE0000060) == va  # code + data, read/write/execute
    pe.set_import_dir(exe, imports_va, imports_size)
    _rel32(exe, panel_site, panel_stub)
    for site in ready_calls:
        _rel32(exe, site, ready_stub)
    for site, fn in privacy_capture_calls:
        _rel32(exe, site, capture_stubs[fn])
    for site in privacy_seen_calls:
        _rel32(exe, site, seen_stub)
    for key, slot in (('vol_scale_sites', 0), ('pos_max_d', 8), ('pos_max_f', 16), ('vol_max_f', 20)):
        for site in f[key]:
            struct.pack_into('<i', exe, pe.rva_to_off(exe, site), f['vol_scale'] + slot - (site + 4))
    toff = pe.rva_to_off(exe, table)
    for p in (PAGE_PHOXIS, PAGE_PLUGINS, PAGE_BACKUP):
        struct.pack_into('<i', exe, toff + 4 * p, stub - table)


def patch_media(exe, ctx):
    pass


def restore_media(ctx):
    pass
