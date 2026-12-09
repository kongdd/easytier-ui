"""Two-course gateway test; --tun adds Linux namespace/TCP checks (local gateway only)."""
import argparse
import ipaddress
import json
import os
import secrets
import select
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen


def api(base, path, teacher=None, body=None):
    headers = {"Content-Type": "application/json"}
    if teacher:
        headers["Authorization"] = f"Bearer {teacher}"
    data = None if body is None else json.dumps(body).encode()
    try:
        with urlopen(Request(base + path, data, headers), timeout=15) as response:
            return response.status, json.load(response)
    except HTTPError as error:
        with error:
            return error.code, json.load(error)


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def wait_for(condition, message, timeout=60, diagnose=None):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        if condition():
            return
        time.sleep(0.5)
    if diagnose is not None:
        diagnose()
    raise AssertionError(message)


class Topology:
    """One TUN client per namespace; only the local gateway is reachable underneath."""
    def __init__(self, cleanup):
        self.cleanup = cleanup
        self.tag = "ct" + secrets.token_hex(3)
        self.index = 0
        self.bridge = self.tag + "b"
        if not sys.platform.startswith("linux") or os.geteuid() != 0:
            raise RuntimeError("--tun requires root on a disposable Linux test host")
        self.ip("link", "add", self.bridge, "type", "bridge")
        cleanup.callback(self.remove, "link", "del", self.bridge)
        self.ip("addr", "add", "172.31.250.1/24", "dev", self.bridge)
        self.ip("link", "set", self.bridge, "up")

    @staticmethod
    def ip(*args):
        subprocess.run(["ip", *args], check=True, timeout=10)

    @staticmethod
    def remove(*args):
        subprocess.run(["ip", *args], check=False, timeout=10)

    def node(self):
        self.index += 1
        ns = f"{self.tag}n{self.index}"
        host = f"{self.tag}h{self.index}"
        peer = f"{self.tag}p{self.index}"
        self.ip("netns", "add", ns)
        self.cleanup.callback(self.remove, "netns", "del", ns)
        self.ip("link", "add", host, "type", "veth", "peer", "name", peer)
        self.cleanup.callback(self.remove, "link", "del", host)
        self.ip("link", "set", host, "master", self.bridge)
        self.ip("link", "set", host, "up")
        self.ip("link", "set", peer, "netns", ns)
        self.ip("-n", ns, "link", "set", "lo", "up")
        self.ip("-n", ns, "addr", "add", f"172.31.250.{self.index + 1}/24", "dev", peer)
        self.ip("-n", ns, "link", "set", peer, "up")
        return ["ip", "netns", "exec", ns]


def bind_device_for_relay(relay):
    """Match desktop profiles: localhost uses normal loopback routing."""
    host = urlsplit(relay).hostname
    try:
        return not ipaddress.ip_address(host).is_loopback
    except ValueError:
        return host != "localhost"


def reserve_rpc_address(used):
    # Do not hand out the same port to two cores during concurrent startup.
    for _ in range(128):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        if port not in used:
            used.add(port)
            return f"127.0.0.1:{port}"
    raise RuntimeError("could not allocate a distinct test RPC port")


def startup_error(log):
    # Never print raw core logs: they may contain credentials.
    text = log.lower()
    for message in ("address already in use", "resource temporarily unavailable",
                    "too many open files", "cannot allocate memory", "permission denied"):
        if message in text:
            return message
    return "unclassified core error"


