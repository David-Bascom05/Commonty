"""A program with a text, which writes it to /tmp/field whenever it changes. With an argument, a mail: it can only be read, and a letter
pressed there does something, as in many mail programs (/tmp/mail-did says which)."""
import gi, sys
gi.require_version("Gtk","4.0")
gi.require_version("Gdk","4.0")
from gi.repository import Gdk, Gtk, GLib
def up(app):
    w=Gtk.ApplicationWindow(application=app,default_width=600,default_height=400); t=Gtk.TextView(); w.set_child(t); w.present(); t.grab_focus()
    b=t.get_buffer()
    def save(*_):
        open("/tmp/field","w").write(b.get_text(b.get_start_iter(),b.get_end_iter(),True))
    if mail:
        b.set_text("it are late"); t.set_editable(False)
        keys=Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        def pressed(_, key, code, state):
            if not state & Gdk.ModifierType.CONTROL_MASK and 0x20 < key < 0x7f:
                open("/tmp/mail-did","a").write(chr(key))
        keys.connect("key-pressed",pressed); w.add_controller(keys)
    else:
        b.connect("changed",save); save()
mail=len(sys.argv)>1
a=Gtk.Application(application_id="org.example.Mail" if mail else "org.example.Field"); a.connect("activate",up); a.run([])
