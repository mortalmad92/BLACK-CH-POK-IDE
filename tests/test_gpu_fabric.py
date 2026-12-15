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
    def policy(self,**kwargs):
        from blackchpok_ide.hybrid_assistance import ChatPolicy
        args=dict(chat_id="chat1",workspace_digest="e"*64,owner_id="owner",
                  independent=True,distributed=True,budget_micro=1000)
        return ChatPolicy(**dict(args,**kwargs))

    def task(self,device,**kwargs):
        from blackchpok_ide.hybrid_assistance import IndependentTask
        args=dict(task_id="task1",contract_digest="f"*64,device_id=device.device_id,
            model_digest=device.model_digest,required_bytes=100*MIB,input_tokens=100,
            max_output_tokens=100,input_rate_micro=1000,output_rate_micro=1000)
        return IndependentTask(**dict(args,**kwargs))

    def mixed(self,**kwargs):
        from blackchpok_ide.hybrid_assistance import preview
        a=self.device("agent",800)
        b=self.device("stage1",250)
        c=self.device("stage2",460)
        args=dict(devices=(a,b,c),tasks=(self.task(a),),fabric_model=self.model,
            fabric_device_ids=("agent","stage1","stage2"),fabric_context=1024,
            available_micro=1000,approved_fees_micro=10)
        return preview(**dict(dict(policy=self.policy(),**args),**kwargs))

    def test_both_modes_share_one_quote_and_never_double_allocate(self):
        result=self.mixed()
        self.assertEqual(result["status"],"ASSISTANCE_PREVIEW")
        self.assertEqual(result["independent_cap_micro"],200)
        self.assertEqual(result["distributed_cap_micro"],304)
        self.assertEqual(result["aggregate_cap_micro"],514)
        self.assertEqual([s["device_id"] for s in result["distributed_plan"]["stages"]],
                         ["stage1","stage2"])
        self.assertFalse(result["execution_authorized"])
        self.assertFalse(result["spend_authorized"])

    def test_budget_or_balance_block_entire_mixed_preview(self):
        for change in (dict(available_micro=513),dict(policy=self.policy(budget_micro=513))):
            result=self.mixed(**change)
            self.assertEqual(result["reason"],"aggregate_budget")
            self.assertEqual(result["aggregate_cap_micro"],0)
            self.assertEqual(result["independent_tasks"],[])
            self.assertIsNone(result["distributed_plan"])

    def test_local_only_zero_cost_and_no_unapproved_tasks(self):
        from blackchpok_ide.hybrid_assistance import preview
        policy=self.policy(independent=False,distributed=False)
        self.assertEqual(preview(policy)["status"],"LOCAL_ONLY")
        self.assertEqual(preview(policy)["aggregate_cap_micro"],0)
        self.assertEqual(preview(policy,approved_fees_micro=1)["status"],"BLOCKED")
        device=self.device("agent",800)
        with self.assertRaises(PermissionError):
            preview(policy,devices=(device,),tasks=(self.task(device),))

    def test_owner_alias_or_local_independent_worker_refused(self):
        from blackchpok_ide.hybrid_assistance import preview
        policy=self.policy(distributed=False)
        alias=self.device("alias",800,provider_id="owner")
        with self.assertRaises(PermissionError):
            preview(policy,devices=(alias,),tasks=(self.task(alias),))
        own=replace(alias,local=True,rate_micro_per_second=0)
        result=preview(policy,devices=(own,),tasks=(self.task(own),),available_micro=1000)
        self.assertEqual(result["reason"],"independent_capacity_or_admission")

    def test_no_reallocation_of_independent_gpu_when_fabric_cannot_fit(self):
        result=self.mixed(fabric_device_ids=("agent","stage1"))
        self.assertEqual(result["status"],"BLOCKED")
        self.assertEqual(result["independent_tasks"],[])
        self.assertEqual(result["aggregate_cap_micro"],0)

    def test_effort_limit_duplicate_tasks_and_memory_guard(self):
        from blackchpok_ide.hybrid_assistance import preview
        policy=self.policy(distributed=False,effort="low")
        device=self.device("agent",150)
        task=self.task(device,required_bytes=140*MIB)
        result=preview(policy,devices=(device,),tasks=(task,),available_micro=1000)
        self.assertEqual(result["reason"],"independent_capacity_or_admission")
        with self.assertRaises(ValueError):
            preview(policy,devices=(device,),tasks=(task,task))


class HybridPaymentTests(unittest.TestCase):
    setUp=FabricPlanTests.setUp
    device=FabricPlanTests.device

    def fixture(self):
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import Encoding,PublicFormat
        from blackchpok_ide.hybrid_assistance import ChatPolicy,IndependentTask,preview
        from blackchpok_ide.hybrid_payment_review import Acceptance,TaskAcceptance,StageAcceptance
        buyer,auditor,agent,p1,p2=[Ed25519PrivateKey.generate() for _ in range(5)]
        def public(key):
            return key.public_key().public_bytes(Encoding.Raw,PublicFormat.Raw).hex()
        policy=ChatPolicy("chat1","e"*64,public(buyer),True,True,False,"medium",1000)
        devices=(self.device("agent",800,provider_id=public(agent)),
                 self.device("stage1",250,provider_id=public(p1)),
                 self.device("stage2",460,provider_id=public(p2)))
        task=IndependentTask("t","f"*64,"agent",self.model.digest,100*MIB,100,100,1000,1000)
        inputs=dict(devices=devices,tasks=(task,),fabric_model=self.model,
                    fabric_device_ids=("stage1","stage2"),fabric_context=1024,
                    available_micro=1000,approved_fees_micro=10)
        plan=preview(policy,**inputs)
        accepted=Acceptance(plan["preview_digest"],public(buyer),public(auditor),
                    (TaskAcceptance("t","1"*64,"2"*64,100,50),),"3"*64,
                    (StageAcceptance("stage1","4"*64,1000),StageAcceptance("stage2","5"*64,500)),5,100)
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

    def test_signed_mixed_cost_and_exact_unused_cap(self):
        fixture=self.fixture()
        result=self.reviewed(fixture)
        self.assertEqual(result["independent_cost_micro"],150)
        self.assertEqual(result["distributed_cost_micro"],152)
        self.assertEqual(result["total_reviewed_micro"],307)
        self.assertEqual(result["unused_cap_micro"],207)
        self.assertFalse(result["settlement_authorized"])

    def test_failed_fabric_has_zero_stage_cost_and_no_partial_acceptance(self):
        fixture=self.fixture()
        accepted=fixture[3]
        no_fabric=replace(accepted,fabric_result_digest=None,stages=(),fees_micro=0)
        result=self.reviewed(fixture,no_fabric)
        self.assertEqual(result["distributed_cost_micro"],0)
        self.assertEqual(result["total_reviewed_micro"],150)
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

    def test_no_accepted_remote_work_cannot_charge_fees(self):
        fixture=self.fixture()
        rejected=replace(fixture[3],tasks=(),fabric_result_digest=None,stages=(),fees_micro=0)
        result=self.reviewed(fixture,rejected)
        self.assertEqual(result["total_reviewed_micro"],0)
        self.assertEqual(result["unused_cap_micro"],514)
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


if __name__=="__main__":
    unittest.main()
