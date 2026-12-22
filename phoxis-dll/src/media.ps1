# MediaPlayer helper: reads what is playing and runs the player's buttons. One JSON line per change on stdout,
# commands on stdin. Sources: Cider's local API (when enabled), else Windows' media sessions (Spotify first).
# Env: PHOXIS_CIDER (1/0), PHOXIS_CIDER_TOKEN, PHOXIS_ART (folder for cover files).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime, System.Net.Http
Add-Type -Language CSharp @'
using System; using System.Runtime.InteropServices; using System.Diagnostics;
[ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator { int _0(); [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice dev); }
[ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice { [PreserveSig] int Activate(ref Guid iid, int ctx, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o); }
[ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionManager2 { int _0(); int _1(); [PreserveSig] int GetSessionEnumerator(out IAudioSessionEnumerator e); }
[ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionEnumerator { [PreserveSig] int GetCount(out int n); [PreserveSig] int GetSession(int i, out IAudioSessionControl2 s); }
[ComImport, Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionControl2 { int _0(); int _1(); int _2(); int _3(); int _4(); int _5(); int _6(); int _7(); int _8(); int _9(); int _10(); [PreserveSig] int GetProcessId(out uint pid); }
[ComImport, Guid("87CE5498-68D6-44E5-9215-6DA47EF883D8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface ISimpleAudioVolume { [PreserveSig] int SetMasterVolume(float v, ref Guid ctx); [PreserveSig] int GetMasterVolume(out float v); }
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
public static class AppVolume {
    // every audio session on the default output whose process is named `name`; volume 0..1, -1 when none
    static System.Collections.Generic.List<ISimpleAudioVolume> Find(string name) {
        var list = new System.Collections.Generic.List<ISimpleAudioVolume>();
        IMMDevice dev; ((IMMDeviceEnumerator)new MMDeviceEnumerator()).GetDefaultAudioEndpoint(0, 1, out dev);
        Guid iid = typeof(IAudioSessionManager2).GUID; object o; dev.Activate(ref iid, 23, IntPtr.Zero, out o);
        IAudioSessionEnumerator e; ((IAudioSessionManager2)o).GetSessionEnumerator(out e);
        int n; e.GetCount(out n);
        for (int i = 0; i < n; i++) {
            IAudioSessionControl2 s; e.GetSession(i, out s); uint pid; s.GetProcessId(out pid);
            try { if (string.Equals(Process.GetProcessById((int)pid).ProcessName, name, StringComparison.OrdinalIgnoreCase)) list.Add((ISimpleAudioVolume)s); } catch {}
        }
        return list;
    }
    public static float Get(string name) { foreach (var v in Find(name)) { float f; v.GetMasterVolume(out f); return f; } return -1; }
    public static void Set(string name, float f) { Guid g = Guid.Empty; foreach (var v in Find(name)) v.SetMasterVolume(f, ref g); }
}
'@
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Await($op, [Type]$t) { $task = $asTask.MakeGenericMethod($t).Invoke($null, @($op)); [void]$task.Wait(3000); $task.Result }
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.IInputStream, Windows.Storage.Streams, ContentType = WindowsRuntime]
# PowerShell can't pick the overload for a bare COM stream, so name it
$asStream = [System.IO.WindowsRuntimeStreamExtensions].GetMethod('AsStreamForRead', [Type[]]@([Windows.Storage.Streams.IInputStream]))
# no console when Discord starts this: write UTF-8 to the stdout pipe directly
$stdout = New-Object IO.StreamWriter([Console]::OpenStandardOutput(), (New-Object Text.UTF8Encoding($false)))
$stdout.AutoFlush = $true
$mgr = Await ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])

$ciderName = if ($env:PHOXIS_CIDER_NAME) { $env:PHOXIS_CIDER_NAME } else { 'Cider' }
$http = New-Object System.Net.Http.HttpClient
$http.Timeout = [TimeSpan]::FromSeconds(2)
$token = $env:PHOXIS_CIDER_TOKEN
$asked = $null          # the pending token request (Cider shows the user a consent dialog)
$art = $env:PHOXIS_ART
[void](New-Item -ItemType Directory -Force $art)
$artKey = ''; $artFile = ''; $artFlip = 0
$last = ''
$seeked = 0             # when the last seek was done (unix ms)

function Cider($method, $path, $body) {
  $m = New-Object System.Net.Http.HttpRequestMessage([System.Net.Http.HttpMethod]::new($method), "http://127.0.0.1:10767/api/v2/$path")
  $m.Headers.Add('apptoken', $script:token)
  if ($body) { $m.Content = New-Object System.Net.Http.StringContent($body, [Text.Encoding]::UTF8, 'application/json') }
  $r = $http.SendAsync($m).Result
  $t = $r.Content.ReadAsStringAsync().Result
  if ($t) { ($t | ConvertFrom-Json) } else { $null }
}

function NewArt($key) {
  # covers alternate between two files: the player may still hold the previous one open
  $script:artKey = $key; $script:artFlip = 1 - $script:artFlip
  Join-Path $art "cover$($script:artFlip)"
}

# the media session to show: Spotify's if it has one, else the one Windows calls current
# the plugin's settings pick which apps may show: Cider, Spotify and everything else
function Allowed($id) {
  if ($id -match 'spotify') { return $env:PHOXIS_SPOTIFY -ne '0' }
  if ($id -match 'cider') { return $env:PHOXIS_CIDER -ne '0' }
  $env:PHOXIS_OTHERS -ne '0'
}
function Session {
  $all = @($mgr.GetSessions() | Where-Object { Allowed $_.SourceAppUserModelId })
  $s = $all | Where-Object { $_.SourceAppUserModelId -match 'spotify' } | Select-Object -First 1
  if (-not $s) { $c = $mgr.GetCurrentSession(); if ($c -and (Allowed $c.SourceAppUserModelId)) { $s = $c } }
  if (-not $s) { $s = $all | Select-Object -First 1 }
  $s
}

# Windows names the session's app by its AppUserModelID: 'Spotify.exe', 'SpotifyAB.SpotifyMusic_..!Spotify', 'Chrome'
function ProcName($id) {
  if ($id -match '([^\\!]+)\.exe$') { return $Matches[1] }
  if ($id -match '^[^.]*\.?([^_.]+)_[^!]*!(.+)$') {
    # a Store app, 'Publisher.Package_hash!App': its process is named after the package or the entry
    foreach ($n in $Matches[2], $Matches[1]) { if (Get-Process $n -ErrorAction SilentlyContinue) { return $n } }
    return $Matches[1]
  }
  $known = @{ '308046B0AF4A39CB' = 'firefox'; 'MSEdge' = 'msedge' }[$id]
  if ($known) { $known } else { $id }
}

function State {
  if ($env:PHOXIS_CIDER -eq '1' -and $script:token) {
    try {
      $d = (Cider 'GET' 'playback').data
      if ($d -and $d.nowPlaying) {
        $np = $d.nowPlaying
        $url = "$($np.artwork.url)" -replace '\{w\}', '128' -replace '\{h\}', '128'
        if ($url -and $url -ne $script:artKey) {
          $f = NewArt $url
          try { (New-Object Net.WebClient).DownloadFile($url, $f); $script:artFile = $f } catch { $script:artFile = '' }
        }
        $rep = @{ none = 0; one = 1; all = 2 }["$($d.repeatMode)"]
        $p = Get-Process Cider -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
        return [ordered]@{ src = 'cider'; app = $ciderName; title = "$($np.name)"; artist = "$($np.artistName)"
          playing = ($d.state -eq 'playing'); pos = [int]($d.time.currentTime * 1000); dur = [int]($d.time.duration * 1000)
          shuffle = [int][bool]$d.shuffleMode; repeat = [int]$rep; vol = [int]([double]$d.volume * 100); art = $script:artFile
          win = [long]($p.MainWindowHandle); seek = 1 }
      }
    } catch {}
  }
  $s = Session
  if (-not $s) { return [ordered]@{ src = '' } }
  $id = $s.SourceAppUserModelId
  $props = Await ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
  $info = $s.GetPlaybackInfo(); $tl = $s.GetTimelineProperties(); $c = $info.Controls
  $name = ProcName $id
  $proc = Get-Process $name -ErrorAction SilentlyContinue | Sort-Object { $_.MainWindowHandle -eq 0 } | Select-Object -First 1
  $app = if ($id -match 'spotify') { 'Spotify' } elseif ($id -match 'cider') { $ciderName } elseif ($proc.Description) { $proc.Description } else { ($name -split '\.')[-1] }
  $key = "$id|$($props.Title)|$($props.Artist)"
  if ($key -ne $script:artKey) {
    $f = NewArt $key; $script:artFile = ''
    if ($props.Thumbnail) {
      try {
        $st = Await ($props.Thumbnail.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType])
        $in = $asStream.Invoke($null, @($st))
        $out = [IO.File]::Create($f); $in.CopyTo($out); $out.Close(); $in.Close()
        $script:artFile = $f
      } catch {}
    }
  }
  # the position Windows reports is from its last update; add the time since while playing
  $pos = $tl.Position.TotalMilliseconds
  $playing = "$($info.PlaybackStatus)" -eq 'Playing'
  $rate = if ($info.PlaybackRate -gt 0) { [double]$info.PlaybackRate } else { 1.0 }
  if ($playing -and $tl.LastUpdatedTime.Year -gt 2000) { $pos += ([DateTimeOffset]::Now - $tl.LastUpdatedTime).TotalMilliseconds * $rate }
  $dur = ($tl.EndTime - $tl.StartTime).TotalMilliseconds
  $rep = if (-not $c.IsRepeatEnabled) { -1 } else { @{ None = 0; Track = 1; List = 2 }["$($info.AutoRepeatMode)"] }
  $vol = [AppVolume]::Get($name)
  [ordered]@{ src = 'system'; app = "$app"; title = "$($props.Title)"; artist = "$($props.Artist)"; playing = $playing
    pos = [int][math]::Min($pos, [math]::Max($dur, 0)); dur = [int]$dur; rate = $rate; updated = $tl.LastUpdatedTime.ToUnixTimeMilliseconds(); seeked = $script:seeked
    shuffle = $(if ($c.IsShuffleEnabled) { [int][bool]$info.IsShuffleActive } else { -1 }); repeat = [int]$rep
    vol = $(if ($vol -lt 0) { -1 } else { [int][math]::Round($vol * 100) }); art = $script:artFile
    win = [long]($proc.MainWindowHandle); seek = [int][bool]$c.IsPlaybackPositionEnabled; proc = $name; aumid = $id }
}

function Run($cmd, $st) {
  $a = $cmd.Split(' ', 2)
  if ($st.src -eq 'cider') {
    switch ($a[0]) {
      'toggle' { [void](Cider 'POST' 'playback/toggle') }
      'next' { [void](Cider 'POST' 'playback/next') }
      'prev' { [void](Cider 'POST' 'playback/previous') }
      'shuffle' { [void](Cider 'POST' 'playback/shuffle/toggle') }
      'repeat' { [void](Cider 'POST' 'playback/repeat/toggle') }
      'seek' { [void](Cider 'POST' 'playback/seek' "{`"position`":$([double]$a[1] / 1000)}") }
      'vol' { [void](Cider 'PATCH' 'audio/volume' "{`"volume`":$([double]$a[1] / 100)}") }
      'open' { Start-Process 'cider://' }
    }
    return
  }
  $s = Session
  if (-not $s) { return }
  switch ($a[0]) {
    'toggle' { [void]$s.TryTogglePlayPauseAsync() }
    'next' { [void]$s.TrySkipNextAsync() }
    'prev' { [void]$s.TrySkipPreviousAsync() }
    'shuffle' { [void]$s.TryChangeShuffleActiveAsync(-not $s.GetPlaybackInfo().IsShuffleActive) }
    'repeat' {
      $next = @{ None = 'List'; List = 'Track'; Track = 'None' }["$($s.GetPlaybackInfo().AutoRepeatMode)"]
      [void]$s.TryChangeAutoRepeatModeAsync([Windows.Media.MediaPlaybackAutoRepeatMode]$next)
    }
    'seek' { [void]$s.TryChangePlaybackPositionAsync([long]$a[1] * 10000); $script:seeked = [DateTimeOffset]::Now.ToUnixTimeMilliseconds() }
    'vol' { [AppVolume]::Set($st.proc, [float]([double]$a[1] / 100)) }
    'open' {
      # no window to show (closed to the tray): start the app again, which brings its window back
      if ($st.aumid -match '!') { Start-Process explorer.exe "shell:AppsFolder\$($st.aumid)" }
      else { $p = Get-Process $st.proc -ErrorAction SilentlyContinue | Where-Object Path | Select-Object -First 1; if ($p) { Start-Process $p.Path } }
    }
  }
}

# Console.In's ReadLineAsync blocks until a line comes; a StreamReader's really waits in the background
$stdin = New-Object IO.StreamReader([Console]::OpenStandardInput())
$read = $stdin.ReadLineAsync()
$st = @{ src = '' }
while ($true) {
  if ($env:PHOXIS_CIDER -eq '1' -and -not $token -and -not $asked) {
    # first time Cider is seen: ask it for a token (Cider shows a dialog the user approves)
    try {
      $null = $http.GetAsync('http://127.0.0.1:10767/api/v2/playback').Result
      $body = New-Object System.Net.Http.StringContent('{"app_name":"Phoxis","scopes":["playback","audio"]}', [Text.Encoding]::UTF8, 'application/json')
      $long = New-Object System.Net.Http.HttpClient; $long.Timeout = [TimeSpan]::FromMinutes(3)
      $asked = $long.PostAsync('http://127.0.0.1:10767/api/v2/auth/request', $body)
    } catch {}
  }
  if ($asked -and $asked.IsCompleted) {
    try { $t = ($asked.Result.Content.ReadAsStringAsync().Result | ConvertFrom-Json).data.token; if ($t) { $token = $t; $stdout.WriteLine("token $t") } } catch {}
    $asked = 'done'
  }
  try { $st = State } catch { $st = [ordered]@{ src = '' } }
  $line = $st | ConvertTo-Json -Compress
  if ($line -ne $last) { $stdout.WriteLine($line); $last = $line }
  if ($read.Wait(1000)) {
    $cmd = $read.Result
    if ($null -eq $cmd) { break }
    $read = $stdin.ReadLineAsync()
    # a volume drag sends many lines: run only the newest of those already waiting
    while ($cmd -like 'vol *' -and $read.Wait(30)) { $next = $read.Result; if ($null -eq $next) { break }; $read = $stdin.ReadLineAsync(); if ($next -like 'vol *') { $cmd = $next } else { try { Run $cmd $st } catch {}; $cmd = $next } }
    try { Run $cmd $st } catch {}
    Start-Sleep -Milliseconds 150   # let the app apply it before the next read
  }
}
