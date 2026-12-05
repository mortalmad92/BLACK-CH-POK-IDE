"""Deferred sandbox/owner-first policy regressions. No real daemon or GPU."""
import sys
import unittest
from hashlib import sha256
from unittest.mock import patch

from blackchpok_ide.codemesh_sandbox import (
    DockerSandbox, SandboxProfile, BackendReleaseUncertain, SandboxResult,
)
from blackchpok_ide.codemesh_container_gate import ContainerGate
from blackchpok_ide.codemesh_verification import GateInput, GateSpec, VerificationPlan, verify_piece
from blackchpok_ide.codemesh_protocol import Manifest, PieceSpec
from blackchpok_ide.codemesh_capacity import CapacityMonitor, CapacityPolicy
from blackchpok_ide.provider_admission import OwnerFirstAdmission

D="a"*64
P="b"*64


class SandboxTests(unittest.TestCase):
    def sandbox(self):
        return DockerSandbox(sys.executable,"unix:///synthetic.sock",
            SandboxProfile("sha256:"+D,"/opt/blackchpok/syntax_harness.py"),
            approved=True)

    def test_explicit_immutable_profile_and_no_remote_mounts(self):
        with self.assertRaises(ValueError):
            SandboxProfile("python:latest","/bin/python")
        with self.assertRaises(PermissionError):
            DockerSandbox(sys.executable,"unix:///synthetic.sock",
                          SandboxProfile("sha256:"+D,"/bin/python"))
        with self.assertRaises(ValueError):
            DockerSandbox(sys.executable,"tcp://remote.example:2375",
                          SandboxProfile("sha256:"+D,"/bin/python"),approved=True)
        args=self.sandbox().create_arguments("synthetic")
        for flag in ("--read-only","--cap-drop","--pids-limit","--memory",
                     "--memory-swap","--cpus","--tmpfs","--network"):
            self.assertIn(flag,args)
        for flag in ("--privileged","--volume","--mount","--gpus","--device"):
            self.assertNotIn(flag,args)
        self.assertEqual(args[args.index("--network")+1],"none")
        self.assertEqual(args[args.index("--user")+1],"65534:65534")

    def test_uncertain_container_removal_blocks_future_jobs(self):
        sandbox=self.sandbox()
        with patch.object(sandbox,"_control",side_effect=RuntimeError("synthetic")):
            with self.assertRaises(BackendReleaseUncertain):
                sandbox._remove_confirmed("synthetic")
        with self.assertRaises(BackendReleaseUncertain):
            sandbox.run(b"fixture",lambda:False)

    def test_gate_never_accepts_timeout_or_unbound_reply(self):
        sandbox=self.sandbox()
        gate=ContainerGate(sandbox,gate_name="syntax",harness_digest=D)
        body=b"print(1)"
        subject=GateInput(D,"piece","attempt",D,sha256(body).hexdigest(),D,body)
        context={sha256(b"fixture").hexdigest():b"fixture"}
        with patch.object(sandbox,"run",return_value=SandboxResult("timeout")):
            self.assertEqual(gate(subject,context,lambda:False),"UNKNOWN")
        with patch.object(sandbox,"run",return_value=SandboxResult("completed",
                        b'{"gate":"syntax","request":"wrong","status":"PASS"}')):
            self.assertEqual(gate(subject,context,lambda:False),"UNKNOWN")
        with patch.object(sandbox,"run",side_effect=BackendReleaseUncertain):
            with self.assertRaises(BackendReleaseUncertain):
                gate(subject,context,lambda:False)

    def test_stale_observation_requests_stop_not_slot_release(self):
        now=[0.0]
        gate=OwnerFirstAdmission(clock=lambda:now[0],idle_grace_s=0)
        gate.configure(enabled=True,cancellation_verified=True)
        gate.set_spare_capacity(True,valid_for_s=3)
        lease=gate.try_remote(64)
        self.assertIsNotNone(lease)
        now[0]=3.0
        self.assertTrue(gate.remote_should_stop(lease))
        local=gate.request_local()
        self.assertFalse(gate.local_ready(local))
        self.assertTrue(gate.finish_remote(lease))
        self.assertTrue(gate.local_ready(local))
        gate.finish_local(local)
        self.assertIsNone(gate.try_remote(64))

    def test_capacity_hysteresis_and_owner_pressure(self):
        gate=OwnerFirstAdmission(idle_grace_s=0)
        gate.configure(enabled=True,cancellation_verified=True)
        busy=[False]
        monitor=CapacityMonitor(gate,sample=lambda:(10,4096),
                                owner_busy=lambda:busy[0],
                                policy=CapacityPolicy(idle_samples=3))
        for _ in range(2):
            monitor._observe()
            self.assertIsNone(gate.try_remote(64))
        monitor._observe()
        lease=gate.try_remote(64)
        self.assertIsNotNone(lease)
        busy[0]=True
        monitor._observe()
        self.assertTrue(gate.remote_should_stop(lease))
        self.assertEqual(monitor.snapshot()["reason"],"owner_busy")
        gate.finish_remote(lease)
        monitor.stop()


if __name__=="__main__":
    unittest.main()
