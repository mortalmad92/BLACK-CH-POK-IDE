"""Deterministic local hot-path benchmark; not network TPS or finality.

Run from a checked-out repository using Python with its normal dependencies:
    python tools/benchmark_chain_hotpath.py --blocks 5000
No node, wallet profile, network listener, user data or ledger is opened.
"""
import argparse
import json
from pathlib import Path
import random
import statistics
import sys
import time
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from blackchpok_ide import swarm_mesh as mesh

def measure(fn,repeats=5):
    values=[]
    result=None
    for _ in range(repeats):
        start=time.perf_counter()
        result=fn()
        values.append(time.perf_counter()-start)
    return result,{"median_s":statistics.median(values),"max_s":max(values)}

def main(argv=None):
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--blocks",type=int,default=5000)
    args=parser.parse_args(argv)
    if not 1<=args.blocks<=20000:
        parser.error("blocks must be in 1..20000")
    rng=random.Random(195)
    rows=[(i*60.0,rng.randrange(128),rng.randrange(1,100)/1e6) for i in range(args.blocks)]
    def legacy():
        out=[]
        for i,(stamp,account,amount) in enumerate(rows):
            out.append(amount+sum(a for t,k,a in rows[:i] if k==account and 0<=stamp-t<=86400.0))
        return out
    def indexed():
        windows={}
        out=[]
        for stamp,account,amount in rows:
            window=windows.get(account)
            if window is None:
                window=windows[account]=mesh._RewardWindow()
            out.append(amount+window.previous_sum(stamp))
            window.append(stamp,amount)
        return out
    expected,old=measure(legacy)
    observed,new=measure(indexed)
    if expected!=observed:
        raise RuntimeError("Audit calculation changed")
    private,public=mesh.generate_ed25519_keypair("synthetic benchmark only")
    messages=[f"public-benchmark-{i}" for i in range(min(args.blocks,4096))]
    signed=[(m,mesh.sign_ed25519_message(private,m)) for m in messages]
    def verify_all():
        return all(mesh._verify_ledger_signature(public,m,s) for m,s in signed)
    def cold():
        mesh._valid_ledger_signature.cache_clear()
        return verify_all()
    ok,cold_stats=measure(cold)
    warm,warm_stats=measure(verify_all)
    mesh._valid_ledger_signature.cache_clear()
    if not ok or not warm:
        raise RuntimeError("Signature validation failed")
    print(json.dumps(dict(scope="LOCAL_HOTPATH_ONLY",blocks=args.blocks,accounts=128,
        reward_window_legacy=old,reward_window_indexed=new,signature_count=len(signed),
        signature_cold=cold_stats,signature_warm=warm_stats,
        equivalence_verified=True,network_tps_measured=False,finality_measured=False),sort_keys=True,indent=2))
    return 0

if __name__=="__main__":
    raise SystemExit(main())
