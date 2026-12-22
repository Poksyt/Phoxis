"""Phoxis Installer: Install, Reinstall / Repair and Uninstall for Discord Phoenix."""
import ctypes, os, re, threading, time, tkinter as tk, traceback, urllib.error, webbrowser

from PIL import Image, ImageDraw, ImageGrab, ImageTk

from phoxis import core

try:  # crisp text on scaled displays
    ctypes.windll.shcore.SetProcessDpiAwareness(1)
except Exception:
    pass

# Phoxis palette, from the logo: black, royal blue, silver
BG, SURFACE, LINE = '#0b0b0d', '#16161a', '#2a2a31'
TEXT, MUTED, SILVER = '#eceef3', '#8f909a', '#b9bac0'
BLUE, BLUE_TEXT, BLUE_LIGHT = '#3b5bff', '#ffffff', '#8b9dff'  # the light one is for text on the dark surfaces
GREEN, DANGER = '#4ade80', '#f0555a'
FONT = 'Segoe UI'
ICON = os.path.join(os.path.dirname(os.path.abspath(core.__file__)), 'logo.ico')


def phoxis_version(dll):
    """The version written in a phoxis.dll ('Phoxis 1.2.3' on its settings page), or None."""
    try:
        with open(dll, 'rb') as f:
            m = re.search(rb'Phoxis (\d+\.\d+\.\d+)', f.read())
    except OSError:
        return None
    return m and m.group(1).decode()


def lighten(color, amount=16):
    return '#' + ''.join(f'{min(255, int(color[i:i + 2], 16) + amount):02x}' for i in (1, 3, 5))


def rounded(w, h, r, fill, outline=None, width=0, bg=BG, radio=None):
    """Anti-aliased rounded rectangle (plus optional radio ring and dot), drawn 4x larger and scaled down."""
    k = 4
    im = Image.new('RGB', (w * k, h * k), bg)
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, w * k - 1, h * k - 1), r * k, fill=fill, outline=outline, width=width * k)
    if radio:
        cx, cy, rr, ring, ring_w, dot = radio
        cx, cy, rr, ring_w = cx * k, cy * k, rr * k, ring_w * k
        d.ellipse((cx - rr, cy - rr, cx + rr, cy + rr), outline=ring, width=round(ring_w))
        if dot:
            d.ellipse((cx - rr / 2, cy - rr / 2, cx + rr / 2, cy + rr / 2), fill=ring)
    return ImageTk.PhotoImage(im.resize((w, h), Image.LANCZOS))


class Button(tk.Canvas):
    def __init__(self, master, text, command, fill, fg, outline=None, height=44, size=11, bg=BG):
        self.s = master.winfo_toplevel().s
        super().__init__(master, height=int(height * self.s), bg=bg, highlightthickness=0, cursor='hand2', takefocus=1)
        self.text, self.command, self.fill, self.fg, self.outline, self.bg = text, command, fill, fg, outline, bg
        self.font = (FONT, size, 'bold')
        self.enabled = True
        self.hover = self.focused = False
        self.bind('<Configure>', lambda e: self.draw())
        for event in ('<Button-1>', '<Return>', '<space>'):
            self.bind(event, lambda e: self.enabled and self.command())
        self.bind('<Enter>', lambda e: self.set(hover=True))
        self.bind('<Leave>', lambda e: self.set(hover=False))
        self.bind('<FocusIn>', lambda e: self.set(focused=True))
        self.bind('<FocusOut>', lambda e: self.set(focused=False))

    def set(self, **state):
        self.__dict__.update(state)
        self.config(cursor='hand2' if self.enabled else 'arrow', takefocus=int(self.enabled))
        self.draw()

    def draw(self):
        w, h = self.winfo_width(), self.winfo_height()
        if w < 4:
            return
        fill, fg, outline = self.fill, self.fg, self.outline
        if not self.enabled:
            fill, fg, outline = SURFACE, '#5b5c65', None
        else:
            if self.hover:
                fill, outline = lighten(fill), outline and lighten(outline, 40)
            if self.focused:
                outline = '#ffffff'
        self.img = rounded(w, h, int(8 * self.s), fill, outline, max(1, round(self.s)) if outline else 0, self.bg)
        self.delete('all')
        self.create_image(0, 0, image=self.img, anchor='nw')
        self.create_text(w / 2, h / 2, text=self.text, fill=fg, font=self.font)


