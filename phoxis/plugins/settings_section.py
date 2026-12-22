"""Settings section: adds a "Phoxis" header with "Phoxis", "Plugins" and "Backup & Restore" pages to Discord's settings sidebar.

Phoenix builds the sidebar from a static table of sections in view.rs: (header key, English header, translation hash,
page ids). Page ids are a u8 enum; 22/23/24 are staff-only pages (Experiments, Build Overrides, Developer Options)
in the "Staff Only" section, shown only with a staff flag. The plugin:
- renames that section to "Phoxis" and changes its hash so no translation replaces the name;
- makes pages 22-24 visible to everyone (their entries in the visibility jump table now share page 10's "yes");
- labels them with the plain-string call that page 23 already uses;
- adds a `.phoxis` section holding: a table of Discord function RVAs for phoxis.dll (order: FN_ORDER), a new import
  directory that loads phoxis.dll, and stubs. The settings page switch jumps to one of them for pages 22-24; it calls
  phoxis_page(out, page, window, cx), which draws the page with Discord's own building blocks.
Where everything is in this Discord version comes from phoxis/match.py (ctx.found).
"""
import os, re, struct

import capstone
from capstone import x86

from phoxis import pe

NAME = 'SettingsSection'
DESCRIPTION = 'Adds Phoxis to Discord settings'
BASE = 0x140000000
PAGE_PHOXIS, PAGE_PLUGINS, PAGE_BACKUP = 22, 23, 24
PAGE_PANEL_BUTTON = 200  # pseudo page: phoxis_page(row, 200) adds GameActivityToggle's button to the user panel
PAGE_PANEL_HOST = 201  # pseudo page: phoxis_page(out, 201, host, card) adds MediaPlayer's card above the user panel
SECTION = '.phoxis'
DLL, DLL_ENTRY = 'phoxis.dll', 'phoxis_page'
FN_ORDER = ['plain', 'div', 'heading', 'body', 'child_text', 'child_div',
            'button', 'any_el', 'typing_route', 'frame_encode', 'login_encode_call', 'alloc', 'idle_limit', 'idle_limit_poll', 'typing_names', 'line_shape', 'glyph_layers', 'glyph_bounds', 'glyph_raster', 'guild_versions', 'body_copy_call', 'body_copy',
            'text_col', 'switch_new', 'switch_on_click', 'switch_el', 'child_button', 'child_el', 'style_of', 'panel_child',
            'ready_slot', 'stream_allowed', 'nitro_themes', 'nitro_theme_editor', 'nitro_icons', 'call_idle', 'vol_scale', 'vol_clamp',
            'sci_route', 'metrics_route', 'dsn1', 'dsn2', 'sci_event', 'trust_link', 'danger_ext',
            'node_new', 'node_style', 'icon_child', 'node_id',
            'privacy_seen', 'privacy_set', 'session_of', 'session_ids', 'theme_of', 'host_child', 'asset_slot', 'image_source', 'img', 'img_any',
            'style_default', 'canvas_any', 'deferred_any', 'anchored', 'anchored_child', 'anchored_any',
            'edit_text_call', 'edit_text', 'history_lea', 'history_parse',
            # struct offsets
            'button_click', 'button_icon', 'button_icon_only', 'button_variant', 'switch_click', 'img_style',
            # indexes into phoxis.dll's CALLER_REGS
            'host_window', 'host_app']  # must match `enum F` in phoxis-dll/src/lib.rs
OFFSETS = FN_ORDER[FN_ORDER.index('button_click'):FN_ORDER.index('host_window')]
SLOTS = ['ready_slot', 'vol_scale', 'privacy_seen', 'asset_slot']  # made here, not found in Discord
# what the volume code's numbers are: 6 dB, and 200 as the sliders' end and the highest volume
VOLUME = {'vol_scale_sites': struct.pack('<d', 6), 'pos_max_d': struct.pack('<d', 200), 'pos_max_f': struct.pack('<f', 200),
          'vol_max_f': struct.pack('<f', 200)}
