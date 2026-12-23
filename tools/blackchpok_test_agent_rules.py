import os,tempfile,subprocess,pathlib,json,contextlib,io
import blackchpok_check_agent_rules as m
def g(*args): return subprocess.check_output(['git',*args],stderr=subprocess.DEVNULL).decode().strip()
def w(p,s): pathlib.Path(p).parent.mkdir(parents=True,exist_ok=True);pathlib.Path(p).write_text(s,encoding='utf-8')
def commit(): g('add','.');g('commit','-qm','fixture');return g('rev-parse','HEAD')
def expect(name,ok,fn):
    try:
        with contextlib.redirect_stdout(io.StringIO()):fn()
        got=True
    except (ValueError,subprocess.CalledProcessError):got=False
    assert got==ok,(name,got,ok)
    print('PASS',name)

def main():
    original_cwd = os.getcwd()
    original_archive = m.ARCHIVE_BLOB
    with tempfile.TemporaryDirectory() as temp:
        try:
            os.chdir(temp);g('init','-q');g('config','user.name','Fixture');g('config','user.email','fixture@example.invalid')
            policy=f'# Python first / blackchpok_ / {m.PREFLIGHT_V2}\n[archive]({m.ARCHIVE})\n[guide]({m.TASK_GUIDE})\n'
            w(m.ARCHIVE,'Complete original synthetic rules\n');w(m.LEDGER,'');w(m.TASK_GUIDE,'Mandatory fixture task guide\n');w('AGENTS.md',f'# Python first / blackchpok_\n[archive]({m.ARCHIVE})\n');w('src/reference.py','def value(): return 1\n');w('rust/blackchpok_value.rs','fn value() -> i32 {1}\n');base=commit();m.ARCHIVE_BLOB=m.blob(base,m.ARCHIVE)
            expect('old root lacks mandatory V2 policy',False,lambda:m.check_policy(base))
            w('AGENTS.md',policy);policy_base=commit()
            expect('policy structure',True,lambda:m.check_policy(policy_base))
            w('rust/blackchpok_value.rs','fn value() -> i32 {2}\n');no=commit();expect('unrecorded Rust change rejected',False,lambda:m.check_changes(base,no))
            record={'base':base,'paths':['rust/blackchpok_value.rs'],'python':{'src/reference.py':m.blob(base,'src/reference.py')},'rust':{'rust/blackchpok_value.rs':m.blob(base,'rust/blackchpok_value.rs')},'new_feature_reason':'','gap':'Synthetic fixture; existing value comparison','checks':['fixture only; not product acceptance']}
            def apply(rec):w(m.LEDGER,json.dumps(rec)+'\n');return commit()
            wrong=apply({**record,'python':{'src/reference.py':'a'*40}});expect('wrong Python blob rejected',False,lambda:m.check_changes(base,wrong))
            missing=apply({**record,'rust':{}});expect('missing Rust preimage rejected',False,lambda:m.check_changes(base,missing))
            wrongscope=apply({**record,'paths':['rust/blackchpok_other.rs']});expect('unchanged Rust scope rejected',False,lambda:m.check_changes(base,wrongscope))
            good=apply(record);expect('valid exact references accepted',True,lambda:m.check_changes(base,good))
            v2={**record,'base':policy_base}
            absent=apply(v2);expect('V2 missing structured review rejected',False,lambda:m.check_changes(policy_base,absent))
            review={'python':{'src/reference.py':'value returns integer 1'},'rust':{'rust/blackchpok_value.rs':'value returns integer 1'},'tests':'No fixture test file; compare expected result','mapping':'Equivalent value; synthetic change'}
            invalid=apply({**v2,'reference_review':{**review,'python':{}}});expect('V2 missing per-file observation rejected',False,lambda:m.check_changes(policy_base,invalid))
            invalid=apply({**v2,'reference_review':{**review,'tests':' '}});expect('V2 missing test basis rejected',False,lambda:m.check_changes(policy_base,invalid))
            accepted=apply({**v2,'reference_review':review});expect('V2 exact structured review accepted',True,lambda:m.check_changes(policy_base,accepted))
            new=apply({**v2,'new_feature_reason':'Approved synthetic roadmap feature; no counterpart','reference_review':review});expect('V2 new feature still inspects Python',True,lambda:m.check_changes(policy_base,new))
            invalid=apply({**v2,'python':{},'new_feature_reason':'Synthetic feature','reference_review':{**review,'python':{}}});expect('V2 new feature without Python rejected',False,lambda:m.check_changes(policy_base,invalid))
            w(m.LEDGER,'');deleted=commit();expect('ledger history deletion rejected',False,lambda:m.check_changes(good,deleted))
            w(m.ARCHIVE,'changed');changed=commit();expect('archive mutation rejected',False,lambda:m.check_policy(changed))
            w(m.ARCHIVE,'Complete original synthetic rules\n');w('AGENTS.md',policy+'[bad](missing.md)\n');bad=commit();expect('broken policy link rejected',False,lambda:m.check_policy(bad))
            w('AGENTS.md',policy+'line\n'*100);long=commit();expect('oversized root rejected',False,lambda:m.check_policy(long))
        finally:
            os.chdir(original_cwd)
            m.ARCHIVE_BLOB = original_archive
    print('17/17 deterministic checks passed; synthetic repository, no product acceptance.')


if __name__ == '__main__':
    main()
