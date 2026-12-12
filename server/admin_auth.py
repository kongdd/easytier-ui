"""Single administrator. The HTTP server serializes calls under its database lock."""
import hashlib
import hmac
import secrets
import time


class AuthError(Exception):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status


def digest(password, salt):
    return hashlib.scrypt(password.encode(), salt=salt, n=2**15, r=8, p=3, maxmem=64 * 1024**2)


class AdminAuth:
    def __init__(self, db):
        self.db = db
        self.sessions = {}
        self.failures = []
        db.execute("""CREATE TABLE IF NOT EXISTS admin_password (
            id INTEGER PRIMARY KEY CHECK (id = 1), salt BLOB NOT NULL,
            digest BLOB NOT NULL, initial INTEGER NOT NULL
        )""")
        if not db.execute("SELECT 1 FROM admin_password").fetchone():
            salt = secrets.token_bytes(16)
            db.execute(
                "INSERT OR IGNORE INTO admin_password VALUES (1, ?, ?, 1)",
                (salt, digest("admin", salt)),
            )

    def verify(self, password):
        now = time.monotonic()
        self.failures = [t for t in self.failures if now - t < 60]
        if len(self.failures) >= 5:
            raise AuthError(429, "密码错误次数过多，请稍后再试")
        salt, expected, initial = self.db.execute(
            "SELECT salt, digest, initial FROM admin_password WHERE id = 1"
        ).fetchone()
        if not isinstance(password, str) or not hmac.compare_digest(digest(password, salt), expected):
            self.failures.append(now)
            raise AuthError(403, "管理员密码错误")
        self.failures.clear()
        return bool(initial)

    def login(self, password):
        return self._issue(self.verify(password))

    def logout(self, token):
        self.sessions.pop(token, None)

    def _issue(self, initial):
        now = time.monotonic()
        self.sessions = {key: s for key, s in self.sessions.items() if s[0] > now}
        token = secrets.token_urlsafe(32)
        self.sessions[token] = (now + (300 if initial else 3600), initial)
        return {"token": token, "must_change": initial}

    def require(self, token, *, changing=False):
        expires, initial = self.sessions.get(token, (0, False))
        if expires <= time.monotonic():
            raise AuthError(401, "请重新登录")
        if initial and not changing:
            raise AuthError(403, "首次登录请先修改密码")
        return initial

    def change_password(self, token, current, new):
        initial = self.require(token, changing=True)
        if not initial:
            self.verify(current)
        if not isinstance(new, str) or not 8 <= len(new) <= 128 or not new.strip():
            raise AuthError(400, "新密码须为 8–128 个字符，不能全为空格")
        if not initial and current == new:
            raise AuthError(400, "新密码不能与当前密码相同")
        salt = secrets.token_bytes(16)
        self.db.execute(
            "UPDATE admin_password SET salt = ?, digest = ?, initial = 0 WHERE id = 1",
            (salt, digest(new, salt)),
        )
        self.sessions.clear()
        return self._issue(False)
