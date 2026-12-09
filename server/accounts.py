"""SQLite accounts, role-based network access and course ownership."""
import argparse
import getpass
import hashlib
import hmac
import os
import re
import secrets
import sqlite3
import time
import uuid
from collections import deque

ROLES = ("admin", "teacher", "student")
SESSION_TTL = 30 * 86400
NETWORK_TTL = 3600
NETWORKS = "/api/v1/networks"


class ApiError(Exception):
    def __init__(self, status):
        self.status = status


def username_text(value):
    if not isinstance(value, str) or not re.fullmatch(r"[a-zA-Z0-9_.-]{1,64}", value):
        raise ApiError(400)
    return value.lower()


def password_text(value):
    if not isinstance(value, str) or len(value) < 12:
        raise ApiError(400)
    try:
        data = value.encode()
    except UnicodeError:
        raise ApiError(400) from None
    if len(data) > 128:
        raise ApiError(400)
    return data


def digest(password, salt):
    return hashlib.scrypt(password, salt=salt, n=2**14, r=8, p=1)


def token_hash(token):
    return hashlib.sha256(token.encode()).digest()


def public_user(row):
    return {key: row[key] for key in ("username", "role", "enabled")}


def require(user, *roles):
    if not user or user["role"] not in roles:
        raise ApiError(403)


