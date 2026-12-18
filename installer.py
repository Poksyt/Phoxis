"""Phoxis Installer: Install, Reinstall / Repair and Uninstall for Discord Phoenix."""
import ctypes, threading, time, tkinter as tk, traceback, webbrowser
from tkinter import messagebox

from PIL import Image, ImageDraw, ImageTk

from phoxis import core

try:  # crisp text on scaled displays
    ctypes.windll.shcore.SetProcessDpiAwareness(1)
except Exception:
    pass

# Phoxis palette, from the logo: black, royal blue, silver
BG, SURFACE, LINE = '#0b0b0d', '#16161a', '#2a2a31'
TEXT, MUTED, SILVER = '#eceef3', '#85868f', '#b9bac0'
BLUE, BLUE_TEXT = '#4363e8', '#ffffff'
DANGER = '#e5484d'
FONT = 'Segoe UI'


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
    def __init__(self, master, text, command, fill, fg, outline=None, height=44, size=11):
        self.s = master.winfo_toplevel().s
        super().__init__(master, height=int(height * self.s), bg=BG, highlightthickness=0, cursor='hand2')
        self.text, self.command, self.fill, self.fg, self.outline = text, command, fill, fg, outline
        self.font = (FONT, size, 'bold')
        self.enabled, self.hover = True, False
        self.bind('<Configure>', lambda e: self.draw())
        self.bind('<Button-1>', lambda e: self.enabled and self.command())
        self.bind('<Enter>', lambda e: self.set_hover(True))
        self.bind('<Leave>', lambda e: self.set_hover(False))

    def set_hover(self, hover):
        self.hover = hover
        self.draw()

    def set_enabled(self, enabled):
        self.enabled = enabled
        self.config(cursor='hand2' if enabled else 'arrow')
        self.draw()

    def draw(self):
        w, h = self.winfo_width(), self.winfo_height()
        if w < 4:
            return
        fill, fg, outline = self.fill, self.fg, self.outline
        if not self.enabled:
            fill, fg, outline = SURFACE, MUTED, None
        elif self.hover:
            fill, outline = lighten(fill), outline and lighten(outline, 40)
        self.img = rounded(w, h, int(8 * self.s), fill, outline, max(1, round(self.s)) if outline else 0)
        self.delete('all')
        self.create_image(0, 0, image=self.img, anchor='nw')
        self.create_text(w / 2, h / 2, text=self.text, fill=fg, font=self.font)


class InstallRow(tk.Canvas):
    """One selectable Discord install: radio dot, name, path and Phoxis state."""

    def __init__(self, master, inst, selected, on_click):
        s = master.winfo_toplevel().s
        super().__init__(master, height=int(48 * s), bg=BG, highlightthickness=0, cursor='hand2')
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
        self.create_text(40 * s, cy, text=self.inst.name, fill=TEXT, font=(FONT, 11, 'bold'), anchor='w')
        self.create_text(40 * s + 100 * s, cy, text=self.inst.root, fill=MUTED, font=(FONT, 11), anchor='w')
        if core.is_patched(self.inst.exe):
            self.create_text(w - 16 * s, cy, text='Installed', fill=BLUE, font=(FONT, 11, 'bold'), anchor='e')


