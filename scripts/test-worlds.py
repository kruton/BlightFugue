"""Run after cargo build. Requires tmux and Python 3."""

import base64
import os
import shlex
import select
import socket
import subprocess
import tempfile
import time
from pathlib import Path


def tmux(*args):
    return subprocess.check_output(
        ["tmux", "-L", f"blight-worlds-{os.getpid()}", *args], text=True
    )


def server():
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(5)
    return listener


def wait_for(text, *, input_line=False):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        screen = tmux("capture-pane", "-p")
        if (screen.splitlines()[-1] == text if input_line else text in screen):
            return
        time.sleep(0.05)
    raise AssertionError(f"Missing {text!r} in terminal output\n{screen}")


def wait_mouse_mode(expected):
    deadline = time.monotonic() + 5
    while tmux("display-message", "-p", "#{mouse_any_flag}").strip() != expected:
        if time.monotonic() > deadline:
            raise AssertionError(f"Mouse capture did not switch to {expected}")
        time.sleep(0.05)


def wait_status(text, *, visible=True):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        rows = tmux("capture-pane", "-p").splitlines()
        if (text in rows[-2]) == visible:
            return rows
        time.sleep(0.05)
    raise AssertionError(f"Unexpected status for {text!r}: {rows[-4:]}")


def mouse(column, row, button=0):
    sequence = f"\x1b[<{button};{column + 1};{row + 1}M"
    if button == 0:
        sequence += f"\x1b[<0;{column + 1};{row + 1}m"
    tmux("send-keys", "-H", *(f"{byte:02x}" for byte in sequence.encode()))


def mouse_on(text, button=0):
    wait_for(text)
    rows = tmux("capture-pane", "-p").splitlines()
    for y, row in reversed(list(enumerate(rows[:-1]))):
        if text in row:
            mouse(row.index(text), y, button)
            return
    raise AssertionError(f"No row for {text}")


def drag_to_copy(text, *, across=False):
    wait_for(text)
    rows = tmux("capture-pane", "-p").splitlines()
    y = max(i for i, row in enumerate(rows[:-1]) if text in row) + 1
    x = rows[y - 1].index(text) + 1
    end = 110 if across else x + len(text) - 1
    sequence = f"\x1b[<0;{x};{y}M\x1b[<32;{end};{y}M\x1b[<0;{end};{y}m"
    expect_clipboard(text, "send-keys", "-H", *(f"{byte:02x}" for byte in sequence.encode()))


def expect_clipboard(text, *action):
    with tempfile.NamedTemporaryFile() as capture:
        tmux("set-option", "-s", "set-clipboard", "off")
        tmux("pipe-pane", "cat > " + shlex.quote(capture.name))
        try:
            tmux(*action)
            expected = b"\x1b]52;c;" + base64.b64encode(text.encode())
            deadline = time.monotonic() + 5
            while expected not in Path(capture.name).read_bytes():
                if time.monotonic() > deadline:
                    raise AssertionError("Missing OSC 52 clipboard output")
                time.sleep(0.05)
        finally:
            tmux("pipe-pane")


def expect_silence(*peers):
    readable, _, _ = select.select(peers, [], [], 0.2)
    for peer in readable:
        raise AssertionError(
            f"Unexpected data on {peer.getsockname()}: {peer.recv(1024)!r}"
        )


def expect_command(peer, command):
    with peer.makefile("rb", buffering=0) as replies:
        received = replies.readline()
    expected = (command + "\r\n").encode()
    if received != expected:
        raise AssertionError(
            f"{peer.getsockname()} received {received!r}, expected {expected!r}"
        )


