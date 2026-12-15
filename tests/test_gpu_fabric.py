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


if __name__=="__main__":
    unittest.main()
