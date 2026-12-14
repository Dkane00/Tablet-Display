# Screen capture on Wayland for tablet-display (run by wayland.rs with python3).
#
#   query                                   print the source types on offer
#   stream TYPES CURSOR TOKENFILE GST...    ask the desktop for a screen, then
#                                           run gst-launch-1.0 on it (H.264 on stdout)
#
# The desktop's screen-sharing portal (xdg-desktop-portal) hands out a PipeWire
# stream. It may ask the user which screen; the token it returns is saved so it
# usually asks only once. The portal session lasts as long as this program.
# Lines "geometry X Y W H LAYOUT_W LAYOUT_H" on stderr say where the captured
# screen lies in the desktop, so touches can be aimed at it.
import ctypes
import os
import signal
import subprocess
import sys

from gi.repository import Gio, GLib

NAME = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
CAST = "org.freedesktop.portal.ScreenCast"

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
count = 0


def fail(why):
    print("portal: " + why, file=sys.stderr, flush=True)
    sys.exit(1)


def prop(name):
    reply = bus.call_sync(NAME, PATH, "org.freedesktop.DBus.Properties", "Get",
                          GLib.Variant("(ss)", (CAST, name)), None, 0, 5000, None)
    return reply.unpack()[0]


def request(method, signature, args, options):
    """Calls a portal method and waits for its Response signal."""
    global count
    count += 1
    token = "tabletdisplay%d_%d" % (os.getpid(), count)
    sender = bus.get_unique_name()[1:].replace(".", "_")
    handle = "%s/request/%s/%s" % (PATH, sender, token)
    loop = GLib.MainLoop()
    answer = []

    def response(*a):
        answer.extend(a[5].unpack())
        loop.quit()

    sub = bus.signal_subscribe(NAME, "org.freedesktop.portal.Request", "Response", handle, None,
                               0, response)
    options["handle_token"] = GLib.Variant("s", token)
    bus.call_sync(NAME, PATH, CAST, method, GLib.Variant(signature, args + (options,)), None, 0, 5000, None)
    timer = GLib.timeout_add_seconds(120, loop.quit)  # nobody answered the dialog
    loop.run()
    bus.signal_unsubscribe(sub)
    if not answer:
        fail("no answer to the screen-sharing request")
    GLib.source_remove(timer)
    if answer[0] != 0:
        fail("the screen-sharing request was cancelled or refused")
    return answer[1]


def die_with_parent():
    ctypes.CDLL(None).prctl(1, signal.SIGKILL)  # PR_SET_PDEATHSIG


def watch_geometry(stream):
    """Reports where the captured screen is, now and whenever screens change."""
    try:
        os.environ["GDK_BACKEND"] = "wayland"
        import gi
        gi.require_version("Gdk", "3.0")
        from gi.repository import Gdk
        display = Gdk.Display.get_default()
        if display is None:
            return

        def screens():
            found = []
            for i in range(display.get_n_monitors()):
                g = display.get_monitor(i).get_geometry()
                found.append((g.x, g.y, g.width, g.height))
            return found

        before = screens()
        last = []

        def report():
            now = screens()
            if not now:
                return True
            if "position" in stream and "size" in stream:
                target = tuple(stream["position"]) + tuple(stream["size"])
            else:  # a new virtual screen: the one that was not there before
                target = ([s for s in now if s not in before] or now)[-1]
            left = min(s[0] for s in now)
            top = min(s[1] for s in now)
            line = "geometry %d %d %d %d %d %d" % (
                target[0] - left, target[1] - top, target[2], target[3],
                max(s[0] + s[2] for s in now) - left, max(s[1] + s[3] for s in now) - top)
            if last != [line]:
                last[:] = [line]
                print(line, file=sys.stderr, flush=True)
            return True

        report()
        GLib.timeout_add_seconds(1, report)
    except (ImportError, ValueError) as e:
        print("portal: cannot read the screen layout (%s)" % e, file=sys.stderr, flush=True)


def stream(types, cursor, token_file, gst):
    die_with_parent()  # do not outlive tablet-display
    version = prop("version")
    session_token = "tabletdisplay%d" % os.getpid()
    session = request("CreateSession", "(a{sv})", (),
                      {"session_handle_token": GLib.Variant("s", session_token)})["session_handle"]
    options = {"types": GLib.Variant("u", types), "multiple": GLib.Variant("b", False)}
    if version >= 2:
        if prop("AvailableCursorModes") & cursor:
            options["cursor_mode"] = GLib.Variant("u", cursor)
    if version >= 4:
        options["persist_mode"] = GLib.Variant("u", 2)  # until revoked
        if os.path.exists(token_file):
            with open(token_file) as f:
                options["restore_token"] = GLib.Variant("s", f.read().strip())
    request("SelectSources", "(oa{sv})", (session,), options)
    result = request("Start", "(osa{sv})", (session, ""), {})
    if result.get("restore_token"):  # each token works once: keep the new one
        os.makedirs(os.path.dirname(token_file), exist_ok=True)
        fd = os.open(token_file, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        os.write(fd, result["restore_token"].encode())
        os.close(fd)
    if not result.get("streams"):
        fail("the desktop returned no screen")
    node, info = result["streams"][0]

    reply, fds = bus.call_with_unix_fd_list_sync(
        NAME, PATH, CAST, "OpenPipeWireRemote", GLib.Variant("(oa{sv})", (session, {})),
        None, 0, 5000, None, None)
    fd = fds.get(reply.unpack()[0])
    args = [a.replace("@FD@", str(fd)).replace("@NODE@", str(node)) for a in gst]
    child = subprocess.Popen(["gst-launch-1.0"] + args, pass_fds=[fd], preexec_fn=die_with_parent)

    loop = GLib.MainLoop()
    bus.signal_subscribe(NAME, "org.freedesktop.portal.Session", "Closed", session, None, 0,
                         lambda *a: loop.quit())
    GLib.timeout_add(200, lambda: child.poll() is None or loop.quit())
    watch_geometry(info)
    loop.run()
    if child.poll() is None:
        child.kill()


try:
    if sys.argv[1] == "query":
        print(prop("AvailableSourceTypes"))
    else:
        stream(int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5:])
except GLib.Error as e:
    fail("no screen-sharing portal here (%s)" % e.message)
