import json
import pathlib
import secrets
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request

PASSWORD = "test-only"


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class Refused(Exception):
    def __init__(self, status, body):
        super().__init__(f"{status}: {body}")
        self.status = status


class Server:
    def __init__(self, folder):
        self.folder = pathlib.Path(folder)
        self.folder.mkdir(parents=True, exist_ok=True)
        self.port = free_port()
        self.url = f"http://127.0.0.1:{self.port}"
        self.process = None
        self.write_config()

    def write_config(self):
        config = {
            "server_name": "test.local",
            "pid_file": str(self.folder / "pid"),
            "listeners": [
                {
                    "port": self.port,
                    "type": "http",
                    "bind_addresses": ["127.0.0.1"],
                    "resources": [{"names": ["client"]}],
                }
            ],
            "database": {"name": "sqlite3", "args": {"database": str(self.folder / "db")}},
            "media_store_path": str(self.folder / "media"),
            "signing_key_path": str(self.folder / "signing.key"),
            "registration_shared_secret": "test",
            "macaroon_secret_key": "test",
            "report_stats": False,
            "trusted_key_servers": [],
            "login_via_existing_session": {
                "enabled": True,
                "require_ui_auth": True,
                "token_timeout": "5s",
            },
            "rc_login": {
                name: {"per_second": 1000, "burst_count": 1000}
                for name in ("address", "account", "failed_attempts")
            },
            "rc_message": {"per_second": 1000, "burst_count": 1000},
        }
        (self.folder / "config.yaml").write_text(json.dumps(config))

    def start(self):
        python = pathlib.Path.home() / ".synapse-test/bin/python"
        command = [python, "-m", "synapse.app.homeserver", "-c", self.folder / "config.yaml"]
        if not (self.folder / "signing.key").exists():
            subprocess.run([*command, "--generate-keys"], check=True, cwd=self.folder)
        log = open(self.folder / "server.log", "a")
        self.process = subprocess.Popen(command, cwd=self.folder, stdout=log, stderr=log)
        for _ in range(150):
            try:
                self.call("GET", "/_matrix/client/versions")
                return
            except OSError:
                time.sleep(0.2)
        sys.exit(f"the test server did not start; see {self.folder / 'server.log'}")

    def stop(self):
        self.process.terminate()
        self.process.wait()

    def call(self, method, path, body=None, token=None):
        request = urllib.request.Request(
            self.url + path,
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Bearer {token}"} if token else {},
        )
        try:
            with urllib.request.urlopen(request, timeout=30) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as error:
            raise Refused(error.code, error.read().decode()) from None

    def create_user(self, name):
        import hashlib
        import hmac

        path = "/_synapse/admin/v1/register"
        nonce = self.call("GET", path)["nonce"]
        text = "\0".join([nonce, name, PASSWORD, "notadmin"]).encode()
        mac = hmac.new(b"test", text, hashlib.sha1).hexdigest()
        body = {"nonce": nonce, "username": name, "password": PASSWORD, "mac": mac}
        return self.call("POST", path, body)

    def login_token(self, name):
        login = {
            "type": "m.login.password",
            "identifier": {"type": "m.id.user", "user": name},
            "password": PASSWORD,
        }
        access = self.call("POST", "/_matrix/client/v3/login", login)["access_token"]
        path = "/_matrix/client/v1/login/get_token"
        try:
            self.call("POST", path, {}, access)
        except Refused as refused:
            session = json.loads(str(refused).split(": ", 1)[1])["session"]
        answer = self.call("POST", path, {"auth": {**login, "session": session}}, access)
        self.call("POST", "/_matrix/client/v3/logout", {}, access)
        return answer["login_token"]

    def create_room(self, token, encrypted=True, invite=(), name=None, address=None):
        state = [
            {
                "type": "m.room.encryption",
                "state_key": "",
                "content": {"algorithm": "m.megolm.v1.aes-sha2"},
            }
        ]
        body = {
            "preset": "private_chat",
            "invite": list(invite),
            "initial_state": state if encrypted else [],
            **({"name": name} if name else {}),
            **({"room_alias_name": address} if address else {}),
        }
        return self.call("POST", "/_matrix/client/v3/createRoom", body, token)["room_id"]


def unique(name):
    return f"{name}{secrets.token_hex(3)}"