# without these there are no Phoxis pages at all
CORE = ['plain', 'div', 'heading', 'body', 'child_text', 'child_div', 'button', 'any_el', 'alloc', 'text_col', 'switch_new',
        'switch_on_click', 'switch_el', 'child_button', 'child_el', 'style_of', 'button_click', 'button_icon',
        'button_icon_only', 'button_variant', 'switch_click', 'page_view', 'page_visible', 'page_label']
# everything else is optional: a feature with something missing is left off (0 in the table) and named in the log
FEATURES = {
    'MediaPlayer card and notices': ['host_child', 'host_child_call'],
    'SilentTyping': ['typing_route'],
    'IgnoreActivities and CustomRPC': ['frame_encode'],
    'IgnoreActivities when Discord reconnects': ['login_encode_call'],
    'CustomIdle': ['idle_limit', 'idle_limit_poll'],
    'TypingTweaks': ['typing_names'],
    'Red deleted messages': ['line_shape'],
    'Emoji in names with another emoji font': ['glyph_layers', 'glyph_bounds', 'glyph_raster'],
    'Server, channel and emoji names at login': ['guild_versions'],
    'FakeNitro sending': ['body_copy_call', 'body_copy'],
    'FakeNitro stream quality': ['stream_allowed'],
    'FakeNitro themes': ['nitro_themes', 'nitro_theme_editor'],
    'FakeNitro app icons': ['nitro_icons'],
    'Clean edit box': ['edit_text_call', 'edit_text'],
    'MessageLogger in channels opened later': ['history_lea', 'history_parse'],
    'DisableCallIdle': ['call_idle'],
    'VolumeBooster': ['vol_clamp', 'vol_scale_sites', 'pos_max_d', 'pos_max_f', 'vol_max_f'],
    'NoTrack': ['sci_route', 'metrics_route', 'dsn1', 'dsn2', 'sci_event'],
    'AlwaysTrust': ['trust_link', 'danger_ext'],
    'GameActivityToggle': ['panel_child', 'panel_child_call', 'node_new', 'node_style', 'icon_child', 'node_id'],
    'GameActivityToggle changing Discord\'s setting': ['privacy_set', 'privacy_changed', 'privacy_changed_call', 'session_of',
                                                   'session_ids', 'host_window', 'host_app'],
    'Tooltips in Discord\'s own colors': ['theme_of'],
    'Dragging sliders': ['style_default', 'canvas_any'],
    'MediaPlayer pictures': ['asset_lookup', 'image_source', 'img', 'img_any', 'img_style'],
    'Popups': ['deferred_any', 'anchored', 'anchored_child', 'anchored_any'],
    'RelationshipNotifier': ['ready_apply', 'ready_apply_call'],
}
# after the function table: u32 count, then (u32 event index, u32 slot rva); must match `enum Ev` in phoxis-dll
GATEWAY_EVENTS = ['READY', 'MESSAGE_DELETE', 'MESSAGE_DELETE_BULK', 'RELATIONSHIP_REMOVE', 'GUILD_DELETE', 'VOICE_STATE_UPDATE',
                  'MESSAGE_CREATE', 'MESSAGE_UPDATE', 'INITIAL_GUILD', 'GUILD_CREATE', 'RELATIONSHIP_ADD',
                  'CHANNEL_CREATE', 'CHANNEL_DELETE', 'CHANNEL_RECIPIENT_REMOVE']
# handled in other dispatch tables, far from the main ones: every {name, len, handler} entry anywhere gets hooked
GATEWAY_EVENTS_ELSEWHERE = ['USER_SETTINGS_PROTO_UPDATE']


def _unsupported(what):
    return RuntimeError(f'{what} not found: this Discord version is not supported yet')


def _rel32(exe, at, target):
    """Points the call or jump whose rel32 is at rva `at` at `target`."""
    o = pe.rva_to_off(exe, at)
    if exe[o - 1] not in (0xe8, 0xe9):
        raise RuntimeError(f'no call at {at - 1:#x}')
    struct.pack_into('<i', exe, o, target - (at + 4))


