"""Exercise the packaged CLI against an isolated synthetic library."""
import fcntl
import json
import os
from pathlib import Path
import plistlib
import subprocess
import shutil
import uuid
import tempfile
import time
import unittest
import zipfile

CLI = Path(os.getenv('RK_DIST', Path(__file__).parent.resolve() / 'dist')) / 'ReSignKit.app/Contents/Helpers/resignkit'


class Commands(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = dict(PATH='/usr/bin:/bin', HOME=tmp.name, CFFIXED_USER_HOME=tmp.name, TMPDIR=tmp.name)
        self.db = self.home / 'Library/Application Support/ReSignKit Desktop/library.json'
        self.db.parent.mkdir(parents=True)
        self.row = dict(team='TEST', source='org.example.demo', device='private-device',
                        paused=False, expires=time.time()+604800, signedAt=time.time())
        self.state = dict(team='TEST', apps=[self.row], known=['private-device'],
                          pending={'name':'Keep'}, history=[], auto=False)
        self.save()

    def save(self):
        self.db.write_text(json.dumps(self.state))

    def call(self, *args, code=0):
        p = subprocess.run([getattr(self, "cli", CLI), '--json', *args], env=self.env, capture_output=True, timeout=8)
        self.assertEqual(p.returncode, code, p.stdout)
        self.assertNotIn(b'private-device', p.stdout+p.stderr)
        return json.loads(p.stdout)

    def test_memory(self):
        self.row['ent'] = {'com.apple.developer.kernel.increased-memory-limit': True}
        self.save()
        app = self.call('apps')['apps'][0]
        self.assertTrue(app['memoryLimit'])
        self.assertFalse(app['virtualAddress'])
        key = app['id']
        self.call('memory',key,'--virtual-address','on')
        self.call('memory',key,'--memory-limit','off')
        self.call('memory',key,'--virtual-address','maybe',code=2)
        self.call('memory',key,code=2)
        self.call('renew','--due')
        app = self.call('apps')['apps'][0]
        self.assertTrue(app['memoryLimitActive'])
        self.assertFalse(app['virtualAddressActive'])
        self.assertFalse(app['memoryLimit'])
        self.assertTrue(app['virtualAddress'])
        self.assertEqual(json.loads(self.db.read_text())['pending'], self.state['pending'])

    def test_due_memory_request(self):
        self.cli = self.home / "Helpers/resignkit"
        self.cli.parent.mkdir()
        shutil.copy2(CLI, self.cli)
        engine = self.home / "MacOS/rkengine"
        engine.parent.mkdir()
        engine.write_text("""#!/usr/bin/python3
import json,sys
req=json.loads(input())
assert sys.argv[1]=='renew'
assert req['memoryLimit'] is True and req['virtualAddress'] is False
print('RESULT '+json.dumps({'ent':{'com.apple.developer.kernel.increased-memory-limit':True}}))
""")
        engine.chmod(0o700)
        self.row.update(file=str(uuid.uuid4()),expires=time.time()+3600,signedAt=time.time()-600)
        (self.db.parent/self.row['file']).touch()
        self.save()
        self.call('memory',self.row['source'],'--memory-limit','on','--virtual-address','off')
        self.assertEqual(self.call('renew','--due')['matched'],1)
        row=json.loads(self.db.read_text())['apps'][0]
        self.assertTrue(row['memoryLimit'])
        self.assertFalse(row['virtualAddress'])
        self.assertFalse(row['paused'])

    def fake_engine(self, program):
        self.cli = self.home / "Helpers/resignkit"
        self.cli.parent.mkdir()
        shutil.copy2(CLI, self.cli)
        engine = self.home / "MacOS/rkengine"
        engine.parent.mkdir()
        engine.write_text("#!/usr/bin/python3\nimport json,sys\nreq=json.loads(input())\n"+program)
        engine.chmod(0o700)
        self.row.update(file=str(uuid.uuid4()),expires=time.time()+3600,signedAt=time.time()-600)
        (self.db.parent/self.row['file']).touch()
        self.save()

    def test_transient_retry(self):
        self.state['auto'] = True
        self.fake_engine("print('STAGE read_profile');sys.exit(1)")
        self.call('renew','--due',code=1)
        state=json.loads(self.db.read_text())
        r=state['apps'][0]
        self.assertTrue(state['auto'])
        self.assertFalse(r['paused'])
        self.assertGreater(r['retryAt'],time.time()+880)
        self.assertEqual(self.call('renew','--due')['matched'],0)
        self.call('renew',r['source'],code=1)
        self.assertGreater(json.loads(self.db.read_text())['apps'][0]['retryAt'],time.time()+1780)

    def test_receipt_recovery_activity(self):
        self.row["name"] = "Example"
        self.fake_engine("""print("STAGE pack")
print("STAGE afc_connect")
print("STAGE afc_socket")
print("STAGE afc_retry")
print("STAGE transfer")
print("STAGE write")
print("STAGE receipt_missing")
print("STAGE reconcile")
print('RESULT {"build":"2"}')""")
        msg = self.call("renew","--due")["results"][0]["message"]
        self.assertIn("Example · 续签成功，已验证新签名",msg)
        logs=self.call("logs")["logs"]
        self.assertEqual(len(logs),1)
        self.assertRegex(logs[0],r"^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d  CLI 到期续签 #[A-F0-9]{8}")
        self.assertIn("重新连接文件服务",logs[0])
        self.assertIn("未收到完整安装回执",logs[0])
        self.assertNotIn("安装回执中断",logs[0])
        self.assertEqual(logs[0].count("开始安装请求"),1)

    def test_upload_detail_and_manual_retry(self):
        self.row["name"] = "Example"
        self.fake_engine("print('STAGE transfer');print('STAGE upload_40');print('STAGE afc_socket');sys.exit(1)")
        for _ in range(2):
            result=self.call("renew",self.row['source'],code=1)["results"][0]
            for text in ["Example","40%","连接中断","未提交安装"]:
                self.assertIn(text,result["message"])
        logs=self.call("logs")["logs"]
        self.assertNotEqual(logs[0].split("#")[1][:8],logs[1].split("#")[1][:8])
        self.assertNotIn("开始安装请求",logs[0])

    def test_not_due_and_private_name(self):
        self.state['auto']=True
        self.row["name"]="private@example.invalid"
        self.fake_engine("print('STAGE afc_open');sys.exit(1)")
        self.row["expires"]=time.time()+500000
        self.save()
        msg=self.call("renew",self.row["source"],code=1)["results"][0]["message"]
        self.assertIn("72 小时",msg)
        self.assertNotIn("15 分钟",msg)
        self.assertNotIn("example.invalid",self.call("logs")["logs"][0])

    def test_uncertain_write(self):
        self.fake_engine("print('STAGE write');print('STAGE read_device');sys.exit(1)")
        result=self.call('renew','--due',code=1)
        self.assertEqual(result['results'][0]['stage'],'reconcile')
        self.assertTrue(json.loads(self.db.read_text())['apps'][0]['paused'])
        self.assertEqual(self.call('renew','--due')['matched'],0)

    def test_same_device_hints(self):
        self.state['apps'].extend([dict(self.row,source="other",paused=True,host="a.local."),
                                   dict(self.row,device="other",paused=True,host="b.local.")])
        self.fake_engine("assert req['hints']==['a.local.']; print('RESULT '+json.dumps({'host':'10.0.0.1'}))")
        self.call('check',self.call('apps')['apps'][0]['id'])
        state=json.loads(self.db.read_text())
        self.assertEqual(state['apps'][0]['lastAddress'],'10.0.0.1')
        self.assertTrue(state['apps'][1]['paused'])

    def test_shared(self):
        key = self.call('apps')['apps'][0]['id']
        self.call('pause', key)
        self.assertTrue(self.call('status')['apps'][0]['paused'])
        self.assertEqual(self.call('renew', '--all')['matched'], 0)
        self.call('resume', key)
        self.assertFalse(self.call('status')['apps'][0]['paused'])
        self.assertEqual(json.loads(self.db.read_text())['pending'], self.state['pending'])

    def test_window(self):
        self.assertEqual(self.call('renew', '--due')['matched'], 0)
        msg = self.call('renew', '--all', code=4)['results'][0]
        self.assertEqual(msg['stage'], 'too_soon')
        self.assertIn('5 分钟', msg['message'])
        self.assertFalse(self.call('apps')['apps'][0]['paused'])
        self.assertIn(msg['message'],self.call('logs')['logs'][0])

    def test_legacy(self):
        del self.row['signedAt']
        self.save()
        self.assertEqual(self.call('renew',self.row['source'],code=4)['results'][0]['stage'],'too_soon')

    def test_busy(self):
        with (self.db.parent/'lock').open('a') as f:
            fcntl.flock(f,fcntl.LOCK_EX)
            self.call('renew','--all',code=3)
        self.assertEqual(json.loads(self.db.read_text()),self.state)

    def test_ambiguous(self):
        self.state['apps'].append(dict(self.row,device='second'))
        self.save()
        self.call('renew',self.row['source'],code=2)
        self.call('renew',code=2)
        self.call('install','x.ipa',code=2)
        self.call('unknown',code=2)

    def test_inspect(self):
        ipa=self.home/'Sample.ipa'
        with zipfile.ZipFile(ipa,'w') as z:
            z.writestr('Payload/Sample.app/Info.plist',plistlib.dumps(dict(
                CFBundleIdentifier='org.example.demo', CFBundleVersion='1')))
        self.assertEqual(self.call('inspect',ipa)['source'],self.row['source'])
        self.assertEqual(json.loads(self.db.read_text()),self.state)

    def test_corrupt(self):
        self.db.write_text('{')
        self.call('apps',code=3)
        self.assertEqual(self.db.read_text(),'{')


if __name__ == '__main__':
    unittest.main()
