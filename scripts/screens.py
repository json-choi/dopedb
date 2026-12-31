#!/usr/bin/env python3
"""Takes the screenshots of the README and the site from the real app.

    python3 scripts/screens.py [ko|en] [name ...]

It builds the app, starts a private PostgreSQL server and a throwaway profile with
invented data, and drives the app's own window in the background. Nothing it does can
reach the projects, passwords or AI tools of the person who runs it. Needs macOS,
PostgreSQL 14 or later (PG_BIN names its bin folder) and `cwebp`.
"""
import json, os, shutil, socket, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SHOTS = ROOT / "site/public/shots"
# Pixels of a picture for each point of the window. macOS draws a window as sharply as the
# screen it is on, so to the driven app, and only to it, every screen says it is this sharp.
SCALE = 2
SHARP = """
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
static CGFloat scale(id screen, SEL name) { return %d; }
__attribute__((constructor)) static void sharpen(void) {
    method_setImplementation(class_getInstanceMethod(NSScreen.class, @selector(backingScaleFactor)), (IMP)scale);
}
""" % SCALE

WINDOW, CARD = (1200, 760), (520, 760)
TABLE = "key secondary-2\nwait 500\nclick label:{%s}\nwait 1200\nclick label:public.orders\nwait 1200\n"
# The three columns down to `status`, its value, then the dearest orders first and one of them.
PAID = """click id:filter
wait 300
click label:"{column}"
wait 300
key down
key down
key down
key enter
click label:{value}
type paid
click id:add-filter
wait 900
click label:"{sort}"
wait 700
click label:"{sort}"
wait 700
click id:row-details
click role:gridcell nth={cell}
wait 500"""


def ai(tool, database, sql):
    """A call of an AI tool. It gives a reason where the app asks for one."""
    reason = ',"reason":"{reason}"' if tool == "execute" else ""
    return f'ai {tool} {{{{"database":"{database}","sql":"{sql}"{reason}}}}}\nwait 900\n'


COUNT = "SELECT status, count(*) FROM orders GROUP BY 1 ORDER BY 1"
SHIPPED = "UPDATE orders SET status = 'shipped' WHERE status = 'paid' AND ordered_at < '2026-10-08'"

# The window, what to do before each picture, and the element to cut out of it (all of it
# without one). A new size starts the app again: only then may a window be narrower than
# people can make it. "ai" calls a tool the way an AI tool does, with its arguments. Every
# picture finds the app and its databases as the one before left them.
SCREENS = [
    ("board", WINDOW, "key secondary-1\nwait 500", None),
    ("sql", WINDOW, "key secondary-2\nwait 500\nclick id:run\nwait 900", None),
    *((name, WINDOW, TABLE % name, None) for name in ("test", "staging", "production", "development")),
    ("table", WINDOW, PAID, None),
    ("structure", WINDOW, "click label:{structure}\nwait 900", None),
    ("jump", WINDOW, "key secondary-k\nwait 400\ntype orders\nwait 700", None),
    ("ask", CARD, "key secondary-3\nwait 300\nai list_databases {{}}\nwait 900\nclick id:allow-project\nwait 300\nclick label:{shop}\nwait 300", "group"),
    ("approve", CARD, "click id:ask-always\nwait 600\n" + ai("execute", "development/orders", SHIPPED), "group"),
    # Once declined and once approved, so that the history has both.
    ("approved", WINDOW, "key secondary-3\nwait 500\n" + ai("query", "development/orders", COUNT)
     + ai("execute", "development/orders", SHIPPED) + "click id:request-decline\nwait 600\n"
     + ai("execute", "development/orders", SHIPPED) + "click id:request-approve\nwait 900\n" + TABLE % "development", None),
    # The messages about the calls are gone after six seconds.
    ("history", WINDOW, ai("execute", "staging/orders", SHIPPED) + ai("query", "staging/orders", COUNT) + "key secondary-4\nwait 6500", None),
]
# The site is dark. The README also follows people who read it on a light page.
LIGHT_TOO = ("board", "ask", "approve")
WORDS = {
    "ko": dict(
        development="개발", test="테스트", staging="스테이징", production="운영", shop="쇼핑몰",
        structure="구조", column="열 고르기", value="값", sort="total 기준으로 정렬", cell=24,
        reason="10월 8일 전에 결제된 주문은 모두 발송되어 상태를 맞춥니다.",
    ),
    "en": dict(
        development="Dev", test="Test", staging="Staging", production="Prod", shop="Shop",
        structure="Structure", column="Choose a column", value="Value", sort="Sort by total", cell=31,
        reason="Everything paid before 8 October has been shipped, so the status should say so.",
    ),
}


def postgres_bin():
    folders = [Path(os.environ["PG_BIN"])] if "PG_BIN" in os.environ else sorted(
        Path("/opt/homebrew/opt").glob("postgresql@*/bin"), reverse=True)
    for folder in folders:
        if all((folder / name).is_file() for name in ("initdb", "pg_ctl", "postgres")):
            return folder
    sys.exit("PostgreSQL with initdb was not found; set PG_BIN to its bin folder.")


def run(*command, **options):
    subprocess.run([str(part) for part in command], check=True, stdout=subprocess.DEVNULL, **options)