def _code(exe, rva, size):
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    md.detail = True
    o = pe.rva_to_off(exe, rva)
    return list(md.disasm(bytes(exe[o:o + size]), rva))


def _switches(code):
    """(index of its `jmp reg`, jump table rva) for each `lea t, [table]; movsxd x, [t + i*4]; add x, t; jmp x`."""
    for k, i in enumerate(code):
        if i.id == x86.X86_INS_JMP and i.operands[0].type == x86.X86_OP_REG:
            for j in reversed(code[max(0, k - 5):k]):
                if j.id == x86.X86_INS_LEA and j.operands[1].mem.base == x86.X86_REG_RIP:
                    yield k, j.address + j.size + j.operands[1].mem.disp
                    break


def patch_exe(exe, ctx):
    f, missing = _find(exe, ctx.found)
    # section table entry: [show-header flag][key ptr, len][label ptr, len][hash][pages ptr, len]
    entries = [(pe.off_to_rva(exe, k.start()), e.start() - 8)
               for k in re.finditer(rb'USER_SETTINGS_STAFF_ONLY_SECTIONStaff Only\x16\x17\x18', exe)
               for e in re.finditer(re.escape(struct.pack('<QQQQ', BASE + pe.off_to_rva(exe, k.start()), 32,
                                                     BASE + pe.off_to_rva(exe, k.start()) + 32, 10)), exe)]
    if not entries:
        raise _unsupported('staff section')
    for key, entry in entries:  # the sidebar and the settings search each keep a copy of the table
        label = key + 32
        exe[pe.rva_to_off(exe, label):pe.rva_to_off(exe, label) + 10] = b'Phoxis    '
        struct.pack_into('<Q', exe, entry + 0x20, 6)
        struct.pack_into('<Q', exe, entry + 0x28, 0x50484F5849530001)  # no translation has this hash
        pages = pe.rva_to_off(exe, struct.unpack_from('<Q', exe, entry + 0x30)[0] - BASE)
        if exe[pages:pages + 3] != bytes([22, 23, 24]):
            raise _unsupported('staff pages')
    _show_pages(exe, f['page_visible'], f['page_label'], entries[0][0] + 32)
    _add_phoxis_section(exe, f)
    ctx.log(f'{NAME}: added the Phoxis section to settings')
    if missing:
        ctx.log(f'{NAME}: not found in this Discord version, so off: ' + ', '.join(missing))
    return exe


def _find(exe, found):
    """({name: rva, offset or list of them}, [names of the features left off])."""
    f = dict(found)
    f.update(_texts(exe))
    f.update(_host_registers(exe, f))
    for k, value in VOLUME.items():  # only places that really use the number they should are changed
        f[k] = [a for a in f.get(k, ()) if _reads(exe, a, value)] or None
    for k in OFFSETS:  # each is read in several places, which have to agree: a wrong one would crash Discord
        f[k] = f[k][0] if len(f.get(k, ())) == 1 else None
    gone = [k for k in CORE if f.get(k) is None]
    if gone:
        raise _unsupported(', '.join(gone))
    missing = []
    for name, keys in FEATURES.items():
        if any(f.get(k) is None for k in keys):
            f.update(dict.fromkeys(keys, 0))
            missing.append(name)
    return f, missing


def _texts(exe):
    """Texts Discord has once (its two crash report addresses: once each)."""
    out = {}
    for text, skip, names in ((b'\n/channels/\xc0\x07/typing', 13, ['typing_route']), (b'/metrics/v2', 0, ['metrics_route']),
                              (b'@o64374.ingest.', 1, ['dsn1', 'dsn2'])):
        at = [pe.off_to_rva(exe, m.start()) + skip for m in re.finditer(re.escape(text), exe)]
        if len(at) == len(names):
            out.update(zip(names, at))
    return out


def _reads(exe, at, value):
    """Whether the number (f64 or f32, as packed) that the rel32 at rva `at` points at is `value`."""
    o = pe.rva_to_off(exe, at + 4 + struct.unpack_from('<i', exe, pe.rva_to_off(exe, at))[0])
    return exe[o:o + len(value)] == value


