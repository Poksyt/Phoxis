"""Install, repair and uninstall Phoxis on Discord Phoenix installs."""
import ctypes, glob, hashlib, os, shutil, struct, subprocess, sys, time, zlib
from types import SimpleNamespace

from phoxis import match, pe
from phoxis.plugins import emoji_replace, settings_section

PLUGINS = [emoji_replace, settings_section]  # settings_section makes Discord.exe load phoxis.dll
GITHUB = 'https://github.com/Poksyt/Phoxis'
HOME = os.path.join(os.environ['APPDATA'], 'Phoxis')
DLL = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'phoxis.dll')  # built from phoxis-dll/
RECIPES = os.path.join(HOME, 'cache', 'recipes')  # made by earlier installs
BUNDLED = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'recipes')  # shipped with the installer
PATCHED_SECTIONS = {'.phxemo', '.emoji', '.phoxis'}  # .emoji: builds patched before the Phoxis name


def find_installs():
    installs = []
    for flavour in ('Discord', 'DiscordPTB', 'DiscordCanary'):
        root = os.path.join(os.environ['LOCALAPPDATA'], flavour)
        dirs = [d for d in glob.glob(os.path.join(root, 'phoenix-*')) if os.path.isfile(os.path.join(d, 'Discord.exe'))]
        if not dirs:
            continue
        latest = max(dirs, key=lambda d: [int(p) for p in d.rsplit('-', 1)[1].split('.') if p.isdigit()])
        installs.append(SimpleNamespace(name=flavour, root=root, exe=os.path.join(latest, 'Discord.exe'),
                                        version=latest.rsplit('-', 1)[1]))
    return installs


def is_patched(path):
    with open(path, 'rb') as f:
        head = f.read(0x1000)
    return bool(PATCHED_SECTIONS & set(pe.section_names(head)))


def _ctx(inst, log):
    base = os.path.join(HOME, 'backup', inst.name)
    # Phoenix 2.0.101652+ keeps its data in %LOCALAPPDATA%\<flavour>-PhoenixData; older builds in <install>\phoenix
    media = os.path.join(os.environ['LOCALAPPDATA'], inst.name + '-PhoenixData', 'media')
    if not os.path.isdir(media):
        media = os.path.join(inst.root, 'phoenix', 'media')
    return SimpleNamespace(log=log, cache=os.path.join(HOME, 'cache'), media=media,
                           media_backup=os.path.join(base, 'media'), exe_backup=os.path.join(base, inst.version, 'Discord.exe'))


def _close_discord(inst, log):
    """Close every process running from this install."""
    folder = os.path.dirname(inst.exe).lower() + os.sep
    k32, psapi = ctypes.windll.kernel32, ctypes.windll.psapi
    pids = (ctypes.c_uint32 * 8192)()
    got = ctypes.c_uint32()
    psapi.EnumProcesses(pids, ctypes.sizeof(pids), ctypes.byref(got))
    closed = False
    for pid in pids[:got.value // 4]:
        h = k32.OpenProcess(0x1001, False, pid)  # PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            continue
        path, n = ctypes.create_unicode_buffer(1024), ctypes.c_uint32(1024)
        if k32.QueryFullProcessImageNameW(h, 0, path, ctypes.byref(n)) and path.value.lower().startswith(folder):
            if not closed:
                log('Closing Discord')
            k32.TerminateProcess(h, 1)
            closed = True
        k32.CloseHandle(h)
    for _ in range(600):  # a killed process keeps its exe locked for a moment
        try:
            open(inst.exe, 'r+b').close()
            return
        except PermissionError:
            time.sleep(0.05)
    raise RuntimeError('Discord.exe is still in use. Close Discord fully (also from the tray) and try again.')


def start_discord(inst):
    # the one-file installer runs from a temp folder (sys._MEIPASS) that it points the DLL search path and environment
    # at; Discord must not inherit those, or it loads DLLs from there and the folder can't be removed on exit
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(('_PYI', '_MEI'))}
    temp = getattr(sys, '_MEIPASS', None)
    if temp:
        env['PATH'] = os.pathsep.join(p for p in env.get('PATH', '').split(os.pathsep) if not p.startswith(temp))
        ctypes.windll.kernel32.SetDllDirectoryW(None)
    subprocess.Popen([os.path.join(inst.root, 'Discord.exe')], cwd=inst.root, env=env, close_fds=True,
                     creationflags=subprocess.DETACHED_PROCESS | subprocess.CREATE_NEW_PROCESS_GROUP)


def _recipe_key(orig):
    """Names the patch for this Discord build (its PE header and size) made by this Phoxis (its DLL)."""
    h = hashlib.sha1(bytes(orig[:0x1000]) + len(orig).to_bytes(8, 'little'))
    h.update(open(DLL, 'rb').read())
    return h.hexdigest()[:24]


def _diff(orig, new):
    """The changes from orig to new as a recipe: zlib of (magic, size, count, then (offset, length, bytes)...)."""
    import numpy as np
    a, b = np.frombuffer(orig, np.uint8), np.frombuffer(bytes(new), np.uint8)
    n = min(len(a), len(b))
    d = np.nonzero(a[:n] != b[:n])[0]
    ranges = []
    if len(d):
        cut = np.nonzero(np.diff(d) > 16)[0]  # nearby changes become one range
        ranges = list(zip(np.r_[d[0], d[cut + 1]].tolist(), (np.r_[d[cut], d[-1]] + 1).tolist()))
    if len(b) > n:
        ranges.append((n, len(b)))
    out = [struct.pack('<4sQI', b'PHR1', len(b), len(ranges))]
    for s, e in ranges:
        out += [struct.pack('<QI', s, e - s), bytes(new[s:e])]
    return zlib.compress(b''.join(out), 1)


