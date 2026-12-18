"""EmojiReplace: swaps Discord Phoenix's Twemoji for Apple emoji (up to Unicode 17 / iOS 26.4).

Phoenix keeps emoji in two places:
- messages and the message box: Twemoji SVGs packed in Discord.exe as zstd chunks, found through an
  entry table (name, chunk, offset, length) and a chunk table (start/end relative to a blob base);
- the emoji picker: 80px Twemoji sprite sheets it downloads and caches in phoenix/media, one file
  per URL, named sha256(url).
Images come from iamcal/emoji-data, pinned to one commit so every install gets the same set.
"""
import base64, hashlib, io, json, os, re, shutil, struct, urllib.request

import numpy as np
import zstandard
from PIL import Image

from phoxis import pe

NAME = 'EmojiReplace'
DESCRIPTION = 'Replaces Twemoji with Apple emoji'
EMOJI_DATA = 'https://raw.githubusercontent.com/iamcal/emoji-data/e77759c296ed37beb0dbd63908b43d8619509c6d/'
ASSETS = ('emoji.json', 'sheet_apple_64.png', 'sheet_twitter_64.png')
SECTION = '.phxemo'


def norm(cp):
    return cp.lower().replace('-fe0f', '').replace('fe0f-', '')


def _assets(ctx):
    os.makedirs(ctx.cache, exist_ok=True)
    for f in ASSETS:
        p = os.path.join(ctx.cache, f)
        if not os.path.exists(p):
            ctx.log(f'Downloading {f}')
            urllib.request.urlretrieve(EMOJI_DATA + f, p + '.part')
            os.replace(p + '.part', p)
    data = json.load(open(os.path.join(ctx.cache, 'emoji.json'), encoding='utf-8'))
    sheets = {p: Image.open(os.path.join(ctx.cache, f'sheet_{p}_64.png')).convert('RGBA') for p in ('apple', 'twitter')}
    cells = {p: {} for p in sheets}
    for e in data:
        for v in [e, *(e.get('skin_variations') or {}).values()]:
            for p in sheets:
                if v.get('has_img_' + p):  # sheet cells are 64px with 1px padding
                    x, y = v['sheet_x'] * 66 + 1, v['sheet_y'] * 66 + 1
                    cells[p][norm(v['unified'])] = sheets[p].crop((x, y, x + 64, y + 64))
    return cells['apple'], cells['twitter']


def _find(exe, pattern, what):
    ms = list(re.finditer(pattern, exe, re.S))
    if len(ms) != 1:
        raise RuntimeError(f'{what} not found ({len(ms)} matches): this Discord version is not supported yet')
    return ms[0]