def exercise(first, second):
    a = f"127.0.0.1:{first.getsockname()[1]}"
    b = f"127.0.0.1:{second.getsockname()[1]}"
    wait_status(" (no world) ")
    wait_for("BlightFugue")
    wait_for("fork of Blightmud")
    tmux("send-keys", "/help", "Enter")
    wait_for("Search help")
    tmux("send-keys", "copy previous output")
    wait_for("› widgets  ·  Output recall  —  Find and copy received lines")
    tmux("send-keys", "Enter")
    wait_for("Ctrl-Y copies")
    tmux("send-keys", "End", "/help ? split worlds", "Enter")
    wait_for("Search help")
    wait_for("split worlds")
    tmux("send-keys", "C-g")
    wait_for("›", input_line=True)
    for world, text in [(a, "previous-one"), (b, "previous-two")]:
        directory = Path(os.environ["BLIGHTFUGUE_DEBUG_DIR"]) / "data" / "logs" / world.replace(":", "%3A")
        directory.mkdir(parents=True, exist_ok=True)
        (directory / "20000101.00:00:00.log").write_text(
            f"outside-tail\n{text}\n[12:34:56] > private-input\nlast-{text}\n"
        )
    wait_mouse_mode("1")
    tmux("send-keys", "/set mouse_enabled off", "Enter")
    wait_for("mouse_enabled => off")
    wait_mouse_mode("0")
    wait_for("›", input_line=True)
    tmux("send-keys", "/")
    wait_for("Tab complete")
    tmux("send-keys", "con")
    wait_for("› /connect")
    wait_for("/console")
    tmux("send-keys", "Down")
    wait_for("› /console")
    wait_for("› /con", input_line=True)
    tmux("send-keys", "Up")
    wait_for("› /connect")
    tmux("send-keys", "Down", "Tab")
    wait_for("› /console", input_line=True)
    assert "Tab complete" not in tmux("capture-pane", "-p")
    tmux("send-keys", "Tab")
    wait_for("› /reconnect", input_line=True)
    tmux("send-keys", "C-u", "/")
    wait_for("Tab complete")
    tmux("send-keys", "Up")
    wait_for("› /world")
    wait_for("› /", input_line=True)
    tmux("send-keys", "Down")
    wait_for("› /activity")
    tmux("send-keys", "C-u", "/wo")
    wait_for("› /world")
    tmux("send-keys", "Up")
    wait_for("› /listworlds")
    tmux("send-keys", "Enter")
    wait_for("› /listworlds", input_line=True)
    tmux("send-keys", "Enter")
    wait_for("›", input_line=True)
    tmux("send-keys", "/ep")
    wait_for("› /help")
    wait_for("› /ep", input_line=True)
    tmux("send-keys", "Tab")
    wait_for("› /help", input_line=True)
    tmux("send-keys", "C-u", "/world", "Enter")
    wait_for("›", input_line=True)
    tmux("send-keys", "/wor")
    wait_for("› /world")
    tmux("send-keys", "Escape")
    time.sleep(0.3)
    wait_for("› /wor", input_line=True)
    assert "Tab complete" not in tmux("capture-pane", "-p")
    tmux("send-keys", "Up")
    wait_for("› /world", input_line=True)
    tmux("send-keys", "Down")
    wait_for("› /wor", input_line=True)
    tmux("send-keys", "C-u")
    tmux("send-keys", "/set widget_mode off", "Enter")
    wait_for("widget_mode => off")
    tmux("send-keys", "/world " + a.replace(":", " "), "Enter")
    with first.accept()[0] as first_peer:
        first_peer.settimeout(5)
        wait_for(f"[{a} connected]")
        wait_for("last-previous-one")
        screen = tmux("capture-pane", "-p")
        assert screen.count("last-previous-one") == 1
        assert "outside-tail" not in screen and "private-input" not in screen
        assert screen.index("last-previous-one") < screen.index("Connected to " + a)
        exercise_terminal_input(first_peer)
        tmux("send-keys", "/connect -b " + b.replace(":", " "), "Enter")
        with second.accept()[0] as peer:
            peer.settimeout(5)
            peer.sendall(b"background-text\r\n")
            wait_for(f"{b} connected +")
            wait_for(f"[{a} connected]")
            draft_a, draft_b = "say hello", "look north"
            tmux("send-keys", draft_a)
            wait_for(draft_a, input_line=True)
            tmux("send-keys", "M-w")
            wait_for(f"[{b} connected]")
            wait_for("background-text")
            wait_for("last-previous-two")
            assert "last-previous-one" not in tmux("capture-pane", "-p")
            peer.sendall(b"live-after-switch\r\n")
            wait_for("live-after-switch")
            tmux("send-keys", draft_b)
            wait_for(draft_b, input_line=True)
            tmux("send-keys", "M-Left")
            wait_for(f"[{a} connected]")
            wait_for(draft_a, input_line=True)
            expect_silence(first_peer, peer)
            tmux("send-keys", "Enter")
            expect_command(first_peer, draft_a)
            expect_silence(first_peer, peer)
            tmux("send-keys", "M-Right")
            wait_for(f"[{b} connected]")
            wait_for(draft_b, input_line=True)
            tmux("send-keys", "Enter")
            expect_command(peer, draft_b)
            expect_silence(first_peer, peer)
            tmux("send-keys", "M-Left")
            wait_for(f"[{a} connected]")
            exercise_recall(first_peer, peer)
            tmux("send-keys", f"/send -w{b} test", "Enter")
            expect_command(peer, "test")
            tmux("send-keys", "/bg", "Enter")
            wait_for("[console]")
            tmux("send-keys", f"/fg {a}", "Enter")
            wait_for(f"[{a} connected]")
            tmux("send-keys", "/listsockets", "Enter")
            wait_for("unread")
            tmux("send-keys", "M-Right")
            wait_for(f"[{b} connected]")
            exercise_reader(a, b, first_peer, peer)
            exercise_widgets(a, b, first_peer, peer)
            tmux("send-keys", "/lua script.reset()", "Enter")
            wait_for("Done")
            tmux("send-keys", f"/fg {b}", "Enter")
            wait_for(f"[{b} connected]")
            tmux("send-keys", "/probe", "Enter")
            wait_for(f"loaded twice in {b}")