class Installer(tk.Tk):
    def __init__(self):
        super().__init__()
        self.s = self.winfo_fpixels('1i') / 96
        self.title('Phoxis Installer')
        self.configure(bg=BG, padx=int(26 * self.s), pady=int(22 * self.s))
        self.geometry(f'{int(760 * self.s)}x{int(470 * self.s)}')
        self.minsize(int(620 * self.s), int(420 * self.s))
        self.update_idletasks()
        try:  # dark title bar
            ctypes.windll.dwmapi.DwmSetWindowAttribute(ctypes.windll.user32.GetParent(self.winfo_id()), 20,
                                                       ctypes.byref(ctypes.c_int(1)), 4)
        except Exception:
            pass

        head = tk.Frame(self, bg=BG)
        head.pack(fill='x')
        tk.Label(head, text='Phoxis', bg=BG, fg=BLUE, font=(FONT, 22, 'bold')).pack(side='left')
        tk.Label(head, text='Installer', bg=BG, fg=SILVER, font=(FONT, 22)).pack(side='left', padx=(int(8 * self.s), 0))

        self.list = tk.Frame(self, bg=BG)
        self.list.pack(fill='x', pady=int(18 * self.s))

        row = tk.Frame(self, bg=BG)
        row.pack(fill='x')
        self.buttons = []
        for i, (text, cmd, fill, fg, outline) in enumerate([
                ('Install', lambda: self.run(core.install), BLUE, BLUE_TEXT, None),
                ('Reinstall / Repair', lambda: self.run(core.repair), SURFACE, TEXT, SILVER),
                ('Uninstall', lambda: self.run(core.uninstall), SURFACE, DANGER, DANGER),
                ('GitHub', lambda: webbrowser.open(core.GITHUB), SURFACE, TEXT, LINE)]):
            b = Button(row, text, cmd, fill, fg, outline)
            b.grid(row=0, column=i, sticky='ew', padx=(0 if i == 0 else int(8 * self.s), 0))
            row.columnconfigure(i, weight=1, uniform='b')
            self.buttons.append(b)

        # a console-style log of every step, with the time since the button was pressed
        self.console = tk.Text(self, bg='#000000', fg='#c8c8c8', font=('Consolas', 9), height=9, bd=0,
                               highlightthickness=1, highlightbackground=LINE, padx=int(10 * self.s), pady=int(8 * self.s),
                               state='disabled', wrap='word', cursor='arrow')
        self.console.tag_config('time', foreground='#5a5a66')
        self.console.tag_config('done', foreground='#4ade80')
        self.console.tag_config('fail', foreground='#f87171')
        self.console.pack(fill='both', expand=True, pady=(int(14 * self.s), 0))
        self.started = 0
        self.selected = None
        self.refresh()

    def refresh(self):
        for w in self.list.winfo_children():
            w.destroy()
        self.installs = core.find_installs()
        if self.selected not in [i.name for i in self.installs]:
            self.selected = self.installs[0].name if self.installs else None
        if not self.installs:
            tk.Label(self.list, text='No Discord Phoenix install found', bg=BG, fg=MUTED, font=(FONT, 11)).pack(anchor='w')
        for inst in self.installs:
            InstallRow(self.list, inst, inst.name == self.selected, self.select).pack(fill='x', pady=(0, int(6 * self.s)))

    def select(self, inst):
        self.selected = inst.name
        self.refresh()

    def log(self, msg):
        t = time.perf_counter() - self.started

        def add():
            self.console.config(state='normal')
            self.console.insert('end', f'[{t:5.2f}s] ', 'time')
            tag = 'done' if msg in ('Installed', 'Uninstalled') else 'fail' if msg.startswith('Failed') else ()
            self.console.insert('end', msg + '\n', tag)
            self.console.see('end')
            self.console.config(state='disabled')
        self.after(0, add)

    DONE = {'install': 'Phoxis is installed. Discord starts again with it if it was open.',
            'repair': 'Phoxis is reinstalled.',
            'uninstall': 'Phoxis is removed. Discord is back to normal.'}

    def run(self, action):
        inst = next((i for i in self.installs if i.name == self.selected), None)
        if inst is None:
            return
        for b in self.buttons[:3]:
            b.set_enabled(False)
        self.console.config(state='normal')
        self.console.delete('1.0', 'end')
        self.console.config(state='disabled')
        self.started = time.perf_counter()

        def work():
            try:
                action(inst, self.log)
                self.after(0, lambda: messagebox.showinfo('Phoxis Installer', self.DONE.get(action.__name__, 'Done.')))
            except Exception as e:
                traceback.print_exc()
                text = str(e) or type(e).__name__
                if 'not supported' in text:
                    hint = ('Your Discord version is one Phoxis can\'t patch yet. Update Discord (restart it and let it '
                            'finish updating; turn off BlockUpdates first if you use it), then try again. If Discord is '
                            'already up to date, Phoxis needs an update for it: check GitHub.')
                else:
                    hint = 'Close Discord fully (also from the tray) and try again. If it keeps failing, try updating Discord.'
                self.after(0, lambda: messagebox.showerror('Phoxis Installer', f'{text}\n\n{hint}'))
                self.log('Failed: ' + text)
            finally:
                self.after(0, lambda: ([b.set_enabled(True) for b in self.buttons[:3]], self.refresh()))

        threading.Thread(target=work, daemon=True).start()


if __name__ == '__main__':
    Installer().mainloop()
