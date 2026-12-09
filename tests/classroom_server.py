import ipaddress
import json
import tempfile
import threading
import time
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from server.classroom import ApiError, Classroom, LOCKED_PREFIX, NETWORKS, PREFIX, Passwords, allocate_cidr, serve

TOKEN = "a" * 48
RELAY = "tcp://relay.example.org:22020"


class WebFixture:
    def __init__(self):
        self.networks = {}
        self.credentials = {}
        self.enabled = True
        self.issue_credentials = True

    def call(self, method, path, body=None):
        if path == f"{NETWORKS}/gateway-info":
            return {"enabled": self.enabled, "relay_data": True, "peer_url": RELAY}
        if path == NETWORKS:
            if method == "GET":
                return {"networks": list(self.networks.values())}
            identifier = str(uuid.uuid4())
            network = {
                **body["settings"],
                "network_id": identifier,
                "network_secret": "key-for-teachers-only",
                "peer_urls": [RELAY],
            }
            self.networks[identifier] = network
            return network
        parts = path.removeprefix(NETWORKS + "/").split("/")
        identifier = parts[0]
        if identifier not in self.networks:
            raise ApiError(404)
        if len(parts) == 1:
            if method == "DELETE":
                del self.networks[identifier]
                self.credentials.pop(identifier, None)
                return None
            return self.networks[identifier]
        if method == "GET":
            return {"credentials": [self.credentials[identifier]] if identifier in self.credentials else []}
        if method == "DELETE":
            del self.credentials[identifier]
            return None
        if not self.issue_credentials:
            raise ApiError(502)
        assert body["reusable"] is True
        credential = {
            **body,
            "credential_secret": uuid.uuid4().hex,
            "expiry_unix": time.time() + body["ttl_seconds"],
        }
        self.credentials[identifier] = credential
        return credential