class InstallRow(tk.Canvas):
    """One selectable Discord install: radio dot, name, version and which Phoxis it has."""

    def __init__(self, master, inst, selected, on_click):
        s = master.winfo_toplevel().s
        super().__init__(master, height=int(52 * s), bg=BG, highlightthickness=0, cursor='hand2')
        self.inst, self.selected, self.s = inst, selected, s
        self.bind('<Configure>', lambda e: self.draw())
        self.bind('<Button-1>', lambda e: on_click(inst))

    def draw(self):
        w, h, s = self.winfo_width(), self.winfo_height(), self.s
        if w < 4:
            return
        cy = h / 2
        radio = (22 * s, cy, 7 * s, BLUE if self.selected else MUTED, 1.5 * s, self.selected)
        self.img = rounded(w, h, int(8 * s), SURFACE, BLUE if self.selected else LINE, max(1, round(s)), radio=radio)
        self.delete('all')
        self.create_image(0, 0, image=self.img, anchor='nw')
        name = self.create_text(42 * s, cy, text=self.inst.name, fill=TEXT, font=(FONT, 11, 'bold'), anchor='w')
        self.create_text(self.bbox(name)[2] + 10 * s, cy, text=self.inst.version, fill=MUTED, font=(FONT, 10), anchor='w')
        inst = self.inst
        text, color = (('Not installed', MUTED) if not inst.patched else
                       (f'Phoxis {inst.phoxis or ""} \u2192 {VERSION}', BLUE_LIGHT) if inst.outdated else
                       (f'Phoxis {inst.phoxis} installed', GREEN))
        self.create_text(w - 18 * s, cy, text=text, fill=color, font=(FONT, 10, 'bold'), anchor='e')