def paste(text):
    tmux("set-buffer", "--", text)
    tmux("paste-buffer", "-p", "-r")


def exercise_terminal_input(peer):
    for key, binding in (("C-PPage", "ctrl-pageup"), ("C-NPage", "ctrl-pagedown")):
        tmux("send-keys", key)
        wait_for("bound " + binding)
    tmux("send-keys", "say wrong")
    tmux("send-keys", "-H", "1b", "7f")
    paste("Café\r\n世界")
    wait_for("say Café 世界", input_line=True)
    expect_silence(peer)
    tmux("send-keys", "Enter")
    expect_command(peer, "say Café 世界")
    wait_for("", input_line=True)
    tmux("send-keys", "Enter")
    expect_command(peer, "")
    tmux("send-keys", "C-r")
    paste("世界")
    wait_for("[World 1/1] 世界 → say Café 世界")
    tmux("send-keys", "BTab")
    wait_for("[Global 1/1] 世界")
    tmux("send-keys", "Escape")
    wait_for("", input_line=True)
    expect_silence(peer)


def exercise_recall(first, second):
    tmux("send-keys", "draft", "Left", "C-r")
    wait_for("[World")
    tmux("send-keys", "C-u", "lknrth")
    wait_for("[World 0/0] lknrth")
    tmux("send-keys", "Tab")
    wait_for("[Global 1/1] lknrth")
    tmux("send-keys", "C-g")
    wait_for("draft", input_line=True)
    assert tmux("display-message", "-p", "#{cursor_x}").strip() == "4"
    tmux("send-keys", "C-r", "C-u", "lknrth", "Tab", "Enter")
    wait_for("look north", input_line=True)
    expect_silence(first, second)
    tmux("send-keys", "Enter")
    expect_command(first, "look north")
    expect_silence(first, second)


