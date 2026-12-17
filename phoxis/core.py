"""Install, repair and uninstall Phoxis on Discord Phoenix installs."""
import ctypes, glob, os, shutil, subprocess, sys, time
from types import SimpleNamespace

from phoxis import pe
from phoxis.plugins import emoji_replace, settings_section

PLUGINS = [emoji_replace, settings_section]  # settings_section makes Discord.exe load phoxis.dll
GITHUB = 'https://github.com/Poksyt/Phoxis'
HOME = os.path.join(os.environ['APPDATA'], 'Phoxis')
DLL = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'phoxis.dll')  # built from phoxis-dll/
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
    """Close every process running from this install; returns whether Discord was running."""
    folder = os.path.dirname(inst.exe).lower()
    out = subprocess.run(['powershell', '-NoProfile', '-Command',
                          'Get-Process | Where-Object Path | ForEach-Object { "$($_.Id)|$($_.Path)" }'],
                         capture_output=True, text=True, creationflags=subprocess.CREATE_NO_WINDOW).stdout
    pids = [line.split('|', 1)[0] for line in out.splitlines() if '|' in line and line.split('|', 1)[1].lower().startswith(folder)]
    if pids:
        log('Closing Discord')
        subprocess.run(['taskkill', '/F', *sum((['/PID', p] for p in pids), [])], capture_output=True,
                       creationflags=subprocess.CREATE_NO_WINDOW)
    for _ in range(60):  # a killed process keeps its exe locked for a few seconds
        try:
            open(inst.exe, 'r+b').close()
            return bool(pids)
        except PermissionError:
            time.sleep(0.5)
    raise RuntimeError('Discord.exe is still in use. Close Discord fully (also from the tray) and try again.')


def _start_discord(inst):
    # the one-file installer runs from a temp folder (sys._MEIPASS) that it points the DLL search path and environment
    # at; Discord must not inherit those, or it loads DLLs from there and the folder can't be removed on exit
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(('_PYI', '_MEI'))}
    temp = getattr(sys, '_MEIPASS', None)
    if temp:
        env['PATH'] = os.pathsep.join(p for p in env.get('PATH', '').split(os.pathsep) if not p.startswith(temp))
        ctypes.windll.kernel32.SetDllDirectoryW(None)
    subprocess.Popen([os.path.join(inst.root, 'Discord.exe')], cwd=inst.root, env=env, close_fds=True,
                     creationflags=subprocess.DETACHED_PROCESS | subprocess.CREATE_NEW_PROCESS_GROUP)


def install(inst, log=print):
    if not os.path.isfile(DLL):  # the patched exe won't start without it
        raise RuntimeError('phoxis.dll is missing from the installer.')
    ctx = _ctx(inst, log)
    was_running = _close_discord(inst, log)
    if not is_patched(inst.exe):
        os.makedirs(os.path.dirname(ctx.exe_backup), exist_ok=True)
        shutil.copy2(inst.exe, ctx.exe_backup)
    elif not os.path.exists(ctx.exe_backup):
        raise RuntimeError('Discord is already modified and there is no original to start from. Reinstall Discord, then try again.')
    exe = bytearray(open(ctx.exe_backup, 'rb').read())
    for plugin in PLUGINS:
        exe = plugin.patch_exe(exe, ctx)
    shutil.copy2(DLL, os.path.join(os.path.dirname(inst.exe), 'phoxis.dll'))
    tmp = inst.exe + '.phoxis'
    open(tmp, 'wb').write(exe)
    os.replace(tmp, inst.exe)
    for plugin in PLUGINS:
        plugin.patch_media(exe, ctx)
    log('Installed')
    if was_running:
        _start_discord(inst)


def repair(inst, log=print):
    shutil.rmtree(os.path.join(HOME, 'cache'), ignore_errors=True)  # downloads again too
    install(inst, log)


def uninstall(inst, log=print):
    ctx = _ctx(inst, log)
    was_running = _close_discord(inst, log)
    if is_patched(inst.exe):
        if not os.path.exists(ctx.exe_backup):
            raise RuntimeError('No original Discord.exe backup for this version. Reinstall Discord to undo the changes.')
        shutil.copy2(ctx.exe_backup, inst.exe)
    dll = os.path.join(os.path.dirname(inst.exe), 'phoxis.dll')
    if os.path.exists(dll):
        os.remove(dll)
    for plugin in PLUGINS:
        plugin.restore_media(ctx)
    shutil.rmtree(os.path.dirname(ctx.exe_backup), ignore_errors=True)
    log('Uninstalled')
    if was_running:
        _start_discord(inst)
