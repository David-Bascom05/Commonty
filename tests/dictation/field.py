import gi, sys
gi.require_version("Gtk","4.0")
from gi.repository import Gtk, GLib
def up(app):
    w=Gtk.ApplicationWindow(application=app,default_width=600,default_height=400); t=Gtk.TextView(); w.set_child(t); w.present(); t.grab_focus()
    b=t.get_buffer()
    def save(*_):
        open("/tmp/field","w").write(b.get_text(b.get_start_iter(),b.get_end_iter(),True))
    b.connect("changed",save); save()
a=Gtk.Application(application_id="org.example.Field"); a.connect("activate",up); a.run()