class ClassroomTest(unittest.TestCase):
    def setUp(self):
        self.web = WebFixture()
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.password_path = Path(directory.name) / "passwords.db"
        self.passwords = Passwords(self.password_path)
        self.addCleanup(self.passwords.close)
        self.server = serve(("127.0.0.1", 0), Classroom(self.web, self.passwords), TOKEN)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def request(self, method, path, body=None, token=None):
        data = None if body is None else json.dumps(body).encode()
        headers = {"Content-Type": "application/json"}
        if token is not None:
            headers["Authorization"] = f"Bearer {token}"
        url = f"http://127.0.0.1:{self.server.server_port}{path}"
        try:
            with urlopen(Request(url, data, headers, method=method), timeout=3) as response:
                self.assertEqual(response.headers["Cache-Control"], "no-store")
                return response.status, json.load(response)
        except HTTPError as error:
            with error:
                return error.code, json.load(error)

    def test_concurrent_courses_have_distinct_persistent_subnets(self):
        def create(_):
            status, body = self.request("POST", "/courses", token=TOKEN)
            self.assertEqual(status, 200)
            return body

        with ThreadPoolExecutor(max_workers=4) as executor:
            courses = list(executor.map(create, range(8)))
        cidrs = set()
        for course in courses:
            status, teacher = self.request("POST", "/teach", course, TOKEN)
            self.assertEqual(status, 200)
            status, student = self.request("POST", "/join", course)
            self.assertEqual(status, 200)
            self.assertEqual(teacher["cidr"], student["cidr"])
            cidr = ipaddress.IPv4Network(teacher["cidr"])
            self.assertEqual(cidr.prefixlen, 24)
            self.assertNotIn(cidr, cidrs)
            cidrs.add(cidr)
            with closing(Passwords(self.password_path)) as restored:
                self.assertEqual(Classroom(self.web, restored).access(course["code"], True)["cidr"], str(cidr))
        self.assertEqual(len(cidrs), 8)
        self.assertEqual(self.request("POST", "/close", courses[0], TOKEN), (200, {}))
        self.assertEqual(self.request("POST", "/join", courses[0]), (404, {}))
        for course in courses[1:]:
            self.assertEqual(self.request("POST", "/join", course)[0], 200)

    def test_p2p_capability_and_read_only_course_status(self):
        _, course = self.request("POST", "/courses/protected", {"password": "course-pass"}, TOKEN)
        self.assertEqual(self.request("POST", "/status", course), (200, {"active": True}))
        self.assertEqual(self.request("POST", "/status", {"code": "bad"}), (400, {}))
        self.assertEqual(self.request("POST", "/join", course), (403, {}))
        _, teacher = self.request("POST", "/teach", course, TOKEN)
        _, student = self.request("POST", "/join", {**course, "password": "course-pass"})
        self.assertTrue(teacher["p2p"])
        self.assertTrue(student["p2p"])
        self.assertEqual(self.request("POST", "/close", course, TOKEN), (200, {}))
        self.assertEqual(self.request("POST", "/status", course), (200, {"active": False}))

    def test_allocation_skips_overlapping_networks_and_detects_exhaustion(self):
        self.assertEqual(allocate_cidr([]), "10.200.0.0/24")
        self.assertEqual(allocate_cidr([{"virtual_cidr": "10.200.0.0/23"}]), "10.200.2.0/24")
        with self.assertRaises(ApiError) as error:
            allocate_cidr([{"virtual_cidr": "10.200.0.0/16"}])
        self.assertEqual(error.exception.status, 409)
        with self.assertRaises(ApiError) as error:
            allocate_cidr([{"virtual_cidr": "not-a-cidr"}])
        self.assertEqual(error.exception.status, 502)

    def test_40_students_can_join_concurrently(self):
        password = "course-pass-40"
        _, course = self.request("POST", "/courses/protected", {"password": password}, TOKEN)
        join = {**course, "password": password}
        with ThreadPoolExecutor(max_workers=8) as executor:
            results = list(executor.map(lambda _: self.request("POST", "/join", join), range(40)))
        self.assertTrue(all(status == 200 for status, _ in results))
        self.assertEqual(len({student["cidr"] for _, student in results}), 1)

    def test_legacy_course_keeps_default_dhcp(self):
        _, course = self.request("POST", "/courses", token=TOKEN)
        network = self.web.networks[str(uuid.UUID(course["code"]))]
        network.pop("virtual_cidr")
        self.assertIsNone(self.request("POST", "/teach", course, TOKEN)[1]["cidr"])
        self.assertIsNone(self.request("POST", "/join", course)[1]["cidr"])

    def test_teacher_creates_and_ends_course_student_only_needs_code(self):
        self.assertEqual(self.request("GET", "/courses", token=TOKEN), (200, {"courses": []}))
        status, body = self.request("POST", "/courses", token=TOKEN)
        self.assertEqual(status, 200)
        code = body["code"]
        self.assertEqual(self.request("GET", "/courses", token=TOKEN), (200, {"courses": [code]}))
        status, teacher = self.request("POST", "/teach", body, TOKEN)
        self.assertEqual(status, 200)
        status, student = self.request("POST", "/join", body)
        self.assertEqual(status, 200)
        self.assertEqual(teacher["key"], "key-for-teachers-only")
        self.assertNotEqual(student["key"], teacher["key"])
        self.assertTrue(student["network"].startswith(PREFIX))
        self.assertNotIn(code, student["network"])
        self.assertEqual(student["relay"], RELAY)
        self.assertEqual(student["network"], teacher["network"])
        self.assertEqual(self.request("POST", "/join", body), (200, student))
        self.assertEqual(self.request("POST", "/close", body, TOKEN), (200, {}))
        self.assertEqual(self.request("POST", "/join", body), (404, {}))
        self.assertEqual(self.request("GET", "/courses", token=TOKEN), (200, {"courses": []}))

    def test_student_cannot_manage_courses_and_course_code_must_be_random_id(self):
        for method, path in [
            ("GET", "/courses"), ("POST", "/courses"), ("POST", "/courses/protected"),
            ("POST", "/teach"), ("POST", "/close"),
        ]:
            self.assertEqual(self.request(method, path), (401, {}))
        self.assertEqual(self.request("POST", "/join", {"code": "7A"}), (400, {}))
        self.assertEqual(self.request("POST", "/join", {"code": uuid.uuid4().hex}), (404, {}))
        other = str(uuid.uuid4())
        self.web.networks[other] = {"network_name": "unrelated"}
        self.assertEqual(self.request("POST", "/join", {"code": uuid.UUID(other).hex}), (404, {}))

    def test_protected_course_requires_password_and_does_not_share_the_network_secret(self):
        password = "课程口令-2026"
        self.assertEqual(
            self.request("POST", "/courses/protected", {"password": "short"}, TOKEN), (400, {}),
        )
        status, course = self.request("POST", "/courses/protected", {"password": password}, TOKEN)
        self.assertEqual(status, 200)
        self.assertEqual(self.request("POST", "/join", course), (403, {}))
        self.assertEqual(self.request("POST", "/join", {**course, "password": "Wrong-password"}), (403, {}))
        status, teacher = self.request("POST", "/teach", course, TOKEN)
        self.assertEqual(status, 200)
        status, student = self.request("POST", "/join", {**course, "password": password})
        self.assertEqual(status, 200)
        network = student["network"]
        self.assertTrue(network.startswith(LOCKED_PREFIX))
        self.assertNotIn(student["key"], [password, teacher["key"]])
        with closing(Passwords(self.password_path)) as restored:
            self.assertTrue(restored.allows(network, password.encode()))
        self.assertEqual(self.request("POST", "/close", course, TOKEN), (200, {}))
        self.assertFalse(self.passwords.allows(network, password.encode()))

    def test_missing_password_state_does_not_open_a_protected_course(self):
        password = "course-pass"
        _, course = self.request("POST", "/courses/protected", {"password": password}, TOKEN)
        _, teacher = self.request("POST", "/teach", course, TOKEN)
        self.passwords.remove(teacher["network"])
        self.assertEqual(self.request("POST", "/join", {**course, "password": password}), (403, {}))
        self.assertEqual(self.request("POST", "/join", course), (403, {}))

    def test_creation_rolls_back_when_web_cannot_issue_a_student_credential(self):
        self.web.issue_credentials = False
        for path in ("/courses", "/courses/protected"):
            self.assertEqual(self.request("POST", path, {"password": "course-pass"}, TOKEN), (502, {}))
        self.assertEqual(self.request("GET", "/courses", token=TOKEN), (200, {"courses": []}))
        self.assertEqual(self.passwords.db.execute("SELECT count(*) FROM passwords").fetchone(), (0,))

    def test_gateway_is_required_and_expired_student_credentials_are_rotated(self):
        self.web.enabled = False
        self.assertEqual(self.request("POST", "/courses", token=TOKEN), (503, {}))
        self.web.enabled = True
        _, body = self.request("POST", "/courses", token=TOKEN)
        _, before = self.request("POST", "/join", body)
        identifier = str(uuid.UUID(body["code"]))
        self.web.credentials[identifier]["expiry_unix"] = 0
        status, after = self.request("POST", "/join", body)
        self.assertEqual(status, 200)
        self.assertNotEqual(before["key"], after["key"])


if __name__ == "__main__":
    unittest.main()
