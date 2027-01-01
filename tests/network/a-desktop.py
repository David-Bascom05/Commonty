# The part of a desktop that shows notices, on the session's bus: writes each
# to ~/notices, and "taken <id>" when it is taken away. SIGUSR1 presses the last.
import asyncio, os, signal
from dbus_next.aio import MessageBus
from dbus_next.service import ServiceInterface, method, signal as says

OUT = os.path.expanduser("~/notices")


def write(line):
    with open(OUT, "a") as f:
        f.write(line + "\n")


class Notices(ServiceInterface):
    given = 0

    def __init__(self):
        super().__init__("org.freedesktop.Notifications")

    @method()
    def GetCapabilities(self) -> "as":
        return ["body", "actions"]

    @method()
    def Notify(self, app: "s", was: "u", icon: "s", title: "s", text: "s", actions: "as", hints: "a{sv}", timeout: "i") -> "u":
        self.given = was or self.given + 1
        write(f"{title}: {text}")
        return self.given

    @method()
    def CloseNotification(self, n: "u"):
        write(f"taken {n}")

    @says()
    def ActionInvoked(self) -> "us":
        return [self.given, "default"]


async def main():
    bus = await MessageBus().connect()
    n = Notices()
    bus.export("/org/freedesktop/Notifications", n)
    await bus.request_name("org.freedesktop.Notifications")
    asyncio.get_running_loop().add_signal_handler(signal.SIGUSR1, n.ActionInvoked)
    write("there")
    await asyncio.Event().wait()


asyncio.run(main())
