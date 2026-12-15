import unittest
from blackchpok_ide import pq_migration as pq


class PQMigrationTests(unittest.TestCase):
    def test_inventory_never_claims_live_protection(self):
        rows = pq.migration_inventory()
        self.assertEqual(len(rows), len(set(pq.SURFACES)))
        self.assertTrue(all(not row["activation_authorized"] and row["hybrid_required"] for row in rows))

    def test_bad_or_single_signatures_fail_closed(self):
        keys = {"trusted_classical": b"x"*32, "trusted_pq": b"y"*1952}
        for signature in ((b"x"*64,), (b"x"*64, b""), (b"x"*64, b"y"*3309)):
            self.assertFalse(pq.verify_review("owner_governance", b"message", signature, **keys))

    def test_domain_and_both_public_keys_bound(self):
        args = (b"message", b"x"*32, b"y"*1952)
        self.assertNotEqual(pq._transcript("owner_governance", *args),
                            pq._transcript("codemesh_wire", *args))
        self.assertNotEqual(pq._transcript("owner_governance", *args),
                            pq._transcript("owner_governance", args[0], args[1], b"z"*1952))
        with self.assertRaises(ValueError):
            pq._transcript("unregistered", *args)

    def test_probe_never_authorizes_network(self):
        result = pq.probe()
        self.assertFalse(result["production_authorized"])
        self.assertFalse(result["tls_hybrid_verified"])
        if result["status"] == "PRIMITIVES_VERIFIED_REVIEW_ONLY":
            self.assertTrue(result["ml_kem_768"] and result["hybrid_signature"])


if __name__ == "__main__":
    unittest.main()
