import unittest
from dataclasses import replace

from blackchpok_ide.gpu_fabric import Device,Layer,ModelManifest,plan_layers
from blackchpok_ide.compute_market import CAP_MICRO

MIB=1024*1024


class FabricPlanTests(unittest.TestCase):
    def setUp(self):
        self.model=ModelManifest("fixture/model","a"*40,"b"*64,"c"*64,
            "fixture","backend-v1",tuple(Layer(100*MIB,1024) for _ in range(6)),4096)

    def device(self,name,free,**kwargs):
        args=dict(device_id=name,provider_id=name,model_digest=self.model.digest,
            backend=self.model.backend,free_bytes=free*MIB,owner_headroom_bytes=20*MIB,
            stage_overhead_bytes=20*MIB,max_context=4096,local=False,admitted=True,
            max_compute_ms=1500,rate_micro_per_second=101)
        return Device(**dict(args,**kwargs))

    def test_contiguous_heterogeneous_layer_fit_and_quote(self):
        devices=(self.device("small",250),self.device("large",460))
        result=plan_layers(self.model,devices,context_tokens=1024)
        self.assertEqual(result["status"],"FIT_PREVIEW")
        self.assertEqual([(s["start"],s["end"]) for s in result["stages"]],[(0,2),(2,6)])
        self.assertEqual(result["max_charge_micro"],304)
        self.assertEqual(result,plan_layers(self.model,devices,context_tokens=1024))
        self.assertFalse(result["execution_authorized"])
        self.assertFalse(result["spend_authorized"])

    def test_local_gpu_requires_explicit_opt_in_and_preserves_headroom(self):
        own=self.device("own",250,local=True,rate_micro_per_second=0)
        remote=self.device("remote",460)
        denied=plan_layers(self.model,(own,remote),context_tokens=1024)
        self.assertEqual(denied["stages"],[])
        allowed=plan_layers(self.model,(own,remote),context_tokens=1024,allow_local=True)
        self.assertEqual(allowed["status"],"FIT_PREVIEW")
        self.assertEqual(allowed["stages"][0]["max_charge_micro"],0)
        self.assertLessEqual(allowed["stages"][0]["required_bytes"]+own.owner_headroom_bytes,
                             own.free_bytes)
        with self.assertRaises(ValueError):
            replace(own,rate_micro_per_second=1)

    def test_context_kv_cache_can_block_fit(self):
        devices=(self.device("a",244),self.device("b",448))
        self.assertEqual(plan_layers(self.model,devices,context_tokens=1)["status"],"FIT_PREVIEW")
        result=plan_layers(self.model,devices,context_tokens=4096)
        self.assertEqual(result["status"],"NO_FEASIBLE_PLAN")
        self.assertFalse(result["stages"])
        self.assertEqual(result["max_charge_micro"],0)

    def test_incompatible_unadmitted_and_duplicate_devices(self):
        good=self.device("a",700)
        for bad in (replace(good,backend="other"),replace(good,model_digest="d"*64),
                    replace(good,admitted=False),replace(good,max_context=10)):
            self.assertEqual(plan_layers(self.model,(bad,),context_tokens=1024)["stages"],[])
        with self.assertRaises(ValueError):
            plan_layers(self.model,(good,good),context_tokens=1)

    def test_mutable_manifest_or_unpinned_revision_refused(self):
        with self.assertRaises(ValueError):
            replace(self.model,revision="main")
        with self.assertRaises(ValueError):
            replace(self.model,layers=list(self.model.layers))
        with self.assertRaises(ValueError):
            plan_layers(self.model,(self.device("a",700),),context_tokens=True)

    def test_quote_overflow_refuses_entire_plan(self):
        dev=self.device("a",700,rate_micro_per_second=CAP_MICRO,max_compute_ms=1001)
        result=plan_layers(self.model,(dev,),context_tokens=1024)
        self.assertEqual(result["reason"],"price_overflow")
        self.assertEqual(result["stages"],[])
        self.assertEqual(result["max_charge_micro"],0)