def exercise_reader(a, b, first, second):
    tmux("send-keys", "/set mouse_enabled on", "Enter")
    wait_for("mouse_enabled => on")
    wait_mouse_mode("1")
    tmux("send-keys", "/set reader_mode on", "Enter")
    wait_for("reader_mode => on")
    wait_mouse_mode("0")
    tmux("send-keys", "reader-draft", "F5", "Alex")
    wait_for("[Profile editor] Name: Alex", input_line=True)
    tmux("send-keys", "Tab", "private")
    wait_for("[Profile editor] PIN: •••••••", input_line=True)
    tmux("send-keys", "C-g")
    wait_for("reader-draft", input_line=True)
    expect_silence(first, second)
    tmux("send-keys", "C-u")
    wait_for("", input_line=True)
    before_search = tmux("capture-pane", "-p").splitlines()[-1]
    tmux("send-keys", "C-r", "syhlo", "Tab")
    wait_for("[Global 1/1] syhlo")
    tmux("send-keys", "C-g")
    wait_for(before_search, input_line=True)
    second.sendall(b"reader-second-live\r\n")
    wait_for("reader-second-live")
    tmux("send-keys", "look north")
    wait_for("look north", input_line=True)
    tmux("send-keys", "Left", "Left")
    first.sendall(b"reader-first-unread\r\n")
    expect_silence(first, second)
    assert "reader-first-unread" not in tmux("capture-pane", "-p")
    tmux("send-keys", "C-r", "Tab")
    wait_for("[Global 1/1] look north")
    tmux("send-keys", "M-w")
    wait_for(f"[World: {a}]")
    wait_for("reader-first-unread")
    tmux("send-keys", "say hello")
    wait_for("say hello", input_line=True)
    tmux("send-keys", "M-Right")
    wait_for(f"[World: {b}]")
    wait_for("look north", input_line=True)
    second.sendall(b"reader-still-live\r\n")
    wait_for("reader-still-live")
    assert tmux("display-message", "-p", "#{cursor_x}").strip() == "8"
    expect_silence(first, second)
    tmux("send-keys", "Enter")
    expect_command(second, "look north")
    tmux("send-keys", "M-Left")
    wait_for("say hello", input_line=True)
    tmux("resize-window", "-x", "120", "-y", "36")
    wait_for("resized 120x36")
    wait_for("say hello", input_line=True)
    transcript = tmux("capture-pane", "-p")
    for line in ("reader-first-unread", "reader-second-live", "reader-still-live"):
        assert transcript.count(line) == 1, transcript
    tmux("send-keys", "Enter")
    expect_command(first, "say hello")
    tmux("send-keys", "/set reader_mode off", "Enter")
    wait_for(f"[{a} connected]")
    wait_for("reader-first-unread")
    assert "reader-second-live" not in tmux("capture-pane", "-p")
    wait_mouse_mode("1")


def wait_divider(column):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        header = tmux("capture-pane", "-p").splitlines()[0]
        if header.find("│") == column:
            return
        time.sleep(0.05)
    raise AssertionError(f"Expected divider in column {column}, got {header!r}")


def exercise_panes(a, b, first, second):
    tmux("send-keys", f"/vsplit {b}", "Enter")
    wait_for(f"◆ {b}")
    first.sendall(b"left-live-output\r\n")
    second.sendall(b"right-live-output\r\n")
    wait_for("left-live-output")
    wait_for("right-live-output")
    wait_for(f"◇ {a} · 1 unread")
    drag_to_copy("left-live-output", across=True)
    header = tmux("capture-pane", "-p").splitlines()[0]
    divider = header.index("│") + 1
    sequence = f"\x1b[<0;{divider};6M\x1b[<32;42;6M\x1b[<0;42;6m"
    tmux("send-keys", "-H", *(f"{byte:02x}" for byte in sequence.encode()))
    wait_divider(40)
    tmux("send-keys", "/pane balance", "Enter")
    first.sendall(b"".join(f"scroll-{i:02}\r\n".encode() for i in range(40)))
    wait_for("scroll-39")
    mouse(4, 5, 64)
    wait_for("scroll-06")
    assert "scroll-39" not in tmux("capture-pane", "-p")
    wait_for(f"◆ {b}")
    mouse(4, 5, 65)
    wait_for("scroll-39")
    mouse(4, 5)
    wait_for(f"◆ {a}")
    tmux("send-keys", "End")
    tmux("send-keys", "pane-draft", "M-Down")
    wait_for(f"◆ {b}")
    wait_for("›", input_line=True)
    with server() as listener:
        port = listener.getsockname()[1]
        tmux("send-keys", f"/add_server pane3 127.0.0.1 {port}", "Enter")
        wait_for("Server added: pane3")
        tmux("send-keys", "/hsplit pane3", "Enter")
        with listener.accept()[0] as third:
            wait_for("◆ pane3")
            third.sendall(b"third-online\r\n")
            wait_for("third-online")
            tmux("send-keys", "check-third", "Enter")
            expect_command(third, "check-third")
            tmux("send-keys", "/pane up", "Enter")
            wait_for(f"◆ {b}")
            tmux("send-keys", "/pane down", "Enter")
            wait_for("◆ pane3")
            tmux("send-keys", "/pane close", "Enter")
            wait_for(f"◆ {b}")
            tmux("send-keys", "/dc pane3", "Enter")
    tmux("send-keys", "/console", "Enter")
    wait_for("◆ console")
    wait_for(f"◇ {a}")
    tmux("send-keys", f"/fg {b}", "Enter")
    wait_for(f"◆ {b}")
    wait_for(f"◇ {a}")
    tmux("send-keys", "/set reader_mode on", "Enter")
    wait_for("reader_mode => on")
    tmux("send-keys", "/set reader_mode off", "Enter")
    wait_for(f"◆ {b}")
    wait_for(f"◇ {a}")
    tmux("send-keys", "/lua ui.panes.resize(60)", "Enter")
    wait_divider(47)
    tmux("send-keys", "/panes", "Enter")
    wait_for(f"{b} 72x33")
    tmux("send-keys", "/pane left", "Enter")
    wait_for("› pane-draft", input_line=True)
    tmux("send-keys", "C-u", "/pane only", "Enter")
    wait_status(f" {a} ")