def patch_exe(exe, ctx):
    apple, _ = _assets(ctx)
    # cmp rdx, N-1; ja; imul rax, rdx, 0x14 (2.0.101652: lea rax, [rdx+rdx*4]); lea rcx, [entries]
    m = _find(exe, rb'\x48\x81\xfa(....)\x0f\x87....(?:\x48\x6b\xc2\x14|\x48\x8d\x04\x92)\x48\x8d\x0d(....)', 'emoji entry table')
    n_entries = struct.unpack('<I', m.group(1))[0] + 1
    entries_off = pe.rva_to_off(exe, pe.rip_target(exe, m.start(2)))
    # imul rdx, rax, 0xc; lea rax, [chunks]; ... lea rdx, [blob]
    # (2.0.101652: lea rcx, [rax+rax*2]; lea rdx, [chunks]; mov eax, [rdx+rcx*4]; ... lea rdx, [blob]; add rdx, rax)
    m = _find(exe, rb'(?:\x48\x6b\xd0\x0c\x48\x8d\x05(....)\x8b\x0c\x02|\x48\x8d\x0c\x40\x48\x8d\x15(....)\x8b\x04\x8a)'
                   rb'.{0,40}?\x48\x8d\x15(....)\x48\x01(?:\xca|\xc2)', 'emoji chunk table')
    chunk_ref = m.start(1) if m.group(1) else m.start(2)
    chunks_off = pe.rva_to_off(exe, pe.rip_target(exe, chunk_ref))
    blob_rva = pe.rip_target(exe, m.start(3))
    blob_off = pe.rva_to_off(exe, blob_rva)
    # mov eax,[rcx]; mov edx,[rcx+4]; lea rcx,[..]; mov [rsp+20],rcx; lea r8,[names]; mov r9d, len
    # (2.0.101652 slices it inline: lea rax, [names]; add rax, r8; sub r9, r8)
    m = _find(exe, rb'\x8b\x01\x8b\x51\x04\x48\x8d\x0d....\x48\x89\x4c\x24\x20\x4c\x8d\x05(....)\x41\xb9'
                   rb'|\x48\x8d\x05(....)\x4c\x01\xc0\x4d\x29\xc1', 'emoji name table')
    names_off = pe.rva_to_off(exe, pe.rip_target(exe, m.start(1) if m.group(1) else m.start(2)))

    entries = [list(struct.unpack_from('<IIIHHI', exe, entries_off + 20 * i)) for i in range(n_entries)]
    chunks = [list(struct.unpack_from('<III', exe, chunks_off + 12 * i)) for i in range(max(e[3] for e in entries) + 1)]
    dz, cz = zstandard.ZstdDecompressor(), zstandard.ZstdCompressor(level=19)
    plain = [dz.decompress(bytes(exe[blob_off + s:blob_off + e]), max_output_size=size) for s, e, size in chunks]

    new_plain = [bytearray() for _ in chunks]
    replaced = 0
    for e in entries:
        ns, ne, o, c, _, ln = e
        svg = plain[c][o:o + ln]
        key = norm(exe[names_off + ns:names_off + ne].decode())
        if key in apple:
            png = io.BytesIO()
            apple[key].save(png, 'PNG')
            b64 = base64.b64encode(png.getvalue()).decode()
            svg = ('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 36 36">'
                   f'<image width="36" height="36" href="data:image/png;base64,{b64}" xlink:href="data:image/png;base64,{b64}"/></svg>').encode()
            replaced += 1
        e[2], e[5] = len(new_plain[c]), len(svg)
        new_plain[c] += svg

    va, data = pe.next_va(exe), bytearray()
    for i, p in enumerate(new_plain):
        comp = cz.compress(bytes(p))
        start = va + len(data) - blob_rva  # offsets stay relative to the original blob base
        assert 0 <= start and start + len(comp) < 2 ** 32
        chunks[i] = [start, start + len(comp), len(p)]
        data += comp
    # phoxis.dll switches EmojiReplace on and off by writing either table set back (see emoji.rs):
    # blob = u32 entries rva, u32 entries len, u32 chunks rva, u32 chunks len, original entries+chunks, Apple ones;
    # the section ends with b'PHXEMO01' + u64 offset of the blob in the section
    orig = bytes(exe[entries_off:entries_off + 20 * n_entries]) + bytes(exe[chunks_off:chunks_off + 12 * len(chunks)])
    apple = b''.join(struct.pack('<IIIHHI', *e) for e in entries) + b''.join(struct.pack('<III', *c) for c in chunks)
    blob_at = len(data)
    data += struct.pack('<IIII', pe.off_to_rva(exe, entries_off), 20 * n_entries, pe.off_to_rva(exe, chunks_off), 12 * len(chunks))
    data += orig + apple + b'PHXEMO01' + struct.pack('<Q', blob_at)
    assert pe.add_section(exe, SECTION, bytes(data)) == va
    for i, e in enumerate(entries):
        struct.pack_into('<IIIHHI', exe, entries_off + 20 * i, *e)
    for i, c in enumerate(chunks):
        struct.pack_into('<III', exe, chunks_off + 12 * i, *c)

    # read the first emoji back through the patched tables
    s, end, size = chunks[entries[0][3]]
    sec_off = pe.rva_to_off(exe, va)
    back = dz.decompress(bytes(exe[sec_off + s + blob_rva - va:sec_off + end + blob_rva - va]), max_output_size=size)
    assert back[entries[0][2]:entries[0][2] + entries[0][5]].startswith(b'<svg')
    ctx.log(f'{NAME}: replaced {replaced}/{n_entries} message emoji')
    return exe


def _sheet_urls(exe):
    """The picker's sprite sheet URLs; Discord caches each under sha256(url) when a category is first shown."""
    return sorted(set(re.findall(rb'https://cdn\.discordapp\.com/assets/content/[0-9a-f]{64}\.png(?=spritesheet)', exe)))


def _cached(media):
    """{sha256(url): [cache file paths]} for every file in Discord's media cache."""
    out = {}
    for r, _, fs in os.walk(media):
        for f in fs:
            out.setdefault(f[:64], []).append(os.path.join(r, f))
    return out


def _png_at(raw):
    """Offset of the PNG in a cache file (after Discord's LDHTTP1 header), or -1."""
    return raw.find(b'\x89PNG\r\n\x1a\n')


