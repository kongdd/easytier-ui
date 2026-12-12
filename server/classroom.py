#!/usr/bin/env python3
"""Classroom gateway for EasyTier Web 2.7.1. Serve behind HTTPS."""
import hashlib
import hmac
import http.cookiejar
import ipaddress
import json
import os
import secrets
import sqlite3
import threading
import time
import uuid
from contextlib import closing, nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, HTTPCookieProcessor, Request, build_opener

PREFIX = "etui-class-"
LOCKED_PREFIX = "etui-locked-class-"
NETWORKS = "/api/v1/networks"
CREDENTIAL = "classroom-student"
TTL = 24 * 60 * 60
COURSE_POOL = ipaddress.IPv4Network("10.200.0.0/16")
MAX_BODY = 4096
MAX_WEB_BODY = 2 * 1024 * 1024
BODY_ROUTES = {("POST", path) for path in (
    "/courses/protected", "/teach", "/join", "/close", "/status", "/teacher/login",
)}


class ApiError(Exception):
    def __init__(self, status):
        self.status = status


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Web:
    def __init__(self, url, username, password):
        self.url = url.rstrip("/")
        # EasyTier Web's login page sends the UTF-8 password as MD5 over TLS.
        digest = hashlib.md5(password.encode(), usedforsecurity=False).hexdigest()
        self.login = {"username": username, "password": digest}
        self.http = build_opener(NoRedirect(), HTTPCookieProcessor(http.cookiejar.CookieJar()))
        self.ready = False

    def request(self, method, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        request = Request(self.url + path, data, {"Content-Type": "application/json"}, method=method)
        with self.http.open(request, timeout=5) as response:
            if response.status == 204:
                return None
            data = response.read(MAX_WEB_BODY + 1)
            if len(data) > MAX_WEB_BODY:
                raise ApiError(502)
            return json.loads(data)

    def call(self, method, path, body=None):
        try:
            if not self.ready:
                self.request("POST", "/api/v1/auth/login", self.login)
                self.ready = True
            try:
                return self.request(method, path, body)
            except HTTPError as error:
                error.close()
                if error.code != 401:
                    raise
                self.ready = False
                self.request("POST", "/api/v1/auth/login", self.login)
                self.ready = True
                return self.request(method, path, body)
        except HTTPError as error:
            error.close()
            if error.code == 404:
                raise ApiError(404) from None
            raise ApiError(502) from error
        except (URLError, OSError, ValueError) as error:
            raise ApiError(502) from error


def is_course(network):
    return (
        network["network_name"].startswith((PREFIX, LOCKED_PREFIX))
        and network["networking_method"] == "Gateway"
        and network["secure_mode"] is True
    )


def course_path(code):
    if not isinstance(code, str):
        raise ApiError(400)
    try:
        identifier = uuid.UUID(code)
    except ValueError:
        raise ApiError(400) from None
    if identifier.version != 4 or identifier.hex != code:
        raise ApiError(400)
    return f"{NETWORKS}/{identifier}"


def course_code(network):
    return uuid.UUID(network["network_id"]).hex


def password_text(value, minimum=0):
    if not isinstance(value, str) or len(value) < minimum:
        raise ApiError(400)
    try:
        data = value.encode()
    except UnicodeError:
        raise ApiError(400) from None
    if len(data) > 128:
        raise ApiError(400)
    return data


def password_digest(network, password):
    return hashlib.scrypt(password, salt=network.encode(), n=2**14, r=8, p=1)


class Passwords:
    def __init__(self, path):
        # The classroom holds its lock for all accesses to this connection.
        self.db = sqlite3.connect(path, check_same_thread=False)
        self.db.execute("CREATE TABLE IF NOT EXISTS passwords (network TEXT PRIMARY KEY, digest BLOB NOT NULL)")

    def add(self, network, password):
        with self.db:
            self.db.execute("INSERT INTO passwords VALUES (?, ?)", (network, password_digest(network, password)))

    def allows(self, network, password):
        row = self.db.execute("SELECT digest FROM passwords WHERE network = ?", (network,)).fetchone()
        return bool(row and password and hmac.compare_digest(row[0], password_digest(network, password)))

    def remove(self, network):
        with self.db:
            self.db.execute("DELETE FROM passwords WHERE network = ?", (network,))

    def close(self):
        self.db.close()


def allocate_cidr(networks):
    """Choose an unused /24 from the dedicated classroom account's pool."""
    try:
        occupied = [ipaddress.IPv4Network(n["virtual_cidr"]) for n in networks if n.get("virtual_cidr")]
    except (ValueError, TypeError):
        raise ApiError(502) from None
    for candidate in COURSE_POOL.subnets(new_prefix=24):
        if not any(candidate.overlaps(other) for other in occupied):
            return str(candidate)
    raise ApiError(409)


def classroom_cidr(network):
    # Old courses keep their existing DHCP behavior until they are closed.
    value = network.get("virtual_cidr")
    if value is None:
        return None
    cidr = ipaddress.IPv4Network(value)
    if cidr.prefixlen != 24 or not cidr.subnet_of(COURSE_POOL):
        raise ApiError(502)
    return str(cidr)


class Classroom:
    def __init__(self, web, passwords, users=None):
        self.web = web
        self.passwords = passwords
        self.users = users
        self.lock = threading.Lock()

    def can_manage(self, code, teacher_id):
        # The original teacher token is trusted to manage even unassigned courses.
        return teacher_id is None or self.users.owner(code) == teacher_id

    def list(self, teacher_id=None):
        networks = self.web.call("GET", NETWORKS)["networks"]
        codes = (course_code(network) for network in networks if is_course(network))
        return {"courses": [code for code in codes if self.can_manage(code, teacher_id)]}

    def create(self, password=None, teacher_id=None):
        gateway = self.web.call("GET", f"{NETWORKS}/gateway-info")
        if not (gateway["enabled"] and gateway["relay_data"]):
            raise ApiError(503)
        if not gateway["peer_url"].startswith("tcp://"):
            raise ApiError(503)
        name = (LOCKED_PREFIX if password else PREFIX) + uuid.uuid4().hex
        if password:
            self.passwords.add(name, password)
        try:
            return {"code": self.create_network(name, teacher_id)}
        except Exception:
            if password:
                self.passwords.remove(name)
            raise

    def create_network(self, name, teacher_id=None):
        networks = self.web.call("GET", NETWORKS)["networks"]
        settings = {
            "display_name": "课堂",
            "network_name": name,
            "networking_method": "Gateway",
            "secure_mode": True,
            "virtual_cidr": allocate_cidr(networks),
        }
        code = course_code(self.web.call("POST", NETWORKS, {"settings": settings}))
        path = course_path(code)
        try:
            self.credential(path)
            if teacher_id is not None:
                self.users.assign(code, teacher_id)
        except Exception:
            try:
                self.web.call("DELETE", path)
            except ApiError:
                pass
            raise
        return code

    def network(self, code, teacher_id=None):
        path = course_path(code)
        if not self.can_manage(code, teacher_id):
            raise ApiError(403)
        network = self.web.call("GET", path)
        if not is_course(network):
            raise ApiError(404)
        return path, network

    def credential(self, path):
        path += "/credentials"
        for credential in self.web.call("GET", path)["credentials"]:
            if credential["credential_id"] == CREDENTIAL:
                if credential["expiry_unix"] > time.time():
                    return credential["credential_secret"]
                self.web.call("DELETE", f"{path}/{CREDENTIAL}")
                break
        request = {"credential_id": CREDENTIAL, "ttl_seconds": TTL, "reusable": True}
        return self.web.call("POST", path, request)["credential_secret"]

    def access(self, code, teacher, password=b"", teacher_id=None):
        path, network = self.network(code, teacher_id)
        name = network["network_name"]
        if not teacher and name.startswith(LOCKED_PREFIX) and not self.passwords.allows(name, password):
            raise ApiError(403)
        return {
            "code": code,
            "network": name,
            "relay": network["peer_urls"][0],
            "cidr": classroom_cidr(network),
            "p2p": network.get("virtual_cidr") is not None,
            "key": network["network_secret"] if teacher else self.credential(path),
        }

    def status(self, code):
        # Read-only: /join already distinguishes incorrect password from missing course.
        try:
            self.network(code)
        except ApiError as error:
            if error.status == 404:
                return {"active": False}
            raise
        return {"active": True}

    def close(self, code, teacher_id=None):
        path, network = self.network(code, teacher_id)
        self.web.call("DELETE", path)
        if self.users is not None:
            self.users.forget(code)
        if network["network_name"].startswith(LOCKED_PREFIX):
            self.passwords.remove(network["network_name"])
        return {}


class TeacherSessions:
    """Access is serialized with classroom requests. Never log passwords or session keys."""
    def __init__(self, users):
        self.users = users
        self.sessions = {}
        self.failures = []

    def login(self, body, source):
        if self.users is None:
            raise ApiError(503)
        number, password = body.get("number"), body.get("password")
        if not isinstance(number, str) or not isinstance(password, str):
            raise ApiError(400)
        now = time.monotonic()
        self.failures = [(t, ip) for t, ip in self.failures if now - t < 60]
        if len(self.failures) >= 60 or sum(ip == source for _, ip in self.failures) >= 5:
            raise ApiError(429)
        identity = self.users.authenticate(number, password)
        if not identity:
            self.failures.append((now, source))
            raise ApiError(401)
        self.sessions = {k: v for k, v in self.sessions.items() if v[0] > now}
        token = secrets.token_hex(32)
        self.sessions[token] = (now + 8 * 3600, *identity)
        return {"token": token}

    def logout(self, token):
        self.sessions.pop(token, None)

    def teacher_id(self, token):
        session = self.sessions.get(token)
        if session is None:
            return None
        expires, teacher_id, version = session
        if expires <= time.monotonic() or not self.users.session_valid(teacher_id, version):
            del self.sessions[token]
            raise ApiError(401)
        return teacher_id


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        # Course codes and authorization headers must not be logged.
        pass

    def read_body(self):
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_BODY:
                return None
            body = json.loads(self.rfile.read(length))
        except ValueError:
            return None
        return body if isinstance(body, dict) else None

    def authenticate(self, users):
        auth = self.headers.get("Authorization", "")
        if hmac.compare_digest(auth.encode(), self.server.teacher_auth):
            return None
        if users is not None and auth.startswith("Bearer "):
            token = auth.removeprefix("Bearer ")
            teacher_id = self.server.sessions.teacher_id(token) or users.teacher_id(token)
            if teacher_id is not None:
                return teacher_id
        raise ApiError(401)

    def dispatch(self):
        route = (self.command, self.path)
        app = self.server.classroom
        public = route in (("POST", "/join"), ("POST", "/status"))
        # Read outside the lock, but report malformed bodies only after authentication.
        body = self.read_body() if route in BODY_ROUTES else {}
        with app.lock:
            if route == ("POST", "/teacher/login"):
                source = self.headers.get("X-Classroom-IP", self.client_address[0])
                return self.server.sessions.login(body or {}, source)
            if route == ("POST", "/teacher/logout"):
                token = self.headers.get("Authorization", "").removeprefix("Bearer ")
                self.server.sessions.logout(token)
                return {}
            teacher_id = None if public else self.authenticate(app.users)
            if body is None:
                raise ApiError(400)
            return self.route(app, route, body, teacher_id)

    def route(self, app, route, body, teacher_id):
        code = body.get("code")
        match route:
            case ("GET", "/courses"):
                return app.list(teacher_id)
            case ("POST", "/courses"):
                return app.create(teacher_id=teacher_id)
            case ("POST", "/courses/protected"):
                return app.create(password_text(body.get("password"), minimum=8), teacher_id)
            case ("POST", "/teach"):
                return app.access(code, teacher=True, teacher_id=teacher_id)
            case ("POST", "/join"):
                password = password_text(body.get("password", ""))
                return app.access(code, teacher=False, password=password)
            case ("POST", "/status"):
                return app.status(code)
            case ("POST", "/close"):
                return app.close(code, teacher_id)
            case _:
                raise ApiError(404)

    def respond(self):
        self.connection.settimeout(8)
        try:
            body = self.dispatch()
            status = 200
        except ApiError as error:
            status, body = error.status, {}
        except (KeyError, IndexError, TypeError, ValueError, sqlite3.Error):
            status, body = 502, {}
        except TimeoutError:
            return
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_GET = respond
    do_POST = respond


class ClassroomServer(ThreadingHTTPServer):
    # A whole class may connect at once; Python 3.10–3.14 queue only five by default.
    request_queue_size = 64


def serve(address, classroom, token):
    server = ClassroomServer(address, Handler)
    server.classroom = classroom
    server.sessions = TeacherSessions(classroom.users)
    server.teacher_auth = f"Bearer {token}".encode()
    return server


def configured_users():
    path = os.getenv("CLASSROOM_USERS_DB")
    if path is None:
        return nullcontext()
    if not os.path.isabs(path) or not os.path.isfile(path):
        raise SystemExit("CLASSROOM_USERS_DB must be an absolute path to an existing file")
    if __package__:
        from .users import Users
    else:
        from users import Users
    return closing(Users(path))


def main():
    web = Web(
        os.getenv("EASYTIER_WEB_URL", "http://127.0.0.1:11211"),
        os.environ["EASYTIER_WEB_USER"],
        os.environ["EASYTIER_WEB_PASSWORD"],
    )
    token = os.environ["CLASSROOM_TEACHER_TOKEN"]
    if len(token) < 32 or not token.isascii() or not token.isalnum():
        raise SystemExit("CLASSROOM_TEACHER_TOKEN must be at least 32 alphanumeric characters")
    os.umask(0o077)
    address = ("127.0.0.1", int(os.getenv("CLASSROOM_PORT", "17452")))
    password_db = os.getenv("CLASSROOM_PASSWORD_DB", "classroom-passwords.db")
    with closing(Passwords(password_db)) as passwords, configured_users() as users:
        with serve(address, Classroom(web, passwords, users), token) as server:
            server.serve_forever()


if __name__ == "__main__":
    main()
