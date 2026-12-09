import json
import tempfile
import threading
import unittest
import uuid
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from classroom_server import WebFixture, TOKEN
from server.accounts import Accounts, NETWORK_TTL
from server.classroom import Classroom, Passwords, serve


class AccountTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "accounts.db"
        self.accounts = Accounts(self.path)
        self.addCleanup(self.accounts.close)
        self.passwords = Passwords(Path(directory.name) / "passwords.db")
        self.addCleanup(self.passwords.close)
        self.web = WebFixture()
        self.accounts.save_user({"username": "admin", "role": "admin", "enabled": True, "password": "admin-password"})
        self.server = serve(("127.0.0.1", 0), Classroom(self.web, self.passwords), TOKEN, self.accounts)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.admin = self.login("admin")

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def request(self, path, token=None, body=None):
        data = None if body is None else json.dumps(body).encode()
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        url = f"http://127.0.0.1:{self.server.server_port}{path}"
        try:
            with urlopen(Request(url, data, headers), timeout=5) as response:
                self.assertEqual(response.headers["Cache-Control"], "no-store")
                return response.status, json.load(response)
        except HTTPError as error:
            with error:
                return error.code, json.load(error)

    def login(self, name):
        status, result = self.request("/account/login", body={"username": name, "password": name + "-password"})
        self.assertEqual(status, 200)
        return result["token"]

    def user(self, name, role, enabled=True, password=None):
        return self.request("/account/users", self.admin, {
            "username": name, "role": role, "enabled": enabled,
            "password": password if password is not None else name + "-password",
        })

    def test_ownership_and_legacy_compatibility(self):
        self.user("teacher1", "teacher")
        self.user("teacher2", "teacher")
        self.user("student1", "student")
        one, two, student = map(self.login, ("teacher1", "teacher2", "student1"))
        status, course = self.request("/courses/protected", one, {"password": "course-pass"})
        self.assertEqual(status, 200)
        self.assertEqual(self.request("/courses", two), (200, {"courses": []}))
        self.assertEqual(self.request("/teach", two, course)[0], 403)
        self.assertEqual(self.request("/close", two, course)[0], 403)
        self.assertEqual(self.request("/courses", student, {})[0], 403)
        self.assertEqual(self.request("/account/users", student)[0], 403)
        self.assertEqual(self.request("/join", body={**course, "password": "course-pass"})[0], 200)
        self.assertEqual(self.request("/account/courses", self.admin)[1]["courses"][0]["owner"], "teacher1")
        self.assertEqual(self.request("/teach", one, course)[0], 200)
        self.assertEqual(self.request("/close", self.admin, course)[0], 200)
        self.assertEqual(self.request("/join", body=course)[0], 404)
        self.assertEqual(self.request("/courses", TOKEN, {})[0], 200)

    def test_account_password_reset_disable_and_last_admin(self):
        self.assertEqual(self.user("admin", "student")[0], 409)
        self.user("teacher1", "teacher")
        token = self.login("teacher1")
        self.assertEqual(self.request("/account/me", token)[0], 200)
        self.assertEqual(self.user("teacher1", "teacher", password="new-password-123")[0], 200)
        self.assertEqual(self.request("/account/me", token)[0], 401)
        status, result = self.request("/account/login", body={"username":"teacher1", "password":"new-password-123"})
        self.assertEqual(status, 200)
        self.user("teacher1", "teacher", enabled=False, password="")
        self.assertEqual(self.request("/account/me", result["token"])[0], 401)
        self.assertEqual(self.request("/account/login", body={"username":"teacher1", "password":"new-password-123"})[0], 401)
        self.assertNotIn("digest", self.request("/account/users", self.admin)[1]["users"][0])
        with open(self.path, "rb") as file:
            self.assertNotIn(b"new-password-123", file.read())

    def test_role_network_uses_credential_not_master_secret(self):
        identifier = str(uuid.uuid4())
        self.web.networks[identifier] = {
            "network_id": identifier, "network_name": "permanent", "network_secret": "master-secret",
            "networking_method": "Gateway", "secure_mode": True,
            "peer_urls": ["tcp://relay.example.org:22020"], "virtual_cidr": "10.1.0.0/24",
        }
        self.user("teacher1", "teacher")
        teacher = self.login("teacher1")
        self.assertEqual(self.request("/account/network", teacher), (200, {"network": None}))
        self.assertEqual(self.request("/account/networks", teacher, {"role":"teacher", "network_id":identifier})[0], 403)
        self.assertEqual(self.request("/account/networks", self.admin, {"role":"teacher", "network_id":identifier})[0], 200)
        status, result = self.request("/account/network", teacher)
        self.assertEqual(status, 200)
        self.assertNotEqual(result["network"]["key"], "master-secret")
        self.assertEqual(self.web.credentials[identifier]["ttl_seconds"], NETWORK_TTL)
        self.assertEqual(self.request("/account/network", teacher)[1], result)
        _, course = self.request("/courses", self.admin, {})
        self.assertEqual(self.request("/account/networks", self.admin, {"role":"teacher","network_id":course["code"]})[0], 400)
        self.assertEqual(self.request("/account/networks", self.admin, {"role":"teacher","network_id":None})[0], 200)
        self.assertEqual(self.request("/account/network", teacher), (200, {"network": None}))

    def test_named_course_history_and_gateway_observed_members(self):
        self.user("teacher1", "teacher")
        self.user("teacher2", "teacher")
        one, two = self.login("teacher1"), self.login("teacher2")
        status, course = self.request("/account/courses", one, {"title": "水文气象学", "password": "course-pass"})
        self.assertEqual(status, 200)
        identifier = str(uuid.UUID(course["code"]))
        self.web.credentials[identifier]["online_peers"] = [
            {"peer_id": 7, "hostname": "student-1", "ipv4": "10.200.0.2"},
            {"peer_id": 7, "hostname": "student-1", "ipv4": "10.200.0.2"},
        ]
        row = self.request("/account/courses", one)[1]["courses"][0]
        self.assertEqual(row["title"], "水文气象学")
        self.assertTrue(row["protected"])
        self.assertEqual(row["cidr"], "10.200.0.0/24")
        self.assertIsInstance(row["created_at"], int)
        self.assertEqual(self.request("/account/course/members", two, course)[0], 403)
        members = self.request("/account/course/members", one, course)[1]["members"]
        self.assertEqual(members, [{"peer_id": 7, "hostname": "student-1", "ipv4": "10.200.0.2"}])
        self.assertEqual(self.request("/account/course/members", self.admin, course)[0], 200)
        self.assertEqual(self.request("/close", self.admin, course)[0], 200)
        result = self.request("/account/courses", one)[1]
        self.assertEqual(result["courses"], [])
        self.assertEqual(result["history"][0]["title"], "水文气象学")
        self.assertIsInstance(result["history"][0]["closed_at"], int)
        self.assertEqual(self.request("/account/courses", two)[1]["history"], [])

    def test_network_list_uses_upstream_summary_without_peer_urls(self):
        identifier = str(uuid.uuid4())
        self.web.networks[identifier] = {
            "network_id": identifier, "network_name": "permanent", "display_name": "常驻网络",
            "networking_method": "Gateway", "secure_mode": True,
        }
        result = self.request("/account/networks", self.admin)[1]
        self.assertEqual(result["networks"], [{"id": identifier, "name": "常驻网络"}])
        self.assertEqual(self.request("/account/networks", self.admin, {"role":"teacher", "network_id":identifier})[0], 400)

    def test_admin_html_served_without_secrets(self):
        url = f"http://127.0.0.1:{self.server.server_port}/account/admin"
        with urlopen(url, timeout=5) as response:
            self.assertIn("frame-ancestors 'none'", response.headers["Content-Security-Policy"])
            self.assertIn(b"/account/admin.js", response.read())
        self.assertEqual(self.request("/account/users")[0], 401)


if __name__ == "__main__":
    unittest.main()