def _write_body(path, png):
    """Keeps the cache file's header and swaps its PNG body."""
    raw = open(path, 'rb').read()
    at = _png_at(raw)
    if at >= 0:
        open(path, 'wb').write(raw[:at] + png)


def patch_media(exe, ctx):
    """Redraws all of the picker's sprite sheets with Apple emoji (each 80px cell is matched to a Twemoji image to learn
    its emoji). Both versions are kept as backup/<install>/media(-apple)/<sha256(url)>.png; phoxis.dll swaps them into
    Discord's cache, also for sheets Discord downloads later."""
    F = 32

    def feat(im):  # grey-backed thumbnail as a vector
        bg = Image.new('RGBA', im.size, (128, 128, 128, 255))
        return np.asarray(Image.alpha_composite(bg, im.convert('RGBA')).convert('RGB').resize((F, F), Image.BILINEAR), np.float32).ravel()

    matcher = []

    def match():  # the emoji images, loaded only when a sheet has to be drawn
        if not matcher:
            apple, twitter = _assets(ctx)
            keys = [k for k in twitter if k in apple]
            tw = np.stack([feat(twitter[k]) for k in keys])
            matcher.extend([apple, keys, tw, (tw ** 2).sum(1)])
        return matcher

    cached = _cached(ctx.media)
    os.makedirs(ctx.media_backup, exist_ok=True)
    os.makedirs(ctx.media_backup + '-apple', exist_ok=True)
    total = 0
    for url in _sheet_urls(exe):
        h = hashlib.sha256(url).hexdigest()
        done = os.path.join(ctx.media_backup + '-apple', h + '.png')
        if os.path.exists(done):  # drawn by an earlier install
            for path in cached.get(h, []):
                _write_body(path, open(done, 'rb').read())
            continue
        orig = os.path.join(ctx.media_backup, h + '.png')
        if os.path.exists(orig):
            png = open(orig, 'rb').read()  # always start from the Twemoji sheet
        elif h in cached and _png_at(open(cached[h][0], 'rb').read()) >= 0:
            raw = open(cached[h][0], 'rb').read()
            png = raw[_png_at(raw):]
        else:
            try:
                req = urllib.request.Request(url.decode(), headers={'User-Agent': 'Mozilla/5.0'})
                png = urllib.request.urlopen(req, timeout=30).read()
            except OSError as e:
                ctx.log(f'{NAME}: could not download a picker sheet ({e}); run Repair later')
                continue
        if not os.path.exists(orig):
            open(orig, 'wb').write(png)
        sheet = Image.open(io.BytesIO(png)).convert('RGBA')
        boxes = [(x, y, x + 80, y + 80) for y in range(0, sheet.height - 79, 80) for x in range(0, sheet.width - 79, 80)]
        boxes = [b for b in boxes if sheet.crop(b).getbbox()]
        if not boxes:
            continue
        apple, keys, tw, tw_sq = match()
        q = np.stack([feat(sheet.crop(b)) for b in boxes])
        dist = tw_sq[None, :] - 2 * q @ tw.T
        best = dist.argmin(1)
        err = (dist[np.arange(len(q)), best] + (q ** 2).sum(1)) / q.shape[1]
        for box, b, e in zip(boxes, best, err):
            if e > 100:  # no confident match (mean squared error; wrong matches score 300+): keep the Twemoji cell
                continue
            sheet.paste(apple[keys[b]].resize((80, 80), Image.LANCZOS), box[:2])
            total += 1
        out = io.BytesIO()
        sheet.save(out, 'PNG', compress_level=1)  # a local cache file: fast beats small
        open(os.path.join(ctx.media_backup + '-apple', h + '.png'), 'wb').write(out.getvalue())
        for path in cached.get(h, []):
            _write_body(path, out.getvalue())
    ctx.log(f'{NAME}: redrew {total} picker emoji' if total else f'{NAME}: put the Apple emoji picker sheets in place')


def restore_media(ctx):
    if os.path.isdir(ctx.media_backup):
        cached = _cached(ctx.media)
        for f in os.listdir(ctx.media_backup):
            if f.endswith('.png'):
                png = open(os.path.join(ctx.media_backup, f), 'rb').read()
                for path in cached.get(f[:64], []):
                    _write_body(path, png)
    shutil.rmtree(ctx.media_backup + '-apple', ignore_errors=True)
    shutil.rmtree(ctx.media_backup, ignore_errors=True)
