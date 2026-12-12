import json
import tempfile
import threading
import unittest
from http.client import HTTPConnection
from pathlib import Path
from unittest.mock import patch

from server.admin import serve
from server.admin_auth import AdminAuth
from server.users import Users

PASSWORD = "独立的管理员密码 123"
TEACHER = {"name": "王老师", "role": "teacher", "number": "T01", "password": "teacher-password"}


class AdminServerTest(unittest.TestCase):
    token = ""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "users.db"
        self.users = Users(self.path)
        self.addCleanup(self.users.close)
        server = serve(self.users, port=0)
        self.addCleanup(server.server_close)
        self.address = server.server_address
        thread = threading.Thread(target=server.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)

    def request(self, path, body=None, token=None):
        client = HTTPConnection(*self.address, timeout=5)
        self.addCleanup(client.close)
        headers = {"Content-Type": "application/json"}
        if token is None:
            token = self.token
        if token:
            headers["Authorization"] = f"Bearer {token}"
        data = json.dumps(body).encode() if body is not None else None
        client.request("POST" if data else "GET", path, data, headers)
        with client.getresponse() as response:
            self.assertEqual(response.headers["Cache-Control"], "no-store")
            data = response.read()
            if response.headers.get_content_type() == "application/json":
                data = json.loads(data)
            return response.status, data

    def login(self, password):
        status, session = self.request("/api/login", {"password": password}, token="")
        self.assertEqual(status, 200)
        return session


class FirstLoginTest(AdminServerTest):
    def test_initial_password_only_allows_setup(self):
        first = self.login("admin")
        self.assertTrue(first["must_change"])
        self.token = first["token"]
        self.assertEqual(self.request("/api/users")[0], 403)
        self.assertEqual(self.request("/api/users", TEACHER)[0], 403)
        for password in ("admin", "        ", "x" * 129):
            self.assertEqual(self.request("/api/password", {"password": password})[0], 400)
        self.assertEqual(self.request("/api/password", {"password": PASSWORD}, token="")[0], 401)
        second = self.login("admin")["token"]
        self.assertEqual(self.request("/api/password", {"password": PASSWORD})[0], 200)
        self.assertEqual(self.request("/api/password", {"password": "another-password"}, second)[0], 401)
        self.assertEqual(self.request("/api/login", {"password": "admin"})[0], 403)
        self.assertFalse(self.login(PASSWORD)["must_change"])
        reopened = Users(self.path)
        self.addCleanup(reopened.close)
        self.assertFalse(AdminAuth(reopened.db).verify(PASSWORD))
        self.assertNotIn(PASSWORD.encode(), self.path.read_bytes())

    def test_expired_setup_session_cannot_set_password(self):
        with patch("server.admin_auth.time.monotonic", return_value=10):
            self.token = self.login("admin")["token"]
        with patch("server.admin_auth.time.monotonic", return_value=311):
            self.assertEqual(self.request("/api/password", {"password": PASSWORD})[0], 401)

    def test_failed_login_is_rate_limited(self):
        for _ in range(5):
            self.assertEqual(self.request("/api/login", {"password": "wrong"})[0], 403)
        self.assertEqual(self.request("/api/login", {"password": "admin"})[0], 429)


