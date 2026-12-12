import hashlib
import hmac
import os
import re
import secrets
import sqlite3
from pathlib import Path

if __package__:
    from .admin_auth import digest as password_digest
else:
    from admin_auth import digest as password_digest


def _text(value: str) -> str:
    if not isinstance(value, str) or not value.strip() or "\0" in value:
        raise ValueError("expected non-empty text")
    return value.strip()


def _number(value: str) -> str:
    number = "".join(_text(value).split())
    if len(number) > 64:
        raise ValueError("number too long")
    return number


def _credentials(password: str) -> tuple[bytes, bytes, bytes]:
    if not isinstance(password, str) or not 8 <= len(password) <= 128 or not password.strip():
        raise ValueError("invalid teacher password")
    salt = secrets.token_bytes(16)
    return salt, password_digest(password, salt), secrets.token_bytes(32)


def _id(value: int) -> int:
    if type(value) is not int or not 0 < value < 2**63:
        raise ValueError("invalid user id")
    return value


def _digest(token: str) -> bytes:
    return hashlib.sha256(token.encode("ascii")).digest()


def _user(user_id, role, number, name, enabled) -> dict:
    return dict(id=user_id, role=role, number=number, name=name, enabled=bool(enabled))


class Users:
    def __init__(self, path):
        # Callers serialize access across threads.
        self.key_path = None if path == ":memory:" else Path(f"{path}.key")
        self.memory_key = secrets.token_bytes(32) if self.key_path is None else None
        self.db = sqlite3.connect(path, check_same_thread=False, isolation_level=None)
        self.db.executescript("""
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY,
                role TEXT NOT NULL,
                number TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                digest BLOB UNIQUE
            );
            CREATE TABLE IF NOT EXISTS owners (
                code TEXT PRIMARY KEY,
                teacher_id INTEGER NOT NULL REFERENCES users(id)
            );
        """)
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            columns = {row[1] for row in self.db.execute("PRAGMA table_info(users)")}
            for column in ("nonce", "password_salt", "password_digest", "session_version"):
                if column not in columns:
                    self.db.execute(f"ALTER TABLE users ADD COLUMN {column} BLOB")

    def close(self) -> None:
        self.db.close()

    def list_users(self) -> list[dict]:
        rows = self.db.execute("SELECT id, role, number, name, enabled FROM users ORDER BY id")
        return [_user(*row) for row in rows]

    def create(self, role: str, number: str, name: str, password: str | None = None) -> dict:
        if role not in ("teacher", "student"):
            raise ValueError("invalid role")
        if password is not None and role != "teacher":
            raise ValueError("only teachers can have passwords")
        number = _number(number)
        name = _text(name)
        if len(name) > 64:
            raise ValueError("name too long")

        credentials = _credentials(password) if password is not None else (None, None, None)
        nonce = secrets.token_bytes(32) if role == "teacher" else None
        token = self._token(nonce) if nonce else None
        try:
            cursor = self.db.execute(
                """INSERT INTO users (role, number, name, digest, nonce,
                                      password_salt, password_digest, session_version)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?)""",
                (role, number, name, _digest(token) if token else None, nonce, *credentials),
            )
        except sqlite3.IntegrityError as exc:
            raise ValueError("duplicate user") from exc

        user = _user(cursor.lastrowid, role, number, name, True)
        if token:
            user["token"] = token
        return user

    def import_students(self, rows: list[dict]) -> list[dict]:
        if not isinstance(rows, list) or not 1 <= len(rows) <= 500:
            raise ValueError("expected 1 to 500 students")

        students = []
        with self.db:
            self.db.execute("BEGIN")
            for row in rows:
                if not isinstance(row, dict) or row.keys() != {"number", "name"}:
                    raise ValueError("expected student number and name")
                students.append(self.create("student", row["number"], row["name"]))
        return students

    def set_enabled(self, user_id: int, enabled: bool) -> None:
        if not isinstance(enabled, bool):
            raise ValueError("expected boolean")
        cursor = self.db.execute(
            """UPDATE users SET enabled = :enabled,
                   session_version = CASE WHEN NOT :enabled AND session_version IS NOT NULL
                                          THEN randomblob(32) ELSE session_version END
               WHERE id = :id""",
            {"enabled": enabled, "id": _id(user_id)},
        )
        if not cursor.rowcount:
            raise KeyError(user_id)

    def set_password(self, user_id: int, password: str) -> None:
        user_id = _id(user_id)
        cursor = self.db.execute(
            """UPDATE users SET password_salt = ?, password_digest = ?, session_version = ?
               WHERE id = ? AND role = 'teacher'""",
            (*_credentials(password), user_id),
        )
        self._require_match(cursor, user_id)

    def authenticate(self, number: str, password: str) -> tuple[int, bytes] | None:
        if not isinstance(password, str) or len(password) > 128:
            return None
        try:
            row = self.db.execute(
                """SELECT id, password_salt, password_digest, session_version FROM users
                   WHERE number = ? AND role = 'teacher' AND enabled = 1 AND password_digest IS NOT NULL""",
                (_number(number),),
            ).fetchone()
            # Missing, disabled and passwordless accounts pay the same scrypt cost.
            user_id, salt, expected, version = row or (None, bytes(16), bytes(64), None)
            actual = password_digest(password, salt)
        except ValueError:
            return None
        if hmac.compare_digest(actual, expected) and row:
            return user_id, version
        return None

    def session_valid(self, user_id: int, version: bytes) -> bool:
        if not isinstance(version, bytes):
            return False
        try:
            row = self.db.execute(
                """SELECT session_version FROM users
                   WHERE id = ? AND role = 'teacher' AND enabled = 1 AND session_version IS NOT NULL""",
                (_id(user_id),),
            ).fetchone()
        except ValueError:
            return False
        return bool(row and hmac.compare_digest(row[0], version))

    def _require_match(self, cursor, user_id: int) -> None:
        if cursor.rowcount:
            return
        if not self.db.execute("SELECT 1 FROM users WHERE id = ?", (user_id,)).fetchone():
            raise KeyError(user_id)
        raise ValueError("ineligible teacher")

    def _key(self):
        if self.key_path is None:
            return self.memory_key
        if not self.key_path.exists():
            # Never replace a lost key: existing tokens must remain reproducible.
            if self.db.execute("SELECT 1 FROM users WHERE nonce IS NOT NULL LIMIT 1").fetchone():
                raise OSError("Missing teacher token key")
            fd = os.open(self.key_path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            with os.fdopen(fd, "wb") as file:
                file.write(secrets.token_bytes(32))
        key = self.key_path.read_bytes()
        if len(key) != 32:
            raise OSError("Invalid teacher token key")
        return key

    def _token(self, nonce):
        return hmac.digest(self._key(), nonce, "sha256").hex()

    def teacher_token(self, user_id: int) -> str | None:
        row = self.db.execute(
            "SELECT nonce, digest FROM users WHERE id = ? AND role = 'teacher'", (_id(user_id),)
        ).fetchone()
        if not row:
            raise KeyError(user_id)
        nonce, expected = row
        if nonce is None:
            return None  # Legacy tokens only have a one-way digest.
        token = self._token(nonce)
        if not hmac.compare_digest(_digest(token), expected):
            raise OSError("Teacher token key mismatch")
        return token

    def rotate(self, user_id: int) -> str:
        nonce = secrets.token_bytes(32)
        token = self._token(nonce)
        cursor = self.db.execute(
            "UPDATE users SET digest = ?, nonce = ? WHERE id = ? AND role = 'teacher'",
            (_digest(token), nonce, _id(user_id)),
        )
        self._require_match(cursor, user_id)
        return token

    def teacher_id(self, token: str) -> int | None:
        if not isinstance(token, str) or not re.fullmatch(r"[0-9a-f]{64}", token):
            return None
        row = self.db.execute(
            "SELECT id FROM users WHERE digest = ? AND role = 'teacher' AND enabled = 1",
            (_digest(token),),
        ).fetchone()
        return row[0] if row else None

    def assign(self, code: str, teacher_id: int) -> None:
        try:
            cursor = self.db.execute(
                "INSERT INTO owners (code, teacher_id) "
                "SELECT ?, id FROM users WHERE id = ? AND role = 'teacher' AND enabled = 1",
                (_text(code), _id(teacher_id)),
            )
        except sqlite3.IntegrityError as exc:
            raise ValueError("course already assigned") from exc
        self._require_match(cursor, teacher_id)

    def owner(self, code: str) -> int | None:
        row = self.db.execute("SELECT teacher_id FROM owners WHERE code = ?", (_text(code),)).fetchone()
        return row[0] if row else None

    def forget(self, code: str) -> None:
        self.db.execute("DELETE FROM owners WHERE code = ?", (_text(code),))
