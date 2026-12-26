"""Run after cargo build. Requires tmux and Python 3."""

import os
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
    wait_for("[console]")
    tmux("send-keys", "/world " + a.replace(":", " "), "Enter")
    with first.accept()[0] as first_peer:
        first_peer.settimeout(5)
        wait_for(f"[{a} connected]")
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
    tmux("send-keys", "C-r")
    paste("世界")
    wait_for("[World 1/1] 世界 → say Café 世界")
    tmux("send-keys", "BTab")
    wait_for("[Global 1/1] 世界")
    tmux("send-keys", "Escape")
    wait_for("say Café 世界", input_line=True)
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
    settings = Path(".run/config/settings.ron")
    saved = settings.read_bytes() if settings.exists() else None
    try:
        tmux("send-keys", "/set mouse_enabled on", "Enter")
        wait_for("mouse_enabled => on")
        assert tmux("display-message", "-p", "#{mouse_any_flag}").strip() == "1"
        tmux("send-keys", "/set reader_mode on", "Enter")
        wait_for("reader_mode => on")
        assert tmux("display-message", "-p", "#{mouse_any_flag}").strip() == "0"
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
        assert tmux("display-message", "-p", "#{mouse_any_flag}").strip() == "1"
    finally:
        if saved is None:
            settings.unlink(missing_ok=True)
        else:
            settings.write_bytes(saved)


if __name__ == "__main__":
    os.chdir(Path(__file__).resolve().parents[1])
    with tempfile.NamedTemporaryFile(suffix=".lua") as script, server() as a, server() as b:
        script.write(b"""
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
                target/debug/blightmud --no-update-check -s "$1" &&
                    test "$before" = "$(stty -g)" && echo terminal-restored
                read -r done
             """, "test-worlds", script.name)
        try:
            exercise(a, b)
            tmux("send-keys", "/quit", "Enter")
            wait_for("terminal-restored")
            assert tmux("display-message", "-p", "#{alternate_on}").strip() == "0"
        finally:
            tmux("kill-server")
