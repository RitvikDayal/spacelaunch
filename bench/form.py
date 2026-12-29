"""How long SpaceLaunch takes to fill in and save a form, without an AI.

Windows, Edge and Python 3.10 or newer; nothing to install. It opens its own
Edge window again and again, so leave the mouse and keyboard alone.

    python bench/form.py path/to/spacelaunch.exe 20 result.json

The time runs from sending the steps until the page itself says that it was
saved. Every run is written down, also a failed one. Esc twice ends the test.
"""
import ctypes, hashlib, json, os, platform, statistics, subprocess, sys, tempfile, threading, time, uuid, winreg
from pathlib import Path

FORM = Path(__file__).resolve().with_name("form.html").as_uri()
u = ctypes.windll.user32
P = ctypes.c_void_p
NOTES = {
    "short": "leave at the door",
    "long": ("Please leave the parcel with the neighbour on the ground floor if nobody answers. " * 4).strip(),
}


ESC = threading.Event()


def watch_esc(down=lambda: u.GetAsyncKeyState(0x1B) & 0x8000):
    """Also hears Esc twice while SpaceLaunch is not running."""
    last, before = -9.0, False
    while not ESC.is_set():
        now = bool(down())
        if now and not before:
            if time.monotonic() - last < 1:
                ESC.set()
            last = time.monotonic()
        before = now
        time.sleep(0.01)


def go_on():
    if ESC.is_set():
        raise RuntimeError("the user pressed Esc twice")


def title(window):
    b = ctypes.create_unicode_buffer(1000)
    u.GetWindowTextW(P(window), b, 1000)
    return b.value


def windows(name="SL "):
    """Our pages that are open."""
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, P, P)
    def one(window, _):
        if u.IsWindowVisible(P(window)) and title(window).startswith(name):
            found.append(window)
        return True

    u.EnumWindows(one, 0)
    return found


def edge():
    key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe"
    return winreg.QueryValue(winreg.HKEY_LOCAL_MACHINE, key)


def open_form(profile, name):
    go_on()
    subprocess.Popen([edge(), "--app=" + FORM + "#" + name[3:], "--user-data-dir=" + profile, "--no-first-run"])
    end = time.time() + 15
    while not (found := windows(name + " ")):
        go_on()
        if time.time() > end:
            raise RuntimeError("Edge did not open the form.")
        time.sleep(0.1)
    window = found[0]
    time.sleep(1.5)
    u.MoveWindow(P(window), 200, 60, 1100, 900, True)
    for _ in range(20):
        go_on()
        # Windows lets a program bring a window to the front only after a key; F24 does nothing.
        u.keybd_event(0x87, 0, 0, 0)
        u.keybd_event(0x87, 0, 2, 0)
        u.SetForegroundWindow(P(window))
        time.sleep(0.2)
        if u.GetForegroundWindow() == window:
            break
    else:
        raise RuntimeError("The form does not come to the front.")
    time.sleep(0.8)
    return window


def close(window):
    u.PostMessageW(P(window), 0x10, 0, 0)
    end = time.time() + 5
    while window in windows() and time.time() < end:
        time.sleep(0.1)