class AdminTest(AdminServerTest):
    def setUp(self):
        super().setUp()
        first = self.login("admin")
        status, session = self.request("/api/password", {"password": PASSWORD}, first["token"])
        self.assertEqual(status, 200)
        self.token = session["token"]

    def test_password_change_revokes_all_prior_sessions(self):
        other = self.login(PASSWORD)["token"]
        new = "next-admin-password"
        for current, password, status in [("wrong", new, 403), (PASSWORD, PASSWORD, 400)]:
            body = {"current": current, "password": password}
            self.assertEqual(self.request("/api/password", body)[0], status)
        status, session = self.request("/api/password", {"current": PASSWORD, "password": new})
        self.assertEqual(status, 200)
        for old in (self.token, other):
            self.assertEqual(self.request("/api/users", token=old)[0], 401)
        self.assertEqual(self.request("/api/login", {"password": PASSWORD})[0], 403)
        self.assertFalse(self.login(new)["must_change"])
        self.token = session["token"]
        self.assertEqual(self.request("/api/users")[0], 200)
        self.assertEqual(self.request("/api/logout", {})[0], 200)
        self.assertEqual(self.request("/api/users")[0], 401)

    def test_local_only_and_no_credentials_in_assets(self):
        self.assertEqual(self.address[0], "127.0.0.1")
        for path in ("/", "/admin.js", "/admin.css"):
            status, content = self.request(path, token="")
            self.assertEqual(status, 200)
            self.assertNotIn(self.token.encode(), content)
        self.assertEqual(self.request("/api/users", token="")[0], 401)
        self.assertEqual(self.request("/api/users", TEACHER, token="wrong")[0], 401)
        self.assertEqual(self.request("/api/users"), (200, {"users": []}))
        self.assertEqual(self.request("/users.db")[0], 404)

    def test_web_changes_visible_to_separate_classroom_connection(self):
        classroom = Users(self.path)
        self.addCleanup(classroom.close)
        status, teacher = self.request("/api/users", TEACHER)
        self.assertEqual(status, 200)
        user_id = teacher["id"]
        self.assertNotIn("password", teacher)
        self.assertNotIn("token", teacher)
        self.assertEqual(classroom.authenticate("T01", TEACHER["password"])[0], user_id)
        token = self.request("/api/token", {"id": user_id})[1]["token"]
        self.assertEqual(classroom.teacher_id(token), user_id)
        self.assertEqual(self.request("/api/users", token=token)[0], 401)
        self.assertEqual(self.request("/api/users"), (200, {"users": [teacher]}))
        self.assertEqual(self.request("/api/token", {"id": user_id}, token="")[0], 401)
        self.assertEqual(self.request("/api/token", {"id": user_id}), (200, {"token": token}))
        status, rotated = self.request("/api/rotate", {"id": user_id})
        self.assertEqual(status, 200)
        self.assertIsNone(classroom.teacher_id(token))
        for enabled in (False, True):
            change = {"id": user_id, "enabled": enabled}
            self.assertEqual(self.request("/api/enabled", change), (200, {}))
            self.assertEqual(classroom.teacher_id(rotated["token"]), user_id if enabled else None)
            self.assertEqual(self.request("/api/token", {"id": user_id}), (200, rotated))

    def test_set_password_for_existing_teacher_without_changing_ownership(self):
        for password in (None, "", "short", " " * 8):
            self.assertEqual(self.request("/api/users", {**TEACHER, "password": password})[0], 400)
        old = self.users.create("teacher", "001", "王老师")
        self.users.assign("course", old["id"])
        body = {"id": old["id"], "password": "new-password"}
        self.assertEqual(self.request("/api/teacher-password", body, token="")[0], 401)
        self.assertEqual(self.request("/api/teacher-password", body), (200, {}))
        self.assertEqual(self.users.authenticate("001", body["password"])[0], old["id"])
        self.assertEqual(self.users.owner("course"), old["id"])
        self.assertEqual(self.users.teacher_id(old["token"]), old["id"])

    def test_legacy_copy_does_not_rotate_or_disable_token(self):
        teacher = self.users.create("teacher", "001", "赵老师")
        target = {"id": teacher["id"]}
        self.users.db.execute("UPDATE users SET nonce = NULL")
        self.assertEqual(self.request("/api/token", target)[0], 409)
        self.assertEqual(self.users.teacher_id(teacher["token"]), target["id"])
        rotated = self.request("/api/rotate", target)
        self.assertEqual(rotated[0], 200)
        self.assertEqual(self.request("/api/token", target), rotated)

    def test_import_preserves_numbers_and_rejects_the_whole_batch_on_conflict(self):
        rows = [{"number": f"{i:04}", "name": f"学生{i}"} for i in range(100)]
        status, result = self.request("/api/students", {"students": rows})
        self.assertEqual(status, 200)
        self.assertEqual([user["number"] for user in result["users"]], [r["number"] for r in rows])
        self.assertTrue(all(user["role"] == "student" for user in result["users"]))
        conflict = [{"number": "9999", "name": "新同学"}, rows[0]]
        self.assertEqual(self.request("/api/students", {"students": conflict})[0], 400)
        self.assertEqual(self.request("/api/users"), (200, result))

    def test_roster_has_no_teacher_access_and_bad_updates_are_rejected(self):
        row = {"role": "student", "name": "李同学", "number": "0001"}
        status, student = self.request("/api/users", row)
        self.assertEqual(status, 200)
        self.assertNotIn("token", student)
        body = {"id": student["id"], "password": "teacher-password"}
        self.assertEqual(self.request("/api/teacher-password", body)[0], 400)
        self.assertEqual(self.request("/api/token", {"id": student["id"]})[0], 400)
        self.assertEqual(self.request("/api/users", row)[0], 400)
        self.assertEqual(self.request("/api/rotate", {"id": student["id"]})[0], 400)
        for body in ({"id": True, "enabled": False}, {"id": student["id"], "enabled": "false"}):
            self.assertEqual(self.request("/api/enabled", body)[0], 400)
        self.assertEqual(self.request("/api/users", {**row, "name": "x" * 5000})[0], 400)
        self.assertEqual(self.request("/api/users"), (200, {"users": [student]}))