class Node:
    def __init__(self, cleanup, directory, name, access, teacher, topology, rpc_ports, p2p=False):
        self.name = name
        self.teacher = teacher
        self.prefix = topology.node() if topology else []
        if self.prefix:
            # RPC sockets are private to each namespace.
            self.address = "127.0.0.1:15888"
        else:
            self.address = reserve_rpc_address(rpc_ports)
        file = directory / f"{name}.toml"
        cidr = ipaddress.IPv4Network(access["cidr"])
        ipv4 = f"ipv4 = \"{cidr.network_address + 1}/24\"" if teacher else ""
        dhcp = "false" if teacher else json.dumps(str(cidr))
        secret = f'network_secret = {json.dumps(access["key"])}' if teacher else ""
        credential = "" if teacher else f'local_private_key = {json.dumps(access["key"])}'
        if p2p:
            assert access["p2p"], "server does not advertise managed P2P"
        listeners = ["tcp://0.0.0.0:0", "udp://0.0.0.0:0"] if p2p else []
        file.write_text(f'''
            hostname = {json.dumps(name)}
            dhcp = {dhcp}
            {ipv4}
            listeners = {json.dumps(listeners)}
            stun_servers = []
            tcp_stun_servers = []
            [network_identity]
            network_name = {json.dumps(access["network"])}
            {secret}
            [[peer]]
            uri = {json.dumps(access["relay"])}
            [secure_mode]
            enabled = true
            {credential}
            [flags]
            no_tun = {str(not topology).lower()}
            bind_device = {str(bind_device_for_relay(access['relay'])).lower()}
            disable_upnp = true
            disable_p2p = {str(not p2p).lower()}
            disable_tcp_hole_punching = {str(not p2p).lower()}
            disable_udp_hole_punching = {str(not p2p).lower()}
            p2p_only = false
            need_p2p = {str(p2p and teacher).lower()}
            lazy_p2p = {str(p2p and not teacher).lower()}
            relay_network_whitelist = ""
        ''')
        file.chmod(0o600)
        self.command = self.prefix + ["easytier-core", "-c", str(file), "-r", self.address]
        self.directory = directory
        self.log = directory / f"{name}.log"
        self.rpc_error = None
        self.process = self.start()
        cleanup.callback(self.stop)

    def start(self):
        with self.log.open("wb") as log:
            self.log.chmod(0o600)
            return subprocess.Popen(self.command, cwd=self.directory,
                                    stdout=log, stderr=subprocess.STDOUT)

    def stop(self):
        stop(self.process)

    def restart(self):
        self.stop()
        self.process = self.start()

    def rows(self):
        if self.process.poll() is not None:
            reason = startup_error(self.log.read_text(errors="replace"))
            raise AssertionError(f"{self.name}: easytier-core exited ({self.process.returncode}): {reason}")
        try:
            output = subprocess.check_output(
                self.prefix + ["easytier-cli", "-p", self.address, "-o", "json", "peer", "list"],
                stderr=subprocess.DEVNULL, timeout=5,
                # The CLI uses a multi-thread Tokio runtime; a short RPC does not
                # need one worker per runner CPU for every simultaneous invocation.
                env={**os.environ, "TOKIO_WORKER_THREADS": "1"},
            )
            rows = json.loads(output)
            if not isinstance(rows, list) or not any(row["hostname"] == self.name and row["cost"] == "Local" for row in rows):
                self.rpc_error = "missing local peer row"
                return None
            self.rpc_error = None
            return rows
        except (subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
            # An RPC failure is NOT evidence that a peer route was removed.
            self.rpc_error = type(error).__name__
            return None


    def peers(self):
        rows = self.rows()
        if rows is None:
            return None
        try:
            return {row["hostname"]: ipaddress.IPv4Interface(row["cidr"]).ip
                    for row in rows if row["cidr"] and row["cost"] != "-"}
        except (ValueError, KeyError, TypeError) as error:
            self.rpc_error = type(error).__name__
            return None

    def gateway_disconnected(self):
        rows = self.rows()
        if rows is None:
            return False
        return all(row["cost"] == "Local" or (row["cost"] == "-" and row.get("tunnel_proto") in ("", "-"))
                   for row in rows)


def snapshots(nodes):
    # Keep the observer from competing excessively with 40 real core processes.
    with ThreadPoolExecutor(max_workers=min(4, len(nodes))) as pool:
        views = list(pool.map(lambda node: node.peers(), nodes))
    if any(view is None for view in views):
        return None
    return dict(zip((node.name for node in nodes), views))


def diagnose_group(nodes, cidr):
    """Print only synthetic peer names and addresses, never credentials/configs."""
    names = {node.name for node in nodes}
    with ThreadPoolExecutor(max_workers=min(4, len(nodes))) as pool:
        views = list(pool.map(lambda node: node.peers(), nodes))
    for node, view in zip(nodes, views):
        if view is None:
            print(f"{node.name}: RPC unavailable ({node.rpc_error})", flush=True)
            continue
        ips = [view[name] for name in names.intersection(view)]
        missing = sorted(names.difference(view))
        invalid = sum(ip not in cidr or ip in (cidr.network_address, cidr.broadcast_address) for ip in ips)
        print(f"{node.name}: local={view.get(node.name)}, peers={len(ips)}/{len(names)}, "
              f"duplicates={len(ips) - len(set(ips))}, invalid={invalid}, "
              f"missing={missing}", flush=True)


def connected(nodes, cidr, forbidden=()):
    views = snapshots(nodes)
    if views is None:
        return False
    names = {node.name for node in nodes}
    forbidden = set(forbidden)
    addresses = {}
    for view in views.values():
        if not names.issubset(view) or forbidden.intersection(view):
            return False
        for name in names:
            ip = view[name]
            if ip not in cidr or ip in (cidr.network_address, cidr.broadcast_address):
                return False
            if addresses.setdefault(name, ip) != ip:
                return False
    return (len(set(addresses.values())) == len(names)
            and all(addresses[node.name] == cidr.network_address + 1 for node in nodes if node.teacher))


def disconnected(nodes):
    views = snapshots(nodes)
    if views is None:
        return False
    names = {node.name for node in nodes}
    return all(not ((names - {name}) & view.keys()) for name, view in views.items())


def create_course(base, token, protected, cleanup):
    password = secrets.token_urlsafe(18) if protected else None
    route = "/courses/protected" if protected else "/courses"
    status, course = api(base, route, token, {"password": password} if protected else {})
    assert status == 200, f"create: HTTP {status}"
    cleanup.callback(api, base, "/close", token, course)
    assert course["code"] in api(base, "/courses", token)[1]["courses"]
    assert api(base, "/teach", body=course)[0] == 401
    assert api(base, "/close", body=course)[0] == 401
    status, teacher = api(base, "/teach", token, course)
    assert status == 200
    if protected:
        assert api(base, "/join", body=course)[0] == 403
        assert api(base, "/join", body={**course, "password": "wrong-password"})[0] == 403
    join = {**course, "password": password} if protected else course
    return course, teacher, join


def students(base, join, teacher, count):
    def access(_):
        status, student = api(base, "/join", body=join)
        assert status == 200, f"join: HTTP {status}"
        assert student["network"] == teacher["network"]
        assert student["cidr"] == teacher["cidr"]
        assert student["key"] not in (teacher["key"], join.get("password"))
        return student
    with ThreadPoolExecutor(max_workers=min(count, 16)) as executor:
        return list(executor.map(access, range(count)))


def tcp_probe(node, address, port):
    # Only an explicit connect failure counts as isolation. Namespace/launcher
    # failures and errors after establishing TCP must fail the acceptance test.
    program = """import errno, socket, sys
try:
    s = socket.create_connection((sys.argv[1], int(sys.argv[2])), 2)
except OSError as error:
    if isinstance(error, TimeoutError) or error.errno in (
        errno.ENETUNREACH, errno.EHOSTUNREACH, errno.ECONNREFUSED, errno.ETIMEDOUT
    ):
        print("CONNECT_BLOCKED")
        sys.exit(3)
    raise
with s:
    s.sendall(b'course-probe')
    assert s.makefile('rb').read(12) == b'course-probe'
print("ECHO_OK")
"""
    command = [sys.executable, "-c", program, str(address), str(port)]
    result = subprocess.run(node.prefix + command, timeout=5, capture_output=True)
    if result.returncode == 3 and result.stdout.strip() == b"CONNECT_BLOCKED":
        return False
    if result.returncode == 0 and result.stdout.strip() == b"ECHO_OK":
        return True
    raise AssertionError(f"{node.name}: TCP probe failed unexpectedly ({result.returncode})")


def tcp_server(node, address, cleanup):
    program = ("import socket,sys; s=socket.socket(); s.bind((sys.argv[1],0)); s.listen(); "
               "print(s.getsockname()[1],flush=True);\n"
               "while True:\n c,_=s.accept(); c.settimeout(2)\n"
               " try:\n  data=c.makefile('rb').read(12); c.sendall(data)\n"
               " except OSError: pass\n finally: c.close()\n")
    process = subprocess.Popen(node.prefix + [sys.executable, "-c", program, str(address)],
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    cleanup.callback(stop, process)
    # The listener binds only a verified local virtual IP; failure closes stdout.
    if not select.select([process.stdout], [], [], 5)[0]:
        raise AssertionError(f"{node.name}: TCP listener did not start")
    line = process.stdout.readline()
    if not line:
        raise AssertionError(f"{node.name}: TCP server could not bind virtual IP")
    return int(line.strip())


def route_cost(node, peer):
    rows = node.rows()
    if rows is None:
        return None
    matches = [row["cost"] for row in rows if row["hostname"] == peer.name]
    return matches[0] if len(matches) == 1 else None


def direct_pair(student, teacher):
    return route_cost(student, teacher) == route_cost(teacher, student) == "p2p"


def relay_pair(student, teacher):
    return all((route_cost(a, b) or "").startswith("relay(")
               for a, b in ((student, teacher), (teacher, student)))


def block_direct(node):
    # Keep the gateway reachable, but block peer-to-peer underlay packets.
    # These rules are confined to a disposable test network namespace.
    for chain, direction in (("INPUT", "-s"), ("OUTPUT", "-d")):
        subprocess.run(node.prefix + ["iptables", "-I", chain, "1", direction,
                                     "172.31.250.0/24", "-j", "REJECT"], check=True, timeout=10)
        subprocess.run(node.prefix + ["iptables", "-I", chain, "1", direction,
                                     "172.31.250.1/32", "-j", "ACCEPT"], check=True, timeout=10)


def test_courses(base, token, count, protected, tun, p2p=False):
    assert api(base, "/courses")[0] == 401
    with tempfile.TemporaryDirectory(prefix="classroom-live-") as directory, ExitStack() as cleanup:
        directory = Path(directory)
        topology = Topology(cleanup) if tun else None
        assert not p2p or tun, "P2P test requires distinct Linux network namespaces"
        rpc_ports = set()
        a, ta, ja = create_course(base, token, protected, cleanup)
        b, tb, jb = create_course(base, token, True, cleanup)
        assert a != b and ta["network"] != tb["network"]
        if protected:
            assert ja["password"] != jb["password"]
            assert api(base, "/join", body={**ja, "password": jb["password"]})[0] == 403
            assert api(base, "/join", body={**jb, "password": ja["password"]})[0] == 403
        ca, cb = (ipaddress.IPv4Network(t["cidr"]) for t in (ta, tb))
        assert ca.prefixlen == cb.prefixlen == 24 and not ca.overlaps(cb)
        if tun:
            assert ta["relay"] == tb["relay"] == "tcp://172.31.250.1:22020", "--tun requires the dedicated local gateway URL"
        sa, sb = students(base, ja, ta, count), students(base, jb, tb, 2)
        # Students in A start before the teacher; DHCP must converge when the teacher appears.
        group_a = [Node(cleanup, directory, f"a-student-{i}", access, False, topology, rpc_ports, p2p)
                   for i, access in enumerate(sa)]
        # EasyTier reconciles DHCP conflicts at randomized 5–10 s intervals.
        # A 40-node cold start can require several rounds; keep the exact same
        # all-node convergence predicate, but allow a bounded stress-test window.
        convergence_timeout = 180 if count >= 20 else 60
        wait_for(lambda: connected(group_a, ca), "students did not obtain unique in-course IPs",
                 timeout=convergence_timeout, diagnose=lambda: diagnose_group(group_a, ca))
        group_a.append(Node(cleanup, directory, "a-teacher", ta, True, topology, rpc_ports, p2p))
        group_b = [Node(cleanup, directory, "b-teacher", tb, True, topology, rpc_ports, p2p)]
        group_b += [Node(cleanup, directory, f"b-student-{i}", access, False, topology, rpc_ports, p2p)
                    for i, access in enumerate(sb)]
        names_a, names_b = ([node.name for node in group] for group in (group_a, group_b))
        healthy_a = lambda: connected(group_a, ca, names_b)
        healthy_b = lambda: connected(group_b, cb, names_a)
        wait_for(lambda: healthy_a() and healthy_b(), "course membership, IP or isolation failed",
                 timeout=convergence_timeout,
                 diagnose=lambda: (diagnose_group(group_a, ca), diagnose_group(group_b, cb)))
        print(f"Two isolated courses, {count + 2} students, unique IPs and fixed teacher IPs.")
        if tun:
            ip_a, ip_b = ca.network_address + 1, cb.network_address + 1
            port_a = tcp_server(group_a[-1], ip_a, cleanup)
            port_b = tcp_server(group_b[0], ip_b, cleanup)
            assert all(tcp_probe(node, ip_a, port_a) for node in group_a[:-1])
            assert all(tcp_probe(node, ip_b, port_b) for node in group_b[1:])
            assert not tcp_probe(group_a[0], ip_b, port_b)
            assert not tcp_probe(group_b[1], ip_a, port_a)
            # Both listeners must still be healthy after the negative probes.
            assert tcp_probe(group_a[0], ip_a, port_a)
            assert tcp_probe(group_b[1], ip_b, port_b)
            print("Actual TUN/TCP data plane: intra-course success, cross-course blocked.")
            if p2p:
                wait_for(lambda: all(direct_pair(node, group_a[-1]) for node in group_a[:-1]),
                         "teacher and students did not establish P2P routes",
                         timeout=convergence_timeout,
                         diagnose=lambda: diagnose_group(group_a, ca))
                assert all(tcp_probe(node, ip_a, port_a) for node in group_a[:-1])
                print(f"P2P verified for {count} students by bidirectional route cost and TCP.")
                block_direct(group_a[0])
                wait_for(lambda: relay_pair(group_a[0], group_a[-1]),
                         "blocked direct link did not fall back to relay",
                         timeout=convergence_timeout)
                assert tcp_probe(group_a[0], ip_a, port_a)
                print("Blocked direct link falls back to gateway relay; TCP still works.")
        group_a[0].stop()
        wait_for(lambda: connected(group_a[1:], ca, names_b + [names_a[0]]) and healthy_b(),
                 "student exit affected remaining members", timeout=convergence_timeout)
        group_a[0].restart()
        wait_for(lambda: healthy_a() and healthy_b(), "student reconnect failed",
                 timeout=convergence_timeout,
                 diagnose=lambda: (diagnose_group(group_a, ca), diagnose_group(group_b, cb)))
        if tun:
            assert tcp_probe(group_a[0], ip_a, port_a)
        assert api(base, "/close", token, a)[0] == 200
        assert api(base, "/join", body=ja)[0] == 404
        assert api(base, "/teach", token, a)[0] == 404
        assert api(base, "/status", body=a) == (200, {"active": False})
        assert api(base, "/status", body=b) == (200, {"active": True})
        if p2p:
            # A raw Core can keep its direct links. Model the managed client's
            # stop-on-inactive behavior here; the Rust lease policy has its own tests.
            for node in group_a:
                node.stop()
            assert all(node.process.poll() is not None for node in group_a)
            assert healthy_b(), "closing A affected B"
        else:
            wait_for(lambda: disconnected(group_a) and healthy_b(), "closing A did not revoke routes or affected B",
                     timeout=convergence_timeout)
        if tun:
            assert not tcp_probe(group_a[0], ip_a, port_a)
            assert tcp_probe(group_b[1], ip_b, port_b)
        # Replay the previously issued teacher/student credentials in new processes.
        for node in group_a:
            node.stop()
        replay = [Node(cleanup, directory, "replay-teacher", ta, True, topology, rpc_ports, p2p),
                  Node(cleanup, directory, "replay-student", sa[0], False, topology, rpc_ports, p2p)]
        replay_blocked = lambda: disconnected(replay) and all(node.gateway_disconnected() for node in replay)
        wait_for(lambda: replay_blocked() and healthy_b(), "replayed credentials produced routes or gateway connections")
        until = time.monotonic() + 15
        while time.monotonic() < until:
            assert replay_blocked() and healthy_b(), "old credentials reconnected or B became unhealthy"
            time.sleep(0.5)
        print("Closed course cannot reconnect using old credentials; the other course remains healthy.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("token_file", type=Path)
    parser.add_argument("--protected", action="store_true", help="protect both courses (B is always protected)")
    parser.add_argument("--students", type=int, default=2, choices=range(2, 41), metavar="2..40")
    parser.add_argument("--tun", action="store_true", help="use isolated Linux namespaces and local gateway")
    parser.add_argument("--p2p", action="store_true", help="verify native direct links and relay fallback")
    args = parser.parse_args()
    test_courses(args.url.rstrip("/"), args.token_file.read_text().strip(), args.students,
                 args.protected, args.tun, args.p2p)
