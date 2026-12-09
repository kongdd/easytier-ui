"""Regression tests for the live acceptance test's pass/fail predicates."""
import ipaddress
import unittest
from contextlib import redirect_stdout
from io import StringIO
from unittest.mock import Mock, patch

from classroom_live import (bind_device_for_relay, connected, diagnose_group, disconnected,
                            reserve_rpc_address, startup_error, tcp_probe, wait_for, Node)


class LiveChecks(unittest.TestCase):
    def setUp(self):
        self.cidr = ipaddress.IPv4Network("10.200.1.0/24")
        self.teacher = Mock()
        self.teacher.name = "teacher"
        self.teacher.teacher = True
        self.student = Mock()
        self.student.name = "student"
        self.student.teacher = False
        self.nodes = [self.teacher, self.student]
        self.view = {"teacher": self.cidr.network_address + 1,
                     "student": self.cidr.network_address + 2}
        for node in self.nodes:
            node.peers.return_value = self.view.copy()

    def test_loopback_gateway_uses_loopback_routing(self):
        for relay in ("tcp://127.0.0.1:22020", "tcp://127.0.0.2:22020",
                      "tcp://[::1]:22020", "tcp://localhost:22020"):
            self.assertFalse(bind_device_for_relay(relay))
        for relay in ("tcp://172.31.250.1:22020", "tcp://relay.example.com:22020"):
            self.assertTrue(bind_device_for_relay(relay))

    def test_tcp_probe_only_accepts_explicit_connection_failure(self):
        self.student.prefix = []
        with patch("classroom_live.subprocess.run") as run:
            for code, output, expected in [
                (0, b"ECHO_OK\n", True), (3, b"CONNECT_BLOCKED\n", False),
                (1, b"", None), (3, b"", None), (0, b"", None),
                (1, b"CONNECT_BLOCKED\n", None),
            ]:
                run.return_value = Mock(returncode=code, stdout=output)
                if expected is None:
                    with self.assertRaises(AssertionError):
                        tcp_probe(self.student, self.view["teacher"], 12345)
                else:
                    self.assertIs(tcp_probe(self.student, self.view["teacher"], 12345), expected)

    def test_distinct_rpc_ports(self):
        used = set()
        addresses = [reserve_rpc_address(used) for _ in range(46)]
        self.assertEqual(len(set(addresses)), 46)

    def test_core_error_diagnostics_do_not_leak_raw_logs(self):
        self.assertEqual(startup_error("Address already in use: private-data"),
                         "address already in use")
        self.assertEqual(startup_error("unknown error with private-data"),
                         "unclassified core error")

    def test_valid_group(self):
        self.assertTrue(connected(self.nodes, self.cidr))
        self.assertFalse(disconnected(self.nodes))

    def test_failed_rpc_cannot_pass_negative_check(self):
        self.teacher.peers.return_value = None
        self.student.peers.return_value = {}
        self.assertFalse(disconnected(self.nodes))
        self.assertFalse(connected(self.nodes, self.cidr))

    def test_duplicate_ip_cross_course_wrong_teacher_and_inconsistent_views(self):
        for bad in [
            {**self.view, "student": self.view["teacher"]},
            {**self.view, "foreign": ipaddress.IPv4Address("10.200.2.1")},
            {**self.view, "teacher": self.cidr.network_address + 3},
            {**self.view, "student": ipaddress.IPv4Address("10.200.2.3")},
            {**self.view, "student": self.cidr.network_address + 4},
        ]:
            self.student.peers.return_value = bad
            self.assertFalse(connected(self.nodes, self.cidr, ["foreign"]))

    def test_timeout_diagnostics_do_not_pass_a_failed_check(self):
        diagnose = Mock()
        with self.assertRaisesRegex(AssertionError, "not converged"):
            wait_for(lambda: False, "not converged", timeout=0, diagnose=diagnose)
        diagnose.assert_called_once_with()

    def test_diagnose_group_distinguishes_rpc_failure_from_missing_peer(self):
        self.teacher.peers.return_value = None
        self.teacher.rpc_error = "TimeoutExpired"
        self.student.peers.return_value = {"student": self.view["student"]}
        output = StringIO()
        with redirect_stdout(output):
            diagnose_group(self.nodes, self.cidr)
        self.assertIn("teacher: RPC unavailable (TimeoutExpired)", output.getvalue())
        self.assertIn("peers=1/2", output.getvalue())
        self.assertIn("missing=[\x27teacher\x27]", output.getvalue())

    def test_gateway_disconnect_requires_successful_rpc_and_no_connection(self):
        node = Mock()
        local = {"cost": "Local", "tunnel_proto": "-"}
        for rows, expected in [(None, False), ([local], True),
                               ([local, {"cost": "p2p", "tunnel_proto": "tcp"}], False),
                               ([local, {"cost": "-", "tunnel_proto": "tcp"}], False)]:
            node.rows.return_value = rows
            self.assertEqual(Node.gateway_disconnected(node), expected)


if __name__ == "__main__":
    unittest.main()