class Popup(tk.Canvas):
    """A message drawn over the installer's own window, which is dimmed behind it. It fades and grows in, and out again
    when closed. `then` runs after OK; `more` is a second button (text, command)."""

    def __init__(self, app, good, title, text, then=None, more=None):
        app.update()
        self.app, self.good = app, good
        self.shot = self.grab(app) or Image.new('RGB', (8, 8), BG)
        super().__init__(app, bg=BG, highlightthickness=0)
        self.at, self.job, self.closing, self.size = 0.0, None, False, None
        self.card, self.ok = self.content(self, title, text, then, more)
        self.face = self.picture(title, text, then, more)
        self.draw(app.winfo_width(), app.winfo_height())
        self.bind('<Configure>', lambda e: self.draw(e.width, e.height))
        self.place(x=-app.pad[0], y=-app.pad[1], relwidth=1, relheight=1, width=2 * app.pad[0], height=2 * app.pad[1])
        self.bind_all('<Escape>', lambda e: self.close())
        self.animate(1, .22)

    @staticmethod
    def grab(window):
        try:
            return ImageGrab.grab(window=window.winfo_id()).convert('RGB')
        except Exception:  # an older Windows or Pillow: a plain background
            return None

    def content(self, master, title, text, then, more):
        """The texts and buttons, and the OK button."""
        s = self.app.s
        card = tk.Frame(master, bg=SURFACE)
        tk.Label(card, text=title, bg=SURFACE, fg=TEXT, font=(FONT, 14, 'bold'), anchor='w', justify='left',
                 wraplength=int(340 * s)).pack(fill='x')
        tk.Label(card, text=text, bg=SURFACE, fg=SILVER, font=(FONT, 10), anchor='w', justify='left',
                 wraplength=int(340 * s)).pack(fill='x', pady=(int(6 * s), int(18 * s)))
        row = tk.Frame(card, bg=SURFACE)
        row.pack(fill='x')
        ok = Button(row, 'OK', lambda: self.close(then), BLUE, BLUE_TEXT, height=36, size=10, bg=SURFACE)
        ok.config(width=int(100 * s))
        ok.pack(side='right')
        if more:
            b = Button(row, more[0], lambda: self.close(more[1]), SURFACE, TEXT, LINE, height=36, size=10, bg=SURFACE)
            b.config(width=int(120 * s))
            b.pack(side='right', padx=(0, int(8 * s)))
        return card, ok

    def picture(self, *content):
        """What the texts and buttons look like, from a see-through copy: real ones can't fade."""
        top = tk.Toplevel(self.app, bg=SURFACE)
        top.overrideredirect(True)
        top.attributes('-alpha', 0)  # without it Windows doesn't draw a window that is off the screen
        top.s = self.app.s
        card, ok = self.content(top, *content)
        ok.focused = self.app.focus_displayof() is not None
        card.pack(fill='both', expand=True)
        top.update_idletasks()
        top.geometry(f'{int(340 * top.s)}x{card.winfo_reqheight()}+-20000+0')
        top.update()
        picture = self.grab(top)
        top.destroy()
        return picture

    def draw(self, w, h):
        """Draws the card and its background for this window size."""
        if self.size == (w, h):
            return
        self.size, s = (w, h), self.app.s
        self.update_idletasks()
        cw, ch = int(340 * s), self.card.winfo_reqheight()
        icon, pad = int(34 * s), int(22 * s)
        bw, bh = cw + icon + int(16 * s) + 2 * pad, ch + 2 * pad
        k = 4
        self.back = self.shot.resize((w, h))
        self.dark = self.back.point(lambda v: v * 2 // 5)
        mask = Image.new('L', (bw * k, bh * k))
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, bw * k - 1, bh * k - 1), 12 * s * k, fill=255)
        color = GREEN if self.good else DANGER
        box = Image.new('RGB', (bw * k, bh * k), SURFACE)
        d = ImageDraw.Draw(box)
        d.rounded_rectangle((0, 0, bw * k - 1, bh * k - 1), 12 * s * k, outline=LINE, width=round(s * k))
        x, y, r = pad * k, pad * k, icon * k
        d.ellipse((x, y, x + r, y + r), fill=color)
        at = lambda *p: [(x + r * a, y + r * b) for a, b in p]
        pen = dict(fill=SURFACE, width=round(r * .1), joint='curve')
        if self.good:
            d.line(at((.29, .52), (.44, .67), (.72, .36)), **pen)
        else:
            d.line(at((.34, .34), (.66, .66)), **pen)
            d.line(at((.66, .34), (.34, .66)), **pen)
        self.box, self.mask = box.resize((bw, bh), Image.LANCZOS), mask.resize((bw, bh), Image.LANCZOS)
        if self.face:
            self.box.paste(self.face, (bw - pad - cw, pad))
        self.spot = (w + bw) // 2 - pad, max(0, (h - bh) // 2) + pad, cw  # the real texts and buttons: right, top, width
        self.show()

    def show(self):
        """The popup as far in as `self.at` says: 0 is not there yet, 1 is all there and can be clicked."""
        (w, h), (bw, bh), at = self.size, self.box.size, self.at
        im = Image.blend(self.back, self.dark, at)
        zoom = .92 + .08 * at
        size = round(bw * zoom), round(bh * zoom)
        box, mask = (self.box, self.mask) if at == 1 else (i.resize(size, Image.BILINEAR) for i in (self.box, self.mask))
        im.paste(box, ((w - size[0]) // 2, max(0, (h - size[1]) // 2)), mask.point(lambda v: round(v * at)))
        self.img = ImageTk.PhotoImage(im)
        self.delete('all')
        self.create_image(0, 0, image=self.img, anchor='nw')
        if at == 1:
            self.create_window(*self.spot[:2], window=self.card, anchor='ne', width=self.spot[2])
            self.ok.focus_set()

    def animate(self, to, seconds, then=None):
        """Moves `self.at` to 0 or 1, fast at first and slower at the end."""
        start, began = self.at, time.perf_counter()

        def step():
            t = min(1, (time.perf_counter() - began) / seconds)
            self.at = to if t == 1 else start + (to - start) * (1 - (1 - t) ** 3)
            self.show()
            if t < 1:
                self.job = self.after(10, step)
            elif then:
                then()
        if self.job:
            self.after_cancel(self.job)
        step()

    def close(self, then=None):
        if self.closing:
            return
        self.closing = True
        self.unbind_all('<Escape>')

        def gone():
            self.destroy()
            self.app.set_busy(False)
            if then:
                then()
        self.animate(0, .16, gone)


# The loading bar, in Tcl: the install work keeps Python busy for up to half a second at a time, and a bar moved from
# Python stands still then. How long an install takes isn't known, so it fills ever slower, and runs on to the right end
# when the work is done; bar(full) is set once it is there (or the window was closed).
BAR = """
proc bar_start {c color} {
    global bar
    array set bar [list since [clock milliseconds] at 0.0 done 0]
    $c delete all
    $c create rectangle 0 0 0 99 -fill $color -width 0 -tags bar
    bar_step $c
}
proc bar_done {c color} {
    global bar
    catch {$c itemconfigure bar -fill $color}
    array set bar [list since [clock milliseconds] from $bar(at) done 1]
}
proc bar_step {c} {
    global bar
    set t [expr {([clock milliseconds] - $bar(since)) / 1000.0}]
    if {$bar(done)} {
        set left [expr {1 - min(1.0, $t / .45)}]
        set bar(at) [expr {1 - (1 - $bar(from)) * $left * $left}]
    } else {
        set bar(at) [expr {$t / ($t + 2.0)}]
    }
    if {[catch {$c coords bar 0 0 [expr {$bar(at) * [winfo width $c]}] 99}] || ($bar(done) && $t > .6)} {
        set bar(full) 1
    } else {
        after 10 [list bar_step $c]
    }
}
"""


class Installer(tk.Tk):
    def __init__(self):
        super().__init__()
        self.s = s = self.winfo_fpixels('1i') / 96
        self.title('Phoxis Installer')
        self.iconbitmap(default=ICON)
        self.pad = int(26 * s), int(22 * s)
        self.configure(bg=BG, padx=self.pad[0], pady=self.pad[1])
        self.geometry(f'{int(720 * s)}x{int(500 * s)}')
        self.minsize(int(600 * s), int(440 * s))
        self.update_idletasks()
        try:  # dark title bar
            ctypes.windll.dwmapi.DwmSetWindowAttribute(ctypes.windll.user32.GetParent(self.winfo_id()), 20,
                                                       ctypes.byref(ctypes.c_int(1)), 4)
        except Exception:
            pass

        head = tk.Frame(self, bg=BG)
        head.pack(fill='x')
        logo = Image.open(ICON).convert('RGBA')  # the largest size, 256x256; its plate has the window's color
        logo = logo.crop((44, 28, 224, 228)).resize((int(54 * s), int(60 * s)), Image.LANCZOS)
        self.logo = ImageTk.PhotoImage(logo)
        tk.Label(head, image=self.logo, bg=BG, bd=0).pack(side='left', padx=(0, int(12 * s)))
        names = tk.Frame(head, bg=BG)
        names.pack(side='left')
        tk.Label(names, text='Phoxis', bg=BG, fg=TEXT, font=(FONT, 20, 'bold'), pady=0).pack(anchor='w')
        tk.Label(names, text=f'Installer, version {VERSION}', bg=BG, fg=MUTED, font=(FONT, 10), pady=0).pack(anchor='w')
        github = Button(head, 'GitHub', lambda: webbrowser.open(core.GITHUB), SURFACE, TEXT, LINE, height=34, size=10)
        github.config(width=int(92 * s))
        github.pack(side='right')

        self.list = tk.Frame(self, bg=BG)
        self.list.pack(fill='x', pady=(int(20 * s), int(12 * s)))

        row = tk.Frame(self, bg=BG)
        row.pack(fill='x')
        self.buttons = []
        for i, (text, cmd, fill, fg, outline) in enumerate([
                ('Install', lambda: self.run(core.install), BLUE, BLUE_TEXT, None),
                ('Reinstall / Repair', lambda: self.run(core.repair), SURFACE, TEXT, LINE),
                ('Uninstall', lambda: self.run(core.uninstall), SURFACE, DANGER, LINE)]):
            b = Button(row, text, cmd, fill, fg, outline)
            b.grid(row=0, column=i, sticky='ew', padx=(0 if i == 0 else int(8 * s), 0))
            row.columnconfigure(i, weight=1, uniform='b')
            self.buttons.append(b)

        self.bar = tk.Canvas(self, height=max(2, int(3 * s)), bg=BG, highlightthickness=0)
        self.bar.pack(fill='x', pady=(int(14 * s), 0))
        self.tk.eval(BAR)

        # a console-style log of every step, with the time since the button was pressed
        self.console = tk.Text(self, bg='#000000', fg='#c8c8c8', font=('Consolas', 9), height=9, bd=0,
                               highlightthickness=1, highlightbackground=LINE, padx=int(10 * s), pady=int(8 * s),
                               state='disabled', wrap='word', cursor='arrow', takefocus=0)
        self.console.tag_config('time', foreground='#6a6a76')
        self.console.tag_config('done', foreground=GREEN)
        self.console.tag_config('fail', foreground=DANGER)
        self.console.pack(fill='both', expand=True)
        self.console.config(state='normal')
        self.console.insert('end', 'If Discord is open, it gets closed first.', 'time')
        self.console.config(state='disabled')
        self.started = 0
        self.busy = False
        self.selected = None
        self.refresh()

    def refresh(self):
        """Looks for Discord again and shows what it finds."""
        self.installs = core.find_installs()
        for i in self.installs:
            dll = os.path.join(os.path.dirname(i.exe), 'phoxis.dll')
            i.patched, i.phoxis = core.is_patched(i.exe), phoxis_version(dll)
            i.outdated = i.patched and i.phoxis != VERSION
        if self.selected not in [i.name for i in self.installs]:
            self.selected = self.installs[0].name if self.installs else None
        self.show()

    def current(self):
        return next((i for i in self.installs if i.name == self.selected), None)

    def show(self):
        for w in self.list.winfo_children():
            w.destroy()
        if not self.installs:
            tk.Label(self.list, text='No new Discord (Phoenix) found on this PC. Install or update Discord, then open this again.',
                     bg=BG, fg=MUTED, font=(FONT, 11)).pack(anchor='w')
        for inst in self.installs:
            InstallRow(self.list, inst, inst.name == self.selected, self.select).pack(fill='x', pady=(0, int(6 * self.s)))
        inst = self.current()
        free = bool(inst) and not self.busy
        self.buttons[0].set(text='Update' if inst and inst.outdated else 'Install', enabled=free)
        for b in self.buttons[1:]:
            b.set(enabled=free and inst.patched)

    def select(self, inst):
        if not self.busy:
            self.selected = inst.name
            self.show()

    def set_busy(self, busy):
        self.busy = busy
        self.bar.delete('all')
        self.refresh()

    def log(self, msg):
        """Adds a line to the console. Called by the worker: each call waits for the window, so nothing holds it up."""
        t = time.perf_counter() - self.started
        self.console.config(state='normal')
        self.console.insert('end', f'[{t:5.2f}s] ', 'time')
        tag = 'done' if msg in ('Installed', 'Uninstalled') else 'fail' if msg.startswith('Failed') else ()
        self.console.insert('end', msg + '\n', tag)
        self.console.see('end')
        self.console.config(state='disabled')

    DONE = {'install': ('Phoxis is installed', 'Press OK to start Discord. You can turn plugins on under Settings \u2192 Phoxis \u2192 Plugins.'),
            'repair': ('Phoxis is reinstalled', 'Your settings are still there. Press OK to start Discord.'),
            'uninstall': ('Phoxis is removed', 'Discord is back to normal. Press OK to start it.')}

    def run(self, action):
        inst = self.current()
        if inst is None or self.busy:
            return
        self.set_busy(True)
        self.console.config(state='normal')
        self.console.delete('1.0', 'end')
        self.console.config(state='disabled')
        self.started = time.perf_counter()
        popup = []

        def work():
            try:
                action(inst, self.log)
                core.is_patched(inst.exe)  # Windows scans the new exe when it's first opened: here, while the bar still runs
                popup[:] = True, *self.DONE[action.__name__], lambda: core.start_discord(inst)
            except Exception as e:
                traceback.print_exc()
                text, more = str(e) or type(e).__name__, None
                if 'not supported' in text:
                    title = 'Discord version not supported'
                    text = ('Restart Discord so it finishes updating (turn off BlockUpdates first if you use it), then try '
                            'again. If Discord is already up to date, Phoxis needs an update: check GitHub.')
                    more = ('Open GitHub', lambda: webbrowser.open(core.GITHUB + '/releases'))
                elif isinstance(e, urllib.error.URLError):
                    title, text = 'Couldn\'t download the emoji', f'Check your internet connection and try again.\n\n{text}'
                else:
                    title = 'That didn\'t work'
                self.log('Failed: ' + str(e or type(e).__name__))
                popup[:] = False, title, text, None, more
            self.tk.call('bar_done', self.bar, BLUE if popup[0] else DANGER)

        self.tk.call('bar_start', self.bar, BLUE)
        threading.Thread(target=work, daemon=True).start()
        self.tk.call('vwait', 'bar(full)')  # the window works on meanwhile, without waiting for Python
        try:
            self.refresh()
            Popup(self, *popup)
        except tk.TclError:  # the window was closed
            pass


VERSION = phoxis_version(core.DLL) or ''

if __name__ == '__main__':
    Installer().mainloop()
