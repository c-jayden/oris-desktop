# Check completion batching and durable deduplication with a temporary queue and synthetic events.
import concurrent.futures
import tempfile
import unittest
from pathlib import Path
import oris_completion as hook


class CompletionTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.path = Path(self.directory.name) / "state.sqlite"
        self.db = hook.database(self.path)

    def tearDown(self):
        self.db.close()
        self.directory.cleanup()

    def event(self, session="one", turn="one"):
        return {
            "hook_event_name": "Stop",
            "session_id": session,
            "turn_id": turn,
            "last_assistant_message": "PRIVATE CONTENT MUST NEVER LEAVE",
        }

    def test_concurrent_duplicates_survive_restart(self):
        def add(_):
            db = hook.database(self.path)
            try:
                return hook.enqueue(db, self.event(), 0)
            finally:
                db.close()

        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            results = list(pool.map(add, range(16)))
        self.assertEqual(sum(value is not None for value in results), 1)
        reopened = hook.database(self.path)
        self.assertIsNone(hook.enqueue(reopened, self.event(), 30))
        reopened.close()

    def test_quiet_window_maximum_and_session_isolation(self):
        session = hook.enqueue(self.db, self.event(), 0)
        other = hook.enqueue(self.db, self.event("two"), 1)
        for at in range(5, 60, 5):
            hook.enqueue(self.db, self.event(turn=str(at)), at)
        self.assertIsNone(hook.claim(self.db, session, 59)[0])
        payload, _ = hook.claim(self.db, session, 60)
        self.assertNotIn("PRIVATE", str(payload))
        self.assertIn("连续处理", payload["text"])
        self.assertIsNone(hook.claim(self.db, session, 61)[0])
        self.assertIsNotNone(hook.claim(self.db, other, 61)[0])
        self.assertIsNone(hook.enqueue(self.db, self.event(turn="5"), 65))

    def test_recursion_missing_ids_and_explicit_exclusion(self):
        event = self.event()
        event["stop_hook_active"] = True
        self.assertIsNone(hook.enqueue(self.db, event, 0))
        self.assertIsNone(hook.enqueue(self.db, self.event(), 0, ["one"]))
        self.assertIsNone(hook.enqueue(self.db, {}, 0))

    def test_atomic_delivery_claim(self):
        session = hook.enqueue(self.db, self.event(), 0)

        def claim(_):
            db = hook.database(self.path)
            try:
                return hook.claim(db, session, 11)[0]
            finally:
                db.close()

        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            payloads = list(pool.map(claim, range(16)))
        self.assertEqual(sum(value is not None for value in payloads), 1)


if __name__ == "__main__":
    unittest.main()