def _host_registers(exe, f):
    """Which preserved registers hold window and app (arguments 6 and 7) where the user panel's card is added."""
    if not f.get('host_card') or not f.get('host_child_call'):
        return {}
    code = _code(exe, f['host_card'][0], f['host_child_call'] - 1 - f['host_card'][0])
    pushes = next(n for n, i in enumerate(code) if i.id != x86.X86_INS_PUSH)
    # the frame size is loaded into eax for the stack probe, or subtracted right away
    size = next((i.operands[1].imm for i in code[pushes:] if len(i.operands) == 2 and i.operands[1].type == x86.X86_OP_IMM), None)
    base = next((i for i in code if i.id == x86.X86_INS_LEA and i.op_str.startswith('rbp, [rsp')), None)
    if size is None or base is None:
        return {}
    args = {8 * pushes + size - base.operands[1].mem.disp + 0x30: 'host_window', 8 * pushes + size - base.operands[1].mem.disp + 0x38: 'host_app'}
    out = {}
    for n, reg in enumerate((x86.X86_REG_RBX, None, x86.X86_REG_RDI, x86.X86_REG_RSI, x86.X86_REG_R12, x86.X86_REG_R13, x86.X86_REG_R14, x86.X86_REG_R15)):
        last = next((i for i in reversed(code) if reg and reg in i.regs_access()[1]), None)
        if last and last.id == x86.X86_INS_MOV and last.operands[1].type == x86.X86_OP_MEM \
                and last.operands[1].mem.base == x86.X86_REG_RBP and last.operands[1].mem.disp in args:
            out[args[last.operands[1].mem.disp]] = n
    return out


def _show_pages(exe, visible, label, phoxis):
    """Makes pages 22-24 visible (function `visible`) and names them (function `label`); `phoxis` is the rva of the
    text "Phoxis"."""
    code = _code(exe, visible[0], visible[1] - visible[0])
    # a switch on page - 9; the one with a case for every page up to 25
    tables = [t for k, t in _switches(code) if any(i.id == x86.X86_INS_CMP and i.op_str.endswith(', 0x10') for i in code[max(0, k - 6):k])]
    if len(tables) != 1:
        raise _unsupported('page visibility')
    table = pe.rva_to_off(exe, tables[0])
    for page in (PAGE_PHOXIS, PAGE_PLUGINS, PAGE_BACKUP):
        exe[table + 4 * (page - 9):table + 4 * (page - 9) + 4] = exe[table + 4 * (10 - 9):table + 4 * (10 - 9) + 4]

    code = _code(exe, label[0], label[1] - label[0])

    def uses(text):
        for k, i in enumerate(code):
            if i.id == x86.X86_INS_LEA and i.operands[1].mem.base == x86.X86_REG_RIP:
                t = i.address + i.size + i.operands[1].mem.disp
                try:
                    o = pe.rva_to_off(exe, t)
                except ValueError:
                    continue
                if exe[o:o + len(text)] == text:
                    yield k, t
    # page 23's label: lea rdx, [text]; mov r8d, len; mov rcx, out; call plain_str; jmp tail
    site = [(code[k:k + 5], t) for k, t in uses(b'Build OverridesDeveloper Options')
            if [i.mnemonic for i in code[k:k + 5]] == ['lea', 'mov', 'mov', 'call', 'jmp']]
    # page 24's: lea rdx, [text]; mov r8d, 17; jmp to the same call. Page 22's is a translated text, replaced here
    dev = [code[k + 1] for k, _ in uses(b'Developer Options') if code[k + 1].op_str == 'r8d, 0x11']
    exp = [code[k] for k, _ in uses(b'ExperimentsDESKTOP_EXPERIMENTS')]
    if len(site) != 1 or len(dev) != 1 or len(exp) != 1:
        raise _unsupported('page labels')
    (lea, size, out, call, jmp), text = site[0]
    o = pe.rva_to_off(exe, text)
    exe[o:o + 32] = b'Plugins        Backup & Restore '
    struct.pack_into('<I', exe, pe.rva_to_off(exe, size.address) + 2, 7)
    struct.pack_into('<I', exe, pe.rva_to_off(exe, dev[0].address) + 2, 16)
    at = exp[0].address
    new = b'\x48\x8d\x15' + struct.pack('<i', phoxis - (at + 7)) + b'\x41\xb8\x06\x00\x00\x00' + bytes(out.bytes)
    new += b'\xe8' + struct.pack('<i', call.operands[0].imm - (at + len(new) + 5))
    new += b'\xe9' + struct.pack('<i', jmp.operands[0].imm - (at + len(new) + 5))
    exe[pe.rva_to_off(exe, at):pe.rva_to_off(exe, at) + len(new)] = new


