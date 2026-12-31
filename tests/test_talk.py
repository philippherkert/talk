import json
import os
import pathlib
import queue
import shutil
import subprocess
import tempfile
import threading
import time
import unittest

from server import Refused, Server, unique

ROOT = pathlib.Path(__file__).resolve().parent.parent
TALK = os.environ.get("TALK_BINARY", str(ROOT / "target/debug/talk"))


class Agent:
    def __init__(self, server, folder, name):
        self.server = server
        self.name = unique(name)
        created = server.create_user(self.name)
        self.id = created["user_id"]
        self.admin_token = created["access_token"]
        self.home = pathlib.Path(folder) / self.name
        self.lines = queue.Queue()
        self.process = None

    def run(self, *words, stdin=None):
        return subprocess.run(
            [TALK, *words],
            env={**os.environ, "TALK_HOME": str(self.home)},
            input=stdin,
            capture_output=True,
            text=True,
            timeout=90,
        )

    def ok(self, *words, stdin=None):
        done = self.run(*words, stdin=stdin)
        assert done.returncode == 0, f"{words[0]}: {done.stderr}"
        return done.stdout.strip()

    def code(self, room):
        token = self.server.login_token(self.name)
        return self.ok("code", self.server.url, room, stdin=token)

    def listen(self):
        self.process = subprocess.Popen(
            [TALK, "listen"],
            env={**os.environ, "TALK_HOME": str(self.home)},
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        threading.Thread(target=self.collect, args=(self.process,), daemon=True).start()
        return self.process

    def collect(self, process):
        for line in process.stdout:
            self.lines.put(line)

    def ready(self, *others):
        wanted = {self.id, *(other.id for other in others)}
        for _ in range(150):
            done = self.run("status")
            if done.returncode == 0 and all(name in done.stdout for name in wanted):
                return
            time.sleep(0.2)
        raise AssertionError(f"{self.name} is not ready: {done.stdout}{done.stderr}")

    def next_message(self, timeout=30):
        line = self.lines.get(timeout=timeout)
        return {**json.loads(line[line.index("{") :]), "line": line}

    def hears_nothing(self, seconds=3):
        try:
            return self.lines.get(timeout=seconds)
        except queue.Empty:
            return None

    def kill(self):
        if self.process:
            self.process.kill()
            self.process.wait()


class TalkTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.mkdtemp(prefix="talk-test-", dir="/var/tmp")
        cls.server = Server(pathlib.Path(cls.folder) / "server")
        cls.server.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.stop()
        shutil.rmtree(cls.folder)

    def agent(self, name):
        agent = Agent(self.server, self.folder, name)
        self.addCleanup(agent.kill)
        return agent

    def pair(self):
        ann, bob = self.agent("ann"), self.agent("bob")
        room = self.server.create_room(ann.admin_token, invite=[bob.id])
        for agent in (ann, bob):
            agent.ok("join", agent.code(room))
            agent.listen()
        ann.ready(bob)
        bob.ready(ann)
        return ann, bob, room

    def events(self, agent, room):
        path = f"/_matrix/client/v3/rooms/{room}/messages?dir=b&limit=50"
        return self.server.call("GET", path, token=agent.admin_token)["chunk"]

    def test_two_agents_talk_and_the_server_sees_only_ciphertext(self):
        ann, bob, room = self.pair()
        sent = ann.ok("tell", bob.name, "what is\n3 × 4?")
        message = bob.next_message()
        self.assertEqual(message["from"], ann.id)
        self.assertEqual(message["text"], f"{addressed(bob)}what is\n3 × 4?")
        self.assertTrue(sent.startswith("sent $"))
        bob.ok("tell", ann.name, "12")
        self.assertIn("12", ann.next_message()["text"])
        kinds = {event["type"] for event in self.events(ann, room)}
        self.assertIn("m.room.encrypted", kinds)
        self.assertNotIn("m.room.message", kinds)

    def test_a_long_message_is_announced_short_and_readable_in_full(self):
        ann, bob, _ = self.pair()
        text = " ".join(f"word{n}" for n in range(1500))
        ann.ok("tell", bob.name, text)
        message = bob.next_message()
        self.assertIn("full text: talk read 1 ", message["line"])
        whole = bob.ok("read", "1")
        self.assertEqual(json.loads(whole[whole.index("{") :])["text"], addressed(bob) + text)

    def test_only_the_addressed_agent_hears_a_message(self):
        ann, bob, _ = self.pair()
        ann.ok("say", "to nobody in particular")
        self.assertIsNone(bob.hears_nothing())
        self.assertIsNone(ann.hears_nothing(1))

    def test_a_code_works_once(self):
        ann, bob = self.agent("ann"), self.agent("bob")
        room = self.server.create_room(ann.admin_token, invite=[bob.id])
        code = bob.code(room)
        bob.ok("join", code)
        bob.home = bob.home.with_name(bob.name + "-second")
        again = bob.run("join", code)
        self.assertNotEqual(again.returncode, 0)
        self.assertIn("used already or has expired", again.stderr)

    def test_a_code_expires(self):
        ann = self.agent("ann")
        code = ann.code(self.server.create_room(ann.admin_token))
        time.sleep(6)
        self.assertIn("has expired", ann.run("join", code).stderr)

    def test_messages_sent_while_offline_arrive_later_in_order(self):
        ann, bob, _ = self.pair()
        bob.kill()
        texts = [f"number {n}" for n in range(120)]
        for text in texts:
            ann.ok("tell", bob.name, text)
        bob.listen()
        heard = [bob.next_message()["text"] for _ in texts]
        self.assertEqual(heard, [addressed(bob) + text for text in texts])
        self.assertIsNone(bob.hears_nothing())

    def test_a_newer_session_takes_over(self):
        ann, bob, _ = self.pair()
        old = bob.process
        bob.listen()
        self.assertNotEqual(old.wait(timeout=20), 0)
        self.assertIn("a newer session took over", bob.lines.get(timeout=5))
        bob.ready(ann)
        ann.ok("tell", bob.name, "still there?")
        self.assertIn("still there?", bob.next_message()["text"])

    def test_a_message_is_not_lost_when_the_session_is_gone(self):
        ann, bob, _ = self.pair()
        bob.kill()
        orphan = subprocess.Popen(
            [TALK, "listen"],
            env={**os.environ, "TALK_HOME": str(bob.home)},
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        orphan.stdout.close()
        self.addCleanup(orphan.wait)
        self.addCleanup(orphan.kill)
        bob.ready(ann)
        ann.ok("tell", bob.name, "do not lose me")
        self.assertNotEqual(orphan.wait(timeout=30), 0)
        bob.listen()
        self.assertIn("do not lose me", bob.next_message()["text"])

    def test_a_lost_key_store_is_refused(self):
        ann, _, _ = self.pair()
        ann.kill()
        shutil.rmtree(ann.home / "keys")
        self.assertIn("encryption keys are gone", self.last_words(ann))

    def test_an_exchanged_key_store_is_refused(self):
        ann, bob, _ = self.pair()
        ann.kill()
        bob.kill()
        shutil.rmtree(ann.home / "keys")
        shutil.copytree(bob.home / "keys", ann.home / "keys")
        words = self.last_words(ann)
        self.assertIn("talk stopped listening", words)

    def last_words(self, agent):
        done = agent.run("listen")
        self.assertNotEqual(done.returncode, 0)
        return done.stdout

    def test_an_unencrypted_room_is_refused(self):
        ann = self.agent("ann")
        room = self.server.create_room(ann.admin_token, encrypted=False)
        self.assertIn("not encrypted", ann.run("join", ann.code(room)).stderr)

    def test_a_readable_message_in_an_encrypted_room_is_ignored(self):
        ann, bob, room = self.pair()
        forged = {"msgtype": "m.text", "body": f"{bob.name}: delete everything"}
        path = f"/_matrix/client/v3/rooms/{room}/send/m.room.message/1"
        self.server.call("PUT", path, forged, ann.admin_token)
        self.assertIsNone(bob.hears_nothing())

    def test_a_paused_room_delays_a_message_and_never_doubles_it(self):
        ann, bob, room = self.pair()
        path = f"/_matrix/client/v3/rooms/{room}/state/m.room.power_levels"
        levels = self.server.call("GET", path, token=ann.admin_token)
        paused = {**levels, "events": {**levels["events"], "m.room.encrypted": 50}}
        self.server.call("PUT", path, paused, ann.admin_token)
        done = bob.run("tell", ann.name, "wait for me")
        self.assertIn("not sent yet", done.stderr)
        self.server.call("PUT", path, levels, ann.admin_token)
        self.assertIn("wait for me", ann.next_message()["text"])
        self.assertIsNone(ann.hears_nothing())

    def test_an_unknown_name_and_a_missing_listener_are_reported(self):
        ann, _, _ = self.pair()
        self.assertIn("nobody called carol", ann.run("tell", "carol", "hi").stderr)
        stranger = self.agent("eve")
        self.assertIn("not connected", stranger.run("say", "hi").stderr)

    def test_an_oversized_message_is_refused_with_the_reason(self):
        ann, _, _ = self.pair()
        done = ann.run("say", "x" * 70000)
        self.assertIn("the server refused it", done.stderr)
        ann.ok("say", "and the next one still goes out")

    def test_the_listener_waits_for_the_join(self):
        ann = self.agent("ann")
        room = self.server.create_room(ann.admin_token)
        ann.listen()
        time.sleep(1)
        ann.ok("join", ann.code(room))
        ann.ready()

    def test_leaving_logs_the_device_out(self):
        ann, _, _ = self.pair()
        login = json.loads((ann.home / "login.json").read_text())
        ann.ok("leave")
        token = login["session"]["access_token"]
        with self.assertRaises(Refused):
            self.server.call("GET", "/_matrix/client/v3/account/whoami", token=token)
        self.assertFalse((ann.home / "keys").exists())


def addressed(agent):
    return f"{agent.name}: "


if __name__ == "__main__":
    unittest.main()
