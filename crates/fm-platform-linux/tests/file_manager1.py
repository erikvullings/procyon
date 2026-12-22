"""Stand-in for a desktop file manager: records the URIs of `FileManager1.ShowItems`."""

import sys
from pathlib import Path

from gi.repository import Gio, GLib

record, ready = Path(sys.argv[1]), Path(sys.argv[2])

INTERFACE = """
<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowItems">
      <arg type="as" direction="in"/>
      <arg type="s" direction="in"/>
    </method>
  </interface>
</node>
"""


def show_items(_connection, _sender, _path, _interface, _method, parameters, invocation):
    uris, _startup_id = parameters.unpack()
    record.write_text("".join(f"{uri}\n" for uri in uris))
    invocation.return_value(None)


def acquired(connection, _name):
    interface = Gio.DBusNodeInfo.new_for_xml(INTERFACE).interfaces[0]
    connection.register_object("/org/freedesktop/FileManager1", interface, show_items)
    ready.write_text("ready\n")


Gio.bus_own_name(
    Gio.BusType.SESSION,
    "org.freedesktop.FileManager1",
    Gio.BusNameOwnerFlags.NONE,
    None,
    acquired,
    None,
)
GLib.MainLoop().run()