def _page_switch(exe, view):
    """The settings view's page switch: (its jump table, code that loads phoxis_page's (out, page, window, cx), the
    switch's exit), read from the switch itself and from page 23's case, which ends in `render(out, cx); jmp exit`."""
    code = _code(exe, view[0], view[1] - view[0])
    for k, table in _switches(code):
        page = next((i for i in reversed(code[max(0, k - 6):k]) if i.id == x86.X86_INS_MOVZX), None)
        if page is None or page.operands[1].size != 1 or page.operands[1].type != x86.X86_OP_MEM:
            continue
        case = _code(exe, table + struct.unpack_from('<i', exe, pe.rva_to_off(exe, table) + 4 * PAGE_PLUGINS)[0], 0x100)
        end = next((n for n, i in enumerate(case) if i.id == x86.X86_INS_JMP), None)
        call = next((n for n, i in enumerate(case[:end]) if i.id == x86.X86_INS_CALL and i.operands[0].type == x86.X86_OP_MEM), None)
        if end is None or call is None:
            continue
        regs = {}
        for i in case[:call]:
            if i.id == x86.X86_INS_MOV and i.operands[0].type == i.operands[1].type == x86.X86_OP_REG:
                regs[i.reg_name(i.operands[0].reg)] = i.operands[1].reg
        out, cx, base = regs['rcx'], regs['rdx'], page.operands[1].mem.base
        n = {r: [x86.X86_REG_RAX, x86.X86_REG_RCX, x86.X86_REG_RDX, x86.X86_REG_RBX, x86.X86_REG_RSP, x86.X86_REG_RBP,
                 x86.X86_REG_RSI, x86.X86_REG_RDI, x86.X86_REG_R8, x86.X86_REG_R9, x86.X86_REG_R10, x86.X86_REG_R11,
                 x86.X86_REG_R12, x86.X86_REG_R13, x86.X86_REG_R14, x86.X86_REG_R15].index(r) for r in (out, cx, base)}
        if n[base] % 8 == 4:  # rsp and r12 need another encoding
            continue
        load = bytes([0x48 | n[out] >> 3, 0x8B, 0xC8 | n[out] & 7])                                 # mov rcx, out
        load += bytes([0x40 | n[base] >> 3, 0x0F, 0xB6, 0x90 | n[base] & 7]) + struct.pack('<i', page.operands[1].mem.disp)  # movzx edx, byte [page]
        load += b'\x45\x31\xc0' + bytes([0x4C | n[cx] >> 3, 0x8B, 0xC8 | n[cx] & 7])                   # xor r8d, r8d; mov r9, cx
        return table, load, case[end].operands[0].imm
    raise _unsupported('settings page switch')


def _whole(exe, rva, n):
    """The whole instructions covering the first n bytes at rva, to run from a stub; none may use rip."""
    out = b''
    for i in _code(exe, rva, n + 16):
        if len(out) >= n:
            break
        if any(o.type == x86.X86_OP_MEM and o.mem.base == x86.X86_REG_RIP for o in i.operands) \
                or i.group(x86.X86_GRP_JUMP) or i.group(x86.X86_GRP_CALL):
            raise _unsupported('movable instructions')
        out += bytes(i.bytes)
    return out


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


