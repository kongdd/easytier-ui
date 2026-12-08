#!/usr/bin/env python3
"""Classroom gateway for EasyTier Web 2.7.1. Serve behind HTTPS."""
import hashlib
import hmac
import http.cookiejar
import json
import os
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, HTTPCookieProcessor, Request, build_opener

PREFIX = "etui-class-"
NETWORKS = "/api/v1/networks"
CREDENTIAL = "classroom-student"
TTL = 24 * 60 * 60
MAX_BODY = 4096
MAX_WEB_BODY = 2 * 1024 * 1024
CODE_ROUTES = {("POST", path) for path in ("/teach", "/join", "/close")}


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
        network["network_name"].startswith(PREFIX)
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


class Classroom:
    def __init__(self, web):
        self.web = web
        self.lock = threading.Lock()

    def list(self):
        networks = self.web.call("GET", NETWORKS)["networks"]
        return {"courses": [course_code(network) for network in networks if is_course(network)]}

    def create(self):
        gateway = self.web.call("GET", f"{NETWORKS}/gateway-info")
        if not (gateway["enabled"] and gateway["relay_data"]):
            raise ApiError(503)
        if not gateway["peer_url"].startswith("tcp://"):
            raise ApiError(503)
        settings = {
            "display_name": "课堂",
            "network_name": PREFIX + uuid.uuid4().hex,
            "networking_method": "Gateway",
            "secure_mode": True,
        }
        network = self.web.call("POST", NETWORKS, {"settings": settings})
        code = course_code(network)
        path = course_path(code)
        try:
            self.credential(path)
        except ApiError:
            try:
                self.web.call("DELETE", path)
            except ApiError:
                pass
            raise
        return {"code": code}

    def network(self, code):
        path = course_path(code)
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

    def access(self, code, teacher):
        path, network = self.network(code)
        return {
            "code": code,
            "network": network["network_name"],
            "relay": network["peer_urls"][0],
            "key": network["network_secret"] if teacher else self.credential(path),
        }

    def close(self, code):
        path, _ = self.network(code)
        self.web.call("DELETE", path)
        return {}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        # Course codes and authorization headers must not be logged.
        pass

    def read_code(self):
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_BODY:
                raise ApiError(400)
            body = json.loads(self.rfile.read(length))
            return body["code"]
        except (ValueError, KeyError, TypeError):
            raise ApiError(400) from None

    def dispatch(self):
        route = (self.command, self.path)
        if route != ("POST", "/join") and not hmac.compare_digest(
            self.headers.get("Authorization", "").encode(), self.server.teacher_auth
        ):
            raise ApiError(401)
        code = self.read_code() if route in CODE_ROUTES else None
        app = self.server.classroom
        with app.lock:
            return self.route(app, route, code)

    def route(self, app, route, code):
        match route:
            case ("GET", "/courses"):
                return app.list()
            case ("POST", "/courses"):
                return app.create()
            case ("POST", "/teach"):
                return app.access(code, teacher=True)
            case ("POST", "/join"):
                return app.access(code, teacher=False)
            case ("POST", "/close"):
                return app.close(code)
            case _:
                raise ApiError(404)

    def respond(self):
        self.connection.settimeout(8)
        try:
            body = self.dispatch()
            status = 200
        except ApiError as error:
            status, body = error.status, {}
        except (KeyError, IndexError, TypeError, ValueError):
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


def serve(address, classroom, token):
    server = ThreadingHTTPServer(address, Handler)
    server.classroom = classroom
    server.teacher_auth = f"Bearer {token}".encode()
    return server


def main():
    web = Web(
        os.getenv("EASYTIER_WEB_URL", "http://127.0.0.1:11211"),
        os.environ["EASYTIER_WEB_USER"],
        os.environ["EASYTIER_WEB_PASSWORD"],
    )
    token = os.environ["CLASSROOM_TEACHER_TOKEN"]
    if len(token) < 32 or not token.isascii() or not token.isalnum():
        raise SystemExit("CLASSROOM_TEACHER_TOKEN must be at least 32 alphanumeric characters")
    with serve(("127.0.0.1", int(os.getenv("CLASSROOM_PORT", "17452"))), Classroom(web), token) as server:
        server.serve_forever()


if __name__ == "__main__":
    main()
