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
            w(m.ARCHIVE,'Complete original synthetic rules\n');w(m.LEDGER,'');w('AGENTS.md',f'# Python first / blackchpok_\n[archive]({m.ARCHIVE})\n');w('src/reference.py','def value(): return 1\n');w('rust/blackchpok_value.rs','fn value() -> i32 {1}\n');base=commit();m.ARCHIVE_BLOB=m.blob(base,m.ARCHIVE)
            expect('policy structure',True,lambda:m.check_policy(base))
            w('rust/blackchpok_value.rs','fn value() -> i32 {2}\n');no=commit();expect('unrecorded Rust change rejected',False,lambda:m.check_changes(base,no))
            record={'base':base,'paths':['rust/blackchpok_value.rs'],'python':{'src/reference.py':m.blob(base,'src/reference.py')},'rust':{'rust/blackchpok_value.rs':m.blob(base,'rust/blackchpok_value.rs')},'new_feature_reason':'','gap':'Synthetic fixture; existing value comparison','checks':['fixture only; not product acceptance']}
            def apply(rec):w(m.LEDGER,json.dumps(rec)+'\n');return commit()
            wrong=apply({**record,'python':{'src/reference.py':'a'*40}});expect('wrong Python blob rejected',False,lambda:m.check_changes(base,wrong))
            missing=apply({**record,'rust':{}});expect('missing Rust preimage rejected',False,lambda:m.check_changes(base,missing))
            wrongscope=apply({**record,'paths':['rust/blackchpok_other.rs']});expect('unchanged Rust scope rejected',False,lambda:m.check_changes(base,wrongscope))
            good=apply(record);expect('valid exact references accepted',True,lambda:m.check_changes(base,good))
            w(m.LEDGER,'');deleted=commit();expect('ledger history deletion rejected',False,lambda:m.check_changes(good,deleted))
            w(m.ARCHIVE,'changed');changed=commit();expect('archive mutation rejected',False,lambda:m.check_policy(changed))
            w(m.ARCHIVE,'Complete original synthetic rules\n');w('AGENTS.md',f'# Python first / blackchpok_\n[archive]({m.ARCHIVE})\n[bad](missing.md)\n');bad=commit();expect('broken policy link rejected',False,lambda:m.check_policy(bad))
            w('AGENTS.md',f'# Python first / blackchpok_\n[archive]({m.ARCHIVE})\n'+'line\n'*100);long=commit();expect('oversized root rejected',False,lambda:m.check_policy(long))
        finally:
            os.chdir(original_cwd)
            m.ARCHIVE_BLOB = original_archive
    print('10/10 deterministic checks passed; synthetic repository, no product acceptance.')


if __name__ == '__main__':
    main()