# MediaPlayer's icons: Discord icons it hardly ever shows, whose pictures are replaced by these (phoxis/icons/*.svg).
# Keep in step with phoxis-dll/src/icons.rs.
ICON_CARRIERS = {'HammerRetry': 'shuffle', 'PuzzlePieceRetry': 'previous', 'PaintbrushThickRetry': 'play',
                 'PaintbrushThinRetry': 'pause', 'StickerRetry': 'next', 'WidgetsRetry': 'repeat',
                 'StageRetry': 'repeat-one', 'FlagRetry': 'open', 'CalendarRetry': 'volume-0',
                 'GroupRetry': 'volume-1', 'ThreadRetry': 'volume-2', 'UserRetry': 'volume-3',
                 'ChannelListRetry': 'game-on', 'ChatRetry': 'game-off-1', 'SlashRetry': 'game-off-2',
                 'ExperimentalGameControllerLink': 'game-off-3', 'ExperimentalGameControllerTransfer': 'game-off-4'}


def _icon_bundle(exe):
    """Discord's built-in icons: a bundle header {names ptr, count, entries ptr, count, dictionaries ptr, count,
    blob ptr, blob len}. Names are sorted {ptr, len, index} ('icons/Name.svg'); entries are {u32 start, u32 end,
    u32 size, u8 1, u8 1, u16 0}: a zstd frame at blob[start..end] compressed with the dictionary at the start of the
    blob. Returns (header file offset, {name: index})."""
    e = None
    for m in re.finditer(rb'icons/HammerRetry\.svg', exe):  # the name is in more than one table: the bundle's has {ptr, 21, index}
        for c in re.finditer(re.escape(struct.pack('<QQ', BASE + pe.off_to_rva(exe, m.start()), 21)), exe):
            if struct.unpack_from('<Q', exe, c.end())[0] < 0x10000:
                e = c
    if not e:
        raise _unsupported('icon names')
    ok = lambda o: (BASE < struct.unpack_from('<Q', exe, o)[0] < BASE + 0x20000000 and 0 < struct.unpack_from('<Q', exe, o + 8)[0] < 300
                    and struct.unpack_from('<Q', exe, o + 16)[0] < 0x10000)
    start = e.start()
    while ok(start - 24):
        start -= 24
    h = re.search(re.escape(struct.pack('<Q', BASE + pe.off_to_rva(exe, start))), exe)
    if not h:
        raise _unsupported('icon bundle header')
    hdr = h.start()
    names, count = struct.unpack_from('<QQ', exe, hdr)
    index = {}
    for k in range(count):
        ptr, n, idx = struct.unpack_from('<QQQ', exe, start + 24 * k)
        so = pe.rva_to_off(exe, ptr - BASE)
        index[bytes(exe[so:so + n]).decode()] = idx
    return hdr, index


def _replace_icons(exe, data, va):
    """Appends the carriers' new pictures to `data` (the .phoxis section at `va`) as zstd frames made with the icon
    blob's own dictionary, and points the carriers' entries at them (offsets from the blob, which ends before .phoxis;
    the blob's length is extended to reach them)."""
    import zstandard
    hdr, index = _icon_bundle(exe)
    _, _, entries, n_entries, dicts, _, blob, blob_len = struct.unpack_from('<8Q', exe, hdr)
    blob_rva, entries_off = blob - BASE, pe.rva_to_off(exe, entries - BASE)
    d0, d1 = struct.unpack_from('<II', exe, pe.rva_to_off(exe, dicts - BASE))
    bo = pe.rva_to_off(exe, blob_rva)
    comp = zstandard.ZstdCompressor(level=19, dict_data=zstandard.ZstdCompressionDict(bytes(exe[bo + d0:bo + d1])))
    folder = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'icons')
    end = blob_len
    for carrier, name in ICON_CARRIERS.items():
        idx = index.get(f'icons/{carrier}.svg')
        if idx is None or idx >= n_entries:
            raise _unsupported('icon ' + carrier)
        svg = open(os.path.join(folder, name + '.svg'), 'rb').read()
        frame = comp.compress(svg)
        start = va + len(data) - blob_rva
        data += frame
        end = max(end, start + len(frame))
        struct.pack_into('<IIIBBH', exe, entries_off + 16 * idx, start, start + len(frame), len(svg), 1, 1, 0)
    struct.pack_into('<Q', exe, hdr + 56, end)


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
    # each entry gets its own event number (phoxis.dll keeps one original handler per number): 14, 15, ...
    n = len(GATEWAY_EVENTS)
    for name in GATEWAY_EVENTS_ELSEWHERE:
        found = []
        for m in re.finditer(re.escape(name.encode()), exe):
            for e in re.finditer(re.escape(struct.pack('<QQ', BASE + pe.off_to_rva(exe, m.start()), len(name))), exe):
                fn, after = struct.unpack_from('<QQ', exe, e.end())
                if e.start() % 8 == 0 and in_text(fn) and after > BASE:  # a table entry is followed by another one
                    found.append(pe.off_to_rva(exe, e.end()))
        if len(found) != 1:
            raise _unsupported('gateway handler ' + name)
        out.append((n, found[0]))
        n += 1
    return out