class Accounts:
    def __init__(self, path):
        # All HTTP accesses are serialized by Classroom.lock.
        self.db = sqlite3.connect(path, check_same_thread=False)
        self.db.row_factory = sqlite3.Row
        self.db.execute("PRAGMA foreign_keys=ON")
        self.db.executescript("""
            CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY, username TEXT UNIQUE NOT NULL,
                role TEXT NOT NULL CHECK(role IN ('admin','teacher','student')),
                enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
                salt BLOB NOT NULL, digest BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sessions (
                token_hash BLOB PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id),
                expires INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS course_owners (
                code TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id)
            );
            CREATE TABLE IF NOT EXISTS course_records (
                code TEXT PRIMARY KEY, title TEXT NOT NULL, created_at INTEGER,
                closed_at INTEGER, cidr TEXT, protected INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS role_networks (
                role TEXT PRIMARY KEY CHECK(role IN ('admin','teacher','student')),
                network_id TEXT NOT NULL
            );
        """)
        self.attempts = deque()

    def close(self):
        self.db.close()

    def user(self, username):
        return self.db.execute("SELECT * FROM users WHERE username=?", (username,)).fetchone()

    def users(self):
        return [public_user(row) for row in self.db.execute("SELECT * FROM users ORDER BY username")]

    def save_user(self, body):
        name = username_text(body.get("username"))
        role, enabled = body.get("role"), body.get("enabled")
        if role not in ROLES or not isinstance(enabled, bool):
            raise ApiError(400)
        old = self.user(name)
        password = body.get("password", "")
        if not old or password != "":
            salt = secrets.token_bytes(16)
            hashed = digest(password_text(password), salt)
        else:
            salt, hashed = old["salt"], old["digest"]
        if old and old["role"] == "admin" and old["enabled"] and (role != "admin" or not enabled):
            count = self.db.execute("SELECT count(*) FROM users WHERE role='admin' AND enabled=1").fetchone()[0]
            if count == 1:
                raise ApiError(409)
        with self.db:
            if old:
                self.db.execute("UPDATE users SET role=?, enabled=?, salt=?, digest=? WHERE id=?",
                                (role, enabled, salt, hashed, old["id"]))
                if password != "" or role != old["role"] or enabled != bool(old["enabled"]):
                    self.db.execute("DELETE FROM sessions WHERE user_id=?", (old["id"],))
            else:
                self.db.execute("INSERT INTO users VALUES (?,?,?,?,?,?)",
                                (uuid.uuid4().hex, name, role, enabled, salt, hashed))
        return public_user(self.user(name))

    def login(self, body):
        name = username_text(body.get("username"))
        password = password_text(body.get("password"))
        now = int(time.time())
        while self.attempts and self.attempts[0][0] <= now - 60:
            self.attempts.popleft()
        if len(self.attempts) >= 60 or sum(n == name for _, n in self.attempts) >= 5:
            raise ApiError(429)
        self.attempts.append((now, name))
        row = self.user(name)
        hashed = digest(password, row["salt"] if row else bytes(16))
        if not row or not hmac.compare_digest(hashed, row["digest"]) or not row["enabled"]:
            raise ApiError(401)
        token = secrets.token_hex(32)
        with self.db:
            self.db.execute("DELETE FROM sessions WHERE expires<=?", (now,))
            self.db.execute("INSERT INTO sessions VALUES (?,?,?)",
                            (token_hash(token), row["id"], now + SESSION_TTL))
        return {**public_user(row), "token": token, "expires": now + SESSION_TTL}

    def authenticate(self, auth):
        if not re.fullmatch(r"Bearer [a-f0-9]{64}", auth):
            raise ApiError(401)
        row = self.db.execute("""
            SELECT users.* FROM sessions JOIN users ON sessions.user_id=users.id
            WHERE token_hash=? AND expires>? AND enabled=1
        """, (token_hash(auth[7:]), int(time.time()))).fetchone()
        if not row:
            raise ApiError(401)
        return row

    def logout(self, auth):
        with self.db:
            self.db.execute("DELETE FROM sessions WHERE token_hash=?", (token_hash(auth[7:]),))
        return {}

    def owner(self, code):
        return self.db.execute("""
            SELECT users.id, username FROM course_owners JOIN users ON users.id=user_id WHERE code=?
        """, (code,)).fetchone()

    def owns(self, user, code):
        require(user, "admin", "teacher")
        owner = self.owner(code)
        if user["role"] != "admin" and (not owner or owner["id"] != user["id"]):
            raise ApiError(403)

    def create_course(self, app, user, password, title=""):
        if not isinstance(title, str) or len(title) > 80 or any(ord(c) < 32 for c in title):
            raise ApiError(400)
        title = title.strip() or "课堂"
        require(user, "admin", "teacher")
        result = app.create(password)
        try:
            with self.db:
                self.db.execute("INSERT INTO course_owners VALUES (?,?)", (result["code"], user["id"]))
                self.db.execute("INSERT INTO course_records VALUES (?,?,?,NULL,NULL,?)",
                                (result["code"], title, int(time.time()), bool(password)))
        except sqlite3.Error:
            app.close(result["code"])
            raise
        return result

    def course_row(self, code, owner, network=None):
        record = self.db.execute("SELECT * FROM course_records WHERE code=?", (code,)).fetchone()
        return {
            "code": code, "owner": owner["username"] if owner else None,
            "title": record["title"] if record else "课堂",
            "created_at": record["created_at"] if record else None,
            "closed_at": record["closed_at"] if record else None,
            "cidr": network.get("virtual_cidr") if network else record["cidr"] if record else None,
            "protected": (network["network_name"].startswith("etui-locked-class-")
                          if network else bool(record["protected"]) if record else False),
        }

    def courses(self, app, user):
        require(user, "admin", "teacher")
        rows = []
        for network in app.course_networks():
            code = uuid.UUID(network["network_id"]).hex
            owner = self.owner(code)
            if user["role"] == "admin" or (owner and owner["id"] == user["id"]):
                rows.append(self.course_row(code, owner, network))
        return rows

    def history(self, user):
        require(user, "admin", "teacher")
        rows = []
        for row in self.db.execute("SELECT code FROM course_records WHERE closed_at IS NOT NULL ORDER BY closed_at DESC LIMIT 200"):
            owner = self.owner(row["code"])
            if user["role"] == "admin" or (owner and owner["id"] == user["id"]):
                rows.append(self.course_row(row["code"], owner))
        return rows

    def members(self, app, user, code):
        self.owns(user, code)
        path, _ = app.network(code)
        # v2.7.1 exposes admitted credential peers, not registered-member totals.
        # Only count gateway-observed classroom student credential peers.
        peers = {}
        for credential in app.web.call("GET", path + "/credentials")["credentials"]:
            if credential["credential_id"] != "classroom-student":
                continue
            for peer in credential["online_peers"]:
                peers[peer["peer_id"]] = {key: peer[key] for key in ("peer_id", "hostname", "ipv4")}
        return {"members": list(peers.values()), "observed_at": int(time.time())}

    def close_course(self, app, code):
        _, network = app.network(code)
        result = app.close(code)
        with self.db:
            self.db.execute("""INSERT INTO course_records VALUES (?, '课堂', NULL, ?, ?, ?)
                ON CONFLICT(code) DO UPDATE SET closed_at=excluded.closed_at, cidr=excluded.cidr""",
                (code, int(time.time()), network.get("virtual_cidr"),
                 network["network_name"].startswith("etui-locked-class-")))
        return result

    def assignment(self, role):
        row = self.db.execute("SELECT network_id FROM role_networks WHERE role=?", (role,)).fetchone()
        return row[0] if row else None

    def assign(self, app, role, identifier):
        if role not in ROLES:
            raise ApiError(400)
        if identifier is not None:
            network = regular_network(app, identifier)
            identifier = str(uuid.UUID(network["network_id"]))
        with self.db:
            if identifier is None:
                self.db.execute("DELETE FROM role_networks WHERE role=?", (role,))
            else:
                self.db.execute("INSERT OR REPLACE INTO role_networks VALUES (?,?)", (role, identifier))
        return {}

    def network(self, app, user):
        identifier = self.assignment(user["role"])
        if identifier is None:
            return {"network": None}
        network = regular_network(app, identifier)
        path = f"{NETWORKS}/{identifier}/credentials"
        credential_id = "account-" + user["id"]
        now = time.time()
        for credential in app.web.call("GET", path)["credentials"]:
            if credential["credential_id"] == credential_id:
                if credential["expiry_unix"] > now + 300:
                    break
                app.web.call("DELETE", f"{path}/{credential_id}")
                credential = None
                break
        else:
            credential = None
        if credential is None:
            credential = app.web.call("POST", path, {
                "credential_id": credential_id, "ttl_seconds": NETWORK_TTL, "reusable": True,
            })
        return {"network": {
            "name": network["network_name"], "relay": network["peer_urls"][0],
            "cidr": network.get("virtual_cidr"), "key": credential["credential_secret"],
            "expires": credential["expiry_unix"],
        }}