class Driven:
    """The app with a script in place of a person."""

    def __init__(self, target, sharp, home, profile, window):
        # An empty home and no login shell: the app finds no AI tool of this computer.
        env = dict(HOME=str(home), SHELL="/bin/sh", PATH="/usr/bin:/bin", LANG="en_US.UTF-8", TMPDIR=str(home),
                   DOPEDB_HOME=str(profile), GPUI_KIT_DRIVER="stdin", GPUI_KIT_DRIVER_SIZE="%dx%d" % window)
        self.folder = home / "code/shop-web"
        self.folder.mkdir(parents=True, exist_ok=True)
        pipes = dict(stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)
        self.app = subprocess.Popen([target / "dopedb-app"], **dict(pipes, env=dict(env, DYLD_INSERT_LIBRARIES=str(sharp))))
        self.start_ai = lambda: subprocess.Popen([target / "dopedb", "mcp"], cwd=self.folder, **pipes)
        self.ai = None
        self.say("wait 900")

    def say(self, line):
        self.app.stdin.write(line + "\n")
        answer = json.loads(self.app.stdout.readline() or '{"ok":false,"error":"the app stopped"}')
        if not answer["ok"]:
            raise SystemExit(f"{line}\n  {answer}")
        return answer

    def ask(self, tool, arguments):
        def send(method, **rest):
            self.ai.stdin.write(json.dumps(dict(jsonrpc="2.0", method=method, **rest)) + "\n")
        if not self.ai:
            self.ai = self.start_ai()
            client = dict(name="claude-code", version="1")
            send("initialize", id=0, params=dict(protocolVersion="2025-06-18", capabilities={}, clientInfo=client))
            send("notifications/initialized")
        send("tools/call", id=time.monotonic_ns(), params=dict(name=tool, arguments=json.loads(arguments)))

    def play(self, script):
        for line in script.splitlines():
            if line.startswith("ai "):
                self.ask(*line[3:].split(" ", 1))
            else:
                self.say(line)

    def stop(self):
        for process in (self.ai, self.app):
            if process:
                process.kill()


def shoot(driven, name, role, language, work):
    for mode in ("light", "dark") if name in LIGHT_TOO else ("dark",):
        driven.say(f"appearance {mode}")
        driven.say("wait 400")
        picture = work / f"{name}-{language}.png"
        driven.say(f"screenshot {picture}")
        cut = []
        if role:
            found = driven.say(f"find role:{role}")
            box = found["elements"][0]["bounds"]
            cut = ["-crop"] + [str(round(box[key] * SCALE)) for key in ("x", "y", "width", "height")]
        run("cwebp", "-quiet", "-q", "82", "-m", "6", "-sharp_yuv", *cut, picture, "-o", SHOTS / f"{name}-{language}-{mode}.webp")
    print(f"{name}-{language}")


def shoot_all(language, names, target, port, work):
    profile, home = work / language, work / f"home-{language}"
    run(target / "examples/sample_profile", profile, port, language)
    driven, now = None, None
    try:
        for name, window, script, role in SCREENS:
            if window != now:
                if driven:
                    driven.stop()
                driven, now = Driven(target, work / "sharp.dylib", home, profile, window), window
            driven.play(script.format(**WORDS[language]))
            if name in names:
                shoot(driven, name, role, language, work)
    finally:
        if driven:
            driven.stop()


def main():
    wanted = sys.argv[1:]
    languages = [word for word in wanted if word in WORDS] or list(WORDS)
    names = [word for word in wanted if word not in WORDS] or [name for name, *_ in SCREENS]
    postgres = postgres_bin()
    run("cargo", "build", "-p", "dopedb-core", "--example", "sample_profile", cwd=ROOT)
    run("cargo", "build", "-p", "dopedb-app", "-p", "dopedb-cli", "--features", "dopedb-app/driver", cwd=ROOT)
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug"
    SHOTS.mkdir(parents=True, exist_ok=True)
    # Short, because the path of a local socket may only have about a hundred letters.
    work = Path(tempfile.mkdtemp(prefix="dopedb-", dir="/private/tmp"))
    data = work / "pg"
    try:
        with socket.create_server(("127.0.0.1", 0)) as free:
            port = free.getsockname()[1]
        run("clang", "-dynamiclib", "-framework", "AppKit", "-x", "objective-c", "-", "-o", work / "sharp.dylib", input=SHARP, text=True)
        english = dict(os.environ, LC_ALL="C")
        run(postgres / "initdb", "-D", data, "-U", "shop", "--auth=trust", "--encoding=UTF8", "--locale=C", "--no-sync", env=english)
        run(postgres / "pg_ctl", "-D", data, "-l", work / "pg.log", "-w", "-o",
            f"-p {port} -h 127.0.0.1 -c fsync=off -c unix_socket_directories=''", "start", env=english)
        with ThreadPoolExecutor() as pool:
            list(pool.map(lambda language: shoot_all(language, names, target, port, work), languages))
    finally:
        if (data / "postmaster.pid").exists():
            run(postgres / "pg_ctl", "-D", data, "-m", "immediate", "stop")
        shutil.rmtree(work, ignore_errors=True)


main()
