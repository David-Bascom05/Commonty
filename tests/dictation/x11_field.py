"""A program with a text and a password in it, which writes its text to a file whenever it changes: x11_field.py NAME TEXT. Named Mail its
text can only be read, and a letter pressed there does something, as in many mail programs: /tmp/Mail.did says which."""
import os
import sys
import gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk
name, text = sys.argv[1:]
GLib.set_prgname(name)
Gdk.set_program_class(name)
w = Gtk.Window(title=name, default_width=400, default_height=300)
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
t, secret = Gtk.TextView(accepts_tab=False), Gtk.Entry(visibility=False, text="hunter2")
box.pack_start(t, True, True, 0)
box.pack_start(secret, False, False, 0)
w.add(box)
b = t.get_buffer()
def save(*_):
    # whole, whenever it is read
    with open(f"/tmp/{name}.new", "w") as f:
        f.write(b.get_text(b.get_start_iter(), b.get_end_iter(), True))
    os.replace(f"/tmp/{name}.new", f"/tmp/{name}")
b.connect("changed", save)
b.set_text(text)
save()
if name == "Mail":
    t.set_editable(False)
    def pressed(_, e):
        if not e.state & Gdk.ModifierType.CONTROL_MASK and 0x20 < e.keyval < 0x7f:
            with open("/tmp/Mail.did", "a") as f:
                f.write(chr(e.keyval))
    w.connect("key-press-event", pressed)
w.connect("destroy", Gtk.main_quit)
w.show_all()
t.grab_focus()
Gtk.main()