class SpaceLaunch:
    """Its tools, as an AI gets them."""

    def __init__(self, exe, config):
        env = dict(os.environ, SPACELAUNCH_CONFIG=config)
        pipe = subprocess.PIPE
        self.process = subprocess.Popen([exe], env=env, stdin=pipe, stdout=pipe, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        # An answer that never comes must not hang the test.
        self.limit = threading.Timer(60, self.process.kill)
        self.limit.daemon = True
        self.limit.start()
        self.number = 0
        hello = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1"}}
        try:
            self.version = self.ask("initialize", hello)["serverInfo"]["version"]
            self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        except BaseException:
            self.close()
            raise

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def ask(self, method, params):
        self.number += 1
        self.send({"jsonrpc": "2.0", "id": self.number, "method": method, "params": params})
        for line in self.process.stdout:
            answer = json.loads(line)
            if answer.get("id") == self.number:
                return answer["result"]
        raise RuntimeError("SpaceLaunch stopped")

    def call(self, tool, **arguments):
        go_on()
        answer = self.ask("tools/call", {"name": tool, "arguments": arguments})
        said = "\n".join(p.get("text", "") for p in answer["content"])
        if answer.get("isError"):
            raise RuntimeError(said)
        return said

    def close(self):
        self.limit.cancel()
        self.process.kill()


def one_run(exe, config, profile, note):
    name = "SL " + uuid.uuid4().hex[:8]
    window = app = None
    try:
        window = open_form(profile, name)
        go_on()
        app = SpaceLaunch(exe, config)
        app.call("attach", app="msedge")
        saved = []

        def watch():
            end = time.perf_counter() + 40
            while time.perf_counter() < end and not saved:
                if title(window).startswith(name + " SAVED"):
                    saved.append(time.perf_counter())
                time.sleep(0.004)

        watcher = threading.Thread(target=watch, daemon=True)
        watcher.start()
        steps = ['fill "Name" "Asha Rao"', 'fill "City" "Pune"', 'press "Gift wrap"', f'fill "Note" "{note}"', 'press "Save draft"']
        start = time.perf_counter()
        app.call("act", app="msedge", lines=steps)
        watcher.join(2)
        now = title(window)
        good = bool(saved) and now == f"{name} SAVED|Asha Rao|Pune|true|{note}"
        return app.version, {"ok": good, "ms": round((saved[0] - start) * 1000) if saved else None}
    except (RuntimeError, OSError, KeyError) as e:
        return None, {"ok": False, "ms": None, "why": str(e)}
    finally:
        if app:
            app.close()
        # Edge may still be opening the form when a run is stopped.
        end = time.time() + 5
        while not (found := windows(name)) and not window and time.time() < end:
            time.sleep(0.1)
        for one in found:
            close(one)


def stopped(run):
    """Esc twice ends the whole test, not only this run."""
    return "the user pressed Esc twice" in run.get("why", "")


def table(result):
    lines = ["| Form | Right | Median | Fastest | Slowest |", "|---|---:|---:|---:|---:|"]
    for kind, runs in result["runs"].items():
        ms = [r["ms"] for r in runs if r["ok"]]
        times = [f"{x / 1000:.2f} s" for x in (statistics.median(ms), min(ms), max(ms))] if ms else ["-"] * 3
        lines.append(f"| {kind} | {len(ms)} of {len(runs)} | " + " | ".join(times) + " |")
    return "\n".join(lines)


def main():
    exe, many, out = os.path.abspath(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
    u.SetProcessDpiAwarenessContext(P(-4))
    if windows():
        sys.exit("Close the open form first.")
    # Not deleted: Edge still holds its profile for a while.
    home = tempfile.mkdtemp(prefix="sl-form-")
    config = os.path.join(home, "config.json")
    os.mkdir(os.path.join(home, "skills"))
    with open(config, "w", encoding="utf-8") as f:
        json.dump({"mode": "no-ask", "skills": os.path.join(home, "skills").replace("\\", "/")}, f)
    with open(exe, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    cpu = winreg.QueryValueEx(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), "ProcessorNameString")[0]
    result = {"date": time.strftime("%Y-%m-%d"), "version": None, "sha256": digest, "windows": platform.version(), "cpu": cpu.strip(), "runs": {k: [] for k in NOTES}}
    threading.Thread(target=watch_esc, daemon=True).start()
    for i in range(many):
        for kind, note in NOTES.items():
            version, run = one_run(exe, config, os.path.join(home, "edge"), note)
            result["version"] = result["version"] or version
            result["runs"][kind].append(run)
            print(i + 1, kind, run, flush=True)
            with open(out, "w", encoding="utf-8", newline="\n") as f:
                json.dump(result, f, indent=1)
            if stopped(run) or ESC.is_set():
                sys.exit("Stopped, because Esc was pressed twice.")
    print(table(result))


def check():
    """An error is not a result, a refused start is closed, Esc twice ends the test, and the table leaves a failed run's time out."""
    app = SpaceLaunch.__new__(SpaceLaunch)
    app.ask = lambda *_: {"isError": True, "content": [{"text": "stopped: the user pressed Esc twice. Do not attach again"}]}
    try:
        app.call("act")
        raise AssertionError("an error passed as a result")
    except RuntimeError as e:
        assert stopped({"ok": False, "why": str(e)})
    assert not stopped({"ok": True, "ms": 700})
    closed = []

    class Refused(SpaceLaunch):
        ask = lambda *_: {}["result"]
        close = lambda self: (closed.append(self.process), SpaceLaunch.close(self))

    try:
        Refused(sys.executable, "")
        raise AssertionError("a refused start passed")
    except KeyError:
        assert closed, "a refused start stays open"
        closed[0].wait(5)
    presses = iter([0, 1, 1, 0, 1])
    watch_esc(lambda: next(presses))
    def never(*_):
        raise AssertionError("it went on after Esc")

    app.ask, real = never, (open_form, edge, windows)
    try:
        app.call("attach")
        raise AssertionError("a tool was called after Esc")
    except RuntimeError as e:
        assert stopped({"why": str(e)})
    # The window of a stopped run comes late, and is closed all the same.
    late = iter([[], [], [7]])
    shut = []
    globals().update(edge=never, windows=lambda *_: next(late), close=shut.append)
    _, run = one_run("", "", "", "")
    assert stopped(run) and shut == [7], (run, shut)
    globals().update(open_form=lambda *_: 7, windows=lambda *_: [7])
    _, run = one_run("", "", "", "")
    assert stopped(run), run
    globals().update(zip(("open_form", "edge", "windows"), real))
    ESC.clear()
    runs = {"short": [{"ok": True, "ms": 900}, {"ok": False, "ms": 100}, {"ok": True, "ms": 1100}], "long": [{"ok": False, "ms": None}]}
    lines = table({"runs": runs}).splitlines()
    assert lines[2] == "| short | 2 of 3 | 1.00 s | 0.90 s | 1.10 s |", lines[2]
    assert lines[3] == "| long | 0 of 1 | - | - | - |", lines[3]


if __name__ == "__main__":
    if sys.argv[1:] == ["check"]:
        check()
    elif len(sys.argv) == 4:
        main()
    else:
        sys.exit(__doc__)