class HybridPreviewTests(unittest.TestCase):
    setUp=FabricPlanTests.setUp
    device=FabricPlanTests.device

    def policy(self, **kwargs):
        from blackchpok_ide.hybrid_assistance import ChatPolicy
        args=dict(chat_id="chat1",workspace_digest="e"*64,owner_id="owner",
                  independent=True,budget_micro=1000)
        return ChatPolicy(**dict(args,**kwargs))

    def task(self,device,**kwargs):
        from blackchpok_ide.hybrid_assistance import IndependentTask
        args=dict(task_id="task1",contract_digest="f"*64,device_id=device.device_id,
            model_digest=device.model_digest,required_bytes=100*MIB,input_tokens=100,
            max_output_tokens=100,input_rate_micro=1000,output_rate_micro=1000)
        return IndependentTask(**dict(args,**kwargs))

    def test_combined_mode_rejected(self):
        with self.assertRaises(ValueError):
            self.policy(distributed=True)

    def test_independent_budget_and_disabled_fabric(self):
        from blackchpok_ide.hybrid_assistance import preview
        device=self.device("agent",800)
        args=dict(devices=(device,),tasks=(self.task(device),),
                  available_micro=1000,approved_fees_micro=10)
        result=preview(self.policy(),**args)
        self.assertEqual(result["aggregate_cap_micro"],210)
        self.assertFalse(result["execution_authorized"])
        self.assertFalse(result["spend_authorized"])
        for change in (dict(available_micro=209),):
            blocked=preview(self.policy(),**dict(args,**change))
            self.assertEqual(blocked["reason"],"aggregate_budget")
            self.assertEqual(blocked["independent_tasks"],[])
        with self.assertRaises(PermissionError):
            preview(self.policy(),**dict(args,fabric_model=self.model))

    def test_distributed_budget_and_disabled_independent(self):
        from blackchpok_ide.hybrid_assistance import preview
        devices=(self.device("stage1",250),self.device("stage2",460))
        policy=self.policy(independent=False,distributed=True)
        args=dict(devices=devices,fabric_model=self.model,
                  fabric_device_ids=("stage1","stage2"),fabric_context=1024,
                  available_micro=1000,approved_fees_micro=10)
        result=preview(policy,**args)
        self.assertEqual(result["aggregate_cap_micro"],314)
        self.assertFalse(result["execution_authorized"])
        self.assertEqual(preview(policy,**dict(args,available_micro=313))["reason"],
                         "aggregate_budget")
        with self.assertRaises(PermissionError):
            preview(policy,**dict(args,tasks=(self.task(devices[0]),)))

    def test_local_only_zero_cost_and_no_unapproved_tasks(self):
        from blackchpok_ide.hybrid_assistance import preview
        policy=self.policy(independent=False)
        self.assertEqual(preview(policy)["status"],"LOCAL_ONLY")
        self.assertEqual(preview(policy)["aggregate_cap_micro"],0)
        self.assertEqual(preview(policy,approved_fees_micro=1)["status"],"BLOCKED")
        device=self.device("agent",800)
        with self.assertRaises(PermissionError):
            preview(policy,devices=(device,),tasks=(self.task(device),))

    def test_owner_alias_or_local_independent_worker_refused(self):
        from blackchpok_ide.hybrid_assistance import preview
        alias=self.device("alias",800,provider_id="owner")
        with self.assertRaises(PermissionError):
            preview(self.policy(),devices=(alias,),tasks=(self.task(alias),))
        own=replace(alias,local=True,rate_micro_per_second=0)
        result=preview(self.policy(),devices=(own,),tasks=(self.task(own),),available_micro=1000)
        self.assertEqual(result["reason"],"independent_capacity_or_admission")

    def test_effort_limit_duplicate_tasks_and_memory_guard(self):
        from blackchpok_ide.hybrid_assistance import preview
        policy=self.policy(effort="low")
        device=self.device("agent",150)
        task=self.task(device,required_bytes=140*MIB)
        result=preview(policy,devices=(device,),tasks=(task,),available_micro=1000)
        self.assertEqual(result["reason"],"independent_capacity_or_admission")
        with self.assertRaises(ValueError):
            preview(policy,devices=(device,),tasks=(task,task))