def exercise_play(first, second):
    first.sendall(b"Zylarion holds #1234.\r\n")
    mouse_on("#1234")
    wait_for("MOO inspector")
    tmux("send-keys", "C-g", "tell Zyl", "Tab")
    wait_for("› tell Zylarion", input_line=True)
    tmux("send-keys", "C-x")
    wait_for("›", input_line=True)
    tmux("send-keys", "M-x")
    wait_for("› tell Zylarion", input_line=True)
    tmux("send-keys", "C-u", "M-r")
    wait_for("Output recall")
    tmux("send-keys", "Zylarion")
    wait_for("1/1")
    expect_clipboard("Zylarion holds #1234.", "send-keys", "C-y")
    wait_for("Sent to terminal clipboard")
    tmux("set-option", "-s", "set-clipboard", "on")
    try:
        tmux("set-buffer", "unchanged")
        tmux("send-keys", "C-y")
        deadline = time.monotonic() + 5
        while tmux("save-buffer", "-") != "Zylarion holds #1234.":
            if time.monotonic() > deadline:
                raise AssertionError("Recall selection did not reach the tmux clipboard")
            time.sleep(0.05)
    finally:
        tmux("set-option", "-s", "set-clipboard", "off")
    tmux("send-keys", "nonexistent", "C-y")
    wait_for("No line to copy")
    tmux("send-keys", "C-u")
    wait_for("Ctrl-Y copy")
    tmux("send-keys", "Tab")
    wait_for("Global")
    tmux("send-keys", "C-g", "/activity", "Enter")
    wait_for("Activity")
    tmux("send-keys", "C-g", "/repeat 0.1 2 knock", "Enter")
    expect_command(first, "knock")
    expect_command(first, "knock")
    expect_silence(first, second)


def exercise_simpleedit(first, second):
    first.sendall(b"#$#mcp version: 2.1 to: 2.1\r\n")
    with first.makefile("rb", buffering=0) as replies:
        response = replies.readline().decode()
        assert response.startswith("#$#mcp authentication-key: "), response
        key = response.split()[2]
        package = "dns-org-mud-moo-simpleedit"
        expect_command(first, f"#$#mcp-negotiate-can {key} package: {package} min-version: 1.0 max-version: 1.0")
        expect_command(first, f"#$#mcp-negotiate-can {key} package: mcp-negotiate min-version: 1.0 max-version: 2.0")
        expect_command(first, f"#$#mcp-negotiate-can {key} package: test-echo min-version: 1.0 max-version: 1.0")
        expect_command(first, f"#$#mcp-negotiate-end {key}")
        first.sendall((
            f"#$#mcp-negotiate-can {key} package: test-echo min-version: 1.0 max-version: 1.0\r\n"
            f"#$#mcp-negotiate-end {key}\r\n"
            f'#$#test-echo-ping {key} text: "live test"\r\n'
            '#$"#$#literal-output\r\n'
        ).encode())
        expect_command(first, f'#$#test-echo-pong {key} text: "live test"')
        wait_for("Received MCP live test")
        wait_for("#$#literal-output")
        assert '#$"#$#literal-output' not in tmux("capture-pane", "-p")
        tmux("send-keys", "-l", "#$#literal-input")
        tmux("send-keys", "Enter")
        expect_command(first, '#$"#$#literal-input')
        first.sendall((
            f'#$#{package}-content {key} reference: "#1.test" name: "Server document" '
            'type: moo-code content*: "" _data-tag: abc\r\n'
            '#$#* abc content:   return 1;  \r\n'
            '#$#: abc\r\n'
        ).encode())
        wait_for("Server document")
        expect_silence(first, second)
        tmux("send-keys", "x", "C-z", "Enter", "finished", "Tab", "Enter")
        header = replies.readline().decode()
        assert header.startswith(f'#$#{package}-set {key} content*: "" reference: #1.test type: moo-code '), header
        tag = header.split()[-1]
        expect_command(first, f"#$#* {tag} content:   return 1;  ")
        expect_command(first, f"#$#* {tag} content: finished")
        expect_command(first, f"#$#: {tag}")
        expect_silence(first, second)


