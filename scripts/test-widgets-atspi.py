"""Linux smoke test after cargo build --features accessibility.

Run with /usr/bin/python3 scripts/test-widgets-atspi.py. Requires tmux,
PyGObject, AT-SPI and dbus-run-session. Uses a temporary debug config.
"""

import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time


def exercise():
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    subprocess.run([
        "gdbus", "call", "--session", "--dest", "org.a11y.Bus",
        "--object-path", "/org/a11y/bus", "--method",
        "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled", "<true>",
    ], check=True)
    Atspi.init()
    desktop = Atspi.get_desktop(0)

    def descendants(root):
        for index in range(root.get_child_count()):
            child = root.get_child_at_index(index)
            if child:
                yield child
                yield from descendants(child)

    def find(name):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            desktop.clear_cache()
            for node in descendants(desktop):
                if node.get_name() == name:
                    return node
            time.sleep(0.05)
        raise AssertionError(f"Missing accessible node {name!r}")

    os.chdir(Path(__file__).resolve().parents[1])
    helpers = runpy.run_path("scripts/test-worlds.py")
    tmux, wait_for = helpers["tmux"], helpers["wait_for"]
    binary = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug/blightfugue"
    tmux("new-session", "-d", "-x", "100", "-y", "28", str(binary), "--no-update-check")
    try:
        wait_for(" (no world) ")
        tmux("send-keys", "/set widget_mode on", "Enter")
        wait_for("›", input_line=True)
        tmux("send-keys", "/set accessibility on", "Enter")
        wait_for("accessibility => on")
        assert find("Command").get_state_set().contains(Atspi.StateType.FOCUSED)
        tmux("send-keys", '/lua hp=ui.progress({label="Health",value=72})', "Enter")
        wait_for("Health  72 / 100")
        assert find("Health").get_current_value() == 72
        tmux("send-keys", "/status add mana", "Enter")
        tmux("send-keys", '/lua ui.status.set("mana",{text="MP 42",accessibility={label="Mana",role="meter",value=42,maximum=100}})', "Enter")
        wait_for("MP 42")
        assert find("Mana").get_current_value() == 42
        tmux("send-keys", "C-r", "widget_mode")
        wait_for("Command history")
        option = find("/set widget_mode on")
        assert option.get_state_set().contains(Atspi.StateType.FOCUSED)
        assert option.do_action(0)
        wait_for("› /set widget_mode on", input_line=True)
        assert find("Command").get_state_set().contains(Atspi.StateType.FOCUSED)
        tmux("send-keys", "C-u", '/lua d=ui.window({title="Profile",children={ui.input({id="name",label="Nickname"}),ui.button({id="save",label="Save"})}}); d:on_click("save",function() d:close() end); d:show()', "Enter")
        wait_for("[ Save ]")
        assert find("Nickname").get_state_set().contains(Atspi.StateType.FOCUSED)
        assert find("Save").do_action(0)
        assert find("Command").get_state_set().contains(Atspi.StateType.FOCUSED)
        with helpers["server"]() as listener:
            port = listener.getsockname()[1]
            tmux("send-keys", "C-u", f"/addworld test 127.0.0.1 {port}", "Enter")
            wait_for("Server added: test")
            tmux("send-keys", "/vsplit test", "Enter")
            with listener.accept()[0] as peer:
                peer.sendall(b"accessible-output\r\n")
                wait_for("accessible-output")
                find("Focused pane test. accessible-output. Prompt ")
                tmux("send-keys", "/pane prev", "Enter")
                wait_for("◆ console")
                peer.sendall(b"background-output\r\n")
                wait_for("background-output")
                header = tmux("capture-pane", "-p").splitlines()[0]
                label = header.split("◇ ")[-1].strip()
                assert label.startswith("test · ") and label.endswith(" unread"), header
                find(f"Background pane {label}. background-output. Prompt ")
    finally:
        tmux("kill-server")


if __name__ == "__main__":
    if os.environ.get("BLIGHTFUGUE_PRIVATE_BUS") == "1":
        with tempfile.TemporaryDirectory() as root:
            os.environ["BLIGHTFUGUE_DEBUG_DIR"] = root
            exercise()
    else:
        env = dict(os.environ, GSETTINGS_BACKEND="memory", BLIGHTFUGUE_PRIVATE_BUS="1")
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "AT_SPI_BUS_ADDRESS"):
            env.pop(key, None)
        subprocess.run([
            "dbus-run-session", "--", "sh", "-ec",
            '/usr/libexec/at-spi-bus-launcher & sleep 0.5; '
            '/usr/libexec/at-spi2-registryd & sleep 0.5; exec "$@"',
            "atspi-test", sys.executable, __file__,
        ], env=env, check=True)