def _add_phoxis_section(exe, f):
    va = pe.next_va(exe)
    f.update(dict.fromkeys(SLOTS, 0))  # set below
    data = bytearray(b'PHOXIS01' + struct.pack('<I', len(FN_ORDER)) + struct.pack(f'<{len(FN_ORDER)}I', *(f[k] for k in FN_ORDER)))
    slots = _gateway_slots(exe)
    data += struct.pack('<I', len(slots)) + b''.join(struct.pack('<II', i, slot) for i, slot in slots)
    data += bytes(-len(data) % 16)
    imports, iat, imports_size = pe.import_block(exe, va + len(data), DLL, DLL_ENTRY)
    imports_va = va + len(data)
    data += imports + bytes(-len(imports) % 16)
    stub = va + len(data)
    table, load, exit_ = _page_switch(exe, f['page_view'])
    code = load + b'\xff\x15'                                    # ...; call [rip+iat]
    code += struct.pack('<i', iat - (stub + len(code) + 4))
    code += b'\xe9' + struct.pack('<i', exit_ - (stub + len(code) + 5))  # jmp exit
    data += code
    data += bytes(-len(data) % 16)
    # GameActivityToggle: replaces `call panel_child(row, mute)`: row = phoxis_page(row, 200) adds our button, then tail-calls panel_child(row, mute)
    panel_stub = va + len(data)
    pcode = bytearray(b'\x48\x83\xec\x28' b'\x48\x89\x4c\x24\x30' b'\x48\x89\x54\x24\x38')  # sub rsp,0x28; save rcx, rdx
    pcode += b'\xba' + struct.pack('<I', PAGE_PANEL_BUTTON)                                        # edx = page (rcx = row)
    pcode += b'\xff\x15' + struct.pack('<i', iat - (panel_stub + len(pcode) + 6))                    # call [iat] phoxis_page
    # rcx = the row phoxis_page returns: `child` consumes the row and returns the new one (it moves)
    pcode += b'\x48\x89\xc1' b'\x48\x8b\x54\x24\x38' b'\x48\x83\xc4\x28'                  # mov rcx, rax; restore rdx; add rsp,0x28
    pcode += b'\xe9' + struct.pack('<i', f['panel_child'] - (panel_stub + len(pcode) + 5))        # jmp panel_child
    data += pcode
    data += bytes(-len(data) % 16)
    # MediaPlayer: replaces `call child(out, host, &card)` with phoxis_page(out, 201, host, &card), which adds the
    # player's card to the host first and then the user panel's card, returning out
    host_stub = va + len(data)
    hcode = bytearray(b'\x4d\x89\xc1' b'\x49\x89\xd0')                       # mov r9, r8 (card); mov r8, rdx (host)
    hcode += b'\xba' + struct.pack('<I', PAGE_PANEL_HOST)                     # edx = page (rcx = out)
    hcode += b'\xff\x25' + struct.pack('<i', iat - (host_stub + len(hcode) + 6))  # jmp [iat] phoxis_page
    data += hcode
    if f['host_child_call']:
        _rel32(exe, f['host_child_call'], host_stub)
    _replace_icons(exe, data, va)
    data += bytes(-len(data) % 8)
    # MediaPlayer's icons: the asset lookup first asks the function phoxis.dll writes into asset_slot,
    # fn(out, path, len) -> bool; true: it filled `out` (the lookup returns it), false: the lookup runs as before
    f['asset_slot'] = va + len(data)
    struct.pack_into('<I', data, 12 + 4 * FN_ORDER.index('asset_slot'), f['asset_slot'])
    data += bytes(8)
    lookup = f['asset_lookup']
    start = _whole(exe, lookup, 14) if lookup else b''  # what the jump to the stub overwrites
    asset_stub = va + len(data)
    ac = bytearray(b'\x48\x83\x3d') + struct.pack('<i', f['asset_slot'] - (asset_stub + 8)) + b'\x00'  # cmp qword [slot], 0
    ac += b'\x74\x22'                                                                  # je original
    ac += b'\x51\x52\x41\x50\x41\x51\x48\x83\xec\x28'                          # push rcx, rdx, r8, r9; sub rsp, 0x28
    ac += b'\xff\x15' + struct.pack('<i', f['asset_slot'] - (asset_stub + len(ac) + 6))  # call [slot]
    ac += b'\x48\x83\xc4\x28\x41\x59\x41\x58\x5a\x59'                          # add rsp, 0x28; pop r9, r8, rdx, rcx
    ac += b'\x84\xc0\x74\x04\x48\x89\xc8\xc3'                                    # test al, al; je original; mov rax, rcx; ret
    ac += start                                                                         # original: the replaced instructions
    ac += b'\xe9' + struct.pack('<i', lookup + len(start) - (asset_stub + len(ac) + 5))  # jmp to the rest of the lookup
    data += ac
    if lookup:
        lo = pe.rva_to_off(exe, lookup)
        exe[lo:lo + len(start)] = b'\xe9' + struct.pack('<i', asset_stub - (lookup + 5)) + b'\x90' * (len(start) - 5)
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
    rc += b'\xe9' + struct.pack('<i', f['ready_apply'] - (ready_stub + len(rc) + 5))  # done: jmp apply
    data += rc + bytes(-len(rc) % 8)
    # GameActivityToggle: sees Activity Privacy's switches being flipped (so the panel button follows "Share my activity")
    seen_stub = _observer_stub(data, va, 'privacy_seen', f, f['privacy_changed'])
    # VolumeBooster: the volume curves read their 6.0 from here instead (phoxis writes 20*log10(2*multiplier) into it)
    f['vol_scale'] = va + len(data)
    struct.pack_into('<I', data, 12 + 4 * FN_ORDER.index('vol_scale'), f['vol_scale'])
    data += struct.pack('<ddff', 6.0, 200.0, 200.0, 200.0)  # curve K, position max (f64, f32), volume max (f32)
    assert pe.add_section(exe, SECTION, bytes(data), 0xE0000060) == va  # code + data, read/write/execute
    pe.set_import_dir(exe, imports_va, imports_size)
    if f['panel_child_call']:
        _rel32(exe, f['panel_child_call'], panel_stub)
    if f['ready_apply_call']:
        _rel32(exe, f['ready_apply_call'], ready_stub)
    if f['privacy_changed_call']:
        _rel32(exe, f['privacy_changed_call'], seen_stub)
    for key, slot in (('vol_scale_sites', 0), ('pos_max_d', 8), ('pos_max_f', 16), ('vol_max_f', 20)):
        for site in f[key] or ():
            struct.pack_into('<i', exe, pe.rva_to_off(exe, site), f['vol_scale'] + slot - (site + 4))
    toff = pe.rva_to_off(exe, table)
    for p in (PAGE_PHOXIS, PAGE_PLUGINS, PAGE_BACKUP):
        struct.pack_into('<i', exe, toff + 4 * p, stub - table)


def patch_media(exe, ctx):
    pass


def restore_media(ctx):
    pass
