import hashlib
import sqlite3
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

from server.users import Users


class UsersTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "users.db"
        self.users = self.connect()

    def connect(self):
        users = Users(self.path)
        self.addCleanup(users.close)
        return users

    def test_roster_excludes_tokens_and_digests(self):
        teacher = self.users.create("teacher", " 00 1\t", " 张老师 ")
        token = teacher.pop("token")
        student = self.users.create("student", "002", "李 明")
        self.assertEqual(teacher, dict(id=1, role="teacher", number="001", name="张老师", enabled=True))
        self.assertEqual(student, dict(id=2, role="student", number="002", name="李 明", enabled=True))
        self.assertEqual(self.connect().list_users(), [teacher, student])
        self.assertNotIn(token.encode(), self.path.read_bytes())
        with self.assertRaises(ValueError):
            self.users.create("student", "001", "重号")

    def test_teacher_token_survives_restart_and_requires_original_key(self):
        teacher = self.users.create("teacher", "001", "张老师")
        uid, token = teacher["id"], teacher["token"]
        reopened = self.connect()
        self.assertEqual(reopened.teacher_token(uid), token)
        key = Path(f"{self.path}.key")
        self.assertEqual(key.stat().st_mode & 0o777, 0o600)
        key.write_bytes(b"x" * 32)
        with self.assertRaises(OSError):
            reopened.teacher_token(uid)
        key.unlink()
        with self.assertRaises(OSError):
            reopened.teacher_token(uid)
        self.assertFalse(key.exists())
        self.assertEqual(reopened.teacher_id(token), uid)

    def test_password_survives_restart_without_exposing_credentials(self):
        password = " 口令不能删空格 "
        user = self.users.create("teacher", "001", "张", password=password)
        token = user.pop("token")
        self.assertEqual(user, dict(id=1, role="teacher", number="001", name="张", enabled=True))
        self.users.close()
        reopened = self.connect()
        self.assertEqual(reopened.list_users(), [user])
        self.assertNotIn(password.encode(), self.path.read_bytes())
        self.assertEqual(reopened.teacher_token(1), token)
        self.assertIsNone(reopened.authenticate("001", password.strip()))
        uid, version = reopened.authenticate(" 0 01 ", password)
        self.assertEqual(uid, 1)
        self.assertIsInstance(version, bytes)
        self.assertTrue(reopened.session_valid(uid, version))
        self.assertFalse(reopened.session_valid(uid, b"wrong"))
        self.assertFalse(reopened.session_valid(True, version))
        self.assertFalse(reopened.session_valid(uid, None))

    def test_password_reset_and_disable_revoke_sessions_only(self):
        reader = self.connect()
        user = self.users.create("teacher", "01", "张", "旧" * 8)
        uid, token = user["id"], user["token"]
        self.users.assign("course", uid)
        original = reader.authenticate("01", "旧" * 8)
        self.users.set_password(uid, "新" * 128)
        self.assertFalse(reader.session_valid(*original))
        self.assertIsNone(reader.authenticate("01", "旧" * 8))
        current = reader.authenticate("01", "新" * 128)
        self.assertTrue(reader.session_valid(*current))
        self.users.set_enabled(uid, False)
        self.assertFalse(reader.session_valid(*current))
        self.assertIsNone(reader.authenticate("01", "新" * 128))
        self.users.set_enabled(uid, True)
        self.assertFalse(reader.session_valid(*current))
        renewed = reader.authenticate("01", "新" * 128)
        self.assertTrue(reader.session_valid(*renewed))
        self.assertEqual(reader.owner("course"), uid)
        self.assertEqual(reader.teacher_token(uid), token)
        self.assertEqual(reader.teacher_id(token), uid)

    def test_reset_to_same_password_renews_salt_and_version(self):
        teacher = self.users.create("teacher", "01", "张", "12345678")
        session = self.users.authenticate("01", "12345678")
        query = "SELECT password_salt, password_digest FROM users"
        salt, digest = self.users.db.execute(query).fetchone()
        with self.assertRaises(ValueError):
            self.users.set_password(teacher["id"], None)
        self.assertTrue(self.users.session_valid(*session))
        self.users.set_password(teacher["id"], "12345678")
        new_salt, new_digest = self.users.db.execute(query).fetchone()
        self.assertNotEqual(salt, new_salt)
        self.assertNotEqual(digest, new_digest)
        self.assertFalse(self.users.session_valid(*session))

    def test_password_validation_and_atomic_creation(self):
        for invalid in [12345678, "", " " * 8, "短" * 7, "长" * 129]:
            with self.subTest(password=invalid), self.assertRaises(ValueError):
                self.users.create("teacher", "01", "张", invalid)
        with self.assertRaises(ValueError):
            self.users.create("student", "02", "李", "12345678")
        self.assertEqual(self.connect().list_users(), [])
        student = self.users.create("student", "02", "李")
        with self.assertRaises(ValueError):
            self.users.set_password(student["id"], "12345678")
        with self.assertRaises(KeyError):
            self.users.set_password(99, "12345678")
        for number, password in [(None, "12345678"), ("02", None), ("02", "a" * 129)]:
            self.assertIsNone(self.users.authenticate(number, password))

    def test_ineligible_accounts_still_run_scrypt(self):
        self.users.create("student", "01", "李")
        self.users.create("teacher", "02", "张")
        with patch("hashlib.scrypt", return_value=bytes(64)) as scrypt:
            for number in ("01", "02", "missing"):
                self.assertIsNone(self.users.authenticate(number, "12345678"))
                scrypt.assert_called_once()
                scrypt.reset_mock()

    def test_migrate_digest_only_teacher_and_set_password(self):
        path = self.path.with_name("legacy.db")
        token = "a" * 64
        with closing(sqlite3.connect(path)) as db:
            db.execute("""CREATE TABLE users (id INTEGER PRIMARY KEY, role TEXT, number TEXT UNIQUE,
                                             name TEXT, enabled INTEGER, digest BLOB UNIQUE)""")
            db.execute(
                "INSERT INTO users VALUES (1, 'teacher', '01', '张', 1, ?)",
                (hashlib.sha256(token.encode()).digest(),),
            )
            db.commit()
        with closing(Users(path)) as users:
            self.assertIsNone(users.authenticate("01", "12345678"))
            users.set_password(1, "12345678")
            self.assertEqual(users.authenticate("01", "12345678")[0], 1)
            self.assertEqual(users.teacher_id(token), 1)
            self.assertIsNone(users.teacher_token(1))

    def test_invalid_roster_entries(self):
        for args in [
            ("admin", "1", "张"),
            ("student", 1, "张"),
            ("teacher", " \t", "张"),
            ("teacher", "1" * 65, "张"),
            ("student", "1", None),
            ("student", "1", "　"),
            ("teacher", "1", "张" * 65),
        ]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                self.users.create(*args)
        self.assertEqual(self.users.list_users(), [])

    def test_import_preserves_order_and_commits_to_other_connections(self):
        reader = self.connect()
        rows = [{"number": " 0 2 ", "name": " 李 明 "}, {"number": "01", "name": "张"}]
        students = self.users.import_students(rows)
        self.assertEqual(students, [
            dict(id=1, role="student", number="02", name="李 明", enabled=True),
            dict(id=2, role="student", number="01", name="张", enabled=True),
        ])
        self.assertEqual(reader.list_users(), students)

    def test_import_rolls_back_on_conflict_or_invalid_row(self):
        reader = self.connect()
        self.users.create("teacher", "01", "张")
        before = reader.list_users()
        first = {"number": "02", "name": "李"}
        for invalid in [
            {"number": "01", "name": "王"},
            {"number": "0 2", "name": "王"},
            {"number": "03", "name": "王" * 65},
            {"number": "03", "name": "王", "role": "teacher"},
            {"number": "03"},
            None,
        ]:
            with self.subTest(row=invalid):
                with self.assertRaises(ValueError):
                    self.users.import_students([first, invalid])
                self.assertEqual(self.users.list_users(), before)
                self.assertEqual(reader.list_users(), before)
        self.assertEqual(len(self.users.import_students([first])), 1)

    def test_import_batch_limits(self):
        rows = [{"number": str(i), "name": "李" * 64} for i in range(501)]
        for invalid in (None, [], rows):
            with self.assertRaises(ValueError):
                self.users.import_students(invalid)
        self.assertEqual(self.users.list_users(), [])
        self.assertEqual(len(self.users.import_students(rows[:500])), 500)

    def test_token_lifecycle_across_connections(self):
        reader = self.connect()
        teacher = self.users.create("teacher", "1", "张")
        uid, token = teacher["id"], teacher["token"]
        self.assertRegex(token, r"^[0-9a-f]{64}$")
        self.assertEqual(reader.teacher_id(token), uid)
        for invalid in [None, 1, b"", "", "a" * 64, "中" * 64, token + "\n"]:
            self.assertIsNone(reader.teacher_id(invalid))

        self.users.set_enabled(uid, False)
        self.assertIsNone(reader.teacher_id(token))
        self.assertIs(reader.list_users()[0]["enabled"], False)
        self.users.set_enabled(uid, True)
        self.assertEqual(reader.teacher_id(token), uid)
        new = self.users.rotate(uid)
        self.assertRegex(new, r"^[0-9a-f]{64}$")
        self.assertIsNone(reader.teacher_id(token))
        self.assertEqual(reader.teacher_id(new), uid)
        self.assertNotIn(new.encode(), self.path.read_bytes())

    def test_ownership_cannot_be_overwritten(self):
        other = self.connect()
        first = self.users.create("teacher", "1", "张")["id"]
        second = other.create("teacher", "2", "李")["id"]
        self.users.assign("course", first)
        for uid in (first, second):
            with self.assertRaises(ValueError):
                other.assign("course", uid)
        self.users.set_enabled(first, False)
        self.assertEqual(other.owner("course"), first)
        with self.assertRaises(ValueError):
            other.assign("new", first)
        other.forget("course")
        self.assertIsNone(self.users.owner("course"))
        self.users.assign("course", second)
        self.assertEqual(other.owner("course"), second)

    def test_students_cannot_teach(self):
        uid = self.users.create("student", "1", "李")["id"]
        with self.assertRaises(ValueError):
            self.users.rotate(uid)
        with self.assertRaises(ValueError):
            self.users.assign("course", uid)
        self.assertIsNone(self.users.owner("course"))

    def test_invalid_and_missing_arguments(self):
        for method, args in [(self.users.set_enabled, (False,)), (self.users.rotate, ())]:
            with self.assertRaises(KeyError):
                method(99, *args)
            with self.assertRaises(ValueError):
                method(True, *args)
        with self.assertRaises(KeyError):
            self.users.assign("course", 99)
        with self.assertRaises(ValueError):
            self.users.assign(" ", 1)
        with self.assertRaises(ValueError):
            self.users.set_enabled(1, 1)

    def test_sequential_access_from_another_thread(self):
        with ThreadPoolExecutor(max_workers=1) as pool:
            user = pool.submit(self.users.create, "teacher", "1", "张").result()
        self.assertEqual(self.users.teacher_id(user["token"]), user["id"])
