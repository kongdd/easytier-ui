"""EasyTier Web smoke test: python3 tests/classroom_live.py URL TOKEN_FILE [--protected]."""
import json
import secrets
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen


def api(base, path, teacher=None, body=None):
    headers = {"Content-Type": "application/json"}
    if teacher:
        headers["Authorization"] = f"Bearer {teacher}"
    data = None if body is None else json.dumps(body).encode()
    try:
        with urlopen(Request(base + path, data, headers), timeout=10) as response:
            return response.status, json.load(response)
    except HTTPError as error:
        with error:
            return error.code, json.load(error)


def launch(cleanup, directory, name, access, teacher):
    with socket.socket() as socket_for_port:
        socket_for_port.bind(("127.0.0.1", 0))
        address = f"127.0.0.1:{socket_for_port.getsockname()[1]}"
    file = directory / f"{name}.toml"
    secret = f'network_secret = "{access["key"]}"' if teacher else ""
    credential = "" if teacher else f'local_private_key = "{access["key"]}"'
    file.write_text(f'''
        hostname = "{name}"
        dhcp = true
        listeners = []
        stun_servers = []
        tcp_stun_servers = []
        [network_identity]
        network_name = "{access["network"]}"
        {secret}
        [[peer]]
        uri = "{access["relay"]}"
        [secure_mode]
        enabled = true
        {credential}
        [flags]
        no_tun = true
        disable_upnp = true
        disable_p2p = true
        disable_tcp_hole_punching = true
        disable_udp_hole_punching = true
        relay_network_whitelist = ""
    ''')
    process = subprocess.Popen(
        ["easytier-core", "-c", str(file), "-r", address],
        cwd=directory, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    cleanup.callback(stop, process)
    return address


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def peers(address):
    try:
        output = subprocess.check_output(
            ["easytier-cli", "-p", address, "-o", "json", "peer", "list"],
            stderr=subprocess.DEVNULL, timeout=3,
        )
        return {row["hostname"] for row in json.loads(output) if row["cidr"] and row["cost"] != "-"}
    except (subprocess.SubprocessError, ValueError):
        return set()


def wait_for(condition, message):
    until = time.monotonic() + 25
    while time.monotonic() < until:
        if condition():
            return
        time.sleep(0.4)
    raise AssertionError(message)


def test_course(base, token, protected=False):
    password = secrets.token_urlsafe(18) if protected else None
    route = "/courses/protected" if protected else "/courses"
    status, course = api(base, route, token, {"password": password} if protected else {})
    assert status == 200, f"create: HTTP {status}"
    teacher_name, student_name = "etui-class-teacher", "etui-class-student:1234abcd"
    try:
        assert api(base, "/courses")[0] == 401
        assert course["code"] in api(base, "/courses", token)[1]["courses"]
        assert api(base, "/teach", body=course)[0] == 401
        t_status, teacher = api(base, "/teach", token, course)
        join = course
        if protected:
            assert api(base, "/join", body=course)[0] == 403
            assert api(base, "/join", body={**course, "password": "wrong-password"})[0] == 403
            join = {**course, "password": password}
        s_status, student = api(base, "/join", body=join)
        assert (t_status, s_status) == (200, 200)
        assert teacher["network"] == student["network"]
        assert student["key"] not in (teacher["key"], password)
        with tempfile.TemporaryDirectory(prefix="classroom-live-") as directory, ExitStack() as cleanup:
            t = launch(cleanup, Path(directory), teacher_name, teacher, True)
            s = launch(cleanup, Path(directory), student_name, student, False)
            wait_for(lambda: student_name in peers(t) and teacher_name in peers(s), "teacher and student are not mutually reachable")
            print("Teacher and student see each other through the real gateway (no TUN).")
            assert api(base, "/close", token, course)[0] == 200
            wait_for(lambda: student_name not in peers(t) and teacher_name not in peers(s), "closed course still has peer routes")
            assert api(base, "/join", body=course)[0] == 404
            print("Closing the course removes routes and rejects the old code.")
    finally:
        api(base, "/close", token, course)


if __name__ == "__main__":
    test_course(sys.argv[1].rstrip("/"), Path(sys.argv[2]).read_text().strip(), "--protected" in sys.argv[3:])