def _apply(orig, recipe):
    raw = zlib.decompress(recipe)
    magic, size, count = struct.unpack_from('<4sQI', raw)
    if magic != b'PHR1':
        raise ValueError('not a recipe')
    exe = bytearray(orig[:size])
    exe.extend(bytes(size - len(exe)))
    at = 16
    for _ in range(count):
        s, n = struct.unpack_from('<QI', raw, at)
        exe[s:s + n] = raw[at + 12:at + 12 + n]
        at += 12 + n
    return exe


def _patched(orig, ctx, fresh=False):
    """Discord.exe with Phoxis: from a saved recipe when this build was patched before (about a second), otherwise
    worked out from scratch and saved for next time."""
    key = _recipe_key(orig)
    for folder in () if fresh else (RECIPES, BUNDLED):
        path = os.path.join(folder, key + '.phr')
        if os.path.exists(path):
            try:
                exe = _apply(orig, open(path, 'rb').read())
                ctx.log(f'Applied the saved patch for this Discord version ({key[:8]})')
                return exe
            except (ValueError, zlib.error, struct.error):
                pass
    ctx.log('New Discord version: finding what to patch (only this once)')
    ctx.found = match.find(orig)
    exe = bytearray(orig)
    for plugin in PLUGINS:
        exe = plugin.patch_exe(exe, ctx)
    os.makedirs(RECIPES, exist_ok=True)
    open(os.path.join(RECIPES, key + '.phr'), 'wb').write(_diff(orig, exe))
    return exe


def install(inst, log=print, fresh=False):
    if not os.path.isfile(DLL):  # the patched exe won't start without it
        raise RuntimeError('phoxis.dll is missing from the installer.')
    ctx = _ctx(inst, log)
    log(f'Discord {inst.version} at {os.path.dirname(inst.exe)}')
    _close_discord(inst, log)
    if not is_patched(inst.exe):
        os.makedirs(os.path.dirname(ctx.exe_backup), exist_ok=True)
        shutil.copy2(inst.exe, ctx.exe_backup)
        log('Backed up the original Discord.exe')
    elif not os.path.exists(ctx.exe_backup):
        raise RuntimeError('Discord is already modified and there is no original to start from. Reinstall Discord, then try again.')
    else:
        log('Starting from the backed-up original Discord.exe')
    exe = _patched(open(ctx.exe_backup, 'rb').read(), ctx, fresh)
    shutil.copy2(DLL, os.path.join(os.path.dirname(inst.exe), 'phoxis.dll'))
    log('Copied phoxis.dll')
    tmp = inst.exe + '.phoxis'
    open(tmp, 'wb').write(exe)
    os.replace(tmp, inst.exe)
    log(f'Wrote the patched Discord.exe ({len(exe) // 2**20} MB)')
    for plugin in PLUGINS:
        plugin.patch_media(exe, ctx)
    _start_on(inst, log)
    log('Installed')


def repair(inst, log=print):
    for path in glob.glob(os.path.join(HOME, 'cache', '*')):  # downloads again too
        if os.path.isdir(path):
            shutil.rmtree(path, ignore_errors=True)
        elif os.path.basename(path) != 'messages.jsonl':  # MessageLogger's saved history
            os.remove(path)
    shutil.rmtree(_ctx(inst, log).media_backup + '-apple', ignore_errors=True)  # redraws the picker emoji
    install(inst, log, fresh=True)


def _start_on(inst, log):
    """Points Discord's launcher at the build just patched (Phoxis's DLL may have held an unsupported update back)."""
    path = os.path.join(inst.root, 'install-state', 'phoenix.toml')
    if os.path.exists(path):
        with open(path, encoding='utf-8') as f:
            lines = f.read().splitlines()
        new = [f'next = "{inst.version}"' if l.strip().startswith('next') else l for l in lines]
        if new != lines:
            with open(path, 'w', encoding='utf-8') as f:
                f.write(''.join(l + '\n' for l in new))
            log(f'Discord starts {inst.version} from now on')


def _unblock_updates(inst):
    """Takes BlockUpdates' feed line out of launcher_settings.toml, so Discord updates again without Phoxis."""
    path = os.path.join(os.path.dirname(os.path.dirname(inst.exe)), 'launcher_settings.toml')
    if not os.path.exists(path):
        return
    with open(path, encoding='utf-8') as f:
        lines = f.read().splitlines()
    kept = [l for l in lines if l.strip() != 'new_update_endpoint = "https://127.0.0.1:1/"']
    if kept != lines:
        with open(path, 'w', encoding='utf-8') as f:
            f.write(''.join(l + '\n' for l in kept))


def uninstall(inst, log=print):
    ctx = _ctx(inst, log)
    _close_discord(inst, log)
    if is_patched(inst.exe):
        if not os.path.exists(ctx.exe_backup):
            raise RuntimeError('No original Discord.exe backup for this version. Reinstall Discord to undo the changes.')
        shutil.copy2(ctx.exe_backup, inst.exe)
    dll = os.path.join(os.path.dirname(inst.exe), 'phoxis.dll')
    if os.path.exists(dll):
        os.remove(dll)
    for plugin in PLUGINS:
        plugin.restore_media(ctx)
    _unblock_updates(inst)
    shutil.rmtree(os.path.dirname(ctx.exe_backup), ignore_errors=True)
    log('Uninstalled')
