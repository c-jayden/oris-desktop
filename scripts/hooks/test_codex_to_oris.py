"""Isolated hook checks: no real Codex content, credentials, or ORIS service."""

import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from codex_to_oris import payload_for, send


class HookTests(unittest.TestCase):
    def setUp(self):
        self.config = {"session_ids": ["wanted"], "token": "test-token-" * 5}
        self.event = {
            "hook_event_name": "Stop",
            "session_id": "wanted",
            "turn_id": "turn-one",
            "last_assistant_message": "完成了测试。",
        }

    def test_session_scope_and_event_scope(self):
        self.assertIsNone(
            payload_for({**self.event, "session_id": "other"}, self.config)
        )
        self.assertIsNone(
            payload_for({**self.event, "hook_event_name": "SubagentStop"}, self.config)
        )
        self.assertIsNone(
            payload_for({**self.event, "stop_hook_active": True}, self.config)
        )

    def test_idempotency_privacy_and_bounded_message(self):
        payload = payload_for(self.event, self.config)
        self.assertEqual(payload, payload_for(self.event, self.config))
        self.assertEqual(payload["sensitivity"], "private")
        self.assertNotEqual(
            payload["event_id"],
            payload_for({**self.event, "turn_id": "two"}, self.config)["event_id"],
        )
        self.assertEqual(
            len(
                payload_for(
                    {**self.event, "last_assistant_message": "x" * 10000}, self.config
                )["body"]
            ),
            6000,
        )

    def test_refuses_remote_endpoint(self):
        with self.assertRaises(ValueError):
            send(self.event, {**self.config, "endpoint": "http://example.com"})

    def test_delivery_contract(self):
        received = []

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                received.append(
                    (
                        self.path,
                        self.headers.get("Authorization"),
                        json.loads(
                            self.rfile.read(int(self.headers["Content-Length"]))
                        ),
                    )
                )
                self.send_response(202)
                self.end_headers()
                self.wfile.write(b'{"job_id":"fixture"}')

            def log_message(self, *args):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            self.assertTrue(
                send(
                    self.event,
                    {
                        **self.config,
                        "endpoint": "http://127.0.0.1:" + str(server.server_port),
                    },
                )
            )
            self.assertEqual(received[0][0], "/v1/events")
            self.assertEqual(received[0][1], "Bearer " + self.config["token"])
        finally:
            server.shutdown()
            server.server_close()
            thread.join()


if __name__ == "__main__":
    unittest.main()
