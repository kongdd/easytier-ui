"""Classroom user management. Serve on loopback behind the restricted HTTPS route."""
import json
import os
import sqlite3
import threading
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from .admin_auth import AdminAuth, AuthError
from .users import Users

ASSETS = {
    "/": ("admin.html", "text/html"),
    "/admin.css": ("admin.css", "text/css"),
    "/admin.js": ("admin.js", "text/javascript"),
}


def teacher_password(body):
    password = body.get("password")
    if not isinstance(password, str) or not 8 <= len(password) <= 128 or not password.strip():
        raise AuthError(400, "教师密码须为 8–128 个字符，不能全为空格")
    return password


def change(users, path, body):
    if path == "/api/users":
        if body["role"] == "teacher":
            user = users.create("teacher", body["number"], body["name"], teacher_password(body))
            user.pop("token")
            return user
        return users.create(body["role"], body["number"], body["name"])
    if path == "/api/teacher-password":
        users.set_password(body["id"], teacher_password(body))
        return {}
    if path == "/api/students":
        return {"users": users.import_students(body["students"])}
    if path == "/api/token":
        token = users.teacher_token(body["id"])
        if token is None:
            raise AuthError(409, "旧版令牌无法还原。如已遗失，请重置一次，此后可随时复制。")
        return {"token": token}
    if path == "/api/rotate":
        return {"token": users.rotate(body["id"])}
    if path == "/api/enabled":
        users.set_enabled(body["id"], body["enabled"])
        return {}
    raise ValueError


class Handler(BaseHTTPRequestHandler):
    timeout = 8

    def log_message(self, *args):
        pass

    def reply(self, status, data, content_type="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", content_type + "; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        )
        self.end_headers()
        self.wfile.write(data)

    def respond(self, status, **body):
        self.reply(status, json.dumps(body, ensure_ascii=False).encode())

    def read_body(self):
        length = int(self.headers.get("Content-Length", "0"))
        limit = 1024 * 1024 if self.path == "/api/students" else 4096
        if not 0 < length <= limit or self.headers.get_content_type() != "application/json":
            raise ValueError
        body = json.loads(self.rfile.read(length))
        if not isinstance(body, dict):
            raise ValueError
        return body

    def dispatch(self, body):
        auth = self.server.auth
        header = self.headers.get("Authorization", "")
        token = header[7:] if header.startswith("Bearer ") else ""
        if self.command == "POST":
            if self.path == "/api/login":
                return auth.login(body.get("password"))
            if self.path == "/api/logout":
                auth.logout(token)
                return {}
            if self.path == "/api/password":
                return auth.change_password(token, body.get("current"), body.get("password"))

        auth.require(token)
        if self.path not in (
            "/api/users", "/api/students", "/api/enabled", "/api/rotate", "/api/token",
            "/api/teacher-password",
        ):
            raise AuthError(404, "接口不存在")
        if self.command == "GET":
            if self.path != "/api/users":
                raise AuthError(405, "请求方式错误")
            return {"users": self.server.users.list_users()}
        return change(self.server.users, self.path, body)

    def handle_api(self):
        try:
            body = self.read_body() if self.command == "POST" else None
            with self.server.lock:
                result = self.dispatch(body)
        except AuthError as error:
            return self.respond(error.status, error=str(error))
        except (KeyError, ValueError, RecursionError):
            return self.respond(400, error="请检查用户信息，编号不能为空或重复")
        except OSError:
            return self.respond(503, error="教师令牌密钥不可用，请联系运维检查备份")
        except sqlite3.Error:
            return self.respond(503, error="用户数据库暂时不可用")
        self.respond(200, **result)

    def do_GET(self):
        if self.path in ASSETS:
            name, mime = ASSETS[self.path]
            return self.reply(200, Path(__file__).with_name(name).read_bytes(), mime)
        self.handle_api()

    do_POST = handle_api


def serve(users, port=17453):
    auth = AdminAuth(users.db)
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.auth = auth
    server.users = users
    server.lock = threading.Lock()
    return server


def main():
    os.umask(0o077)
    path = os.environ["CLASSROOM_USERS_DB"]
    if not os.path.isabs(path):
        raise SystemExit("CLASSROOM_USERS_DB must be an absolute path")
    with closing(Users(path)) as users:
        with serve(users) as server:
            server.serve_forever()


if __name__ == "__main__":
    main()