def eligible(network):
    return (
        network["networking_method"] == "Gateway" and network["secure_mode"] is True
        and not network["network_name"].startswith(("etui-class-", "etui-locked-class-"))
    )


def regular_network(app, identifier):
    try:
        identifier = str(uuid.UUID(identifier))
    except (ValueError, TypeError, AttributeError):
        raise ApiError(400) from None
    network = app.web.call("GET", f"{NETWORKS}/{identifier}")
    if not eligible(network) or not network.get("peer_urls") or not network["peer_urls"][0].startswith("tcp://"):
        raise ApiError(400)
    return network


def networks(app, accounts):
    return {
        "networks": [
            {"id": row["network_id"], "name": row.get("display_name") or row["network_name"]}
            for row in app.web.call("GET", NETWORKS)["networks"] if eligible(row)
        ],
        "assignments": {role: accounts.assignment(role) for role in ROLES},
    }


def account_route(app, accounts, route, body, auth):
    if route == ("POST", "/account/login"):
        return accounts.login(body)
    user = accounts.authenticate(auth)
    match route:
        case ("GET", "/account/me"):
            return public_user(user)
        case ("POST", "/account/logout"):
            return accounts.logout(auth)
        case ("GET", "/account/network"):
            return accounts.network(app, user)
        case ("GET", "/account/courses"):
            return {"courses": accounts.courses(app, user), "history": accounts.history(user)}
        case ("POST", "/account/course/members"):
            return accounts.members(app, user, body.get("code"))
    require(user, "admin")
    match route:
        case ("GET", "/account/users"):
            return {"users": accounts.users()}
        case ("POST", "/account/users"):
            return accounts.save_user(body)
        case ("GET", "/account/networks"):
            return networks(app, accounts)
        case ("POST", "/account/networks"):
            return accounts.assign(app, body.get("role"), body.get("network_id"))
        case _:
            raise ApiError(404)


def main():
    parser = argparse.ArgumentParser(description="Initialize the first classroom administrator")
    parser.add_argument("action", choices=["bootstrap"])
    parser.add_argument("username")
    parser.add_argument("--db", default=os.getenv("CLASSROOM_ACCOUNT_DB", "classroom-accounts.db"))
    args = parser.parse_args()
    os.umask(0o077)
    accounts = Accounts(args.db)
    try:
        if accounts.users():
            raise SystemExit("Account database is not empty")
        password = getpass.getpass("Administrator password (12+ characters): ")
        if password != getpass.getpass("Repeat password: "):
            raise SystemExit("Passwords differ")
        accounts.save_user({"username": args.username, "role": "admin", "enabled": True, "password": password})
    except ApiError as error:
        raise SystemExit(f"Invalid administrator: {error.status}") from None
    finally:
        accounts.close()


if __name__ == "__main__":
    main()