def exercise_widgets(a, b, first, second):
    tmux("send-keys", "/set widget_mode on", "Enter")
    wait_for("›", input_line=True)
    wait_status(f" {a} ")
    exercise_panes(a, b, first, second)
    exercise_play(first, second)
    exercise_simpleedit(first, second)
    tmux("send-keys", "dialog-draft", "F5")
    wait_for("Profile editor")
    tmux("send-keys", "Ada", "Tab", "private-value", "Tab", "Space")
    wait_for("☑ Visible")
    assert "private-value" not in tmux("capture-pane", "-p")
    tmux("send-keys", "M-Right")
    wait_status(f" {b} ")
    assert "Profile editor" not in tmux("capture-pane", "-p")
    expect_silence(first, second)
    tmux("send-keys", "M-Left")
    wait_for("Name: Ada")
    mouse_on("[ Apply ]")
    wait_for("› dialog-draft", input_line=True)
    expect_command(first, "profile Ada true")
    expect_silence(first, second)
    tmux("send-keys", "C-u", "F5")
    wait_for("Profile editor")
    tmux("send-keys", "C-g")
    wait_for("›", input_line=True)
    tmux("send-keys", "/wo")
    drag_to_copy("/listworlds")
    wait_for("› /wo", input_line=True)
    mouse_on("/listworlds", 65)
    wait_for("› /unworld")
    mouse_on("/listworlds")
    wait_for("› /listworlds", input_line=True)
    expect_silence(first, second)
    tmux("send-keys", "C-u", "/wo")
    wait_for("Tab complete")
    mouse(60, 2)
    time.sleep(0.15)
    wait_for("› /wo", input_line=True)
    assert "Tab complete" not in tmux("capture-pane", "-p")
    tmux("send-keys", "C-u", "a界c")
    wait_for("› a界c", input_line=True)
    mouse(5, len(tmux("capture-pane", "-p").splitlines()) - 1)
    tmux("send-keys", "b")
    wait_for("› a界bc", input_line=True)
    tmux("send-keys", "C-a", "C-k", "F4")
    mouse_on("south")
    wait_for("› go south", input_line=True)
    expect_silence(first, second)
    tmux("send-keys", "C-u")
    tmux("send-keys", "/status add hp --row 2", "Enter")
    tmux("send-keys", '/lua ui.status.set("hp","HP 95")', "Enter")
    rows = wait_status("HP 95")
    assert rows[-2].strip() == "HP 95" and f" {a} " in rows[-3], rows
    tmux("send-keys", "/status hide", "Enter")
    wait_status("HP 95", visible=False)
    tmux("send-keys", "/status show", "Enter")
    wait_status("HP 95")
    tmux("send-keys", "/status reset", "Enter")
    wait_status(f" {a} ")
    tmux("send-keys", "/status add hp -w", "Enter")
    wait_status("HP 95")
    tmux("send-keys", "/status move hp 1 -w", "Enter")
    wait_status(f"HP 95   {a} ")
    tmux("send-keys", "/status remove hp -w", "Enter")
    wait_status("HP 95", visible=False)
    tmux("send-keys", "/clock TEST -w", "Enter")
    wait_status("TEST")
    tmux("send-keys", "/status reset -w", "Enter")
    wait_status("TEST", visible=False)
    tmux("send-keys", '/lua hp = ui.progress({label="Health", value=72})', "Enter")
    wait_for("Health  72 / 100")
    tmux("send-keys", "C-r", "syhlo")
    wait_for("Command history  World")
    tmux("send-keys", "Tab")
    wait_for("Command history  Global")
    first.sendall(b"live-while-open\r\n")
    wait_for("live-while-open")
    wait_status(f" {a} ")
    wait_for("Command history  Global")
    mouse_on("› say hello")
    wait_for("› say hello", input_line=True)
    wait_status(f" {a} ")
    expect_silence(first, second)
    tmux("send-keys", "M-Right")
    wait_status(f" {b} ")
    assert "Health  72 / 100" not in tmux("capture-pane", "-p")
    tmux("send-keys", "F4")
    wait_for("Travel menu")
    tmux("send-keys", "Down", "Enter")
    wait_for("› go south", input_line=True)
    tmux("send-keys", "Enter")
    expect_command(second, "go south")
    tmux("send-keys", "/set reduce_motion on", "Enter")
    wait_for("reduce_motion => on")
    tmux("send-keys", "/set high_contrast on", "Enter")
    wait_for("high_contrast => on")
    tmux("send-keys", "M-Left")
    wait_for("Health  72 / 100")
    wait_for("› say hello", input_line=True)
    tmux("send-keys", "C-r")
    wait_for("Command history  World")
    tmux("resize-window", "-x", "72", "-y", "17")
    wait_for("╰" + "─" * 66 + "╯")
    wait_for("Command history  World")
    tmux("send-keys", "C-g")
    wait_for("resized 72x17")
    wait_for("› say hello", input_line=True)
    tmux("send-keys", "Enter")
    expect_command(first, "say hello")
    tmux("send-keys", "/set reader_mode on", "Enter")
    wait_for("reader_mode => on")
    tmux("send-keys", "/status", "Enter")
    wait_for(f"world {a}")
    tmux("send-keys", "F4")
    wait_for("[Travel menu 1/2]")
    tmux("send-keys", "C-g", "/set reader_mode off", "Enter")
    wait_for("Health  72 / 100")
    tmux("send-keys", "/set widget_mode off", "Enter")
    wait_for("widget_mode => off")
    wait_for(f"[{a} connected]")
    wait_status(f" {a} ")
    assert "BLIGHT " not in tmux("capture-pane", "-p")
    tmux("resize-window", "-x", "130", "-y", "38")


