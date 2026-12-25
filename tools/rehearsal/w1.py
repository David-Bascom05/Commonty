from update import *
import update, shutil
update.USERS = "new"
import reh
reh.setup()
s = reh.load(); s.setdefault("app", {})
def save(): reh.save(s)
def round_(t, writer, readers=DEVICES, tag=None, cross_to=None):
    head(s, t)
    make(s, writer, tag)
    settle(s, DEVICES + ("ann",))
    for w in readers: verify(s, w)
    if cross_to: cross(s, writer, cross_to, tag + "a"); cross(s, cross_to, writer, tag + "b")
    save()
round_("0 today's release (new users Worker only adds routes)", "laptop", tag="s0", readers=("desktop",))
make(s, "desktop", "s0d"); make(s, "laptop", "s0e"); save()
reh.storage(s, "new", limits=False); reh.stop(s, "mail"); __import__("time").sleep(2); reh.mail(s, "new"); save()
round_("1 Workers first: storage and mail new", "laptop", tag="w1", cross_to="desktop")
s["app"]["laptop"] = "new"; save()
round_("2 the laptop updated; desktop, away, ann behind; boxes old", "laptop", tag="w2", cross_to="desktop")
round_("2b writing on the device left behind", "desktop", tag="w2b", readers=("laptop",))
for i, b in enumerate(("box1", "box2", "box3")):
    reh.box(s, b, "new"); save()
    if b == "box1": reh.mailbox(s, "new"); save()
    round_(f"3.{i+1} {b} updated", "laptop", tag=f"b{i+1}", cross_to="desktop", readers=("laptop", "desktop") if i < 2 else DEVICES)
jump(s, "+6d")
round_("4 six days later, desktop still behind", "desktop", tag="d6", cross_to="laptop")
s["app"]["desktop"] = "new"; s["app"]["away"] = "new"; s["app"]["ann"] = "new"; save()
round_("5 everyone updated", "desktop", tag="all", cross_to="laptop")
s["app"]["laptop"] = "old"; save()
round_("6 the laptop goes back a version", "laptop", tag="back", cross_to="desktop")
s["app"]["laptop"] = "new"; save()
round_("7 and forward again", "laptop", tag="fwd", readers=("laptop", "desktop"))