class HybridPaymentTests(unittest.TestCase):
    setUp=FabricPlanTests.setUp
    device=FabricPlanTests.device

    def fixture(self, distributed=True):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding,PublicFormat
        from blackchpok_ide.hybrid_assistance import ChatPolicy,IndependentTask,preview
        from blackchpok_ide.hybrid_payment_review import Acceptance,TaskAcceptance,StageAcceptance
        buyer,auditor,agent,p1,p2=[Ed25519PrivateKey.generate() for _ in range(5)]
        def public(key):
            return key.public_key().public_bytes(Encoding.Raw,PublicFormat.Raw).hex()
        policy=ChatPolicy("chat1","e"*64,public(buyer),not distributed,distributed,False,"medium",1000)
        if distributed:
            devices=(self.device("stage1",250,provider_id=public(p1)),
                     self.device("stage2",460,provider_id=public(p2)))
            inputs=dict(devices=devices,fabric_model=self.model,
                        fabric_device_ids=("stage1","stage2"),fabric_context=1024,
                        available_micro=1000,approved_fees_micro=10)
            tasks=()
            fabric="3"*64
            stages=(StageAcceptance("stage1","4"*64,1000),StageAcceptance("stage2","5"*64,500))
        else:
            devices=(self.device("agent",800,provider_id=public(agent)),)
            task=IndependentTask("t","f"*64,"agent",self.model.digest,100*MIB,100,100,1000,1000)
            inputs=dict(devices=devices,tasks=(task,),available_micro=1000,approved_fees_micro=10)
            tasks=(TaskAcceptance("t","1"*64,"2"*64,100,50),)
            fabric=None
            stages=()
        plan=preview(policy,**inputs)
        accepted=Acceptance(plan["preview_digest"],public(buyer),public(auditor),
                            tasks,fabric,stages,5,100)
        return policy,inputs,plan,accepted,buyer,auditor

    def reviewed(self,fixture,accepted=None,**kwargs):
        from blackchpok_ide.hybrid_payment_review import review
        policy,inputs,plan,original,buyer,auditor=fixture
        accepted=original if accepted is None else accepted
        args=dict(preview_inputs=inputs,expected_preview_digest=plan["preview_digest"],
            acceptance=accepted,buyer_signature=buyer.sign(accepted.message("buyer")).hex(),
            auditor_signature=auditor.sign(accepted.message("auditor")).hex(),
            approved_auditor=original.auditor,now=1)
        return review(policy,**dict(args,**kwargs))

    def test_signed_exclusive_cost_and_exact_unused_cap(self):
        for distributed,task,stage,unused in ((True,0,152,157),(False,150,0,55)):
            result=self.reviewed(self.fixture(distributed))
            self.assertEqual(result["independent_cost_micro"],task)
            self.assertEqual(result["distributed_cost_micro"],stage)
            self.assertEqual(result["total_reviewed_micro"],task+stage+5)
            self.assertEqual(result["unused_cap_micro"],unused)
            self.assertFalse(result["settlement_authorized"])

    def test_measured_payment_binds_premium_and_rejects_raw_roster(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
        from blackchpok_ide.gpu_measurement import Observation, PremiumQualification, measured_preview
        fixture=self.fixture()
        policy,inputs,_,accepted,buyer,auditor=fixture
        def pub(key):
            return key.public_key().public_bytes(Encoding.Raw,PublicFormat.Raw).hex()
        assessor=Ed25519PrivateKey.generate()
        devices=inputs["devices"]
        keys={}
        observations=[]
        for device in devices:
            key=Ed25519PrivateKey.generate()
            keys[device.device_id]=pub(key)
            obs=Observation(device,"a"*64,10,False)
            observations.append((obs,key.sign(obs.message()).hex()))
        device=devices[0]
        q=PremiumQualification(device.device_id,device.provider_id,device.model_digest,
            device.backend,"b"*64,"a"*64,"text",100,10100,9000,9500,15)
        measured=dict(inputs)
        del measured["devices"]
        measured.update(observations=tuple(observations),approved_keys=keys,
            expected_challenge="a"*64,now=10,premium_offers=((q,assessor.sign(q.message()).hex()),),
            approved_assessors={device.device_id:pub(assessor)},
            approved_premium_caps={device.device_id:101},expected_benchmark="b"*64,workload="text")
        plan=measured_preview(policy,**measured)["preview"]
        self.assertNotEqual(plan["preview_digest"],fixture[2]["preview_digest"])
        accepted=replace(accepted,preview_digest=plan["preview_digest"])
        args=dict(expected_preview_digest=plan["preview_digest"],now=20)
        result=self.reviewed(fixture,accepted,preview_inputs=None,measured_inputs=measured,**args)
        self.assertEqual(result["total_reviewed_micro"],157)
        self.assertFalse(result["spend_authorized"])
        with self.assertRaises(PermissionError):
            self.reviewed(fixture,accepted,**args)
        for changes in (dict(premium_offers=()),
                        dict(approved_premium_caps={device.device_id:102}),
                        dict(workload="vision"),
                        dict(approved_assessors={device.device_id:devices[1].provider_id})):
            with self.subTest(changes=changes), self.assertRaises(PermissionError):
                self.reviewed(fixture,accepted,preview_inputs=None,
                    measured_inputs=dict(measured,**changes),**args)
        with self.assertRaises(PermissionError):
            self.reviewed(fixture,accepted,preview_inputs=None,measured_inputs=measured,
                **dict(args,now=9))
        with self.assertRaises(ValueError):
            self.reviewed(fixture,accepted,measured_inputs=measured,**args)

    def test_premium_assessor_cannot_reuse_any_enrolled_measurement_key(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
        from blackchpok_ide.gpu_measurement import Observation, PremiumQualification, measured_preview
        policy, inputs, _, _, _, _ = self.fixture()
        def pub(key):
            return key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
        measured = dict(inputs)
        devices = measured.pop("devices")
        signers = [Ed25519PrivateKey.generate() for _ in devices]
        keys = {device.device_id: pub(key) for device, key in zip(devices, signers)}
        observations = []
        for device, key in zip(devices, signers):
            obs = Observation(device, "a"*64, 10, False)
            observations.append((obs, key.sign(obs.message()).hex()))
        device = devices[0]
        q = PremiumQualification(device.device_id, device.provider_id, device.model_digest,
            device.backend, "b"*64, "a"*64, "text", 100, 10100, 9000, 9500, 15)
        measured.update(observations=tuple(observations), approved_keys=keys,
            expected_challenge="a"*64, now=10, approved_premium_caps={device.device_id:101},
            expected_benchmark="b"*64, workload="text")
        def offer(key):
            return measured_preview(policy, **measured,
                premium_offers=((q,key.sign(q.message()).hex()),),
                approved_assessors={device.device_id:pub(key)})
        independent = offer(Ed25519PrivateKey.generate())
        self.assertEqual(independent["premium_rate_reviews"][0]["rate_micro_per_second"], 101)
        for key in signers:
            with self.subTest(key=pub(key)), self.assertRaisesRegex(
                    PermissionError, "measurement signers"):
                offer(key)
        # An enrolled but currently absent peer's measurement key is also excluded.
        absent = Ed25519PrivateKey.generate()
        keys["absent"] = pub(absent)
        with self.assertRaisesRegex(PermissionError, "measurement signers"):
            offer(absent)

    def test_chain_receipt_recomputes_exact_measured_quote_and_partial_payout(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding,PublicFormat
        from blackchpok_ide.gpu_measurement import Observation,measured_preview
        from blackchpok_ide.hybrid_payment_review import chain_grant_body,chain_receipt_body,chain_signing_message
        policy,inputs,_,accepted,buyer,auditor=self.fixture()
        measured=dict(inputs)
        devices=measured.pop("devices")
        keys={}
        observations=[]
        for device in devices:
            key=Ed25519PrivateKey.generate()
            keys[device.device_id]=key.public_key().public_bytes(Encoding.Raw,PublicFormat.Raw).hex()
            obs=Observation(device,"a"*64,10,False)
            observations.append((obs,key.sign(obs.message()).hex()))
        measured.update(observations=tuple(observations),approved_keys=keys,
                        expected_challenge="a"*64,now=10,approved_fees_micro=0)
        plan=measured_preview(policy,**measured)["preview"]
        terms=chain_grant_body(policy,measured_inputs=measured,expected_preview_digest=plan["preview_digest"],
            scope="b"*64,escrow="c"*64,approved_auditor=accepted.auditor,issued=1,expires=3)
        self.assertEqual(sum(terms["caps"].values()),304)
        self.assertTrue(chain_signing_message(terms,"GRANT").startswith(b"BLACKCHPOK:AI:"))
        accepted=replace(accepted,preview_digest=plan["preview_digest"],fees_micro=0)
        def make(item,**changes):
            args=dict(terms=terms,measured_inputs=measured,acceptance=item,
                buyer_signature=buyer.sign(item.message("buyer")).hex(),
                auditor_signature=auditor.sign(item.message("auditor")).hex(),
                approved_auditor=item.auditor,now=20,minute=2)
            return chain_receipt_body(policy,**dict(args,**changes))
        result=make(accepted)
        self.assertEqual(sum(result["payouts"].values()),152)
        self.assertEqual(result["quote"],terms["quote"])
        self.assertEqual(make(replace(accepted,fabric_result_digest=None,stages=()))["payouts"],{})
        with self.assertRaises(PermissionError):
            make(accepted,terms=dict(terms,caps={devices[0].provider_id:999}))
        with self.assertRaises(PermissionError):
            make(accepted,buyer_signature="0"*128)
        with self.assertRaises(ValueError):
            make(accepted,minute=3)

    def test_failed_fabric_has_zero_stage_cost_and_no_partial_acceptance(self):
        fixture=self.fixture()
        accepted=fixture[3]
        no_fabric=replace(accepted,fabric_result_digest=None,stages=(),fees_micro=0)
        result=self.reviewed(fixture,no_fabric)
        self.assertEqual(result["total_reviewed_micro"],0)
        with self.assertRaises(PermissionError):
            self.reviewed(fixture,replace(accepted,stages=accepted.stages[:1]))
        with self.assertRaises(ValueError):
            replace(accepted,fabric_result_digest=None)

    def test_signature_expiry_changed_preview_and_excess_usage_refused(self):
        fixture=self.fixture()
        accepted=fixture[3]
        for changes in (dict(buyer_signature="0"*128),dict(now=100),
                        dict(expected_preview_digest="9"*64)):
            with self.assertRaises(PermissionError):
                self.reviewed(fixture,**changes)
        with self.assertRaises(PermissionError):
            self.reviewed(fixture,replace(accepted,stages=(
                replace(accepted.stages[0],compute_ms=1501),accepted.stages[1])))
        with self.assertRaises(ValueError):
            replace(accepted,stages=(accepted.stages[0],replace(
                accepted.stages[1],evidence_digest=accepted.stages[0].evidence_digest)))

    def test_empty_output_does_not_qualify_as_paid_generation(self):
        fixture = self.fixture(False)
        with self.assertRaises(ValueError):
            replace(fixture[3].tasks[0], output_tokens=0)

    def test_no_accepted_remote_work_cannot_charge_fees(self):
        fixture=self.fixture(False)
        rejected=replace(fixture[3],tasks=(),fees_micro=0)
        result=self.reviewed(fixture,rejected)
        self.assertEqual(result["total_reviewed_micro"],0)
        self.assertEqual(result["unused_cap_micro"],210)
        with self.assertRaises(PermissionError):
            self.reviewed(fixture,replace(rejected,fees_micro=1))


class WeightArtifactTests(unittest.TestCase):
    def setUp(self):
        from hashlib import sha256
        from blackchpok_ide.gpu_weight_artifact import WeightArtifact
        self.data = b"abcdefg"
        self.model = replace(ModelManifest("fixture/model", "a"*40, "b"*64,
            "c"*64, "fixture", "backend-v1", (Layer(10, 0),), 128),
            weights_digest=sha256(self.data).hexdigest())
        self.artifact = WeightArtifact(self.model.digest, self.model.weights_digest,
            "d"*64, len(self.data), 3,
            tuple(sha256(self.data[i:i+3]).hexdigest() for i in range(0,7,3)))
        self.approvals = dict(approved_digest=self.artifact.digest,
                              approved_license_digest="d"*64)

    def test_verified_stream_and_last_chunk(self):
        from io import BytesIO
        from blackchpok_ide.gpu_weight_artifact import verify_stream, verify_chunk
        self.assertTrue(verify_chunk(self.model, self.artifact, 2, b"g", **self.approvals))
        result = verify_stream(self.model, self.artifact, BytesIO(self.data), **self.approvals)
        self.assertEqual(result["total_bytes"], 7)
        self.assertFalse(result["execution_authorized"])
        self.assertFalse(result["redistribution_authorized"])

    def test_tampered_truncated_reordered_and_extra_bytes(self):
        from io import BytesIO
        from blackchpok_ide.gpu_weight_artifact import verify_stream, verify_chunk
        for data in (b"xbcdefg", b"abcdef", b"defabcg", b"abcdefgx"):
            with self.subTest(data=data), self.assertRaises(ValueError):
                verify_stream(self.model, self.artifact, BytesIO(data), **self.approvals)
        for index, data in ((True,b"abc"),(-1,b"g"),(2,b"gg"),(0,b"def")):
            with self.assertRaises(ValueError):
                verify_chunk(self.model, self.artifact, index, data, **self.approvals)

    def test_pinned_model_and_license_required(self):
        from io import BytesIO
        from blackchpok_ide.gpu_weight_artifact import verify_stream
        for model, approvals in (
            (replace(self.model, revision="e"*40), self.approvals),
            (self.model, dict(self.approvals, approved_digest="f"*64)),
            (self.model, dict(self.approvals, approved_license_digest="f"*64)),
        ):
            with self.assertRaises(PermissionError):
                verify_stream(model, self.artifact, BytesIO(self.data), **approvals)

    def test_chunk_table_cannot_replace_whole_digest(self):
        from io import BytesIO
        from hashlib import sha256
        from blackchpok_ide.gpu_weight_artifact import verify_stream
        with self.assertRaises(ValueError):
            replace(self.artifact, chunks=self.artifact.chunks[:-1])
        bad = replace(self.artifact, chunks=(sha256(b"xxx").hexdigest(),)
                      + self.artifact.chunks[1:])
        with self.assertRaises(ValueError):
            verify_stream(self.model, bad, BytesIO(b"xxxdefg"),
                          **dict(self.approvals, approved_digest=bad.digest))



class MeasuredPreviewTests(unittest.TestCase):
    setUp = FabricPlanTests.setUp
    device = FabricPlanTests.device

    def fixture(self, **kwargs):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
        from blackchpok_ide.gpu_measurement import Observation
        from blackchpok_ide.hybrid_assistance import ChatPolicy
        key = Ed25519PrivateKey.generate()
        pub = key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
        device = self.device("own", 700, local=True, provider_id="owner",
                             rate_micro_per_second=0)
        obs = Observation(device, "a"*64, 100, False)
        obs = replace(obs, **kwargs)
        policy = ChatPolicy("chat", "e"*64, "owner", distributed=True, local_gpu_opt_in=True)
        inputs = dict(approved_keys={"own":pub}, expected_challenge="a"*64, now=105,
                      fabric_model=self.model, fabric_device_ids=("own",), fabric_context=1024)
        return policy, obs, key, inputs

    def measured(self, fixture, **kwargs):
        from blackchpok_ide.gpu_measurement import measured_preview
        policy, obs, key, inputs = fixture
        args = dict(inputs, observations=((obs,key.sign(obs.message()).hex()),))
        return measured_preview(policy, **dict(args, **kwargs))

    def test_premium_offer_requires_independent_exact_workload_qualification(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
        from blackchpok_ide.gpu_measurement import PremiumQualification, review_premium_offer
        provider, assessor = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
        def pub(key):
            return key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
        device = self.device("spark-fixture", 700, provider_id=pub(provider),
                             rate_micro_per_second=150)
        q = PremiumQualification(device.device_id, device.provider_id, device.model_digest,
            device.backend, "b"*64, "a"*64, "vision", 100, 15000, 9000, 9500, 120)
        args = dict(device=device, assessor_key=pub(assessor), signature=assessor.sign(q.message()).hex(),
                    expected_challenge="a"*64, expected_benchmark="b"*64, workload="vision",
                    now=105, approved_rate_cap=150)
        result = review_premium_offer(q, **args)
        self.assertEqual(result["rate_micro_per_second"], 150)
        self.assertFalse(result["settlement_authorized"])
        for change in (dict(workload="text"), dict(now=120), dict(approved_rate_cap=149),
                       dict(expected_challenge="c"*64), dict(signature="0"*128),
                       dict(assessor_key=pub(provider), signature=provider.sign(q.message()).hex()),
                       dict(device=replace(device, admitted=False))):
            with self.subTest(change=change), self.assertRaises(PermissionError):
                review_premium_offer(q, **dict(args, **change))

    def test_fresh_measurement_preview_only(self):
        result = self.measured(self.fixture())
        self.assertEqual(result["preview"]["status"],"ASSISTANCE_PREVIEW")
        self.assertFalse(result["reservation_authorized"])
        self.assertFalse(result["execution_authorized"])

    def test_owner_busy_never_offered_to_fabric(self):
        result = self.measured(self.fixture(owner_busy=True))
        self.assertEqual(result["preview"]["status"],"BLOCKED")
        self.assertIsNone(result["preview"]["distributed_plan"])

    def test_stale_future_wrong_challenge_unapproved_and_tampered(self):
        fixture = self.fixture()
        policy, obs, key, inputs = fixture
        for args in (dict(now=116),dict(now=99),dict(expected_challenge="b"*64),
                     dict(approved_keys={}),dict(observations=((obs,"0"*128),)),
                     dict(observations=((replace(obs, owner_busy=True),
                                          key.sign(obs.message()).hex()),)),
                     dict(observations=((obs,key.sign(obs.message()).hex()),)*2)):
            with self.subTest(args=args), self.assertRaises(PermissionError):
                self.measured(fixture, **args)



class StorageLedgerTests(unittest.TestCase):
    setUp = WeightArtifactTests.setUp

    def test_default_zero_dynamic_limit_persists_and_counts_peak(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_storage_ledger import StorageLedger
        with TemporaryDirectory() as root:
            path=Path(root)/"storage.sqlite"
            ledger=StorageLedger(path)
            def reserve(target,index,peak=6):
                return target.reserve(self.artifact,index,approved_digest=self.artifact.digest,
                               peak_bytes=peak,free_bytes=100)
            with self.assertRaises(PermissionError):
                reserve(ledger,0)
            ledger.set_limit(10)
            receipt=reserve(ledger,0)
            reopened=StorageLedger(path)
            self.assertEqual(reopened.snapshot()["reserved_bytes"],6)
            with self.assertRaises(PermissionError):
                reserve(reopened,1)
            reopened.mark_stored(self.artifact.digest,0,reservation=receipt,verified_and_staging_removed=True)
            reserve(reopened,1)
            self.assertEqual(ledger.snapshot()["used_bytes"],3)
            self.assertEqual(ledger.snapshot()["reserved_bytes"],6)
            self.assertTrue(ledger.set_limit(0)["draining"])
            with self.assertRaises(PermissionError):
                ledger.release(self.artifact.digest,0,reservation=receipt,all_bytes_removed=False)
            ledger.release(self.artifact.digest,0,reservation=receipt,all_bytes_removed=True)
            self.assertEqual(ledger.snapshot()["reserved_bytes"],6)

    def test_duplicate_complete_artifact_and_unapproved_reservation_refused(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_storage_ledger import StorageLedger
        with TemporaryDirectory() as root:
            ledger=StorageLedger(Path(root)/"storage.sqlite")
            ledger.set_limit(2_000_000_000)
            def reserve(index,**kwargs):
                args=dict(approved_digest=self.artifact.digest,peak_bytes=3,free_bytes=100)
                return ledger.reserve(self.artifact,index,**dict(args,**kwargs))
            with self.assertRaises(PermissionError):
                reserve(0,approved_digest="f"*64)
            with self.assertRaises(PermissionError):
                reserve(0,free_bytes=2)
            receipt=reserve(0)
            with self.assertRaises(PermissionError):
                reserve(0)
            reserve(1)
            with self.assertRaises(PermissionError):
                reserve(2)
            with self.assertRaises(PermissionError):
                ledger.mark_stored(self.artifact.digest,0,reservation=receipt,verified_and_staging_removed=False)

    def test_atomic_competing_reservations(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from concurrent.futures import ThreadPoolExecutor
        from threading import Barrier
        from blackchpok_ide.gpu_storage_ledger import StorageLedger
        with TemporaryDirectory() as root:
            path=Path(root)/"storage.sqlite"
            ledger=StorageLedger(path)
            ledger.set_limit(5)
            barrier=Barrier(2)
            def reserve(index):
                other=StorageLedger(path)
                barrier.wait(timeout=10)
                try:
                    other.reserve(self.artifact,index,approved_digest=self.artifact.digest,
                                  peak_bytes=3,free_bytes=100)
                    return True
                except PermissionError:
                    return False
            with ThreadPoolExecutor(max_workers=2) as pool:
                self.assertEqual(sorted(pool.map(reserve,(0,1))),[False,True])
            self.assertEqual(ledger.snapshot()["reserved_bytes"],3)

    def test_stale_reservation_cannot_release_reassigned_chunk(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_storage_ledger import StorageLedger
        with TemporaryDirectory() as root:
            ledger=StorageLedger(Path(root)/"storage.sqlite")
            ledger.set_limit(20)
            args=dict(approved_digest=self.artifact.digest,peak_bytes=3,free_bytes=100)
            old=ledger.reserve(self.artifact,0,**args)
            ledger.release(self.artifact.digest,0,reservation=old,all_bytes_removed=True)
            new=ledger.reserve(self.artifact,0,**args)
            self.assertNotEqual(old,new)
            with self.assertRaises(PermissionError):
                ledger.release(self.artifact.digest,0,reservation=old,all_bytes_removed=True)
            with self.assertRaises(PermissionError):
                ledger.mark_stored(self.artifact.digest,0,reservation=old,
                                   verified_and_staging_removed=True)
            self.assertEqual(ledger.snapshot()["reserved_bytes"],3)
            ledger.mark_stored(self.artifact.digest,0,reservation=new,
                               verified_and_staging_removed=True)
            self.assertEqual(ledger.snapshot()["used_bytes"],3)

    def test_offer_follows_demand_within_dynamic_envelope(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_storage_ledger import StorageLedger
        with TemporaryDirectory() as root:
            ledger=StorageLedger(Path(root)/"storage.sqlite")
            args=dict(approved_digest=self.artifact.digest,free_bytes=100)
            self.assertEqual(ledger.offer(self.artifact,(0,1,2),**args)["pieces"],[])
            ledger.set_limit(8)
            plan=ledger.offer(self.artifact,(1,0,2),**args)
            self.assertEqual([x["index"] for x in plan["pieces"]],[1,2])
            self.assertEqual(plan["download_bytes"],4)
            self.assertEqual(plan["peak_bytes"],8)
            self.assertFalse(plan["reservation_authorized"])
            self.assertEqual(ledger.snapshot()["reserved_bytes"],0)
            ledger.reserve(self.artifact,1,approved_digest=self.artifact.digest,
                           peak_bytes=6,free_bytes=100)
            self.assertEqual([x["index"] for x in ledger.offer(
                self.artifact,(1,0,2),**args)["pieces"]],[2])
            ledger.set_limit(20)
            self.assertEqual(len(ledger.offer(self.artifact,(0,1,2),**args)["pieces"]),1)
            with self.assertRaises(ValueError):
                ledger.offer(self.artifact,(True,),**args)
            with self.assertRaises(ValueError):
                ledger.offer(self.artifact,(1,1),**args)

    def test_disk_observation_preserves_headroom_and_pending_demand(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from unittest.mock import patch
        from collections import namedtuple
        from blackchpok_ide.gpu_storage_ledger import StorageLedger, local_free_bytes
        with TemporaryDirectory() as root:
            ledger=StorageLedger(Path(root)/"storage.sqlite")
            ledger.set_limit(100)
            Usage=namedtuple("Usage","total used free")
            with patch("blackchpok_ide.gpu_storage_ledger.disk_usage",
                       return_value=Usage(100,90,10)):
                self.assertEqual(local_free_bytes(root,headroom_bytes=3),7)
                self.assertEqual(local_free_bytes(root,headroom_bytes=20),0)
            ledger.reserve(self.artifact,0,approved_digest=self.artifact.digest,
                           peak_bytes=6,free_bytes=7)
            self.assertEqual(ledger.offer(self.artifact,(1,2),
                approved_digest=self.artifact.digest,free_bytes=7)["pieces"],[])
            with self.assertRaises(PermissionError):
                ledger.reserve(self.artifact,1,approved_digest=self.artifact.digest,
                               peak_bytes=6,free_bytes=7)

    def test_exact_range_rejects_full_body_wrong_offset_and_encoding(self):
        from blackchpok_ide.gpu_weight_artifact import verify_range_response
        args=dict(status=206,content_range="bytes 3-5/7",content_encoding=None,
                  **self.approvals)
        self.assertTrue(verify_range_response(self.model,self.artifact,1,b"def",**args))
        for changes in (dict(status=200),dict(content_range="bytes 0-2/7"),
                        dict(content_range="bytes 3-5/8"),dict(content_encoding="gzip")):
            with self.assertRaises(ValueError):
                verify_range_response(self.model,self.artifact,1,b"def",**dict(args,**changes))
        with self.assertRaises(ValueError):
            verify_range_response(self.model,self.artifact,1,b"xyz",**args)



class ChunkCacheTests(unittest.TestCase):
    setUp = WeightArtifactTests.setUp

    def headers(self, **changes):
        return dict(dict(status=206,content_range="bytes 0-2/7",
                         content_encoding=None,**self.approvals),**changes)

    def test_headers_precede_body_and_reader_is_bounded(self):
        from io import BytesIO
        from blackchpok_ide.gpu_weight_artifact import read_verified_range
        class NoRead:
            def read(self, n):
                raise AssertionError("Rejected headers must not read a body")
        with self.assertRaises(ValueError):
            read_verified_range(self.model,self.artifact,0,NoRead(),**self.headers(status=200))
        self.assertEqual(read_verified_range(self.model,self.artifact,0,BytesIO(b"abc"),
                                             **self.headers()),b"abc")
        for data in (b"ab",b"abcd",b"xyz"):
            with self.assertRaises(ValueError):
                read_verified_range(self.model,self.artifact,0,BytesIO(data),**self.headers())

    def test_cache_persists_verified_partial_piece_and_detects_corruption(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_chunk_cache import ChunkCache
        with TemporaryDirectory() as root:
            cache=ChunkCache(Path(root).resolve())
            with self.assertRaises(PermissionError):
                cache.reserve(self.model,self.artifact,0,**self.approvals)
            cache.set_limit(20)
            with self.assertRaises(PermissionError):
                cache.reserve(self.model,self.artifact,0,
                    **dict(self.approvals,approved_license_digest="f"*64))
            receipt=cache.reserve(self.model,self.artifact,0,**self.approvals)
            with self.assertRaises(PermissionError):
                cache.read_verified(self.model,self.artifact,0,receipt,**self.approvals)
            with self.assertRaises(ValueError):
                cache.store_range(self.model,self.artifact,0,receipt,b"xyz",**self.headers())
            self.assertFalse((Path(root)/(receipt+".piece")).exists())
            cache.store_range(self.model,self.artifact,0,receipt,b"abc",**self.headers())
            cache=ChunkCache(Path(root).resolve())
            self.assertEqual(cache.ledger.snapshot()["used_bytes"],3)
            self.assertEqual(cache.read_verified(self.model,self.artifact,0,receipt,
                                                 **self.approvals),b"abc")
            (Path(root)/(receipt+".piece")).write_bytes(b"xyz")
            with self.assertRaises(ValueError):
                cache.read_verified(self.model,self.artifact,0,receipt,**self.approvals)
            cache.discard(self.model,self.artifact,0,receipt,**self.approvals)
            self.assertEqual(cache.ledger.snapshot()["used_bytes"],0)

    def test_interrupted_publish_stays_counted_until_reverified(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        from blackchpok_ide.gpu_chunk_cache import ChunkCache
        with TemporaryDirectory() as root:
            cache=ChunkCache(Path(root).resolve())
            cache.set_limit(20)
            receipt=cache.reserve(self.model,self.artifact,0,**self.approvals)
            with patch.object(cache,"_sync_root",side_effect=OSError("synthetic sync failure")):
                with self.assertRaises(OSError):
                    cache.store_range(self.model,self.artifact,0,receipt,b"abc",**self.headers())
            cache=ChunkCache(Path(root).resolve())
            self.assertEqual(cache.records(),((self.artifact.digest,0,receipt,"reserved"),))
            self.assertEqual(cache.ledger.snapshot()["reserved_bytes"],3)
            cache.set_limit(0)
            with self.assertRaises(PermissionError):
                cache.recover(self.model,self.artifact,0,receipt,**self.approvals)
            cache.set_limit(20)
            cache.recover(self.model,self.artifact,0,receipt,**self.approvals)
            self.assertEqual(cache.read_verified(self.model,self.artifact,0,receipt,
                                                 **self.approvals),b"abc")

    def test_unaccounted_file_blocks_reopen_without_deleting_bytes(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        from blackchpok_ide.gpu_chunk_cache import ChunkCache
        with TemporaryDirectory() as root:
            root=Path(root).resolve()
            cache=ChunkCache(root)
            orphan=root/("a"*32+".piece")
            orphan.write_bytes(b"abc")
            with self.assertRaises(PermissionError):
                ChunkCache(root)
            self.assertEqual(orphan.read_bytes(),b"abc")
            self.assertEqual(cache.ledger.snapshot()["used_bytes"],0)

    def test_stale_receipt_and_link_cannot_delete_other_files(self):
        from tempfile import TemporaryDirectory
        from pathlib import Path
        import os
        from blackchpok_ide.gpu_chunk_cache import ChunkCache
        with TemporaryDirectory() as root:
            cache=ChunkCache(Path(root).resolve())
            cache.set_limit(20)
            old=cache.reserve(self.model,self.artifact,0,**self.approvals)
            cache.discard(self.model,self.artifact,0,old,**self.approvals)
            new=cache.reserve(self.model,self.artifact,0,**self.approvals)
            with self.assertRaises(PermissionError):
                cache.discard(self.model,self.artifact,0,old,**self.approvals)
            target=Path(root)/"unrelated"
            target.write_bytes(b"abc")
            link=Path(root)/(new+".piece")
            try:
                os.link(target,link)
            except OSError:
                self.skipTest("Hard links unavailable")
            with self.assertRaises(PermissionError):
                cache.recover(self.model,self.artifact,0,new,**self.approvals)
            with self.assertRaises(PermissionError):
                cache.discard(self.model,self.artifact,0,new,**self.approvals)
            self.assertEqual(target.read_bytes(),b"abc")
            self.assertEqual(cache.ledger.snapshot()["reserved_bytes"],3)
            link.unlink()
            cache.discard(self.model,self.artifact,0,new,**self.approvals)


if __name__=="__main__":
    unittest.main()