if __name__ == "__main__":
    os.chdir(Path(__file__).resolve().parents[1])
    with (
        tempfile.TemporaryDirectory() as root,
        tempfile.NamedTemporaryFile(suffix=".lua") as script,
        server() as a,
        server() as b,
    ):
        os.environ["BLIGHTFUGUE_DEBUG_DIR"] = root
        script.write(b"""
            mcp.register("test-echo", "1.0", "1.0", {
                ping = function(fields, reply)
                    blight.output("Received MCP " .. fields.text)
                    assert(reply("pong", fields))
                end
            })
            mud.on_connect(function()
                history.restore_output(2)
                history.restore_output(2)
            end)
            blight.bind("f5", function()
                local form = ui.window({title="Profile editor",children={
                    ui.input({id="name",label="Name"}),
                    ui.password({id="pin",label="PIN"}),
                    ui.checkbox({id="visible",label="Visible"}),
                    ui.row({
                        ui.button({id="back",label="Back"}),
                        ui.button({id="apply",label="Apply"})
                    })
                }})
                form:on_click("apply", function()
                    mud.send("profile "..form:get("name").." "..tostring(form:get("visible")))
                    form:close()
                end)
                form:show()
            end)
            blight.bind("f4", function()
                local menu = ui.list({title="Travel menu", items={"north", "south"}})
                menu:on_select(function(item) return "go " .. item end)
                menu:show()
            end)
            blight.on_dimensions_change(function(w, h)
                print("resized " .. w .. "x" .. h)
            end)
            for _, key in ipairs({"ctrl-pageup", "ctrl-pagedown"}) do
                blight.bind(key, function() print("bound " .. key) end)
            end
            if store.session_read("loaded") then
                alias.add("^/probe$", function()
                    print("loaded twice in " .. blight.current_world())
                end)
            end
            store.session_write("loaded", "yes")
        """)
        script.flush()
        tmux("new-session", "-d", "-x", "130", "-y", "38",
             "sh", "-c", """
                before=$(stty -g)
                "$2" --no-update-check -s "$1" &&
                    test "$before" = "$(stty -g)" && echo terminal-restored
                read -r done
             """, "test-worlds", script.name,
             str(Path(os.getenv("CARGO_TARGET_DIR", "target")) / "debug/blightfugue"))
        try:
            exercise(a, b)
            tmux("send-keys", "/quit", "Enter")
            wait_for("terminal-restored")
            assert tmux("display-message", "-p", "#{alternate_on}").strip() == "0"
        finally:
            tmux("kill-server")
