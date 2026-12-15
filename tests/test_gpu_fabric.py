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


if __name__=="__main__":
    unittest.main()
